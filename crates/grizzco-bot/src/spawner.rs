//! Who comes in a wave of the bot's own offline world ([`Spawner`]): our own simple rules after
//! what waves do in play. A row tells none of this: a look ahead in a real job knows only those
//! already there. A hazard's numbers are in a local file ([`Rules::read`]), estimated without it.

use crate::geom::dist;
use crate::world::{
    KIND_BIG_SHOT, KIND_CHUM, KIND_COHOCK, KIND_PILLAR, KIND_SMALLFRY, KIND_SNATCHER, KIND_STINGER,
    World,
};
use alloc::sync::Arc;

/// The frames between two lessers let in, before and from the switch, and the frame after GO it comes at
const LESSER_EVERY: [i32; 2] = [30, 20];
pub(crate) const SWITCH_AT: i32 = 4320;
/// The frames from a Salmonid's choice, from which it counts, to its coming out
const ON_THE_WAY: i32 = 29;
/// The bosses of a kind there at once
const BOSS_MOST: i32 = 3;
/// How often a Snatcher may come, frames, and the most there at once
const SNATCHER_EVERY: i32 = 30;
const SNATCHER_MOST: i32 = 15;
/// An egg this near another a Snatcher is after is that Snatcher's too
pub const SNATCHER_RADIUS: f32 = 6.0;
/// The three of a Smallfry's shoal are this far off their point
const SMALLFRY_OFF: f32 = 0.1;
/// How often each lesser comes against the others
const LESSERS: [(u8, u32); 3] = [(KIND_COHOCK, 2), (KIND_SMALLFRY, 1), (KIND_CHUM, 10)];
/// The bosses' kinds
const BOSSES: core::ops::RangeInclusive<u8> = 4..=14;
/// How many of the free posts nearest a Fish Stick it chooses among
const POSTS: usize = 5;

/// A place on the ground and the flat way it faces
pub type Place = ([f32; 3], [f32; 2]);

/// Frames a killed Salmonid still counts among those there
fn dying_frames(kind: u8) -> i32 {
    match kind {
        KIND_CHUM | KIND_COHOCK | KIND_SMALLFRY | KIND_SNATCHER => 2,
        crate::world::KIND_EEL => 73,
        KIND_STINGER => 27,
        _ => 30,
    }
}

/// The Cohocks there at once, by how long a gate stays open: the shorter, the higher the hazard
fn cohocks(gate_every: i32) -> i32 {
    match gate_every {
        ..=900 => 3,
        901..=1512 => 2,
        _ => 1,
    }
}

/// Where Salmonids come from on a stage: a local file (`GB_SPAWN_POINTS`), a list of `{"what",
/// "tide", "gate", "at", "facing"}`. `what` is `lesser`, a point both lessers and most bosses come
/// out at; `tower`, where a Stinger stands to fire; `post`, where a Fish Stick lands; or `snatcher`
#[derive(Clone, Debug, Default)]
pub struct Points(Vec<Point>);

#[derive(Clone, Debug)]
pub(crate) struct Point {
    pub what: What,
    pub tide: Option<u8>,
    pub gate: usize,
    pub at: [f32; 3],
    pub facing: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum What {
    Lesser,
    Tower,
    Post,
    Snatcher,
}

impl Points {
    /// From the file, none where it does not read
    pub fn read(path: &std::path::Path) -> Option<Self> {
        let all: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let point = |p: &serde_json::Value| {
            let float = |v: &serde_json::Value| Some(v.as_f64()? as f32);
            let (at, facing) = (&p["at"], &p["facing"]);
            Some(Point {
                what: match p["what"].as_str()? {
                    "lesser" => What::Lesser,
                    "tower" => What::Tower,
                    "post" => What::Post,
                    "snatcher" => What::Snatcher,
                    _ => return None,
                },
                tide: p["tide"].as_u64().map(|t| t as u8),
                gate: p["gate"].as_u64().unwrap_or(0) as usize,
                at: [float(&at[0])?, float(&at[1])?, float(&at[2])?],
                facing: [
                    float(&facing[0]).unwrap_or(0.0),
                    float(&facing[1]).unwrap_or(1.0),
                ],
            })
        };
        Some(Self(all.as_array()?.iter().filter_map(point).collect()))
    }

