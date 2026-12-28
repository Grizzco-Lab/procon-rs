//! Bodies in the way of the feet. A step into one slides along it, and an overlap left by a body
//! that moved is taken out, on a frame with no stick too. Bodies stand where the run has them,
//! not where the row did.

mod breach;
mod shoves;

use super::{Look, State, bodily, eel_actor, eel_of, slid};
use crate::beam::in_world;
use crate::bosslaw::{self, Law};
use crate::geom::{finite, unit2};
use crate::world::*;

type Point = [f32; 3];
type Xz = [f32; 2];

/// The dead that are still in the way, by their place in the row: a Stinger's base, which stands on
/// a while
pub(super) fn stationary(w: &World) -> Vec<usize> {
    w.foes
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let k = s.raw.kind;
            if !s.alive() {
                return (k == KIND_STINGER && s.raw.behaviour_state != 1).then_some(i);
            }
            None
        })
        .collect()
}

/// A Fish Stick's post, which stands to the wave's end once it is down, its fish dead too. One
/// killed on its way there never lands and goes
#[derive(Clone, Copy, Debug)]
pub(crate) struct Post {
    p: Point,
    f: Xz,
}

impl Post {
    pub(crate) fn standing(s: &Foe, ground: impl FnOnce(Point) -> Option<f32>) -> Option<Self> {
        if s.raw.kind != KIND_PILLAR || !finite(s.pos) {
            return None;
        }
        let p = s.pos;
        match s.raw.behaviour_state {
            8..=10 => (),
            1 if ground(p).is_some_and(|g| (p[1] - g).abs() < 0.6) => (),
            _ => return None,
        }
        Some(Self {
            p,
            f: facing(unit2([s.raw.forward[0], s.raw.forward[2]])),
        })
    }

    pub(crate) fn enters(&self, q: Point, to: Point) -> bool {
        // As for a squid, which leaves a little room to slide
        let mut step = Step::new(q, to, super::bite::Form::new(true), 1.);
        if !step.near(self.p, 2.2) {
            return false;
        }
        let d = step.d;
        step.pillar(self.p, self.f);
        // Feet already in it may always go away from it or along it
        let diff = [step.d[0] - d[0], step.d[1] - d[1]];
        d[0] * diff[0] + d[1] * diff[1] < -1e-6
    }
}

struct Step {
    from: Point,
    d: Xz,
    y: f32,
    low: f32,
    high: f32,
    radius: f32,
    ground_top: f32,
    dt: f32,
}

impl Step {
    fn new(from: Point, to: Point, form: super::bite::Form, dt: f32) -> Self {
        let (r, a, b) = form.others();
        Self {
            from,
            d: [to[0] - from[0], to[2] - from[2]],
            y: to[1],
            low: to[1] + a,
            high: to[1] + b,
            radius: r,
            ground_top: form.ground_top(),
            dt,
        }
    }

    #[inline]
    fn near(&self, p: Point, r: f32) -> bool {
        (p[0] - self.from[0]).abs() <= r + self.d[0].abs()
            && (p[2] - self.from[2]).abs() <= r + self.d[1].abs()
    }

    fn gap(&self, lo: f32, hi: f32) -> f32 {
        (lo - self.high).max(self.low - hi).max(0.)
    }

    fn disc(&mut self, p: Point, r: f32) {
        self.moving_disc(p, r, None);
    }

    fn moving_disc(&mut self, p: Point, r: f32, previous: Option<(Point, f32)>) {
        let f = [self.from[0] - p[0], self.from[2] - p[2]];
        let r2 = r * r;
        if f[0] * f[0] + f[1] * f[1] >= r2 {
            self.d = slid(f, self.d, r, 0.);
            return;
        }
        // A closing umbrella pushes even still feet: they go along with its edge, but out of an
        // overlap they were in already only slowly, 5% of it a frame and 1/60 at most
        let dist = (f[0] * f[0] + f[1] * f[1]).sqrt();
        let n = if dist > 1e-5 {
            f.map(|a| a / dist)
        } else {
            [1., 0.]
        };
        let old = previous.map_or(r - dist, |(q, width)| {
            let dx = self.from[0] - q[0];
            let dz = self.from[2] - q[2];
            (width - (dx * dx + dz * dz).sqrt()).max(0.)
        });
        let correction = (old * 0.05).min(1. / 60.) * self.dt;
        let push = (r - dist - (old - correction).max(0.)).max(0.);
        let into = self.d[0] * n[0] + self.d[1] * n[1];
        if into < push {
            self.d[0] += n[0] * (push - into);
            self.d[1] += n[1] * (push - into);
        }
    }

