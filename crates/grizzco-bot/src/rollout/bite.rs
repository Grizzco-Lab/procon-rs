//! The lessers' bites: who can start one, when it lands and how far it reaches.
use super::{Comer, LesserBite};
use crate::world::{KIND_CHUM, KIND_COHOCK};

/// The frames a Cohock roars for after a hit that landed
pub(super) const ROAR: f32 = 80.0;

/// Seed the opening row at its motion's endpoint.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Form {
    blend: f32,
    smooth: f32,
    bullet: f32,
    main: f32,
}

impl Form {
    pub(super) fn new(squid: bool) -> Self {
        let blend = if squid { 1.0 } else { 0.0 };
        Self {
            blend,
            smooth: blend,
            bullet: blend,
            main: blend,
        }
    }

    pub(super) fn step(&mut self, squid: bool) {
        if (squid && self.blend == 1.) || (!squid && self.smooth == 0.) {
            return;
        }
        self.blend = (self.blend + if squid { 0.1 } else { -0.1 }).clamp(0.0, 1.0);
        if self.smooth <= self.blend + 0.001 {
            self.smooth = self.blend;
        } else {
            self.smooth += (self.blend - self.smooth) * 0.1;
        }
        for (cache, value) in [
            (&mut self.bullet, self.blend),
            (&mut self.main, self.smooth),
        ] {
            if value == 0.0 || value == 1.0 || (*cache - value).abs() > 0.2 {
                *cache = value;
            }
        }
    }
}

impl LesserBite {
    /// The two bodies have the same local shape.
    pub(super) fn sensor(&self, c: &Comer, age: Option<f32>) -> [f32; 3] {
        let mut centre = self.centre(c.pos, c.fwd);
        if c.kind == KIND_CHUM {
            if age.is_some() {
                centre[1] = c.pos[1] + 0.84;
            } else {
                centre[0] += c.fwd[0] * (0.433 - self.ahead);
                centre[2] += c.fwd[1] * (0.433 - self.ahead);
            }
        }
        centre
    }

    /// Whether the feet are where it starts an attack. A Chum sways as it walks, which a row does
    /// not show, so it has a margin.
    pub(super) fn senses(
        &self,
        c: &Comer,
        q: [f32; 3],
        centre: [f32; 3],
        form: Form,
        env: f32,
    ) -> bool {
        let margin = if c.kind == KIND_CHUM { 0.05 } else { 0.0 };
        self.overlaps(q, centre, false, form, env + margin)
    }

    /// Whether its bite meets the player's bodies, with a margin for the lean a row does not show
    pub(super) fn meets(
        &self,
        q: [f32; 3],
        centre: [f32; 3],
        strike: bool,
        form: Form,
        env: f32,
    ) -> bool {
        self.overlaps(q, centre, strike, form, env + 0.05)
    }

    fn overlaps(
        &self,
        q: [f32; 3],
        centre: [f32; 3],
        strike: bool,
        form: Form,
        margin: f32,
    ) -> bool {
        let y = centre[1] - q[1];
        let d2 = (centre[0] - q[0]).powi(2) + (centre[2] - q[2]).powi(2);
        let meets = |r: f32, lo: f32, hi: f32| {
            let dy = y - y.clamp(lo, hi);
            d2 + dy * dy <= (self.radius + margin + r).powi(2)
        };
        let r = 0.35 + (0.8 - 0.35) * form.bullet;
        let h = 1.65 * (1.0 - form.bullet);
        let lo = r.min(h * 0.5);
        if meets(r, lo, h - lo) {
            return true;
        }
        let (r, lo, hi) = form.others();
        !strike && (meets(0.6, 0.6, 0.6 + 0.7 * (1.0 - form.main)) || meets(r, lo, hi))
    }

