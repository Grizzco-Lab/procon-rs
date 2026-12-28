//! A climb is one action, though a run may end in the middle of it: how far it got is kept with
//! the run.

use super::{Aim, Brain, Leg, Mind, Scene, Walk, move_of};
use crate::geom::{flat, toward};
use crate::rollout::{self, Pace};
use crate::wall_ink::{Climb, Strip};
use crate::walls::{self, Up};

/// How far from a face's line the feet are that have let go of it
const BESIDE: f32 = 0.3;

#[derive(Clone)]
pub(super) struct Wall {
    up: Up,
    paint: i32,
    swept: i32,
    climb: Option<(Climb, i32)>,
    best: f32,
    moved: i32,
    done: bool,
}

impl Mind {
    pub(crate) fn wall_done(&self, up: &Up) -> Option<bool> {
        self.wall.as_ref().filter(|w| w.up == *up).map(|w| w.done)
    }

    pub(super) fn wall_normal(&self) -> Option<[f32; 3]> {
        let w = self.wall.as_ref()?;
        if w.done || w.climb.is_none() || self.st.in_air {
            return None;
        }
        let d = toward(w.up.top, w.up.base);
        Some([d[0], 0., d[1]])
    }

    pub(crate) fn swept(&self) -> Option<Up> {
        let w = self.wall.as_ref()?;
        (w.paint > 0 && w.swept >= w.paint).then_some(w.up)
    }

    pub(super) fn begin_wall(&mut self, up: Up, strip: Strip) {
        if self.wall_done(&up) != Some(false) {
            self.wall = Some(Wall {
                up,
                paint: strip.paint(),
                swept: 0,
                climb: None,
                best: f32::MAX,
                moved: self.t(),
                done: !self.st.in_air
                    && up.inside_lip(self.q())
                    && flat(self.q(), up.top) <= 1.2
                    && (self.q()[1] - up.top[1]).abs() <= 0.2,
            });
        }
    }

    /// Feet that leave a face for another part or by a knock are beside it: on its line they stood
    /// in the wall's own cell, and no move got them out of it again
    pub(super) fn off_the_face(&mut self) {
        let Some(w) = self.wall.as_ref().filter(|w| w.climb.is_some()) else {
            return;
        };
        let up = w.up;
        let q = &mut self.st.q;
        if q[1] >= up.top[1] - 0.1 {
            return;
        }
        let out = toward(up.top, up.base);
        let off = (q[0] - up.face[0]) * out[0] + (q[2] - up.face[2]) * out[1];
        if off < BESIDE {
            q[0] += out[0] * (BESIDE - off);
            q[2] += out[1] * (BESIDE - off);
        }
    }

    /// Account for hits between wall attempts too. Ordinary ground runs
    /// still use the judge's existing HP model.
    pub(crate) fn note_hurt(&mut self) {
        if self.st.lost > self.loss_before {
            self.loss_before = self.st.lost;
        }
    }