    fn capsule(&mut self, p: Point, length: f32, radius: f32) {
        let r = radius + self.radius;
        let g = self.gap(p[1], p[1] + length);
        if g < r && self.near(p, r) {
            self.disc(p, (r * r - g * g).sqrt());
        }
    }

    fn sphere(&mut self, p: Point, radius: f32) {
        self.capsule(p, 0., radius);
    }

    fn lid(&mut self, p: Point, state: u8) {
        if !matches!(state, 0 | 4..=10) {
            return;
        }
        // Its hull narrows toward its top: a disc low down, a cone over it
        let root = p[1] + 0.595;
        let g = self.gap(root + 0.25, root + 1.2);
        let r = self.radius;
        let mut reach = if g < r {
            1. + (r * r - g * g).sqrt()
        } else {
            0.
        };
        if self.low > root + 1.2 {
            let t = (self.low - root - 1.2 - r * 0.92848).clamp(0., 0.4);
            let h = self.low - root - 1.2 - t;
            if h < r {
                reach = reach.max(1. - 2.5 * t + (r * r - h * h).sqrt());
            }
        }
        if reach > 0. {
            self.disc(p, reach);
        }
    }

    fn drizzler(&mut self, p: Point, fwd: Xz, state: u8, age: i32) {
        if !matches!(state, 0 | 4..=7) {
            return;
        }
        let (shield, inside) = rain_pose(state, age);
        let (old, was) = rain_pose(state, (age - self.dt as i32).max(0));
        let width = |s: &Self, h: f32, r: f32| {
            let g = s.gap(h, h);
            ((r + s.radius).powi(2) - g * g).max(0.).sqrt()
        };
        let mut follow = |q, prev: Option<Point>, r| {
            let now = in_world(p, fwd, q);
            let reach = width(self, now[1], r);
            if reach > 0. {
                let before = prev.map(|x| in_world(p, fwd, x));
                self.moving_disc(now, reach, before.map(|x| (x, width(self, x[1], r))));
            }
        };
        follow(shield, Some(old), 1.5);
        if let Some(w) = inside {
            follow(w, was, 1.8);
        }
        if state == 6 {
            self.sphere(
                in_world(p, fwd, [0., if age < 28 { 1.8 } else { 2.7 }, 0.3]),
                1.2,
            );
        }
    }
}

/// Where a Drizzler's umbrella is, and the soft inside it bares while it is open: over its middle,
/// up as it opens and down as it closes, in a few round numbers
fn rain_pose(state: u8, age: i32) -> (Point, Option<Point>) {
    let t = age as f32;
    match state {
        // The jump: folded, then up over the top of it
        4 => (
            [0., along(&[(20., 0.), (28., 2.5)], t), 0.3],
            (age >= 1).then_some([0., if age < 25 { 0.2 } else { 0.8 }, 0.]),
        ),
        // The landing closes it
        5 => (
            [0., along(&[(0., 2.5), (6., 1.5), (20., 0.3)], t), 0.3],
            (age <= 5).then_some([0., 0.8 - 0.1 * t.max(0.), 0.]),
        ),
        // The shot: open within some 7 frames, leaning back before it lets go, and shut in 10
        7 if (1..=200).contains(&age) => {
            let lean = along(&[(140., 0.), (150., -0.9), (178., -0.9), (188., 0.)], t);
            let up = along(
                &[
                    (0., 0.3),
                    (7., 2.5),
                    (15., 2.5),
                    (20., 1.9),
                    (184., 1.9),
                    (193., 0.3),
                ],
                t,
            );
            let inside = along(&[(0., 0.2), (5., 2.4), (181., 2.4), (190., 0.2)], t);
            ([0., up, lean], Some([0., inside, lean]))
        }
        _ => ([0., 0.3, 0.3], None),
    }
}

/// The value at `t` on the straight lines through `keys`, held before the first and past the last
fn along(keys: &[(f32, f32)], t: f32) -> f32 {
    let i = keys.partition_point(|k| k.0 <= t);
    if i == 0 {
        return keys[0].1;
    }
    let (a, from) = keys[i - 1];
    keys.get(i)
        .map_or(from, |(b, to)| from + (to - from) * (t - a) / (b - a))
}

