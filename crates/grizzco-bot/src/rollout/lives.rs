//! What the Steelhead, the Flyfish, the Scrapper, the Maws and the Drizzler do over a run, so
//! that one that comes out in it has HP and attacks too.

use super::*;
use crate::bosslaw::{
    Drizzler, Law, RAIN_AIM, RAIN_JUMP, RAIN_LANDED, RAIN_SHOT, STEEL_WALK, Steelhead,
};
use crate::world::{KIND_DRIZZLER, KIND_SCRAPPER};

type Key = (u16, u16);
type Point = [f32; 3];

/// Those that go after the feet to touch them, kept among the comers
pub(super) fn chases(kind: u8) -> bool {
    matches!(kind, KIND_MAWS | KIND_SCRAPPER)
}

/// Whether a boss's life is its own here, with no shot of a kill's goal to be found for it
pub(crate) fn goalless(kind: u8) -> bool {
    chases(kind) || kind == KIND_FLYFISH
}

/// The receivers of one that came out in a run ([`BossAt::receivers`])
pub(super) fn receivers(kind: u8) -> Option<(usize, i32)> {
    match kind {
        KIND_STEELHEAD => Some((1, 3000)),
        KIND_FLYFISH => Some((3, FLYFISH_CUP)),
        KIND_SCRAPPER => Some((1, 5000)),
        KIND_MAWS => Some((1, MAWS_HP as i32)),
        KIND_DRIZZLER => Some((1, 9000)),
        _ => None,
    }
}

const MAWS_HP: f32 = 12_000.0;
/// A Maws under the ground 0.15 a frame with a stop of some 27 frames in every 150; it rises when
/// it has been by the feet this long, no sooner after its dive than this; up it stands open to the
/// gun, then dives
const MAWS_GOES: f32 = 0.123;
const MAWS_BY: f32 = 2.0;
const MAWS_WAITS: i32 = 30;
const MAWS_UNDER: i32 = 65;
const MAWS_STANDS: i32 = 65;
/// Up, it swallows for this long whoever is this near
const MAWS_SWALLOWS: i32 = 32;
pub(super) const MAWS_TAKES: f32 = 3.0;
const MAWS_DIVES: i32 = 25;
const MAWS_STATES: [u8; 4] = [4, 5, 6, 8];

/// A Scrapper runs at this; a shot stops it for so long from the last; its plates gone it is down, until so long after the last hit; then it
/// rights itself, its plates whole
const SCRAPPER_GOES: f32 = 0.12;
/// The floor round a Maws's bite and a Drizzler's landing turns the enemy's
const MAWS_PAINT: f32 = 2.4;
const LANDS_PAINT: f32 = 2.0;
const SCRAPPER_REACH: f32 = 2.5;
const SCRAPPER_BODY: f32 = 5000.0;
const SCRAPPER_PLATES: f32 = 6000.0;
const SCRAPPER_STOPS: i32 = 136;
/// Its back is what is farther off its front than this, by the cosine
const SCRAPPER_BACK: f32 = -0.4;
const SCRAPPER_HELD: i32 = 240;
const SCRAPPER_RIGHTS: i32 = 40;
const SCRAPPER_RAMS: i32 = 21;
/// What the gun sees of its HP at a time: a shot's, so that each is told apart ([`told`])
const SHOWN: f32 = 360.0;

/// A Steelhead walks on until the feet are within the first of these, and again when they are past
/// the second
const STEEL_GOES: f32 = 0.075;
const STEEL_IN: f32 = 20.0;
const STEEL_OUT: f32 = 25.0;
const STEEL_THROW_FRAMES: f32 = 234.0;

/// A Flyfish's shots last this long
const FLYFISH_SHOTS: f32 = 400.0;
const FLYFISH_FLIES: f32 = 240.0;
/// How far it sinks to shoot, what each launcher takes, and how wide its mouth is to a bomb from above
const FLYFISH_SINKS: f32 = 3.62;
const FLYFISH_CUP: i32 = 3000;
const FLYFISH_CUP_WIDE: f32 = 1.0;
/// A Maws takes a bomb in these first frames up, this near; and what a bomb is in is dead so long after
const MAWS_GULPS: i32 = 15;
const MAWS_MOUTH: f32 = 2.5;
const BOMB_TAKES: i32 = 62;

/// How far a Drizzler jumps from one stand to the next
const RAIN_HOPS: f32 = 30.0;
/// A Flyfish floats so high over where it came out
const FLYFISH_UP: f32 = 8.0;

/// What a boss among the comers is at: its state as the rows have it and the run's frame that began at, what the gun has left of it, its plates'
/// HP and the frame of the last hit that stopped it; with a Maws, since when it has been by the feet
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Chase {
    pub(super) state: u8,
    pub(super) since: i32,
    hp: f32,
    plates: f32,
    hit: i32,
    /// A Maws with a bomb of ours in it dies at this frame
    swallowed: Option<i32>,
}

impl Chase {
    fn to(&mut self, state: u8, t: i32) {
        (self.state, self.since, self.hit) = (state, t, i32::MIN);
    }
}

fn comer(kind: u8, record: u16, pos: Point, q: Point, life: Chase) -> Comer {
    let maws = kind == KIND_MAWS;
    Comer {
        speed: if maws { MAWS_GOES } else { SCRAPPER_GOES },
        reach: if maws { MAWS_REACH } else { SCRAPPER_REACH },
        windup: if maws { MAWS_WINDUP } else { 0.0 },
        bite: if maws {
            MAWS_BITE
        } else {
            danger::bite_of(kind).1
        },
        lunge: 0.0,
        hp: if maws { f32::INFINITY } else { SHOWN },
        hp_at_first: 1.0,
        exact: false,
        life,
        ..fresh_lesser(kind, record, pos, q)
    }
}

