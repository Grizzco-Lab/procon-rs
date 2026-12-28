//! Attacks that push the feet. A push begins on the next move and never shortens the present
//! one.
use super::{Law, Look, Point, State, Step, Xz, facing, unit2};
use crate::world::{KIND_BIG_SHOT, KIND_FLIPPER, KIND_SCRAPPER};

#[derive(Clone, Copy)]
struct Hit {
    way: Xz,
    pace: f32,
}

// Vertical player capsule in the actor's right/up/forward frame.
struct Feet {
    x: f32,
    z: f32,
    low: f32,
    high: f32,
    r: f32,
}

impl Feet {
    fn at(step: &Step, p: Point, f: Xz) -> Self {
        let x = step.from[0] + step.d[0] - p[0];
        let z = step.from[2] + step.d[1] - p[2];
        Self {
            x: x * f[1] - z * f[0],
            z: x * f[0] + z * f[1],
            low: step.low - p[1],
            high: step.high - p[1],
            r: step.radius,
        }
    }

    // Closest axis points. If the flat projection is above/below the
    // player's segment, project its nearest end instead.
    fn capsule(&self, a: Point, b: Point, radius: f32) -> Option<Xz> {
        let [dx, dy, dz] = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let u = (self.x - a[0]) * dx + (self.z - a[2]) * dz;
        let flat = dx * dx + dz * dz;
        let mut t = (u / flat.max(1e-9)).clamp(0., 1.);
        let y = a[1] + t * dy;
        if y < self.low || y > self.high {
            let end = y.clamp(self.low, self.high);
            t = ((u + (end - a[1]) * dy) / (flat + dy * dy).max(1e-9)).clamp(0., 1.);
        }
        let x = self.x - a[0] - dx * t;
        let z = self.z - a[2] - dz * t;
        let y = a[1] + dy * t;
        let gap = y - y.clamp(self.low, self.high);
        (x * x + z * z + gap * gap <= (radius + self.r).powi(2)).then(|| facing(unit2([x, z])))
    }

    fn meets_box(&self, centre: Point, half: Point) -> bool {
        let x = ((self.x - centre[0]).abs() - half[0]).max(0.);
        let z = ((self.z - centre[2]).abs() - half[2]).max(0.);
        let y = ((centre[1] - centre[1].clamp(self.low, self.high)).abs() - half[1]).max(0.);
        x * x + y * y + z * z <= self.r * self.r
    }

    // Keep the waist independent of the plates' per-player stamp.
    fn scrapper(&self, state: u8, ready: bool) -> Option<Hit> {
        if !matches!(state, 0 | 4..=8) {
            return None;
        }
        let down = state == 7;
        let radial = || facing(unit2([self.x, self.z]));
        if ready {
            let (y, z) = if down { (-0.18, 1.26) } else { (0.05, 0.635) };
            let side = self.x.signum();
            let cover = if down {
                [0.19, 1.92, -0.25]
            } else {
                [0.11, 2.53, -0.46]
            };
            let wing = if down {
                [side * 0.89, 0.71, 0.43]
            } else {
                [side * 0.88, 1.43, 0.10]
            };
            let way = if self.capsule([-0.5, y, z], [0.5, y, z], 0.7).is_some()
                || self.meets_box(
                    if down {
                        [0., 0.94, 1.01]
                    } else {
                        [0., 1.42, 0.67]
                    },
                    [0.94, 1.15, 0.24],
                )
                || self.meets_box(wing, [0.1, 1., 0.4])
                || self.meets_box(cover, [0.8, 0.1, 1.1])
            {
                Some([0., 1.])
            } else if self.meets_box(
                if down {
                    [side * 1.4, 0.8, 0.4]
                } else {
                    [side * 0.94, 1.35, -0.14]
                },
                [0.1, 1.2, 0.9],
            ) {
                Some([side * 0.5, 0.8660254])
            } else if self
                .capsule([side * 1.5, 0., -0.75], [side * 1.5, 2., -0.75], 0.7)
                .is_some()
            {
                Some(radial())
            } else {
                None
            };
            if let Some(way) = way {
                return Some(Hit { way, pace: 0.15 });
            }
        }
        self.capsule(
            [0., 0.78, -0.61],
            if down {
                [0., 1.2, 0.05]
            } else {
                [0., 1.58, -0.31]
            },
            0.8,
        )
        .map(|_| Hit {
            way: radial(),
            pace: 1. / 12.,
        })
    }

    fn flipper(&self, state: u8, age: i32) -> Option<Hit> {
        let (a, b) = match state {
            4 => {
                let y = (age as f32 * 0.18 - 1.52).min(0.6);
                ([0.28, y - 2.8, -1.16], [0.12, y, 0.30])
            }
            5 => ([0., 0.67, -0.98], [0., 0.79, 2.18]),
            6 => ([0., 2.59, -0.38], [0., 1.09, 2.41]),
            7 | 8 => ([0., 3.25, 0.17], [0., 0.15, -0.44]),
            9 if age < 24 => ([0., 3.4, 0.24], [0., 0.35, -0.56]),
            9 if (24..53).contains(&age) => ([0., 6.6, 0.], [0., 3.6, 1.]),
            9 if (53..=223).contains(&age) => {
                let phase = (age - 65).max(0) % 53;
                let lift = (1. - (phase as f32 - 18.).abs() / 17.).max(0.);
                (
                    [0., 0.89 + 2.1 * lift, -1.03],
                    [0., 0.43 + 1.65 * lift, 2.10],
                )
            }
            9 if (224..250).contains(&age) => ([0., 6.7, 1.1], [0., 9.8, 0.45]),
            9 if (250..260).contains(&age) => {
                let y = 4.75 - (age - 250) as f32 * 0.95;
                ([0., y, 0.], [0., y - 3., -0.4])
            }
            _ => return None,
        };
        self.capsule(a, b, 1.4).map(|way| Hit { way, pace: 0.065 })
    }

