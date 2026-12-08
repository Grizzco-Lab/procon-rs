//! A row as the bot thinks of it.

use crate::geom::{dist, finite, flat};
use gameplay_data::state::{Attack, Entity, Player, Row};
use std::collections::HashMap;

/// `SakelienStandard`, the Chum
pub const KIND_CHUM: u8 = 0;
/// `SakelienLarge`, the Cohock
pub const KIND_COHOCK: u8 = 1;
/// `SakelienSmall`, the Smallfry
pub const KIND_SMALLFRY: u8 = 2;
/// `SakeFlyBagman`, the Snatcher
pub const KIND_SNATCHER: u8 = 3;
/// `SakelienBomber`, the Steelhead
pub const KIND_STEELHEAD: u8 = 4;
/// `SakelienCupTwins`, the Flyfish
pub const KIND_FLYFISH: u8 = 5;
/// `SakelienShield`, the Scrapper
pub const KIND_SCRAPPER: u8 = 6;
/// `SakelienSnake`, the Steel Eel
pub const KIND_EEL: u8 = 7;
/// `SakelienTower`, the Stinger
pub const KIND_STINGER: u8 = 8;
/// `Sakediver`, the Maws
pub const KIND_MAWS: u8 = 9;
/// `Sakerocket`, the Drizzler
pub const KIND_DRIZZLER: u8 = 10;
/// `SakePillar`, the Fish Stick
pub const KIND_PILLAR: u8 = 11;
/// `SakeDolphin`, the Flipper-Flopper
pub const KIND_FLIPPER: u8 = 12;
/// `SakeArtillery`, the Big Shot
pub const KIND_BIG_SHOT: u8 = 13;
/// `SakeSaucer`, the Slammin' Lid
pub const KIND_LID: u8 = 14;

/// Lesser Salmonids: what bites, and dies in a few shots
pub fn is_lesser(kind: u8) -> bool {
    matches!(kind, KIND_CHUM | KIND_COHOCK | KIND_SMALLFRY)
}

/// The player's motions with no feet to go by: splatted (`Dead`, which is the whole of a lifebuoy: it lasts until the player
/// is shot back up, HP 0 all along, F) and drowned, in the sea or the bottomless ink (`WaterDrown`, `KebaInkDrown`)
pub fn is_dead_motion(motion: u16) -> bool {
    matches!(motion, 0x103..=0x105)
}

/// How far a player's place is believed: a player not in the job's stage yet, or whose motion was not read, stands at the origin
fn in_play(p: &Player) -> bool {
    finite(p.position) && p.position != [0.0; 3] && p.motion != gameplay_data::state::UNKNOWN_U16
}

/// A player is down: a lifebuoy, or about to be one. The motions and HP of a ring are a living squid's (F: `Dead` for about 400
/// frames of the wave's timer, one row of `Wait`, about 200 of `Jump` in the air, then `Walk` at 0.06 a frame and `Wait`, HP 1000 all
/// along), so that without `ring` a reader of older rows sees only the first part
pub fn is_down(p: &Player) -> bool {
    is_dead_motion(p.motion) || p.ring == 1 || (p.hp == 0 && in_play(p))
}

/// How near a lesser Salmonid bites from
const BITE_REACH: f32 = 2.5;
/// The slowest closing counted in a time to reach, units a frame, about what a Chum walks
const MIN_CLOSING: f32 = 0.06;

/// A Salmonid being followed
#[derive(Clone, Debug)]
pub struct Foe {
    /// Its row, whole
    pub raw: Entity,
    /// Its place
    pub pos: [f32; 3],
    /// Units per game frame, smoothed
    pub vel: [f32; 3],
    /// HP of its first damage receiver, as the row has it
    pub hp: i32,
    /// From the player's feet
    pub dist: f32,
}

impl Foe {
    /// Spawned, and not yet gone: dead only with every receiver's HP at 0 (a Fish Stick has eight)
    pub fn alive(&self) -> bool {
        finite(self.pos) && self.parts_left() > 0
    }

    /// How many of its damage receivers still have HP
    pub fn parts_left(&self) -> usize {
        let more = self.raw.hp_past.iter();
        self.raw.hp.iter().chain(more).filter(|hp| **hp > 0).count()
    }

