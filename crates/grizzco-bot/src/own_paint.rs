//! What our own shots paint in a run: a blot where each comes down, long along its way, and
//! small ones it drips under its flight. An estimate of our own on the grid: a place is ours
//! where a blot's ellipse has it.

use crate::shot::{Flight, stage_meets};
use crate::terrain::Grid;
use alloc::vec::Vec;

/// A blot reaches this far over or under where it came down
pub const SAME_FLOOR: f32 = 1.45;
/// A blot's half width where a shot comes down flat, and what of it goes into its length the flatter it does
const HALF: f32 = 1.2;
const LONG: [f32; 2] = [1.3, 1.9];
/// The angles, down over along, between which the length goes from the longest to the shortest
const FLAT: [f32; 2] = [0.18, 0.7];
/// A drip's radius, how far apart a shot's drips fall along its way, and how many shots it takes to fill what is between them
const DRIP: f32 = 0.75;
const DRIPS_EVERY: f32 = 9.2;
const DRIPS_CYCLE: u32 = 8;
/// A drip's radius in flight, its drag and gravity, and how long it falls at the most, frames
const DROP_RADIUS: f32 = 0.12;
const DROP_DRAG: f32 = 0.1;
const DROP_GRAVITY: f32 = 0.05;
const DROP_FRAMES: u32 = 90;
/// The most frames a shot is followed for
const SHOT_FRAMES: u32 = 60;

/// Our paint on a floor: an ellipse, its way along, its semi-axes across and along, and the frame it is down
#[derive(Clone, Copy, Debug)]
pub struct Stamp {
    pub centre: [f32; 3],
    pub way: [f32; 2],
    pub semi: [f32; 2],
    pub frame: f32,
}

impl Stamp {
    /// Whether it paints a place of a floor
    pub fn covers(&self, p: [f32; 3]) -> bool {
        let (dx, dz) = (p[0] - self.centre[0], p[2] - self.centre[2]);
        let along = dx * self.way[0] + dz * self.way[1];
        let across = dz * self.way[0] - dx * self.way[1];
        // A query of the flat map has no height
        (p[1].is_nan() || (p[1] - self.centre[1]).abs() < SAME_FLOOR)
            && (across / self.semi[0]).powi(2) + (along / self.semi[1]).powi(2) <= 1.0
    }

    /// A shot's blot where it came down, at `at`, on its way from `launch`
    fn blot(launch: [f32; 3], at: [f32; 3], way: [f32; 2], frame: f32) -> Self {
        let slope = (launch[1] - at[1]).abs() / crate::geom::flat(launch, at).max(0.1);
        let s = ((slope - FLAT[0]) / (FLAT[1] - FLAT[0])).clamp(0.0, 1.0);
        let long = LONG[1] + s * (LONG[0] - LONG[1]);
        Self {
            centre: at,
            way,
            semi: [HALF, HALF * long],
            frame,
        }
    }
}

/// Where a drop let go at `at` with a velocity comes down and after how many frames, by what its way meets (the share of the step and the
/// surface's normal): none on a wall or in the water
pub(crate) fn fall(
    mut at: [f32; 3],
    mut v: [f32; 3],
    water: f32,
    meets: impl Fn([f32; 3], [f32; 3]) -> Option<f32>,
) -> Option<([f32; 3], u32)> {
    for k in 1..=DROP_FRAMES {
        let next: [f32; 3] = core::array::from_fn(|i| at[i] + v[i]);
        if let Some(t) = meets(at, next) {
            let mut on: [f32; 3] = core::array::from_fn(|i| at[i] + v[i] * t);
            on[1] -= DROP_RADIUS;
            return (on[1] >= water).then_some((on, k));
        }
        if next[1] < water {
            return None;
        }
        at = next;
        v = v.map(|x| x * (1.0 - DROP_DRAG));
        v[1] -= DROP_GRAVITY;
    }
    None
}

/// A shot of ours on its way
#[derive(Clone, Copy, Debug)]
struct Flying {
    flight: Flight,
    launch: [f32; 3],
    /// The frame of the run it was fired at
    fired: i32,
    /// The age it meets a body at, if it does
    body: Option<u32>,
    /// How far it goes yet before it drips, flat
    drips: f32,
}

/// Our shots on their way and the blots they have laid
#[derive(Clone, Debug, Default)]
pub struct OwnShots {
    pub stamps: Vec<Stamp>,
    flying: Vec<Flying>,
    shots: u32,
}