/// The row's Maws and Scrappers as the run goes on with them
pub(super) fn chasers_of(w: &World) -> Vec<Comer> {
    let q = w.pos();
    w.foes
        .iter()
        .filter(|s| s.alive() && chases(s.raw.kind) && finite(s.pos))
        .map(|s| {
            let t = if s.raw.state_time.is_finite() {
                s.raw.state_time.max(0.0) as i32
            } else {
                0
            };
            let maws = s.raw.kind == KIND_MAWS;
            let state = match s.raw.behaviour_state {
                k if maws && MAWS_STATES.contains(&k) => k,
                k if !maws && (4..=8).contains(&k) => k,
                _ => 4,
            };
            let life = Chase {
                state,
                since: -t,
                hp: s.raw.hp[0].max(1) as f32,
                plates: s.raw.hp[1].max(0) as f32,
                hit: if !maws && state == 6 { 0 } else { i32::MIN },
                swallowed: None,
            };
            let mut c = comer(s.raw.kind, s.raw.record, s.pos, q, life);
            let f = [s.raw.forward[0], s.raw.forward[2]];
            if f[0].is_finite() && f[1].is_finite() && f[0].hyp(f[1]) > 0.1 {
                c.fwd = unit2(f);
            }
            if maws && matches!(state, 6 | 8) {
                c.hp = life.hp;
            }
            c
        })
        .collect()
}

/// The body a shot meets, where the gun can be on one of them
pub(super) fn body(c: &Comer) -> Option<crate::shot::Body> {
    let (low, high, r) = match c.kind {
        KIND_MAWS => (0.5, 3.0, 1.5),
        KIND_SCRAPPER => (0.8, 1.8, 1.3),
        _ => return None,
    };
    let at = |h: f32| [c.pos[0], c.pos[1] + h, c.pos[2]];
    Some(crate::shot::Body {
        a: at(low),
        b: at(high),
        r,
        v: [0.0; 3],
    })
}

/// What the gun has done to them since the last look: a Scrapper stopped, its plates off or its driver hit from behind; one dead is no comer any
/// more and falls ([`Brain::lives_go`])
pub(super) fn told(st: &mut State) {
    let (t, q) = (st.t, st.q);
    let State { comers, fell, .. } = st;
    comers.retain_mut(|c| {
        if !chases(c.kind) {
            return true;
        }
        if c.kind == KIND_SCRAPPER {
            let took = SHOWN - c.hp;
            c.hp = SHOWN;
            if took > 0.0 {
                let to = toward(c.pos, q);
                let behind = to[0] * c.fwd[0] + to[1] * c.fwd[1] < SCRAPPER_BACK;
                let l = &mut c.life;
                if behind {
                    l.hp -= took;
                } else if l.state != 7 {
                    l.plates -= took;
                }
                if l.state != 7 {
                    if l.state != 6 {
                        l.to(6, t);
                    }
                    if l.plates <= 0.0 {
                        l.to(7, t);
                    }
                }
                l.hit = t;
            }
        } else if c.hp.is_finite() {
            c.life.hp = c.hp;
        }
        if c.life.hp <= 0.0 {
            fell.push((c.record, c.kind, c.pos));
        }
        c.life.hp > 0.0
    });
}

/// When the last hit on a Scrapper of the row was, frames ago, as the drive's log has it
pub(super) fn hit_ago(c: &mut Comer, ago: i32) {
    if c.kind == KIND_SCRAPPER && matches!(c.life.state, 6 | 7) {
        c.life.hit = -ago;
    }
}

/// A frame of a stopped Scrapper's turn after the feet
fn turned(f: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let off = (f[0] * to[1] - f[1] * to[0]).atan2(f[0] * to[0] + f[1] * to[1]);
    let d = off.abs().to_degrees();
    let (s, c) = (1.6 + 0.1 * d)
        .min(5.3)
        .min(d)
        .to_radians()
        .copysign(off)
        .sin_cos();
    unit2([f[0] * c - f[1] * s, f[0] * s + f[1] * c])
}

/// Where a Maws comes up and in how many frames, as the forecast has it of a row
pub(super) fn rises(c: &Comer, t: i32) -> Option<(Point, f32)> {
    let left = MAWS_WINDUP - (t - c.life.since) as f32;
    (c.kind == KIND_MAWS && c.life.state == 5 && left > 0.0).then_some((c.pos, left))
}

/// How one of them is shown in a row of the run
pub(super) fn show(r: &mut gameplay_data::state::Entity, c: &Comer, t: i32) {
    r.behaviour_state = c.life.state;
    r.state_time = (t - c.life.since) as f32;
    r.hp[0] = c.life.hp.round().max(1.0) as i32;
    if c.kind == KIND_SCRAPPER {
        r.hp[1] = c.life.plates.round().max(0.0) as i32;
    }
}

/// A Steelhead, a Flyfish or a Drizzler in a run
#[derive(Clone, Debug)]
pub(super) struct Life {
    key: Key,
    kind: u8,
    state: u8,
    age: f32,
    /// A Flyfish's move: how long it lasts; where it began and where it stays
    lasts: f32,
    from: Point,
    seat: Point,
    flown: f32,
    /// A Steelhead's way to the feet, when it was asked for, whether it has the feet in its range, and its throw's way
    way: Vec<Point>,
    asked: i32,
    near: bool,
    throws: Option<[f32; 2]>,
    /// A Drizzler's shots since it landed; a Flyfish's launchers not yet shot off
    shots: u8,
    cups: [bool; 2],
    /// When a bomb of ours in each takes it
    bombed: [Option<i32>; 2],
}

impl Life {
    fn new(key: Key, kind: u8, pos: Point) -> Self {
        Self {
            key,
            kind,
            state: 4,
            age: 0.0,
            lasts: FLYFISH_MOVES_FRAMES,
            from: pos,
            seat: pos,
            flown: FLYFISH_FLIES,
            way: Vec::new(),
            asked: i32::MIN / 2,
            near: false,
            throws: None,
            shots: 0,
            cups: [true; 2],
            bombed: [None; 2],
        }
    }

    fn to(&mut self, state: u8) {
        (self.state, self.age) = (state, 0.0);
    }

    /// How far a Flyfish hangs under its place: it sinks to shoot, and rises again after
    fn sunk(&self) -> f32 {
        FLYFISH_SINKS
            * match self.state {
                4 => 1.0 - self.age / 55.0,
                FLYFISH_SHOT => (self.age - 5.0) / 57.0,
                _ => 1.0,
            }
            .clamp(0.0, 1.0)
    }

    /// Its launchers' places, the left's and the right's, those shot off left out
    fn launchers(&self, b: &BossAt) -> [Option<Point>; 2] {
        let f = b.fwd;
        let low = self.state != 4;
        let (out, up, back) = if low {
            (1.8, 1.0, 1.14)
        } else {
            (1.5, 0.4, 2.2)
        };
        core::array::from_fn(|k| {
            let side = if k == 0 { -out } else { out };
            self.cups[k].then(|| {
                [
                    b.pos[0] - f[1] * side - f[0] * back,
                    b.pos[1] + up,
                    b.pos[2] + f[0] * side - f[1] * back,
                ]
            })
        })
    }
}