    /// The normal feet run to the strip. In particular, there is no
    /// interpolation from behind a Cohock to the other side of it.
    pub(super) fn wall_step(&mut self, b: &Brain, scene: &Scene, step: i32) {
        let mut w = self.wall.take().expect("wall begun");
        let up = w.up;
        for _ in 0..step {
            if w.done || self.st.dead_at.is_some() {
                break;
            }
            let p = self.q();
            let painting = w.swept < w.paint;
            let far = flat(p, up.face);
            if w.climb.is_none()
                && !painting
                && self.st.step_over.is_none()
                && far <= walls::INK_JUMP_NEAR
                && far <= walls::ink_jump_near(!self.st.in_air && self.on_enemy_ink(b, scene))
                && !walls::beside_lane(&up, p)
                && p[1] >= up.base[1] - 0.6
                && self.st.knock.is_none()
            {
                let mut c = Climb::new(up, p, !self.st.in_air && p[1] < up.base[1] + 0.3);
                let end = c.at(c.frames());
                if let Some(nav) = &b.nav
                    && !nav
                        .grid
                        .ground_of_squid(end[0], end[1] + 0.3, end[2])
                        .is_some_and(|y| (y - end[1]).abs() < 0.3)
                {
                    // A narrow top may support only the first cell.
                    c.short_landing();
                }
                w.climb = Some((c, self.t()));
            }
            if let Some((c, start)) = w.climb {
                let age = self.t() + 1 - start;
                w.done = self.on_face(b, scene, c, age);
            } else {
                let goal = if painting {
                    walls::paint_stand(&up, p)
                } else {
                    up.face
                };
                let sweeping = painting && flat(p, goal) <= walls::STAND_IN;
                let v = [
                    self.st.vel_was[0] + self.st.vel_off[0],
                    self.st.vel_was[1] + self.st.vel_off[1],
                ];
                let leg = Leg {
                    walk: if sweeping {
                        Walk::Stand
                    } else if painting {
                        Walk::Along(toward(p, goal))
                    } else {
                        Walk::Along(walls::to_lane(&up, p, v))
                    },
                    swim: !painting,
                    aim: Aim::Chain,
                    refill: false,
                    paint_ahead: false,
                };
                b.advance(&scene.look, &mut self.st, &move_of(&leg), 1, 1, false);
                if sweeping {
                    // Pay only the shots needed above the continuous strip.
                    let firing = w.swept - walls::PAINT_AIM as i32;
                    if firing >= 0
                        && firing % (crate::gun::shot_frames().round() as i32).max(1) == 0
                    {
                        if self.st.ink < crate::gun::shot_ink() {
                            w.done = true;
                            break;
                        }
                        self.spend(crate::gun::shot_ink());
                        self.st.spent_ago = 0.;
                        self.st.shot_ago = 0.;
                    }
                    w.swept += 1;
                    w.best = f32::MAX;
                    w.moved = self.t();
                } else if flat(p, goal) + 0.05 < w.best {
                    w.best = flat(p, goal);
                    w.moved = self.t();
                } else if self.t() - w.moved >= walls::WALL_STALL as i32 {
                    w.done = true;
                }
            }
            self.note_hurt();
            w.done |= self.st.knock.is_some();
        }
        let left = w.done && (self.st.knock.is_some() || self.st.in_air);
        self.wall = Some(w);
        if left {
            self.off_the_face();
        }
    }

    /// Our ink on the face, no firing. Run the same contacts, locks,
    /// moving bosses, projectiles and spawner as on a normal step. A knock
    /// breaks contact immediately and the next movement starts in the fall.
    fn on_face(&mut self, b: &Brain, scene: &Scene, climb: Climb, age: i32) -> bool {
        let st = &mut self.st;
        let (before, hp) = (st.q, st.hp);
        let look = &scene.look;
        st.t += 1;
        st.q = climb.at(age);
        let landed = age >= climb.frames();
        st.in_air = !landed && (age > climb.lip() || climb.jumping(age));
        // Over the lip too, as long as they rise
        st.on_face = (!landed && st.q[1] > before[1]).then(|| climb.out());
        st.pace = if st.in_air { Pace::Air } else { Pace::Swim };
        st.squid = true;
        st.squid_first.get_or_insert(true);
        st.jump_to = None;
        st.air = None;
        st.fall = if st.in_air { before[1] - st.q[1] } else { 0.0 };
        st.landing = 0.;
        st.enemy_run = 0.;
        st.on = None;
        st.shots_due = -rollout::gun_up();
        st.aim_t = st.t as f32;
        st.shot_ago += 1.;
        st.spent_ago += 1.;
        if st.t as f32 > st.ink_locked && (st.spent_ago > rollout::TANK_LOCK) {
            st.ink = (st.ink + rollout::TANK_FILLS).min(1.);
        }
        let expected = st.q;
        b.stopped_by_bodies(look, st, before, 1., true);
        let blocked = flat(expected, st.q) > 0.025;
        if blocked {
            st.q[1] = before[1];
        }
        st.vel_was = [st.q[0] - before[0], st.q[2] - before[2]];
        st.vel_off = [0.; 2];
        st.speed = st.vel_was[0].hypot(st.vel_was[1]);
        if st.in_flight_n > 0 {
            b.boss_shots_land(look, st);
        }
        b.own_steps(look, st, 1);
        b.comers_come(look, st, 1.);
        b.what_lands(look, st, 1);
        if st.hp <= 0. {
            st.dead_at = Some(st.t);
        } else {
            // The same wait on the wall and on the floor
            st.recover(crate::paint::Owner::Ours, 1, st.hp < hp);
        }
        if blocked || st.knock.is_some() {
            st.in_air = true;
            st.fall = 0.;
            return true;
        }
        landed
    }
}