fn facing(f: Xz) -> Xz {
    if f == [0., 0.] { [0., 1.] } else { f }
}

impl Step {
    /// A box turned to its facing, rounded at the corners by the player.
    /// Sweep the entry face or its adjacent corner. For a moving face that
    /// has overtaken us, push to the closest boundary.
    fn rect(&mut self, p: Point, f: Xz, half: Xz, r: f32) {
        let local = |x: f32, z: f32| [x * f[1] - z * f[0], x * f[0] + z * f[1]];
        let a = local(self.from[0] - p[0], self.from[2] - p[2]);
        let mut v = local(self.d[0], self.d[1]);
        let gap = [a[0].abs() - half[0], a[1].abs() - half[1]];
        let mut enter = 0.;
        let mut side = usize::from(gap[1] > gap[0]);
        for i in 0..2 {
            if gap[i] >= r {
                let inward = -v[i] * a[i].signum();
                if inward <= gap[i] - r {
                    return;
                }
                let t = (gap[i] - r) / inward;
                if t > enter {
                    enter = t;
                    side = i;
                }
            }
        }
        let j = 1 - side;
        let cross = a[j] + enter * v[j];
        if cross.abs() > half[j] {
            // It comes in at a corner
            let corner = [a[0].signum() * half[0], a[1].signum() * half[1]];
            self.disc(in_world(p, f, [corner[0], 0., corner[1]]), r);
        } else {
            let n = a[side].signum();
            let limit = r - gap[side];
            let limit = if limit > 0. {
                (0.05 * limit).min(1. / 60.) * self.dt
            } else {
                limit
            };
            if v[side] * n >= limit {
                return;
            }
            v[side] = n * limit;
            self.d = [v[0] * f[1] + v[1] * f[0], v[1] * f[1] - v[0] * f[0]];
        }
    }

    fn head(&mut self, at: Point, f: Xz) {
        if !self.near(at, 3.) {
            return;
        }
        let g = self.gap(at[1], at[1] + 2. * crate::danger::EEL_HEAD_HALF[1]);
        if g < self.radius {
            self.rect(
                in_world(at, f, [0., 0., 1.]),
                f,
                [1., 1.],
                (self.radius * self.radius - g * g).sqrt(),
            );
        }
    }

    // The post, narrower toward its top, over which the feet walk freely
    fn pillar(&mut self, p: Point, f: Xz) {
        use crate::fishlaw::{POST_FOOT, POST_FROM, POST_TALL, POST_TOP};
        let y = self.y - p[1];
        if !(-1.9..POST_TALL - 0.02).contains(&y) {
            return;
        }
        let h = (y + self.ground_top).clamp(POST_FROM, POST_TALL);
        let w = POST_FOOT + (POST_TOP - POST_FOOT) * (h - POST_FROM) / (POST_TALL - POST_FROM);
        let g = (y + 0.6 - POST_TALL)
            .max(POST_FROM - y - self.ground_top)
            .max(0.);
        if g < 0.6 {
            self.rect(p, f, [w; 2], (0.36 - g * g).sqrt());
        }
    }

    // The basket, a round body wider toward its top; which way it is turned does not matter so.
    fn basket(&mut self, p: Point) {
        let y = self.y - p[1];
        if y + self.ground_top + 0.6 <= -6. || y >= 4.1 {
            return;
        }
        let up = ((y + self.ground_top) / 3.5).clamp(0., 1.);
        let cap = (1. - (y - 3.5).max(0.) / 0.6).max(0.);
        self.disc(p, (1.6 + 0.2 * up) * cap + 0.6);
    }

