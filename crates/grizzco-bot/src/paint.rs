//! Where our ink is, as far as the bot has seen: nothing in a row says, but the feet do
//! (`under_feet`), and shots land about where they were aimed. With the game's own map (`ink_map`, about a second
//! old), a cell's word newer than the map's reading stands and the map answers the rest.

use alloc::sync::Arc;
use ink_map::InkMap;

/// A cell's side, world units
const CELL: f32 = 1.0;
/// Half the map's side in cells: Spawning Grounds fits in plus or minus 128 units
const HALF: i32 = 128;
const SIDE: usize = (2 * HALF) as usize;
/// After this many frames a shot's mark is no longer trusted; the feet's for longer
const SHOT_KEEPS: u64 = 1800;
/// Frames a shot's mark is left alone, and how many cells round the feet their reading speaks for
const GUESS_LANDS: u64 = 30;
const GUESS_ROUND: i32 = 2;
/// How finely a wall's face is read, going up it, units
const WALL_LOOK_STEP: f32 = 0.5;
/// The game's map is not listened to once this many frames old: its reader stopped, or it is another job's
pub const INK_STALE: u64 = 300;

#[derive(Clone, Copy, Default)]
struct Mark {
    /// When a cell was last seen or thought ours, plus one; 0 for never
    ours_at: u64,
    /// The cell was seen under the feet as ours rather than guessed from a shot
    seen: bool,
    /// The cell was last seen under the feet as the enemy's
    enemy: bool,
    /// The cell was last seen under the feet as nobody's
    bare: bool,
    /// The frame of this word, plus one; 0 for never
    at: u64,
    /// The last frame a shot of ours was thought to land here, plus one; 0 for never: kept through what the feet say since
    shot: u64,
}

/// Who holds a place
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Our ink
    Ours,
    /// The enemy's
    Enemy,
    /// Nobody's, or nothing is known
    Neither,
}

/// The memory of ink
#[derive(Clone)]
pub struct PaintMap {
    /// Mind-play's observed floor, shared by the drive and fresh looks.
    pub(crate) run: Option<crate::rollout::run_paint::Floor>,
    cells: Vec<Mark>,
    /// The game's map, when there is a reader of it
    ink: Option<Arc<InkMap>>,
    /// The latest frame this memory heard of, plus one
    now: u64,
}

impl Default for PaintMap {
    fn default() -> Self {
        Self {
            run: None,
            cells: vec![Mark::default(); SIDE * SIDE],
            ink: None,
            now: 0,
        }
    }
}

fn index(x: f32, z: f32) -> Option<usize> {
    let floor = |v: f32| v as i32 - i32::from(v < v as i32 as f32);
    let ix = floor(x / CELL) + HALF;
    let iz = floor(z / CELL) + HALF;
    ((0..2 * HALF).contains(&ix) && (0..2 * HALF).contains(&iz))
        .then(|| iz as usize * SIDE + ix as usize)
}

impl PaintMap {
    /// What the feet say: ours, or not, at a place
    pub fn feet(&mut self, x: f32, z: f32, under_feet: u8, f: u64) {
        self.now = f + 1;
        // Projected rows report a filtered, delayed contact. It must not
        // replace a whole cell of the opening map. Landings have their own layer.
        if self.run.is_some() {
            return;
        }
        let Some(i) = index(x, z) else { return };
        let shot = self.cells[i].shot;
        match under_feet {
            0 => {
                self.cells[i] = Mark {
                    ours_at: f + 1,
                    seen: true,
                    at: f + 1,
                    shot,
                    ..Mark::default()
                }
            }
            2 => {
                self.cells[i] = Mark {
                    enemy: true,
                    at: f + 1,
                    ..Mark::default()
                };
                self.guessed_wrong(x, z, f);
            }
            4 => {
                self.cells[i] = Mark {
                    bare: true,
                    at: f + 1,
                    ..Mark::default()
                };
                self.guessed_wrong(x, z, f);
            }
            _ => {}
        }
    }