    fn some(&self, what: What, tide: u8) -> impl Iterator<Item = &Point> {
        self.0
            .iter()
            .filter(move |p| p.what == what && p.tide.is_none_or(|t| t == tide))
    }

    /// Every point of a kind at a tide
    pub(crate) fn all(&self, what: What, tide: u8) -> Vec<[f32; 3]> {
        self.some(what, tide).map(|p| p.at).collect()
    }

    /// A gate's points at a tide
    pub(crate) fn of(&self, tide: u8, gate: usize) -> impl Iterator<Item = Place> {
        self.some(What::Lesser, tide)
            .filter(move |p| p.gate == gate)
            .map(|p| (p.at, p.facing))
    }

    /// The post a Fish Stick that came out at a place goes to: one of the nearest that none is at
    pub(crate) fn post(
        &self,
        tide: u8,
        from: [f32; 3],
        taken: impl Fn([f32; 3]) -> bool,
        draws: &mut Random,
    ) -> Option<Place> {
        let mut free: Vec<Place> = self
            .some(What::Post, tide)
            .filter(|p| !taken(p.at))
            .map(|p| (p.at, p.facing))
            .collect();
        free.sort_by(|a, b| dist(a.0, from).total_cmp(&dist(b.0, from)));
        free.truncate(POSTS);
        draws.one_of(&free).copied()
    }
}

/// What a wave is like by its hazard: the Salmonids there at once before and from the switch, the frames a gate stays open, and how many
/// bosses come beyond one a gate
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub at_once: [i32; 2],
    pub gate_every: i32,
    pub more: i32,
}

/// A wave's number and its rules at a hazard, percent
pub type AtHazard = (f32, i16, Rules);

impl Rules {
    /// The rules of a local table's waves (`--spawn-table`), of whichever rows have them
    pub fn read(table: &serde_json::Value) -> Vec<AtHazard> {
        let row = |r: &serde_json::Value| {
            let whole = |name: &str| Some(r[name].as_i64()? as i32);
            Some((
                r["hazard_percent"].as_f64()? as f32,
                whole("wave")? as i16 - 1,
                Rules {
                    at_once: [
                        whole("all_enemy_active_threshold_first")?,
                        whole("all_enemy_active_threshold_second")?,
                    ],
                    gate_every: whole("anchor_interval_frames")?,
                    more: whole("extra_opportunities")?,
                },
            ))
        };
        let rows = table["rows"].as_array();
        rows.map_or_else(Vec::new, |rows| rows.iter().filter_map(row).collect())
    }

    /// Our own rough guess at a hazard, percent, for where there is no table
    pub fn guessed(hazard: f32) -> Self {
        let by = (hazard / 100.0).clamp(0.0, 1.0);
        let up = |from: f32, to: f32| (from + (to - from) * by).round() as i32;
        Self {
            at_once: [up(4.0, 14.0), up(6.0, 20.0)],
            gate_every: up(2000.0, 900.0),
            more: up(0.0, 6.0),
        }
    }
}

/// One on its way: the frame after GO it comes out at, its kind and its place
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coming {
    pub at: i32,
    pub kind: u8,
    pub place: Place,
}

/// The arrivals of a wave as they stand in a run
#[derive(Clone, Debug)]
pub struct Spawner {
    /// The frame after GO the run is at
    pub since_go: i32,
    pub rules: Rules,
    /// The gate that is open
    pub gate: usize,
    tide: u8,
    points: Arc<Points>,
    /// The frames to the next lesser, held at 0 while enough are there
    next: i32,
    /// When the bosses still to come do, frames after GO
    due: Vec<i32>,
    /// The Salmonids there by kind, those on their way too
    there: [i32; 32],
    /// The dead that stay in place, which count too
    stay: i32,
    /// Until when each of the dying counts
    dying: Vec<i32>,
    pub coming: Vec<Coming>,
    /// Where the wave's Snatchers come from, and whether an egg lies that none is after
    snatchers: Option<Place>,
    pub eggs_free: bool,
    draws: Random,
}

