//! The eight fish on a Fish Stick, shot from the ground.
//!
//! - **The fish** ([`Fish`]) stand on a circle round the column's top and turn together, faster
//!   up to a limit.
//! - **A shot** at them goes by [`crate::shot`]: it is stopped by a living fish, the column's
//!   post ([`column_meets`]) or the stage ([`first_contact`]).
//! - **The aim** ([`spot`]) is the one place on the circle the gun is put on from a stand, for
//!   the drive, the hands and the runs alike: the shot passes there within reach of a fish,
//!   clear of the column.

use crate::geom::{flat, toward};
use crate::world::{Foe, KIND_PILLAR};
use gameplay_data::state::{Entity, WEAK_POINTS};

/// The fish's circle round the Fish Stick's place and its height over it, once they shoot
pub const CIRCLE: f32 = 4.574;
pub const HEIGHT: f32 = 11.54;
/// A fish's radius, and how near a shot's middle comes to hit one: the two radii
/// ([`crate::shot::SHOT_RADIUS`])
pub const BODY: f32 = 1.0;
pub const MEETS: f32 = BODY + crate::shot::SHOT_RADIUS;
/// A fish's HP
pub const HP: i32 = 320;
/// How much faster they turn each frame, and the fastest, radians a frame
pub const TURN_GAIN: f32 = 2.0 / 60.0 * core::f32::consts::PI / 180.0;
pub const TURN_MOST: f32 = 3.0 * core::f32::consts::PI / 180.0;
/// Frames from its landing to the fish shooting, when they are on the circle
pub const LAND_FRAMES: f32 = 60.0;
/// Each fish's flat distance from the Fish Stick's place and its height over it at every
/// [`LAND_STEP`]th frame of the landing, as measured in play; they do not turn yet
const LAND_POSE: [(f32, f32); 15] = [
    (3.73, 14.68),
    (3.89, 13.96),
    (4.08, 13.33),
    (4.26, 12.71),
    (4.40, 12.11),
    (4.51, 11.58),
    (4.60, 11.15),
    (4.65, 10.84),
    (4.68, 10.70),
    (4.66, 10.81),
    (4.58, 11.18),
    (4.50, 11.58),
    (4.46, 11.77),
    (4.49, 11.72),
    (4.54, 11.62),
];
const LAND_STEP: f32 = 4.0;

/// That distance and height at a frame of the landing, which ends on the circle
fn land_pose(frame: f32) -> (f32, f32) {
    let at = frame / LAND_STEP;
    let (i, u) = (at.floor() as usize, at.fract());
    let mark = |i: usize| LAND_POSE.get(i).copied().unwrap_or((CIRCLE, HEIGHT));
    let ((r0, h0), (r1, h1)) = (mark(i), mark(i + 1));
    (r0 + (r1 - r0) * u, h0 + (h1 - h0) * u)
}

/// The column: a square post, narrower from its foot to its top
pub const POST_FOOT: f32 = 0.79;
pub const POST_TOP: f32 = 1.06;
pub const POST_FROM: f32 = 0.0;
pub const POST_TALL: f32 = 10.0;
pub const POST_CORNER: f32 = POST_TOP * core::f32::consts::SQRT_2;
/// The post as a round to a shot's centre a few units over its foot, whatever its turn: half-width
/// 0.8 to 0.9 there, its corners 1.2 off, and the shot's own 0.2
pub const POST_ROUND: f32 = 1.05;
/// Two triangles for each of its sides and its two ends, in its own frame
fn post_triangles() -> impl Iterator<Item = [[f32; 3]; 3]> {
    let corner = |k: usize, up: bool| {
        let (half, y) = if up {
            (POST_TOP, POST_TALL)
        } else {
            (POST_FOOT, POST_FROM)
        };
        let side = |out: bool| if out { half } else { -half };
        [side(k % 4 == 1 || k % 4 == 2), y, side(k % 4 >= 2)]
    };
    let sides = (0..4).flat_map(move |k| {
        let (a, b) = (corner(k, false), corner(k + 1, true));
        [[a, corner(k + 1, false), b], [a, b, corner(k, true)]]
    });
    let ends = [false, true].into_iter().flat_map(move |up| {
        let c = |k| corner(k, up);
        [[c(0), c(1), c(2)], [c(0), c(2), c(3)]]
    });
    sides.chain(ends)
}
/// How near the circle the aim's shot must come for [`spot`] to keep the first place it tries, and
/// the most it may
const SURE: f32 = 0.6;
/// The step of [`spot`]'s search round the circle, and how far round it goes, radians
const SEARCH_STEP: f32 = 5.0 * core::f32::consts::PI / 180.0;
const SEARCH_STEPS: i32 = 36;

std::thread_local! {
    /// [`spot`]'s answers by the eighths of a unit of the feet's distance off the axis and height over its foot
    static SPOTS: core::cell::RefCell<std::collections::HashMap<[i32; 2], Option<f32>>> =
        core::cell::RefCell::new(std::collections::HashMap::new());
}

/// The place on the circle round an axis at a bearing (radians, `atan2(z, x)`)
pub fn circle_point(axis: [f32; 3], angle: f32) -> [f32; 3] {
    [
        axis[0] + angle.cos() * CIRCLE,
        axis[1] + HEIGHT,
        axis[2] + angle.sin() * CIRCLE,
    ]
}

