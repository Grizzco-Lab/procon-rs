//! A painted ring counts the run's own ink, shots fired for other reasons among it.

#[cfg(test)]
mod tests;
use super::{Brain, Look, State, gun, run_paint::RunPaint};
use crate::bosslaw::{Flipper, Law};
use crate::goals::Key;
use crate::ring::{Cells, damage};
use crate::tactics::RING_DONE;
use alloc::sync::Arc;

impl Brain {
    fn hoop_cells(&self, look: &Look, aim: [f32; 3]) -> Arc<Cells> {
        let make = || Arc::new(Cells::new(self.nav.as_ref(), aim));
        let (at, cells) = look.hoop.get_or_init(|| (aim, make()));
        if *at == aim { cells.clone() } else { make() }
    }

    /// The row's selected query includes both channels. Once it has
    /// crossed, a newer footprint on the map cannot undo the event.
    pub(super) fn rings_at_start(&self, look: &Look, st: &mut State) {
        for i in 0..st.bosses_at.len() {
            let b = &st.bosses_at[i];
            let Law::Flipper(mut f) = b.law else { continue };
            if f.left().is_none() || !f.down() {
                continue;
            }
            let key = b.key;
            let cells = self.hoop_cells(look, f.aim);
            // Words from before the hoop hit the ground are covered by it.
            let landed = look
                .w
                .f
                .saturating_sub((208. - f.left().unwrap()).max(0.) as u64);
            let ours = cells.mask(|q| {
                let at = self
                    .paint
                    .run
                    .as_ref()
                    .and_then(|p| p.owner(q, look.w.f as i64).map(|(_, at)| at as u64))
                    .or_else(|| self.paint.word_f(q[0], q[2]));
                at.is_none_or(|at| at >= landed)
                    && self.run_owner(look, st, q) == super::Owner::Ours
            });
            f.share = cells.fraction(ours);
            if let Some(s) = look.w.foes.iter().find(|s| s.key() == key)
                && s.raw.progress.is_finite()
            {
                f.share = s.raw.progress;
            }
            let Some(p) = &mut st.paint_run else { continue };
            if f.samples() && f.share > RING_DONE {
                f.captured = true;
            } else {
                p.watch(key, f.aim, cells, ours);
            }
            st.bosses_at[i].law = Law::Flipper(f);
        }
    }

    /// The hoop inks the ground on arrival. On capture the game paints
    /// back immediately. The HP is due on landing, not on that repaint.
    pub(super) fn sample_ring(
        &self,
        look: &Look,
        paint: &mut RunPaint,
        key: Key,
        f: &mut Flipper,
        t: i32,
    ) {
        let next = Flipper {
            age: f.age + 1.,
            ..*f
        };
        if f.captured || !next.down() || !super::finite(f.aim) {
            return;
        }
        let index = paint.rings.iter().position(|r| r.key == key);
        let Some(i) = index else {
            paint.hoop(t, f.aim, super::Owner::Enemy);
            paint.watch(key, f.aim, self.hoop_cells(look, f.aim), 0);
            return;
        };
        let r = &mut paint.rings[i];
        f.share = r.sample(paint.start + i64::from(t));
        if next.samples() && f.share > RING_DONE {
            f.captured = true;
            paint.rings.swap_remove(i);
            paint.hoop(t, f.aim, super::Owner::Ours);
        }
    }
}

impl State {
    /// The single Main holder backs the gun's current as well as its put-aside kills.
    pub(super) fn down(&mut self, key: Key) {
        let Some(p) = self.parts.iter_mut().find(|p| p.key == key) else {
            return;
        };
        p.hp[0] -= damage(p.hp[0]);
        let left = p.hp[0] as f32 * gun::shot_frames() / gun::shot_damage();
        if self.boss.is_some_and(|b| b.key == key) {
            self.boss_left = left;
        } else if let Some(h) = self.held.iter_mut().find(|h| h.boss.key == key) {
            h.left = left;
        }
    }
}

impl State {
    pub(super) fn ring_camera(&mut self, point: [f32; 3], pitch: f32, frames: i32) {
        let feet = crate::brain::ring_feet(self.q, self.vel_was);
        for _ in 0..frames {
            let a = self.aim_ahead.aim();
            let m = gun::muzzle(feet, [a[0], a[2]]);
            let bearing = self
                .aim_ahead
                .bearing_to([point[0] - m[0], point[2] - m[2]]);
            self.aim_ahead
                .frame(bearing, crate::control::YAW_CAP, pitch);
        }
        let a = self.aim_ahead.aim();
        self.aim = [a[0], a[2]];
        self.pitch = self.aim_ahead.aim_pitch();
        self.aim_t = self.t as f32;
    }
}

impl Brain {
    pub(super) fn ring_fire(&self, look: &Look, st: &mut State, dt: f32) {
        st.shots_due += dt;
        if st.shots_due < gun::shot_frames() {
            return;
        }
        st.shots_due -= gun::shot_frames();
        let t = st.t as f32;
        st.action
            .idle((t - st.shot_last - gun::shot_frames()).max(0.));
        st.shot_last = t;
        let sim = look.w.f as i32 + st.t;
        let vel = [st.vel_was[0], 0., st.vel_was[1]];
        let flight = st.fire(st.q, vel);
        self.own_fires(look, st, flight, None, t);
        st.flying.push(super::GivenShot {
            flight,
            key: (0, 0, sim),
        });
        st.ink -= gun::shot_ink();
    }
}