impl Spawner {
    /// The rest of a wave from a row on: its gate and the bosses to come drawn
    pub fn new(w: &World, rules: Rules, points: Arc<Points>, water: f32, seed: u32) -> Self {
        let mut draws = Random::init32(seed);
        let now = 6000 - w.timer;
        let every = rules.gate_every;
        // One boss as each gate opens, and the rest over the gates from the last but one back
        let gates = SWITCH_AT / every + 1;
        let first = (0..gates).map(|g| g * every);
        let more: Vec<i32> = (0..rules.more)
            .map(|k| {
                (gates - 2 - k).rem_euclid(gates - 1) * every + draws.below(every as u32) as i32
            })
            .collect();
        let due = first
            .chain(more)
            .filter(|f| *f + 120 > now)
            .map(|f| f.max(now + 1))
            .collect();
        let mut there = [0; 32];
        let mut stay = 0;
        for s in &w.foes {
            if s.alive() {
                there[usize::from(s.raw.kind) % 32] += 1;
            } else if s.raw.kind == KIND_PILLAR {
                stay += 1;
            }
        }
        let homes: Vec<Place> = points
            .some(What::Snatcher, w.tide)
            .map(|p| ([p.at[0], water + 0.5, p.at[2]], p.facing))
            .collect();
        Self {
            since_go: now,
            rules,
            gate: draws.below(3) as usize,
            tide: w.tide,
            points,
            next: 1,
            due,
            there,
            stay,
            dying: Vec::new(),
            coming: Vec::new(),
            snatchers: draws.one_of(&homes).copied(),
            eggs_free: false,
            draws,
        }
    }

    /// Other draws from here on: what comes next is not known ahead
    pub fn reseed(&mut self, seed: u32) {
        self.draws = Random::init32(seed);
    }

    /// Fewer come, as at a lower hazard: `by` times fewer at once, a gate longer open, and of the bosses still to come those `keep` has
    pub fn thin(&mut self, by: f32, mut keep: impl FnMut() -> bool) {
        let fewer = |n: i32| ((n as f32 / by).round() as i32).max(1);
        self.rules.at_once = self.rules.at_once.map(fewer);
        self.rules.gate_every = (self.rules.gate_every as f32 * by.powf(0.661)).round() as i32;
        self.due.retain(|_| keep());
    }

    /// The Salmonids that count now
    pub fn counted(&self) -> i32 {
        self.there.iter().sum::<i32>() + self.stay + self.dying.len() as i32
    }

    /// How many may be there at once now
    pub fn at_once(&self) -> i32 {
        self.rules.at_once[usize::from(self.since_go >= SWITCH_AT)]
    }

    /// One was killed: it counts for its death's frames, a Fish Stick's stem for good
    pub fn killed(&mut self, kind: u8) {
        let n = &mut self.there[usize::from(kind) % 32];
        *n = (*n - 1).max(0);
        if kind == KIND_PILLAR {
            self.stay += 1;
        } else {
            self.dying.push(self.since_go + dying_frames(kind));
        }
    }

    /// The post for a Fish Stick that came out at a place
    pub(crate) fn post(
        &mut self,
        from: [f32; 3],
        taken: impl Fn([f32; 3]) -> bool,
    ) -> Option<Place> {
        self.points.post(self.tide, from, taken, &mut self.draws)
    }

    /// A frame of the run: those that come out alive at it
    pub fn frame(&mut self) -> Vec<Coming> {
        let was = self.since_go;
        self.since_go += 1;
        let now = self.since_go;
        self.dying.retain(|until| now < *until);
        let counted = self.counted();
        if now / self.rules.gate_every > was / self.rules.gate_every {
            self.gate = (self.gate + 1 + self.draws.below(2) as usize) % 3;
        }
        let due = self.due.len();
        self.due.retain(|f| *f > now);
        for _ in self.due.len()..due {
            self.boss();
        }
        self.next = (self.next - 1).max(0);
        if self.next == 0 && counted < self.at_once() {
            self.next = LESSER_EVERY[usize::from(now >= SWITCH_AT)];
            self.lesser();
        }
        if let Some(home) = self.snatchers
            && self.eggs_free
            && now % SNATCHER_EVERY == 0
            && self.there[usize::from(KIND_SNATCHER)] < SNATCHER_MOST
        {
            self.comes(KIND_SNATCHER, home);
        }
        let out = self
            .coming
            .iter()
            .filter(|c| c.at <= now)
            .copied()
            .collect();
        self.coming.retain(|c| c.at > now);
        out
    }

