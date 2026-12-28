//! A Splattershot's shot: where it starts and its direction from the aim, its spread, the motion
//! it takes from the feet, and its flight and damage by age.
use crate::geom::Hyp;
use crate::gun::{
    BRAKE_CAP, BRAKE_ENDS_ALONG, BRAKE_ENDS_Y, BRAKE_GRAVITY, BRAKE_KEEP, BRAKE_MOST, FREE_GRAVITY,
    FREE_KEEP, STRAIGHT_FRAMES,
};

/// Degrees to radians
const RAD: f32 = core::f32::consts::PI / 180.0;
/// The Splattershot's spread, as measured over some 10,000 of its shots: the most a shot is turned
/// standing and jumping, degrees; the bias, the share of that which half of the shots stay within,
/// at the least and right after a jump; and the frames a jump's part takes to wear off
const STAND_SWERVE: f32 = 4.9;
const JUMP_SWERVE: f32 = 12.0;
const STAND_BIAS_MIN: f32 = 0.01;
const JUMP_BIAS_MAX: f32 = 0.4;
const JUMP_FRAMES: f32 = 45.0;
/// The launch: its speed, units a frame, and how much of the feet's motion a shot takes along: of
/// that across the aim, of that along it, and of a rise (of a fall none)
const LAUNCH_SPEED: f32 = 2.27;
const TAKES_ACROSS: f32 = 0.4;
const TAKES_ALONG: f32 = 2.0;
const TAKES_RISE: f32 = 1.0;
/// Where a shot starts: this far over the feet, to the aim's right and ahead along it, and
/// higher by this much of how far the aim points down
const MUZZLE_UP: f32 = crate::gun::MUZZLE_UP;
const MUZZLE_RIGHT: f32 = crate::gun::MUZZLE_RIGHT;
const MUZZLE_AHEAD: f32 = 0.18;
const MUZZLE_HIGHER: f32 = 0.6;

