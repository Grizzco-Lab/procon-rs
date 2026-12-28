//! The bosses a run may shoot at, those that came out in it among them. They are the run's own;
//! only a run that is played on hands them back.

use super::{BossShots, Brain, Forecast, Free, Key, Mind, Scene};
use crate::bosslaw::Law;
use crate::goals::{self, Goal};
use crate::rollout::{SPAWNED_EEL, eel_pose};
use crate::world::{KIND_EEL, KIND_PILLAR};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct Arrival {
    pub key: Key,
    pub came: i32,
    pub goal: Arc<Goal>,
    state: u8,
}

impl Mind {
    pub(crate) fn shot_of(&self, key: Key) -> Option<BossShots> {
        self.st.boss_of(key).map(|s| s.0)
    }

    /// Read only on a birth, a change of window or when a Fish Stick comes in reach.
    /// Between these events the law moves the shot with the actor.
    pub(crate) fn notice(&mut self, brain: &Brain, scene: &Scene) {
        if self.st.boss_log.is_empty() {
            return;
        }
        let mut needed = Vec::new();
        let t = self.st.t;
        for b in &self.st.bosses_at {
            if b.came == 0
                || b.receivers().is_none()
                || self.boss_dead(b.key)
                || crate::rollout::lives::goalless(b.kind)
            {
                continue;
            }
            let state = match b.law {
                Law::Lid(l) => l.state,
                Law::Flipper(l) => l.state,
                Law::Snatcher(l) => l.state,
                Law::Drizzler(l) => l.state,
                Law::Steelhead(l) => l.state,
                _ if b.kind == KIND_PILLAR => crate::schedule::fish_state((t - b.came) as f32).0,
                _ => 0,
            };
            if let Some(old) = self.arrivals.iter().find(|a| a.key == b.key)
                && old.state == state
            {
                if let Some(s) = self.shot_of(b.key) {
                    if s.until >= t as f32 {
                        continue;
                    }
                } else if b.landing.is_none_or(|(axis, _)| {
                    state < 8 || crate::stands::fish_in_reach(axis, self.st.q).is_none()
                }) {
                    continue;
                }
            }
            needed.push((b.key, b.came, state));
        }
        if let Some(e) = &self.st.eel_new
            && !self.boss_dead(SPAWNED_EEL)
        {
            if let Some(mut shot) = self.shot_of(SPAWNED_EEL) {
                if let Some(driver) = eel_pose(e, &self.st).and_then(|(e, _)| e.driver) {
                    shot.at = driver;
                    self.boss_moved(shot);
                }
            } else if let Some(&(at, _, _)) = self.st.boss_log.iter().find(|b| b.1 == KIND_EEL) {
                needed.push((SPAWNED_EEL, at, 0));
            }
        }
        if needed.is_empty() {
            return;
        }
        let w = self.row(brain, scene, scene.look.w);
        let fc = Forecast::new(&w);
        let mut shots = Vec::new();
        for (key, came, state) in needed {
            let Some(foe) = w.foes.iter().find(|s| s.key() == key && s.alive()) else {
                continue;
            };
            let Some(mut goal) = goals::kill_goal_of(brain, &w, &fc, foe) else {
                continue;
            };
            if let Some(mut shot) = goal.shot.and_then(|s| brain.boss_as_shot(&s, &w)) {
                if key == SPAWNED_EEL {
                    shot = shot.on_trail();
                }
                // No measured weak points in flight. Re-read them at Land.
                if foe.raw.kind != KIND_PILLAR || state >= 8 {
                    shots.push((key, self.job_shot(shot, t)));
                }
            }
            goal.from += t as f32;
            let a = Arrival {
                key,
                came,
                state,
                goal: Arc::new(goal),
            };
            if let Some(old) = self.arrivals.iter_mut().find(|o| o.key == key) {
                *old = a;
            } else {
                self.arrivals.push(a);
            }
        }
        if !shots.is_empty() {
            let free = self.free.get_or_insert_with(|| Free {
                free: true,
                ..Free::default()
            });
            let mut all: Vec<_> = free
                .order
                .iter()
                .filter_map(|&k| self.st.boss_of(k).map(|b| (k, b.0)))
                .collect();
            all.extend_from_slice(&shots);
            self.new_targets(&shots, crate::judge::target_order(brain, &w, &all));
        }
    }
}

#[cfg(test)]
impl Mind {
    /// A boss comes out at a place in the run's first frame
    pub(crate) fn bring_out(&mut self, brain: &Brain, scene: &Scene, kind: u8, pos: [f32; 3]) {
        self.st.t = 1;
        let made = crate::spawner::Coming {
            at: 1,
            kind,
            place: (pos, [0.0, 1.0]),
        };
        crate::rollout::boss_comes(brain, &scene.look, &mut self.st, 1, made);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::testing::{player, row};
    use crate::world::{KIND_STINGER, Tracker};

    #[test]
    fn a_boss_that_comes_out_in_a_run_can_be_shot_at() {
        let brain = Brain::new(None);
        let w = Tracker::default()
            .see(&row(40, player([0., 15.5, 0.]), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let scene = Scene::new(&brain, &w, &fc, &[], 600);
        let mut at = Mind::now(&brain, &scene);
        at.bring_out(&brain, &scene, KIND_STINGER, [6., 15.5, 0.]);
        at.notice(&brain, &scene);
        assert_eq!(at.arrivals.len(), 1);
        assert!(at.bosses_at().iter().any(|b| at.shot_of(b.key).is_some()));
    }
}