    /// Frames until it reaches a place, closing as it is now
    pub fn frames_to(&self, q: [f32; 3]) -> f32 {
        let to = crate::geom::toward(self.pos, q);
        let closing = self.vel[0] * to[0] + self.vel[2] * to[1];
        (crate::geom::flat(self.pos, q) - BITE_REACH).max(0.0) / closing.max(MIN_CLOSING)
    }

    /// Where it will be in a number of frames
    pub fn ahead(&self, frames: f32) -> [f32; 3] {
        crate::geom::along(self.pos, self.vel, frames)
    }

    /// Its record and activation, which follow it through a job
    pub fn key(&self) -> (u16, u16) {
        (self.raw.record, self.raw.activation)
    }

    /// HP over all its receivers
    pub fn hp_all(&self) -> i64 {
        self.raw
            .hp
            .iter()
            .chain(self.raw.hp_past.iter())
            .filter(|h| **h > 0)
            .map(|h| i64::from(*h))
            .sum()
    }

    /// Whether it has a weak point's place in a slot
    pub fn weak(&self, slot: usize) -> Option<[f32; 3]> {
        self.raw.weak.get(slot).copied().filter(|q| finite(*q))
    }
}

/// The camera as the aim and the stick need it
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Rows of the world-to-view rotation
    pub rotation: [[f32; 3]; 3],
    /// Its origin
    pub position: [f32; 3],
}

impl View {
    /// The ground-plane unit vector the camera looks along, `(x, z)`
    pub fn forward_flat(&self) -> [f32; 2] {
        let r = self.rotation[2];
        crate::geom::unit2([-r[0], -r[2]])
    }

    /// The ground-plane unit vector to the camera's right, `(x, z)`
    pub fn right_flat(&self) -> [f32; 2] {
        let r = self.rotation[0];
        crate::geom::unit2([r[0], r[2]])
    }

    /// The angles to a world point, in degrees: to the right of the view's centre, and above it
    pub fn angles_to(&self, p: [f32; 3]) -> (f32, f32) {
        let d = [
            p[0] - self.position[0],
            p[1] - self.position[1],
            p[2] - self.position[2],
        ];
        let v: [f32; 3] = core::array::from_fn(|i| {
            self.rotation[i][0] * d[0] + self.rotation[i][1] * d[1] + self.rotation[i][2] * d[2]
        });
        let bearing = v[0].atan2(-v[2]).to_degrees();
        let elevation = v[1].atan2((v[0] * v[0] + v[2] * v[2]).sqrt()).to_degrees();
        (bearing, elevation)
    }

    /// Degrees of the view's centre above the horizon
    pub fn pitch(&self) -> f32 {
        (-self.rotation[2][1]).clamp(-1.0, 1.0).asin().to_degrees()
    }
}

/// One present's world
#[derive(Clone, Debug)]
pub struct World {
    /// The row's number: a game frame, near enough
    pub f: u64,
    /// Frames since the row before
    pub df: u64,
    /// Inside a job
    pub in_job: bool,
    /// The row's present, in seconds on the monotonic clock
    pub now_s: f64,
    /// Game frames a real second, lately: 60 at the game's own speed
    pub fps: f32,
    /// The wave, 0 first
    pub wave: i16,
    /// Frames left on the wave's timer; it stands at its start until GO
    pub timer: i32,
    /// Golden eggs the wave asks for
    pub quota: i16,
    /// Golden eggs this player holds
    pub held: i16,
    /// Golden eggs this player banked this wave
    pub banked: i16,
    /// Golden eggs this player banked in the whole job
    pub banked_job: i16,
    /// Golden eggs the team banked this wave, which is what the quota counts
    pub team_banked: i16,
    /// Golden eggs the team banked in the whole job
    pub team_banked_job: i16,
    /// The stage, by `state::stages`
    pub stage: u8,
    /// The tide, 0 low, 1 normal, 2 high
    pub tide: u8,
    /// The player, whole
    pub me: Player,
    /// The others in the job
    pub others: Vec<Player>,
    /// The basket of this tide
    pub basket: Option<[f32; 3]>,
    /// The camera, when known
    pub view: Option<View>,
    /// Salmonids
    pub foes: Vec<Foe>,
    /// Golden eggs on the map
    pub eggs: Vec<Entity>,
    /// Attack objects
    pub attacks: Vec<Attack>,
}

impl World {
    /// The player's feet
    pub fn pos(&self) -> [f32; 3] {
        self.me.position
    }