impl OwnShots {
    /// A shot fired at the frame `fired` of the run, which meets a body at the age `body` or flies on to the stage
    pub(crate) fn fire(&mut self, flight: Flight, fired: i32, body: Option<u32>) {
        // Each of a cycle's shots drips where the ones before it left a gap
        let turn = (self.shots * 5) % DRIPS_CYCLE;
        self.shots += 1;
        self.flying.push(Flying {
            launch: flight.at,
            flight,
            fired,
            body,
            drips: DRIPS_EVERY * (turn as f32 + 0.5) / DRIPS_CYCLE as f32,
        });
    }

    /// Whether a shot is still on its way
    pub fn any_flying(&self) -> bool {
        !self.flying.is_empty()
    }

    /// A shot of the run met a body at an age
    pub(crate) fn met_body(&mut self, fired: i32, age: u32) {
        if let Some(s) = self.flying.iter_mut().rev().find(|s| s.fired == fired) {
            s.body = Some(age);
        }
    }

    /// A frame of every shot on its way, at the frame `at`
    pub fn step(&mut self, grid: &Grid, water: f32, at: f32) {
        let stamps = &mut self.stamps;
        self.flying.retain_mut(|s| {
            let p = s.flight.at;
            s.flight.step();
            let met = stage_meets(grid, p, s.flight.at);
            let share = met.unwrap_or(1.0);
            let q: [f32; 3] = core::array::from_fn(|i| p[i] + (s.flight.at[i] - p[i]) * share);
            let way = crate::geom::unit2([s.flight.vel[0], s.flight.vel[2]]);
            s.drips -= crate::geom::flat(p, q);
            if s.drips <= 0.0 {
                s.drips += DRIPS_EVERY;
                let meets = |a, b| stage_meets(grid, a, b);
                if let Some((on, frames)) = fall(q, [0.0; 3], water, meets) {
                    stamps.push(Stamp {
                        centre: on,
                        way,
                        semi: [DRIP; 2],
                        frame: at + frames as f32,
                    });
                }
            }
            let stopped = met.is_some() || s.body.is_some_and(|age| s.flight.age > age);
            if stopped {
                // On the floor just under where it stopped, if there is one: a wall's foot is not
                if let Some(y) = grid.ground(p[0], p[1], p[2])
                    && y >= water
                    && p[1] - y < SAME_FLOOR
                {
                    stamps.push(Stamp::blot(s.launch, [q[0], y, q[2]], way, at));
                }
                return false;
            }
            q[1] >= water - 3.0 && s.flight.age < SHOT_FRAMES
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shot_paints_the_floor_where_it_comes_down_long_along_its_way() {
        let grid = Grid::shaped(80, 80, 5.0, -10.0, |_, _| true);
        let mut shots = OwnShots::default();
        let from = [10.0, 7.0, 20.0];
        shots.fire(Flight::new(from, [1.0, 0.0, 0.0], 2.0, 0.0), 0, None);
        for f in 0..SHOT_FRAMES {
            shots.step(&grid, 0.0, f as f32);
        }
        assert!(!shots.any_flying());
        let blot = shots.stamps.iter().find(|s| s.semi[0] == HALF).unwrap();
        assert!(blot.centre[0] > 15.0 && blot.semi[1] > blot.semi[0]);
        let [x, y, z] = blot.centre;
        assert!(blot.covers([x + blot.semi[1] - 0.1, y, z]));
        assert!(!blot.covers([x, y, z + blot.semi[1] - 0.1]));
        assert!(!blot.covers([x, y + 2.0, z]));
    }

    #[test]
    fn a_shot_into_a_body_paints_only_a_floor_near_under_it() {
        let grid = Grid::shaped(80, 80, 5.0, -10.0, |_, _| true);
        for (height, n) in [(6.0, 1), (12.0, 0)] {
            let mut shots = OwnShots::default();
            let from = [10.0, height, 20.0];
            shots.fire(Flight::new(from, [1.0, 0.0, 0.0], 2.0, 0.0), 0, Some(1));
            for f in 0..4 {
                shots.step(&grid, 0.0, f as f32);
            }
            assert_eq!(shots.stamps.iter().filter(|s| s.semi[0] == HALF).count(), n);
        }
    }
}
