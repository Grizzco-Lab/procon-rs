//! A Stinger's beam as a look ahead meets it: its tower climbs to its place, takes aim, and turns its beam after where the feet were half a
//! second before, two degrees a frame at the most. How it moves and what its beam takes are as we measured them.

pub(crate) mod pots;

use crate::geom::{Hyp, finite, unit2, unit3};
use crate::world::{Foe, KIND_STINGER, World};

/// Its states: coming up, between that and its walk, walking, taking aim and firing
pub const RISING: u8 = 4;
pub(crate) const BETWEEN: u8 = 0;
pub const WALKING: u8 = 5;
pub(crate) const SEARCH: u8 = 6;
pub const SHOT: u8 = 7;
/// The frames it takes aim for
pub(crate) const SEARCH_FRAMES: i32 = 150;
/// The frames of the shot before its charge, and of the charge before the beam hurts
const CHARGES: i32 = 58;
const SHOOTS: i32 = 34;
/// The frames from the charge to the beam's end
pub(crate) const DURATION: i32 = 300;
/// The age a shot is over at
pub(crate) const SHOT_OVER: i32 = CHARGES + DURATION;
/// The most a beam turns a frame, and the share of that it takes
const TURN: f32 = 2.0 * core::f32::consts::PI / 180.0;
const BLEND: f32 = 0.2;
/// It goes for where the feet were so many frames before
pub(crate) const RING: usize = 30;
/// The beam's radius, and a kid's and a squid's body to it: a radius, from how high over the feet and to where
pub const BEAM_RADIUS: f32 = 0.7;
pub const BULLET: (f32, f32, f32) = (0.35, 0.35, 1.3);
pub const SQUID: (f32, f32, f32) = (0.45, 0.35, 0.35);
/// What it takes a frame
pub(crate) const BEAM_HP: f32 = 10.0;
/// How high over the feet it aims at a kid and at a squid
pub(crate) const LOCATOR: f32 = 0.65;
pub(crate) const LOCATOR_SQUID: f32 = 0.325;
/// The tower sways with this period, frames
const SWAY: i32 = 120;
/// The shot's age its recoil is over at
const RECOILED: i32 = 95;
/// The height the aim is taken from over the top pot, in the recoil and after
const EYE: [f32; 2] = [1.66, 1.34];
/// The muzzle over the top pot in the frame of the aim's flat way, across it, up and along it: each at a level aim and by the aim's pitch, in
/// the recoil and after
const MUZZLE: [[(f32, f32); 3]; 2] = [
    [(-0.2, 0.0), (2.1, 1.8), (3.1, 0.7)],
    [(0.2, 0.0), (1.0, 1.5), (3.75, 1.0)],
];
/// Frames a tower's pots stand unchanged before its sway is kept: what is over a lost pot falls
const SETTLED: i32 = 45;
/// The pots of a tower, and a pot's HP
pub(crate) const POTS: usize = 7;
pub(crate) const POT_HP: i32 = 600;
/// Its frames from its first alive to its walk
pub const RISE_FRAMES: i32 = 107;
/// How far off the line along its facing the place a walking Stinger goes to may be
const TOWER_OFF_FACING: f32 = 1.0;
/// Its walk's pace, units a frame along the ground, which it gets to by so much a frame
pub const WALK_SPEED: f32 = 0.077;
const WALK_SPEEDS_UP: f32 = 0.006;
/// It takes aim from this near its place, flat
const SEARCH_WITHIN: f32 = 0.3;
/// The most frames a walk is followed for
const WALK_MOST: i32 = 600;
/// The ground's slope under a walk is had over this either way: the grid's cells take a ramp in steps
const SLOPE_OVER: f32 = 1.0;
/// How near a tower's place a Stinger stands to have it
const AT_TOWER: f32 = 1.5;
/// The most salvos a look has at once
pub(crate) const SALVOS: usize = 3;

/// The HP of a Stinger's pots from the bottom up
fn pots(s: &Foe) -> [i32; POTS] {
    let (a, b) = (&s.raw.hp, &s.raw.hp_past);
    core::array::from_fn(|i| if i < a.len() { a[i] } else { b[i - a.len()] })
}

/// How high the pot of a rank is over its Stinger's feet, the tower upright
pub(crate) fn pot_up(rank: usize) -> f32 {
    1.12 + 1.59 * rank as f32
}