fn unit(v: [f32; 3]) -> [f32; 3] {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if n > 1e-9 {
        [v[0] / n, v[1] / n, v[2] / n]
    } else {
        v
    }
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn add(a: [f32; 3], b: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
}

/// The shot's elevation, radians, for the aim's pitch: a cubic through where shots went, within 0.2
/// degrees of them from 0.45 down to all the way up
pub fn pitch_radians(p: f32) -> f32 {
    (5.0 + 73.5 * p - 3.6 * p * p * p) * RAD
}

/// The nominal direction from the aim's flat way and its pitch
pub fn nominal(aim: [f32; 3], pitch: f32) -> [f32; 3] {
    let h = unit([aim[0], 0.0, aim[2]]);
    let phi = pitch_radians(pitch);
    [h[0] * phi.cos(), phi.sin(), h[2] * phi.cos()]
}

/// A draw `u` in -1..1 shaped by the bias `b`: half of the draws stay within `b`
pub fn shape(u: f32, b: f32) -> f32 {
    if b < 0.001 {
        return 0.0;
    }
    u.abs().powf(-b.log2()).copysign(u)
}

/// The spread's swerve, radians, and the bias it shapes the draw by, for a gun's bias and jump
/// spread
fn swerve_and_bias(bias: f32, jump: i32) -> (f32, f32) {
    let a = if jump > 0 {
        (jump as f32 / JUMP_FRAMES).min(1.0)
    } else {
        0.0
    };
    let swerve = STAND_SWERVE + (JUMP_SWERVE - STAND_SWERVE) * a;
    let floor = if jump > 0 {
        STAND_BIAS_MIN + (JUMP_BIAS_MAX - STAND_BIAS_MIN) * a
    } else {
        0.0
    };
    (swerve * RAD, bias.max(floor))
}

/// The most a shot with jump spread `jump` is turned by its spread, radians: its swerve
pub fn swerve_of(jump: i32) -> f32 {
    swerve_and_bias(0.0, jump).0
}

/// The spread angle, radians, for a draw `u` in -1..1 with bias `bias` and jump spread `jump`
pub fn theta_of(u: f32, bias: f32, jump: i32) -> f32 {
    let (swerve, b) = swerve_and_bias(bias, jump);
    swerve * shape(u, b)
}

/// The places of the spread's shape ([`shape`]'s value, -1..1, the angle over the swerve) [`spread_odds`] looks at an outcome at first: none,
/// its halves down to 2^-12 each way (where a low bias heaps the draws: at the floor's 0.01 half of them turn a shot by under 1.5% of the
/// swerve), and every eighth; the same at every bias, so that a launch's flights at them are the same for all its shots
pub const ODDS_GRID: [f32; 35] = {
    let mut g = [0.0f32; 35];
    let mut k = 0;
    while k < 17 {
        let v = if k < 8 {
            (8 - k) as f32 / 8.0
        } else {
            1.0 / (1u32 << (k - 4)) as f32
        };
        g[k] = -v;
        g[34 - k] = v;
        k += 1;
    }
    g
};
/// How narrow, in the draw, it halves a stretch whose two ends differ to: where the outcome changes is known to this, so its chance to
/// half of it
const ODDS_FINE: f32 = 1.0 / 2048.0;
/// The most chance a change's place leaves unknown, at either side of it
#[cfg(test)]
pub const ODDS_MASS: f32 = ODDS_FINE / 2.0;
/// The narrowest piece of the shape halved at its own half: narrower, where a low bias heaps the draws about none, at the half of its draws
const ODDS_HALF_LEAST: f32 = 1.0 / (1u32 << 24) as f32;
/// The most chance a stretch of draws between two of the grid's places looked at holds where it is not halved, but for the halves' last
/// toward none ([`spread_odds`]): a sixteenth, a cell of 16 even in the draw
const ODDS_CELL_MASS: f32 = 1.0 / 16.0;

/// A shot's outcome over the spread's own law, each outcome with its chance
pub fn spread_odds<O: Clone + PartialEq>(
    bias: f32,
    jump: i32,
    off: bool,
    mut outcome: impl FnMut(f32) -> O,
) -> Vec<(O, f32)> {
    let mut odds: Vec<(O, f32)> = Vec::new();
    let add = |o: &O, chance: f32, odds: &mut Vec<(O, f32)>| {
        if chance <= 0.0 {
            return;
        }
        match odds.iter_mut().find(|(k, _)| k == o) {
            Some((_, c)) => *c += chance,
            None => odds.push((o.clone(), chance)),
        }
    };
    if off {
        add(&outcome(0.0), 1.0, &mut odds);
        return odds;
    }
    const EPS: f32 = 0.001;
    let (swerve, b) = swerve_and_bias(bias, jump);
    let linear = (b - 0.5).abs() <= EPS;
    // The shape's own at a bias under 0.001: none
    if b < EPS {
        add(&outcome(0.0), 1.0, &mut odds);
        return odds;
    }
    let e = f64::from(-b.log2());
    // The draw that gives a place of the shape, back through it: a place's size to the power 1/e, its sign kept, at least the 0.001 under
    // which the draw gives none
    let u_of = |g: f32| -> f32 {
        if linear {
            return g;
        }
        let a = f64::from(g.abs()).powf(1.0 / e).max(f64::from(EPS)) as f32;
        if g < 0.0 { -a } else { a }
    };
    // The grid's places looked at: every eighth, and of the halves within an eighth of none those that keep every stretch of draws between
    // two places looked at to [`ODDS_CELL_MASS`] of chance, from the eighth in (the last, by none, holds what a low bias heaps there): a
    // half is passed by where the stretch from the next half in to the place last kept out of it holds no more than that
    let halves = ODDS_GRID
        .into_iter()
        .rev()
        .filter(|g| *g > 0.0 && *g < 0.125);
    let mut kept = [f32::NAN; ODDS_GRID.len()];
    let mut out = u_of(0.125);
    let mut draws = halves.clone().map(&u_of);
    let mut inner = draws.next().unwrap_or(EPS);
    for (k, g) in halves.enumerate() {
        let here = core::mem::replace(&mut inner, draws.next().unwrap_or(EPS));
        if (out - inner) / 2.0 > ODDS_CELL_MASS {
            kept[k] = g;
            out = here;
        }
    }
    // Each with the draw that gives it
    let mut places = [(0.0, 0.0); ODDS_GRID.len()];
    let mut n = 0;
    for g in ODDS_GRID {
        if (g * 8.0).fract() == 0.0 || kept.contains(&g.abs()) {
            places[n] = (g, u_of(g));
            n += 1;
        }
    }
    let places = &places[..n];
    let outs: Vec<O> = places.iter().map(|(g, _)| outcome(swerve * g)).collect();
    // The stretches still to look at
    let mut pieces = Vec::new();
    for i in 0..places.len() - 1 {
        let ((ga, ua), (gb, ub)) = (places[i], places[i + 1]);
        // The draws between them, short of none's own about 0
        let ua = if ga == 0.0 && !linear { EPS } else { ua };
        let ub = if gb == 0.0 && !linear { -EPS } else { ub };
        // The stretch's pieces, halved where their ends differ, at the half of the shape's places (the same places at every bias, so
        // their flights are kept) while that is wider than [`ODDS_HALF_LEAST`], else at the half of the draws: a stack of (from, to, in
        // the shape and in the draw, its outcome at each end)
        pieces.push((ga, gb, ua, ub, outs[i].clone(), outs[i + 1].clone()));
        while let Some((ga, gz, a, z, oa, oz)) = pieces.pop() {
            if z <= a {
                continue;
            }
            if oa == oz {
                add(&oa, (z - a) / 2.0, &mut odds);
            } else if z - a <= ODDS_FINE {
                add(&oa, (z - a) / 4.0, &mut odds);
                add(&oz, (z - a) / 4.0, &mut odds);
            } else {
                let (gm, m) = if gz - ga > ODDS_HALF_LEAST {
                    let gm = (ga + gz) / 2.0;
                    (gm, u_of(gm).clamp(a, z))
                } else {
                    let m = (a + z) / 2.0;
                    (shape(m, b), m)
                };
                let om = outcome(swerve * gm);
                pieces.push((gm, gz, m, z, om.clone(), oz));
                pieces.push((ga, gm, a, m, oa, om));
            }
        }
    }
    // And the draws within 0.001 of none, which turn it not at all
    if !linear && let Some(k) = places.iter().position(|g| g.0 == 0.0) {
        add(&outs[k], 2.0 * EPS / 2.0, &mut odds);
    }
    odds
}

/// A shot's launch before its spread: its muzzle, its nominal direction and the feet's velocity it
/// inherits
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Launch {
    pub origin: [f32; 3],
    pub nominal: [f32; 3],
    pub vel: [f32; 3],
}

impl Launch {
    /// From feet at a place with a velocity, the aim's flat direction and `aim_pitch`
    pub fn of(feet: [f32; 3], vel: [f32; 3], aim: [f32; 3], aim_pitch: f32) -> Self {
        let nominal = nominal(aim, aim_pitch);
        Self {
            origin: muzzle(feet, aim, aim_pitch),
            nominal,
            vel,
        }
    }

    /// The shot's flight with the spread's angle `theta` (radians)
    pub fn flight(&self, theta: f32) -> Flight {
        self.fan()(theta)
    }

    /// [`Launch::flight`] for one angle after the other
    fn fan(self) -> impl Fn(f32) -> Flight {
        let turned = spread(self.nominal);
        move |theta| {
            let (dir, base) = launch(turned(theta), self.vel, self.nominal, 0);
            Flight::new(self.origin, dir, base, 0.0)
        }
    }
}

/// The nominal direction turned by the spread angle in its plane with the horizontal
pub fn spread_dir(d: [f32; 3], theta: f32) -> [f32; 3] {
    spread(d)(theta)
}

fn spread(d: [f32; 3]) -> impl Fn(f32) -> [f32; 3] {
    let e = unit([d[2], 0.0, -d[0]]);
    let axis = cross(d, e);
    let along = dot(axis, d);
    let par = [axis[0] * along, axis[1] * along, axis[2] * along];
    let rest = add(d, par, -1.0);
    let c = cross(axis, d);
    move |theta| add(add(par, rest, theta.cos()), c, theta.sin())
}

/// The launch: the spread direction at the spawn speed with the player's motion added, normalised:
/// its direction and its base speed
pub fn launch(
    d: [f32; 3],
    velocity: [f32; 3],
    camera_forward: [f32; 3],
    move_mode: i32,
) -> ([f32; 3], f32) {
    let v = if matches!(move_mode, 3 | 4) {
        [0.0; 3]
    } else {
        velocity
    };
    let vh = [v[0], 0.0, v[2]];
    let par = {
        let s = dot(vh, camera_forward);
        [
            camera_forward[0] * s,
            camera_forward[1] * s,
            camera_forward[2] * s,
        ]
    };
    let mut inherited = add([0.0; 3], add(vh, par, -1.0), TAKES_ACROSS);
    inherited = add(inherited, par, TAKES_ALONG);
    inherited[1] += v[1].max(0.0) * TAKES_RISE;
    let lv = add(inherited, d, LAUNCH_SPEED);
    let speed = dot(lv, lv).sqrt();
    (unit(lv), speed)
}

/// The muzzle from the feet's place, the aim's flat way and its pitch
pub fn muzzle(place: [f32; 3], aim: [f32; 3], pitch: f32) -> [f32; 3] {
    let h = unit([aim[0], 0.0, aim[2]]);
    let phi = pitch_radians(pitch);
    let right = unit([h[2], 0.0, -h[0]]);
    let up = MUZZLE_HIGHER * (-pitch).max(0.0);
    let forward = [h[0] * phi.cos(), phi.sin(), h[2] * phi.cos()];
    let pitched_up = [-phi.sin() * h[0], phi.cos(), -phi.sin() * h[2]];
    let p0 = [place[0], place[1] + MUZZLE_UP, place[2]];
    add(
        add(add(p0, right, -MUZZLE_RIGHT), pitched_up, up),
        forward,
        MUZZLE_AHEAD,
    )
}

/// A shot in flight: its place, velocity, phase (0 straight, 1 brake, 2 free) and the frames in it, and its age
#[derive(Clone, Copy, Debug)]
pub struct Flight {
    pub at: [f32; 3],
    pub vel: [f32; 3],
    pub phase: u8,
    pub k: u32,
    pub age: u32,
    base: f32,
}

impl Flight {
    /// At age 0, from its launch: the first step goes at the base speed plus what the feet's
    /// motion adds, from a place that much behind the origin
    pub fn new(origin: [f32; 3], dir: [f32; 3], base: f32, speed_add: f32) -> Self {
        Self {
            at: add(origin, dir, -speed_add),
            vel: [
                dir[0] * (base + speed_add),
                dir[1] * (base + speed_add),
                dir[2] * (base + speed_add),
            ],
            phase: 0,
            k: 1,
            age: 0,
            base,
        }
    }

    /// One frame: the place goes on by the velocity held, then the velocity by its phase's step,
    /// at the base speed from age 1
    pub fn step(&mut self) {
        self.at = add(self.at, self.vel, 1.0);
        self.age += 1;
        if self.age == 1 {
            let n = dot(self.vel, self.vel).sqrt().max(1e-9);
            self.vel = [
                self.vel[0] / n * self.base,
                self.vel[1] / n * self.base,
                self.vel[2] / n * self.base,
            ];
            self.k += 1;
            return;
        }
        let (v, done) = step_velocity(self.phase, self.k, self.vel);
        self.vel = v;
        if done {
            self.phase += 1;
            self.k = 0;
        } else {
            self.k += 1;
        }
    }
}

fn free(v: [f32; 3]) -> [f32; 3] {
    [
        v[0] * FREE_KEEP,
        v[1] * FREE_KEEP - FREE_GRAVITY,
        v[2] * FREE_KEEP,
    ]
}

/// A phase's step of the velocity and whether the phase ends
pub fn step_velocity(phase: u8, k: u32, v: [f32; 3]) -> ([f32; 3], bool) {
    match phase {
        0 => (v, k + 1 >= STRAIGHT_FRAMES),
        1 => {
            let mut v = v;
            let n = dot(v, v).sqrt();
            if k == 0 && n > BRAKE_CAP {
                v = [
                    v[0] * BRAKE_CAP / n,
                    v[1] * BRAKE_CAP / n,
                    v[2] * BRAKE_CAP / n,
                ];
            }
            let b = [
                v[0] * BRAKE_KEEP,
                v[1] * BRAKE_KEEP - BRAKE_GRAVITY,
                v[2] * BRAKE_KEEP,
            ];
            let hx = |u: [f32; 3]| u[0].hyp(u[2]);
            if !(b[1] < BRAKE_ENDS_Y && (hx(b) < BRAKE_ENDS_ALONG || k >= BRAKE_MOST)) {
                return (b, false);
            }
            let ty = if v[1] < BRAKE_ENDS_Y {
                0.0
            } else {
                ((BRAKE_ENDS_Y - v[1]) / (b[1] - v[1])).min(1.0)
            };
            let th = if hx(v) >= BRAKE_ENDS_ALONG && hx(b) - hx(v) != 0.0 {
                ((BRAKE_ENDS_ALONG - hx(v)) / (hx(b) - hx(v))).min(1.0)
            } else {
                0.0
            };
            let t = ty.max(th.min(if k > BRAKE_MOST { 0.0 } else { 1.0 }));
            let m = add(v, add(b, v, -1.0), t);
            let f = free(m);
            (add(m, add(f, m, -1.0), 1.0 - t), true)
        }
        _ => (free(v), false),
    }
}

/// The main shot's radius against a foe
pub const SHOT_RADIUS: f32 = 0.2;
/// How often along a shot's step the stage is looked at, units
const STAGE_STEP: f32 = 0.25;
/// The most ages a shot is followed for
pub const MOST_AGES: u32 = 40;
/// And a lob, which goes up first
pub const LOB_AGES: u32 = 120;

/// A body a shot can meet: a capsule from `a` to `b` of radius `r` (a sphere when they are one),
/// moving `v` a frame
#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub r: f32,
    pub v: [f32; 3],
}