    /// In its attack it goes on toward the feet at the speed it had, and brakes for what is left of
    /// the way.
    #[inline]
    pub(super) fn pursue(
        &self,
        c: &mut Comer,
        q: [f32; 3],
        dir: [f32; 2],
        off: f32,
        pace: f32,
        form: Form,
    ) {
        const DT: f32 = 1.0 / 60.0;
        // No faster than its braking stops it within what is left
        let speed = (pace * 60.0).min((2.0 * super::EEL_MOVE.acc * off.max(0.0)).sqrt());
        let [x, z] = c.vel.unwrap_or_else(|| dir.map(|u| u * speed));
        c.vel = Some(super::EEL_MOVE.step([x, z], dir, speed));
        // Resolve just the lesser side against the given feet. Slide from an existing overlap
        // instead of teleporting on the first frame.
        let (lo, hi) = segment(c.kind);
        let (r, from, to) = form.others();
        let dy = (c.pos[1] + lo - (q[1] + to))
            .max(q[1] + from - (c.pos[1] + hi))
            .max(0.);
        let delta = [x * DT, z * DT];
        let from = [
            c.pos[0] + c.fwd[0] * self.body_ahead - q[0],
            c.pos[2] + c.fwd[1] * self.body_ahead - q[2],
        ];
        let min2 = (self.body + r).powi(2) - dy * dy;
        let [dx, dz] = if min2 > 0.0 {
            super::slid(from, delta, min2.sqrt(), 0.)
        } else {
            delta
        };
        c.pos[0] += dx;
        c.pos[2] += dz;
    }
}

impl Form {
    pub(super) fn ground_top(self) -> f32 {
        0.6 + 0.7 * (1. - self.main)
    }

    pub(super) fn others(self) -> (f32, f32, f32) {
        let r = 0.39 + 0.01 * self.main;
        let lower = 0.39 - r * self.main;
        (r, lower, lower + 0.72 * (1.0 - self.main))
    }
}

pub(super) fn segment(kind: u8) -> (f32, f32) {
    match kind {
        KIND_CHUM => (0.75, 1.75),
        KIND_COHOCK => (1.2, 2.4),
        _ => (0.5, 1.1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rollout::{fresh_lesser, on_its_left};
    use crate::world::KIND_SMALLFRY;

    #[test]
    fn the_side_selects_the_strike() {
        let q = [0.; 3];
        let c = fresh_lesser(KIND_CHUM, 0, q, [1., 0., 0.]);
        let b = LesserBite::of(c.kind).unwrap();
        assert_eq!(b.sensor(&c, Some(15.0)), [0.4, 0.84, 0.]);
        let small = LesserBite::of(KIND_SMALLFRY).unwrap();
        assert_eq!(small.up, 0.9);
        let clip = |z| small.clip(on_its_left(c.fwd, q, [1., 0., z])).0;
        assert_eq!(clip(0.), (15., 20.));
        assert_eq!(clip(-0.001), (10., 15.));
        assert_eq!(clip(0.001), (15., 20.));
    }

    #[test]
    fn only_the_sensor_sees_main_and_the_strike_allows_five_hundredths() {
        let b = LesserBite::of(KIND_CHUM).unwrap();
        let q = [0.; 3];
        let form = Form::new(false);
        let c = [1.65, 0.8, 0.];
        assert!(b.meets(q, c, false, form, 0.));
        assert!(!b.meets(q, c, true, form, 0.));
        assert!(b.meets(q, [1.5, 0.8, 0.], true, form, 0.));
        assert!(!b.meets(q, [1.501, 0.8, 0.], true, form, 0.));
    }

    #[test]
    fn a_dive_changes_the_receiver_over_ten_steps() {
        let b = LesserBite::of(KIND_SMALLFRY).unwrap();
        let mut f = Form::default();
        f.step(true);
        assert_eq!(f.bullet, 0.);
        assert!(!b.meets([0.; 3], [1.6, 0., 0.], true, f, 0.));
        for _ in 1..10 {
            f.step(true);
        }
        assert_eq!(f.bullet, 1.);
        assert!(b.meets([0.; 3], [1.6, 0., 0.], true, f, 0.));
        for _ in 0..10 {
            f.step(false);
        }
        assert_eq!(f.bullet, 0.);
        assert!(f.main > 0.);
    }

    #[test]
    fn the_command_can_turn_before_the_retained_velocity() {
        let b = LesserBite::of(KIND_CHUM).unwrap();
        let q = [0., 0., 3.];
        let mut c = fresh_lesser(KIND_CHUM, 0, [0.; 3], q);
        c.vel = Some([4.608, 0.]);
        b.pursue(&mut c, q, [0., 1.], 3., b.walk, Form::default());
        assert!((c.pos[0] - b.walk).abs() < 1e-6);
        assert_eq!(c.pos[2], 0.);
        let [x, z] = c.vel.unwrap();
        assert!(x < 4.608 && z > 0.);
    }
}
