//! A Slammin' Lid's top as ground for the feet: jump onto one that has slammed, shoot its pilot
//! from there and ride it up, with nothing at the feet that bites.
//!
//! What stands on it is carried with it. Nothing on it takes ink: the feet walk there and the
//! tank fills as a kid's.

use crate::geom::flat;
use crate::world::{Foe, KIND_LID};
use std::cell::Cell;

/// The feet's height over the Lid's point by their distance from its axis: a kid's capsule on its
/// settled top
const FEET: [(f32, f32); 11] = [
    (2.4, 0.634),
    (2.7, 0.590),
    (2.93, 0.550),
    (3.1, 0.515),
    (3.2, 0.472),
    (3.3, 0.405),
    (3.4, 0.300),
    (3.5, 0.162),
    (3.65, -0.040),
    (3.7, -0.100),
    (4.6, -0.235),
];
/// The face itself, what stops a shot
const FACE: [(f32, f32); 4] = [
    (2.408, 0.634),
    (2.934, 0.544),
    (3.388, -0.073),
    (4.505, -0.222),
];
/// Feet past this are off it
pub const EDGE: f32 = 4.6;
/// The pilot's body keeps the feet this far off its axis (its radius 1 and the capsule's 0.39)
pub const PILOT: f32 = 1.4;
/// The step up from the ring round its rim to its middle 0.62 within 0.45: feet that came down
/// outside of it stay out there
const STEP_AT: f32 = 3.4;
/// Lessers get no nearer its axis than this and their own body while it is on the ground
pub const KEEPS_OUT: f32 = 4.3;
/// Feet come down onto it from this far under it at the most, and those on it go up its slope by so
/// much a step
const ONTO: f32 = 0.25;
const UP: f32 = 0.9;
/// A lesser this far under feet on it does not bite them
pub const UNDER_REACH: f32 = 1.1;
/// Feet so far under and over its height are on it (as it flies its body goes up and down by 0.39
/// of its own)
const ON: std::ops::RangeInclusive<f32> = -0.35..=0.5;
/// Where a jump onto it may begin, off its axis: at a walk's 0.096 a frame from 5.2 to 8.9 it is
/// over the rim by the rim, at a swim's 0.19 from farther
pub const LEAP_FROM: [f32; 2] = [5.2, 8.2];
/// The frames B is held, and those from the jump to the feet on it
pub const LEAP_B: i32 = 30;
pub const LEAP_FLIES: f32 = 34.0;
/// Where on its top the feet are to come down, off its axis
const COMES_DOWN: f32 = 2.7;

/// Whether the feet jump now, `off` its axis and going toward it at `inward` a frame: once what
/// they go in the air has them on its top (over the rim from the 8th frame of a held jump to the
/// 46th). A jump out of a turn, the feet still on their way off, came down on its very edge
pub fn takes_off(off: f32, inward: f32) -> bool {
    off <= (COMES_DOWN + 30.0 * inward).max(LEAP_FROM[0] - 0.2)
}

fn along(line: &[(f32, f32)], r: f32) -> f32 {
    if r <= line[0].0 {
        return line[0].1;
    }
    line.windows(2)
        .find(|w| r <= w[1].0)
        .map_or(line[line.len() - 1].1, |w| {
            let s = (r - w[0].0) / (w[1].0 - w[0].0);
            w[0].1 + (w[1].1 - w[0].1) * s
        })
}

/// How high the feet are over the Lid's point at a distance from its axis; none past its edge
pub fn feet(r: f32) -> Option<f32> {
    (r <= EDGE).then(|| along(&FEET, r))
}

/// Whether a place is under its face, and so out of the pilot's sight
pub fn hides(lid: [f32; 3], p: [f32; 3], radius: f32) -> bool {
    let r = flat(lid, p);
    r <= FACE[3].0 && p[1] - radius < lid[1] + along(&FACE, r)
}

/// Whether feet are on the top of a Lid at a place
pub fn stands_on(lid: [f32; 3], q: [f32; 3]) -> bool {
    feet(flat(lid, q)).is_some_and(|h| ON.contains(&(q[1] - lid[1] - h)))
}

/// The living Lid whose top a row's feet are on
pub fn under_row<'a>(foes: impl IntoIterator<Item = &'a Foe>, q: [f32; 3]) -> Option<&'a Foe> {
    foes.into_iter()
        .filter(|s| s.raw.kind == KIND_LID && s.alive())
        .find(|s| stands_on(s.pos, q))
}