    fn comes(&mut self, kind: u8, place: Place) {
        self.there[usize::from(kind)] += 1;
        self.coming.push(Coming {
            at: self.since_go + ON_THE_WAY,
            kind,
            place,
        });
    }

    /// A point of the open gate
    fn at_gate(&mut self) -> Option<Place> {
        let some: Vec<Place> = self.points.of(self.tide, self.gate).collect();
        self.draws.one_of(&some).copied()
    }

    fn lesser(&mut self) {
        let most = |k| match k {
            KIND_COHOCK => cohocks(self.rules.gate_every),
            _ => 32,
        };
        let fits = LESSERS.map(|(k, often)| {
            (
                k,
                if self.there[usize::from(k)] < most(k) {
                    often
                } else {
                    0
                },
            )
        });
        let mut n = self
            .draws
            .below(fits.iter().map(|f| f.1).sum::<u32>().max(1));
        let Some((kind, _)) = fits.into_iter().find(|f| {
            let its = n < f.1;
            n = n.saturating_sub(f.1);
            its
        }) else {
            return;
        };
        let Some((at, facing)) = self.at_gate() else {
            return;
        };
        if kind != KIND_SMALLFRY {
            return self.comes(kind, (at, facing));
        }
        for k in 0..3 {
            let (z, x) = (k as f32 * core::f32::consts::TAU / 3.0).sin_cos();
            let off = [at[0] + SMALLFRY_OFF * x, at[1], at[2] + SMALLFRY_OFF * z];
            self.comes(kind, (off, facing));
        }
    }

    /// A boss of a kind there is room for
    fn boss(&mut self) {
        let fits: Vec<u8> = BOSSES
            .filter(|k| self.there[usize::from(*k)] < BOSS_MOST)
            .filter(|k| !(*k == KIND_BIG_SHOT && self.tide == 2))
            .collect();
        let Some(&kind) = self.draws.one_of(&fits) else {
            return;
        };
        let place = if kind == KIND_STINGER {
            self.by_a_tower()
        } else {
            self.at_gate()
        };
        if let Some(place) = place {
            self.comes(kind, place);
        }
    }

    /// The point nearest a place a Stinger may fire from
    fn by_a_tower(&mut self) -> Option<Place> {
        let towers: Vec<[f32; 3]> = self
            .points
            .some(What::Tower, self.tide)
            .filter(|p| p.gate == self.gate)
            .map(|p| p.at)
            .collect();
        let Some(&to) = self.draws.one_of(&towers) else {
            return self.at_gate();
        };
        self.points
            .some(What::Lesser, self.tide)
            .min_by(|a, b| dist(a.at, to).total_cmp(&dist(b.at, to)))
            .map(|p| (p.at, p.facing))
    }
}

/// A small generator (xorshift) for the offline world's draws
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Random([u32; 4]);

impl Random {
    /// From one number
    pub fn init32(mut v: u32) -> Self {
        Self(core::array::from_fn(|i| {
            v = (v ^ (v >> 30))
                .wrapping_mul(0x6c07_8965)
                .wrapping_add(i as u32 + 1);
            v
        }))
    }

    /// The next number
    pub fn next(&mut self) -> u32 {
        let [x, y, z, w] = self.0;
        let t = x ^ (x << 11);
        let r = w ^ (w >> 19) ^ t ^ (t >> 8);
        self.0 = [y, z, w, r];
        r
    }

