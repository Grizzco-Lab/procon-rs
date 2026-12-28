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

/// The player's motions with no feet to go by: splatted (the whole of a lifebuoy: it lasts until the player
/// is shot back up, HP 0 all along) and drowned, in the sea or the bottomless ink
pub fn is_dead_motion(motion: u16) -> bool {
    matches!(motion, 0x103..=0x105)
}

/// How far a player's place is believed: a player not in the job's stage yet, or whose motion was not read, stands at the origin
fn in_play(p: &Player) -> bool {
    finite(p.position) && p.position != [0.0; 3] && p.motion != gameplay_data::state::UNKNOWN_U16
}

/// A player is down: a lifebuoy, or about to be one. The motions and HP of a ring are a living
/// squid's, so that without `ring` a reader of older rows sees only the first part
pub fn is_down(p: &Player) -> bool {
    is_dead_motion(p.motion) || p.ring == 1 || (p.hp == 0 && in_play(p))
}

/// A Salmonid being followed
#[derive(Clone, Debug)]
pub struct Foe {
    /// Its row, whole
    pub raw: Entity,
    /// Its place
    pub pos: [f32; 3],
    /// Units per game frame, smoothed
    pub vel: [f32; 3],
    /// How fast its facing turns, radians a frame about up, from the row before (left positive, as
    /// x to z): what its turning law keeps from frame to frame; 0 without a row just before
    pub turn: f32,
    /// HP of its first damage receiver, as the row has it
    pub hp: i32,
    /// From the player's feet
    pub dist: f32,
    /// Golden eggs it has taken, a Snatcher's ([`Tracker`]): none for every other kind
    pub carries: u8,
}

