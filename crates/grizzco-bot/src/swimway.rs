//! A way to a place is swum, a squid on our ink and a kid elsewhere, by one rule in the runs and
//! the hands.
//!
//! The gun fires on such a way only at a lesser that stands on it and reaches the feet before
//! they are past, a short burst and back to the swim, and at the boss whose kill is the part's
//! goal ([`goal`]) where its shots count from the way. A lesser that bites already is met as
//! anywhere. A part whose goal is the lessers themselves is not swum ([`swum`]).

use crate::goals::Key;
use crate::sequences::{Act, Gun, Part};

/// How far off the straight way ahead, past its bite, a lesser stands on the way ([`stands_on_the_way`])
pub const ON_THE_WAY: f32 = 0.5;

/// Whether a lesser at a place, with its bite's reach, stands on the straight way ahead from the
/// feet to the way's end: on their level (within `high`) and its flat distance from that stretch,
/// the feet's own place left out (one behind them, or level with them, they leave), within its
/// reach and [`ON_THE_WAY`]
pub fn stands_on_the_way(
    pos: [f32; 3],
    reach: f32,
    feet: [f32; 3],
    to: [f32; 3],
    high: f32,
) -> bool {
    if (pos[1] - feet[1]).abs() > high && (pos[1] - to[1]).abs() > high {
        return false;
    }
    let (dx, dz) = (to[0] - feet[0], to[2] - feet[2]);
    let len2 = dx * dx + dz * dz;
    if len2 < 1e-6 {
        return false;
    }
    let u = ((pos[0] - feet[0]) * dx + (pos[2] - feet[2]) * dz) / len2;
    if u <= 0.0 {
        return false;
    }
    let u = u.min(1.0);
    let (x, z) = (feet[0] + dx * u - pos[0], feet[2] + dz * u - pos[2]);
    x.hypot(z) <= reach + ON_THE_WAY
}

/// Whether a part's way is swum with the trigger held: a way to a place whose goal is not the lessers themselves, its own gun
/// not on what comes and nothing to clear in its end
pub fn swum(part: &Part) -> bool {
    matches!(part.act, Act::Go(_)) && part.gun.own() != Gun::Comers
}

/// The boss whose kill is a swum way's goal ([`swum`]), the part's own gun's, if any: the one boss the gun fires at from the way
pub fn goal(part: &Part) -> Option<Key> {
    part.gun.boss()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lesser stands on the way where it is within its bite and half a unit of the straight way
    /// ahead, on the feet's level; one behind the feet, far to a side, past the end's bite or on
    /// another level does not
    #[test]
    fn what_stands_on_the_way_ahead_is_met_and_nothing_else() {
        let (feet, to) = ([0.0, 15.5, 0.0], [0.0, 15.5, 10.0]);
        let on = |pos: [f32; 3]| stands_on_the_way(pos, 1.0, feet, to, 2.5);
        assert!(on([0.5, 15.5, 4.0]));
        assert!(on([1.4, 15.5, 9.0]));
        assert!(on([0.0, 15.5, 11.2]));
        assert!(!on([0.0, 15.5, -1.0]));
        assert!(!on([2.0, 15.5, 4.0]));
        assert!(!on([0.0, 15.5, 12.0]));
        assert!(!on([0.5, 19.5, 4.0]));
        assert!(!stands_on_the_way([0.5, 15.5, 4.0], 1.0, feet, feet, 2.5));
    }
}