/// How far a point is from the circle round an axis
pub fn off_circle(axis: [f32; 3], p: [f32; 3]) -> f32 {
    (flat(p, axis) - CIRCLE).hypot(p[1] - (axis[1] + HEIGHT))
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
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
fn add_scaled(a: [f32; 3], b: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
}

/// The nearest point of a triangle to a point (Ericson's regions)
fn nearest_on_triangle(p: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return add_scaled(a, ab, d1 / (d1 - d3));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return add_scaled(a, ac, d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return add_scaled(b, sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    add_scaled(add_scaled(a, ab, vb * denom), ac, vc * denom)
}

/// The least root in 0..=1 of `a t² + b t + c = 0`
fn first_root(a: f32, b: f32, c: f32) -> Option<f32> {
    if a.abs() < 1e-12 {
        if b.abs() < 1e-12 {
            return None;
        }
        let t = -c / b;
        return (0.0..=1.0).contains(&t).then_some(t);
    }
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return None;
    }
    let s = disc.sqrt();
    let (t0, t1) = ((-b - s) / (2.0 * a), (-b + s) / (2.0 * a));
    [t0.min(t1), t0.max(t1)]
        .into_iter()
        .find(|t| (0.0..=1.0).contains(t))
}

/// Where along a step from `p` to `q` a sphere of `r` first touches a triangle: already touching,
/// then its faces' planes at `r`, its edges, its corners
fn sweep_triangle(
    p: [f32; 3],
    q: [f32; 3],
    r: f32,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
) -> Option<f32> {
    let near = nearest_on_triangle(p, a, b, c);
    if dot(sub(p, near), sub(p, near)) <= r * r {
        return Some(0.0);
    }
    let v = sub(q, p);
    let mut first: Option<f32> = None;
    let mut take = |t: f32| {
        if first.is_none_or(|f| t < f) {
            first = Some(t);
        }
    };
    let n = cross(sub(b, a), sub(c, a));
    let len = dot(n, n).sqrt();
    if len > 1e-12 {
        let n = [n[0] / len, n[1] / len, n[2] / len];
        let nv = dot(n, v);
        if nv.abs() > 1e-12 {
            for sign in [1.0f32, -1.0] {
                let t = (sign * r - dot(n, sub(p, a))) / nv;
                if (0.0..=1.0).contains(&t) {
                    let h = add_scaled(add_scaled(p, v, t), n, -sign * r);
                    let inside = dot(cross(sub(b, a), sub(h, a)), n) >= 0.0
                        && dot(cross(sub(c, b), sub(h, b)), n) >= 0.0
                        && dot(cross(sub(a, c), sub(h, c)), n) >= 0.0;
                    if inside {
                        take(t);
                    }
                }
            }
        }
    }
    for (e0, e1) in [(a, b), (b, c), (c, a)] {
        let e = sub(e1, e0);
        let ee = dot(e, e);
        if ee < 1e-12 {
            continue;
        }
        let m = sub(p, e0);
        let m_perp = add_scaled(m, e, -dot(m, e) / ee);
        let v_perp = add_scaled(v, e, -dot(v, e) / ee);
        if let Some(t) = first_root(
            dot(v_perp, v_perp),
            2.0 * dot(m_perp, v_perp),
            dot(m_perp, m_perp) - r * r,
        ) {
            let u = dot(sub(add_scaled(p, v, t), e0), e) / ee;
            if (0.0..=1.0).contains(&u) {
                take(t);
            }
        }
    }
    for corner in [a, b, c] {
        let m = sub(p, corner);
        if let Some(t) = first_root(dot(v, v), 2.0 * dot(m, v), dot(m, m) - r * r) {
            take(t);
        }
    }
    first
}

/// Where along a step from `p` to `q` a sphere of `r` first meets the post on `axis` turned to its flat facing `forward`
/// ([`post_triangles`]), if it does: in the post's frame (x across the facing, z along it), each triangle swept
pub fn column_meets(
    axis: [f32; 3],
    forward: [f32; 2],
    p: [f32; 3],
    q: [f32; 3],
    r: f32,
) -> Option<f32> {
    // Clear of it at a glance: under or over it, or by more than its corner off its axis
    if p[1].max(q[1]) < axis[1] + POST_FROM - r || p[1].min(q[1]) > axis[1] + POST_TALL + r {
        return None;
    }
    let (dx, dz, vx, vz) = (p[0] - axis[0], p[2] - axis[2], q[0] - p[0], q[2] - p[2]);
    let vv = vx * vx + vz * vz;
    let s = if vv > 1e-12 {
        (-(dx * vx + dz * vz) / vv).clamp(0.0, 1.0)
    } else {
        0.0
    };
    if (dx + vx * s).hypot(dz + vz * s) > POST_CORNER + r {
        return None;
    }
    let n = forward[0].hypot(forward[1]);
    let (fx, fz) = if n > 1e-6 {
        (forward[0] / n, forward[1] / n)
    } else {
        (1.0, 0.0)
    };
    let local = |w: [f32; 3]| {
        let (x, z) = (w[0] - axis[0], w[2] - axis[2]);
        [x * fz - z * fx, w[1] - axis[1], x * fx + z * fz]
    };
    let (lp, lq) = (local(p), local(q));
    post_triangles()
        .filter_map(|[a, b, c]| sweep_triangle(lp, lq, r, a, b, c))
        .min_by(|a, b| a.total_cmp(b))
}

/// Where along a step a sphere of `r` first meets the post however it is turned: a cylinder of its top corner's distance off the axis
/// ([`POST_CORNER`]), from its foot to its top, which holds the post in every turn ([`spot`]'s, so that its shot clears the post)
pub fn column_round_meets(axis: [f32; 3], p: [f32; 3], q: [f32; 3], r: f32) -> Option<f32> {
    let big = POST_CORNER + r;
    let (y0, y1) = (axis[1] + POST_FROM - r, axis[1] + POST_TALL + r);
    let (vx, vy, vz) = (q[0] - p[0], q[1] - p[1], q[2] - p[2]);
    let (dx, dz) = (p[0] - axis[0], p[2] - axis[2]);
    let a = vx * vx + vz * vz;
    let b = 2.0 * (dx * vx + dz * vz);
    let c = dx * dx + dz * dz - big * big;
    let (t0, t1) = if a < 1e-12 {
        if c > 0.0 {
            return None;
        }
        (f32::NEG_INFINITY, f32::INFINITY)
    } else {
        let disc = b * b - 4.0 * a * c;
        if disc < 0.0 {
            return None;
        }
        let s = disc.sqrt();
        ((-b - s) / (2.0 * a), (-b + s) / (2.0 * a))
    };
    let (u0, u1) = if vy.abs() < 1e-12 {
        if p[1] < y0 || p[1] > y1 {
            return None;
        }
        (f32::NEG_INFINITY, f32::INFINITY)
    } else {
        let (ta, tb) = ((y0 - p[1]) / vy, (y1 - p[1]) / vy);
        (ta.min(tb), ta.max(tb))
    };
    let from = t0.max(u0).max(0.0);
    let to = t1.min(u1).min(1.0);
    (from <= to).then_some(from)
}

/// The share along a step from `p` to `q` where it first comes within `r` of a point, if it does
pub fn point_meets(p: [f32; 3], q: [f32; 3], c: [f32; 3], r: f32) -> Option<f32> {
    let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
    let m = [p[0] - c[0], p[1] - c[1], p[2] - c[2]];
    let a = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let b = 2.0 * (m[0] * d[0] + m[1] * d[1] + m[2] * d[2]);
    let cc = m[0] * m[0] + m[1] * m[1] + m[2] * m[2] - r * r;
    if cc <= 0.0 {
        return Some(0.0);
    }
    if a < 1e-12 {
        return None;
    }
    let disc = b * b - 4.0 * a * cc;
    if disc < 0.0 {
        return None;
    }
    let t = (-b - disc.sqrt()) / (2.0 * a);
    (0.0..=1.0).contains(&t).then_some(t)
}

/// The shot the drive's aim at a point gives from standing feet: the aim's flat way on it, the pitch the solve asks capped at the camera's
/// [`crate::control::PITCH_END`], no spread (the shot's law, [`crate::shot`])
pub fn aimed_flight(feet: [f32; 3], point: [f32; 3]) -> crate::shot::Flight {
    let to = toward(feet, point);
    let pitch = crate::gun::solve(feet, to, point)
        .pitch
        .clamp(-1.0, crate::control::PITCH_END);
    let aim = [to[0], 0.0, to[1]];
    let d = crate::shot::nominal(aim, pitch);
    let (dir, base) = crate::shot::launch(d, [0.0; 3], d, 0);
    crate::shot::Flight::new(crate::shot::muzzle(feet, aim, pitch), dir, base, 0.0)
}

/// How near a flight comes to the circle round an axis before the column stops it or it falls away under the fish: its nearest, eight
/// points a step
pub fn passes(axis: [f32; 3], mut f: crate::shot::Flight) -> f32 {
    let mut near = f32::INFINITY;
    while f.age < crate::shot::LOB_AGES {
        let p = f.at;
        f.step();
        let q = f.at;
        let stop = column_round_meets(axis, p, q, crate::shot::SHOT_RADIUS).unwrap_or(1.0);
        for i in 0..=8 {
            let t = i as f32 / 8.0;
            if t > stop {
                return near;
            }
            near = near.min(off_circle(
                axis,
                [
                    p[0] + (q[0] - p[0]) * t,
                    p[1] + (q[1] - p[1]) * t,
                    p[2] + (q[2] - p[2]) * t,
                ],
            ));
        }
        if stop < 1.0 || (f.vel[1] < 0.0 && q[1] < axis[1] + HEIGHT - 2.0) {
            break;
        }
    }
    near
}

/// The place on a Fish Stick's circle the gun is put on from feet at a place, if a shot from there
/// comes by its fish: the one function the drive's aim, the hands' and the mind's runs take it from
pub fn spot(axis: [f32; 3], feet: [f32; 3]) -> Option<[f32; 3]> {
    // All of it turns with the feet round the axis (the aim, the muzzle, the flight, the circle and the column): found once for the feet's
    // distance off the axis and height over its foot, to an eighth of a unit, as an angle from their bearing
    let eighth = |v: f32| (v * 8.0).round() as i32;
    let (off, up) = (flat(feet, axis), feet[1] - axis[1]);
    let key = [eighth(off), eighth(up)];
    let rel = match SPOTS.with(|s| s.borrow().get(&key).copied()) {
        Some(known) => known,
        None => {
            let found = search(key[0] as f32 / 8.0, key[1] as f32 / 8.0);
            SPOTS.with(|s| {
                let mut s = s.borrow_mut();
                if s.len() > 65536 {
                    s.clear();
                }
                s.insert(key, found);
            });
            found
        }
    }?;
    let from = toward(axis, feet);
    Some(circle_point(axis, from[1].atan2(from[0]) + rel))
}

/// The frames from a look at the fish to the shot let go at what it saw
pub const LEAD: i32 = 6;
/// How far round from the spot a fish is led to, radians, and how near its place a shot has to come
const LED_WITHIN: f32 = 1.2;
const LED_NEAR: f32 = 0.9;
/// The gun waits at the spot for a fish no longer than this, frames
pub const WAITS: f32 = 30.0;

/// Where a shot let go in [`LEAD`] frames meets the living fish that is nearest the spot then, from
/// feet at a place; with none about there the spot itself and the frames till one comes by
///
/// Kept for the last one asked for: a step asks for it to pick the gun's target, to turn onto it and to hold the trigger
pub fn led(
    fish: &Fish,
    hp: &[i32; WEAK_POINTS],
    feet: [f32; 3],
    t: f32,
) -> Option<([f32; 3], f32)> {
    type Asked = (Fish, [i32; WEAK_POINTS], [f32; 3], f32);
    type Led = Option<([f32; 3], f32)>;
    std::thread_local! {
        static LAST: core::cell::Cell<Option<(Asked, Led)>> =
            const { core::cell::Cell::new(None) };
    }
    let asked = (*fish, *hp, feet, t);
    match LAST.get() {
        Some((of, led)) if of == asked => led,
        _ => {
            let led = led_worked(fish, hp, feet, t);
            LAST.set(Some((asked, led)));
            led
        }
    }
}

fn led_worked(
    fish: &Fish,
    hp: &[i32; WEAK_POINTS],
    feet: [f32; 3],
    t: f32,
) -> Option<([f32; 3], f32)> {
    use core::f32::consts::{PI, TAU};
    let spot = spot(fish.axis, feet)?;
    let bearing = |p: [f32; 3]| (p[2] - fish.axis[2]).atan2(p[0] - fish.axis[0]);
    let to = bearing(spot);
    // The frames of a shot's flight to the circle
    let mut f = aimed_flight(feet, spot);
    let mut best = f32::MAX;
    let mut flies = 0;
    while f.age < crate::shot::LOB_AGES {
        f.step();
        let off = off_circle(fish.axis, f.at);
        if off < best {
            (best, flies) = (off, f.age);
        } else if best <= MEETS {
            break;
        }
    }
    let then = t + (LEAD + flies as i32) as f32;
    let mut led: Option<(f32, f32)> = None;
    let mut wait = f32::MAX;
    for k in (0..WEAK_POINTS).filter(|k| hp[*k] > 0) {
        let Some(at) = fish.at(k, then) else { continue };
        let angle = bearing(at);
        let short = (to - angle).rem_euclid(TAU);
        wait = wait.min(short / TURN_MOST);
        let off = if short > PI { TAU - short } else { short };
        if off <= LED_WITHIN && led.is_none_or(|(b, _)| off < b) {
            led = Some((off, angle));
        }
    }
    if let Some((off, angle)) = led {
        let p = circle_point(fish.axis, angle);
        if off < 0.1 || passes(fish.axis, aimed_flight(feet, p)) <= LED_NEAR {
            return Some((p, 0.0));
        }
    }
    (wait < f32::MAX).then_some((spot, wait))
}

/// [`spot`]'s search for feet `off` from an axis at the origin along +x and `up` over its foot: the spot's angle from the feet's bearing. None
/// at once where even the steepest shot the camera gives tops out short of what meets a fish
fn search(off: f32, up: f32) -> Option<f32> {
    let axis = [0.0; 3];
    let feet = [off, up, 0.0];
    let steepest = {
        let d = crate::shot::nominal([1.0, 0.0, 0.0], crate::control::PITCH_END);
        let (dir, base) = crate::shot::launch(d, [0.0; 3], d, 0);
        let mut f = crate::shot::Flight::new(
            crate::shot::muzzle(feet, [1.0, 0.0, 0.0], crate::control::PITCH_END),
            dir,
            base,
            0.0,
        );
        let mut top = f.at[1];
        while f.age < crate::shot::LOB_AGES && f.vel[1] > 0.0 {
            f.step();
            top = top.max(f.at[1]);
        }
        top
    };
    if steepest < HEIGHT - MEETS {
        return None;
    }
    let base = crate::stands::fish_in_reach_sums(axis, feet).unwrap_or(0.0);
    let mut best: Option<(f32, f32)> = None;
    for k in 0..=SEARCH_STEPS {
        for sign in [1.0f32, -1.0] {
            if k == 0 && sign < 0.0 {
                continue;
            }
            let angle = base + sign * k as f32 * SEARCH_STEP;
            let near = passes(axis, aimed_flight(feet, circle_point(axis, angle)));
            if near <= SURE {
                return Some(angle);
            }
            if best.is_none_or(|(b, _)| near < b) {
                best = Some((near, angle));
            }
        }
    }
    best.filter(|(near, _)| *near <= MEETS)
        .map(|(_, angle)| angle)
}

/// A Fish Stick's fish as the look begins: where they turn round and how far into the turning they are
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fish {
    /// The column's foot: its place once down, its landing on its way
    pub axis: [f32; 3],
    /// Each fish's bearing round it (radians, `atan2(z, x)`) and its HP, 0 or less dead
    pub angle: [f32; WEAK_POINTS],
    pub hp: [i32; WEAK_POINTS],
    /// Frames into its attack at the look's start (its state time); less than 0 by the frames to its attack
    pub st: f32,
    /// Its flat facing, which its post's sides go along and across ([`column_meets`]); on
    /// its way, its facing then
    pub forward: [f32; 2],
    /// Each bearing's cosine and sine, for turning them all at once ([`Fish::meets_any`])
    turn_base: [[f32; 2]; WEAK_POINTS],
}

/// The angle turned from the attack's start to state time `s` (frames, any real): the sum of each frame's step, `min(j * TURN_GAIN,
/// TURN_MOST)` for `j` below `s`
fn turned(s: f32) -> f32 {
    let s = s.max(0.0);
    let cap = TURN_MOST / TURN_GAIN + 1.0;
    if s <= cap {
        TURN_GAIN * s * (s - 1.0).max(0.0) / 2.0
    } else {
        TURN_GAIN * cap * (cap - 1.0) / 2.0 + TURN_MOST * (s - cap)
    }
}

/// The places of a Fish Stick's fish in a row that has none (an old log's), by the law: about the
/// way it faces the bearings its landing keeps, and its attack's turn since
pub fn place(e: &mut Entity) {
    let st = match e.behaviour_state {
        8 => e.state_time - LAND_FRAMES,
        9 => e.state_time,
        _ => return,
    };
    if e.kind != KIND_PILLAR || !st.is_finite() || e.weak.iter().any(|q| crate::geom::finite(*q)) {
        return;
    }
    let mut fish = Fish::landing(e.position, [e.forward[0], e.forward[2]]);
    let way = e.forward[2].atan2(e.forward[0]) + turned(st);
    fish.angle = fish.angle.map(|a| a + way);
    fish.turn_base = fish.angle.map(|a| [a.cos(), a.sin()]);
    fish.st = st;
    e.weak = core::array::from_fn(|k| fish.at(k, 0.0).unwrap_or([f32::NAN; 3]));
}

impl Fish {
    /// As it lands. The bearings stay as they are until the fish shoot
    pub(crate) fn landing(axis: [f32; 3], forward: [f32; 2]) -> Self {
        let angle = core::array::from_fn(|k| (90.0 - 45.0 * k as f32).to_radians());
        Self {
            axis,
            forward,
            st: -LAND_FRAMES,
            hp: [HP; WEAK_POINTS],
            angle,
            turn_base: angle.map(|a| [a.cos(), a.sin()]),
        }
    }

    /// Express a row's bearings on a run which began `frames` earlier.
    pub(crate) fn starting_at(&mut self, frames: i32) {
        let before = turned(self.st);
        self.st -= frames as f32;
        let shift = turned(self.st) - before;
        if shift != 0.0 {
            self.angle = self.angle.map(|a| a + shift);
            self.turn_base = self.angle.map(|a| [a.cos(), a.sin()]);
        }
    }

    /// A Fish Stick's fish, from its row: on its way (states 4 to 7) it comes down at its landing
    /// `opens + 30` frames on (`opens` the schedule's, which is 30 into its landing) and attacks
    /// [`LAND_FRAMES`] after; in its landing the attack is [`LAND_FRAMES`] after its start; in its
    /// attack by its state time
    pub fn of(s: &Foe, opens: f32) -> Option<Self> {
        if s.raw.kind != KIND_PILLAR || !s.alive() {
            return None;
        }
        let beh = s.raw.behaviour_state;
        let t = if s.raw.state_time.is_finite() {
            s.raw.state_time
        } else {
            0.0
        };
        let (axis, st) = match beh {
            9 => (s.pos, t),
            8 => (s.pos, t - LAND_FRAMES),
            4..=7 => (
                crate::tactics::landing_of(s)?,
                -(opens + LAND_FRAMES - crate::schedule::FISH_OPENS),
            ),
            _ => return None,
        };
        let hp: [i32; WEAK_POINTS] = core::array::from_fn(|k| {
            if k < s.raw.hp.len() {
                s.raw.hp[k]
            } else {
                s.raw.hp_past.get(k - s.raw.hp.len()).copied().unwrap_or(0)
            }
        });
        let mut angle = [0.0f32; WEAK_POINTS];
        for k in 0..WEAK_POINTS {
            // A dead fish's place is no matter: it meets nothing
            let w = match s.weak(k) {
                Some(w) => w,
                None if hp[k] <= 0 => continue,
                None => return None,
            };
            let d = toward(s.pos, w);
            angle[k] = d[1].atan2(d[0]);
        }
        Some(Self {
            axis,
            angle,
            hp,
            st,
            forward: crate::geom::unit2([s.raw.forward[0], s.raw.forward[2]]),
            turn_base: angle.map(|a| [a.cos(), a.sin()]),
        })
    }

    /// Where fish `k` is `t` frames into the look: on the circle once its attack has begun, in its landing at the landing's pose of the frame
    /// ([`land_pose`]), none before it (on its way: up the column's top and out of
    /// reach)
    pub fn at(&self, k: usize, t: f32) -> Option<[f32; 3]> {
        let s = self.st + t;
        if s < -LAND_FRAMES {
            return None;
        }
        if s < 0.0 {
            let (r, h) = land_pose(s + LAND_FRAMES);
            let a = self.angle[k];
            return Some([
                self.axis[0] + a.cos() * r,
                self.axis[1] + h,
                self.axis[2] + a.sin() * r,
            ]);
        }
        Some(circle_point(
            self.axis,
            self.angle[k] + turned(s) - turned(self.st.max(0.0)),
        ))
    }

    /// Where along a shot's step from `p` to `q`, taken `t` frames into the look, it meets fish
    /// `k`: the step in the fish's own frame, from where the fish is at its start to where it is at
    /// its end
    pub fn meets(&self, k: usize, t: f32, p: [f32; 3], q: [f32; 3]) -> Option<f32> {
        let (c0, c1) = (self.at(k, t)?, self.at(k, t + 1.0)?);
        point_meets(sub(p, c0), sub(q, c1), [0.0; 3], MEETS)
    }

    /// The first of the living fish (by `hp`) a shot's step from `p` to `q`, taken `t` frames into the look, meets, and where along it: as
    /// [`Fish::meets`] for each, the turn's cosine and sine found once a frame for all of them, and none looked at when the step keeps
    /// farther off the circle than what meets one (a fish's place goes along a chord of it, at most 0.002 inside it at 3 degrees)
    pub fn meets_any(
        &self,
        hp: &[i32; WEAK_POINTS],
        t: f32,
        p: [f32; 3],
        q: [f32; 3],
    ) -> Option<(f32, usize)> {
        let (s0, s1) = (self.st + t, self.st + t + 1.0);
        if s0 >= 0.0 {
            let len = dot(sub(q, p), sub(q, p)).sqrt();
            if off_circle(self.axis, p) - len - 0.002 > MEETS {
                return None;
            }
            let turn_at = |s: f32| {
                let d = turned(s) - turned(self.st.max(0.0));
                [d.cos(), d.sin()]
            };
            let (r0, r1) = (turn_at(s0), turn_at(s1));
            let place = |k: usize, r: [f32; 2]| {
                let b = self.turn_base[k];
                [
                    self.axis[0] + CIRCLE * (b[0] * r[0] - b[1] * r[1]),
                    self.axis[1] + HEIGHT,
                    self.axis[2] + CIRCLE * (b[1] * r[0] + b[0] * r[1]),
                ]
            };
            let mut best: Option<(f32, usize)> = None;
            for k in (0..WEAK_POINTS).filter(|k| hp[*k] > 0) {
                let (c0, c1) = (place(k, r0), place(k, r1));
                if let Some(at) = point_meets(sub(p, c0), sub(q, c1), [0.0; 3], MEETS)
                    && best.is_none_or(|b| at < b.0)
                {
                    best = Some((at, k));
                }
            }
            return best;
        }
        (0..WEAK_POINTS)
            .filter(|k| hp[*k] > 0)
            .filter_map(|k| self.meets(k, t, p, q).map(|at| (at, k)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// How many are alive by their HP
    pub fn alive(hp: &[i32; WEAK_POINTS]) -> usize {
        hp.iter().filter(|h| **h > 0).count()
    }
}

/// Frames from `start` frames into the look to the last fish's death, the gun held on the spot from
/// feet standing at a place ([`spot`]) and fired each [`crate::gun::shot_frames`] from `start`,
/// each shot's flight the aim's ([`aimed_flight`], no spread) to the column or the stage, a fish
/// met where the orbit has it taking the damage of the shot's age ([`crate::shot::damage_at`]);
/// none without a spot, or if they are not all dead within `most` frames
pub fn kill_frames(
    fish: &Fish,
    feet: [f32; 3],
    start: f32,
    most: f32,
    grid: Option<&crate::terrain::Grid>,
) -> Option<f32> {
    // Over the spread's own law, its median ([`kill_frames_odds`])
    kill_frames_odds(fish, feet, start, most, grid)
}

/// What a shot meets first
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Contact {
    /// A fish by slot, at an age
    Fish(usize, u32),
    /// The column, at an age
    Column(u32),
    /// The stage, at an age
    Stage(u32),
    Nothing,
}

/// A shot launched `t0` frames into the look, swept from each age's place to the next against the
/// living fish (by `hp`) where the orbit has them at `t0` and that age ([`Fish::meets_any`]) and
/// the post, the nearer along the step first; then the stage, only along the way to what it met:
/// before it, the stage was met first
pub fn first_contact(
    fish: &Fish,
    hp: &[i32; WEAK_POINTS],
    mut f: crate::shot::Flight,
    t0: f32,
    grid: Option<&crate::terrain::Grid>,
) -> Contact {
    let start = f;
    let mut met: Option<(u32, f32, Contact)> = None;
    while f.age < crate::shot::LOB_AGES {
        let p = f.at;
        let age = f.age;
        f.step();
        let q = f.at;
        let fish_met = fish
            .meets_any(hp, t0 + age as f32, p, q)
            .map(|(t, k)| (t, Contact::Fish(k, age)));
        let post = column_meets(fish.axis, fish.forward, p, q, crate::shot::SHOT_RADIUS)
            .map(|t| (t, Contact::Column(age)));
        if let Some((t, c)) = [fish_met, post]
            .into_iter()
            .flatten()
            .min_by(|a, b| a.0.total_cmp(&b.0))
        {
            met = Some((age, t, c));
            break;
        }
        // Fallen away under the fish and the column's top, it meets none of them again
        if f.vel[1] < 0.0 && q[1] < fish.axis[1] - 2.0 {
            break;
        }
    }
    let Some((age, t, c)) = met else {
        return Contact::Nothing;
    };
    let Some(g) = grid else { return c };
    let mut f = start;
    while f.age <= age {
        let p = f.at;
        let a = f.age;
        f.step();
        if let Some(s) = crate::shot::stage_meets(g, p, f.at)
            && (a < age || s <= t)
        {
            return Contact::Stage(a);
        }
    }
    c
}

/// The most fish one shot is followed past ([`Passes`]): a flight crosses the circle twice at the most, by a fish or two each time
pub const PASSES_MOST: usize = 4;

/// The fish a shot comes by on its way, in turn ([`comes_by`]): each one's slot and the damage it does there, no more than kills the
/// healthiest of them ([`FishOdds::hp_most`]), so that an age that changes nothing is no other outcome; and the age it meets the first at,
/// which is not told apart
#[derive(Clone, Copy, Debug, Default)]
pub struct Passes {
    n: u8,
    fish: [(u8, i16); PASSES_MOST],
    pub age: u8,
}

impl PartialEq for Passes {
    fn eq(&self, other: &Self) -> bool {
        self.fish() == other.fish()
    }
}

impl Passes {
    /// The fish it comes by, in turn, and the damage to each
    pub fn fish(&self) -> &[(u8, i16)] {
        &self.fish[..usize::from(self.n)]
    }
}

/// A flight of a shot's fan as the fish see it ([`fan_path`]): its places by age, to where the post stops it (the step and where along it:
/// a fish met on that step no later is met first) or to where it can meet no fish again; and where the stage stops it, looked at only as far
/// as a fish met asks ([`Path::stage_by`]: it is met before a fish on its step): [`first_contact`]'s order
struct Path {
    at: Vec<[f32; 3]>,
    /// The steps that come near the circle of the attack's fish ([`Fish::step_frames`]'s bound): the only ones that can meet one there;
    /// and those near where any fish is in its landing or attack, the only ones that can meet one at all ([`near_band`])
    ring: Vec<u16>,
    band: Vec<u16>,
    post: Option<(usize, f32)>,
    /// The steps the stage has been looked at on, and where it stops the flight if on one of them
    stage: core::cell::Cell<(usize, Option<(usize, f32)>)>,
}

impl Path {
    /// Where the stage stops the flight, if it does by step `a` (looked at on the steps up to it once, and kept)
    fn stage_by(&self, grid: &crate::terrain::Grid, a: usize) -> Option<(usize, f32)> {
        let (mut looked, stop) = self.stage.get();
        if stop.is_some() || looked > a {
            return stop.filter(|(sa, _)| *sa <= a);
        }
        while looked <= a && looked + 1 < self.at.len() {
            if let Some(s) = crate::shot::stage_meets(grid, self.at[looked], self.at[looked + 1]) {
                self.stage.set((looked + 1, Some((looked, s))));
                return Some((looked, s));
            }
            looked += 1;
        }
        self.stage.set((looked, None));
        None
    }
}

/// The lowest a fish is over its Fish Stick's foot, in its landing or its attack, and the farthest off its axis ([`LAND_POSE`], [`HEIGHT`],
/// [`CIRCLE`])
const LOWEST: f32 = 10.695;
const WIDEST: f32 = 4.679;
/// The most flights [`fan_path`] keeps on a thread before it begins again (some 300 bytes each)
const PATHS_KEPT: usize = 65536;

std::thread_local! {
    /// The fan's flights by their launch, angle, Fish Stick and stage ([`fan_path`])
    static PATHS: core::cell::RefCell<crate::navtable::FxMap<[u32; 17], std::rc::Rc<Path>>> =
        core::cell::RefCell::new(Default::default());
    /// And the fans by their launch, swerve, Fish Stick and stage ([`fan_of`])
    static FANS: core::cell::RefCell<crate::navtable::FxMap<[u32; 17], std::rc::Rc<Fan>>> =
        core::cell::RefCell::new(Default::default());
}

/// What a flight of a launch is kept by: the launch, the angle (or the swerve, for its fan), the Fish Stick's axis and facing, the stage
fn fan_key(
    fish: &Fish,
    launch: &crate::shot::Launch,
    angle: f32,
    grid: Option<&crate::terrain::Grid>,
) -> [u32; 17] {
    let g = grid.map_or(0, |g| g as *const crate::terrain::Grid as usize as u64);
    let b = |v: f32| v.to_bits();
    [
        b(launch.origin[0]),
        b(launch.origin[1]),
        b(launch.origin[2]),
        b(launch.nominal[0]),
        b(launch.nominal[1]),
        b(launch.nominal[2]),
        b(launch.vel[0]),
        b(launch.vel[1]),
        b(launch.vel[2]),
        b(angle),
        b(fish.axis[0]),
        b(fish.axis[1]),
        b(fish.axis[2]),
        b(fish.forward[0]),
        b(fish.forward[1]),
        g as u32,
        (g >> 32) as u32,
    ]
}

/// A launch's fan as the fish see it ([`fan_of`]): the flight of no turn, free (no post or stage stops it), and at each age the farthest
/// any flight of the spread's grid ([`crate::shot::ODDS_GRID`]) is from it then, for as long as any of them goes on; and the steps that come
/// near the attack's circle by that much more ([`Fan::may_meet`])
struct Fan {
    free: Vec<[f32; 3]>,
    off: Vec<f32>,
    ring: Vec<u16>,
    band: Vec<u16>,
}

/// The steps of a flight's places that come within `r` of the step of where any fish is in its landing or its attack: its distance off the
/// axis and height over it within [`LAND_POSE`]'s and the circle's, at any bearing (each fish is somewhere in that band, so that no other
/// step can meet one)
fn near_band(axis: [f32; 3], at: &[[f32; 3]], r: impl Fn(usize) -> f32) -> Vec<u16> {
    let (r_lo, r_hi, h_lo, h_hi) = LAND_POSE.iter().fold(
        (CIRCLE, CIRCLE, HEIGHT, HEIGHT),
        |(a, b, c, d), (rr, hh)| (a.min(*rr), b.max(*rr), c.min(*hh), d.max(*hh)),
    );
    (0..at.len().saturating_sub(1))
        .filter(|&a| {
            let p = at[a];
            let len = dot(sub(at[a + 1], p), sub(at[a + 1], p)).sqrt();
            let rho = flat(p, axis);
            let y = p[1] - axis[1];
            let dr = (r_lo - rho).max(rho - r_hi).max(0.0);
            let dh = (h_lo - y).max(y - h_hi).max(0.0);
            dr.hypot(dh) - len - 0.002 <= r(a)
        })
        .map(|a| a as u16)
        .collect()
}

/// The steps of a flight's places that come within what meets a fish (`r` of the step) of the attack's circle round an axis, as
/// [`Fish::step_frames`] bounds it: the fish of the attack are on it whatever its turn, so that only those steps can meet one
fn near_ring(axis: [f32; 3], at: &[[f32; 3]], r: impl Fn(usize) -> f32) -> Vec<u16> {
    (0..at.len().saturating_sub(1))
        .filter(|&a| {
            let len = dot(sub(at[a + 1], at[a]), sub(at[a + 1], at[a])).sqrt();
            off_circle(axis, at[a]) - len - 0.002 <= r(a)
        })
        .map(|a| a as u16)
        .collect()
}

/// The fan of a launch whose spread turns it by `swerve` at the most ([`Fan`]), kept on the thread as its flights are
fn fan_of(
    fish: &Fish,
    launch: &crate::shot::Launch,
    swerve: f32,
    grid: Option<&crate::terrain::Grid>,
) -> std::rc::Rc<Fan> {
    let key = fan_key(fish, launch, -1.0 - swerve, grid);
    if let Some(f) = FANS.with(|c| c.borrow().get(&key).cloned()) {
        return f;
    }
    // The grid's flights free, by the same ends as [`fan_path`]'s but the post's (no longer than these)
    let paths: Vec<Vec<[f32; 3]>> = crate::shot::ODDS_GRID
        .iter()
        .map(|g| free_flight(fish, launch, swerve * g))
        .collect();
    let long = paths.iter().map(|p| p.len()).max().unwrap_or(1);
    let mut f = launch.flight(0.0);
    let mut free = vec![f.at];
    while free.len() < long {
        f.step();
        free.push(f.at);
    }
    let off: Vec<f32> = (0..long)
        .map(|a| {
            paths
                .iter()
                .filter_map(|p| p.get(a))
                .map(|q| dot(sub(*q, free[a]), sub(*q, free[a])).sqrt())
                .fold(0.0, f32::max)
        })
        .collect();
    let reach = |a: usize| MEETS + FAN_SLACK.0 * off[a].max(off[a + 1]) + FAN_SLACK.1;
    let ring = near_ring(fish.axis, &free, reach);
    let band = near_band(fish.axis, &free, reach);
    let fan = std::rc::Rc::new(Fan {
        free,
        off,
        ring,
        band,
    });
    FANS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= PATHS_KEPT {
            c.clear();
        }
        c.insert(key, fan.clone());
    });
    fan
}

/// A flight of a launch turned by the spread's `theta`, free of the post and the stage, as far as it can meet a fish ([`fan_path`]'s ends
/// but the post's): its places by age
fn free_flight(fish: &Fish, launch: &crate::shot::Launch, theta: f32) -> Vec<[f32; 3]> {
    let mut f = launch.flight(theta);
    let mut at = vec![f.at];
    let low = fish.axis[1] + LOWEST - MEETS;
    let wide = WIDEST + MEETS;
    while f.age < crate::shot::LOB_AGES {
        let p = f.at;
        f.step();
        let q = f.at;
        at.push(q);
        if f.vel[1] < 0.0 && q[1] < low {
            break;
        }
        let off = flat(q, fish.axis);
        if off > wide && off > flat(p, fish.axis) {
            break;
        }
    }
    at
}

/// How much farther than the fan's grid a flight between its places may go from the flight of no turn, as a share and in units: the
/// grid's flights bound the fan's (its turn is about the shot's own up, and a flight goes as far off as it is turned), so that a shot whose
/// fan comes nowhere near a fish meets none at any draw
const FAN_SLACK: (f32, f32) = (1.25, 0.1);

impl Fan {
    /// Whether a flight of the fan launched `t0` frames into the look can come within what meets a fish of `mask`: the flight of no turn
    /// within that and as far as the fan goes off it ([`FAN_SLACK`])
    fn may_meet(&self, fish: &Fish, mask: u8, t0: f32) -> bool {
        let near = |a: usize| {
            let r = MEETS + FAN_SLACK.0 * self.off[a].max(self.off[a + 1]) + FAN_SLACK.1;
            fish.near_any(mask, t0 + a as f32, self.free[a], self.free[a + 1], r)
        };
        // In the attack only the steps by its circle can, else those by the band its fish are in
        if fish.st + t0 >= 0.0 {
            return self.ring.iter().any(|a| near(usize::from(*a)));
        }
        self.band.iter().any(|a| near(usize::from(*a)))
    }
}

/// The flight of a launch turned by the spread's `theta` against a Fish Stick's column and the stage, as far as it can meet a fish: kept on
/// the thread by all that makes it (it is the same for every shot of a launch, whatever its bias or frame)
fn fan_path(
    fish: &Fish,
    launch: &crate::shot::Launch,
    theta: f32,
    grid: Option<&crate::terrain::Grid>,
) -> std::rc::Rc<Path> {
    let key = fan_key(fish, launch, theta, grid);
    if let Some(p) = PATHS.with(|c| c.borrow().get(&key).cloned()) {
        return p;
    }
    let mut f = launch.flight(theta);
    let mut at = vec![f.at];
    let mut post = None;
    let low = fish.axis[1] + LOWEST - MEETS;
    let wide = WIDEST + MEETS;
    while f.age < crate::shot::LOB_AGES {
        let p = f.at;
        let a = f.age as usize;
        f.step();
        let q = f.at;
        at.push(q);
        if let Some(t) = column_meets(fish.axis, fish.forward, p, q, crate::shot::SHOT_RADIUS) {
            post = Some((a, t));
            break;
        }
        // Fallen under the lowest fish, or off from the axis past the widest and going on away, it meets none again
        if f.vel[1] < 0.0 && q[1] < low {
            break;
        }
        let off = flat(q, fish.axis);
        if off > wide && off > flat(p, fish.axis) {
            break;
        }
    }
    let ring = near_ring(fish.axis, &at, |_| MEETS);
    let band = near_band(fish.axis, &at, |_| MEETS);
    let path = std::rc::Rc::new(Path {
        at,
        ring,
        band,
        post,
        stage: core::cell::Cell::new((0, None)),
    });
    PATHS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= PATHS_KEPT {
            c.clear();
        }
        c.insert(key, path.clone());
    });
    path
}

/// Where the fish stand in a frame: how far off the axis, how high, and which way the first is
type Frame = (f32, f32, [f32; 2]);

impl Fish {
    /// Where every fish is at state time `s` (frames into its attack): its distance off the axis, its height over it, and its turn since the
    /// look began as a cosine and a sine ([`Fish::at`], for all at once); none before its landing
    fn frame_at(&self, s: f32) -> Option<Frame> {
        if s < -LAND_FRAMES {
            return None;
        }
        if s < 0.0 {
            let (r, h) = land_pose(s + LAND_FRAMES);
            return Some((r, h, [1.0, 0.0]));
        }
        let d = turned(s) - turned(self.st.max(0.0));
        Some((CIRCLE, HEIGHT, [d.cos(), d.sin()]))
    }

    /// Fish `k`'s place in a frame of [`Fish::frame_at`]
    fn place_in(&self, k: usize, (r, h, rot): (f32, f32, [f32; 2])) -> [f32; 3] {
        let b = self.turn_base[k];
        [
            self.axis[0] + r * (b[0] * rot[0] - b[1] * rot[1]),
            self.axis[1] + h,
            self.axis[2] + r * (b[1] * rot[0] + b[0] * rot[1]),
        ]
    }

    /// The fish's frames at a step's two ends, `t` frames into the look, if both are in their landing or attack; and whether a step from `p`
    /// of `len` stays farther than `r` from where any of them can be along it: off the ring they are on at its start by more than it and
    /// what the ring moves by (the fish go along a chord of a turning ring at most 0.002 inside it)
    fn step_frames(&self, t: f32, p: [f32; 3], len: f32, r: f32) -> Option<(Frame, Frame)> {
        let (f0, f1) = (
            self.frame_at(self.st + t)?,
            self.frame_at(self.st + t + 1.0)?,
        );
        let off = (flat(p, self.axis) - f0.0).hypot(p[1] - (self.axis[1] + f0.1));
        let moves = (f1.0 - f0.0).abs() + (f1.1 - f0.1).abs();
        (off - len - moves - 0.002 <= r).then_some((f0, f1))
    }

    /// Whether a step from `p` to `q`, taken `t` frames into the look, comes within `r` of a fish of `mask` (bit `k` for slot `k`), in each
    /// fish's own frame as [`Fish::meets`] has it
    fn near_any(&self, mask: u8, t: f32, p: [f32; 3], q: [f32; 3], r: f32) -> bool {
        let len = dot(sub(q, p), sub(q, p)).sqrt();
        let Some((f0, f1)) = self.step_frames(t, p, len, r) else {
            return false;
        };
        (0..WEAK_POINTS).filter(|k| mask & (1 << k) != 0).any(|k| {
            let (c0, c1) = (self.place_in(k, f0), self.place_in(k, f1));
            point_meets(sub(p, c0), sub(q, c1), [0.0; 3], r).is_some()
        })
    }

    /// Every fish of `mask` (bit `k` for slot `k`) a shot's step from `p` to `q`, taken `t` frames into the look, meets, and where along it,
    /// into `out`: how many ([`Fish::meets`] for each, as [`Fish::meets_any`] finds the first of them; the same places)
    fn meets_each(
        &self,
        mask: u8,
        t: f32,
        p: [f32; 3],
        q: [f32; 3],
        out: &mut [(f32, usize); WEAK_POINTS],
    ) -> usize {
        let len = dot(sub(q, p), sub(q, p)).sqrt();
        let Some((f0, f1)) = self.step_frames(t, p, len, MEETS) else {
            return 0;
        };
        let mut n = 0;
        for k in (0..WEAK_POINTS).filter(|k| mask & (1 << k) != 0) {
            let (c0, c1) = (self.place_in(k, f0), self.place_in(k, f1));
            if let Some(at) = point_meets(sub(p, c0), sub(q, c1), [0.0; 3], MEETS) {
                out[n] = (at, k);
                n += 1;
            }
        }
        n
    }
}

/// The fish of `maybe` (bit `k` for slot `k`: those alive in some case) a flight of the fan
/// ([`fan_path`]) launched `t0` frames into the look comes by, in turn, each once (at its first
/// step), with the damage of the age it meets it at, no more than `most`; up to the post or the
/// stage that stops it
fn comes_by(
    fish: &Fish,
    maybe: u8,
    path: &Path,
    t0: f32,
    most: i32,
    grid: Option<&crate::terrain::Grid>,
) -> Passes {
    let mut out = Passes::default();
    let mut met = 0u8;
    let mut here = [(0.0f32, 0usize); WEAK_POINTS];
    // In the attack only the steps by its circle can meet a fish, else those by the band its fish are in
    let steps: &[u16] = if fish.st + t0 >= 0.0 {
        &path.ring
    } else {
        &path.band
    };
    for a in steps.iter().map(|a| usize::from(*a)) {
        let n = fish.meets_each(
            maybe & !met,
            t0 + a as f32,
            path.at[a],
            path.at[a + 1],
            &mut here,
        );
        if n == 0 {
            continue;
        }
        let here = &mut here[..n];
        here.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        // The stage on the way to here, looked at only now
        let stage = grid.and_then(|g| path.stage_by(g, a));
        if stage.is_some_and(|(sa, _)| sa < a) {
            break;
        }
        for &(t, k) in here.iter() {
            if path.post.is_some_and(|(pa, s)| pa == a && t > s)
                || stage.is_some_and(|(sa, s)| sa == a && s <= t)
            {
                continue;
            }
            met |= 1 << k;
            if usize::from(out.n) < PASSES_MOST {
                if out.n == 0 {
                    out.age = a as u8;
                }
                let d = (crate::shot::damage_at(a as u32) as i32).min(most);
                out.fish[usize::from(out.n)] = (k as u8, d as i16);
                out.n += 1;
            }
        }
    }
    out
}

/// What a shot launched `t0` frames into the look does to a Fish Stick's fish over the spread's own law ([`crate::shot::spread_odds`]): at
/// each angle of its fan the fish it comes by in turn ([`comes_by`]), each outcome with its chance; `odds` the fish's cases as it leaves
pub fn shot_odds(
    fish: &Fish,
    odds: &FishOdds,
    launch: &crate::shot::Launch,
    t0: f32,
    (bias, jump, off): (f32, i32, bool),
    grid: Option<&crate::terrain::Grid>,
) -> Vec<(Passes, f32)> {
    let (maybe, most) = (odds.maybe_alive(), odds.hp_most());
    // No fish alive: it meets none
    if maybe == 0 {
        return vec![(Passes::default(), 1.0)];
    }
    // The same shot at the same fish, as another run of the look has it, is answered as it was: kept on the thread by all that makes it
    let b = |v: f32| v.to_bits();
    let g = grid.map_or(0, |g| g as *const crate::terrain::Grid as usize as u64);
    let key: [u32; 32] = [
        b(launch.origin[0]),
        b(launch.origin[1]),
        b(launch.origin[2]),
        b(launch.nominal[0]),
        b(launch.nominal[1]),
        b(launch.nominal[2]),
        b(launch.vel[0]),
        b(launch.vel[1]),
        b(launch.vel[2]),
        b(t0),
        b(bias),
        jump as u32,
        u32::from(off),
        u32::from(maybe),
        most as u32,
        b(fish.axis[0]),
        b(fish.axis[1]),
        b(fish.axis[2]),
        b(fish.forward[0]),
        b(fish.forward[1]),
        b(fish.st),
        b(fish.angle[0]),
        b(fish.angle[1]),
        b(fish.angle[2]),
        b(fish.angle[3]),
        b(fish.angle[4]),
        b(fish.angle[5]),
        b(fish.angle[6]),
        b(fish.angle[7]),
        g as u32,
        (g >> 32) as u32,
        0,
    ];
    if let Some(known) = SHOTS.with(|c| c.borrow().get(&key).cloned()) {
        return known;
    }
    // None its fan comes near: it meets none at any draw
    let r = if !fan_of(fish, launch, crate::shot::swerve_of(jump), grid).may_meet(fish, maybe, t0) {
        vec![(Passes::default(), 1.0)]
    } else {
        crate::shot::spread_odds(bias, jump, off, |theta| {
            comes_by(
                fish,
                maybe,
                &fan_path(fish, launch, theta, grid),
                t0,
                most,
                grid,
            )
        })
    };
    SHOTS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= SHOTS_KEPT {
            c.clear();
        }
        c.insert(key, r.clone());
    });
    r
}