/// A bomb of ours given from outside, on its way or lying
#[derive(Clone, Copy, Debug)]
pub struct Bomb {
    at: Point,
    v: Point,
    lies: Option<i32>,
    /// The boss it was thrown for and which of its mouths
    to: Option<(Key, usize)>,
}

/// A bomb being thrown: R down, the aim held where it was as it went down, so many frames till it leaves
#[derive(Clone, Copy, Debug)]
pub struct Lob {
    to: (Key, usize),
    /// Which way the feet were going, if they were
    pub way: Option<[f32; 2]>,
    aim: Point,
    pitch: f32,
    left: i32,
    /// Out of a jump ([`hopthrow`])
    hops: bool,
}

impl Lob {
    /// Frames till it leaves, or till the squid of a jump's first frames is up
    pub fn leaves_in(&self) -> i32 {
        let left = if self.dives() {
            self.left - (hopthrow::LEAVES - hopthrow::SQUID)
        } else {
            self.left
        };
        left.max(1)
    }

    pub fn hops(&self) -> bool {
        self.hops
    }

    /// Whether the feet are a squid still in the jump it is thrown out of
    pub fn dives(&self) -> bool {
        self.hops && self.left > hopthrow::LEAVES - hopthrow::SQUID
    }
}

/// R's hold and the frames from its release to the bomb's flight (`tactics::BOMB_HOLD`,
/// `BOMB_LEAVES`), and the flight into a launcher, about
const LOB_LEAVES: i32 = 9;
/// Feet as fast as this go on with the throw (`tactics::MOVING_THROW_FROM`)
pub(crate) const LOB_GOING: f32 = 0.05;

const LOB_FLIES: i32 = 50;
/// The aim this far off, degrees, R goes down (`tactics::THROW_AIMED`), and how far a throw goes off what the camera had (a guess: the hands' own
/// frames of lag, no measure yet)
const LOB_TRY_FAR: f32 = 30.0;
const LOB_TRY_WEST: f32 = -40.0;
const LOB_AIMED: f32 = 2.0;
const LOB_STRAYS: f32 = 1.5;
/// In a Flyfish's shots its launchers are low from so many frames to so many
const CUPS_LOW: [i32; 2] = [62, 370];
/// From a Maws's rise a bomb let go so late is swallowed
const MAWS_LOBS: [i32; 2] = [57, 65];
/// How far off a Maws is bombed from, and how far off its aim the throw may be: its mouth is 2.5 wide
const MAWS_FROM: [f32; 2] = [2.8, 9.0];
const MAWS_AIMED: f32 = 8.0;

impl Bomb {
    /// Let go from the feet along the camera's way at an `aim_pitch`, with the feet's own speed on it ([`crate::gun::bomb_solve_going`])
    pub(super) fn new(q: Point, way: [f32; 2], pitch: f32, going: Point) -> Self {
        use crate::gun::{
            BOMB_ADD_ACROSS, BOMB_ADD_ALONG, BOMB_KEEP, MUZZLE_UP, bomb_add_up, bomb_launch,
        };
        let (vh, vy) = bomb_launch(pitch);
        let along = going[0] * way[0] + going[2] * way[1];
        let across = going[2] * way[0] - going[0] * way[1];
        let (a, b) = (
            vh + BOMB_ADD_ALONG * along / BOMB_KEEP,
            BOMB_ADD_ACROSS * across / BOMB_KEEP,
        );
        Self {
            at: [q[0], q[1] + MUZZLE_UP, q[2]],
            v: [
                a * way[0] - b * way[1],
                vy + bomb_add_up(going[1]) / BOMB_KEEP,
                a * way[1] + b * way[0],
            ],
            lies: None,
            to: None,
        }
    }

    pub(super) fn at(&self) -> Point {
        self.at
    }

    /// An update of its flight
    pub(super) fn falls(&mut self) {
        use crate::gun::{BOMB_GRAVITY, BOMB_KEEP};
        self.v = [
            self.v[0] * BOMB_KEEP,
            self.v[1] * BOMB_KEEP - BOMB_GRAVITY,
            self.v[2] * BOMB_KEEP,
        ];
        self.at = core::array::from_fn(|i| self.at[i] + self.v[i]);
    }

    /// How far it falls for its way on
    pub(super) fn slope(&self) -> f32 {
        -self.v[1] / self.v[0].hypot(self.v[2]).max(1e-6)
    }
}

impl super::mind::Mind {
    /// A bomb of ours let go now from the feet: none without the tank for one, nor with an egg in
    /// the hands
    pub fn bomb_given(&mut self, way: [f32; 2], pitch: f32, going: Point) -> Option<Bomb> {
        let st = self.state_mut();
        if st.ink < super::BOMB_INK || st.holding {
            return None;
        }
        st.ink -= super::BOMB_INK;
        st.ink_locked = st.t as f32 + super::BOMB_INK_LOCK;
        Some(Bomb::new(st.q, way, pitch, going))
    }

    /// Those on their way a frame on: into the mouth of a Maws just come up, or into a Flyfish's
    /// launcher from above; on the stage they lie till they burst
    pub fn bombs_go(&mut self, brain: &Brain, bombs: &mut Vec<Bomb>, t: i32) {
        let grid = brain.nav.as_ref().map(|n| &n.grid);
        let st = self.state_mut();
        bombs.retain_mut(|b| {
            let was = b.at;
            if b.lies.is_none() {
                b.falls();
            }
            for c in st
                .comers
                .iter_mut()
                .filter(|c| c.kind == KIND_MAWS && c.life.state == 6)
            {
                if c.life.swallowed.is_none()
                    && t - c.life.since < MAWS_GULPS
                    && flat(c.pos, b.at) <= MAWS_MOUTH
                    && (-1.0..4.0).contains(&(b.at[1] - c.pos[1]))
                {
                    c.life.swallowed = Some(t + BOMB_TAKES);
                    return false;
                }
            }
            for l in st.lives.iter_mut().filter(|l| l.kind == KIND_FLYFISH) {
                let Some(at) = st.bosses_at.iter().find(|x| x.key == l.key) else {
                    continue;
                };
                for (k, cup) in l.launchers(at).into_iter().enumerate() {
                    if let Some(cup) = cup
                        && l.bombed[k].is_none()
                        && l.state != 4
                        && was[1] > cup[1] + 0.2
                        && b.at[1] <= cup[1] + 0.4
                        && flat(cup, b.at) <= FLYFISH_CUP_WIDE
                    {
                        l.bombed[k] = Some(t + BOMB_TAKES);
                        return false;
                    }
                }
            }
            if b.lies.is_none()
                && grid.is_some_and(|g| crate::shot::stage_meets(g, was, b.at).is_some())
            {
                (b.at, b.lies) = (was, Some(t));
            }
            b.at[1] > -20.0 && b.lies.is_none_or(|f| t - f < BOMB_TAKES)
        });
    }