    /// Feet on what is not ours: the shots' marks round them were guesses, and those here were
    /// wrong. A mark younger than [`GUESS_LANDS`] is a shot still on its way
    fn guessed_wrong(&mut self, x: f32, z: f32, f: u64) {
        for dz in -GUESS_ROUND..=GUESS_ROUND {
            for dx in -GUESS_ROUND..=GUESS_ROUND {
                let Some(i) = index(x + dx as f32 * CELL, z + dz as f32 * CELL) else {
                    continue;
                };
                let m = self.cells[i];
                if m.ours_at > 0 && !m.seen && f + 1 >= m.ours_at + GUESS_LANDS {
                    self.cells[i] = Mark::default();
                }
            }
        }
    }

    /// A shot probably landed at a place: its cell and those beside it
    pub fn shot(&mut self, x: f32, z: f32, f: u64) {
        for dz in -1..=1 {
            for dx in -1..=1 {
                let Some(i) = index(x + dx as f32 * CELL, z + dz as f32 * CELL) else {
                    continue;
                };
                if self.run.is_none() && !self.cells[i].seen {
                    self.cells[i] = Mark {
                        ours_at: f + 1,
                        at: f + 1,
                        ..Mark::default()
                    };
                }
                self.cells[i].shot = f + 1;
            }
        }
    }

    /// What was ours round a place before some frame is not known to be any more: a Fish Stick's rain
    pub fn doubt_round(&mut self, x: f32, z: f32, radius: f32, before_f: u64) {
        // Only live memory infers paint from actors. Runs know the contacts.
        if self.run.is_some() {
            return;
        }
        let cells = (radius / CELL).ceil() as i32;
        for dz in -cells..=cells {
            for dx in -cells..=cells {
                let (qx, qz) = (x + dx as f32 * CELL, z + dz as f32 * CELL);
                if ((qx - x).powi(2) + (qz - z).powi(2)).sqrt() > radius {
                    continue;
                }
                let Some(i) = index(qx, qz) else { continue };
                if self.cells[i].ours_at > 0 && self.cells[i].ours_at < before_f {
                    self.cells[i] = Mark::default();
                }
            }
        }
    }

    /// A round of the enemy's ink has covered a place: a Flipper-Flopper's hit
    pub fn enemy_round(&mut self, x: f32, z: f32, radius: f32) {
        // Only live memory infers paint from actors. Runs know the contacts.
        if self.run.is_some() {
            return;
        }
        let reach = (radius / CELL).ceil() as i32;
        for dz in -reach..=reach {
            for dx in -reach..=reach {
                if ((dx * dx + dz * dz) as f32).sqrt() * CELL > radius {
                    continue;
                }
                if let Some(i) = index(x + dx as f32 * CELL, z + dz as f32 * CELL) {
                    self.cells[i] = Mark {
                        enemy: true,
                        at: self.now,
                        ..Mark::default()
                    };
                }
            }
        }
    }

    /// The game's latest map
    pub fn set_ink(&mut self, map: Option<Arc<InkMap>>) {
        self.ink = map;
    }

    /// The game's map it has
    pub fn ink(&self) -> Option<Arc<InkMap>> {
        self.ink.clone()
    }

    /// The frame the map's word round a place is from: its middle cell's
    pub fn word_f(&self, x: f32, z: f32) -> Option<u64> {
        self.ink.as_ref().map(|ink| ink.owner_at(x, z).1)
    }

    /// The map's word for a place, however old
    pub fn map_word(&self, x: f32, z: f32) -> Option<(ink_map::Owner, u64)> {
        let ink = self.ink.as_ref()?;
        let (owner, f) = ink.owner_at(x, z);
        Some((owner, self.now.saturating_sub(f + 1)))
    }

    /// What the game's map says of a place, if it has anything to say: who holds it and how old the reading is
    pub fn ink_word(&self, x: f32, z: f32) -> Option<(ink_map::Owner, u64)> {
        // Each cell's word has its own frame: round the feet the reader reads it again between full readings
        let (owner, age) = self.map_word(x, z)?;
        (self.run.is_some() || age < INK_STALE).then_some((owner, age))
    }

    /// Whether there is a reading of the game's map recent enough to go by
    pub fn reading_fresh(&self) -> bool {
        self.ink
            .as_ref()
            .is_some_and(|ink| self.now.saturating_sub(ink.f + 1) < INK_STALE)
    }

