//! A run that goes on for a whole job: a new plan changes nothing of what is already under way,
//! its shots in flight and its arrivals among them.

use super::{Brain, Mind, Scene};
use crate::beam::{self, Coming};
use crate::bosslaw::Law;
use crate::spawner::Spawner;
use alloc::sync::Arc;

impl Scene<'_> {
    /// The last step stops exactly at a delivery, also where contacts shorten the steps
    pub(crate) fn job(&mut self) {
        self.look.play = true;
    }
}

impl Mind {
    /// The wave from here on: who comes out, when and where
    pub(crate) fn wave_goes(&mut self, spawner: Spawner) {
        self.st.spawner = Some(spawner);
    }

    /// The wave's own rules and state
    pub(crate) fn spawner(&self) -> Option<&Spawner> {
        self.st.spawner.as_ref()
    }

    /// The salvo of a Stinger that came out in the run, on the tower it goes to, among the look's
    pub(crate) fn salvo_comes(&mut self, brain: &Brain, scene: &mut Scene, key: (u16, u16)) {
        let Some(b) = self.st.bosses_at.iter().find(|b| b.key == key) else {
            return;
        };
        let Law::Stinger { wait, k, to } = b.law else {
            return;
        };
        if wait == 0 || scene.look.salvos.iter().any(|s| s.came == Some(b.came)) {
            return;
        }
        let ground = |p: [f32; 3]| brain.boss_ground(p);
        let mut coming = Coming::new(key.0, b.pos, (wait, k), to, beam::POTS, &ground);
        coming.search_in += self.st.t;
        coming.came = Some(b.came);
        let Some(salvo) = coming.salvo(scene.look.horizon) else {
            return;
        };
        let salvos = Arc::make_mut(&mut scene.look.salvos);
        let slot = if salvos.len() < beam::SALVOS {
            salvos.push(salvo);
            salvos.len() - 1
        } else {
            let over = |s: &beam::Salvo| {
                s.at(self.st.t + 1)
                    .is_none_or(|(_, age)| age > beam::SHOT_OVER)
            };
            let Some(i) =
                (0..salvos.len()).find(|&i| self.st.salvos_gone[i].is_some() || over(&salvos[i]))
            else {
                return;
            };
            salvos[i] = salvo;
            i
        };
        self.st.salvos_gone[slot] = None;
        if let Some(beams) = &mut self.st.beams {
            beams.anew(slot);
        }
    }

    /// Other newcomers from here on than the world's own ([`crate::spawner::Spawner::reseed`])
    pub(crate) fn reseed(&mut self, seed: u32) {
        if let Some(sp) = &mut self.st.spawner {
            sp.reseed(seed);
        }
    }

    /// Fewer come in this run than at its row's hazard ([`crate::spawner::Spawner::thin`])
    pub(crate) fn thin(&mut self, by: f32, keep: impl FnMut() -> bool) {
        if let Some(sp) = &mut self.st.spawner {
            sp.thin(by, keep);
        }
    }

    /// The feet off where the run has them by so much on the ground, where they could stand there from here
    pub(crate) fn shove(&mut self, brain: &Brain, [x, z]: [f32; 2]) {
        let q = self.st.q;
        if self.st.in_air || self.st.step_over.is_some() || self.wall_normal().is_some() {
            return;
        }
        let (d, len) = (crate::geom::unit2([x, z]), x.hypot(z));
        let to = [q[0] + x, q[1], q[2] + z];
        if let Some(y) = brain.ground_for(to, self.st.squid)
            && (y - q[1]).abs() <= crate::nav::STEP
            && brain.step_free(q, d, len, false)
        {
            self.st.q = [to[0], y, to[2]];
            self.st.feet_last = self.st.q;
        }
    }

    /// The foes that come after the feet off their forecast by `by` of each, units on the ground:
    /// one whose next place is no ground of its level stays
    pub(crate) fn drift(&mut self, brain: &Brain, mut by: impl FnMut(u16) -> [f32; 2]) {
        let drifts =
            |c: &&mut crate::rollout::Comer| c.hp > 0.0 && c.kind != crate::world::KIND_EEL;
        for c in self.st.comers.iter_mut().filter(drifts) {
            let [x, z] = by(c.record);
            let to = [c.pos[0] + x, c.pos[1], c.pos[2] + z];
            let level = brain.nav.as_ref().is_none_or(|n| {
                n.grid
                    .ground(to[0], to[1] + 0.5, to[2])
                    .is_some_and(|y| (y - to[1]).abs() < 0.6)
            });
            if level {
                c.pos = to;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::danger::Forecast;
    use crate::nav::Nav;
    use crate::terrain::Grid;
    use crate::world::Tracker;
    use crate::world::testing::{player, row, salmonid};

    /// The last shot lands, then the gun leaves the boss before its attack would land.
    fn kill_and_leave(brain: &Brain, scene: &Scene, m: &mut Mind) {
        use crate::brain::{GunClass, Shot};
        let seen = m.row(brain, scene, scene.look.w);
        let foe = &seen.foes[0];
        let shot = Shot::at(GunClass::Window, foe, foe.pos, 1.0);
        m.take_up_shots(brain.boss_as_shot(&shot, &seen).unwrap());
        m.st.boss_left = 0.0;
        brain.boss_shot_lands(&scene.look, &mut m.st);
        m.st.take_up(None);
        assert!(m.boss_dead(foe.key()));
    }

    #[test]
    fn a_kill_stops_both_a_rows_attack_and_one_begun_in_the_run() {
        use crate::bosslaw::{FLIP_DIVE, LID_CHARGE};
        use crate::world::{KIND_FLIPPER, KIND_LID};
        let brain = Brain::new(Some(Nav::new(Grid::flat(96, 96, 15.5), 9.0)));
        let q = [10.0, 15.5, 10.0];
        for (kind, state) in [(KIND_FLIPPER, FLIP_DIVE), (KIND_LID, LID_CHARGE)] {
            for from_row in [true, false] {
                let mut s = salmonid(kind, q, 100);
                s.behaviour_state = state;
                s.aim = q;
                let foes = if from_row { vec![s] } else { vec![] };
                let w = Tracker::default().see(&row(1, player(q), foes)).unwrap();
                let fc = Forecast::new(&w);
                let mut scene = Scene::new(&brain, &w, &fc, &[], 600);
                scene.job();
                let mut m = Mind::now(&brain, &scene);
                if from_row {
                    m.st.t = 1;
                    assert!(!m.to_land(&scene).is_empty());
                } else {
                    m.bring_out(&brain, &scene, kind, q);
                    if kind == KIND_LID {
                        // Start the in-run attack after the initial trip to the basket.
                        let lid = &mut m.st.bosses_at[0];
                        lid.pos[1] += 9.;
                        lid.law =
                            Law::Lid(crate::bosslaw::Lid::of_row(crate::bosslaw::LID_STANDBY, 0.));
                    }
                }
                let mut alive = m.st.clone();
                kill_and_leave(&brain, &scene, &mut m);
                assert!(m.to_land(&scene).is_empty());
                for st in [&mut alive, &mut m.st] {
                    st.t = 600;
                    brain.what_lands(&scene.look, st, 599);
                }
                assert!(alive.lost > 0.0, "{kind} from row {from_row}");
                assert_eq!(m.st.lost, 0.0, "{kind} from row {from_row}");
            }
        }
    }
}
