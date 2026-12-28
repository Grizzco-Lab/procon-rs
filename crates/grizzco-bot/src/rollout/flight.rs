//! The feet in the air, an update (1/60 s) at a time: a jump's rise and what a held B adds to it, the fall, and the flat way as the stick
//! steers it.
//!
//! A small model of our own, its numbers fitted to jumps in recordings: with B held a jump peaks 1.73 up after 30 updates, with B let go
//! after 20 it peaks at 1.61.

/// How far off its axis a Fish Stick's top still holds the feet
pub const TOP_HOLD: f32 = 1.52;
/// A squid's swim and a kid's walk, units an update, which the flat speed in the air comes down to
const SWIM: f32 = 0.192;
const WALK: f32 = 0.096;
/// The rise of a jump's first update
const LAUNCH: f32 = 0.118;
/// What the rise keeps of itself an update, what gravity takes from it after the first, and what a held B gives back while it still rises
const KEEPS: f32 = 0.985;
const GRAVITY: f32 = 0.0074;
const HELD: f32 = 0.0044;
/// The stick's steer an update, spent evenly over so many updates in the air
const STEER: f32 = 0.01;
const STEER_FRAMES: f32 = 120.0;
/// The flat speed's drag an update, after so many updates in the air
const DRAG: f32 = 0.935;
const DRAG_FROM: i32 = 4;
/// Over so many updates a speed above the form's own comes down to it
const LIMIT_FRAMES: f32 = 20.0;

/// The feet in the air
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Air {
    /// The way up this update
    up: f32,
    /// The flat velocity, units an update
    pub flat: [f32; 2],
    /// Updates in the air
    pub n: i32,
}

impl Air {
    /// In a jump whose first update is this one, the feet going at `flat`
    pub fn jump(flat: [f32; 2]) -> Self {
        Self {
            up: LAUNCH,
            flat,
            n: 1,
        }
    }

    /// A jump's B taken on the ground, its first update still to come: the next [`Air::step`] with B held goes up by [`LAUNCH`]
    pub fn taking_off(flat: [f32; 2]) -> Self {
        Self {
            up: (LAUNCH - HELD) / KEEPS,
            flat,
            n: 0,
        }
    }

    /// Off an edge with no jump
    pub fn off(flat: [f32; 2]) -> Self {
        Self {
            up: 0.0,
            flat,
            n: 0,
        }
    }

    /// In the air already, at a row's velocity (up its second)
    pub fn of_row(velocity: [f32; 3]) -> Self {
        Self {
            up: velocity[1],
            flat: [velocity[0], velocity[2]],
            n: DRAG_FROM,
        }
    }

    /// This update's way up
    pub fn up(&self) -> f32 {
        self.up
    }

    /// The next update: the stick's way (none at rest), a squid's form, B held, the way the body faces, and a knock's displacement with its
    /// hold on what the stick does ([`super::knock_weight`]); the feet's way this update
    pub fn step(
        &mut self,
        way: Option<[f32; 2]>,
        squid: bool,
        b: bool,
        facing: [f32; 2],
        knock: Option<([f32; 2], f32)>,
    ) -> [f32; 3] {
        self.n += 1;
        self.up *= KEEPS;
        if self.n > 1 {
            self.up -= GRAVITY;
        }
        if b && self.up > 0.0 {
            self.up += HELD;
        }
        let most = if squid { SWIM } else { WALK };
        let speed = self.flat[0].hypot(self.flat[1]);
        if speed > most {
            let to = speed + (most - speed) * (self.n as f32 / LIMIT_FRAMES).min(1.0);
            self.flat = self.flat.map(|v| v * to / speed);
        }
        let goal = way.map_or([0.0; 2], |d| d.map(|v| v * most));
        let asked = [goal[0] - self.flat[0], goal[1] - self.flat[1]];
        let len = asked[0].hypot(asked[1]);
        if len > 1e-6 {
            // Less the further the body faces from the way asked, and less with the stick at rest
            let ahead = (asked[0] * facing[0] + asked[1] * facing[1]) / len;
            let least = if way.is_some() { 0.0 } else { 0.4 };
            let mut most = STEER
                * ((ahead + 1.0) * 0.5).max(least)
                * (1.0 - self.n as f32 / STEER_FRAMES).max(0.0);
            if let Some((k, hold)) = knock {
                most *= super::knock_weight(asked, k, hold);
            }
            let by = (most / len).min(1.0);
            self.flat = [self.flat[0] + asked[0] * by, self.flat[1] + asked[1] * by];
        }
        if self.n >= DRAG_FROM {
            self.flat = self.flat.map(|v| v * DRAG);
        }
        [self.flat[0], self.up, self.flat[1]]
    }
}

/// Where a body in the air faces an update on: turned toward the stick's way by at most 17.5 degrees, the slower the nearer it is
pub fn turned(face: [f32; 2], way: [f32; 2]) -> [f32; 2] {
    const TURN: f32 = 17.5;
    const FULL_AT: f32 = 110.0;
    let off = (face[0] * way[1] - face[1] * way[0])
        .atan2(face[0] * way[0] + face[1] * way[1])
        .to_degrees();
    let by = TURN * (off.abs() / FULL_AT).min(1.0).powi(2);
    let (s, c) = (by.min(off.abs()) * off.signum()).to_radians().sin_cos();
    [face[0] * c - face[1] * s, face[0] * s + face[1] * c]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The highest a jump goes with B held for so many updates, and the update it is there
    fn peak(hold: i32) -> (f32, i32) {
        let mut air = Air::taking_off([0.0, 0.18]);
        let (mut y, mut most) = (0.0, (0.0, 0));
        for k in 0..60 {
            y += air.step(Some([0.0, 1.0]), true, k < hold, [0.0, 1.0], None)[1];
            if y > most.0 {
                most = (y, k + 1);
            }
        }
        most
    }

    #[test]
    fn a_jump_peaks_where_the_recorded_ones_do() {
        let (held, let_go) = (peak(60), peak(20));
        assert!(
            (held.0 - 1.73).abs() < 0.02 && (held.1 - 30).abs() <= 1,
            "{held:?}"
        );
        assert!(
            (let_go.0 - 1.61).abs() < 0.02 && (let_go.1 - 24).abs() <= 1,
            "{let_go:?}"
        );
    }

    #[test]
    fn the_stick_steers_the_flight_and_a_stick_at_rest_slows_it() {
        let mut on = Air::of_row([0.0, -0.1, 0.12]);
        let mut rest = on;
        for _ in 0..20 {
            on.step(Some([1.0, 0.0]), true, false, [1.0, 0.0], None);
            rest.step(None, true, false, [0.0, 1.0], None);
        }
        assert!(on.flat[0] > 0.05 && on.flat[1] < 0.03, "{on:?}");
        assert!(rest.flat[1] < 0.03 && rest.flat[0].abs() < 1e-6, "{rest:?}");
        assert!(on.up() < -0.2);
    }

    #[test]
    fn a_kid_in_the_air_comes_down_to_its_walk() {
        let mut air = Air::jump([0.0, 0.19]);
        for _ in 0..25 {
            air.step(Some([0.0, 1.0]), false, true, [0.0, 1.0], None);
        }
        assert!(air.flat[1] <= WALK, "{air:?}");
    }
}