std::thread_local! {
    /// The Lids of the run going on now, which of them its feet are on, and how far off its axis
    static DECKS: Cell<Set> = const { Cell::new(([None; 2], None)) };
}

/// The Lids and the one under the feet, as [`DECKS`] has them
type Set = ([Option<[f32; 3]>; 2], Option<(usize, f32)>);

/// The Lids as a step of a run begins, till this is dropped: what there was before it again
pub struct Decks(Set);

impl Drop for Decks {
    fn drop(&mut self) {
        DECKS.with(|d| d.set(self.0));
    }
}

/// The Lids where they are now, for the ground of a run whose feet are at a place, in the air or not
pub fn put(lids: impl IntoIterator<Item = [f32; 3]>, q: [f32; 3], in_air: bool) -> Decks {
    let mut at = [None; 2];
    for (to, lid) in at.iter_mut().zip(lids) {
        *to = Some(lid);
    }
    let on = at.iter().enumerate().find_map(|(k, lid)| {
        let lid = (*lid)?;
        let r = flat(lid, q);
        let h = feet(r)?;
        (!in_air && ON.contains(&(q[1] - lid[1] - h))).then_some((k, r))
    });
    Decks(DECKS.with(|d| d.replace((at, on))))
}

/// The living Lids of a row, for the ground under its feet while the hands have it
pub fn put_row(w: &crate::world::World) -> Option<Decks> {
    Some({
        let lids = w
            .foes
            .iter()
            .filter(|s| s.raw.kind == KIND_LID && s.alive())
            .map(|s| s.pos);
        put(lids, w.pos(), w.me.under_feet & 1 == 1)
    })
}

/// The Lid's top under a place no higher than a ceiling: feet come onto it from over it alone, and on it they go up its slope
pub fn under(q: [f32; 3], ceiling: f32) -> Option<f32> {
    let (at, on) = DECKS.with(Cell::get);
    at.iter()
        .enumerate()
        .filter_map(|(k, lid)| {
            let lid = (*lid)?;
            let y = lid[1] + feet(flat(lid, q))?;
            let most = if on.is_some_and(|o| o.0 == k) {
                q[1] + UP
            } else {
                ceiling.min(q[1] + ONTO)
            };
            (y <= most).then_some(y)
        })
        .max_by(f32::total_cmp)
}

/// Whether the feet are on a Lid as the step began and a place is on it still
pub fn holds(q: [f32; 3]) -> bool {
    let (at, on) = DECKS.with(Cell::get);
    on.and_then(|o| at[o.0])
        .is_some_and(|lid| feet(flat(lid, q)).is_some_and(|h| (q[1] - lid[1] - h).abs() < UP))
}

pub(crate) fn carried_with_pilot(
    q: [f32; 3],
    from: [f32; 3],
    to: [f32; 3],
    pilot: bool,
) -> Option<[f32; 3]> {
    let (at, on) = DECKS.with(Cell::get);
    let (k, was) = on?;
    let lid = at[k]?;
    if flat(lid, from) > 0.01 || (lid[1] - from[1]).abs() > 0.01 || !holds(q) {
        return None;
    }
    let mut off = [q[0] - from[0], q[2] - from[2]];
    let r = off[0].hypot(off[1]);
    let least = if was >= STEP_AT {
        STEP_AT + 0.05
    } else if pilot {
        PILOT
    } else {
        0.
    };
    if r < least {
        let out = if r > 0.01 {
            [off[0] / r, off[1] / r]
        } else {
            [1.0, 0.0]
        };
        off = [out[0] * least, out[1] * least];
    }
    let h = feet(off[0].hypot(off[1]))?;
    Some([to[0] + off[0], to[1] + h, to[2] + off[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    const LID: [f32; 3] = [0.0, 17.9, 0.0];

    #[test]
    fn its_rim_hides_the_pilot_from_the_ground_beside_it() {
        // A shot from a kid's muzzle at 5 off to the head 1.5 over it goes under the rim's height near the axis; from 3.7 off on it it does not
        assert!(hides(LID, [2.4, 18.4, 0.0], 0.2));
        assert!(!hides(LID, [3.4, 18.9, 0.0], 0.2));
        assert!(!hides(LID, [4.7, 17.2, 0.0], 0.2));
    }
}