    /// The player is a squid now
    pub fn squid(&self) -> bool {
        gameplay_data::state::motion_is_squid(self.me.motion)
    }

    /// The wave has not started
    pub fn before_go(&self) -> bool {
        self.timer >= 6000 || (self.wave > 0 && self.timer <= 0)
    }

    /// The teammates down
    pub fn mates_down(&self) -> impl Iterator<Item = &Player> {
        self.others.iter().filter(|p| is_down(p))
    }

    /// The teammates on their feet
    pub fn mates_up(&self) -> impl Iterator<Item = &Player> {
        self.others.iter().filter(|p| !is_down(p))
    }

    /// The first living foe by a rule
    pub fn nearest(&self, pick: impl Fn(&Foe) -> bool) -> Option<&Foe> {
        self.foes
            .iter()
            .filter(|s| s.alive() && pick(s))
            .min_by(|a, b| a.dist.total_cmp(&b.dist))
    }
}

/// The motions of the job's opening, the camera going round the stage: `CoopStageView0` to 3
const STAGE_VIEW_FIRST: u16 = 0x138;
const STAGE_VIEW_LAST: u16 = 0x13b;
/// A first wave's timer stands at 6000 until GO, so below this it runs
const TIMER_BEFORE_GO: i32 = 5990;

/// A Salmonid's last frame, place and smoothed velocity
type Track = (u64, [f32; 3], [f32; 3]);

/// Turns rows into worlds, following what moves
#[derive(Default)]
pub struct Tracker {
    /// Each Salmonid's track, by its record and activation
    tracks: HashMap<(u16, u16), Track>,
    last_f: Option<u64>,
    /// The row a while ago, for the speed: its frame and its time
    pace_from: Option<(u64, u64)>,
    fps: f32,
    /// How often each player slot was the one nearest the camera
    camera_votes: [u32; 4],
}

impl Tracker {
    /// The player this console plays. With others in the job the rows hold them all and nothing read so far
    /// says which is its own, but the camera follows its own: the one most often nearest the camera over all
    /// the job's rows, from GO on with everyone up. A moment says little: with two players close the camera
    /// is nearer the other for a second or two (seen, just after GO), at a lifebuoy it hangs high over the
    /// ring, and before GO it shows the stage.
    fn local_player(&mut self, row: &Row) -> Option<Player> {
        let players = row.players.as_ref()?;
        let counts = players.len() > 1
            && row.flags & gameplay_data::state::FLAG_CAMERA != 0
            && (1..TIMER_BEFORE_GO).contains(&row.timer_frames)
            && players.iter().all(|p| {
                in_play(p) && !is_down(p) && !matches!(p.motion, STAGE_VIEW_FIRST..=STAGE_VIEW_LAST)
            });
        if counts {
            let nearest = players
                .iter()
                .min_by(|a, b| {
                    dist(a.position, row.camera.position)
                        .total_cmp(&dist(b.position, row.camera.position))
                })
                .map(|p| usize::from(p.slot));
            if let Some(vote) = nearest.and_then(|slot| self.camera_votes.get_mut(slot)) {
                *vote += 1;
            }
        }
        let votes = |p: &Player| {
            self.camera_votes
                .get(usize::from(p.slot))
                .copied()
                .unwrap_or(0)
        };
        // The first of equals: slot 0 alone, or before the camera is known
        players.iter().rev().max_by_key(|p| votes(p)).copied()
    }

