//! A pouch's three devices beside a promising route. The route is first run without the gun to
//! see where the foes stand when each column opens, and aimed there; then it is run again from
//! the press with the devices thrown, and only that run can earn a kill.

use super::{Act, End, Goal, Grown, Gun, Judge, Node, Part, Running, Stakes, carried_out, score};
use crate::geom::{finite, flat, toward};
use crate::goals::Key;
use crate::special::{DURATION, PRESS, Volley};
use crate::world::{KIND_CHUM, KIND_EEL, KIND_PILLAR, KIND_STINGER, is_lesser};

type Point = [f32; 3];
/// A run goes on so long after the last column is half open. A longer flight can still be clipped, just as at wave end.
const OPEN: i32 = 13;
const REACH: f32 = 40.;

/// The delay belongs to the inherited program: from when we could actually press (`at`) to the last column's middle (`last`).
pub(super) fn extend(ends: &mut Vec<i32>, at: i32, opens: i32, horizon: i32) -> bool {
    let Some(last) = ends.last_mut() else {
        return false;
    };
    if horizon - at < 120 {
        return false;
    }
    let end = (at + opens + OPEN).min(horizon);
    if end > *last {
        if end - *last < 12 {
            *last = end;
        } else {
            ends.push(end);
        }
    }
    true
}

/// Centre of the tightest knot of lessers. Keep a margin inside the final 7.7 radius so a
/// Chum has time for a second hit. Prefer the knot at the pilot's feet on ties.
fn crowd(lessers: &[Point], q: Point) -> Option<Point> {
    let inside = |a: Point, b: Point| flat(a, b) <= 5. && (a[1] - b[1]).abs() <= 8.;
    let mut most = 0;
    let mut centre = None;
    for &a in lessers {
        let mut sum = [0.; 3];
        let mut count = 0;
        for &b in lessers.iter().filter(|&&b| inside(a, b)) {
            count += 1;
            for i in 0..3 {
                sum[i] += b[i];
            }
        }
        let mean = sum.map(|v| v / count as f32);
        if count > most || (count == most && centre.is_some_and(|p| flat(q, mean) < flat(q, p))) {
            most = count;
            centre = Some(mean);
        }
    }
    centre
}

/// What a column can be put on, and where it stands as each of the three opens
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    kind: u8,
    at: [Point; 3],
}

/// The driver, the pack, then the stationary bosses. Keep the other bosses too where they
/// make the nearest group. Piling the devices up and sharing them are separate candidates.
fn patterns(thrower: Point, mut marks: Vec<Mark>) -> Vec<[Point; 3]> {
    marks.retain(|m| m.at.iter().all(|p| finite(*p)) && flat(m.at[0], thrower) <= REACH);
    let priority = |kind| match kind {
        KIND_EEL => 0,
        k if is_lesser(k) => 1,
        KIND_PILLAR => 2,
        KIND_STINGER => 3,
        _ => 4,
    };
    marks.sort_by(|a, b| {
        priority(a.kind)
            .cmp(&priority(b.kind))
            .then_with(|| flat(a.at[0], thrower).total_cmp(&flat(b.at[0], thrower)))
    });
    let mut places: Vec<Mark> = Vec::new();
    for m in marks {
        if !places.iter().any(|q| flat(m.at[0], q.at[0]) < 3.) {
            places.push(m);
            if places.len() == 5 {
                break;
            }
        }
    }
    let mut out: Vec<_> = places.iter().map(|m| m.at).collect();
    if let [a, b, rest @ ..] = places.as_slice() {
        let c = rest.first().unwrap_or(b);
        out.push([a.at[0], a.at[1], b.at[2]]);
        out.push([b.at[0], a.at[1], a.at[2]]);
        out.push([a.at[0], b.at[1], c.at[2]]);
    }
    out
}

fn press(volley: Volley) -> Part {
    Part {
        act: Act::Special(Box::new(volley)),
        gun: Gun::Meet,
        end: End::frames(PRESS),
    }
}

