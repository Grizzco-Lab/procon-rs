//! A bomb thrown out of a jump from the swim, for a Flyfish: B from the swim, R down in the air,
//! let go at the jump's top. It goes farther than from the ground and over what stands between,
//! and the lessers have lost the feet by the landing.
use super::*;
use crate::gun;

type Point = [f32; 3];

/// Frames from B to the bomb's leaving, and for how many of them B is held and the feet are a squid still
pub(crate) const LEAVES: i32 = 25;
pub(crate) const B_HELD: i32 = 24;
pub(crate) const SQUID: i32 = 14;
/// How far off a launcher the feet jump: nearer a lob from the ground does, farther nothing gets there
pub(crate) const FROM: [f32; 2] = [7.0, 27.0];
/// The least a bomb falls for its way on where it goes in: flatter it only passes over the rim
const FALLS: f32 = 0.5;
/// How far off the launcher's middle its way may pass
const OFF: f32 = 0.6;
/// The longest a jump is in the air
const FLIES: i32 = 110;

/// A throw out of a jump begun now: the camera's point and pitch as the bomb leaves, where the feet are then, and its frames from there to the mouth
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hop {
    pub aim: Point,
    pub pitch: f32,
    pub flies: i32,
}

/// The feet in the air as [`Brain::air_frames`] moves them
struct Flight {
    q: Point,
    air: flight::Air,
    face: [f32; 2],
}

enum Now {
    Up,
    Down,
    Sea,
}

impl Brain {
    fn flies_on(&self, f: &mut Flight, way: Option<[f32; 2]>, squid: bool, b: bool) -> Now {
        let moving = f.air.flat[0].hypot(f.air.flat[1]);
        let face = if f.face != [0.0; 2] {
            f.face
        } else if moving > 1e-4 {
            f.air.flat.map(|x| x / moving)
        } else {
            way.unwrap_or([0.0, 1.0])
        };
        f.face = way.map_or(face, |d| flight::turned(face, d));
        let d = f.air.step(way, squid, b, f.face, None);
        let along = d[0].hypot(d[2]);
        if along > 1e-6 && self.air_free(f.q, [d[0] / along, d[2] / along], along) {
            (f.q[0], f.q[2]) = (f.q[0] + d[0], f.q[2] + d[2]);
        } else {
            f.air.flat = [0.0; 2];
        }
        let before = f.q[1];
        f.q[1] += d[1];
        if d[1] <= 0.0
            && self
                .support_below(f.q, squid, before)
                .is_some_and(|g| f.q[1] <= g)
        {
            return Now::Down;
        }
        if self.nav.as_ref().is_some_and(|n| f.q[1] < n.water) {
            Now::Sea
        } else {
            Now::Up
        }
    }

    /// The throw into a launcher out of a jump begun now from the feet at a place, going at a velocity, with the stick held along a way: none where
    /// no arc gets into it from the jump's top, where something stands in its way, or where the feet come down before it or in the sea
    pub(crate) fn hop_throw(
        &self,
        q: Point,
        v: [f32; 2],
        squid: bool,
        way: Option<[f32; 2]>,
        cup: Point,
    ) -> Option<Hop> {
        let grid = &self.nav.as_ref()?.grid;
        if !(FROM[0]..=FROM[1]).contains(&flat(q, cup)) {
            return None;
        }
        let mut f = Flight {
            q,
            air: flight::Air::taking_off(v),
            face: [0.0; 2],
        };
        for i in 0..LEAVES {
            if !matches!(
                self.flies_on(&mut f, way, squid && i < SQUID, i < B_HELD),
                Now::Up
            ) {
                return None;
            }
        }
        let (at, going) = (f.q, [f.air.flat[0], f.air.up(), f.air.flat[1]]);
        let (far, up) = (flat(at, cup), crate::tactics::flyfish_up(cup, at[1]));
        let to = toward(at, cup);
        let slack = crate::tactics::FLYFISH_THROW_SLACK;
        let mut d = to;
        let mut thrown = None;
        for _ in 0..3 {
            let along = going[0] * d[0] + going[2] * d[1];
            let across = going[2] * d[0] - going[0] * d[1];
            let (pitch, _) = [0.0, slack, -slack]
                .into_iter()
                .find_map(|by| gun::bomb_solve_going(far + by, up, along, going[1]))?;
            let (s, c) = (to[1].atan2(to[0]) - gun::bomb_lead(pitch, along, across)).sin_cos();
            d = [c, s];
            thrown = Some(pitch);
        }
        let pitch = thrown?;
        // Its own way there: down into the mouth from above, and nothing in between
        let mut b = lives::Bomb::new(at, d, pitch, going);
        let mut flies = 0;
        loop {
            let was = b.at();
            b.falls();
            flies += 1;
            if crate::shot::stage_meets(grid, was, b.at()).is_some() || flies > 120 {
                return None;
            }
            if b.at()[1] <= cup[1] + 0.4 && was[1] > cup[1] + 0.2 && b.at()[1] < was[1] {
                break;
            }
            if b.at()[1] < cup[1] - 3.0 {
                return None;
            }
        }
        if flat(b.at(), cup) > OFF || b.slope() < FALLS {
            return None;
        }
        // And the feet to the ground, on as a squid
        for _ in LEAVES..FLIES {
            match self.flies_on(&mut f, way, true, false) {
                Now::Up => {}
                Now::Down => {
                    let aim = [at[0] + d[0] * far, cup[1], at[2] + d[1] * far];
                    return Some(Hop { aim, pitch, flies });
                }
                Now::Sea => return None,
            }
        }
        None
    }
}
