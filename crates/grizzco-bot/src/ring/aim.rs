//! One ring shot from the ground and camera as they are, in the hands and the look alike.

use crate::nav::Nav;
use crate::{brain, control, geom, gun, shot};

const PATCH: f32 = 1.6;

/// A main stamp's middle, for picking a shot only. The run gets just what the flight paints.
pub(crate) fn patches(cells: &[[f32; 3]]) -> Vec<u128> {
    let mut out = vec![0; cells.len()];
    for (i, p) in cells.iter().enumerate() {
        for (j, q) in cells[..=i].iter().enumerate() {
            if (p[1] - q[1]).abs() < 1.45
                && (p[0] - q[0]).powi(2) + (p[2] - q[2]).powi(2) <= PATCH * PATCH
            {
                out[i] |= 1 << j;
                out[j] |= 1 << i;
            }
        }
    }
    out
}

/// At the requested pitch a clean shot must meet the floor here before the lip or the basket.
fn lands(nav: &Nav, feet: [f32; 3], line: &gun::Solution, q: [f32; 3]) -> bool {
    let [x, z] = geom::toward(line.muzzle, q);
    let mut flight = shot::Launch::of(feet, [0.; 3], [x, 0., z], line.pitch).flight(0.);
    while flight.age < shot::MOST_AGES {
        let from = flight.at;
        let v = flight.vel;
        flight.step();
        if let Some(t) = shot::stage_meets(&nav.grid, from, flight.at) {
            let at = geom::along(from, v, t);
            return (at[1] - shot::SHOT_RADIUS - q[1]).abs() < 0.5 && geom::flat(at, q) <= PATCH;
        }
        if flight.at[1] < q[1] - 0.5 {
            break;
        }
    }
    false
}

/// Fresh cells per shot and its turn. The chord of the turn stands in for its radians.
/// Try the stage only for the best patch, then the next if nothing gets over the lip.
pub(crate) fn choose(
    nav: Option<&Nav>,
    feet: [f32; 3],
    aim: [f32; 2],
    pitch: f32,
    cells: &[[f32; 3]],
    patches: &[u128],
    ours: u128,
) -> Option<([f32; 3], f32)> {
    let m = gun::muzzle(feet, aim);
    let (s, c) = shot::pitch_radians(pitch).sin_cos();
    let turn = (control::yaw_aim().to_radians() * gun::shot_frames()).recip();
    let mut scores = [0.; 128];
    let mut best = 0;
    for (i, &p) in cells.iter().enumerate() {
        if ours & (1 << i) != 0 {
            continue;
        }
        let [x, y, z] = [p[0] - m[0], p[1] - m[1], p[2] - m[2]];
        let d2 = x * x + z * z;
        if d2 < 0.25 || (d2 > gun::straight().powi(2) && d2 > gun::ground_reach(-y).powi(2)) {
            continue;
        }
        let dot = (c * (aim[0] * x + aim[1] * z) + s * y) / (d2 + y * y).sqrt();
        let arc = (2. - 2. * dot).max(0.).sqrt();
        // A lob up onto a step takes longer to get there than a shot at the foot.
        let lob = if y + shot::SHOT_RADIUS >= 0. { 2. } else { 0. };
        scores[i] = (patches[i] & !ours).count_ones() as f32 / (1. + turn * arc + lob);
        if scores[i] > scores[best] {
            best = i;
        }
    }
    // Bound the searches over all elevations when a whole side is behind a wall.
    for _ in 0..3 {
        if scores[best] == 0. {
            break;
        }
        let q = cells[best];
        let line = gun::solve(feet, aim, q);
        if q[1] + shot::SHOT_RADIUS < m[1]
            && line.in_reach
            && nav.is_none_or(|n| lands(n, feet, &line, q))
        {
            return Some((q, line.pitch));
        }
        // Clear the half-unit lip test all the way to the landing.
        let over = [q[0], q[1] + 0.5, q[2]];
        if let Some(n) = nav
            && let Some(lob) = brain::lob_over(n, &line, over, 0.6, None)
        {
            return Some((q, lob));
        }
        let blocked = patches[best];
        for (i, score) in scores.iter_mut().enumerate().take(cells.len()) {
            if blocked & (1 << i) != 0 {
                *score = 0.;
            }
        }
        for i in 0..cells.len() {
            if scores[i] > scores[best] {
                best = i;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::Grid;

    #[test]
    fn turn_to_the_fuller_patch_then_to_what_the_floor_still_needs() {
        let feet = [0.24, 0., 0.];
        let cells = [[0., 0., 5.], [3., 0., 5.], [4., 0., 5.], [5., 0., 5.]];
        let masks = patches(&cells);
        let pick = |ours| choose(None, feet, [0., 1.], -0.2, &cells, &masks, ours).map(|p| p.0);
        assert_eq!(pick(0), Some(cells[2]));
        assert_eq!(pick(0b1100), Some(cells[0]));
        assert_eq!(pick(0b1111), None);
    }

    #[test]
    fn shoot_down_from_inside_and_leave_the_cell_beyond_reach() {
        let nav = Nav::new(Grid::flat(64, 64, 0.), -2.);
        let feet = [5.24, 0., 5.];
        let cells = [[5., 0., 9.], [5., 0., 29.]];
        let masks = patches(&cells);
        let pick = |ours| choose(Some(&nav), feet, [0., 1.], 0., &cells, &masks, ours);
        let (point, pitch) = pick(0).unwrap();
        assert_eq!(point, cells[0]);
        assert_eq!(pitch, gun::solve(feet, [0., 1.], point).pitch);
        assert_eq!(pick(1), None);
    }

    #[test]
    fn a_ring_beyond_a_low_wall_takes_a_lob() {
        let mut grid = Grid::flat(64, 64, 0.);
        grid.add_solid([5., 0., 14.5], 0.5, 0., 2.1);
        let nav = Nav::new(grid, -2.);
        let cells = [[5., 0., 17.]];
        let (_, pitch) = choose(Some(&nav), [5.24, 0., 5.], [0., 1.], 0., &cells, &[1], 0).unwrap();
        assert!(gun::elevation_of(pitch) > 0.);
    }
}