    /// A row's world; none while no player is known
    pub fn see(&mut self, row: &Row) -> Option<World> {
        let me = self.local_player(row)?;
        if !finite(me.position) {
            return None;
        }
        let df = self
            .last_f
            .map_or(1, |last| row.f.saturating_sub(last).max(1));
        self.last_f = Some(row.f);
        match self.pace_from {
            Some((f0, t0)) if row.f >= f0 + 60 && row.t_ns > t0 => {
                let fps = (row.f - f0) as f32 * 1e9 / (row.t_ns - t0) as f32;
                self.fps = if self.fps > 0.0 {
                    self.fps * 0.7 + fps * 0.3
                } else {
                    fps
                };
                self.pace_from = Some((row.f, row.t_ns));
            }
            None => self.pace_from = Some((row.f, row.t_ns)),
            _ => {}
        }
        let foes = row
            .salmonids
            .iter()
            .flatten()
            .filter(|s| finite(s.position))
            .map(|s| {
                let key = (s.record, s.activation);
                let vel = match self.tracks.get(&key) {
                    Some(&(f0, p0, v0)) if row.f > f0 && row.f - f0 < 30 => {
                        let dt = (row.f - f0) as f32;
                        let raw: [f32; 3] = core::array::from_fn(|i| (s.position[i] - p0[i]) / dt);
                        // A place's jump is a new life, not a speed
                        if raw.iter().any(|c| c.abs() > 1.5) {
                            [0.0; 3]
                        } else {
                            core::array::from_fn(|i| v0[i] * 0.7 + raw[i] * 0.3)
                        }
                    }
                    _ => [0.0; 3],
                };
                self.tracks.insert(key, (row.f, s.position, vel));
                Foe {
                    raw: *s,
                    pos: s.position,
                    vel,
                    hp: s.hp[0],
                    dist: dist(s.position, me.position),
                }
            })
            .collect();
        let eggs = row
            .egg_counts
            .get(usize::from(me.slot))
            .unwrap_or(&row.egg_counts[0]);
        let team = |of: fn(&gameplay_data::state::EggCounts) -> i16| {
            let known = row.egg_counts.iter().map(of).filter(|n| *n >= 0);
            known.sum::<i16>()
        };
        let others = row
            .players
            .iter()
            .flatten()
            .filter(|p| p.slot != me.slot && in_play(p))
            .copied()
            .collect();
        let view = (row.flags & gameplay_data::state::FLAG_CAMERA != 0).then_some(View {
            rotation: row.camera.rotation,
            position: row.camera.position,
        });
        Some(World {
            f: row.f,
            df,
            now_s: row.t_ns as f64 * 1e-9,
            fps: if self.fps > 0.0 { self.fps } else { 60.0 },
            in_job: row.flags & gameplay_data::state::FLAG_IN_JOB != 0,
            wave: row.wave,
            timer: row.timer_frames,
            quota: row.quota,
            held: eggs.held,
            banked: eggs.banked_wave,
            banked_job: eggs.banked_job,
            team_banked: team(|e| e.banked_wave),
            team_banked_job: team(|e| e.banked_job),
            stage: row.stage,
            tide: row.tide,
            me,
            others,
            basket: gameplay_data::state::basket_at(row.stage, row.tide),
            view,
            foes,
            eggs: eggs_left(row, &me),
            attacks: row.attacks.clone().unwrap_or_default(),
        })
    }
}

/// An egg is a teammate's when they are on their feet with empty hands, it is the nearest to them, and they are at it or on their way to it, nearer
/// than this player by this much: two on one egg is one of them walking for nothing, and a job's score is the team's
const EGG_THEIRS_LEAD: f32 = 3.0;
/// How near that is being at it, and what is on the way: their speed along the way to it, units a frame
const EGG_THEIRS_AT: f32 = 3.0;
const EGG_THEIRS_COMING: f32 = 0.03;

/// The golden eggs on the map for this player: all but one on its way to each teammate's hands
fn eggs_left(row: &Row, me: &Player) -> Vec<Entity> {
    let mut eggs = row.eggs.clone().unwrap_or_default();
    let wait = gameplay_data::state::EGG_WAIT;
    for mate in row.players.iter().flatten() {
        let hands = row.egg_counts.get(usize::from(mate.slot));
        if mate.slot == me.slot
            || !in_play(mate)
            || is_down(mate)
            || hands.is_none_or(|h| h.held != 0)
        {
            continue;
        }
        let nearest = eggs
            .iter()
            .enumerate()
            .filter(|(_, e)| e.state == wait && finite(e.position))
            .min_by(|a, b| {
                flat(a.1.position, mate.position).total_cmp(&flat(b.1.position, mate.position))
            })
            .map(|(i, e)| (i, e.position));
        if let Some((i, at)) = nearest {
            let (theirs, mine) = (flat(at, mate.position), flat(at, me.position));
            let way = crate::geom::toward(mate.position, at);
            let coming = mate.velocity[0] * way[0] + mate.velocity[2] * way[1];
            if theirs + EGG_THEIRS_LEAD < mine
                && (theirs < EGG_THEIRS_AT || coming > EGG_THEIRS_COMING)
            {
                eggs.swap_remove(i);
            }
        }
    }
    eggs
}

/// Hand-made rows for this crate's tests
#[cfg(test)]
pub(crate) mod testing {
    use gameplay_data::state::{Camera, DEFEAT_KINDS, EggCounts, Entity, Player, Row};