    fn tower(
        &mut self,
        p: Point,
        s: Option<&Foe>,
        parts: Option<&super::parts::Parts>,
        dead: bool,
    ) {
        // A pot comes down as those under it go and keeps its own radius. The run's own pots go
        // before the row's.
        self.sphere([p[0], p[1] - 0.3, p[2]], 1.2);
        if dead {
            return;
        }
        let mut top = p;
        for (i, r) in crate::beam::pots::RADII.into_iter().enumerate() {
            if parts.map_or_else(
                || {
                    s.is_some_and(|x| {
                        x.raw
                            .hp
                            .iter()
                            .chain(&x.raw.hp_past)
                            .nth(i)
                            .is_none_or(|h| *h <= 0)
                    })
                },
                |a| a.hp[i] <= 0,
            ) {
                continue;
            }
            let centre = parts
                .and_then(|a| a.pots.as_ref())
                .map(|a| a.centre(i))
                .or_else(|| s.and_then(|x| x.weak(i)));
            if let Some(c) = centre {
                self.sphere(c, r);
                top = c;
            }
        }
        if top != p {
            self.sphere([top[0], top[1] + 2.1, top[2]], 0.9);
        }
    }

    fn boss(&mut self, st: &State, actor: Option<&super::BossAt>, row: Option<&Foe>, dt: f32) {
        let (kind, key, p, fwd, law) = if let Some(a) = actor {
            (a.kind, a.key, a.pos, a.fwd, a.law)
        } else if let Some(s) = row {
            (
                s.raw.kind,
                s.key(),
                s.pos,
                unit2([s.raw.forward[0], s.raw.forward[2]]),
                Law::Held,
            )
        } else {
            return;
        };
        let f = facing(fwd);
        let parts = st.parts_of(key);
        let killed = st.boss_of(key).and_then(|(_, _, dead)| dead).map(|d| d.0);
        let dead = killed.is_some()
            || parts.is_some_and(|a| !a.living())
            || row.is_some_and(|s| !s.alive());
        if kind == KIND_STEELHEAD
            && row.is_some_and(|s| s.raw.hp[0] == 0 || (s.raw.receivers >= 2 && s.raw.hp[1] == 0))
        {
            return;
        }
        if dead && !matches!(kind, KIND_STINGER | KIND_PILLAR) {
            return;
        }
        // As the run last had it, moved on through this step
        let (phase, age) = match law {
            Law::Drizzler(d) => (d.state, d.age + dt),
            Law::Lid(l) => (l.state, l.age + dt),
            Law::Steelhead(b) => (b.state, b.age + dt),
            Law::Flipper(b) => (b.state, b.age + dt),
            _ => row.map_or((0, 0.), |s| {
                (s.raw.behaviour_state, s.raw.state_time + st.t as f32)
            }),
        };
        let age = age as i32;
        match kind {
            KIND_DRIZZLER => self.drizzler(p, f, phase, age),
            KIND_LID => self.lid(p, phase),
            KIND_STEELHEAD if phase != 1 => {
                // A row's place may be behind: while it walks it goes on at its speed in the row,
                // until it is 20 from its target
                let mut at = p;
                if phase == bosslaw::STEEL_WALK
                    && let Some(s) = row
                    && p == s.pos
                {
                    let moving = (s.dist - 20.).max(0.);
                    let t = (st.t.min(super::STEELHEAD_STANDS) as f32).min(moving / 0.0768);
                    let t = t * 0.0768 / s.vel[0].hypot(s.vel[2]).max(0.0768);
                    at[0] += t * s.vel[0];
                    at[2] += t * s.vel[2];
                }
                self.capsule([at[0], at[1] + 1.6, at[2]], 2., 1.6);
                if self.high > at[1] + 2.0 {
                    self.sphere(in_world(at, f, [0., 4., 1.]), 1.4);
                }
            }
            // One without pots at the look's start stands on, for when it lost the last is not
            // known
            KIND_STINGER if !dead || st.t - killed.unwrap_or(0) < 53 => {
                self.tower(p, row, parts, dead)
            }
            KIND_PILLAR => {
                if let Some(a) = actor
                    && let Some((axis, face)) = a.landing
                {
                    if crate::schedule::fish_state((st.t - a.came) as f32).0 >= 8 {
                        self.pillar(axis, face);
                    }
                } else if matches!(phase, 8..=10) {
                    self.pillar(p, f);
                } else if !dead && (matches!(phase, 5..=7) || (phase == 4 && age >= 60)) {
                    // On its way down it has a drill under it, which is gone as it lands
                    self.pillar(p, f);
                    if phase == 7 {
                        self.sphere([p[0], p[1] - 0.416, p[2]], 1.5);
                    }
                }
            }
            _ => {}
        }
    }
}

