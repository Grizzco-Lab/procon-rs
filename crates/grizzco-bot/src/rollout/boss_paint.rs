//! The enemy's shots that meet the floor and paint it. A Drizzler's rain and the splashes of a
//! Steelhead's bomb are not in it.

use super::{Brain, Look, State};
use crate::fishlaw::Fish;
use crate::nav::Nav;
use crate::pillar::{Landing, Shots};
use crate::world::KIND_PILLAR;
use alloc::sync::Arc;
use std::sync::OnceLock;

/// The opening row's Sticks share a forecast with every branch of the look.
/// A later arrival belongs to just the branch that drew it and its children.
/// Don't run a shot's flight at birth, hundreds of frames before it can fire.
#[derive(Debug)]
pub(super) struct Arrival {
    key: (u16, u16),
    came: i32,
    axis: [f32; 3],
    facing: [f32; 2],
    landings: OnceLock<Vec<Landing>>,
    previous: Option<Arc<Self>>,
}

impl Arrival {
    pub(super) fn new(
        key: (u16, u16),
        came: i32,
        axis: [f32; 3],
        facing: [f32; 2],
        previous: Option<Arc<Self>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            key,
            came,
            axis,
            facing,
            landings: OnceLock::new(),
            previous,
        })
    }

    fn shots(&self, t: i32, horizon: i32, nav: &Nav) -> &[Landing] {
        if let Some(v) = self.landings.get() {
            return v;
        }
        let (state, age) = crate::schedule::fish_state((t - self.came) as f32);
        if state != 9 {
            return &[];
        }
        self.landings.get_or_init(|| {
            let mut fish = Fish::landing(self.axis, self.facing);
            fish.st = age - t as f32;
            let mut v = Shots::paint(self.key, &fish, horizon, nav);
            v.sort_unstable_by_key(|l| l.t);
            v
        })
    }
}

pub(super) fn sticks(brain: &Brain, look: &Look, st: &mut State, step: i32) {
    let Some(nav) = &brain.nav else { return };
    let opening = look.stick_paint.get_or_init(|| {
        let mut v = Vec::new();
        for foe in look
            .w
            .foes
            .iter()
            .filter(|s| s.raw.kind == KIND_PILLAR && s.alive())
        {
            let opens = if foe.raw.behaviour_state < 8 {
                let Some(k) = brain.kill_facts(look.w, foe) else {
                    continue;
                };
                k.opens
            } else {
                0.0
            };
            if let Some(fish) = Fish::of(foe, opens) {
                v.extend(Shots::paint(foe.key(), &fish, look.horizon, nav));
            }
        }
        v.sort_unstable_by_key(|l| l.t);
        v
    });
    let mut born = st.stick_paint.as_deref();
    let mut shots = opening.as_slice();
    loop {
        let start = shots.partition_point(|l| l.t <= st.t - step);
        for l in shots[start..].iter().take_while(|l| l.t <= st.t) {
            // Death stops later launches. Both projectiles already in flight finish.
            if let Some((key, launch)) = l.source
                && let Some((_, _, Some((dead, _)))) = st.boss_of(key)
                && dead <= launch
            {
                continue;
            }
            if let Some(paint) = &mut st.paint_run {
                let pos = [l.centre[0], l.at[1], l.centre[1]];
                paint.ellipse(l.t, pos, l.way, l.semi[1], l.semi[0]);
            }
        }
        let Some(arrival) = born else { break };
        shots = arrival.shots(st.t, look.horizon, nav);
        born = arrival.previous.as_deref();
    }
}

/// The damage radii and the map's old missile shortcut do not describe these paint radii.
pub(super) fn blast(brain: &Brain, st: &mut State, t: i32, mut at: [f32; 3], kind: &str) {
    let radius = match kind {
        "missile" => 3.0,
        "bomb" => 10.0,
        _ => return,
    };
    if let Some(nav) = &brain.nav {
        let Some(y) = nav.grid.ground(at[0], at[1], at[2]) else {
            return;
        };
        if !nav.grid.takes_ink(at[0], y, at[2], nav.water) {
            return;
        }
        at[1] = y;
    }
    if let Some(paint) = &mut st.paint_run {
        paint.enemy(t, at, radius);
    }
}