/// Where the devices could go beside a route: the way its feet set out, and the places. A climb is already a commitment to another way of
/// getting up, which no kid goes: no throw beside a route with one before the last device is out.
fn guide(
    judge: &Judge,
    root: &Running,
    route: &[Part],
    end: i32,
    grown: &mut Grown,
) -> Option<([f32; 2], Vec<[Point; 3]>)> {
    let q = root.at.q();
    let mut run = root.clone();
    let (prefix, _) = carried_out(judge, &mut run, route, 12);
    grown.pushed += prefix.len() as u32;
    grown.frames += (run.t() - root.t()) as u64;
    let way = toward(q, run.at.q());
    let mut t = 0;
    for p in route {
        if matches!(
            p.act,
            Act::Climb { .. } | Act::Column { .. } | Act::Special(_)
        ) {
            return None;
        }
        t += p.end.frames;
        if t >= PRESS + DURATION {
            break;
        }
    }
    let volley = Volley {
        way,
        targets: [[q[0] + 10. * way[0], q[1], q[2] + 10. * way[1]]; 3],
    };
    let mut run = root.clone();
    run.at.preview_special(&volley);
    // With devices thrown already the clock is that of the cast
    let fresh = !root.at.aims_special();
    let press = [press(volley)];
    let wait = Part::hold((end - root.t()) as u32, Gun::Comers);
    let mut parts = press
        .iter()
        .filter(|_| fresh)
        .chain(route)
        .chain([&wait])
        .cloned();
    let mut part = parts.next();
    let mut bosses: Vec<(Key, u8, [Option<Point>; 3])> = Vec::new();
    let mut packs = [None; 3];
    for (i, pack) in packs.iter_mut().enumerate() {
        let at = (root.t() + root.at.special_opens(i)).min(end);
        while run.t() < at && run.alive() {
            let Some(p) = &mut part else { break };
            let from = run.t();
            let done = judge.push_to(&mut run, p, at);
            grown.pushed += 1;
            grown.frames += (run.t() - from) as u64;
            let left = p.end.frames.saturating_sub((run.t() - from) as u32);
            if !done && run.t() >= at && left > 0 {
                p.end.frames = left;
            } else {
                part = parts.next();
            }
        }
        let lessers: Vec<_> = run
            .at
            .comers()
            .filter(|c| is_lesser(c.kind) && c.hp > 0. && flat(c.pos, q) <= REACH)
            .map(|c| c.pos)
            .collect();
        *pack = crowd(&lessers, run.at.q());
        for (key, kind, pos) in run.at.special_targets(judge.scene()) {
            let k = bosses.iter().position(|b| b.0 == key).unwrap_or_else(|| {
                bosses.push((key, kind, [None; 3]));
                bosses.len() - 1
            });
            bosses[k].2[i] = Some(pos);
        }
    }
    let every = |at: [Option<Point>; 3]| {
        let one = at.iter().flatten().next().copied()?;
        let mut was = one;
        Some(at.map(|p| {
            was = p.unwrap_or(was);
            was
        }))
    };
    let marks = bosses
        .into_iter()
        .map(|(_, kind, at)| (kind, at))
        .chain([(KIND_CHUM, packs)])
        .filter_map(|(kind, at)| {
            Some(Mark {
                kind,
                at: every(at)?,
            })
        })
        .collect();
    let mut targets = patterns(q, marks);
    // Aim for the ground under each receiver. A throw at a flying part's height can
    // overshoot its axis by many units before it ever meets the floor.
    if let Some(nav) = &judge.brain().nav {
        for p in targets.iter_mut().flatten() {
            if let Some(y) = nav.grid.ground(p[0], p[1] + 0.5, p[2])
                && p[1] - y <= 19.
            {
                p[1] = y;
            }
        }
    }
    Some((way, targets))
}

pub(super) fn add(
    judge: &Judge,
    goals: &[Goal],
    root: &Running,
    end: i32,
    leaves: &mut Vec<Node>,
    grown: &mut Grown,
) {
    let mut root = root.clone();
    root.wary = true;
    root.risk = 0.;
    root.fate = 0.;
    let stakes = Stakes::of(judge, goals, &root);
    let again = root.at.aims_special();
    let mut alternatives = Vec::new();
    let mut tried = Vec::new();
    let mut guides = 0;
    // Each share has different first moves. Try two distinct beginnings per share.
    // Keep a way out even when no ordinary route lived to the end.
    let flee = [Part {
        act: Act::Flee,
        gun: Gun::Comers,
        end: End::frames((end - root.t()) as u32),
    }];
    for (first, route) in leaves
        .iter()
        .map(|n| (n.first, n.parts.as_slice()))
        .chain([(usize::MAX, flee.as_slice())])
    {
        if guides == 2 {
            break;
        }
        if tried.contains(&first) {
            continue;
        }
        tried.push(first);
        let Some((way, options)) = guide(judge, &root, route, end, grown) else {
            continue;
        };
        guides += 1;
        for targets in options {
            let mut run = root.clone();
            let volley = Volley { way, targets };
            let mut parts = Vec::new();
            let mut press = press(volley);
            if again {
                press.end.frames = 1;
            }
            let hold = Part::hold((end - root.t()) as u32, Gun::Comers);
            for p in core::iter::once(&press).chain(route).chain([&hold]) {
                if run.t() >= end || !run.alive() {
                    break;
                }
                parts.push(p.clone());
                judge.push_to(&mut run, p, end);
            }
            grown.pushed += parts.len() as u32;
            grown.frames += (run.t() - root.t()) as u64;
            if !again && run.at.special_spent() <= stakes.spent {
                continue;
            }
            let first = usize::MAX - alternatives.len();
            alternatives.push(Node {
                score: score(judge, &run, &stakes),
                seed: "the pouch",
                kept: false,
                parts,
                run: Box::new(run),
                first,
            });
        }
    }
    if alternatives.is_empty() {
        return;
    }
    leaves.extend(alternatives);
    if leaves.iter().any(|n| n.run.alive()) {
        leaves.retain(|n| n.run.alive());
        leaves.sort_by(|a, b| b.score.total_cmp(&a.score));
        if let Some(n) = grown.alive.last_mut() {
            *n = leaves.len() as u32;
        }
    } else {
        leaves.sort_by_key(|n| core::cmp::Reverse(n.run.t()));
        leaves.truncate(1);
    }
}