    /// How high a wall holds our ink, by the game's map, going up its face from a height: the height where the ink ends, or none if the map has no word for the wall there (no
    /// reading, or a reading too old, or nothing of its charts holds that place)
    pub fn wall_held(&self, face: [f32; 3], normal: [f32; 2], from: f32, to: f32) -> Option<f32> {
        let ink = self.ink.as_ref()?;
        if self.now.saturating_sub(ink.f + 1) >= INK_STALE {
            return None;
        }
        let normal = [normal[0], 0.0, normal[1]];
        let mut held = from;
        let mut y = from;
        while y <= to {
            match ink.owner_on([face[0], y, face[2]], normal) {
                ink_map::Owner::Ours => held = y,
                // Past what its charts hold: as far as they went, if they said anything
                ink_map::Owner::Unknown if held == from => return None,
                _ => break,
            }
            y += WALL_LOOK_STEP;
        }
        Some(held)
    }

    /// What the game's map says of a side of a Fish Stick, by its number among the records, going up from a height over its foot: none
    /// without a reading of it recent enough
    pub fn column_side(
        &self,
        record: u16,
        side: usize,
        from: f32,
        to: f32,
    ) -> Option<ink_map::SideInk> {
        let ink = self.ink.as_ref()?;
        let column = ink.column(record)?;
        (self.now.saturating_sub(column.f + 1) < INK_STALE).then(|| column.side(side, from, to))
    }

    /// All that the planners ask of the ink: who holds a place, as far as anything says, and how many frames old
    /// that word is. This memory answers for now; a reading of the game's own map would answer here instead, and
    /// nothing above would change
    pub fn owner(&self, x: f32, z: f32, f: u64) -> (Owner, u64) {
        if let Some(floor) = &self.run
            && let Some((owner, at)) = floor.owner([x, f32::NAN, z], i64::MAX)
        {
            return (
                owner,
                if owner == Owner::Ours {
                    f.saturating_sub(at as u64)
                } else {
                    u64::MAX
                },
            );
        }
        self.base_owner(x, z, f)
    }

    /// The opening map, after a run has already queried its own layer at the right height and frame.
    pub(crate) fn base_owner(&self, x: f32, z: f32, f: u64) -> (Owner, u64) {
        if let Some((word, age)) = self.ink_word(x, z)
            && index(x, z).is_none_or(|i| self.cells[i].at <= self.now - age)
        {
            match word {
                ink_map::Owner::Ours => return (Owner::Ours, age),
                ink_map::Owner::Enemy => return (Owner::Enemy, u64::MAX),
                ink_map::Owner::Bare => return (Owner::Neither, u64::MAX),
                ink_map::Owner::Unknown => {}
            }
        }
        self.remembered(x, z, f)
    }

    /// What this memory alone says of a place
    pub fn remembered(&self, x: f32, z: f32, f: u64) -> (Owner, u64) {
        let Some(i) = index(x, z) else {
            return (Owner::Neither, u64::MAX);
        };
        let m = self.cells[i];
        if m.enemy {
            return (Owner::Enemy, u64::MAX);
        }
        if let Some(age) = self.ours_age(i, f) {
            return (Owner::Ours, age);
        }
        if m.bare {
            return (Owner::Neither, u64::MAX);
        }
        // Nothing said of the place itself, ours on two sides of it: ink is not a chequerboard
        let beside = [i.wrapping_sub(1), i + 1, i.wrapping_sub(SIDE), i + SIDE];
        let mut ours = beside
            .iter()
            .filter(|n| **n < self.cells.len())
            .filter_map(|n| self.ours_age(*n, f));
        if let (Some(a), Some(b)) = (ours.next(), ours.next()) {
            return (Owner::Ours, a.max(b));
        }
        (Owner::Neither, u64::MAX)
    }

    /// How old the word is that a cell is ours, if there is one
    fn ours_age(&self, i: usize, f: u64) -> Option<u64> {
        let m = self.cells[i];
        if m.enemy || m.ours_at == 0 {
            return None;
        }
        // `enemy` asks at frame 0, which is before any mark
        let age = (f + 1).saturating_sub(m.ours_at);
        (m.seen || age < SHOT_KEEPS).then_some(age)
    }