/// The most shots [`shot_odds`] keeps the answers of on a thread before it begins again
const SHOTS_KEPT: usize = 65536;

/// What a shot can meet of the fish, each case with its chance
type Cases = Vec<(Passes, f32)>;

std::thread_local! {
    /// The shots' answers by all that makes them ([`shot_odds`])
    static SHOTS: core::cell::RefCell<crate::navtable::FxMap<[u32; 32], Cases>> =
        core::cell::RefCell::new(Default::default());
}

/// A case with less chance than this is let go ([`FishOdds::shot`])
const CASE_LEAST: f32 = 1e-9;

/// A Fish Stick's fish as a look's shots leave them over the spread's own law: their HP in each
/// case the draws can leave them in, and each case's chance, summing to 1
#[derive(Clone, Debug, PartialEq)]
pub struct FishOdds {
    cases: Vec<([i32; WEAK_POINTS], f32)>,
}

impl FishOdds {
    /// The fish as they are, sure
    pub fn sure(hp: [i32; WEAK_POINTS]) -> Self {
        Self {
            cases: vec![(hp, 1.0)],
        }
    }

    /// The fish living in some case, bit `k` for slot `k`
    pub fn maybe_alive(&self) -> u8 {
        self.cases.iter().fold(0u8, |m, (hp, _)| {
            (0..WEAK_POINTS).fold(m, |m, k| if hp[k] > 0 { m | (1 << k) } else { m })
        })
    }