/// An upright capsule's two ends
fn lesser_shape(kind: u8) -> Option<([f32; 3], [f32; 3], f32)> {
    Some(match kind {
        crate::world::KIND_CHUM => ([0.0, 0.4, 0.2], [0.0, 1.2, 0.2], 0.9),
        crate::world::KIND_SMALLFRY => ([0.0, 0.5, 0.0], [0.0, 0.5, 0.0], 0.6),
        crate::world::KIND_COHOCK => ([0.0, -0.5, 0.0], [0.0, 0.6, 0.0], 1.5),
        _ => return None,
    })
}

/// A lesser's by its kind alone, at its place and facing
pub fn lesser_body(kind: u8, pos: [f32; 3], forward: [f32; 2], v: [f32; 3]) -> Option<Body> {
    let (a, b, r) = lesser_shape(kind)?;
    let f = if forward[0].is_finite() && forward[0].hyp(forward[1]) > 1e-3 {
        let n = forward[0].hyp(forward[1]);
        [forward[0] / n, forward[1] / n]
    } else {
        [0.0, 1.0]
    };
    let at = |l: [f32; 3]| [pos[0] + f[0] * l[2], pos[1] + l[1], pos[2] + f[1] * l[2]];
    Some(Body {
        a: at(a),
        b: at(b),
        r,
        v,
    })
}

/// The radius of a boss's weak place where it is one ball at its aim point
pub fn boss_radius(kind: u8, width: f32) -> f32 {
    match kind {
        crate::world::KIND_EEL => 1.5,
        crate::world::KIND_DRIZZLER => 1.8,
        crate::world::KIND_STINGER => 1.2,
        _ => width,
    }
}

/// Where along a shot's step from `p` to `q` it meets a body where the body is now, if it does (its sphere [`SHOT_RADIUS`] and the
/// body's capsule)
pub fn meets_now(p: [f32; 3], q: [f32; 3], body: &Body) -> Option<f32> {
    let (d, t) = seg_seg(p, q, body.a, body.b);
    (d <= body.r + SHOT_RADIUS).then_some(t)
}

