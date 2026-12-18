//! Bounded search over desired outcomes, before choosing controller actions.
//!
//! A window is a hypothesis about where a task can be completed. Alternatives
//! for the same subject compete. Travel, refill and time until a target arrives
//! overlap. Work occupies the player and spends ink. The caller still has to
//! find a route, simulate it and compare it with the other executable plans.

use alloc::vec::Vec;
use core::cmp::Ordering;

/// Search limits, independent of the length of a movement or firing sequence.
const WIDTH: usize = 12;
const DEPTH: usize = 4;

pub(crate) type Point = [f32; 3];

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("GB_AGENDA").is_some_and(|v| v == "1"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    Kill,
    Pickup,
    Deposit,
}

/// Frames are relative to one observation. The tank is in [0, 1].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Start {
    pub at: Point,
    pub ink: f32,
    pub held: bool,
    pub horizon: f32,
    pub moving_refill: f32,
    pub waiting_refill: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    /// Shared by alternative locations for one kill or one pickup.
    /// Deposits are repeatable, each consuming one carried egg.
    pub subject: usize,
    pub effect: Effect,
    pub at: Point,
    /// Earliest start of work and latest completion, inclusive.
    pub opens: f32,
    pub closes: f32,
    pub work: f32,
    pub ink: f32,
    /// Proposal priority only. Picking up the egg does not score a deposit.
    pub value: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Step {
    pub window: usize,
    pub start: f32,
    pub finish: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct Agenda {
    pub steps: Vec<Step>,
    ink: f32,
    held: bool,
    priority: f32,
}

impl Agenda {
    fn time(&self) -> f32 {
        self.steps.last().map_or(0.0, |s| s.finish)
    }

    /// Same ordering for expanding partial schedules and returning proposals.
    fn compare(&self, other: &Self) -> Ordering {
        other
            .priority
            .total_cmp(&self.priority)
            .then_with(|| self.time().total_cmp(&other.time()))
            .then_with(|| other.ink.total_cmp(&self.ink))
            .then_with(|| {
                self.steps
                    .iter()
                    .map(|s| s.window)
                    .cmp(other.steps.iter().map(|s| s.window))
            })
    }

    fn extend(
        &self,
        root: Start,
        windows: &[Window],
        i: usize,
        travel: &impl Fn(Point, Point) -> f32,
        first: &[Option<f32>],
    ) -> Option<Self> {
        let w = windows[i];
        match w.effect {
            Effect::Pickup if self.held => return None,
            Effect::Deposit if !self.held => return None,
            _ => {}
        }
        if w.effect != Effect::Deposit
            && self.steps.iter().any(|s| {
                let done = windows[s.window];
                done.effect == w.effect && done.subject == w.subject
            })
        {
            return None;
        }
        let from = self.steps.last().map_or(root.at, |s| windows[s.window].at);
        let mut moving = travel(from, w.at);
        if !nonnegative(moving) {
            return None;
        }
        // Stationary work spends time without paying any of the approach.
        if from == root.at
            && let Some(&Some(bound)) = first.get(i)
        {
            if !nonnegative(bound) {
                return None;
            }
            moving = moving.max(bound);
        }
        let arrival = self.time() + moving;
        let ink = (self.ink + moving * root.moving_refill).min(1.0);
        let refill = if ink >= w.ink {
            0.0
        } else if root.waiting_refill > 0.0 {
            (w.ink - ink) / root.waiting_refill
        } else {
            return None;
        };
        let start = (arrival + refill).max(w.opens);
        let finish = start + w.work;
        if finish > w.closes.min(root.horizon) {
            return None;
        }
        let mut next = self.clone();
        // As in the scheduler, wait only for the missing ink. A later
        // opening need not leave the player submerged until it arrives.
        next.ink = (ink - w.ink).max(0.0);
        next.held = match w.effect {
            Effect::Kill => self.held,
            Effect::Pickup => true,
            Effect::Deposit => false,
        };
        if w.effect != Effect::Pickup {
            // Prefer earlier opportunities, including those finishing on the last frame.
            next.priority += w.value / (1.0 + finish / root.horizon);
        }
        next.steps.push(Step {
            window: i,
            start,
            finish,
        });
        Some(next)
    }
}

fn nonnegative(v: f32) -> bool {
    v.is_finite() && v >= 0.0
}

fn valid(w: &Window) -> bool {
    w.at.into_iter().all(f32::is_finite)
        && nonnegative(w.opens)
        && nonnegative(w.closes)
        && w.opens <= w.closes
        && nonnegative(w.work)
        && nonnegative(w.value)
        && (0.0..=1.0).contains(&w.ink)
}

/// Keep different first commitments before spending spare slots on variants.
/// A fetch and its deposit compete as a pair as well as a fetch alone, so
/// a zero-credit pickup can survive a crowded frontier.
pub(crate) fn propose(
    root: Start,
    windows: &[Window],
    travel: impl Fn(Point, Point) -> f32,
) -> Vec<Agenda> {
    propose_with_approaches(root, windows, travel, &[])
}

/// Optional travel floors by window, from the observed position only.
pub(crate) fn propose_with_approaches(
    root: Start,
    windows: &[Window],
    travel: impl Fn(Point, Point) -> f32,
    first: &[Option<f32>],
) -> Vec<Agenda> {
    if !(root.horizon.is_finite() && root.horizon > 0.0)
        || !root.at.into_iter().all(f32::is_finite)
        || !(0.0..=1.0).contains(&root.ink)
        || !nonnegative(root.moving_refill)
        || !nonnegative(root.waiting_refill)
    {
        return Vec::new();
    }
    let available: Vec<_> = windows
        .iter()
        .enumerate()
        .filter(|(_, w)| valid(w))
        .map(|(i, _)| i)
        .collect();
    let deposits: Vec<_> = available
        .iter()
        .copied()
        .filter(|&i| windows[i].effect == Effect::Deposit)
        .collect();
    let mut beam = vec![Agenda {
        steps: Vec::new(),
        ink: root.ink,
        held: root.held,
        priority: 0.0,
    }];
    let mut proposals = Vec::new();
    for _ in 0..DEPTH {
        let mut next = Vec::new();
        for plan in &beam {
            if plan.steps.len() >= DEPTH {
                continue;
            }
            for &i in &available {
                let Some(child) = plan.extend(root, windows, i, &travel, first) else {
                    continue;
                };
                if windows[i].effect == Effect::Pickup && child.steps.len() < DEPTH {
                    for &j in &deposits {
                        if let Some(bank) = child.extend(root, windows, j, &travel, first) {
                            next.push(bank);
                        }
                    }
                }
                next.push(child);
            }
        }
        if next.is_empty() {
            break;
        }
        beam = diverse(next);
        // Even a kill with no measured threat can open a route. Let the
        // scheduler value its actual drops, but never count a pickup alone.
        proposals.extend(
            beam.iter()
                .filter(|p| {
                    p.steps
                        .iter()
                        .any(|s| windows[s.window].effect != Effect::Pickup)
                })
                .cloned(),
        );
    }
    diverse(proposals)
}

fn diverse(mut plans: Vec<Agenda>) -> Vec<Agenda> {
    plans.sort_by(Agenda::compare);
    plans.dedup_by(|a, b| {
        a.steps
            .iter()
            .map(|s| s.window)
            .eq(b.steps.iter().map(|s| s.window))
    });
    let mut firsts = Vec::with_capacity(WIDTH);
    let mut other = Vec::with_capacity(WIDTH);
    for plan in plans {
        if !firsts
            .iter()
            .any(|a: &Agenda| a.steps[0].window == plan.steps[0].window)
        {
            firsts.push(plan);
            if firsts.len() == WIDTH {
                break;
            }
        } else if other.len() < WIDTH {
            other.push(plan);
        }
    }
    firsts.extend(other.into_iter().take(WIDTH - firsts.len()));
    firsts.sort_by(Agenda::compare);
    firsts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> Start {
        Start {
            at: [0.0; 3],
            ink: 0.0,
            held: false,
            horizon: 100.0,
            moving_refill: 0.01,
            waiting_refill: 0.01,
        }
    }

    fn goal(subject: usize, x: f32, effect: Effect) -> Window {
        Window {
            subject,
            at: [x, 0.0, 0.0],
            opens: 0.0,
            closes: 100.0,
            work: 10.0,
            ink: 0.0,
            value: 1.0,
            effect,
        }
    }

    fn travel(a: Point, b: Point) -> f32 {
        (a[0] - b[0]).abs()
    }

    #[test]
    fn travelling_and_refilling_overlap_the_wait_for_a_target() {
        let w = Window {
            opens: 60.0,
            closes: 70.0,
            ink: 0.5,
            ..goal(0, 40.0, Effect::Kill)
        };
        let best = &propose(start(), &[w], travel)[0];
        assert_eq!((best.steps[0].start, best.time()), (60.0, 70.0));
        assert_eq!(best.ink, 0.0);
        assert!(propose(start(), &[Window { closes: 69.0, ..w }], travel).is_empty());
    }

    #[test]
    fn waiting_for_an_opening_cannot_finance_a_second_kill() {
        let a = Window {
            opens: 60.0,
            closes: 70.0,
            ink: 0.3,
            ..goal(0, 0.0, Effect::Kill)
        };
        let b = Window {
            opens: 70.0,
            closes: 80.0,
            ink: 0.2,
            ..goal(1, 0.0, Effect::Kill)
        };
        let plans = propose(start(), &[a, b], travel);
        assert_eq!(plans.len(), 2);
        assert!(plans.iter().all(|p| p.steps.len() == 1));
    }

    #[test]
    fn a_route_from_the_current_feet_does_not_price_legs_from_elsewhere() {
        let a = goal(0, 5.0, Effect::Kill);
        let b = goal(1, 6.0, Effect::Kill);
        let plans = propose_with_approaches(start(), &[a, b], travel, &[Some(30.0), Some(95.0)]);
        assert!(plans.iter().all(|p| p.steps[0].window == 0));
        assert_eq!(plans[0].time(), 51.0);
    }

    #[test]
    fn a_pickup_at_the_feet_does_not_skip_the_approach() {
        let pickup = Window {
            work: 0.0,
            ..goal(0, 0.0, Effect::Pickup)
        };
        let target = goal(1, 1.0, Effect::Kill);
        let windows = [pickup, target];
        let plans = propose_with_approaches(start(), &windows, travel, &[None, Some(91.0)]);
        assert!(plans.is_empty());
    }

    #[test]
    fn stationary_work_and_a_route_are_sequential_even_at_the_deadline() {
        let work = goal(0, 0.0, Effect::Kill);
        let target = goal(1, 1.0, Effect::Kill);
        let finish = |first| {
            propose_with_approaches(start(), &[first, target], travel, &[None, Some(80.0)])
                .iter()
                .find(|p| p.steps.len() == 2 && p.steps[0].window == 0)
                .unwrap()
                .time()
        };
        assert_eq!(finish(work), 100.0);
        // Even at the same horizontal coordinates a different level invalidates the route.
        assert_eq!(
            finish(Window {
                at: [0.0, 1.0, 0.0],
                ..work
            }),
            21.0
        );
    }

    #[test]
    fn a_later_first_kill_can_enable_the_pair_at_one_place() {
        let a = goal(1, -10.0, Effect::Kill);
        let b = goal(1, 20.0, Effect::Kill);
        let c = Window {
            closes: 40.0,
            ..goal(2, 20.0, Effect::Kill)
        };
        let a = Window { closes: 30.0, ..a };
        let b = Window { closes: 30.0, ..b };
        let plans = propose(start(), &[a, b, c], travel);
        assert_eq!(
            plans[0].steps.iter().map(|s| s.window).collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(plans.iter().all(|p| p.steps.len() <= 2));
    }

    #[test]
    fn no_phantom_eggs_and_no_credit_for_pickup_alone() {
        let pickup = goal(0, 0.0, Effect::Pickup);
        let bank = goal(1, 0.0, Effect::Deposit);
        assert!(propose(start(), &[bank, pickup], |_, _| 50.0).is_empty());
        let plans = propose(start(), &[pickup, bank], travel);
        assert_eq!(plans[0].steps.len(), 2);
        assert!(!plans[0].held);
        let plans = propose(
            Start {
                held: true,
                ..start()
            },
            &[pickup, bank],
            travel,
        );
        assert_eq!(
            plans[0].steps.iter().map(|s| s.window).collect::<Vec<_>>(),
            [1, 0, 1]
        );
    }

    #[test]
    fn skip_invalid_and_unreachable_options() {
        let g = goal(0, 1.0, Effect::Kill);
        assert!(propose(start(), &[g], |_, _| f32::INFINITY).is_empty());
        assert!(
            propose(
                start(),
                &[Window {
                    work: f32::NAN,
                    ..g
                }],
                travel
            )
            .is_empty()
        );
        assert!(
            propose(
                Start {
                    waiting_refill: 0.0,
                    ..start()
                },
                &[Window { ink: 0.8, ..g }],
                travel
            )
            .is_empty()
        );
    }
}