/// What is kept of a Stinger from row to row: which of its pots stood and since when, and where its living pots were from it by the sway's
/// phase, from the bottom up
#[derive(Clone, Debug)]
struct Tower {
    key: (u16, u16),
    up: u8,
    since: i32,
    sway: Vec<[Option<[f32; 3]>; POTS]>,
}

/// What the looks need of the rows before: the Stingers' sway, and where the feet were over the last [`RING`] frames
#[derive(Clone, Debug, Default)]
pub struct Towers {
    towers: Vec<Tower>,
    locs: Vec<(i32, [f32; 3])>,
    /// The rows seen
    seen: u64,
}

/// Where a Stinger aims, over the feet
pub fn locator(w: &World) -> f32 {
    if w.squid() { LOCATOR_SQUID } else { LOCATOR }
}

impl Towers {
    /// A row seen
    pub fn see(&mut self, w: &World) {
        self.seen += 1;
        let now = w.f as i32;
        let q = w.pos();
        if self.locs.last().is_some_and(|l| l.0 > now) {
            self.locs.clear();
            self.towers.clear();
        }
        self.locs.retain(|l| l.0 != now && now - l.0 <= 80);
        self.locs.push((now, [q[0], q[1] + locator(w), q[2]]));
        let up = |s: &Foe| s.raw.kind == KIND_STINGER && s.alive();
        self.towers
            .retain(|t| w.foes.iter().any(|s| s.key() == t.key && up(s)));
        for s in w.foes.iter().filter(|s| up(s)) {
            let mask = pots(s)
                .iter()
                .enumerate()
                .fold(0u8, |m, (i, hp)| m | (u8::from(*hp > 0) << i));
            let i = match self.towers.iter().position(|t| t.key == s.key()) {
                Some(i) => i,
                None => {
                    self.towers.push(Tower {
                        key: s.key(),
                        up: mask,
                        since: now - SETTLED,
                        sway: vec![[None; POTS]; SWAY as usize],
                    });
                    self.towers.len() - 1
                }
            };
            let t = &mut self.towers[i];
            if t.up != mask {
                t.up = mask;
                t.since = now;
            }
            if now - t.since < SETTLED {
                continue;
            }
            let at = &mut t.sway[now.rem_euclid(SWAY) as usize];
            for (slot, i) in (0..POTS).filter(|i| mask >> i & 1 == 1).enumerate() {
                let p = s.raw.weak[i];
                if finite(p) {
                    at[slot] = Some(core::array::from_fn(|k| p[k] - s.pos[k]));
                }
            }
        }
    }

    /// What the salvos of a row are worked out from, as a number: they are worked out once a row
    pub fn fingerprint(&self, w: &World) -> u64 {
        use core::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        (self.seen, w.f, w.tide, w.me.slot).hash(&mut h);
        for s in w.foes.iter().filter(|s| s.raw.kind == KIND_STINGER) {
            let r = &s.raw;
            (
                r.record,
                r.generation,
                r.behaviour_state,
                r.target,
                r.hp,
                r.hp_past,
            )
                .hash(&mut h);
            for x in core::iter::once(&r.state_time)
                .chain(&s.pos)
                .chain(&r.forward)
                .chain(r.weak.iter().flatten())
            {
                x.to_bits().hash(&mut h);
            }
        }
        h.finish()
    }

    /// Where the locator was at the frames back from now, `0` now to `RING - 1`
    fn locs_back(&self, now: i32) -> Option<[[f32; 3]; RING]> {
        let mut out = [[0.0; 3]; RING];
        for (back, o) in out.iter_mut().enumerate() {
            let f = now - back as i32;
            *o = self
                .locs
                .iter()
                .rev()
                .find(|l| l.0 <= f)
                .or(self.locs.first())?
                .1;
        }
        Some(out)
    }