    fn big_shot(&self, state: u8, age: i32) -> Option<Hit> {
        let y = match state {
            4 if age >= 45 => 2.04,
            5 | 7 => 1.94,
            6 => 1.8,
            8 if age < 60 => 1.94 - (age as f32 - 7.).max(0.) * 0.10,
            _ => return None,
        };
        self.capsule([0., y, 0.20], [0., y + 0.94, 0.14], 2.)
            .map(|_| Hit {
                way: facing(unit2([self.x, self.z])),
                pace: 1. / 12.,
            })
    }
}

pub(super) fn apply(step: &mut Step, look: &Look, st: &mut State) {
    // A shove does not take the place of a stronger knock, nor begin again every frame inside a body
    // the feet can go through.
    if st.knock.is_some() && (st.knock_pace <= 0. || st.knock_pace >= 0.15) {
        return;
    }
    let mut best = None;
    let mut visit = |kind, key: (u16, u16), mut p: Point, mut f: Xz, law: Law| {
        if !matches!(kind, KIND_SCRAPPER | KIND_FLIPPER | KIND_BIG_SHOT) {
            return;
        }
        // The only actor whose walk can have departed its BossAt is the 0.125/frame ram. Reject
        // even that case before searching comers.
        if kind == KIND_SCRAPPER && !step.near(p, 4.5 + 0.16 * st.t as f32) {
            return;
        }
        let mut ready = true;
        if kind == KIND_SCRAPPER
            && let Some(c) = st
                .comers
                .iter()
                .find(|c| c.kind == kind && c.record == key.0)
        {
            p = c.pos;
            f = c.fwd;
            ready = c.ram_after == 0 || st.t > c.ram_after;
        }
        if !step.near(p, 4.5) || (step.y - p[1]).abs() > 12. {
            return;
        }
        if st.boss_of(key).is_some_and(|(_, _, dead)| dead.is_some())
            || st.parts_of(key).is_some_and(|a| !a.living())
        {
            return;
        }
        let (state, age) = match law {
            Law::Flipper(b) => (b.state, (b.age + step.dt) as i32),
            _ => {
                let Some(row) = look.w.foes.iter().find(|s| s.key() == key) else {
                    return;
                };
                (row.raw.behaviour_state, row.raw.state_time as i32 + st.t)
            }
        };
        let f = facing(f);
        let feet = Feet::at(step, p, f);
        let hit = match kind {
            KIND_SCRAPPER => feet.scrapper(state, ready),
            KIND_FLIPPER => feet.flipper(state, age),
            KIND_BIG_SHOT => feet.big_shot(state, age),
            _ => None,
        };
        if let Some(mut h) = hit
            && best.is_none_or(|old: Hit| h.pace > old.pace)
        {
            let [x, z] = h.way;
            h.way = [x * f[1] + z * f[0], z * f[1] - x * f[0]];
            best = Some(h);
        }
    };
    for a in &st.bosses_at {
        if a.came <= st.t {
            visit(a.kind, a.key, a.pos, a.fwd, a.law);
        }
    }
    for &i in &look.stationary {
        let s = &look.w.foes[i];
        if matches!(s.raw.kind, KIND_SCRAPPER | KIND_FLIPPER | KIND_BIG_SHOT)
            && (s.raw.kind == KIND_SCRAPPER || step.near(s.pos, 4.5))
        {
            visit(
                s.raw.kind,
                s.key(),
                s.pos,
                unit2([s.raw.forward[0], s.raw.forward[2]]),
                Law::Held,
            );
        }
    }
    // Approximate missing sender latches by the Scrapper's 10-frame
    // repeat window, measured in remaining knock. Do not stamp damage.
    if let Some(Hit { way, pace }) = best
        && (st.knock.is_none() || st.knock_pace < pace * super::super::EEL_KNOCK_DECAY.powi(10))
    {
        st.knock = Some((way, 0.));
        st.knock_pace = pace;
        st.over = None;
        st.step_over = None;
        st.knock_begins(way, pace, 1.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kid(x: f32, z: f32) -> Feet {
        Feet {
            x,
            z,
            low: 0.39,
            high: 1.11,
            r: 0.39,
        }
    }

    #[test]
    fn ram_stamp_spares_the_nose_but_not_the_waist() {
        let front = kid(0., 1.55);
        let h = front.scrapper(4, true).unwrap();
        assert_eq!((h.way, h.pace), ([0., 1.], 0.15));
        assert!(front.scrapper(4, false).is_none());
        assert!(kid(0., -1.5).scrapper(6, false).unwrap().way[1] < 0.);
        assert!(kid(0., 1.95).scrapper(7, true).is_some());
        assert!(kid(0., 1.95).scrapper(4, true).is_none());
    }

    #[test]
    fn flipper_rotates_then_bounces_clear() {
        let feet = kid(0.5, 2.9);
        assert!(feet.flipper(0, 0).is_none());
        assert!(feet.flipper(7, 8).is_none());
        assert!(feet.flipper(9, 35).is_none());
        assert!(feet.flipper(9, 65).unwrap().way[1] > 0.);
        assert!(feet.flipper(9, 265).is_none());
    }

    #[test]
    fn big_shot_sends_only_while_the_weak_point_is_live_and_in_reach() {
        let feet = kid(2., 0.);
        assert!(feet.big_shot(4, 44).is_none());
        assert!(feet.big_shot(4, 45).is_some());
        assert!(feet.big_shot(7, 0).is_some());
        assert!(feet.big_shot(8, 60).is_none());
        assert!(kid(2.7, 0.).big_shot(6, 0).is_none());
    }
}
