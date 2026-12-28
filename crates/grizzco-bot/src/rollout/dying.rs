//! A Steel Eel goes on for a while once its driver is dead: it keeps its last heading until it
//! has a way again, then follows that.

use super::{
    Comer, EEL_ASKS_EVERY, EEL_CORNER, EEL_REACHES, EEL_WALK, World, dist, eel_actor,
    eel_corridor_to, eel_frame, finite, flat, fresh_eel, toward, unit2,
};

/// A Steel Eel's walk, units a second
const EEL_WALK_S: f32 = EEL_WALK * 60.0;

#[derive(Clone)]
pub(super) struct Motion {
    c: Comer,
    request: Option<[f32; 2]>,
}

// The target drops from 1.8 to 0.2 of ordinary walk. Its velocity has to catch up, so the peak
// comes several frames after death.
fn target(age: i32) -> f32 {
    EEL_WALK_S * (0.2 + 0.8 * (60 - age).max(0) as f32 / 30.0)
}

impl Motion {
    pub(super) fn from_row(e: &gameplay_data::state::Entity) -> Option<Box<Self>> {
        let f = [e.forward[0], e.forward[2]];
        if !finite(e.forward) || unit2(f) == [0.0; 2] {
            return None;
        }
        Some(Self::killed(fresh_eel(e.position, unit2(f), 0).0))
    }

    pub(super) fn killed(mut c: Comer) -> Box<Self> {
        if !c.vel.is_some_and(|v| v[0].is_finite() && v[1].is_finite()) {
            c.vel = Some(c.fwd.map(|v| v * EEL_WALK_S));
        }
        Box::new(Self { c, request: None })
    }

    pub(super) fn advance(
        &mut self,
        w: &World,
        tick: i32,
        age: i32,
        step: i32,
        goal: Option<[f32; 3]>,
    ) -> ([f32; 3], [f32; 2]) {
        let table = crate::navtable::loaded(w.stage);
        let first = w.f as i32 + tick - age;
        let c = &mut self.c;
        for frame in (age - step).max(0) + 1..=age {
            let actor = eel_actor(c);
            if (first + frame).rem_euclid(EEL_ASKS_EVERY) == 0
                && let (Some(t), Some(q)) = (table, goal)
                && let Some(path) = eel_corridor_to(t, actor, q, w.tide)
            {
                c.corridor = Some(path);
                c.way = None;
            }
            let heading = if let Some(path) = c.corridor.as_mut() {
                if let Some(p) = path.goal.filter(|p| dist(actor, *p) < EEL_REACHES) {
                    Some((c.fwd, p))
                } else {
                    path.heading_to(actor)
                }
            } else if let Some((path, _)) = c.way.as_mut() {
                while path.len() > 1 && flat(actor, path[0]) < EEL_CORNER {
                    path.remove(0);
                }
                path.first().map(|&p| (toward(actor, p), p))
            } else {
                None
            };
            if let Some((to, _)) = heading {
                self.request = Some(to);
            }
            let to = self.request.unwrap_or(c.fwd);
            eel_frame(table, c, to, target(frame));
        }
        (eel_actor(c), c.fwd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{
        Tracker,
        testing::{player, row},
    };

    #[test]
    fn dying_eel_surges_then_slows_to_one_fifth() {
        let (mut c, _) = super::super::fresh_eel([0.; 3], [1., 0.], 0);
        c.vel = Some([EEL_WALK_S, 0.]);
        let mut m = Motion::killed(c);
        let mut w = Tracker::default()
            .see(&row(10, player([0.; 3]), vec![]))
            .unwrap();
        w.stage = u8::MAX;
        m.advance(&w, 1, 1, 1, None);
        assert!((m.c.vel.unwrap()[0] / 60. - 0.0924).abs() < 1e-5);
        for age in [30, 60, 70] {
            let step = if age == 30 {
                29
            } else if age == 60 {
                30
            } else {
                10
            };
            let (_, fwd) = m.advance(&w, age, age, step, None);
            assert_eq!(fwd, [1., 0.]);
            let speed = if age == 30 { 0.0864 } else { 0.01728 };
            assert!((m.c.vel.unwrap()[0] / 60. - speed).abs() < 1e-5);
        }
    }
}