    /// Whether the game's tables are here (`gameplay_data::tables`, a local file): a test whose
    /// world needs the stage's basket passes where they are not
    pub fn tables_here() -> bool {
        gameplay_data::tables::get().is_ok()
    }

    /// A player at a place with a full tank
    pub fn player(position: [f32; 3]) -> Player {
        Player {
            slot: 0,
            lifecycle: 4,
            main: 20040,
            sub: 0,
            special: 0,
            position,
            basis: [0.0; 9],
            ink: 1.0,
            ink_alt: 1.0,
            velocity: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            aim: [0.0, 0.0, 1.0],
            aim_pitch: 0.0,
            hp: 1000,
            paint: 0,
            tick: 0,
            splatling_held: 0,
            splatling_firing: 0,
            motion: 0x68,
            under_feet: 4,
            in_enemy_ink: 0,
            surge_charge: 0,
            missile_lock: 0,
            alive: 1,
            power_eggs: 0,
            defeats: 0,
            boss_defeats: 0,
            defeats_by_kind: [0; DEFEAT_KINDS],
            ring: 0,
        }
    }

    /// A Salmonid at a place
    pub fn salmonid(kind: u8, position: [f32; 3], hp: i32) -> Entity {
        Entity {
            position,
            generation: 1,
            record: 1,
            kind,
            state: 0,
            contact: 0,
            previous: 0,
            activation: 1,
            hp: [hp, -1, -1],
            hp_max: [hp, -1, -1],
            receivers: 1,
            hp_past: [-1; 5],
            hp_max_past: [-1; 5],
            weak: [[f32::NAN; 3]; 8],
            progress: f32::NAN,
            forward: [0.0, 0.0, 1.0],
            state_time: 0.0,
            behaviour_state: 4,
            target: 0,
            sub_target: -1,
            flags: 0,
            aim: [f32::NAN; 3],
            shots_left: 0,
            shots_right: 0,
            ..Entity::UNKNOWN
        }
    }

