//! A Maws or a Flyfish that surfaces under the feet pushes them away; it is no wall. The hit
//! itself is counted elsewhere.

use super::super::LAW_KNOCK_HOLD;
use super::{Look, Point, State, Step, Xz, facing, unit2};
use crate::world::{Foe, KIND_FLYFISH, KIND_MAWS};

type Knock = (Xz, f32);

fn radial(d: Xz, fallback: Xz, pace: f32) -> Knock {
    let n = unit2(d);
    (if n == [0.; 2] { fallback } else { n }, pace)
}

// A Maws as it comes up, and its jaw after.
fn maws(step: &Step, p: Point, age: i32) -> Option<Knock> {
    let d = [
        step.from[0] + step.d[0] - p[0],
        step.from[2] + step.d[1] - p[2],
    ];
    let d2 = d[0] * d[0] + d[1] * d[1];
    if age >= 0 && age - (step.dt as i32) < 4 {
        // Coming up it takes in what is over its middle, near its axis.
        let gap = step.gap(p[1] - 1., p[1] + 1.);
        if ((step.low + step.high) * 0.5).max(step.y) >= p[1]
            && d2 > 1e-8
            && d2 + gap * gap <= (2.5 + step.radius).powi(2)
        {
            return Some((unit2([-d[0], -d[1]]), d2.sqrt() * (0.15 / 1.2)));
        }
    }
    if !(32..66).contains(&age) {
        return None;
    }
    let jaw = [3.807, 4.432, 4.712, 4.595, 4.286, 4.072];
    let i = (age as usize - 32) / 8;
    let span = if i == 4 { 4. } else { 8. };
    let t = ((age - 32) % 8) as f32 / span;
    let y = p[1] + jaw[i] + (jaw[i + 1] - jaw[i]) * t;
    let g = step.gap(y - 5., y - 0.5);
    if g >= step.radius || d2 > (1.8 + (step.radius * step.radius - g * g).sqrt()).powi(2) {
        return None;
    }
    Some(radial(d, [0., 1.], 1. / 12.))
}

// A launcher's floor, the thin strip under its opening. The feet may stand in the opening itself.
fn floor_hit(q: Point, top: f32, cup: Point, facing: Xz) -> bool {
    let dx = q[0] - cup[0];
    let dz = q[2] - cup[2];
    let x = ((dx * facing[1] - dz * facing[0]).abs() - 0.58).max(0.);
    let z = ((dx * facing[0] + dz * facing[1]).abs() - 1.).max(0.);
    let y = (cup[1] - 0.26 - top)
        .max(q[1] + 0.6 - (cup[1] - 0.17))
        .max(0.);
    x * x + y * y + z * z <= 0.6 * 0.6
}

fn flyfish(step: &Step, s: &Foe, p: Point, age: i32) -> Option<Knock> {
    // Only while it stands and shoots, its launchers down where the row has them.
    if s.raw.behaviour_state != 5
        || s.raw.state_time < 110.
        || !(110..=370).contains(&age)
        || (s.raw.hp[1] <= 0 && s.raw.hp[2] <= 0)
    {
        return None;
    }
    let f = facing(unit2([s.raw.forward[0], s.raw.forward[2]]));
    let q = [step.from[0] + step.d[0], step.y, step.from[2] + step.d[1]];
    let d = [q[0] - p[0], q[2] - p[2]];
    let d2 = d[0] * d[0] + d[1] * d[1];
    let top = q[1] + 0.6 + (step.high - step.low) * (0.7 / 0.72);
    let g = (p[1] - top).max(q[1] + 0.6 - p[1]).max(0.);
    let body = d2 + g * g <= (0.72_f32 + 0.6).powi(2)
        || d2 + step.gap(p[1], p[1]).powi(2) <= (0.75 + step.radius).powi(2);
    let cup = || {
        (0..2).any(|i| {
            s.raw.hp[i + 1] > 0
                && s.weak(i).is_some_and(|c| {
                    floor_hit(
                        q,
                        top,
                        core::array::from_fn(|k| c[k] + (p[k] - s.pos[k])),
                        f,
                    )
                })
        })
    };
    (body || cup()).then(|| radial(d, f, 0.3))
}