    /// One under a bound
    pub fn below(&mut self, bound: u32) -> u32 {
        ((u64::from(self.next()) * u64::from(bound)) >> 32) as u32
    }

    fn one_of<'a, T>(&mut self, of: &'a [T]) -> Option<&'a T> {
        of.get(self.below(of.len() as u32) as usize)
    }
}

/// Two independent unit normal draws
pub(crate) fn normals(rng: &mut Random) -> [f32; 2] {
    let radius = (-2.0 * ((rng.next() as f64 + 1.0) / 4294967296.0).ln()).sqrt() as f32;
    let (s, c) = (core::f32::consts::TAU * (rng.next() as f32 / 4294967296.0)).sin_cos();
    [radius * c, radius * s]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::is_lesser;
    use crate::world::testing::{player, row};

    fn point(what: What, gate: usize, at: [f32; 3]) -> Point {
        Point {
            what,
            tide: None,
            gate,
            at,
            facing: [0.0, 1.0],
        }
    }

    fn wave(seed: u32) -> Spawner {
        let w = crate::world::Tracker::default()
            .see(&row(1, player([0.0, 15.5, 0.0]), vec![]))
            .unwrap();
        let points = (0..3)
            .map(|g| point(What::Lesser, g, [30.0 * g as f32, 15.5, 30.0]))
            .chain([point(What::Post, 0, [5.0, 15.5, 5.0])])
            .collect();
        let w = World { timer: 6000, ..w };
        let rules = Rules {
            at_once: [12, 18],
            gate_every: 900,
            more: 5,
        };
        Spawner::new(&w, rules, Arc::new(Points(points)), 9.0, seed)
    }

    #[test]
    fn a_wave_fills_to_what_it_has_at_once_and_a_kill_lets_one_more_in() {
        let mut s = wave(7);
        let mut lessers = 0;
        for _ in 0..800 {
            lessers += s.frame().iter().filter(|c| is_lesser(c.kind)).count();
            // A Smallfry's three come at once, and bosses whatever is there
            assert!(s.counted() <= 12 + 2 + 5);
        }
        assert!(s.counted() >= 12 && lessers >= 6);
        let full = s.counted();
        for _ in 0..full - 11 {
            s.killed(KIND_CHUM);
        }
        let n: usize = (0..80).map(|_| s.frame().len()).sum();
        assert!(n > 0);
    }

    #[test]
    fn a_wave_is_told_by_its_seed_alone() {
        let run = |seed| {
            let mut s = wave(seed);
            (0..2000).flat_map(|_| s.frame()).collect::<Vec<_>>()
        };
        assert_eq!(run(7), run(7));
        assert_ne!(run(7), run(8));
    }

    #[test]
    fn a_fish_stick_takes_a_free_post() {
        let mut s = wave(1);
        assert_eq!(
            s.post([0.0; 3], |_| false).map(|p| p.0),
            Some([5.0, 15.5, 5.0])
        );
        assert_eq!(s.post([0.0; 3], |_| true), None);
    }

    #[test]
    fn a_table_gives_a_hazards_rules_and_the_guess_grows_with_it() {
        let table = serde_json::json!({"rows": [
            {"hazard_percent": 50.0, "wave": 2, "all_enemy_active_threshold_first": 9,
             "all_enemy_active_threshold_second": 13, "anchor_interval_frames": 1200,
             "extra_opportunities": 4},
            {"hazard_percent": 50.0, "wave": 3},
        ]});
        let rules = Rules {
            at_once: [9, 13],
            gate_every: 1200,
            more: 4,
        };
        assert_eq!(Rules::read(&table), [(50.0, 1, rules)]);
        assert!(Rules::read(&serde_json::Value::Null).is_empty());
        let (low, high) = (Rules::guessed(0.0), Rules::guessed(100.0));
        assert!(low.at_once[0] < high.at_once[0] && low.gate_every > high.gate_every);
    }

    #[test]
    fn a_thinner_wave_has_fewer_at_once() {
        let mut s = wave(3);
        s.thin(4.0, || false);
        assert_eq!(s.at_once(), 3);
        assert!(s.due.is_empty());
    }
}