    /// The salvos that may take the feet within a look of `horizon` frames: each Stinger's that is after this player and fires, or will before
    /// the look's end
    pub fn salvos(&self, w: &World, horizon: i32) -> Vec<Salvo> {
        w.foes
            .iter()
            .filter(|s| {
                s.raw.kind == KIND_STINGER
                    && s.alive()
                    && s.raw.target == w.me.slot as i8
                    && s.raw.state_time.is_finite()
            })
            .filter_map(|s| {
                let age = match s.raw.behaviour_state {
                    SHOT => s.raw.state_time as i32,
                    SEARCH => s.raw.state_time as i32 - SEARCH_FRAMES,
                    _ => return None,
                };
                (age + horizon > CHARGES + SHOOTS)
                    .then(|| self.salvo(s, age, w.f as i32, horizon))
                    .flatten()
            })
            .take(SALVOS)
            .collect()
    }

    fn salvo(&self, s: &Foe, age: i32, now: i32, horizon: i32) -> Option<Salvo> {
        let hp = pots(s);
        let n = hp.iter().filter(|h| **h > 0).count();
        let top = (0..POTS).rev().find(|i| hp[*i] > 0)?;
        let top_now = Some(s.raw.weak[top]).filter(|p| finite(*p))?;
        let tower = self.towers.iter().find(|t| t.key == s.key());
        let sway = |u: i32| {
            tower.and_then(|t| t.sway[(now + u).rem_euclid(SWAY) as usize][n.checked_sub(1)?])
        };
        let here = sway(0);
        // What is over a pot just lost is falling: to where its slot's pots stood
        let falling = tower.is_some_and(|t| now - t.since < SETTLED);
        let steps = (1..=horizon)
            .map(|u| SalvoStep {
                top: match (here, sway(u)) {
                    (_, Some(b)) if falling => core::array::from_fn(|k| s.pos[k] + b[k]),
                    (Some(a), Some(b)) => core::array::from_fn(|k| top_now[k] + b[k] - a[k]),
                    _ => top_now,
                },
                age: age + u,
            })
            .collect();
        Some(Salvo {
            came: None,
            record: s.raw.record,
            actor: s.pos,
            steps,
        })
    }

    /// The beams as a look begins
    pub fn beams(&self, w: &World) -> Beams {
        let mut locs = [w.pos(); RING];
        if let Some(back) = self.locs_back(w.f as i32) {
            for (i, p) in back.into_iter().enumerate() {
                locs[(RING - i) % RING] = p;
            }
        }
        Beams {
            t: 0,
            feet: w.pos(),
            locs,
            aims: [None; SALVOS],
        }
    }
}

/// A Stinger before it takes aim: its record, the frames till it does, where it will stand, its top pot there, and in a look the frame it
/// comes out at
#[derive(Clone, Copy, Debug)]
pub struct Coming {
    pub record: u16,
    pub search_in: i32,
    pub actor: [f32; 3],
    pub top: [f32; 3],
    pub came: Option<i32>,
}

impl Coming {
    /// One that comes out or stands at `at`, `rises` frames before it walks to `to`, `pots` of its pots standing
    pub fn new(
        record: u16,
        at: [f32; 3],
        (rises, k): (i32, f32),
        to: [f32; 3],
        pots: usize,
        ground: &dyn Fn([f32; 3]) -> Option<f32>,
    ) -> Self {
        let (walks, actor) = walk_to(at, k, to, ground);
        let up = pot_up(pots.saturating_sub(1));
        Self {
            record,
            search_in: rises + walks,
            actor,
            top: [actor[0], actor[1] + up, actor[2]],
            came: None,
        }
    }

    /// Its salvo, for a look of `horizon` frames, if it fires in it
    pub fn salvo(&self, horizon: i32) -> Option<Salvo> {
        let age = -(self.search_in + SEARCH_FRAMES);
        (age + horizon > CHARGES + SHOOTS).then(|| Salvo {
            came: self.came,
            record: self.record,
            actor: self.actor,
            steps: (1..=horizon)
                .map(|u| SalvoStep {
                    top: self.top,
                    age: age + u,
                })
                .collect(),
        })
    }
}

/// A Stinger's walk straight from `from` to `to`, `k` frames into it, on `ground`, the stage's height under a place: the frames it takes and
/// where it stops
pub fn walk_to(
    from: [f32; 3],
    k: f32,
    to: [f32; 3],
    ground: &dyn Fn([f32; 3]) -> Option<f32>,
) -> (i32, [f32; 3]) {
    let way = unit2([to[0] - from[0], to[2] - from[2]]);
    let (mut at, mut k, mut u) = (from, if k.is_finite() { k } else { 99.0 }, 0);
    while (at[0] - to[0]).hypot(at[2] - to[2]) >= SEARCH_WITHIN && u < WALK_MOST {
        u += 1;
        k += 1.0;
        at = walk_step(at, k, way, ground);
    }
    (u, at)
}