// Whether a body can matter at all, before anything of it is looked up.
fn visible(step: &Step, kind: u8, p: Point) -> bool {
    let reach = match kind {
        KIND_STEELHEAD => 5.,
        KIND_PILLAR | KIND_LID | KIND_STINGER | KIND_DRIZZLER => 4.,
        _ => return false,
    };
    step.near(p, reach)
}

pub(super) fn resolve(look: &Look, st: &mut State, from: Point, dt: f32, lessers: bool) -> Xz {
    let mut step = Step::new(from, st.q, st.bite_form, dt);
    shoves::apply(&mut step, look, st);
    breach::apply(&mut step, look, st);
    for _ in 0..2 {
        let before = step.d;
        for c in &st.comers {
            if c.hp <= 0. || !step.near(c.pos, 3.5) {
                continue;
            }
            if c.kind == KIND_EEL {
                step.head(eel_actor(c), c.fwd);
            } else if lessers
                && let Some(b) = bodily(c.kind)
                && step.y <= c.pos[1] + b.high
                && step.y + 0.9 >= c.pos[1]
            {
                let off = [
                    from[0] - c.pos[0] - c.fwd[0] * b.ahead,
                    from[2] - c.pos[2] - c.fwd[1] * b.ahead,
                ];
                step.d = slid(off, step.d, b.round, b.through);
            }
        }
        if let Some((at, f, t)) = st.eel_died {
            if st.t - t <= super::EEL_DEAD_HEAD {
                step.head(at, f)
            }
        } else if let Some(e) = eel_of(look, st)
            && let Some(d) = e.driver
            && step.near(d, 2. + 0.16 * st.t as f32)
        {
            let driver = driver_now(e, st, d);
            step.sphere(driver, 1.5);
        }
        for a in &st.bosses_at {
            if a.came > st.t || !visible(&step, a.kind, a.pos) {
                continue;
            }
            let row = look.w.foes.iter().find(|s| s.key() == a.key);
            step.boss(st, Some(a), row, dt);
        }
        for &i in &look.stationary {
            let row = &look.w.foes[i];
            if visible(&step, row.raw.kind, row.pos) {
                step.boss(st, None, Some(row), dt);
            }
        }
        if let Some(b) = look.w.basket
            && step.near(b, 3.2)
        {
            step.basket(b);
        }
        if before == step.d {
            break;
        }
    }
    step.d
}

// Only the last two links are needed. Do not allocate a trail or rebuild
// every box just to test the driver on each footstep.
fn driver_now(e: &crate::danger::EelNow, st: &State, d: Point) -> Point {
    let n = e.points.len();
    if n < 3 || st.eel_ring.is_empty() {
        return d;
    }
    let link = |i| {
        let (a, b) = super::eel_body_ages(i);
        let x = super::eel_actor_at(e, &st.eel_ring, st.t - a);
        let y = super::eel_actor_at(e, &st.eel_ring, st.t - b);
        core::array::from_fn(|j| (x[j] + y[j]) * 0.5)
    };
    let tail = link(n - 2);
    let way = crate::geom::toward(link(n - 3), tail);
    let behind = crate::geom::flat(e.tail(), d);
    [
        tail[0] + way[0] * behind,
        tail[1] + (d[1] - e.tail()[1]),
        tail[2] + way[1] * behind,
    ]
}

#[cfg(test)]
mod tests {
    use super::super::bite::Form;
    use super::*;
    const F: Xz = [0., 1.];
    const O: Point = [0.; 3];

    fn stride(x: f32, y: f32, z: f32, dz: f32, squid: bool) -> Step {
        Step::new([x, y, z], [x, y, z + dz], Form::new(squid), 1.)
    }

    #[test]
    fn an_umbrella_reaches_further_on_the_side_it_faces() {
        let stops = |z: f32, dz: f32, fwd: Xz| {
            let (from, to) = if fwd[1] == 1. {
                ([0., 0., z], [0., 0., z + dz])
            } else {
                ([z, 0., 0.], [z + dz, 0., 0.])
            };
            let mut step = Step::new(from, to, Form::default(), 1.);
            step.drizzler(O, fwd, 6, 60);
            z + step.d[0] + step.d[1]
        };
        for fwd in [F, [1., 0.]] {
            let (front, back) = (stops(3., -2., fwd), stops(-3., 2., fwd));
            assert!((1.8..2.5).contains(&front), "{front}");
            // Its middle is 0.3 ahead
            assert!((front + back - 0.6).abs() < 0.002, "{front} {back}");
        }
    }

