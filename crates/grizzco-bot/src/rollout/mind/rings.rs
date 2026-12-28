use super::{Brain, Key, Mind, Scene};
use crate::bosslaw::{Flipper, Law};
use crate::{geom, gun, ring};

impl Mind {
    pub(crate) fn ring_aim(
        &self,
        brain: &Brain,
        _scene: &Scene,
        key: Key,
    ) -> Option<([f32; 3], f32)> {
        let st = &self.st;
        if st.ink < super::super::INK_FLOOR || self.boss_dead(key) {
            return None;
        }
        let r = st.paint_run.as_ref()?.rings.iter().find(|r| r.key == key)?;
        let a = st.aim_ahead.aim();
        let feet = crate::brain::ring_feet(st.q, st.vel_was);
        ring::aim::choose(
            brain.nav.as_ref(),
            feet,
            [a[0], a[2]],
            st.aim_ahead.aim_pitch(),
            &r.cells.points,
            r.cells.patches(),
            r.ours,
        )
    }

    pub(crate) fn rings(&self) -> impl Iterator<Item = (Key, Flipper)> + '_ {
        self.st.bosses_at.iter().filter_map(|b| {
            let Law::Flipper(f) = b.law else { return None };
            let left = f.left()?;
            let q = self.st.q;
            // Below the cut's floor there is only the strike to save.
            // Keep the ordinary moves if it will miss or cannot be stopped.
            if self
                .st
                .parts_of(b.key)
                .is_some_and(|p| ring::damage(p.hp[0]) == 0)
                && (geom::flat(q, f.aim) > crate::danger::FLIPPER_STRIKE || !self.time_for_ring(f))
            {
                return None;
            }
            let reach = gun::ground_reach(q[1] + gun::MUZZLE_UP - f.aim[1]);
            (left > 0.
                && geom::flat(q, f.aim) <= reach + crate::danger::FLIPPER_RING
                && !self.boss_dead(b.key))
            .then_some((b.key, f))
        })
    }

    /// Until the hoop comes down the same way with Meet will do.
    /// Don't spend a slice on a ring the next burst cannot finish.
    pub(crate) fn ring_in(&self, key: Key, till: i32) -> bool {
        self.st.bosses_at.iter().any(|b| {
            b.key == key
                && matches!(b.law, Law::Flipper(f)
                    if f.left().is_some_and(|left| left < 208. + (till - self.st.t) as f32)
                        && self.time_for_ring(f))
        })
    }

    fn time_for_ring(&self, f: Flipper) -> bool {
        let gap = (crate::tactics::RING_DONE - f.share).max(0.);
        let shots = (gap / 0.05).ceil().max(1.);
        let soonest = (gun::shot_frames() - self.st.shots_due).max(1.);
        let to = (geom::flat(self.st.q, f.aim) - crate::danger::FLIPPER_RING).max(0.);
        let flight = gun::flight_frames(to).ceil().max(2.);
        f.left().unwrap_or(0.) >= soonest + flight + (shots - 1.) * gun::shot_frames()
    }

    /// A fraction of the damage this landing could still do. A shot costs
    /// a burst interval and needs time to arrive. No credit for a lost race.
    pub(crate) fn ring_credit(&self, key: Key) -> f32 {
        let Some(b) = self.st.bosses_at.iter().find(|b| b.key == key) else {
            return 0.;
        };
        let Law::Flipper(f) = b.law else { return 0. };
        if !f.down() || (!f.captured && f.share <= 0.) {
            return 0.;
        }
        let hp = self.st.parts_of(key).map_or(0, |p| p.hp[0]);
        let amount = ring::damage(hp);
        if amount <= 0 {
            return 0.;
        }
        let done = crate::tactics::RING_DONE;
        let fill = if f.captured {
            1.
        } else {
            if !self.time_for_ring(f) || !self.rings().any(|(k, _)| k == key) {
                return 0.;
            }
            (f.share / done).min(1.)
        };
        fill * amount as f32 / hp as f32
    }
}