/// A frame of a Stinger's walk along the flat `way`, the `k`th
pub fn walk_step(
    at: [f32; 3],
    k: f32,
    way: [f32; 2],
    ground: &dyn Fn([f32; 3]) -> Option<f32>,
) -> [f32; 3] {
    let step = (WALK_SPEEDS_UP * (k - 1.0)).clamp(0.0, WALK_SPEED);
    // The ground's slope where it is, over [`SLOPE_OVER`] either way: the grid's cells make a ramp a stair
    let along = |d: f32| ground([at[0] + way[0] * d, at[1], at[2] + way[1] * d]);
    let slope = match (along(SLOPE_OVER), along(-SLOPE_OVER)) {
        (Some(a), Some(b)) => (a - b) / (2.0 * SLOPE_OVER),
        _ => 0.0,
    };
    let flat = step / (1.0 + slope * slope).sqrt();
    let next = [at[0] + way[0] * flat, at[1], at[2] + way[1] * flat];
    [next[0], ground(next).unwrap_or(at[1]), next[2]]
}

/// Whether a Stinger is where it takes aim from
pub fn walked_to(at: [f32; 3], to: [f32; 3]) -> bool {
    (at[0] - to[0]).hypot(at[2] - to[2]) < SEARCH_WITHIN
}