fn contact(step: &Step, st: &State, row: &Foe, pos: Point) -> Option<Knock> {
    if !row.alive()
        || !row.raw.state_time.is_finite()
        || row.raw.state_time < 0.
        || st.boss_of(row.key()).is_some_and(|(_, _, d)| d.is_some())
    {
        return None;
    }
    let age = (row.raw.state_time + st.t as f32) as i32;
    match (row.raw.kind, row.raw.behaviour_state) {
        (KIND_MAWS, 5) => maws(step, pos, age - 60),
        (KIND_MAWS, 6) => maws(step, pos, age),
        (KIND_FLYFISH, 5) => flyfish(step, row, pos, age),
        _ => None,
    }
}

fn onset(step: &Step, look: &Look, st: &State) -> Option<Knock> {
    // A chase simulated by the run has its own strike position.
    if let Some((at, p, false)) = st.maws_up
        && step.near(p, 3.)
        && let Some(k) = maws(step, p, st.t - at)
    {
        return Some(k);
    }
    for a in &st.bosses_at {
        if !matches!(a.kind, KIND_MAWS | KIND_FLYFISH) || a.came > st.t || !step.near(a.pos, 6.) {
            continue;
        }
        if let Some(s) = look.w.foes.iter().find(|s| s.key() == a.key)
            && let Some(k) = contact(step, st, s, a.pos)
        {
            return Some(k);
        }
    }
    for &i in &look.stationary {
        let s = &look.w.foes[i];
        if matches!(s.raw.kind, KIND_MAWS | KIND_FLYFISH)
            && step.near(s.pos, 6.)
            && let Some(k) = contact(step, st, s, s.pos)
        {
            return Some(k);
        }
    }
    None
}

pub(super) fn apply(step: &mut Step, look: &Look, st: &mut State) {
    if st.knock.is_some() || st.hp <= 0. {
        return;
    }
    if let Some((way, pace)) = onset(step, look, st) {
        st.knock = Some((way, 0.));
        st.knock_pace = pace;
        st.over = None;
        st.step_over = None;
        st.knock_begins(way, pace, LAW_KNOCK_HOLD);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32) -> Step {
        Step {
            from: [x, y, 0.],
            d: [0.; 2],
            y,
            low: y + 0.39,
            high: y + 1.11,
            radius: 0.39,
            ground_top: 1.3,
            dt: 1.,
        }
    }

    #[test]
    fn pull_strike_and_shove_are_distinct() {
        let p = [0.; 3];
        let mut step = at(2., 0.);
        for t in [0, 4] {
            assert_eq!(maws(&step, p, t), Some(([-1., 0.], 0.25)));
        }
        for t in [-1, 5, 31, 66] {
            assert_eq!(maws(&step, p, t), None);
        }
        for t in [32, 65] {
            assert_eq!(maws(&step, p, t), Some(([1., 0.], 1. / 12.)));
        }
        step.dt = 6.;
        assert!(maws(&step, p, 5).is_some());
        assert!(maws(&step, p, 10).is_none());
        assert!(maws(&at(2.2, 0.), p, 32).is_none());
        assert!(maws(&at(0.5, 5.), p, 32).is_none());
        assert!(maws(&at(0.5, -1.), p, 1).is_none());
    }

    #[test]
    fn flyfish_needs_a_live_low_cup_and_knocks_from_the_actor() {
        use crate::world::{
            Tracker,
            testing::{player, row, salmonid},
        };
        let origin = [0.; 3];
        let mut raw = salmonid(KIND_FLYFISH, origin, 3600);
        raw.behaviour_state = 5;
        raw.state_time = 130.;
        raw.hp[1] = 3000;
        raw.hp[2] = 3000;
        raw.weak[0] = [3.1, 1.4, 0.];
        let mut w = Tracker::default()
            .see(&row(1, player(origin), vec![raw]))
            .unwrap();
        let s = &mut w.foes[0];
        let step = at(3., 0.);
        assert_eq!(flyfish(&step, s, origin, 132), Some(([1., 0.], 0.3)));
        assert!(flyfish(&step, s, origin, 371).is_none());
        s.raw.hp[1] = 0;
        assert!(flyfish(&step, s, origin, 132).is_none());
        assert!(flyfish(&at(0.5, 0.), s, origin, 132).is_some());
        s.raw.behaviour_state = 4;
        assert!(flyfish(&at(0.5, 0.), s, origin, 132).is_none());
    }

    #[test]
    fn cup_floor_meets_ground_capsule_and_rotates() {
        let cup = [0., 1.4, 0.];
        let feet = [1.35, 0., 0.];
        assert!(!floor_hit(feet, 1.3, cup, [0., 1.]));
        assert!(floor_hit(feet, 1.3, cup, [1., 0.]));
        assert!(!floor_hit(feet, 1.3, [0., 2.5, 0.], [1., 0.]));
    }
}