    #[test]
    fn the_open_inside_can_clear_a_squid_then_carry_still_feet() {
        for (squid, passes) in [(true, true), (false, false)] {
            let mut step = stride(0.15, 0., 2.5, -2., squid);
            step.drizzler(O, F, 7, 70);
            assert_eq!(step.d[1] == -2., passes);
        }
        let mut step = stride(-0.1, 0., 1.4, 0., false);
        step.drizzler(O, F, 7, 184);
        assert!(step.d[1] > 0.15);
        for (state, first, last) in [(4, 1, 100), (5, 0, 5), (7, 1, 200)] {
            assert!(rain_pose(state, first).1.is_some());
            assert!(rain_pose(state, last).1.is_some());
            if state != 4 {
                assert!(rain_pose(state, last + 1).1.is_none());
            }
        }
        assert!(rain_pose(6, 0).1.is_none());
        assert!(rain_pose(7, 0).1.is_none());
    }

    #[test]
    fn separation_of_an_old_contact_is_limited() {
        for (z, want) in [(2.1, -0.1713), (1.8, 0.00644), (0.7, 1. / 60.)] {
            let mut step = stride(0., 0., z, -0.4, false);
            step.capsule([0., 1.6, 0.], 2., 1.6);
            assert!((step.d[1] - want).abs() < 0.0002);
        }
    }

    #[test]
    fn the_pilot_is_removed_in_crash_and_isnt_a_skirt() {
        for (phase, height, clear) in [
            (9, 0., false),
            (10, 0., false),
            (11, 0., true),
            (7, 6., true),
        ] {
            let mut step = stride(0., 0., 2., -2., false);
            step.lid([0., height, 0.], phase);
            assert_eq!(step.d[1] == -2., clear);
        }
    }

    #[test]
    fn column_is_square_tapered_and_open_over_the_top() {
        let post = Post { p: O, f: F };
        assert!(post.enters([0., 0., 1.5], [0., 0., 1.39]));
        assert!(!post.enters([0., 0., 1.5], [0., 0., 1.43]));
        assert!(post.enters([0., 8., 1.7], [0., 8., 1.5]));
        assert!(!post.enters([0., 10.01, 1.7], [0., 10.01, 1.]));
        assert!(!post.enters([0., 0., 1.39], [0.4, 0., 1.39]));
        assert!(!post.enters([0., 0., 1.39], [0., 0., 1.5]));
        let corner = Post {
            p: O,
            f: unit2([1., 1.]),
        };
        assert!(corner.enters([0., 0., 1.8], [0., 0., 1.6]));
        assert!(!post.enters([0., 0., 1.8], [0., 0., 1.6]));
    }

    #[test]
    fn the_basket_stops_the_feet_and_is_open_over_its_top() {
        let mut step = stride(0., -1.5, 4., -3., false);
        step.basket(O);
        assert!((4. + step.d[1] - 2.2).abs() < 1e-4);
        let mut step = stride(0., 4.2, 4., -3., false);
        step.basket(O);
        assert_eq!(step.d[1], -3.);
    }

    #[test]
    fn eel_head_begins_at_root_extends_forward_and_respects_height() {
        for (f, y, want) in [
            (F, 0., 2.39),
            ([1., 0.], 0., 1.39),
            (F, 2., 2.39),
            (F, 4., 0.),
        ] {
            let mut step = stride(0.5, y, 3., -3., false);
            step.head(O, f);
            assert!((3. + step.d[1] - want).abs() < 1e-4);
        }
    }

    #[test]
    fn die_keeps_only_the_planted_post() {
        use crate::world::testing::{player, row, salmonid};
        for (phase, floor, expected) in [
            (7, Some(0.), false),
            (8, None, true),
            (9, None, true),
            (10, None, true),
            (1, Some(0.), true),
            (1, Some(-4.), false),
            (1, None, false),
        ] {
            let mut raw = salmonid(KIND_PILLAR, O, if phase == 1 { 0 } else { 10 });
            raw.behaviour_state = phase;
            let w = Tracker::default()
                .see(&row(10, player([0., 0., 4.]), vec![raw]))
                .unwrap();
            let post = Post::standing(&w.foes[0], |_| floor);
            assert_eq!(post.is_some(), expected);
        }
    }
}