/// Fresh choices only. Do not count an inherited volley again at every look over it.
pub(super) fn report(judge: &Judge, root: &Running, best: &Node) -> Option<serde_json::Value> {
    let Act::Special(v) = &best.parts.first()?.act else {
        return None;
    };
    if root.at.aims_special() {
        return None;
    }
    let f = judge.row_f() + root.t() as u64;
    let kills: Vec<_> = best
        .run
        .at
        .special_kills()
        .iter()
        .skip(root.at.special_kills().len())
        .map(|&(t, record, kind)| (f + (t - root.at.t()).max(0) as u64, record, kind))
        .collect();
    Some(
        serde_json::json!({"f": f, "targets": v.targets, "places": best.run.at.special_places(), "kills": kills}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_runs_from_the_take_and_respects_the_wave_end() {
        let mut ends = vec![24, 48, 168];
        assert!(extend(&mut ends, 7, 209, 500));
        assert_eq!(ends.last(), Some(&229));
        let mut ends = vec![168];
        assert!(extend(&mut ends, 7, 209, 173));
        assert_eq!(ends, [173]);
        assert!(!extend(&mut ends, 55, 209, 173));
    }

    #[test]
    fn a_driver_a_pack_and_stationary_bosses_can_share_the_markers() {
        let q = [0.; 3];
        let eel = [15., 0., 2.];
        let pack = [8., 0., 6.];
        let stick = [8., 0., 1.];
        let stinger = [20., 0., 8.];
        let mark = |kind, p| Mark { kind, at: [p; 3] };
        // The driver goes on while the others stand
        let goes = [eel, [17., 0., 2.], [19., 0., 2.]];
        let targets = patterns(
            q,
            vec![
                mark(KIND_STINGER, stinger),
                mark(KIND_PILLAR, stick),
                Mark {
                    kind: KIND_EEL,
                    at: goes,
                },
                mark(KIND_CHUM, pack),
            ],
        );
        assert_eq!(targets[0], goes);
        assert!(targets.contains(&[goes[0], goes[1], pack]));
        assert!(targets.contains(&[pack, goes[1], goes[2]]));
        assert!(targets.contains(&[goes[0], pack, stick]));
        assert!(targets.contains(&[stinger; 3]));
        assert_eq!(
            crowd(&[[7., 0., 6.], [9., 0., 6.], [0., 0., 0.]], q),
            Some(pack)
        );
    }

    #[test]
    fn the_next_look_keeps_the_releases_and_charges_only_the_new_press() {
        use crate::world::{
            Tracker,
            testing::{player, row},
        };
        let brain = crate::brain::Brain::new(None);
        let mut me = player([0., 15.5, 0.]);
        me.special = 20014;
        let world = Tracker::default().see(&row(10, me, vec![])).unwrap();
        let fc = crate::danger::Forecast::new(&world);
        let judge = Judge::new(&brain, &world, &fc, &[], &[], 300);
        let volley = Volley {
            way: [0., 1.],
            targets: [[0., 15.5, 12.]; 3],
        };
        let press = press(volley);
        let mut r = judge.begin();
        let before = Stakes::of(&judge, &[], &r);
        let mut alike = r.clone();
        assert!(alike.at.start_special(&volley));
        assert_eq!(before.price(&alike), super::super::WEIGHTS.special);
        let hold = Part::hold(50, Gun::Comers);
        // The press goes to its end, whatever is late, and the feet are the next part's
        {
            let (first, rest) = carried_out(&judge, &mut r, &[press.clone(), hold.clone()], 1);
            assert_eq!(first, core::slice::from_ref(&press));
            assert_eq!(rest, core::slice::from_ref(&hold));
        }
        assert_eq!(r.t(), PRESS as i32);
        assert_eq!(r.at.special_spent(), 1);
        let after = Stakes::of(&judge, &[], &r);
        // New places for what is still in the hand cost nothing
        assert!(judge.push_to(&mut r, &press, 40));
        assert!(r.at.aims_special());
        assert_eq!(after.price(&r), 0.);
    }
}