    /// The mouth of a boss's a bomb is to go into next, with none of ours on its way to it, where it will be then, which of them it is, and the
    /// frames from now between which R is to go down for it
    fn mouth(&self, key: Key) -> Option<(Point, usize, [i32; 2])> {
        let st = self.state();
        let free = |k: usize| !st.own_bombs.iter().any(|b| b.to == Some((key, k)));
        let maws = |c: &&Comer| c.kind == KIND_MAWS && c.record == key.0 && c.life.state == 5;
        if let Some(c) = st.comers.iter().find(maws) {
            let age = st.t - c.life.since;
            let at = [c.pos[0], c.pos[1] + 0.3, c.pos[2]];
            return (free(0) && c.life.swallowed.is_none()).then_some((
                at,
                0,
                MAWS_LOBS.map(|t| t - LOB_LEAVES - age),
            ));
        }
        let l = st
            .lives
            .iter()
            .find(|l| l.key == key && l.kind == KIND_FLYFISH)?;
        let mut b = *st.bosses_at.iter().find(|b| b.key == key)?;
        // Till its next shots begin, with their own as they are
        let to_shots = match l.state {
            FLYFISH_SHOT => -l.age,
            4 => l.lasts - l.age,
            _ => FLYFISH_AFTER_FRAMES - l.age + FLYFISH_MOVES_FRAMES,
        } as i32;
        if l.flown < FLYFISH_FLIES {
            b.pos = l.seat;
            b.fwd = toward(l.seat, st.q);
        }
        b.pos[1] = l.seat[1] - FLYFISH_SINKS;
        let low = Life {
            state: FLYFISH_SHOT,
            ..l.clone()
        };
        // One the world has thrown is on its way to where it was meant for
        let flies = |q: Point| {
            st.cup_flying
                .is_some_and(|c| flat(c.0, q) <= super::LAUNCHER_SAME)
        };
        low.launchers(&b)
            .into_iter()
            .enumerate()
            .filter_map(|(k, cup)| {
                Some((
                    cup.filter(|q| l.bombed[k].is_none() && free(k) && !flies(*q))?,
                    k,
                ))
            })
            .min_by(|a, b| flat(a.0, st.q).total_cmp(&flat(b.0, st.q)))
            .map(|(cup, k)| {
                (
                    cup,
                    k,
                    CUPS_LOW.map(|t| to_shots + t - LOB_LEAVES - LOB_FLIES),
                )
            })
    }

    /// How many of a boss's mouths a bomb of ours is on its way to, or in and yet to go off
    pub fn lobbed(&self, key: Key) -> usize {
        let st = self.state();
        let flies = st
            .own_bombs
            .iter()
            .filter(|b| b.lies.is_none() && b.to.is_some_and(|t| t.0 == key))
            .count();
        let maws = st
            .comers
            .iter()
            .any(|c| c.kind == KIND_MAWS && c.record == key.0 && c.life.swallowed.is_some());
        let cups = st
            .lives
            .iter()
            .filter(|l| l.key == key && l.kind == KIND_FLYFISH);
        flies
            + usize::from(maws)
            + cups
                .flat_map(|l| l.bombed)
                .flatten()
                .filter(|t| *t > st.t)
                .count()
    }

    /// The throw at a mouth from where the feet are and as they go: the camera's point and pitch
    /// and how far off them R may go down, degrees. A lob into a launcher
    /// ([`crate::tactics::throw_into`]), and nearly flat through a Maws's mouth as it opens
    fn throw_at(&self, key: Key, at: Point) -> Option<(Point, f32, f32)> {
        let st = self.state();
        let (q, v) = (st.q, st.vel_was);
        if st
            .lives
            .iter()
            .any(|l| l.key == key && l.kind == KIND_FLYFISH)
        {
            return crate::tactics::throw_into(q, [v[0], 0.0, v[1]], at)
                .map(|(a, p)| (a, p, LOB_AIMED));
        }
        let far = flat(q, at);
        if !(MAWS_FROM[0]..=MAWS_FROM[1]).contains(&far) {
            return None;
        }
        let lift = at[1] + 0.2 * far - q[1] - 1.3;
        let pitch = lift / lift.hypot(far) + 0.07;
        let d = toward(q, at);
        let (along, across) = (v[0] * d[0] + v[1] * d[1], v[1] * d[0] - v[0] * d[1]);
        let (sin, cos) = crate::gun::bomb_lead(pitch, along, across).sin_cos();
        let to = [d[0] * cos + d[1] * sin, d[1] * cos - d[0] * sin];
        Some((
            [q[0] + to[0] * far, at[1], q[2] + to[1] * far],
            pitch,
            MAWS_AIMED,
        ))
    }

    /// Whether a bomb could be thrown for a boss, its launchers' or its rise's time, the tank and an egg in the hands aside
    pub fn lobs(&self, key: Key) -> bool {
        let st = self.state();
        st.lives
            .iter()
            .any(|l| l.key == key && l.kind == KIND_FLYFISH)
            || st.ink >= super::BOMB_INK && !st.holding && self.mouth(key).is_some()
    }

    /// Frames from now between which R is to go down for a bomb into a boss's mouth, and where that is
    pub fn lob_time(&self, key: Key) -> Option<(Point, [i32; 2])> {
        self.mouth(key).map(|m| (m.0, m.2))
    }

    /// The way to where a bomb would go into a boss's mouth, for a net's first tries of it: a launcher near enough and not over the far
    /// west, soon to be low or low, with the tank for one and no egg in the hands; none from where one would go in
    pub fn lob_way(&self, key: Key) -> Option<[f32; 2]> {
        let (at, _, [soonest, latest]) = self.mouth(key)?;
        let st = self.state();
        let far = flat(st.q, at);
        if st.holding
            || st.ink < 0.6
            || soonest > 240
            || latest < 40
            || far > LOB_TRY_FAR
            || at[0] < LOB_TRY_WEST
        {
            return None;
        }
        if self.throw_at(key, at).is_some() || !st.lives.iter().any(|l| l.key == key) {
            return None;
        }
        let d = toward(st.q, at);
        Some(if far > 12.5 { d } else { [-d[0], -d[1]] })
    }