/// The closest two points of two segments: the distance and where along the first
fn seg_seg(p1: [f32; 3], q1: [f32; 3], p2: [f32; 3], q2: [f32; 3]) -> (f32, f32) {
    let d1 = add(q1, p1, -1.0);
    let d2 = add(q2, p2, -1.0);
    let r = add(p1, p2, -1.0);
    let (a, e, f) = (dot(d1, d1), dot(d2, d2), dot(d2, r));
    let (s, t) = if a <= 1e-9 && e <= 1e-9 {
        (0.0, 0.0)
    } else if a <= 1e-9 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = dot(d1, r);
        if e <= 1e-9 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = dot(d1, d2);
            let den = a * e - b * b;
            let mut s = if den > 1e-9 {
                ((b * f - c * e) / den).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    let c1 = add(p1, d1, s);
    let c2 = add(p2, d2, t);
    let g = add(c1, c2, -1.0);
    (dot(g, g).sqrt(), s)
}

/// [`seg_seg`] where the segments may be within `reach` of each other, else a distance past it: by the spheres round them, the square of
/// three lengths' sum being no more than three times their squares'
fn near_seg(p1: [f32; 3], q1: [f32; 3], p2: [f32; 3], q2: [f32; 3], reach: f32) -> (f32, f32) {
    let twice = |a: [f32; 3], b: [f32; 3], s: f32| {
        let v = add(a, b, s);
        dot(v, v)
    };
    // Twice the way between the middles against the segments' lengths and twice the reach
    let apart = twice(add(p1, q1, 1.0), add(p2, q2, 1.0), -1.0);
    let own = twice(q1, p1, -1.0) + twice(q2, p2, -1.0) + 4.0 * reach * reach;
    if apart > 3.01 * own + 0.01 {
        return (f32::INFINITY, 0.0);
    }
    seg_seg(p1, q1, p2, q2)
}

/// The first share along a shot's step from `p` to `q` at which it meets the stage, if it does: a
/// point every 0.25 along it, the shot a sphere of [`SHOT_RADIUS`] whose middle, lowest and highest
/// points are tried
pub fn stage_meets(grid: &crate::terrain::Grid, p: [f32; 3], q: [f32; 3]) -> Option<f32> {
    stage_meets_radius(grid, p, q, SHOT_RADIUS)
}

/// The same sweep for a larger projectile, such as a Triple Inkstrike marker.
pub(crate) fn stage_meets_radius(
    grid: &crate::terrain::Grid,
    p: [f32; 3],
    q: [f32; 3],
    radius: f32,
) -> Option<f32> {
    let d = add(q, p, -1.0);
    let n = (dot(d, d).sqrt() / STAGE_STEP).ceil().max(1.0) as usize;
    let mut steps = (1..=n).map(|i| i as f32 / n as f32);
    steps.find(|t| {
        let c = add(p, d, *t);
        let free = |p: [f32; 3]| grid.shot_free(p);
        !free(c) || !free([c[0], c[1] - radius, c[2]]) || !free([c[0], c[1] + radius, c[2]])
    })
}

/// Whether a flight meets the stage on its way to an age
fn stage_by(grid: &crate::terrain::Grid, mut f: Flight, age: u32) -> bool {
    while f.age < age {
        let p = f.at;
        f.step();
        if stage_meets(grid, p, f.at).is_some() {
            return true;
        }
    }
    false
}

/// The age at which a shot meets one body, the stage not in its way first, the stage looked at only
/// along the steps up to the body's contact (what meets nothing needs no stage)
pub fn meets_body(
    f: &mut Flight,
    grid: Option<&crate::terrain::Grid>,
    body: &Body,
    most: u32,
) -> Option<u32> {
    let o = f.at;
    let far = (body.a[0] - o[0])
        .hyp(body.a[2] - o[2])
        .max((body.b[0] - o[0]).hyp(body.b[2] - o[2]))
        + body.r
        + 3.0;
    let start = *f;
    let reach = body.r + SHOT_RADIUS;
    while f.age < most.min(LOB_AGES) {
        let p = f.at;
        let age = f.age;
        f.step();
        let q = f.at;
        let (a, b) = (
            add(body.a, body.v, age as f32),
            add(body.b, body.v, age as f32),
        );
        let (d, t) = near_seg(p, q, a, b, reach);
        if d <= reach {
            let Some(g) = grid else { return Some(age) };
            let blocked = stage_meets(g, p, q).is_some_and(|s| s < t) || stage_by(g, start, age);
            return (!blocked).then_some(age);
        }
        if (q[0] - o[0]).hyp(q[2] - o[2]) > far {
            return None;
        }
        // Under the body's lowest by more than they meet at and going down, which a shot going down does in every phase from then on
        // ([`step_velocity`]), with the body rising if anything: every later step is farther under it
        if f.vel[1] < 0.0 && body.v[1] >= 0.0 && q[1] < a[1].min(b[1]) - body.r - SHOT_RADIUS {
            return None;
        }
    }
    None
}

/// A box a shot is spent on: its centre, its unit axes (across, up, along), its half extents along
/// them, and its velocity a frame
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solid {
    pub c: [f32; 3],
    pub ax: [[f32; 3]; 3],
    pub h: [f32; 3],
    pub v: [f32; 3],
}

/// What of a Steel Eel stops a shot short of its driver: its head's box and those of its body's 13
/// points
pub fn eel_solids(points: &[[f32; 3]]) -> Vec<Solid> {
    let (head, body) = (crate::danger::EEL_HEAD_HALF, crate::danger::EEL_BODY_HALF);
    let mut out = Vec::with_capacity(points.len());
    let flat_axes = |fwd: [f32; 2]| -> Option<[[f32; 3]; 3]> {
        let n = fwd[0].hyp(fwd[1]);
        (n > 1e-4).then(|| {
            let along = [fwd[0] / n, 0.0, fwd[1] / n];
            [[along[2], 0.0, -along[0]], [0.0, 1.0, 0.0], along]
        })
    };
    if let (Some(front), Some(first)) = (points.first(), points.get(1)) {
        let fwd = [front[0] - first[0], front[2] - first[2]];
        let n = fwd[0].hyp(fwd[1]).max(1e-4);
        let way = [fwd[0] / n, fwd[1] / n];
        let back = crate::danger::EEL_HEAD_AHEAD - head[2];
        if let Some(ax) = flat_axes(way) {
            out.push(Solid {
                c: [
                    front[0] - way[0] * back,
                    front[1] + head[1],
                    front[2] - way[1] * back,
                ],
                ax,
                h: head,
                v: core::array::from_fn(|i| ax[2][i] * crate::danger::EEL_SPEED),
            });
        }
    }
    for (i, at) in points
        .iter()
        .enumerate()
        .take(crate::danger::EEL_BODIES + 1)
        .skip(1)
    {
        let ahead = points[i - 1];
        let Some(ax) = flat_axes([ahead[0] - at[0], ahead[2] - at[2]]) else {
            continue;
        };
        out.push(Solid {
            c: [
                at[0] + ax[2][0] * body[2],
                at[1] + crate::danger::eel_body_up(i - 1),
                at[2] + ax[2][2] * body[2],
            ],
            ax,
            h: body,
            v: core::array::from_fn(|i| ax[2][i] * crate::danger::EEL_SPEED),
        });
    }
    out
}

/// Where along a step from `p` to `q` a shot first touches a solid, if it does: the box grown by
/// the shot's radius ([`SHOT_RADIUS`]), its corners squared
pub fn meets_solid(p: [f32; 3], q: [f32; 3], s: &Solid) -> Option<f32> {
    meets_solid_at(p, q, s, 0.0)
}

/// [`meets_solid`] with the solid where it has gone `age` frames on by its velocity
pub fn meets_solid_at(p: [f32; 3], q: [f32; 3], s: &Solid, age: f32) -> Option<f32> {
    let d = add(q, p, -1.0);
    let rel = add(p, add(s.c, s.v, age), -1.0);
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for k in 0..3 {
        let o = dot(rel, s.ax[k]);
        let v = dot(d, s.ax[k]);
        let e = s.h[k] + SHOT_RADIUS;
        if v.abs() < 1e-9 {
            if o.abs() > e {
                return None;
            }
            continue;
        }
        let (a, b) = ((-e - o) / v, (e - o) / v);
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        t0 = t0.max(a);
        t1 = t1.min(b);
        if t0 > t1 {
            return None;
        }
    }
    Some(t0)
}

/// The box round a set of solids, grown by the shot's radius: lower and upper corners (none for none)
fn solids_bounds(solids: &[Solid]) -> Option<([f32; 3], [f32; 3])> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for s in solids {
        for k in 0..3 {
            let r = (0..3).map(|j| s.ax[j][k].abs() * s.h[j]).sum::<f32>() + SHOT_RADIUS;
            lo[k] = lo[k].min(s.c[k] - r);
            hi[k] = hi[k].max(s.c[k] + r);
        }
    }
    (!solids.is_empty()).then_some((lo, hi))
}

/// Where along a step from `p` to `q` a shot first touches any of the solids, if it does ([`meets_solid`]); none where the step is clear of
/// the box round them all
fn meets_solids(
    p: [f32; 3],
    q: [f32; 3],
    solids: &[Solid],
    bounds: Option<([f32; 3], [f32; 3])>,
    age: f32,
) -> Option<f32> {
    let (lo, hi) = bounds?;
    let grown = SOLIDS_FASTEST * age;
    if (0..3).any(|k| p[k].max(q[k]) < lo[k] - grown || p[k].min(q[k]) > hi[k] + grown) {
        return None;
    }
    solids
        .iter()
        .filter_map(|s| meets_solid_at(p, q, s, age))
        .min_by(f32::total_cmp)
}

/// The fastest a solid goes, units a frame, for the box round them all as the flight goes on (an Eel's at most some 0.1)
const SOLIDS_FASTEST: f32 = 0.15;

/// Whether `solids` stand in the straight line from a muzzle to a target's middle short of the
/// target itself (`radius` of it off its middle): what a shot at it meets first, as a Steel Eel's
/// head and bodies spend one. The target's own box is none of them
pub fn solids_in_line(muzzle: [f32; 3], point: [f32; 3], radius: f32, solids: &[Solid]) -> bool {
    let d = add(point, muzzle, -1.0);
    let len = dot(d, d).sqrt();
    if solids.is_empty() || len < 1e-3 {
        return false;
    }
    let short = ((len - radius) / len).max(0.0);
    meets_solids(muzzle, point, solids, solids_bounds(solids), 0.0).is_some_and(|t| t < short)
}

/// Whether a shot's flight meets one of `solids` before it has come as far from its origin as a
/// point less `radius`, flat, within its ages ([`LOB_AGES`]): the shot the aim as it is would fire
/// spent on them short of what it is fired at, the solids where they are as it leaves
pub fn flight_meets_solids(f: &mut Flight, point: [f32; 3], radius: f32, solids: &[Solid]) -> bool {
    if solids.is_empty() {
        return false;
    }
    let bounds = solids_bounds(solids);
    let o = f.at;
    let goal = (point[0] - o[0]).hyp(point[2] - o[2]) - radius;
    while f.age < LOB_AGES {
        let p = f.at;
        f.step();
        let q = f.at;
        if meets_solids(p, q, solids, bounds, 0.0).is_some() {
            return true;
        }
        if (q[0] - o[0]).hyp(q[2] - o[2]) >= goal {
            return false;
        }
    }
    false
}