    /// Whether a place was last seen with the enemy's ink
    pub fn enemy(&self, x: f32, z: f32) -> bool {
        self.owner(x, z, 0).0 == Owner::Enemy
    }

    /// Whether a place was made or seen ours within so many frames
    pub fn ours_lately(&self, x: f32, z: f32, f: u64, frames: u64) -> bool {
        let (owner, age) = self.owner(x, z, f);
        owner == Owner::Ours && age < frames
    }

    /// Whether a shot of ours was thought to land at a place since a frame
    pub fn shot_since(&self, x: f32, z: f32, f: u64) -> bool {
        index(x, z).is_some_and(|i| self.cells[i].shot > f)
    }

    /// Whether a place is thought to hold our ink
    pub fn ours(&self, x: f32, z: f32, f: u64) -> bool {
        self.owner(x, z, f).0 == Owner::Ours
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_with_ours_on_two_sides_is_taken_for_ours() {
        let mut map = PaintMap::default();
        map.feet(10.0, 10.0, 0, 5);
        assert_eq!(map.owner(11.0, 10.0, 6).0, Owner::Neither);
        map.feet(12.0, 10.0, 0, 5);
        assert_eq!(map.owner(11.0, 10.0, 6).0, Owner::Ours);
        // What the feet read otherwise stays so
        map.feet(11.0, 10.0, 2, 6);
        assert_eq!(map.owner(11.0, 10.0, 7).0, Owner::Enemy);
        map.feet(11.0, 10.0, 4, 8);
        assert_eq!(map.owner(11.0, 10.0, 9).0, Owner::Neither);
    }

    #[test]
    fn bare_ground_under_the_feet_wipes_the_shots_guesses_round_it() {
        let mut map = PaintMap::default();
        map.shot(10.0, 10.0, 0);
        assert!(map.ours(11.0, 10.0, 5));
        // A shot still on its way is left alone
        map.feet(10.0, 10.0, 4, 10);
        assert!(map.ours(11.0, 10.0, 10));
        map.feet(10.0, 10.0, 4, 100);
        assert!(!map.ours(11.0, 10.0, 100));
        // What the feet saw as ours stays
        map.feet(12.0, 10.0, 0, 100);
        map.feet(10.0, 10.0, 4, 200);
        assert!(map.ours(12.0, 10.0, 200));
    }

    /// A map with ink on a floor chart, read at frame `f`
    fn ink_at(f: u64) -> Arc<InkMap> {
        Arc::new(ink_map::test_map(f, (-20.0, 10.0), (30.0, -10.0)))
    }

    #[test]
    fn the_games_map_answers_but_for_newer_words() {
        let mut map = PaintMap::default();
        map.set_ink(Some(ink_at(100)));
        map.feet(0.0, 0.0, 4, 110);
        assert_eq!(map.owner(-20.0, 10.0, 110), (Owner::Ours, 10));
        assert_eq!(map.owner(30.0, -10.0, 110).0, Owner::Enemy);
        assert!(map.enemy(30.0, -10.0));
        // A shot since the reading is believed over the map
        assert_eq!(map.owner(40.0, 40.0, 110).0, Owner::Neither);
        map.shot(40.0, 40.0, 110);
        assert_eq!(map.owner(40.0, 40.0, 110).0, Owner::Ours);
        // The feet since the reading are
        map.feet(-20.0, 10.0, 4, 120);
        assert_eq!(map.owner(-20.0, 10.0, 120).0, Owner::Neither);
        // A word from before the next reading is not
        map.set_ink(Some(ink_at(130)));
        map.feet(0.0, 0.0, 4, 140);
        assert_eq!(map.owner(-20.0, 10.0, 140).0, Owner::Ours);
    }

    #[test]
    fn a_map_gone_stale_leaves_the_memory() {
        let mut map = PaintMap::default();
        map.set_ink(Some(ink_at(100)));
        map.feet(0.0, 0.0, 4, 100 + INK_STALE + 1);
        assert_eq!(
            map.owner(-20.0, 10.0, 100 + INK_STALE + 1).0,
            Owner::Neither
        );
        assert_eq!(map.ink_word(-20.0, 10.0), None);
    }
}