    /// A row with one player, the camera behind it looking along +z with no tilt
    pub fn row(f: u64, me: Player, salmonids: Vec<Entity>) -> Row {
        Row {
            stream: 0,
            flags: gameplay_data::state::FLAG_IN_JOB | gameplay_data::state::FLAG_CAMERA,
            f,
            f_spread: 0,
            t_ns: f * 16_666_667,
            read_start_ns: 0,
            read_ns: 0,
            wave: 0,
            timer_frames: 5000,
            quota: 1,
            error_id: 0,
            egg_counts: [EggCounts {
                held: 0,
                banked_wave: 0,
                banked_job: 0,
            }; 4],
            stage: 11,
            tide: 2,
            event: 0,
            camera: Camera {
                // The view looks down -z of its own: world +z is its forward, world -x its right
                rotation: [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]],
                position: [me.position[0], me.position[1] + 2.0, me.position[2] - 4.0],
                near: 0.1,
                far: 1000.0,
                tan_half_fov: 0.5,
                aspect: 1.78,
            },
            players: Some(vec![me]),
            salmonids: Some(salmonids),
            eggs: Some(vec![]),
            attacks: Some(vec![]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn a_salmonid_has_a_velocity_in_units_a_frame() {
        let mut t = Tracker::default();
        let me = player([0.0, 15.5, 0.0]);
        let at = |x: f32| vec![salmonid(KIND_CHUM, [x, 15.5, 10.0], 1000)];
        t.see(&row(100, me, at(0.0)));
        let mut w = None;
        for i in 1..40 {
            w = t.see(&row(100 + i * 2, me, at(i as f32 * 0.16)));
        }
        let s = w.unwrap().foes[0].clone();
        assert!((s.vel[0] - 0.08).abs() < 0.005, "{:?}", s.vel);
        assert!((s.dist - (6.24f32.powi(2) + 100.0).sqrt()).abs() < 0.01);
    }

    #[test]
    fn a_new_life_elsewhere_is_no_speed() {
        let mut t = Tracker::default();
        let me = player([0.0, 15.5, 0.0]);
        t.see(&row(
            100,
            me,
            vec![salmonid(KIND_CHUM, [0.0, 15.5, 10.0], 1000)],
        ));
        let w = t
            .see(&row(
                102,
                me,
                vec![salmonid(KIND_CHUM, [40.0, 15.5, 10.0], 1000)],
            ))
            .unwrap();
        assert_eq!(w.foes[0].vel, [0.0; 3]);
    }

    #[test]
    fn the_view_reads_right_and_above() {
        let mut t = Tracker::default();
        let me = player([0.0, 15.5, 0.0]);
        let w = t.see(&row(1, me, vec![])).unwrap();
        let v = w.view.unwrap();
        assert_eq!(v.forward_flat(), [0.0, 1.0]);
        assert_eq!(v.right_flat(), [-1.0, 0.0]);
        let (b, e) = v.angles_to([-3.0, 17.5, 0.0]);
        assert!(b > 30.0 && b < 45.0, "{b}");
        assert!(e.abs() < 0.01, "{e}");
    }

    fn two_players(f: u64, me: Player, camera_by: Player) -> Row {
        let mut r = row(f, me, vec![]);
        r.players = Some(vec![me, camera_by]);
        r.camera.position = [
            camera_by.position[0],
            camera_by.position[1] + 2.0,
            camera_by.position[2] - 4.0,
        ];
        r
    }

    #[test]
    fn the_local_player_is_the_cameras_most_often_and_a_ring_or_the_camera_elsewhere_does_not_move_it()
     {
        let mut t = Tracker::default();
        let first = player([0.0, 15.5, 0.0]);
        let mut second = player([50.0, 15.5, 0.0]);
        second.slot = 1;
        for f in 0..62 {
            t.see(&two_players(f, first, second));
        }
        // Down, its camera over the ring and the other player nearer it
        let mut down = second;
        down.ring = 1;
        let mut r = two_players(200, first, first);
        r.players = Some(vec![first, second]);
        let w = t.see(&r).unwrap();
        assert_eq!(w.me.slot, 1);
        assert_eq!(w.others[0].slot, 0);
        let mut r = two_players(201, first, first);
        r.players = Some(vec![first, down]);
        let w = t.see(&r).unwrap();
        assert_eq!(w.me.slot, 1);
        assert!(is_down(&w.me));
        assert_eq!(w.mates_up().count(), 1);
    }

    #[test]
    fn the_quota_counts_the_team_and_the_player_counts_their_own() {
        let me = player([0.0, 15.5, 0.0]);
        let mut other = player([5.0, 15.5, 0.0]);
        other.slot = 1;
        let mut r = two_players(1, me, me);
        r.players = Some(vec![me, other]);
        r.egg_counts[0].banked_wave = 2;
        r.egg_counts[1].banked_wave = 3;
        r.egg_counts[2].banked_wave = -32768;
        let w = Tracker::default().see(&r).unwrap();
        assert_eq!(w.banked, 2);
        assert_eq!(w.team_banked, 5);
    }

    #[test]
    fn a_player_not_in_the_stage_yet_is_nobody() {
        let me = player([0.0, 15.5, 0.0]);
        let mut other = player([0.0, 0.0, 0.0]);
        other.slot = 1;
        other.hp = 0;
        let mut r = row(1, me, vec![]);
        r.players = Some(vec![me, other]);
        let w = Tracker::default().see(&r).unwrap();
        assert!(w.others.is_empty());
    }

    #[test]
    fn an_egg_a_teammate_is_going_for_is_left_to_them_and_an_egg_they_ignore_is_not() {
        let me = player([0.0, 15.5, 0.0]);
        let mut other = player([20.0, 15.5, 0.0]);
        other.slot = 1;
        other.velocity = [-0.1, 0.0, 0.0];
        let mut egg = salmonid(0, [12.0, 15.5, 0.0], 0);
        egg.state = gameplay_data::state::EGG_WAIT;
        let mut r = row(1, me, vec![]);
        r.players = Some(vec![me, other]);
        r.eggs = Some(vec![egg]);
        assert!(Tracker::default().see(&r).unwrap().eggs.is_empty());
        // Going the other way, it is still there
        let mut away = other;
        away.velocity = [0.1, 0.0, 0.0];
        r.players = Some(vec![me, away]);
        assert_eq!(Tracker::default().see(&r).unwrap().eggs.len(), 1);
        // With an egg in their hands, too
        r.players = Some(vec![me, other]);
        r.egg_counts[1].held = 1;
        assert_eq!(Tracker::default().see(&r).unwrap().eggs.len(), 1);
    }
}