    /// The most HP a fish has in any case
    pub fn hp_most(&self) -> i32 {
        self.cases
            .iter()
            .flat_map(|(hp, _)| hp.iter().copied())
            .fold(0, i32::max)
    }

    /// The chance all are dead
    pub fn all_dead(&self) -> f32 {
        self.cases
            .iter()
            .filter(|(hp, _)| Fish::alive(hp) == 0)
            .map(|(_, p)| p)
            .sum()
    }

    /// How many are alive, as an expectation
    pub fn alive_mean(&self) -> f32 {
        self.cases
            .iter()
            .map(|(hp, p)| Fish::alive(hp) as f32 * p)
            .sum()
    }

    /// The chance fish `k` is alive
    pub fn alive_chance(&self, k: usize) -> f32 {
        self.cases
            .iter()
            .filter(|(hp, _)| hp[k] > 0)
            .map(|(_, p)| p)
            .sum()
    }

    /// A shot whose outcomes over the spread are `outcomes` ([`shot_odds`]): in each case, each outcome's first fish living takes its damage
    /// at that outcome's chance; the same HP of two cases one case, a case of less than [`CASE_LEAST`] let go, the rest summing to 1 again
    pub fn shot(&mut self, outcomes: &[(Passes, f32)]) {
        let mut next: Vec<([i32; WEAK_POINTS], f32)> =
            Vec::with_capacity(self.cases.len() * outcomes.len().max(1));
        for (hp, p) in &self.cases {
            for (o, w) in outcomes {
                let mut h = *hp;
                if let Some(&(k, d)) = o.fish().iter().find(|(k, _)| h[usize::from(*k)] > 0) {
                    h[usize::from(k)] -= i32::from(d);
                }
                next.push((h, p * w));
            }
        }
        next.sort_by_key(|n| n.0);
        let mut merged: Vec<([i32; WEAK_POINTS], f32)> = Vec::with_capacity(next.len());
        for (h, p) in next {
            match merged.last_mut() {
                Some((g, q)) if *g == h => *q += p,
                _ => merged.push((h, p)),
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

/// The share of the kill a run is to be past for the kill to be had in it: the median of the last fish's death ([`FishOdds::all_dead`])
pub const KILL_AT: f32 = 0.5;

/// [`kill_frames`] over the spread's own law: from `start`, the gun held on the spot
/// from feet standing at a place, each shot's outcomes over its fan ([`shot_odds`]) with the
/// action's bias from its floor a step up each shot, the fish's cases as they leave them
/// ([`FishOdds`]); the median of the last fish's death: the first shot after which they are all
/// dead in [`KILL_AT`] of the cases, at the age its outcomes that meet a fish meet one at, by their
/// chances
pub fn kill_frames_odds(
    fish: &Fish,
    feet: [f32; 3],
    start: f32,
    most: f32,
    grid: Option<&crate::terrain::Grid>,
) -> Option<f32> {
    let mut odds = FishOdds::sure(fish.hp);
    if Fish::alive(&fish.hp) == 0 {
        return Some(0.0);
    }
    let launch = held_launch(fish.axis, feet)?;
    let every = crate::gun::shot_frames();
    let mut bias = crate::shot::BIAS_MIN;
    let from = start.max(0.0);
    let mut t = from;
    while t <= from + most {
        let outcomes = shot_odds(fish, &odds, &launch, t, (bias, 0, false), grid);
        odds.shot(&outcomes);
        bias = crate::shot::bias_after(bias);
        if odds.all_dead() >= KILL_AT {
            return Some(t + met_age(&outcomes) + 1.0 - from);
        }
        t += every;
    }
    None
}

/// The launch of the gun held on the spot from feet standing at a place ([`spot`]: the aim's flat way on it, the pitch the solve asks
/// capped at the camera's), if there is a spot
fn held_launch(axis: [f32; 3], feet: [f32; 3]) -> Option<crate::shot::Launch> {
    let at = spot(axis, feet)?;
    let to = toward(feet, at);
    let pitch = crate::gun::solve(feet, to, at)
        .pitch
        .clamp(-1.0, crate::control::PITCH_END);
    Some(crate::shot::Launch::of(
        feet,
        [0.0; 3],
        [to[0], 0.0, to[1]],
        pitch,
    ))
}

/// A bound under [`kill_frames_odds`] from the same feet and shots, for the stands' search: the
/// first of its shots whose fan can come near each living fish ([`Fan::may_meet`]), the latest of
/// them, and the frame after; none if a fish is never near within `most` (and so never dead)
pub fn kill_frames_least(
    fish: &Fish,
    feet: [f32; 3],
    start: f32,
    most: f32,
    grid: Option<&crate::terrain::Grid>,
) -> Option<f32> {
    let alive = (0..WEAK_POINTS)
        .filter(|k| fish.hp[*k] > 0)
        .fold(0u8, |m, k| m | (1 << k));
    if alive == 0 {
        return Some(0.0);
    }
    let fan = fan_of(
        fish,
        &held_launch(fish.axis, feet)?,
        crate::shot::swerve_of(0),
        grid,
    );
    let every = crate::gun::shot_frames();
    let from = start.max(0.0);
    let mut left = alive;
    let mut t = from;
    while t <= from + most {
        let pending = left;
        for k in (0..WEAK_POINTS).filter(|k| pending & (1 << k) != 0) {
            if fan.may_meet(fish, 1 << k, t) {
                left &= !(1 << k);
            }
        }
        if left == 0 {
            return Some(t + 1.0 - from);
        }
        t += every;
    }
    None
}

/// The age a shot's outcomes that meet a fish meet their first at, by their chances (0 where none does)
pub fn met_age(outcomes: &[(Passes, f32)]) -> f32 {
    let (sum, w) = outcomes
        .iter()
        .filter(|(o, _)| o.n > 0)
        .fold((0.0, 0.0), |(s, w), (o, p)| {
            (s + f32::from(o.age) * p, w + p)
        });
    if w > 0.0 { sum / w } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row without the fish's places gets them where they are seen in play
    #[test]
    fn a_row_without_fish_gets_them_by_the_law() {
        let mut e = crate::world::testing::salmonid(KIND_PILLAR, [10.0, 17.0, -4.0], 320);
        (e.forward, e.behaviour_state) = ([-1.0, 0.0, 0.0], 9);
        for (t, bearings) in [
            (3.0, [180.0f32, -135.0, -90.0]),
            (571.0, [43.0, 88.0, 133.0]),
        ] {
            (e.state_time, e.weak) = (t, [[f32::NAN; 3]; WEAK_POINTS]);
            place(&mut e);
            for (k, b) in bearings.into_iter().enumerate() {
                let (sin, cos) = b.to_radians().sin_cos();
                let game = [10.0 + 4.57 * sin, 17.0 + 11.54, -4.0 + 4.57 * cos];
                assert!(
                    crate::geom::dist(e.weak[k], game) < 0.2,
                    "{t} {k} {:?}",
                    e.weak[k]
                );
            }
        }
    }

    /// The gun led to a fish: a shot let go so many frames on meets one, over a whole turn of the fish, whether eight are left or one, and with one
    /// it is led for a good part of the turn
    #[test]
    fn a_led_shot_meets_a_fish() {
        let mut fish = Fish::landing([0.0, 10.0, 0.0], [0.0, 1.0]);
        fish.st = 200.0;
        // From beside it, and from the middle of its top and near its lip
        let from = [[6.0, 10.0, 0.0], [0.0, 20.0, 0.0], [0.7, 20.0, 0.5]];
        let left = [[HP; WEAK_POINTS], [0, 0, 0, HP, 0, 0, 0, 0]];
        for (feet, hp) in from.into_iter().flat_map(|f| left.map(|h| (f, h))) {
            let (mut led_for, mut met) = (0, 0);
            for t in 0..120 {
                let Some((p, wait)) = led(&fish, &hp, feet, t as f32) else {
                    panic!("no spot from {feet:?}");
                };
                if wait > 0.0 {
                    continue;
                }
                led_for += 1;
                let mut f = aimed_flight(feet, p);
                while f.age < 60 {
                    let (from, age) = (f.at, f.age);
                    f.step();
                    let at = (t + LEAD) as f32 + age as f32;
                    if fish.meets_any(&hp, at, from, f.at).is_some() {
                        met += 1;
                        break;
                    }
                }
            }
            assert!(led_for >= 24, "led {led_for} of 120 from {feet:?}");
            assert!(
                met * 10 >= led_for * 9,
                "{met} of {led_for} met from {feet:?}"
            );
        }
    }

    fn pillar(state: u8, state_time: f32, bearing0: f32) -> Foe {
        let raw = crate::world::testing::salmonid(KIND_PILLAR, [0.0, 10.0, 0.0], HP);
        let mut s = Foe {
            raw,
            pos: raw.position,
            vel: [0.0; 3],
            turn: 0.0,
            hp: HP,
            dist: 0.0,
            carries: 0,
        };
        s.raw.behaviour_state = state;
        s.raw.state_time = state_time;
        for k in 0..WEAK_POINTS {
            let a = (bearing0 - 45.0 * k as f32).to_radians();
            s.raw.weak[k] = circle_point(s.pos, a);
        }
        s.raw.hp = [HP; 3];
        s.raw.hp_past = [HP; 5];
        s
    }

    #[test]
    fn the_fish_turn_by_a_step_that_grows_two_sixtieths_of_a_degree_an_update_to_three() {
        // The rows: from the attack's start the angle at state time st is the sum of min(j * 2/60, 3) degrees for j below st
        let f = Fish::of(&pillar(9, 0.0, 90.0), 0.0).unwrap();
        let deg = |t: f32| {
            let q = f.at(0, t).unwrap();
            (q[2] - f.axis[2]).atan2(q[0] - f.axis[0]).to_degrees()
        };
        assert!((deg(0.0) - 90.0).abs() < 1e-3);
        assert!((deg(30.0) - 104.5).abs() < 1e-2, "{}", deg(30.0));
        assert!((deg(59.0) - (90.0 + 57.03)).abs() < 1e-2, "{}", deg(59.0));
        assert!((deg(61.0) - 151.0).abs() < 1e-2, "{}", deg(61.0));
        // Past 91 the step is 3 degrees a frame
        assert!(((deg(101.0) - deg(100.0)) - 3.0).abs() < 1e-3);
        // From a later start the same law goes on: 30 frames on from state time 61 is where state time 91 is
        let g = Fish::of(&pillar(9, 61.0, 151.0), 0.0).unwrap();
        let q = g.at(0, 30.0).unwrap();
        let at = (q[2] - g.axis[2]).atan2(q[0] - g.axis[0]).to_degrees();
        let off = (at - 151.0 - (136.5 - 61.0) + 540.0).rem_euclid(360.0) - 180.0;
        assert!(off.abs() < 1e-2, "{at}");
        // In its landing they are at its pose of the frame, at their bearing of the attack's start, which begins 60 frames from its start
        let l = Fish::of(&pillar(8, 20.0, 90.0), 0.0).unwrap();
        let at = l.at(0, 13.0).unwrap();
        assert!(
            (at[1] - (10.0 + 10.7)).abs() < 0.05 && (at[2] - 4.68).abs() < 0.05,
            "{at:?}"
        );
        assert!((l.at(0, 40.0).unwrap()[1] - (10.0 + HEIGHT)).abs() < 1e-4);
        // On its way, its landing begins 30 frames before the schedule's `opens` and its attack 30 after; before its landing none is met
        let mut c = pillar(7, 10.0, 90.0);
        c.raw.aim = [5.0, 10.0, 5.0];
        let w = Fish::of(&c, 100.0).unwrap();
        assert_eq!(w.axis, [5.0, 10.0, 5.0]);
        assert_eq!(w.at(0, 69.0), None);
        assert!((w.at(0, 70.0).unwrap()[1] - (10.0 + 14.679)).abs() < 1e-3);
        assert!((w.at(0, 130.0).unwrap()[1] - (10.0 + HEIGHT)).abs() < 1e-4);
    }

    #[test]
    fn all_the_fish_at_once_meet_a_step_as_each_one_alone_does() {
        // The test of all of them turns them by one cosine and sine and looks at none off the circle: the
        // same answers as meets, fish by fish
        for st in [-30.0f32, 0.0, 40.0, 300.0] {
            let mut s = pillar(if st < 0.0 { 8 } else { 9 }, st.max(0.0), 17.0);
            if st < 0.0 {
                s.raw.state_time = 60.0 + st;
            }
            let f = Fish::of(&s, 0.0).unwrap();
            let mut hp = f.hp;
            hp[3] = 0;
            for i in 0..400 {
                let a = i as f32 * 0.37;
                let r = 2.0 + (i % 7) as f32;
                let p = [a.cos() * r, 10.0 + 9.0 + (i % 5) as f32, a.sin() * r];
                let q = [p[0] + (i % 3) as f32 - 1.0, p[1] + 0.8, p[2] - 0.5];
                let t = (i % 50) as f32;
                let each = (0..WEAK_POINTS)
                    .filter(|k| hp[*k] > 0)
                    .filter_map(|k| f.meets(k, t, p, q).map(|at| (at, k)))
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let all = f.meets_any(&hp, t, p, q);
                assert_eq!(all.map(|x| x.1), each.map(|x| x.1), "{st} {i}");
                if let (Some(x), Some(y)) = (all, each) {
                    assert!((x.0 - y.0).abs() < 1e-4, "{st} {i} {x:?} {y:?}");
                }
            }
        }
    }

    #[test]
    fn a_shot_meets_the_first_live_fish_on_its_way_and_a_dead_one_stops_nothing() {
        let s = pillar(9, 200.0, 0.0);
        let f = Fish::of(&s, 0.0).unwrap();
        // A level shot from outside the circle at the height of fish 0's place, at it
        let at = f.at(0, 2.0).unwrap();
        let from = [at[0] + 6.0, at[1], at[2]];
        let flight = crate::shot::Flight::new(from, [-1.0, 0.0, 0.0], 2.0, 0.0);
        let mut hp = f.hp;
        assert!(matches!(
            first_contact(&f, &hp, flight, 0.0, None),
            Contact::Fish(0, _)
        ));
        hp[0] = 0;
        assert!(!matches!(
            first_contact(&f, &hp, flight, 0.0, None),
            Contact::Fish(0, _)
        ));
    }

    #[test]
    fn the_column_is_a_square_post_that_tapers_up_and_turns_with_its_actor() {
        let axis = [0.0, 10.0, 0.0];
        let f = [1.0, 0.0];
        // Through it, and over its top
        assert!(column_meets(axis, f, [-3.0, 12.0, 0.0], [3.0, 12.0, 0.0], 0.2).is_some());
        assert!(column_meets(axis, f, [-3.0, 20.5, 0.0], [3.0, 20.5, 0.0], 0.2).is_none());
        // 1.3 off its axis at 9 up: clear of a side there (1.033 and the shot's 0.2), not of a corner (1.46); 0.95 off at its foot clear
        // of a side (0.79) only at the foot
        let y = 10.0 + 9.0;
        assert!(column_meets(axis, f, [-3.0, y, 1.3], [3.0, y, 1.3], 0.2).is_none());
        let d = 1.3 * core::f32::consts::FRAC_1_SQRT_2;
        assert!(
            column_meets(
                axis,
                f,
                [-3.0, y, -3.0 + 2.0 * d],
                [3.0, y, 3.0 + 2.0 * d],
                0.2
            )
            .is_some()
        );
        assert!(column_meets(axis, f, [-3.0, 10.1, 1.1], [3.0, 10.1, 1.1], 0.2).is_none());
        assert!(column_meets(axis, f, [-3.0, 19.9, 1.1], [3.0, 19.9, 1.1], 0.2).is_some());
        // Turned by 45 degrees its corner is where its side was
        let turned = [
            core::f32::consts::FRAC_1_SQRT_2,
            core::f32::consts::FRAC_1_SQRT_2,
        ];
        assert!(column_meets(axis, turned, [-3.0, y, 1.3], [3.0, y, 1.3], 0.2).is_some());
        // However it is turned, the round one holds it
        assert!(column_round_meets(axis, [-3.0, y, 1.3], [3.0, y, 1.3], 0.2).is_some());
        assert!(column_round_meets(axis, [-3.0, y, 1.8], [3.0, y, 1.8], 0.2).is_none());
    }

    #[test]
    fn eight_fish_at_full_turn_die_as_they_come_by_the_spot_within_a_turn() {
        // From a level stand 6 off, the spot held: each fish dies as it comes by, the last within a turn of 120 frames and its flight
        let f = Fish::of(&pillar(9, 300.0, 90.0), 0.0).unwrap();
        let k = kill_frames(&f, [6.0, 10.0, 0.0], 0.0, 480.0, None).expect("all dead");
        assert!(k > 90.0 && k <= 130.0, "{k}");
        // Begun later they die as much later; with no spot from the feet, none
        let later = kill_frames(&f, [6.0, 10.0, 0.0], 60.0, 480.0, None).expect("all dead");
        assert!(later > 90.0 && later <= 130.0, "{later}");
        assert_eq!(kill_frames(&f, [11.0, 10.0, 0.0], 0.0, 480.0, None), None);
    }

    /// The launch of the gun held on the spot from feet standing at a place, as [`kill_frames_odds`] has it
    fn held(axis: [f32; 3], feet: [f32; 3]) -> crate::shot::Launch {
        let at = spot(axis, feet).expect("a spot");
        let to = toward(feet, at);
        let pitch = crate::gun::solve(feet, to, at)
            .pitch
            .clamp(-1.0, crate::control::PITCH_END);
        crate::shot::Launch::of(feet, [0.0; 3], [to[0], 0.0, to[1]], pitch)
    }

    /// A Fish Stick at its full turn from a stand 6 off its axis, one fish alive coming by the
    /// spot: each shot's chance to meet it over the spread ([`shot_odds`]) is the share of 16,384
    /// draws evenly over -1..1 whose flights, flown one at a time ([`first_contact`]), meet it; at
    /// the bias's floor, its middle and its top, the shots' frames across the fish's pass, from
    /// level feet 6, 7.5 and 2.5 off
    #[test]
    fn a_shots_chance_at_a_passing_fish_is_the_count_of_its_draws() {
        let mut changed = 0;
        for feet in [[6.0f32, 10.0, 0.0], [0.0, 10.0, -7.5], [1.5, 10.0, 2.0]] {
            let axis = [0.0, 10.0, 0.0];
            let at = spot(axis, feet).expect("a spot");
            let spot_angle = (at[2] - axis[2]).atan2(at[0] - axis[0]).to_degrees();
            // Fish 0 comes by the spot some 20 frames in, at 3 degrees a frame
            let f = Fish::of(&pillar(9, 300.0, spot_angle - 60.0), 0.0).unwrap();
            let launch = held(axis, feet);
            let mut hp = [0; WEAK_POINTS];
            hp[0] = HP;
            let odds = FishOdds::sure(hp);
            for t0 in (4..36).step_by(2) {
                for bias in [0.01f32, 0.12, 0.25] {
                    let by_odds: f32 =
                        shot_odds(&f, &odds, &launch, t0 as f32, (bias, 0, false), None)
                            .iter()
                            .filter(|(o, _)| o.fish().first().is_some_and(|x| x.0 == 0))
                            .map(|(_, c)| c)
                            .sum();
                    let n = 16384;
                    let met = (0..n)
                        .filter(|i| {
                            let u = -1.0 + (2 * i + 1) as f32 / n as f32;
                            let flight = launch.flight(crate::shot::theta_of(u, bias, 0));
                            matches!(
                                first_contact(&f, &hp, flight, t0 as f32, None),
                                Contact::Fish(0, _)
                            )
                        })
                        .count();
                    let by_count = met as f32 / n as f32;
                    if by_count > 0.0 && by_count < 1.0 {
                        changed += 1;
                    }
                    assert!(
                        (by_odds - by_count).abs() <= 4.0 * crate::shot::ODDS_MASS + 4.0 / n as f32,
                        "{feet:?} t0 {t0} bias {bias}: odds {by_odds}, count {by_count}"
                    );
                }
            }
        }
        // The pass's edges were among them: shots that meet it with some draws and not with others
        assert!(changed >= 6, "{changed}");
    }

    /// With the stage in the way of some of a fan's flights, each shot's chance to meet a passing fish over the spread ([`shot_odds`], the
    /// stage looked at only as far as a fish met asks) is still the share of 16,384 draws whose flights, one at a time by [`first_contact`]
    /// with the stage, meet it: a box of the stage beside the flights' way up from the feet to the spot, the first of a row of places for it
    /// (the nearest round the way up first) where it takes some of a shot's draws and the fish is met by others
    #[test]
    fn a_shots_chance_with_the_stage_in_the_way_is_the_count_of_its_draws() {
        let axis = [0.0, 10.0, 0.0];
        let feet = [6.0f32, 10.0, 0.0];
        let at = spot(axis, feet).expect("a spot");
        let spot_angle = (at[2] - axis[2]).atan2(at[0] - axis[0]).to_degrees();
        let f = Fish::of(&pillar(9, 300.0, spot_angle - 60.0), 0.0).unwrap();
        let launch = held(axis, feet);
        let mut hp = [0; WEAK_POINTS];
        hp[0] = HP;
        let odds = FishOdds::sure(hp);
        let count = |grid: &crate::terrain::Grid, t0: f32, bias: f32, n: usize| {
            let (mut met, mut stopped) = (0, 0);
            for i in 0..n {
                let u = -1.0 + (2 * i + 1) as f32 / n as f32;
                let flight = launch.flight(crate::shot::theta_of(u, bias, 0));
                match first_contact(&f, &hp, flight, t0, Some(grid)) {
                    Contact::Fish(0, _) => met += 1,
                    Contact::Stage(_) => stopped += 1,
                    _ => {}
                }
            }
            (met, stopped)
        };
        // A box of 2 by 2 cells up to 17.5, its corner each cell of a square about where the way up passes 15.5
        let boxed = |ix: usize, iz: usize| {
            let mut grid = crate::terrain::Grid::flat(80, 80, 10.0);
            grid.ox = -20.0;
            grid.oz = -20.0;
            grid.platform((ix, ix + 2), (iz, iz + 2), 17.5)
        };
        let mut cells: Vec<(usize, usize)> = (44..54)
            .flat_map(|ix| (36..46).map(move |iz| (ix, iz)))
            .collect();
        cells.sort_by_key(|(ix, iz)| (*ix as i32 - 49).pow(2) + (*iz as i32 - 41).pow(2));
        let grid = cells
            .into_iter()
            .map(|(ix, iz)| boxed(ix, iz))
            .find(|g| {
                (6..22).step_by(2).any(|t0| {
                    let (met, stopped) = count(g, t0 as f32, 0.25, 1024);
                    met > 0 && stopped > 0
                })
            })
            .expect("a box beside the way up");
        let mut part = 0;
        for t0 in (4..36).step_by(2) {
            for bias in [0.01f32, 0.25] {
                let by_odds: f32 =
                    shot_odds(&f, &odds, &launch, t0 as f32, (bias, 0, false), Some(&grid))
                        .iter()
                        .filter(|(o, _)| o.fish().first().is_some_and(|x| x.0 == 0))
                        .map(|(_, c)| c)
                        .sum();
                let n = 16384;
                let (met, stopped) = count(&grid, t0 as f32, bias, n);
                let by_count = met as f32 / n as f32;
                part += usize::from(stopped > 0 && met > 0);
                assert!(
                    (by_odds - by_count).abs() <= 4.0 * crate::shot::ODDS_MASS + 4.0 / n as f32,
                    "t0 {t0} bias {bias}: odds {by_odds}, count {by_count}, the stage {stopped}"
                );
            }
        }
        assert!(part >= 2, "{part}");
    }

    /// The kill's median over the spread ([`kill_frames_odds`]) against a Monte Carlo of the same
    /// law: 4,000 runs of the same shots from the same stand, each shot's draw from a generator,
    /// its flight followed ([`first_contact`]) and its damage by its age; the chance all are dead
    /// after each shot within 0.03 of the runs' share, and the median the runs' own where it is not
    /// within that of a half
    #[test]
    fn the_kill_median_over_the_spread_is_a_monte_carlo_of_the_same_law() {
        let s = pillar(9, 300.0, 90.0);
        let f = Fish::of(&s, 0.0).unwrap();
        let every = crate::gun::shot_frames();
        let shots = 80usize;
        let mut rng = 0x2545_f491u32;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            f32::from_bits(0x3f80_0000 | (rng >> 9)) * 2.0 - 3.0
        };
        let mut halves = 0;
        for feet in [[6.0f32, 10.0, 0.0], [7.5, 10.0, 0.0], [2.5, 10.0, 0.0]] {
            let launch = held(f.axis, feet);
            let mut odds = FishOdds::sure(f.hp);
            let mut by_odds = Vec::new();
            let mut ages = Vec::new();
            let mut bias = crate::shot::BIAS_MIN;
            for n in 0..shots {
                let outcomes =
                    shot_odds(&f, &odds, &launch, n as f32 * every, (bias, 0, false), None);
                odds.shot(&outcomes);
                bias = crate::shot::bias_after(bias);
                by_odds.push(odds.all_dead());
                ages.push(met_age(&outcomes));
            }
            let runs = 4000;
            let mut dead_by = vec![0usize; shots];
            for _ in 0..runs {
                let mut hp = f.hp;
                let mut bias = crate::shot::BIAS_MIN;
                for n in 0..shots {
                    let flight = launch.flight(crate::shot::theta_of(next(), bias, 0));
                    if let Contact::Fish(k, age) =
                        first_contact(&f, &hp, flight, n as f32 * every, None)
                    {
                        hp[k] -= crate::shot::damage_at(age) as i32;
                    }
                    bias = crate::shot::bias_after(bias);
                    if Fish::alive(&hp) == 0 {
                        dead_by[n..].iter_mut().for_each(|d| *d += 1);
                        break;
                    }
                }
            }
            let share: Vec<f32> = dead_by.iter().map(|d| *d as f32 / runs as f32).collect();
            for n in 0..shots {
                assert!(
                    (share[n] - by_odds[n]).abs() <= 0.03,
                    "{feet:?} shot {n}: the runs {} the odds {}",
                    share[n],
                    by_odds[n]
                );
            }
            let median = |p: &[f32]| p.iter().position(|x| *x >= KILL_AT);
            let (m_odds, m_runs) = (median(&by_odds), median(&share));
            if m_odds.is_some_and(|m| {
                (by_odds[m] - KILL_AT).abs() > 0.03
                    && (m == 0 || (by_odds[m - 1] - KILL_AT).abs() > 0.03)
            }) {
                assert_eq!(m_odds, m_runs, "{feet:?}");
                halves += 1;
            }
            // And kill_frames_odds is the odds' median, at its shot and the age its fish are met
            let k = kill_frames_odds(&f, feet, 0.0, shots as f32 * every, None);
            assert_eq!(
                k,
                m_odds.map(|m| m as f32 * every + ages[m] + 1.0),
                "{feet:?}"
            );
        }
        assert!(halves >= 2, "{halves}");
    }

    /// The stands' search takes the stand of least cost over the spread by a bound under each kill ([`kill_frames_least`]): that bound is
    /// under the kill's median from every stand tried, round the circle, near and far, under and over the column's foot, the fish in their
    /// landing, at the attack's start and at full turn, all alive or a few, so that the search finds the stand every stand tried finds
    #[test]
    fn the_bound_on_a_kill_over_the_spread_is_never_over_its_median() {
        let mut tried = 0;
        for (state, st) in [(8u8, 20.0f32), (9, 0.0), (9, 300.0)] {
            for dead in [0usize, 3, 6] {
                let mut s = pillar(state, st, 37.0);
                let mut f = Fish::of(&s, 0.0).unwrap();
                for k in 0..dead {
                    f.hp[(k * 3) % WEAK_POINTS] = 0;
                }
                s.raw.hp = [HP; 3];
                for i in 0..24 {
                    let a = (i as f32 * 15.0).to_radians();
                    let r = 2.0 + (i % 5) as f32 * 1.6;
                    let feet = [a.cos() * r, 10.0 - 1.0 + (i % 3) as f32, a.sin() * r];
                    let start = (i % 4) as f32 * 7.0;
                    let median = kill_frames_odds(&f, feet, start, 480.0, None);
                    let least = kill_frames_least(&f, feet, start, 480.0, None);
                    match (median, least) {
                        (Some(m), Some(l)) => {
                            assert!(l <= m, "{state} {st} {dead} {feet:?}: {l} over {m}")
                        }
                        (Some(m), None) => {
                            panic!("{state} {st} {dead} {feet:?}: no bound under {m}")
                        }
                        _ => {}
                    }
                    tried += usize::from(median.is_some());
                }
            }
        }
        assert!(tried >= 60, "{tried}");
    }

    #[test]
    fn the_spot_from_level_feet_gets_a_shot_by_the_circle_where_one_at_the_cap_tops_out() {
        let axis = [0.0, 10.0, 0.0];
        for off in [2.5f32, 4.0, 6.0, 7.5] {
            let feet = [off, 10.0, 0.0];
            let at = spot(axis, feet).unwrap_or_else(|| panic!("none from {off}"));
            assert!((off_circle(axis, at)).abs() < 1e-3);
            assert!(passes(axis, aimed_flight(feet, at)) <= MEETS);
        }
        // Too far off on its level a shot does not get up there
        assert_eq!(spot(axis, [11.0, 10.0, 0.0]), None);
    }
}