    /// A throw for a boss from here: the camera's point and pitch, the mouth, and whether R may go down now
    pub fn lob_aim(&self, key: Key) -> Option<(Point, f32, Point, bool)> {
        let (at, now) = self.lob_here(key)?;
        let (aim, pitch, _) = self.throw_at(key, at)?;
        Some((aim, pitch, at, now))
    }

    /// The throw into a boss's launcher out of a jump begun now with the stick held along a way, its time and the tank being right: which launcher too
    pub(crate) fn hop_now(
        &self,
        brain: &Brain,
        key: Key,
        way: Option<[f32; 2]>,
    ) -> Option<(hopthrow::Hop, usize)> {
        let st = self.state();
        let free = !st.holding
            && !st.in_air
            && st.jump_to.is_none()
            && st.over.is_none()
            && st.knock.is_none()
            && st.lob.is_none()
            && st.throwing == 0;
        if !free
            || st.ink < super::BOMB_INK
            || st.shot_ago < super::SQUID_AFTER_SHOT
            || !st
                .lives
                .iter()
                .any(|l| l.key == key && l.kind == KIND_FLYFISH)
        {
            return None;
        }
        let (at, k, [soonest, latest]) = self.mouth(key)?;
        // The mouth's times are for R going down for a lob from the ground: when a bomb may be there
        let [first, last] = [soonest, latest].map(|t| t + LOB_LEAVES + LOB_FLIES);
        if last < hopthrow::LEAVES + 10 || first > hopthrow::LEAVES + 80 {
            return None;
        }
        let v = [st.vel_was[0] + st.vel_off[0], st.vel_was[1] + st.vel_off[1]];
        let hop = brain.hop_throw(st.q, v, st.squid, way, at)?;
        (first..=last)
            .contains(&(hopthrow::LEAVES + hop.flies))
            .then_some((hop, k))
    }

    /// A boss's mouth for the page: where it is, and whether a bomb would go into it from here now, from the ground or out of a jump as the feet go
    pub fn lob_point(&self, brain: &Brain, key: Key) -> Option<(Point, bool)> {
        let (at, now) = self.lob_here(key)?;
        let v = self.state().vel_was;
        let way = (v[0].hypot(v[1]) >= LOB_GOING).then(|| toward([0.0; 3], [v[0], 0.0, v[1]]));
        Some((at, now || self.hop_now(brain, key, way).is_some()))
    }

    /// The same from the ground alone
    pub fn lob_here(&self, key: Key) -> Option<(Point, bool)> {
        let (at, _, [soonest, latest]) = self.mouth(key)?;
        let st = self.state();
        let now = soonest <= 0
            && latest >= 0
            && st.ink >= super::BOMB_INK
            && !st.holding
            && self.throw_at(key, at).is_some();
        Some((at, now))
    }

    /// On with a bomb's throw for some frames: the camera to its aim, R down once it is on it with the tank for one, and the bomb off
    /// [`LOB_LEAVES`] later whatever the part is by then
    pub(super) fn lob_goes(&mut self, key: Option<Key>, frames: i32) {
        if let Some(mut l) = self.state_mut().lob.take() {
            let st = self.state_mut();
            st.ring_camera(l.aim, l.pitch, frames);
            l.left -= frames;
            if l.left > 0 {
                st.lob = Some(l);
                return;
            }
            let seed =
                (st.t as u32).wrapping_mul(0x9e37_79b1) ^ u32::from(l.to.0.0) ^ st.q[0].to_bits();
            let mut rng = crate::spawner::Random::init32(seed);
            let [yaw, tilt] =
                crate::spawner::normals(&mut rng).map(|x| (x * LOB_STRAYS).to_radians());
            let a = st.aim_ahead.aim();
            let (sin, cos) = yaw.sin_cos();
            let way = [a[0] * cos - a[2] * sin, a[0] * sin + a[2] * cos];
            let pitch = (st.aim_ahead.aim_pitch().clamp(-1.0, 1.0).asin() + tilt).sin();
            let going = match &st.air {
                Some(a) if l.hops => [a.flat[0], a.up(), a.flat[1]],
                _ => [st.vel_was[0], 0.0, st.vel_was[1]],
            };
            if l.hops {
                // The rest of the flight is the hands' again
                st.row_flight = false;
            }
            if let Some(mut b) = self.bomb_given(way, pitch, going) {
                b.to = Some(l.to);
                self.state_mut().own_bombs.push(b);
            }
            return;
        }
        let Some((at, k, [soonest, latest])) = key.and_then(|key| self.mouth(key)) else {
            return;
        };
        let Some((aim, pitch, aimed)) = key.and_then(|key| self.throw_at(key, at)) else {
            return;
        };
        let st = self.state_mut();
        st.ring_camera(aim, pitch, frames);
        let bearing = st.aim_ahead.bearing_to(toward(st.q, aim));
        let tilt = (pitch - st.aim_ahead.aim_pitch()) * crate::gun::ELEVATION_PER_PITCH;
        if soonest <= 0
            && latest >= 0
            && bearing.abs() <= aimed
            && tilt.abs() <= aimed
            && st.ink >= super::BOMB_INK
            && !st.holding
            && !st.in_air
        {
            let to = (key.unwrap_or_default(), k);
            let v = st.vel_was;
            let way = (v[0].hypot(v[1]) >= LOB_GOING).then(|| toward([0.0; 3], [v[0], 0.0, v[1]]));
            st.lob = Some(Lob {
                to,
                way,
                aim,
                pitch,
                left: LOB_LEAVES,
                hops: false,
            });
        }
    }