/// The frames a shot's flight (`launch`'s, its nominal way) takes to come as far from its origin as
/// a point is, flat, by the shot's own law ([`Flight`]); none where it does not within
/// [`LOB_AGES`]. What a lead takes for a shot's flight to the place it leads to
pub fn flight_time_to(launch: &Launch, point: [f32; 3]) -> Option<f32> {
    let mut f = launch.flight(0.0);
    let o = f.at;
    let goal = (point[0] - o[0]).hyp(point[2] - o[2]);
    let mut was = 0.0f32;
    while f.age < LOB_AGES {
        f.step();
        let now = (f.at[0] - o[0]).hyp(f.at[2] - o[2]);
        if now >= goal {
            let part = if now > was {
                (goal - was) / (now - was)
            } else {
                1.0
            };
            return Some(f.age as f32 - 1.0 + part);
        }
        was = now;
    }
    None
}

/// The age at which a shot meets one body before any of `solids` and before the stage:
/// [`meets_body`] with solids that spend it first (an Eel's own boxes before its driver,
/// [`eel_solids`]); the solids where they are as it leaves
pub fn meets_body_first(
    f: &mut Flight,
    grid: Option<&crate::terrain::Grid>,
    body: &Body,
    solids: &[Solid],
    most: u32,
) -> Option<u32> {
    if solids.is_empty() {
        return meets_body(f, grid, body, most);
    }
    let bounds = solids_bounds(solids);
    let o = f.at;
    let far = (body.a[0] - o[0])
        .hyp(body.a[2] - o[2])
        .max((body.b[0] - o[0]).hyp(body.b[2] - o[2]))
        + body.r
        + 3.0;
    let start = *f;
    let reach = body.r + SHOT_RADIUS;
    while f.age < most.min(LOB_AGES) {
        let p = f.at;
        let age = f.age;
        f.step();
        let q = f.at;
        let (a, b) = (
            add(body.a, body.v, age as f32),
            add(body.b, body.v, age as f32),
        );
        let (d, t) = near_seg(p, q, a, b, reach);
        let solid = meets_solids(p, q, solids, bounds, age as f32);
        if d <= reach {
            if solid.is_some_and(|s| s <= t) {
                return None;
            }
            let Some(g) = grid else { return Some(age) };
            let blocked = stage_meets(g, p, q).is_some_and(|s| s < t) || stage_by(g, start, age);
            return (!blocked).then_some(age);
        }
        if solid.is_some() {
            return None;
        }
        if (q[0] - o[0]).hyp(q[2] - o[2]) > far {
            return None;
        }
        if f.vel[1] < 0.0 && body.v[1] >= 0.0 && q[1] < a[1].min(b[1]) - body.r - SHOT_RADIUS {
            return None;
        }
    }
    None
}

/// Whether the trigger on a Steel Eel's driver is down by the shot the aim as it is would fire
/// (`launch`, its nominal way, no spread): it meets the driver's sphere before the stage and the
/// Eel's own solids ([`meets_body_first`]); the one rule of the hands' trigger and the mind's
pub fn driver_shot_on(
    launch: &Launch,
    body: &Body,
    solids: &[Solid],
    grid: Option<&crate::terrain::Grid>,
) -> bool {
    let mut f = launch.flight(0.0);
    meets_body_first(&mut f, grid, body, solids, LOB_AGES).is_some()
}

std::thread_local! {
    /// The shots' answers among solids by all that makes them ([`body_odds_first`])
    static FIRST_SHOTS: core::cell::RefCell<crate::navtable::FxMap<[u32; 27], BodyOdds>> =
        core::cell::RefCell::new(Default::default());
}

/// [`body_odds`] with solids that spend the shot before the body ([`meets_body_first`]): at each angle of the fan its flight meets the body
/// only where it meets none of them first. None of them, [`body_odds`] itself
pub fn body_odds_first(
    launch: &Launch,
    shaped: (f32, i32, bool),
    body: &Body,
    solids: &[Solid],
    grid: Option<&crate::terrain::Grid>,
    most: u32,
) -> BodyOdds {
    if solids.is_empty() {
        return body_odds(launch, shaped, body, grid, most);
    }
    let (bias, jump, off) = shaped;
    let b = |v: f32| v.to_bits();
    let g = grid.map_or(0, |g| g as *const crate::terrain::Grid as usize as u64);
    // The solids, every bit of them, folded
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for s in solids {
        for v in
            s.c.iter()
                .chain(s.ax.iter().flatten())
                .chain(s.h.iter())
                .chain(s.v.iter())
        {
            h = (h ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3);
        }
    }
    let key: [u32; 27] = [
        b(launch.origin[0]),
        b(launch.origin[1]),
        b(launch.origin[2]),
        b(launch.nominal[0]),
        b(launch.nominal[1]),
        b(launch.nominal[2]),
        b(launch.vel[0]),
        b(launch.vel[1]),
        b(launch.vel[2]),
        b(bias),
        jump as u32,
        u32::from(off),
        b(body.a[0]),
        b(body.a[1]),
        b(body.a[2]),
        b(body.b[0]),
        b(body.b[1]),
        b(body.b[2]),
        b(body.r),
        b(body.v[0]),
        b(body.v[1]),
        b(body.v[2]),
        most,
        g as u32,
        (g >> 32) as u32,
        h as u32,
        (h >> 32) as u32,
    ];
    if let Some(known) = FIRST_SHOTS.with(|c| c.borrow().get(&key).cloned()) {
        return known;
    }
    let fan = launch.fan();
    let outcomes = spread_odds(bias, jump, off, |theta| {
        let mut f = fan(theta);
        meets_body_first(&mut f, grid, body, solids, most).map_or(Hit::default(), |age| Hit {
            damage: damage_at(age) as i16,
            age: age.min(u32::from(u8::MAX)) as u8,
        })
    });
    let (sum, w) = outcomes
        .iter()
        .filter(|(h, _)| h.damage > 0)
        .fold((0.0, 0.0), |(s, w), (h, p)| {
            (s + f32::from(h.age) * p, w + p)
        });
    let r = BodyOdds {
        outcomes,
        age: if w > 0.0 { sum / w } else { 0.0 },
    };
    FIRST_SHOTS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= BODY_SHOTS_KEPT {
            c.clear();
        }
        c.insert(key, r.clone());
    });
    r
}

/// What a run carries of the gun's spread: its bias, what is left of a jump's part of it, and
/// whether there is none
#[derive(Clone, Copy, Debug)]
pub struct Action {
    pub bias: f32,
    pub jump: i32,
    pub off: bool,
}

/// How much the bias grows a shot, its most and its least, as measured
const BIAS_GROWS: f32 = 0.01;
const BIAS_MAX: f32 = 0.25;
pub const BIAS_MIN: f32 = 0.01;
/// Its recovery when the trigger is up, a frame
const BIAS_RECOVERS: f32 = 0.015;

impl Action {
    /// As a run begins: at rest
    pub fn at_rest() -> Self {
        Self {
            bias: BIAS_MIN,
            jump: 0,
            off: false,
        }
    }

    /// Frames with the trigger up: the bias recovers, the jump's time runs down
    pub fn idle(&mut self, frames: f32) {
        self.bias = (self.bias - BIAS_RECOVERS * frames).max(BIAS_MIN);
        self.jump = (self.jump - (2.0 * frames) as i32).max(0);
    }

    /// A shot from feet at a place with a velocity, the aim's flat direction and `aim_pitch`, for a
    /// draw `u` of the spread: its flight, the bias grown after it
    pub fn fire(
        &mut self,
        feet: [f32; 3],
        vel: [f32; 3],
        aim: [f32; 3],
        aim_pitch: f32,
        u: f32,
    ) -> Flight {
        let d0 = nominal(aim, aim_pitch);
        let th = if self.off {
            0.0
        } else {
            theta_of(u, self.bias, self.jump)
        };
        let (dir, base) = launch(spread_dir(d0, th), vel, d0, 0);
        let origin = muzzle(feet, aim, aim_pitch);
        self.bias = (self.bias + BIAS_GROWS).min(BIAS_MAX);
        Flight::new(origin, dir, base, 0.0)
    }
}

