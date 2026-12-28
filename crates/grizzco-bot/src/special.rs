//! The Triple Inkstrike's aim, the same for the hands and a run. The throw goes by the camera at
//! the release, which may still be turning.

pub(crate) mod hands;

use crate::geom::{flat, toward, unit2};
use crate::{control, shot};

/// A pouch's three devices beside a program: where each goes. The way is the feet's until the game has taken the click; then
/// they are the program's own, a kid's, with no gun until the last device is out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volley {
    pub way: [f32; 2],
    pub targets: [[f32; 3]; 3],
}

/// The frames from the special's start R is down over, a hold a device: each throw has to be
/// begun afresh, once the last one's has run out
pub(crate) const HOLDS: [(u32, u32); 3] = [(0, 21), (51, 61), (85, 95)];
/// When the devices leave the hand
pub(crate) const LAUNCHES: [u32; 3] = [33, 67, 101];
/// The gun and the squid are back once the action has ended, 13 updates after its last device
pub(crate) const DURATION: u32 = LAUNCHES[2] + 13;
/// The click goes so long before the game takes it: the press's part in a program
pub(crate) const PRESS: u32 = 2;
/// The last device's flight, its 80 updates stuck and its column's 51: as long as a use has to be known
pub(crate) const KEPT: u32 = LAUNCHES[2] + 30 + 131;
/// Frames from a press the game took before the next is taken: the gauge is full again 31 after the
/// action's end; and from a refused press, clicks and all, before the hands try again
pub(crate) const LOCK: u32 = DURATION + 34;
pub(crate) const REFUSED: u32 = 60;

const DRAG: f32 = 0.05866;
const GRAVITY: f32 = 0.016;

/// How a device leaves the hand in the open. The feet's speed along the camera's way is added,
/// that way taken from the aim, its rise too.
pub(crate) fn launch(
    q: [f32; 3],
    velocity: [f32; 3],
    dir: [f32; 2],
    pitch: f32,
) -> ([f32; 3], [f32; 3]) {
    let p = shot::muzzle(q, [dir[0], 0., dir[1]], pitch);
    let (sin, cos) = shot::pitch_radians(pitch).sin_cos();
    let [x, y, z] = velocity;
    let horizontal = (1. - pitch * pitch).max(0.).sqrt();
    let along = (x * dir[0] + z * dir[1]) * horizontal;
    let forward = 2. * cos - 0.276 * sin + 0.4 * along * horizontal;
    let up = 2. * sin + 0.276 * cos + 0.4 * along * pitch + (4. * y).clamp(0., 0.16);
    let v = [forward * dir[0] + 1.6 * x, up, forward * dir[1] + 1.6 * z];
    // The downward limit scales the entire vector, including the inherited motion.
    (
        p,
        if up < -0.4 {
            v.map(|c| c * (-0.4 / up))
        } else {
            v
        },
    )
}

/// After sweeping the current displacement. The order is an estimate until a trace
/// of an actual marker is available.
pub(crate) fn fly(mut v: [f32; 3]) -> [f32; 3] {
    v = v.map(|x| x * (1. - DRAG));
    v[1] -= GRAVITY;
    v
}

/// Solve for the low arc to a marker centre half a unit above the requested point. At a given
/// horizontal distance the sum of the drag factors is known (distance / initial speed), hence so
/// are time and fall. Bisect pitch and take out lateral drift from the muzzle and the moving
/// player.
pub(crate) fn aim(q: [f32; 3], velocity: [f32; 3], target: [f32; 3]) -> ([f32; 2], f32) {
    let distance = flat(q, target);
    if distance < 0.01 {
        return ([0., 1.], -control::PITCH_END);
    }
    let axis = toward(q, target);
    let mut dir = axis;
    let mut pitch = 0.;
    let height = target[1] + 0.5;
    // At long range the downward crossing stops moving out as the arc gets
    // steeper. Allow a higher arc when the target is above the thrower.
    let high = (0.13 + (height - q[1] - 1.1).max(0.).atan2(distance) * 0.8).min(control::PITCH_END);
    for pass in 0..3 {
        let (mut lo, mut hi) = (-control::PITCH_END, high);
        let mut miss = 0.;
        for _ in 0..12 {
            pitch = (lo + hi) * 0.5;
            let (p, v) = launch(q, velocity, dir, pitch);
            let dx = target[0] - p[0];
            let dz = target[2] - p[2];
            let speed = v[0] * axis[0] + v[2] * axis[1];
            let sum = ((dx * axis[0] + dz * axis[1]) / speed.max(0.01)).max(0.);
            // The horizontal speed never changes sign. A short throw at the
            // downward speed limit needs more elevation to reach the target.
            if sum * DRAG >= 1. {
                lo = pitch;
                continue;
            }
            let frames = (-DRAG * sum).ln_1p() / (-DRAG).ln_1p();
            let y = p[1] + v[1] * sum - GRAVITY / DRAG * (frames - sum);
            miss = (dx - v[0] * sum) * axis[1] - (dz - v[2] * sum) * axis[0];
            if y < height {
                lo = pitch;
            } else {
                hi = pitch;
            }
        }
        if pass == 2 || miss.abs() < 0.01 {
            break;
        }
        let turn = (miss / distance).clamp(-0.5, 0.5);
        dir = unit2([dir[0] + axis[1] * turn, dir[1] - axis[0] * turn]);
    }
    (dir, pitch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::along;

    #[test]
    fn marker_launch_inherits_motion_before_the_downward_limit() {
        let (p, v) = launch([0.; 3], [0.1, 0.05, -0.1], [0., 1.], 0.);
        let (s, c) = 5_f32.to_radians().sin_cos();
        assert_eq!(p[0], -0.24);
        assert!((v[0] - 0.16).abs() < 1e-6);
        assert!((v[1] - (2. * s + 0.276 * c + 0.16)).abs() < 1e-6);
        assert!((v[2] - (2. * c - 0.276 * s - 0.2)).abs() < 1e-6);
        let (_, down) = launch([0.; 3], [0.1, 0., 0.], [0., 1.], -0.9);
        assert!((down[1] + 0.4).abs() < 1e-6);
        assert!(down[0] > 0. && down[0] < 0.16);
    }

    #[test]
    fn the_solved_bearing_and_pitch_land_a_walking_throw_on_the_map() {
        let mut grid = crate::terrain::Grid::flat(100, 100, 15.5);
        let feet = [10., 15.5, 10.];
        for target in [[10., 15.5, 13.], [18., 15.5, 22.], [32., 15.5, 8.]] {
            for velocity in [[0.; 3], [0.09, 0., -0.06], [-0.12, 0.06, 0.]] {
                let (d, pitch) = aim(feet, velocity, target);
                let (mut p, mut v) = launch(feet, velocity, d, pitch);
                for _ in 0..90 {
                    let q = along(p, v, 1.);
                    if let Some(t) = shot::stage_meets_radius(&grid, p, q, 0.5) {
                        p = along(p, v, t);
                        break;
                    }
                    p = q;
                    v = fly(v);
                }
                assert!(
                    flat(p, target) < 0.4 && (p[1] - 16.).abs() < 0.25,
                    "{target:?} {velocity:?} {pitch} {p:?}"
                );
            }
        }
        grid.add_solid([11., 15.5, 10.], 0.5, 15.5, 19.);
        assert!(shot::stage_meets_radius(&grid, [10., 17., 10.], [12., 17., 10.], 0.5).is_some());
    }
}