/// Follow the ray through the grid's floors, to water or 200 units, with at most three contacts.
/// The first contact is remembered across updates. The grid models top faces only, no
/// wall/underside paint.
pub(super) fn beam(nav: &Nav, st: &mut State, i: usize, t: i32, from: [f32; 3], d: [f32; 3]) {
    let Some(paint) = &mut st.paint_run else {
        return;
    };
    if d[1] >= 0.0 || !crate::geom::finite(d) || !crate::geom::finite(from) {
        return;
    }
    let grid = &nav.grid;
    let to = ((nav.water - from[1]) / d[1]).min(200.0);
    let mut hits = 0;
    let mut a = 0.0;
    while a < to {
        let b = (a + grid.cell).min(to);
        let at = |u: f32| [from[0] + d[0] * u, from[1] + d[1] * u, from[2] + d[2] * u];
        let p = at(b);
        if let Some((x, z)) = grid.cell_of(p[0], p[2]) {
            for layer in 0..grid.layers {
                let y = grid.surface(x, z, layer);
                if !y.is_finite() || y < p[1] || y <= nav.water {
                    break;
                }
                if y >= from[1] + d[1] * a {
                    continue;
                }
                let q = at((y - from[1]) / d[1]);
                if !grid.takes_ink(q[0], y, q[2], nav.water) {
                    continue;
                }
                let radius = if st.beam_painted & (1 << i) == 0 {
                    2.0
                } else {
                    1.0
                };
                paint.enemy(t, q, radius);
                st.beam_painted |= 1 << i;
                hits += 1;
                if hits == 3 {
                    return;
                }
            }
        }
        a = b;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::danger::{Forecast, Zone};
    use crate::paint::Owner;
    use crate::rollout::Missile;
    use crate::terrain::Grid;
    use crate::world::Tracker;
    use crate::world::testing::{player, row};

    fn stage() -> Brain {
        Brain::new(Some(Nav::new(Grid::flat(100, 100, 15.5), 9.0)))
    }

    #[test]
    fn missiles_and_bombs_paint_only_on_impact_even_away_from_the_player() {
        let brain = stage();
        let w = Tracker::default()
            .see(&row(1, player([2., 15.5, 2.]), vec![]))
            .unwrap();
        let mut fc = Forecast::new(&w);
        let a = [10., 15.5, 35.];
        let b = [35., 15.5, 35.];
        let c = [10., 15.5, 10.];
        let d = [35., 15.5, 10.];
        for (name, centre) in [("missile", a), ("bomb", b)] {
            fc.zones.push(Zone {
                centre,
                radius: 5.,
                frames: 3.5,
                name,
                hard: true,
            });
        }
        let mut look = brain.look_at(&w, &fc, &[]);
        look.play = true;
        let mut st = brain.state_now(&look);
        st.missiles_n = 1;
        st.missiles[0] = Missile {
            place: Some(c),
            lands_at: 4.,
            ..Missile::default()
        };
        st.thrown.push((d, 4., d));
        st.t = 6;
        brain.what_lands(&look, &mut st, 6);
        let paint = st.paint_run.as_ref().unwrap();
        for (p, radius) in [(a, 3.), (b, 10.), (c, 3.), (d, 10.)] {
            assert_eq!(paint.at(p, 3), None);
            let near = [p[0] + radius - 0.1, p[1], p[2]];
            let far = [p[0] + radius + 0.1, p[1], p[2]];
            assert_eq!(paint.at(near, 4), Some(Owner::Enemy));
            assert_eq!(paint.at(far, 4), None);
        }
    }

    #[test]
    fn a_beam_paints_the_floor_it_crosses_and_remembers_its_first_contact() {
        let brain = stage();
        let nav = brain.nav.as_ref().unwrap();
        let w = Tracker::default()
            .see(&row(1, player([2., 15.5, 2.]), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let mut look = brain.look_at(&w, &fc, &[]);
        look.play = true;
        let mut st = brain.state_now(&look);
        let from = [5., 23.5, 10.];
        beam(nav, &mut st, 0, 1, from, [1., 0., 0.]);
        beam(nav, &mut st, 0, 2, from, [0.8, -0.6, 0.]);
        beam(nav, &mut st, 0, 3, [5., 23.5, 20.], [0.8, -0.6, 0.]);
        let paint = st.paint_run.as_ref().unwrap();
        let x = 5. + 8. * 0.8 / 0.6;
        assert_eq!(paint.at([x, 15.5, 10.], 1), None);
        assert_eq!(paint.at([x, 15.5, 11.5], 2), Some(Owner::Enemy));
        assert_eq!(paint.at([x, 15.5, 20.], 3), Some(Owner::Enemy));
        assert_eq!(paint.at([x, 15.5, 21.5], 3), None);
        assert_eq!(paint.at([7., 15.5, 10.], 3), None);
    }
}