    /// B now where a throw out of the jump goes into a boss's launcher: the feet in the air by the game's channels with the stick along the way till the
    /// bomb is off. Where one goes in from the ground too, that first, but with what comes met by the gun
    pub(super) fn hops(&mut self, brain: &Brain, key: Key, way: Option<[f32; 2]>, met: bool) {
        if self.state().lob.is_some() || (!met && self.lob_here(key).is_some_and(|l| l.1)) {
            return;
        }
        let Some((hop, k)) = self.hop_now(brain, key, way) else {
            return;
        };
        let st = self.state_mut();
        let v = [st.vel_was[0] + st.vel_off[0], st.vel_was[1] + st.vel_off[1]];
        st.in_air = true;
        st.fall = -crate::nav::JUMP_RISE;
        st.air = Some(flight::Air::taking_off(v));
        st.b_until = st.t + hopthrow::B_HELD + 1;
        st.row_flight = true;
        st.face = [0.0; 2];
        st.lob = Some(Lob {
            to: (key, k),
            way,
            aim: hop.aim,
            pitch: hop.pitch,
            left: hopthrow::LEAVES,
            hops: true,
        });
    }

    /// A Flyfish of the run's as its row has it: its launchers' HP and places
    pub(super) fn show_flyfish(&self, r: &mut gameplay_data::state::Entity) {
        let st = self.state();
        let key = (r.record, r.activation);
        if let Some(l) = st
            .lives
            .iter()
            .find(|l| l.key == key && l.kind == KIND_FLYFISH)
            && let Some(b) = st.bosses_at.iter().find(|b| b.key == key)
        {
            r.forward = [b.fwd[0], 0.0, b.fwd[1]];
            for (k, cup) in l.launchers(b).into_iter().enumerate() {
                r.hp[k + 1] = if cup.is_some() { FLYFISH_CUP } else { 0 };
                r.hp_max[k + 1] = FLYFISH_CUP;
                if let Some(p) = cup {
                    r.weak[k] = p;
                }
            }
        }
    }
}

/// The row's
pub(super) fn lives_of(w: &World) -> Vec<Life> {
    let q = w.pos();
    w.foes
        .iter()
        .filter(|s| {
            s.alive()
                && matches!(s.raw.kind, KIND_STEELHEAD | KIND_FLYFISH | KIND_DRIZZLER)
                && finite(s.pos)
        })
        .map(|s| {
            let mut l = Life::new(s.key(), s.raw.kind, s.pos);
            l.state = s.raw.behaviour_state;
            l.age = if s.raw.state_time.is_finite() {
                s.raw.state_time.max(0.0)
            } else {
                0.0
            };
            match s.raw.kind {
                KIND_STEELHEAD => {
                    if !matches!(l.state, 1 | 4..=6) {
                        l.state = STEEL_WALK;
                    }
                    l.near = flat(s.pos, q) <= STEEL_IN + 2.5;
                    let f = [s.raw.forward[0], s.raw.forward[2]];
                    if l.state >= 5
                        && l.age >= STEEL_THROWS_AT - BOMB_AIM_HELD
                        && f[0].is_finite()
                        && f[1].is_finite()
                        && f[0].hyp(f[1]) > 0.1
                    {
                        l.throws = Some(unit2(f));
                    }
                }
                KIND_FLYFISH => {
                    if !matches!(l.state, 4..=6) {
                        l.state = 4;
                    }
                    l.cups = [s.raw.hp[1] > 0, s.raw.hp[2] > 0];
                    if l.state == 4 && l.age > l.lasts {
                        l.lasts = 291.0;
                    }
                    l.seat = [s.pos[0], s.pos[1] + l.sunk(), s.pos[2]];
                }
                _ => {}
            }
            l
        })
        .collect()
}

impl Brain {
    /// A boss the run's director made has come out at `t`: its life begins
    pub(super) fn life_begins(&self, st: &mut State, key: Key, kind: u8, pos: Point) {
        if !finite(pos) {
            return;
        }
        if chases(kind) {
            let life = Chase {
                state: 4,
                since: st.t,
                hp: if kind == KIND_MAWS {
                    MAWS_HP
                } else {
                    SCRAPPER_BODY
                },
                plates: SCRAPPER_PLATES,
                hit: i32::MIN,
                swallowed: None,
            };
            let q = st.q;
            st.comers.push(comer(kind, key.0, pos, q, life));
            return;
        }
        if !matches!(kind, KIND_STEELHEAD | KIND_FLYFISH | KIND_DRIZZLER) {
            return;
        }
        let mut l = Life::new(key, kind, pos);
        let ground = |p: Point| self.boss_ground(p);
        let law = match kind {
            KIND_STEELHEAD => Law::Steelhead(Steelhead::of_row(STEEL_WALK, 0.0, false)),
            KIND_DRIZZLER => {
                let to = self.rains_next(pos, st.q, false);
                Law::Drizzler(Drizzler::of_row(RAIN_JUMP, 0.0).flying(pos, to, &ground))
            }
            _ => {
                l.seat = [pos[0], pos[1] + FLYFISH_UP, pos[2]];
                l.flown = 0.0;
                l.lasts = 275.0;
                Law::Held
            }
        };
        if let Some(b) = st.bosses_at.iter_mut().find(|b| b.key == key) {
            b.law = law;
        }
        st.lives.push(l);
    }

    /// Where a Drizzler jumps to next, an estimate of our own: [`RAIN_HOPS`] on toward the feet and a bit to one side of them, nearer
    /// where the stage has no floor there
    fn rains_next(&self, from: Point, feet: Point, left: bool) -> Point {
        let d = toward(from, feet);
        let side = if left { 0.7 } else { -0.7 };
        let d = unit2([d[0] - d[1] * side, d[1] + d[0] * side]);
        [1.0, 0.7, 0.4]
            .into_iter()
            .find_map(|k| {
                let by = RAIN_HOPS * k;
                let p = [from[0] + d[0] * by, from[1], from[2] + d[1] * by];
                Some([p[0], self.boss_ground(p)?, p[2]])
            })
            .unwrap_or(from)
    }

    /// One frame on along the stage's own way to a place, straight where it has none; the way it faces then
    fn walks(
        &self,
        look: &Look,
        kind: u8,
        pos: &mut Point,
        (way, asked): (&mut Vec<Point>, &mut i32),
        to: Point,
        (t, go): (i32, f32),
    ) -> [f32; 2] {
        if t - *asked >= WALK_ASKS {
            *asked = t;
            *way = crate::navtable::loaded(look.w.stage)
                .and_then(|n| {
                    let rules = crate::navtable::Rules::of(kind)?;
                    n.way(*pos, to, look.w.tide, rules)
                })
                .map(|w| w.points)
                .unwrap_or_default();
        }
        while way.first().is_some_and(|p| flat(*p, *pos) < go + 0.05) {
            way.remove(0);
        }
        let next = way.first().copied().unwrap_or(to);
        let d = toward(*pos, next);
        let far = flat(*pos, next).min(go);
        pos[0] += d[0] * far;
        pos[2] += d[1] * far;
        if let Some(g) = self.boss_ground(*pos) {
            pos[1] = g;
        }
        d
    }