/// The place a walking Stinger walks to, the nearest ahead of it on the line along its facing, and how far that is
pub fn tower_ahead(s: &Foe, towers: &[[f32; 3]]) -> Option<([f32; 3], f32)> {
    let f = unit2([s.raw.forward[0], s.raw.forward[2]]);
    towers
        .iter()
        .copied()
        .filter_map(|t| {
            let (dx, dz) = (t[0] - s.pos[0], t[2] - s.pos[2]);
            let along = dx * f[0] + dz * f[1];
            let off = (-dx * f[1] + dz * f[0]).abs();
            (along > 0.0 && off <= TOWER_OFF_FACING).then_some((t, along))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// A Stinger still coming up or walking to its place among `towers`, those another stands at (`occupied`) left out
pub fn on_its_way(
    s: &Foe,
    towers: &[[f32; 3]],
    occupied: &[[f32; 3]],
    points: &[[f32; 3]],
    ground: &dyn Fn([f32; 3]) -> Option<f32>,
) -> Option<Coming> {
    if !(s.alive() && s.raw.kind == KIND_STINGER && s.raw.state_time.is_finite()) {
        return None;
    }
    let k = s.raw.state_time;
    let (to, rises, k) = match s.raw.behaviour_state {
        WALKING => (tower_ahead(s, towers)?.0, 0, k),
        RISING | BETWEEN => {
            let others: Vec<[f32; 3]> = occupied
                .iter()
                .copied()
                .filter(|o| crate::geom::dist(*o, s.pos) > 0.01)
                .collect();
            let rises = if s.raw.behaviour_state == RISING {
                (RISE_FRAMES - k as i32).max(0)
            } else {
                1
            };
            (tower_for(s.pos, towers, &others, points)?, rises, 0.0)
        }
        _ => return None,
    };
    let stand = pots(s).iter().filter(|h| **h > 0).count();
    Some(Coming::new(
        s.raw.record,
        s.pos,
        (rises, k),
        to,
        stand,
        ground,
    ))
}

/// A place in an actor's frame (across, up, ahead) in the world, the actor at `at` facing `fwd` flat
pub fn in_world(at: [f32; 3], fwd: [f32; 2], local: [f32; 3]) -> [f32; 3] {
    [
        at[0] + local[0] * fwd[1] + local[2] * fwd[0],
        at[1] + local[1],
        at[2] - local[0] * fwd[0] + local[2] * fwd[1],
    ]
}

/// The place a Stinger that came out at `at` walks to: of `towers` those no other has (`occupied`), the first whose nearest point of `points` is
/// nearest where it came out
pub fn tower_for(
    at: [f32; 3],
    towers: &[[f32; 3]],
    occupied: &[[f32; 3]],
    points: &[[f32; 3]],
) -> Option<[f32; 3]> {
    let d2 = |a: [f32; 3], b: [f32; 3]| {
        (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
    };
    let cached = |t: [f32; 3]| {
        points
            .iter()
            .copied()
            .fold(None, |best: Option<[f32; 3]>, p| match best {
                Some(b) if d2(b, t) <= d2(p, t) => Some(b),
                _ => Some(p),
            })
    };
    let mut best: Option<([f32; 3], f32)> = None;
    for t in towers {
        if occupied.iter().any(|o| d2(*o, *t) < AT_TOWER * AT_TOWER) {
            continue;
        }
        let Some(c) = cached(*t) else {
            continue;
        };
        let d = d2(c, at);
        if best.is_none_or(|b| d < b.1) {
            best = Some((*t, d));
        }
    }
    best.map(|b| b.0)
}

/// A salvo from a look's start on, what of it the feet do not change
#[derive(Clone, Debug)]
pub struct Salvo {
    /// The frame its Stinger comes out at, where it is not there yet
    pub(crate) came: Option<i32>,
    pub(crate) record: u16,
    pub(crate) actor: [f32; 3],
    steps: Vec<SalvoStep>,
}

impl Salvo {
    /// Its top pot's place and its shot's age a frame of the look, 1 the next
    pub fn at(&self, u: i32) -> Option<([f32; 3], i32)> {
        let s = self.steps.get(usize::try_from(u - 1).ok()?)?;
        Some((s.top, s.age))
    }
}

/// The top pot's place at a frame, and how long the shot has gone on, less than 0 before it
#[derive(Clone, Copy, Debug)]
struct SalvoStep {
    top: [f32; 3],
    age: i32,
}

/// The beams in a look's state: how far they have gone, where the feet were then, where they were over the last [`RING`] frames, and each
/// salvo's direction
#[derive(Clone, Copy, Debug)]
pub struct Beams {
    t: i32,
    feet: [f32; 3],
    locs: [[f32; 3]; RING],
    aims: [Option<[f32; 3]>; SALVOS],
}

impl Beams {
    /// A salvo's place taken by another
    pub(crate) fn anew(&mut self, i: usize) {
        self.aims[i] = None;
    }

    /// On to the look's frame `t`, the feet going evenly to `q`, a squid or a kid, with a salvo's Stinger gone by `gone`: how many updates of
    /// a beam they were in
    pub fn go(
        &mut self,
        salvos: &[Salvo],
        t: i32,
        q: [f32; 3],
        loc: f32,
        gone: &dyn Fn(&Salvo) -> bool,
    ) -> u32 {
        self.go_with(salvos, t, q, loc, gone, |_, _, _, _| {})
    }

    /// Also visit each firing ray, including those that never touch the player.
    /// Called with the salvo's number, the frame, the muzzle and the direction.
    pub(crate) fn go_with(
        &mut self,
        salvos: &[Salvo],
        t: i32,
        q: [f32; 3],
        loc: f32,
        gone: &dyn Fn(&Salvo) -> bool,
        mut ray: impl FnMut(usize, i32, [f32; 3], [f32; 3]),
    ) -> u32 {
        let (from, from_t, frames) = (self.feet, self.t, t - self.t);
        if frames <= 0 {
            return 0;
        }
        let gone: [bool; SALVOS] = core::array::from_fn(|i| salvos.get(i).is_none_or(gone));
        let body = if loc < 0.5 { SQUID } else { BULLET };
        let mut hits = 0;
        for u in from_t + 1..=t {
            let k = (u - from_t) as f32 / frames as f32;
            let feet: [f32; 3] = core::array::from_fn(|i| from[i] + (q[i] - from[i]) * k);
            let slot = u.rem_euclid(RING as i32) as usize;
            // The oldest point before this update's is put in
            let old = self.locs[slot];
            for (i, s) in salvos.iter().enumerate().take(SALVOS) {
                let Some(step) = s.steps.get(u as usize - 1).filter(|_| !gone[i]) else {
                    continue;
                };
                let on = step.age - CHARGES;
                if on <= 0 || on > DURATION {
                    continue;
                }
                let late = usize::from(step.age > RECOILED);
                let eye = [s.actor[0], step.top[1] + EYE[late], s.actor[2]];
                let before = self.aims[i]
                    .unwrap_or_else(|| unit3(core::array::from_fn(|k| old[k] - eye[k])));
                let aim = turned(before, old, eye);
                self.aims[i] = Some(aim);
                if on >= SHOOTS {
                    let from = muzzle(step.top, aim, late);
                    ray(i, u, from, aim);
                    if ray_gap(from, aim, feet, body) <= BEAM_RADIUS {
                        hits += 1;
                    }
                }
            }
            self.locs[slot] = [feet[0], feet[1] + loc, feet[2]];
        }
        self.t = t;
        self.feet = q;
        hits
    }
}

/// One frame of a beam's direction: toward where the feet were at most 2 degrees, and 0.2 of the way
fn turned(aim: [f32; 3], old: [f32; 3], eye: [f32; 3]) -> [f32; 3] {
    let want = unit3(core::array::from_fn(|k| old[k] - eye[k]));
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = [
        aim[1] * want[2] - aim[2] * want[1],
        aim[2] * want[0] - aim[0] * want[2],
        aim[0] * want[1] - aim[1] * want[0],
    ];
    let (len, along) = (dot(cross, cross).sqrt(), dot(aim, want));
    if len <= 1e-13 {
        return aim;
    }
    let turned: [f32; 3] = if along > 0.0 && len <= along * TURN.tan() {
        // The whole way there, at the length it had
        let size = dot(aim, aim).sqrt();
        want.map(|x| x * size)
    } else {
        let axis = cross.map(|x| x / len);
        let side = [
            axis[1] * aim[2] - axis[2] * aim[1],
            axis[2] * aim[0] - axis[0] * aim[2],
            axis[0] * aim[1] - axis[1] * aim[0],
        ];
        let (sn, cs) = TURN.sin_cos();
        core::array::from_fn(|k| aim[k] * cs + side[k] * sn)
    };
    core::array::from_fn(|k| aim[k] + BLEND * (turned[k] - aim[k]))
}

/// Where the beam begins, over the top pot's place
pub fn muzzle(top: [f32; 3], aim: [f32; 3], late: usize) -> [f32; 3] {
    let len = aim[0].hyp(aim[2]).max(1e-6);
    let f = [aim[0] / len, aim[2] / len];
    let pitch = aim[1].atan2(len);
    let [x, y, z] = MUZZLE[late].map(|(level, by)| level + by * pitch);
    [
        top[0] + x * f[1] + z * f[0],
        top[1] + y,
        top[2] - x * f[0] + z * f[1],
    ]
}

/// How far a body over the feet is from a ray's line, its radius taken off
pub fn ray_gap(o: [f32; 3], d: [f32; 3], q: [f32; 3], body: (f32, f32, f32)) -> f32 {
    let (r, from, to) = body;
    let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-9);
    let d = d.map(|x| x / n);
    // The nearest place of the body's upright axis: the least of a quadratic in its height, held to its ends
    let p = [q[0] - o[0], q[1] + from - o[1], q[2] - o[2]];
    let pd = p[0] * d[0] + p[1] * d[1] + p[2] * d[2];
    let flat = 1.0 - d[1] * d[1];
    let y = if flat > 1e-6 {
        ((pd * d[1] - p[1]) / flat).clamp(0.0, to - from)
    } else {
        0.0
    };
    let p = [p[0], p[1] + y, p[2]];
    let along = (p[0] * d[0] + p[1] * d[1] + p[2] * d[2]).max(0.0);
    let off: f32 = (0..3).map(|k| (p[k] - d[k] * along).powi(2)).sum();
    off.sqrt() - r
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A direction far off its target turns 2 degrees and takes a fifth of it, and on its target it stays
    #[test]
    fn a_beam_turns_a_fifth_of_two_degrees() {
        let a = turned([0.0, 0.0, 1.0], [10.0, 0.0, 0.0], [0.0; 3]);
        assert!((a[0] - 0.2 * TURN.sin()).abs() < 1e-6, "{a:?}");
        let a = turned([0.0, 0.0, 1.0], [0.0, 0.0, 10.0], [0.0; 3]);
        assert_eq!(a, [0.0, 0.0, 1.0]);
    }

    /// A ray past a body's middle is as far off it as its least distance from the body's axis
    #[test]
    fn a_rays_gap_is_from_the_bodys_axis() {
        let g = ray_gap([0.0, 1.0, -10.0], [0.0, 0.0, 1.0], [2.0, 0.0, 0.0], BULLET);
        assert!((g - 1.65).abs() < 1e-5, "{g}");
        // Over its top
        let g = ray_gap([0.0, 3.0, -10.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0], BULLET);
        assert!((g - (1.7 - 0.35)).abs() < 1e-5, "{g}");
    }

    /// A Stinger's walk speeds up by 0.006 an update to 0.077 in space along the ground and searches from the update it is within 0.3 of
    /// its point: on the level from a stand, and up a ramp at its flat 0.069, as the rows have it
    #[test]
    fn a_walking_stinger_goes_at_its_pace_along_the_ground_and_searches_within_its_reach_of_the_point()
     {
        let level = |_: [f32; 3]| Some(17.0);
        let (u, at) = walk_to([0.0, 17.0, 0.0], 0.0, [10.0, 17.0, 0.0], &level);
        // 0.468 over its first 13 updates, then 0.077 an update to within 0.3
        let gone = 10.0 - at[0];
        assert!(
            (SEARCH_WITHIN - WALK_SPEED..SEARCH_WITHIN).contains(&gone),
            "{at:?}"
        );
        assert!((132..=135).contains(&u), "{u}");
        // Already at its pace, up a slope of a half
        let ramp = |p: [f32; 3]| Some(10.0 + 0.5 * p[0]);
        let (u, at) = walk_to([0.0, 10.0, 0.0], 50.0, [6.9, 13.45, 0.0], &ramp);
        assert!((6.9 - at[0]) < SEARCH_WITHIN, "{at:?}");
        let flat = WALK_SPEED / 1.25f32.sqrt();
        assert!(
            (u - ((6.9 - SEARCH_WITHIN) / flat).ceil() as i32).abs() <= 1,
            "{u}"
        );
    }

    /// A Stinger goes to the first free place whose nearest point is the one it came out at
    #[test]
    fn a_stinger_goes_to_a_free_place_by_the_point_it_came_out_at() {
        let came = [-15.0, 12.6, 12.8];
        let points = [[0.0, 10.0, 0.0], came, [-30.0, 15.0, 0.0]];
        let towers = [[-28.0, 15.0, 1.0], [-17.5, 17.1, 3.0], [-16.0, 17.0, 6.0]];
        assert_eq!(tower_for(came, &towers, &[], &points), Some(towers[1]));
        assert_eq!(
            tower_for(came, &towers, &[towers[1]], &points),
            Some(towers[2])
        );
        assert_eq!(tower_for(came, &towers, &towers, &points), None);
    }

    /// A Stinger on its way takes aim where its walk ends, one still coming up later by what is left of that
    #[test]
    fn a_stinger_on_its_way_fires_after_its_walk() {
        use crate::world::testing::{player, row, salmonid};
        let mut e = salmonid(KIND_STINGER, [0.0, 17.0, 10.0], 600);
        e.behaviour_state = WALKING;
        e.state_time = 0.0;
        e.forward = [0.0, 0.0, -1.0];
        let w = crate::world::Tracker::default()
            .see(&row(100, player([10.0, 15.5, 0.0]), vec![e]))
            .unwrap();
        let mut s = w.foes[0].clone();
        let towers = [[0.3, 17.0, 0.0], [5.0, 17.0, 0.0], [0.0, 17.0, 20.0]];
        let points = [[0.0, 17.0, 10.0]];
        let level = |_: [f32; 3]| Some(17.0);
        let way = |s: &Foe, towers: &[[f32; 3]]| on_its_way(s, towers, &[], &points, &level);
        let c = way(&s, &towers).unwrap();
        assert!((120..150).contains(&c.search_in), "{}", c.search_in);
        assert!(c.salvo(200).is_none() && c.salvo(700).is_some());
        assert!(way(&s, &towers[1..]).is_none());
        s.raw.behaviour_state = RISING;
        s.raw.state_time = 7.0;
        let up = way(&s, &towers[..1]).unwrap();
        assert_eq!(up.search_in, c.search_in + RISE_FRAMES - 7);
        s.raw.behaviour_state = SEARCH;
        assert!(way(&s, &towers).is_none());
    }
}