/// The bias after a shot of bias `bias`
pub fn bias_after(bias: f32) -> f32 {
    (bias + BIAS_GROWS).min(BIAS_MAX)
}

std::thread_local! {
    static DRAWN: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// Whether this thread's shots go by one draw of the spread each ([`Action::fire`]), as those of the world we play against do, and not
/// by the chances over the whole of it ([`spread_odds`]), as a look's do: the draws of the hands' real shots are not known ahead
pub fn drawn() -> bool {
    DRAWN.get()
}

/// [`drawn`] set for this thread
pub fn set_drawn(on: bool) {
    DRAWN.set(on);
}

/// A shot's outcome at one body ([`body_odds`]): the damage it does there ([`damage_at`] of the age it meets the body at), none for a miss
/// (it meets the stage first, or nothing); and that age, which is not told apart: an outcome is its damage
#[derive(Clone, Copy, Debug, Default)]
pub struct Hit {
    pub damage: i16,
    pub age: u8,
}

impl PartialEq for Hit {
    fn eq(&self, other: &Self) -> bool {
        self.damage == other.damage
    }
}

/// What a shot does to one body over the spread's own law ([`body_odds`]): each outcome with its chance, summing to 1, and the age the
/// outcomes that meet the body meet it at, by their chances (0 where none does)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyOdds {
    pub outcomes: Vec<(Hit, f32)>,
    pub age: f32,
}

#[cfg(test)]
impl BodyOdds {
    /// The chance it meets the body
    pub fn hits(&self) -> f32 {
        let met = self.outcomes.iter().filter(|(h, _)| h.damage > 0);
        met.map(|(_, p)| p).sum()
    }
}

/// The most shots [`body_odds`] keeps the answers of on a thread before it begins again
const BODY_SHOTS_KEPT: usize = 65536;

std::thread_local! {
    /// The shots' answers by all that makes them ([`body_odds`])
    static BODY_SHOTS: core::cell::RefCell<crate::navtable::FxMap<[u32; 25], BodyOdds>> =
        core::cell::RefCell::new(Default::default());
}

/// What a shot launched as `launch` does to one body over the spread's own law ([`spread_odds`]),
/// and not by one draw: at each angle of its fan the age its flight meets the body at, the stage
/// not in the way first ([`meets_body`] with the stage, as the look's one drawn shot is judged),
/// and the damage of that age ([`damage_at`]), none for a miss; each damage with its chance
pub fn body_odds(
    launch: &Launch,
    (bias, jump, off): (f32, i32, bool),
    body: &Body,
    grid: Option<&crate::terrain::Grid>,
    most: u32,
) -> BodyOdds {
    let b = |v: f32| v.to_bits();
    let g = grid.map_or(0, |g| g as *const crate::terrain::Grid as usize as u64);
    let key: [u32; 25] = [
        b(launch.origin[0]),
        b(launch.origin[1]),
        b(launch.origin[2]),
        b(launch.nominal[0]),
        b(launch.nominal[1]),
        b(launch.nominal[2]),
        b(launch.vel[0]),
        b(launch.vel[1]),
        b(launch.vel[2]),
        b(bias),
        jump as u32,
        u32::from(off),
        b(body.a[0]),
        b(body.a[1]),
        b(body.a[2]),
        b(body.b[0]),
        b(body.b[1]),
        b(body.b[2]),
        b(body.r),
        b(body.v[0]),
        b(body.v[1]),
        b(body.v[2]),
        most,
        g as u32,
        (g >> 32) as u32,
    ];
    if let Some(known) = BODY_SHOTS.with(|c| c.borrow().get(&key).cloned()) {
        return known;
    }
    let fan = launch.fan();
    let outcomes = spread_odds(bias, jump, off, |theta| {
        let mut f = fan(theta);
        meets_body(&mut f, grid, body, most).map_or(Hit::default(), |age| Hit {
            damage: damage_at(age) as i16,
            age: age.min(u32::from(u8::MAX)) as u8,
        })
    });
    let (sum, w) = outcomes
        .iter()
        .filter(|(h, _)| h.damage > 0)
        .fold((0.0, 0.0), |(s, w), (h, p)| {
            (s + f32::from(h.age) * p, w + p)
        });
    let r = BodyOdds {
        outcomes,
        age: if w > 0.0 { sum / w } else { 0.0 },
    };
    BODY_SHOTS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= BODY_SHOTS_KEPT {
            c.clear();
        }
        c.insert(key, r.clone());
    });
    r
}

/// A case with less chance than this is let go ([`HpOdds::shot`])
const CASE_LEAST: f32 = 1e-9;

/// A target's HP as a look's shots leave it over the spread's own law: the damage the shots have
/// done in each case the draws can leave it in, each case with its chance, summing to 1. A case's
/// damage counts up to what kills (`need`) and no further, so that the dead are one case
#[derive(Clone, Debug, PartialEq)]
pub struct HpOdds {
    need: f32,
    most: i32,
    cases: Vec<(i32, f32)>,
}

impl HpOdds {
    /// A target that dies to `need` of damage, none done yet, sure
    pub fn sure(need: f32) -> Self {
        Self {
            need,
            most: need.max(0.0).ceil() as i32,
            cases: vec![(0, 1.0)],
        }
    }

    /// The chance it is dead
    pub fn dead(&self) -> f32 {
        self.cases
            .iter()
            .filter(|(d, _)| *d >= self.most)
            .map(|(_, p)| p)
            .sum()
    }

    /// What is left of its HP, as an expectation: none in the cases it is dead
    pub fn left_mean(&self) -> f32 {
        self.cases
            .iter()
            .map(|(d, p)| (self.need - *d as f32).max(0.0) * p)
            .sum()
    }

    /// A shot whose outcomes over the spread are `outcomes` ([`body_odds`]): in each case it lives, each outcome's damage at that outcome's
    /// chance; the same damage of two cases one case, a case of less than [`CASE_LEAST`] let go, the rest summing to 1 again
    pub fn shot(&mut self, outcomes: &[(Hit, f32)]) {
        let mut next: Vec<(i32, f32)> = Vec::with_capacity(self.cases.len() * outcomes.len());
        for &(d, p) in &self.cases {
            if d >= self.most {
                next.push((d, p));
                continue;
            }
            for (o, w) in outcomes {
                next.push(((d + i32::from(o.damage)).min(self.most), p * w));
            }
        }
        next.sort_by_key(|c| c.0);
        let mut merged: Vec<(i32, f32)> = Vec::with_capacity(next.len());
        for (d, p) in next {
            match merged.last_mut() {
                Some((e, q)) if *e == d => *q += p,
                _ => merged.push((d, p)),
            }
        }
        merged.retain(|(_, p)| *p >= CASE_LEAST);
        let sum: f32 = merged.iter().map(|(_, p)| p).sum();
        if sum > 0.0 {
            for (_, p) in merged.iter_mut() {
                *p /= sum;
            }
        }
        self.cases = merged;
    }
}