    /// A Maws or a Scrapper for the frames of a step up to `t`, the feet at `q`: whether it bites them now
    pub(super) fn chase(&self, look: &Look, c: &mut Comer, q: Point, t: i32, frames: i32) -> bool {
        let mut bites = false;
        for k in 0..frames {
            let now = t - frames + k + 1;
            let age = now - c.life.since;
            let off = flat(c.pos, q);
            if c.kind == KIND_MAWS {
                match c.life.state {
                    4 => {
                        if off > 0.3 {
                            let d = toward(c.pos, q);
                            let go = MAWS_GOES.min(off - 0.3);
                            c.pos[0] += d[0] * go;
                            c.pos[2] += d[1] * go;
                            c.fwd = d;
                            if let Some(g) = self.boss_ground(c.pos) {
                                c.pos[1] = g;
                            }
                        }
                        if off > MAWS_BY || (c.pos[1] - q[1]).abs() > BITE_HIGH {
                            c.life.hit = i32::MIN;
                        } else if c.life.hit == i32::MIN {
                            c.life.hit = now;
                        }
                        if c.life.hit != i32::MIN
                            && now - c.life.hit >= MAWS_WAITS
                            && age >= MAWS_UNDER
                        {
                            c.life.to(5, now);
                        }
                    }
                    5 if age >= MAWS_WINDUP as i32 => {
                        c.life.to(6, now);
                        c.hp = c.life.hp;
                        bites |= off <= MAWS_TAKES;
                    }
                    6 if age < MAWS_SWALLOWS => bites |= off <= MAWS_TAKES,
                    6 if let Some(dies) = c.life.swallowed => {
                        if now >= dies {
                            (c.hp, c.life.hp) = (0.0, 0.0);
                        }
                    }
                    // The gun has it till it is under
                    6 if age >= MAWS_STANDS => c.life.to(8, now),
                    8 if age >= MAWS_DIVES => {
                        c.life.hp = c.hp.min(c.life.hp);
                        c.hp = f32::INFINITY;
                        c.life.to(4, now);
                    }
                    _ => {}
                }
                continue;
            }
            if c.life.state == 6 && off > 0.1 {
                c.fwd = turned(c.fwd, toward(c.pos, q));
            }
            match c.life.state {
                4 => {
                    if off <= c.reach && (c.pos[1] - q[1]).abs() <= BITE_HIGH {
                        if now > c.ram_after {
                            c.life.to(5, now);
                            bites = true;
                        }
                    } else {
                        let go = if age < 30 { 0.6 } else { 1.0 } * SCRAPPER_GOES;
                        let (mut way, _) = c.way.take().unwrap_or_default();
                        let mut asked = c.way_t as i32;
                        c.fwd = self.walks(
                            look,
                            c.kind,
                            &mut c.pos,
                            (&mut way, &mut asked),
                            q,
                            (now, go),
                        );
                        c.way = Some((way, q));
                        c.way_t = asked as f32;
                    }
                }
                5 if age >= SCRAPPER_RAMS => c.life.to(4, now),
                6 if now - c.life.hit >= SCRAPPER_STOPS => {
                    c.life.plates = SCRAPPER_PLATES;
                    c.life.to(4, now);
                }
                7 if age >= SCRAPPER_HELD
                    && (c.life.hit == i32::MIN || now - c.life.hit >= SCRAPPER_HELD) =>
                {
                    c.life.to(8, now)
                }
                8 if age >= SCRAPPER_RIGHTS => {
                    c.life.plates = SCRAPPER_PLATES;
                    c.life.to(4, now);
                }
                _ => {}
            }
        }
        bites
    }

    /// The lives of a step's frames up to the run's: what fell to the gun dies, the rest walk, throw, send and jump
    pub(super) fn lives_go(&self, look: &Look, st: &mut State, step: i32) {
        // A Maws with a bomb of ours gone off in it
        let t = st.t;
        let gone = st
            .comers
            .iter()
            .filter(|c| c.kind == KIND_MAWS && c.life.swallowed.is_some_and(|f| f <= t));
        let gone: Vec<_> = gone.map(|c| (c.record, c.kind, c.pos)).collect();
        st.fell.extend(gone);
        for (record, kind, pos) in core::mem::take(&mut st.fell) {
            if let Some(key) = st
                .bosses_at
                .iter()
                .find(|b| b.key.0 == record)
                .map(|b| b.key)
            {
                st.boss_falls(self, look, key, kind, pos);
            }
        }
        let t = st.t;
        // One dead by another hand (a special, a slam) comes no more
        let dead: Vec<u16> = st
            .comers
            .iter()
            .filter(|c| chases(c.kind))
            .filter(|c| {
                st.bosses_at
                    .iter()
                    .find(|b| b.key.0 == c.record)
                    .is_some_and(|b| st.boss_of(b.key).is_some_and(|x| x.2.is_some()))
            })
            .map(|c| c.record)
            .collect();
        st.comers
            .retain(|c| !(chases(c.kind) && dead.contains(&c.record)));
        for b in st.bosses_at.iter_mut().filter(|b| chases(b.kind)) {
            if let Some(c) = st
                .comers
                .iter()
                .find(|c| c.record == b.key.0 && c.kind == b.kind)
            {
                (b.pos, b.fwd) = (c.pos, c.fwd);
            }
        }
        for c in st.comers.iter().filter(|c| c.kind == KIND_MAWS) {
            if c.life.state == 6
                && t - c.life.since < step.max(1)
                && let Some(paint) = &mut st.paint_run
            {
                paint.enemy(c.life.since.max(0), c.pos, MAWS_PAINT);
            }
        }
        let mut lives = core::mem::take(&mut st.lives);
        lives.retain(|l| st.boss_of(l.key).is_none_or(|b| b.2.is_none()));
        for l in &mut lives {
            let Some(i) = st.bosses_at.iter().position(|b| b.key == l.key) else {
                continue;
            };
            let came = st.bosses_at[i].came;
            let frames = if came > 0 {
                step.min(t - came)
            } else {
                step.max(1)
            };
            let before = st.bosses_at[i].pos;
            for k in 0..frames {
                self.life_goes(look, st, l, i, t - frames + k + 1);
            }
            let by: Point = core::array::from_fn(|j| st.bosses_at[i].pos[j] - before[j]);
            if l.kind == KIND_STEELHEAD
                && by != [0.0; 3]
                && let Some(shot) = st
                    .boss
                    .iter_mut()
                    .chain(st.held.iter_mut().map(|h| &mut h.boss))
                    .find(|s| s.key == l.key)
            {
                *shot = shot.moved(by);
            }
        }
        st.lives = lives;
    }