impl Foe {
    /// The motion inferred from two observations, live or in offline play.
    pub(crate) fn motion(s: &Entity, f: u64, before: Option<Track>) -> (f32, [f32; 3]) {
        let turn = match before {
            Some((f0, _, _, w0)) if f > f0 && f - f0 <= 3 => {
                let (a, b) = ([w0[0], w0[2]], [s.forward[0], s.forward[2]]);
                let cross = a[0] * b[1] - a[1] * b[0];
                let dot = a[0] * b[0] + a[1] * b[1];
                let t = cross.atan2(dot) / (f - f0) as f32;
                if t.is_finite() { t } else { 0.0 }
            }
            _ => 0.0,
        };
        let vel = match before {
            Some((f0, p0, v0, _)) if f > f0 && f - f0 < 30 => {
                let dt = (f - f0) as f32;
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
        (turn, vel)
    }

    /// Spawned, and not yet gone: dead only with every receiver's HP at 0 (a Fish Stick has eight)
    pub fn alive(&self) -> bool {
        finite(self.pos) && self.parts_left() > 0
    }

    /// How many of its damage receivers still have HP
    pub fn parts_left(&self) -> usize {
        let more = self.raw.hp_past.iter();
        self.raw.hp.iter().chain(more).filter(|hp| **hp > 0).count()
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

    /// Where the gun is to point for its first weak place: a little over it for a Steelhead and a
    /// Slammin' Lid
    pub fn aim_weak(&self) -> Option<[f32; 3]> {
        let over = match self.raw.kind {
            KIND_STEELHEAD => 0.65,
            KIND_LID => LID_OVER,
            _ => 0.0,
        };
        self.weak(0).map(|q| [q[0], q[1] + over, q[2]])
    }
}

/// How far over a Slammin' Lid's weak place the gun points: its rim stops the shots that go through
/// the place itself or lower
pub(crate) const LID_OVER: f32 = 0.45;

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
    /// Of those, one flying to the hands that the game does not count held yet ([`taking`]): no throw goes until it does
    pub taking: bool,
    /// First observed frame of the current pickup flight, before held credit.
    pub taking_since: Option<u64>,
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
    /// The camera's turn under the lines sent that the row does not show yet, where a brain knows
    /// them
    pub turning: Option<crate::control::Turning>,
    /// The basket of this tide
    pub basket: Option<[f32; 3]>,
    /// The camera, when known
    pub view: Option<View>,
    /// Salmonids
    pub foes: Vec<Foe>,
    /// First Wait of each new Lid, in simulation frames. Its initial bank trip includes the climb.
    pub lid_starts: Vec<((u16, u16), i32)>,
    /// Golden eggs on the map
    pub eggs: Vec<Entity>,
    /// Attack objects
    pub attacks: Vec<Attack>,
}

/// What is under feet on ground no ink is on
const BARE: u8 = 4;

impl World {
    /// Alone with the quota met: the rest of the wave is to be lived through. An unknown quota is never met.
    pub(crate) fn finish_wave(&self) -> bool {
        self.quota > 0 && self.team_banked >= self.quota && self.others.is_empty()
    }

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

/// A Salmonid's last frame, place, smoothed velocity and facing
type Track = (u64, [f32; 3], [f32; 3], [f32; 3]);

/// Turns rows into worlds, following what moves
#[derive(Default)]
pub struct Tracker {
    /// Each Salmonid's track, by its record and activation
    tracks: HashMap<(u16, u16), Track>,
    lid_starts: HashMap<(u16, u16), Option<i32>>,
    last_f: Option<u64>,
    /// Egg identity, local player slot and start of the current pickup flight.
    pickup: Option<((u16, u16), u8, u64)>,
    /// The row a while ago, for the speed: its frame and its time
    pace_from: Option<(u64, u64)>,
    fps: f32,
    /// How often each player slot was the one nearest the camera
    camera_votes: [u32; 4],
    /// The eggs of the row before, by record and activation, and where they were
    eggs_before: Vec<((u16, u16), [f32; 3])>,
    /// The eggs each Snatcher has taken: an egg gone from the rows with one standing at it ([`SNATCHER_TAKES_STATES`], within
    /// [`SNATCHER_TAKES_NEAR`])
    carried: HashMap<(u16, u16), u8>,
}

/// A Snatcher's states at the eggs, where it takes them, and how near an egg that goes from the
/// rows it is when it took it
pub const SNATCHER_TAKES_STATES: core::ops::RangeInclusive<u8> = 5..=8;
const SNATCHER_TAKES_NEAR: f32 = 2.5;

impl Tracker {
    /// The player this console plays. With others in the job the rows hold them all and nothing
    /// read so far says which is its own, but the camera follows its own: the one most often
    /// nearest the camera over all the job's rows, from GO on with everyone up. A moment says
    /// little: with two players close the camera is nearer the other for a second or two, at a
    /// lifebuoy it hangs high over the ring, and before GO it shows the stage.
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
        let mut lid_starts = Vec::new();
        let foes = row
            .salmonids
            .iter()
            .flatten()
            .filter(|s| finite(s.position))
            .map(|s| {
                let key = (s.record, s.activation);
                if s.kind == KIND_LID && s.behaviour_state != gameplay_data::state::UNKNOWN_U8 {
                    // The first Wait normally appears at age one. A subsequent Wait after landing
                    // never starts another trip. A cold Path has no clock.
                    let start = self.lid_starts.entry(key).or_insert_with(|| {
                        (s.behaviour_state == crate::bosslaw::LID_WAIT && s.state_time.is_finite())
                            .then(|| row.f as i32 + 1 - s.state_time as i32)
                    });
                    if let Some(t) = *start {
                        lid_starts.push((key, t));
                    }
                }
                let (turn, vel) = Foe::motion(s, row.f, self.tracks.get(&key).copied());
                self.tracks.insert(key, (row.f, s.position, vel, s.forward));
                Foe {
                    raw: *s,
                    pos: s.position,
                    vel,
                    turn,
                    hp: s.hp[0],
                    dist: dist(s.position, me.position),
                    carries: 0,
                }
            })
            .collect::<Vec<Foe>>();
        // The game says air of feet on a Slammin' Lid's top
        let mut me = me;
        if me.under_feet == crate::walls::AIR
            && crate::lidtop::under_row(&foes, me.position).is_some()
            && me.velocity[1].abs() < 0.02
        {
            me.under_feet = BARE;
        }
        // An egg gone from the rows with a Snatcher standing at it is one it has taken
        let now: Vec<((u16, u16), [f32; 3])> = row
            .eggs
            .iter()
            .flatten()
            .filter(|e| finite(e.position))
            .map(|e| ((e.record, e.activation), e.position))
            .collect();
        for (key, at) in core::mem::take(&mut self.eggs_before) {
            if now.iter().any(|(k, _)| *k == key) {
                continue;
            }
            if let Some(s) = foes.iter().find(|s| {
                s.raw.kind == KIND_SNATCHER
                    && SNATCHER_TAKES_STATES.contains(&s.raw.behaviour_state)
                    && flat(s.pos, at) < SNATCHER_TAKES_NEAR
            }) {
                *self.carried.entry(s.key()).or_default() += 1;
            }
        }
        self.eggs_before = now;
        let mut foes = foes;
        for s in foes.iter_mut().filter(|s| s.raw.kind == KIND_SNATCHER) {
            s.carries = self.carried.get(&s.key()).copied().unwrap_or(0);
        }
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
        self.pickup = (eggs.held == 0)
            .then(|| taking(row, &me))
            .flatten()
            .map(|key| {
                let since = self
                    .pickup
                    .filter(|&(k, slot, f)| k == key && slot == me.slot && row.f >= f)
                    .map_or(row.f, |(_, _, f)| f);
                (key, me.slot, since)
            });
        Some(World {
            turning: None,
            f: row.f,
            df,
            now_s: row.t_ns as f64 * 1e-9,
            fps: if self.fps > 0.0 { self.fps } else { 60.0 },
            in_job: row.flags & gameplay_data::state::FLAG_IN_JOB != 0,
            wave: row.wave,
            timer: row.timer_frames,
            quota: row.quota,
            held: if self.pickup.is_some() { 1 } else { eggs.held },
            taking: self.pickup.is_some(),
            taking_since: self.pickup.map(|(_, _, f)| f),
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
            lid_starts,
            eggs: eggs_left(row, &me),
            attacks: row.attacks.clone().unwrap_or_default(),
        })
    }
}

/// An egg is a teammate's when they are on their feet with empty hands, it is the nearest to them, and they are at it or on their way to it, nearer
/// than this player by this much: two on one egg is one of them walking for nothing, and a job's score is the team's
const EGG_THEIRS_LEAD: f32 = 3.0;
/// How near that is being at it, and what is on the way: their speed along the way to it, units a frame
/// A golden egg's state coming down from where it was dropped, and flying into a player's hands
pub(crate) const EGG_DROPS: u8 = 1;
pub(crate) const EGG_GOT: u8 = 2;
const EGG_THEIRS_AT: f32 = 3.0;
const EGG_THEIRS_COMING: f32 = 0.03;

/// Whether a golden egg is one to go for
pub fn egg_to_get(e: &Entity) -> bool {
    matches!(e.state, gameplay_data::state::EGG_WAIT | EGG_DROPS)
}

/// Whether an egg is flying into this player's hands. Nearer this player than any other
fn taking(row: &Row, me: &Player) -> Option<(u16, u16)> {
    row.eggs
        .iter()
        .flatten()
        .find(|e| {
            let off = flat(e.position, me.position);
            e.state == EGG_GOT
                && off <= EGG_TAKING_NEAR
                && row
                    .players
                    .iter()
                    .flatten()
                    .filter(|p| p.slot != me.slot && in_play(p))
                    .all(|p| flat(e.position, p.position) > off)
        })
        .map(|e| (e.record, e.activation))
}

/// How near the feet an egg on its way to a hand is theirs
const EGG_TAKING_NEAR: f32 = 2.5;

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

    /// A Snatcher at the eggs takes one: the egg gone from the rows with it standing at it counts as its, one gone far from it does not, and
    /// nothing else carries any
    #[test]
    fn a_snatcher_counts_the_eggs_it_takes() {
        let mut tracker = Tracker::default();
        let mut s = salmonid(KIND_SNATCHER, [0.0, 15.5, 0.0], 1000);
        s.behaviour_state = 6;
        let chum = salmonid(KIND_CHUM, [5.0, 15.5, 0.0], 1000);
        let egg = |at: [f32; 3], record: u16| {
            let mut e = salmonid(0, at, 0);
            e.record = record;
            e
        };
        let mut r = row(10, player([10.0, 15.5, 0.0]), vec![s, chum]);
        r.eggs = Some(vec![egg([0.8, 15.5, 0.4], 1), egg([-20.0, 15.5, 0.0], 2)]);
        tracker.see(&r);
        let mut r = row(11, player([10.0, 15.5, 0.0]), vec![s, chum]);
        r.eggs = Some(vec![]);
        let w = tracker.see(&r).unwrap();
        let carries: Vec<u8> = w.foes.iter().map(|f| f.carries).collect();
        assert_eq!(carries, vec![1, 0]);
    }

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