/// The shot's damage at an age
pub fn damage_at(age: u32) -> f32 {
    let a = ((age as f32 - 8.0 + 1.0) / 32.0).clamp(0.0, 1.0);
    (360.0 + (300.0 - 360.0) * a).trunc()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_elevation_goes_through_where_shots_went() {
        assert!((pitch_radians(0.0) - 5.0 * RAD).abs() < 1e-6);
        assert!((pitch_radians(1.0) - 75.0 * RAD).abs() < 0.2 * RAD);
        assert!((pitch_radians(-0.42) + 25.8 * RAD).abs() < 0.2 * RAD);
    }

    #[test]
    fn a_shot_flies_straight_then_brakes_then_falls() {
        let mut f = Flight::new([0.0; 3], [0.0, 0.0, 1.0], 2.4, 0.2);
        let mut steps = Vec::new();
        for _ in 0..10 {
            let was = f.at;
            f.step();
            steps.push(f.at[2] - was[2]);
        }
        // Age 0 at the base and the addition, then the base, the brake's cap times its drag, and the slow fall
        assert!((steps[0] - 2.6).abs() < 1e-5 && (steps[1] - 2.4).abs() < 1e-5);
        assert!((steps[3] - 2.4).abs() < 1e-5 && (steps[4] - BRAKE_CAP * 0.64).abs() < 1e-3);
        assert!(f.phase == 2 && f.at[1] < 0.0);
        assert_eq!(
            (damage_at(7), damage_at(8), damage_at(39)),
            (360.0, 358.0, 300.0)
        );
    }

    /// The spread's odds of an outcome are the share of the draws that give it: against a count of
    /// 2^20 draws evenly over -1..1 through [`shape`], for outcomes that change at angles near none
    /// (where a low bias heaps the draws), mid-way and at the edge, a change inside a cell's ends
    /// among them, standing at the bias's floor, its middle and its top, and jumping
    #[test]
    fn spread_odds_against_a_count_of_draws() {
        let deg = |d: f32| d * RAD;
        let edges = [
            deg(-2.9),
            deg(-0.004),
            deg(0.0008),
            deg(0.4),
            deg(0.41),
            deg(4.6),
        ];
        let outcome = |theta: f32| edges.iter().filter(|e| theta >= **e).count();
        for (bias, jump) in [(0.01f32, 0), (0.12, 0), (0.25, 0), (0.25, 30), (0.01, 70)] {
            let odds = spread_odds(bias, jump, false, outcome);
            let n = 1usize << 20;
            let mut count = [0usize; 7];
            for i in 0..n {
                let u = -1.0 + (2 * i + 1) as f32 / n as f32;
                count[outcome(theta_of(u, bias, jump))] += 1;
            }
            let total: f32 = odds.iter().map(|(_, c)| c).sum();
            assert!((total - 1.0).abs() < 1e-5, "{bias} {jump}: {total}");
            for (k, c) in count.iter().enumerate() {
                let by_count = *c as f32 / n as f32;
                let by_odds = odds.iter().find(|(o, _)| *o == k).map_or(0.0, |(_, c)| *c);
                // Each change's place to ODDS_MASS on either side, and the count's own step
                assert!(
                    (by_count - by_odds).abs() <= 2.0 * ODDS_MASS + 4.0 / n as f32,
                    "{bias} {jump} outcome {k}: counted {by_count}, odds {by_odds}"
                );
            }
        }
        // With the spread off, its one outcome
        assert_eq!(spread_odds(0.25, 0, true, outcome), vec![(2, 1.0)]);
    }

    /// A shot's outcomes at a body over the spread's own law are the shares of its draws that give them: against a count of 2^15 draws
    /// evenly over -1..1, each flown and swept against the body and the stage as the look's one drawn shot is ([`meets_body`]), for a
    /// Chum's capsule beside the line of fire, a Small fry crossing it, a boss's sphere far enough for the damage to fall with the age, and
    /// a box of the stage cutting part of the fan before the Chum; standing at the bias's floor, its middle and its top, and jumping
    #[test]
    fn a_shots_chance_at_a_body_is_the_count_of_its_draws() {
        let feet = [0.0f32, 10.0, 0.0];
        let launch = Launch::of(feet, [0.0; 3], [1.0, 0.0, 0.0], 0.0);
        let chum = lesser_body(
            crate::world::KIND_CHUM,
            [8.0, 10.0, 1.2],
            [-1.0, 0.0],
            [0.0; 3],
        )
        .expect("a Chum's");
        let fry = lesser_body(
            crate::world::KIND_SMALLFRY,
            [7.5, 11.0, -0.9],
            [0.0, -1.0],
            [0.0, 0.0, 0.08],
        )
        .expect("a Small fry's");
        // Past the straight's and the brake's 11.6, met in the fall at ages 9 and 10, which do less than the full 360
        let boss = Body {
            a: [13.0, 11.0, 0.9],
            b: [13.0, 11.0, 0.9],
            r: 1.2,
            v: [0.0; 3],
        };
        let count =
            |grid: Option<&crate::terrain::Grid>, body: &Body, bias: f32, jump: i32, n: usize| {
                let mut by: Vec<(i16, usize)> = Vec::new();
                for i in 0..n {
                    let u = -1.0 + (2 * i + 1) as f32 / n as f32;
                    let mut f = launch.flight(theta_of(u, bias, jump));
                    let d = meets_body(&mut f, grid, body, MOST_AGES)
                        .map_or(0, |a| damage_at(a) as i16);
                    match by.iter_mut().find(|(k, _)| *k == d) {
                        Some((_, c)) => *c += 1,
                        None => by.push((d, 1)),
                    }
                }
                by
            };
        // A box of the stage before the Chum, up to 17.5, where it stops part of the fan that meets it: kept alive, so that no other
        // grid is at its place (the answers are kept by it)
        let boxes: Vec<crate::terrain::Grid> = (44..52)
            .flat_map(|ix| (38..46).map(move |iz| (ix, iz)))
            .map(|(ix, iz)| {
                let mut g = crate::terrain::Grid::flat(80, 80, 10.0);
                g.ox = -20.0;
                g.oz = -20.0;
                g.platform((ix, ix + 2), (iz, iz + 2), 17.5)
            })
            .collect();
        let cut = boxes
            .iter()
            .find(|g| {
                let free = count(None, &chum, 0.25, 0, 1024);
                let boxed = count(Some(g), &chum, 0.25, 0, 1024);
                let hit = |by: &[(i16, usize)]| {
                    by.iter()
                        .filter(|(d, _)| *d > 0)
                        .map(|(_, c)| c)
                        .sum::<usize>()
                };
                hit(&boxed) > 0 && hit(&boxed) < hit(&free)
            })
            .expect("a box that stops part of the fan at the Chum");
        let (mut partial, mut damages) = (0, 0);
        for (grid, body) in [
            (None, &chum),
            (None, &fry),
            (None, &boss),
            (Some(cut), &chum),
        ] {
            for (bias, jump) in [(0.01f32, 0), (0.12, 0), (0.25, 0), (0.25, 30)] {
                let odds = body_odds(&launch, (bias, jump, false), body, grid, MOST_AGES);
                let n = 1usize << 15;
                let by = count(grid, body, bias, jump, n);
                let total: f32 = odds.outcomes.iter().map(|(_, c)| c).sum();
                assert!((total - 1.0).abs() < 1e-5, "{bias} {jump}: {total}");
                for (d, c) in &by {
                    let by_count = *c as f32 / n as f32;
                    let by_odds = odds
                        .outcomes
                        .iter()
                        .find(|(o, _)| o.damage == *d)
                        .map_or(0.0, |(_, c)| *c);
                    // Each change's place to ODDS_MASS on either side (a miss may have the stage's two and the body's two), and the
                    // count's own step
                    assert!(
                        (by_count - by_odds).abs() <= 4.0 * ODDS_MASS + 4.0 / n as f32,
                        "{body:?} {bias} {jump} damage {d}: counted {by_count}, odds {by_odds}"
                    );
                }
                partial += usize::from(odds.hits() > 0.01 && odds.hits() < 0.99);
                damages = damages.max(by.iter().filter(|(d, _)| *d > 0).count());
                // Asked again, the answer kept
                assert_eq!(
                    odds,
                    body_odds(&launch, (bias, jump, false), body, grid, MOST_AGES)
                );
            }
        }
        assert!(partial >= 8, "fans that meet a body in part: {partial}");
        let way: Vec<[f32; 3]> = {
            let mut f = launch.flight(0.0);
            (0..16)
                .map(|_| {
                    f.step();
                    f.at
                })
                .collect()
        };
        assert!(
            damages >= 2,
            "a body met at ages of different damage: {damages}; the way {way:?}"
        );
        // With the spread off, its one outcome: the drawn shot of no turn
        let off = body_odds(&launch, (0.25, 0, true), &chum, None, MOST_AGES);
        let mut f = launch.flight(0.0);
        let met = meets_body(&mut f, None, &chum, MOST_AGES).map_or(0, |a| damage_at(a) as i16);
        assert_eq!(off.outcomes.len(), 1);
        assert_eq!((off.outcomes[0].0.damage, off.outcomes[0].1), (met, 1.0));
    }

    /// A target's HP as cases over the shots' own law dies at the median of its death: against a Monte Carlo of 4,000 runs of the same
    /// shots, each drawn from the spread's law one by one and flown at a boss's sphere beside the line of fire (the trigger held, the bias
    /// from its floor up a step a shot), the chance it is dead after each shot within 0.03 of the runs' share, what is left of it as an
    /// expectation within 2% of the runs' mean, and the shot of the median death the runs'
    #[test]
    fn a_targets_cases_die_at_the_median_of_a_monte_carlo_of_its_shots() {
        let feet = [0.0f32, 10.0, 0.0];
        let launch = Launch::of(feet, [0.0; 3], [1.0, 0.0, 0.0], 0.0);
        let body = Body {
            a: [9.0, 11.8, 1.45],
            b: [9.0, 11.8, 1.45],
            r: 1.2,
            v: [0.0; 3],
        };
        let need = 1500.0;
        let shots = 24;
        let mut odds = HpOdds::sure(need);
        let mut by_odds = Vec::new();
        let mut bias = BIAS_MIN;
        let mut fan = Vec::new();
        for _ in 0..shots {
            let o = body_odds(&launch, (bias, 0, false), &body, None, MOST_AGES);
            odds.shot(&o.outcomes);
            by_odds.push((odds.dead(), odds.left_mean()));
            fan.push(o.hits());
            bias = bias_after(bias);
        }
        let runs = 4000;
        let mut dead = vec![0usize; shots];
        let mut left = vec![0.0f64; shots];
        let mut state = 0x2545_f491u32;
        let mut draw = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        for _ in 0..runs {
            let (mut dealt, mut bias) = (0.0f32, BIAS_MIN);
            for k in 0..shots {
                let mut f = launch.flight(theta_of(draw(), bias, 0));
                dealt += meets_body(&mut f, None, &body, MOST_AGES).map_or(0.0, damage_at);
                bias = bias_after(bias);
                dead[k] += usize::from(dealt >= need);
                left[k] += f64::from((need - dealt).max(0.0));
            }
        }
        let median = |p: &[f32]| p.iter().position(|d| *d >= 0.5);
        let runs_dead: Vec<f32> = dead.iter().map(|d| *d as f32 / runs as f32).collect();
        for k in 0..shots {
            let mean = (left[k] / runs as f64) as f32;
            assert!(
                (by_odds[k].0 - runs_dead[k]).abs() <= 0.03,
                "shot {k}: dead {} by the cases, {} by the runs (fan {:?})",
                by_odds[k].0,
                runs_dead[k],
                fan
            );
            assert!(
                (by_odds[k].1 - mean).abs() <= 0.02 * need,
                "shot {k}: left {} by the cases, {mean} by the runs",
                by_odds[k].1
            );
        }
        let cases: Vec<f32> = by_odds.iter().map(|(d, _)| *d).collect();
        assert!(
            fan.iter().any(|h| *h > 0.05 && *h < 0.95),
            "a fan in part: {fan:?}"
        );
        assert!(median(&cases).is_some(), "{cases:?}");
        assert_eq!(
            median(&cases),
            median(&runs_dead),
            "{cases:?} {runs_dead:?}"
        );
    }

    /// A shot under a body's lowest by more than they meet at, going down with the body not, meets it no more: [`meets_body`], which then
    /// stops following it, answers as following it to the end does, over 20,000 shots up, level and down from a muzzle 1.1 over the feet
    /// at capsules and spheres near and far, still, walking and rising, with the stage and without
    #[test]
    fn a_shot_gone_under_a_body_going_down_meets_it_no_more() {
        // Following to the end, as before the stop
        let to_the_end =
            |f: &mut Flight, grid: Option<&crate::terrain::Grid>, body: &Body, most: u32| {
                let o = f.at;
                let far = (body.a[0] - o[0])
                    .hyp(body.a[2] - o[2])
                    .max((body.b[0] - o[0]).hyp(body.b[2] - o[2]))
                    + body.r
                    + 3.0;
                let mut points = [[0.0f32; 3]; LOB_AGES as usize + 1];
                points[0] = o;
                while f.age < most.min(LOB_AGES) {
                    let p = f.at;
                    let age = f.age;
                    f.step();
                    let q = f.at;
                    points[f.age as usize] = q;
                    let (a, b) = (
                        add(body.a, body.v, age as f32),
                        add(body.b, body.v, age as f32),
                    );
                    let (d, t) = seg_seg(p, q, a, b);
                    if d <= body.r + SHOT_RADIUS {
                        let Some(g) = grid else { return Some(age) };
                        let blocked = (0..age as usize)
                            .any(|k| stage_meets(g, points[k], points[k + 1]).is_some())
                            || stage_meets(g, p, q).is_some_and(|s| s < t);
                        return (!blocked).then_some(age);
                    }
                    if (q[0] - o[0]).hyp(q[2] - o[2]) > far {
                        return None;
                    }
                }
                None
            };
        let mut grid = crate::terrain::Grid::flat(80, 80, 10.0);
        grid.ox = -20.0;
        grid.oz = -20.0;
        let grid = grid.platform((44, 48), (38, 44), 13.5);
        let mut s = 0x6c07_8965u32;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as f32 / u32::MAX as f32
        };
        let (mut met, mut under) = (0, 0);
        for i in 0..20_000 {
            let feet = [0.0f32, 10.0, 0.0];
            let pitch = next() * 1.6 - 0.6;
            let yaw = next() * 0.6 - 0.3;
            let launch = Launch::of(
                feet,
                [next() * 0.2 - 0.1, 0.0, next() * 0.2 - 0.1],
                [yaw.cos(), 0.0, yaw.sin()],
                pitch,
            );
            let at = [next() * 14.0 + 1.0, next() * 6.0 + 8.0, next() * 6.0 - 3.0];
            let walk = next() * 0.1;
            let body = match i % 3 {
                0 => lesser_body(crate::world::KIND_CHUM, at, [-1.0, 0.0], [-walk, 0.0, 0.0])
                    .unwrap(),
                1 => lesser_body(
                    crate::world::KIND_SMALLFRY,
                    at,
                    [0.0, 1.0],
                    [0.0, 0.0, walk],
                )
                .unwrap(),
                _ => Body {
                    a: at,
                    b: at,
                    r: 1.2,
                    v: [0.0, walk * 0.5, 0.0],
                },
            };
            let theta = next() * 0.2 - 0.1;
            let most = if i % 2 == 0 { MOST_AGES } else { LOB_AGES };
            let stage = (i % 4 < 2).then_some(&grid);
            let now = meets_body(&mut launch.flight(theta), stage, &body, most);
            let before = to_the_end(&mut launch.flight(theta), stage, &body, most);
            assert_eq!(now, before, "{i}: {launch:?} {theta} {body:?} {most}");
            met += usize::from(now.is_some());
            // How many it stopped following early, a flight that went under the body before it went past it
            let mut f = launch.flight(theta);
            let low = body.a[1].min(body.b[1]) - body.r - SHOT_RADIUS;
            under += usize::from(
                now.is_none()
                    && (0..most).any(|_| {
                        f.step();
                        f.at[1] < low && f.vel[1] < 0.0
                    }),
            );
        }
        assert!(met > 800 && under > 2_000, "{met} {under}");
    }
}