    fn life_goes(&self, look: &Look, st: &mut State, l: &mut Life, i: usize, now: i32) {
        let q = st.q;
        l.age += 1.0;
        match l.kind {
            KIND_STEELHEAD => {
                let b = &mut st.bosses_at[i];
                let off = flat(b.pos, q);
                match l.state {
                    4 => {
                        l.near = off < if l.near { STEEL_OUT } else { STEEL_IN };
                        if !l.near {
                            let go = if l.age < 30.0 && b.came > 0 { 0.6 } else { 1.0 };
                            b.fwd = self.walks(
                                look,
                                l.kind,
                                &mut b.pos,
                                (&mut l.way, &mut l.asked),
                                q,
                                (now, go * STEEL_GOES),
                            );
                        } else if l.age >= STEEL_WALK_FRAMES && q[1] <= b.pos[1] + STEEL_HIGH {
                            l.to(if off < STEEL_NEAR_THROW { 5 } else { 6 });
                            l.throws = None;
                        }
                    }
                    5 | 6 => {
                        if l.throws.is_none()
                            && l.age >= STEEL_THROWS_AT - BOMB_AIM_HELD
                            && l.age < STEEL_THROWS_AT
                        {
                            let d = toward(b.pos, q);
                            (l.throws, b.fwd) = (Some(d), d);
                        }
                        if l.age == STEEL_THROWS_AT.floor() {
                            let way = l.throws.unwrap_or_else(|| toward(b.pos, q));
                            if let Some(place) = self.bomb_lands(b.pos, way, l.state == 5) {
                                let due =
                                    now as f32 + danger::BOMB_FLIGHT + danger::BOMB_LANDED_FRAMES;
                                st.thrown.push((place, due, b_from(st.bosses_at[i].pos)));
                            }
                        }
                        if l.age >= STEEL_THROW_FRAMES {
                            l.to(4);
                        }
                    }
                    _ => {}
                }
                let b = &mut st.bosses_at[i];
                let out = matches!(b.law, Law::Steelhead(s) if s.state == l.state && s.out());
                b.law = Law::Steelhead(Steelhead::of_row(l.state, l.age, out));
            }
            KIND_FLYFISH => {
                for (cup, dies) in l.cups.iter_mut().zip(&mut l.bombed) {
                    if dies.is_some_and(|t| now >= t) {
                        (*cup, *dies) = (false, None);
                    }
                }
                if l.cups == [false; 2] {
                    st.fell.push((l.key.0, l.kind, st.bosses_at[i].pos));
                    return;
                }
                if l.state == 4 {
                    let b = &mut st.bosses_at[i];
                    b.fwd = toward(b.pos, q);
                }
                if l.flown < FLYFISH_FLIES {
                    l.flown += 1.0;
                    let (u, up) = (l.flown / FLYFISH_FLIES, (l.flown / 40.0).min(1.0));
                    let b = &mut st.bosses_at[i];
                    b.pos = [
                        l.from[0] + (l.seat[0] - l.from[0]) * u,
                        l.from[1] + (l.seat[1] - l.from[1]) * up,
                        l.from[2] + (l.seat[2] - l.from[2]) * u,
                    ];
                }
                match l.state {
                    4 if l.age >= l.lasts => {
                        l.lasts = FLYFISH_MOVES_FRAMES;
                        l.to(FLYFISH_SHOT);
                    }
                    FLYFISH_SHOT => {
                        let sends = SALVO_LEFT
                            .iter()
                            .map(|s| (*s, l.cups[0]))
                            .chain(SALVO_RIGHT.iter().map(|s| (*s, l.cups[1])))
                            .any(|(s, cup)| cup && l.age == s.floor());
                        if sends && st.missiles_n < MISSILES_KEPT {
                            let fixes_at = now as f32 + MISSILE_FIXED_AFTER;
                            st.missiles[st.missiles_n] = Missile {
                                fixes_at,
                                lands_at: fixes_at + MISSILE_LANDS_AFTER,
                                place: None,
                                from: None,
                            };
                            st.missiles_n += 1;
                        }
                        if l.age >= FLYFISH_SHOTS {
                            l.to(FLYFISH_AFTER);
                        }
                    }
                    FLYFISH_AFTER if l.age >= FLYFISH_AFTER_FRAMES => l.to(4),
                    _ => {}
                }
                if l.flown >= FLYFISH_FLIES {
                    st.bosses_at[i].pos[1] = l.seat[1] - l.sunk();
                }
                st.bosses_at[i].law = Law::Round {
                    state: l.state,
                    age: l.age,
                };
            }
            _ => {
                let b = &mut st.bosses_at[i];
                let Law::Drizzler(d) = b.law else { return };
                // Two shots a stand, then a jump to another
                if l.state == RAIN_SHOT && d.state == RAIN_AIM {
                    l.shots += 1;
                    if l.shots >= 2 {
                        let ground = |p: Point| self.boss_ground(p);
                        let left = (now / 7 + i32::from(l.key.0)) % 2 == 0;
                        let to = self.rains_next(b.pos, q, left);
                        b.law = Law::Drizzler(
                            Drizzler::of_row(RAIN_JUMP, 0.0).flying(b.pos, to, &ground),
                        );
                        l.shots = 0;
                    }
                }
                if let Law::Drizzler(d) = b.law {
                    let landed = l.state == RAIN_JUMP && d.state == RAIN_LANDED;
                    l.state = d.state;
                    let at = b.pos;
                    if landed && let Some(paint) = &mut st.paint_run {
                        paint.enemy(now, at, LANDS_PAINT);
                    }
                }
            }
        }
    }
}

/// Where a Steelhead's bomb leaves it
fn b_from(p: Point) -> Point {
    [p[0], p[1] + 5.0, p[2]]
}

/// How often a walker's way is asked for again
const WALK_ASKS: i32 = 40;
