//! Ways to where the gun reaches a boss while it can be hurt, seeds of the tree. The moves go a
//! slice at a time and see a kill only once the shots land.

use super::{Act, End, Gun, HORIZON, Judge, Part, Running, Sequence};
use crate::brain::Brain;
use crate::danger::Forecast;
use crate::gun;
use crate::rollout::mind::{Mind, Scene};
use crate::rollout::parts::Stand;
use crate::sequences::{Choice, Ground, routes};
use crate::world::World;

/// How near a stand its way ends
const NEAR: f32 = 0.5;
/// The trigger is asked for so many frames before the body is bare
const READY: f32 = 8.0;
/// A stay with the gun on the boss no shorter than this
const LEAST: f32 = 24.0;
/// The kill given up for what a moment is worth: a third of it so many frames on ([`super::Weights`]' `disc`)
const FADES: f32 = 300.0;

/// The name of a way to a stand, or under a Lid, with nothing after it: the tree goes on from there
/// as from anywhere, and a slice keeps the best that began so ([`super::select`])
pub(super) const WAY: &str = "a way to a boss";
/// A way up a Fish Stick, kept in the slices the same way
pub(super) const UP: &str = "up a Fish Stick";
/// A way onto a Slammin' Lid that has slammed ([`rides`])
pub(super) const RIDE: &str = "onto a Lid";
/// The nearest egg home and the next ([`homes`])
pub(super) const HOME: &str = "an egg home";
/// The beginnings a slice keeps the best of whatever the rest have to show by then
pub(super) const KEPT: [&str; 5] = [WAY, UP, RIDE, HOME, OVER];
/// A way to a stand the Eel's driver passes ([`over_eel`])
pub(super) const OVER: &str = "over the Eel's way";

/// A stand from which the gun has the Eel's driver for some frames, before its head has come round to it: the place, and those frames from the look's row
#[derive(Clone, Copy, Debug)]
pub(super) struct Pass {
    pub at: [f32; 3],
    pub from: f32,
    pub till: f32,
    /// The share of its shots that land
    pub lands: f32,
    /// Its place in the table of ways ([`crate::threat::Ways::place`])
    pub place: Option<usize>,
}

/// The stands of the last looks by their rows
static PASSES: std::sync::Mutex<Vec<(u64, std::sync::Arc<Vec<Pass>>)>> =
    std::sync::Mutex::new(Vec::new());

/// The stands found by [`over_eel`] from a row, or from the last one before it that was asked: a
/// quicker look's rows are not. By its own row alone none of those looks, which have the hands,
/// knew of a stand, and a tree's way to one was worth to them what else came of it
pub(super) fn passes_at(f: u64) -> std::sync::Arc<Vec<Pass>> {
    let kept = PASSES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let of = kept
        .iter()
        .filter(|p| p.0 <= f && f - p.0 <= 40)
        .max_by_key(|p| p.0);
    let Some((at, passes)) = of else {
        return Default::default();
    };
    if *at == f {
        return passes.clone();
    }
    let gone = (f - at) as f32;
    let passes = passes.iter().map(|p| Pass {
        from: (p.from - gone).max(0.0),
        till: p.till - gone,
        ..*p
    });
    std::sync::Arc::new(passes.filter(|p| p.till > 0.0).collect())
}

/// The ways to the stands the Eel's driver passes with the feet there in time: of the ground's
/// places the best few, some units apart, by how much of its fire each has in its frames and when
pub(super) fn over_eel(
    brain: &mut Brain,
    w: &World,
    fc: &Forecast,
    ground: &Ground,
) -> Vec<Sequence> {
    /// The frames the fire takes, how far off a way there may be, the stands kept and how far apart, and those that are beginnings
    const FIRE: f32 = 140.0;
    /// An Eel to come out within so many frames is met on its way
    const AHEAD: i32 = 400;
    /// How far off a stand may be, frames of the way to it
    const WITHIN: f32 = 900.0;
    const MOST: usize = 10;
    const APART: f32 = 3.0;
    const WAYS: usize = 3;
    let mut stands: Vec<(f32, Pass)> = Vec::new();
    {
        let scene = Scene::new(brain, w, fc, &[], HORIZON);
        let mind = Mind::now(brain, &scene);
        let to_come = if fc.eel.is_none() {
            mind.next_eel(AHEAD)
        } else {
            None
        };
        let flood = match to_come {
            Some(e) => crate::navtable::loaded(w.stage)
                .and_then(|t| crate::rollout::EelFlood::new(t, e.at, w.tide)),
            None => mind.eel_flood(&scene),
        };
        let Some(flood) = flood else {
            return Vec::new();
        };
        let mut cells = std::collections::HashSet::new();
        for s in ground
            .spots
            .iter()
            .filter(|s| !s.shore && s.frames <= WITHIN)
        {
            let cell = s.at.map(|x| (x / 2.0).round() as i32);
            if !cells.insert(cell) {
                continue;
            }
            let Some((from, till, lands)) =
                mind.driver_passes(brain, &scene, &flood, s.at, to_come)
            else {
                continue;
            };
            let begins = from.max(s.frames);
            let share = ((till - begins) * lands / FIRE).min(1.0);
            if share > 0.2 {
                let worth = share * (-(begins + share * FIRE) / FADES).exp();
                let at = s.at;
                stands.push((
                    worth,
                    Pass {
                        at,
                        from,
                        till,
                        lands,
                        place: crate::threat::table().and_then(|t| t.place(at)),
                    },
                ));
            }
        }
    }
    stands.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut kept: Vec<Pass> = Vec::new();
    for (_, p) in stands {
        if kept.len() < MOST && kept.iter().all(|k| crate::geom::dist(k.at, p.at) >= APART) {
            kept.push(p);
        }
    }
    {
        let mut all = PASSES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !all.iter().any(|p| p.0 == w.f) {
            all.push((w.f, std::sync::Arc::new(kept.clone())));
            if all.len() > 4 {
                all.remove(0);
            }
        }
    }
    let mut out = Vec::new();
    for p in kept.iter().take(WAYS) {
        if crate::geom::flat(w.pos(), p.at) > NEAR {
            let ways = routes(brain, w, ground, w.pos(), p.at, NEAR, Gun::Meet);
            out.extend(ways.into_iter().map(|way| Sequence::new(OVER, way)));
        }
    }
    out
}

pub(super) fn homes(brain: &Brain, w: &World) -> Vec<Sequence> {
    const FAR: f32 = 24.0;
    const EACH: u32 = 300;
    let near = |e: &[f32; 3]| crate::geom::flat(*e, w.pos()) < FAR;
    if w.basket.is_none() || !(w.held > 0 || brain.eggs_lying(w).iter().any(near)) {
        return Vec::new();
    }
    let home = |gun: Gun| Part {
        act: Act::Eggs,
        gun,
        end: End {
            frames: EACH,
            banked: true,
            ..End::default()
        },
    };
    [Gun::Meet, Gun::Comers]
        .into_iter()
        .map(|gun| Sequence::new(HOME, vec![home(gun); 3]))
        .collect()
}

/// The share of a boss's HP that goes from a stand by the end, and when the last of it does
fn takes(s: &Stand, frames: f32) -> (f32, f32) {
    let from = s.opens.max(s.arrive);
    let till = s.shuts.min(frames);
    let need = s.hp / gun::shot_damage() * gun::shot_frames();
    let fire = (till - from).clamp(0.0, need);
    (fire / need.max(1.0), from + fire)
}

/// The stay at a stand: a squid's till just before the body is bare, then the gun on it
fn stay(s: &Stand, frames: f32, fire: f32) -> Vec<Part> {
    let mut parts = Vec::new();
    let wait = s.opens - s.arrive - READY;
    if wait >= 12.0 {
        parts.push(Part {
            act: Act::Hold,
            gun: Gun::Meet,
            end: End::frames(wait as u32),
        });
    }
    let left = frames - s.arrive.max(s.opens - READY);
    parts.push(Part {
        act: Act::Hold,
        gun: Gun::Boss(s.key).chose(Choice::First(s.key)),
        end: End {
            frames: fire.min(left).max(LEAST) as u32,
            dead: true,
            ..End::default()
        },
    });
    parts
}

/// The best stands against the bosses alive, each a way there and a stay with the gun on it: as
/// long as the kill takes, and two slices of it. The bosses the ways are looked for to, at the most
const MOST: usize = 12;

pub(super) fn ways(
    brain: &mut Brain,
    w: &World,
    fc: &Forecast,
    ground: &Ground,
    frames: i32,
) -> Vec<Sequence> {
    let most = MOST;
    if w.me.under_feet == crate::walls::AIR {
        return Vec::new();
    }
    let mut stands: Vec<(f32, Stand)> = {
        let shots = brain.bosses_with_bodies(w, fc);
        if shots.is_empty() {
            return Vec::new();
        }
        let scene = Scene::new(brain, w, fc, &[], HORIZON);
        let mut mind = Mind::now(brain, &scene);
        mind.hold_bosses(&shots, &[]);
        shots
            .iter()
            .flat_map(|(k, _)| mind.stands_against(brain, &scene, *k, &ground.spots, frames))
            .map(|s| {
                let (share, at) = takes(&s, frames as f32);
                (share * (-at / FADES).exp(), s)
            })
            .collect()
    };
    stands.retain(|(worth, _)| *worth > 0.02);
    stands.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = Vec::new();
    for (_, s) in stands {
        if out.len() >= most {
            break;
        }
        let mut way = Vec::new();
        let mut from = w.pos();
        for to in s.via.into_iter().chain([s.at]) {
            if crate::geom::flat(from, to) <= NEAR {
                continue;
            }
            // A way on from the first place is a straight one: the floods begin at the feet
            let part = if s.via.is_some() && to == s.at {
                vec![Part {
                    act: Act::Go(crate::sequences::Route {
                        to,
                        near: NEAR,
                        points: vec![from, to],
                        frames: crate::geom::flat(from, to) / crate::brain::SWIM,
                    }),
                    gun: Gun::Meet,
                    end: End {
                        frames: (crate::geom::flat(from, to) / crate::brain::SWIM * 1.5) as u32 + 6,
                        arrived: true,
                        ..End::default()
                    },
                }]
            } else {
                let ways = routes(brain, w, ground, from, to, NEAR, Gun::Meet);
                // Over the enemy's ink the way is painted ahead: a Fish Stick stands in a ring of
                // it, and 7.6 to a stand by one were waded in more than 168 frames, 225 HP gone
                let painted = ways
                    .iter()
                    .position(|w| w.iter().any(|p| p.gun == Gun::PaintAhead));
                match ways.into_iter().nth(painted.unwrap_or(0)) {
                    Some(parts) => parts,
                    None => {
                        way.clear();
                        from = to;
                        break;
                    }
                }
            };
            way.extend(part);
            from = to;
        }
        if from != s.at && crate::geom::flat(from, s.at) > NEAR {
            continue;
        }
        // As far as under the Lid, whose way out the tree finds
        let part = match s.via {
            Some(via) => way
                .iter()
                .position(|p| matches!(&p.act, Act::Go(r) if crate::geom::flat(r.to, via) <= NEAR))
                .map_or(0, |k| k + 1),
            None => way.len(),
        };
        if part > 0 {
            out.push(Sequence::new(WAY, way[..part].to_vec()));
        }
        let need = s.hp / gun::shot_damage() * gun::shot_frames() + READY;
        for fire in [need, 48.0] {
            let mut parts = way.clone();
            parts.extend(stay(&s, frames as f32, fire));
            out.push(Sequence::new("a stand against a boss", parts));
            if need <= 48.0 {
                break;
            }
        }
    }
    out
}

/// The gun on a Lid's pilot from its top as long as it takes: 14 shots, 78 frames from the first to
/// the last, and the aim's way there
const ON_TOP: u32 = 120;
/// Places to jump from round it, how far off its axis, and the ways taken
const ROUND: usize = 12;
const OFF: [f32; 2] = [6.0, 7.4];
const RIDES: usize = 4;
/// How much lower and higher than the Lid's point a jump onto it begins
const LEVEL: [f32; 2] = [-1.1, 2.5];
/// Its point over the ground it lands on, the highest under its rim (0.86 to 0.99)
const LANDED: f32 = 0.9;

/// A way, the wait till a Lid is down, the jump onto it as it lands and the gun on its pilot from there
fn onto(way: &[Part], key: crate::goals::Key, axis: [f32; 3], wait: f32) -> Sequence {
    let mut parts = way.to_vec();
    // The feet come down on it some 34 frames after the jump begins, which is as it lands then and not before
    let wait = wait - crate::lidtop::LEAP_FLIES + 8.0;
    if wait >= 4.0 {
        parts.push(Part {
            act: Act::Hold,
            gun: Gun::Meet,
            end: End::frames(wait as u32),
        });
    }
    parts.push(Part {
        act: Act::Leap { to: axis },
        gun: Gun::Boss(key).chose(Choice::First(key)),
        end: End::frames(90),
    });
    parts.push(Part {
        act: Act::Hold,
        gun: Gun::Boss(key).chose(Choice::First(key)),
        end: End {
            frames: ON_TOP,
            dead: true,
            ..End::default()
        },
    });
    Sequence::new(RIDE, parts)
}

/// How high a Lid's point is once it is down where it is now: on the highest of the ground under its rim
fn lands_at(brain: &Brain, pos: [f32; 3], state: u8) -> Option<f32> {
    if state == crate::bosslaw::LID_DOWN {
        return Some(pos[1]);
    }
    let nav = brain.nav.as_ref()?;
    (0..=8)
        .filter_map(|k| {
            let r = if k == 0 { 0.0 } else { 3.5 };
            let a = k as f32 * core::f32::consts::FRAC_PI_4;
            nav.grid
                .ground(pos[0] + a.cos() * r, pos[1] + 0.5, pos[2] + a.sin() * r)
        })
        .max_by(f32::total_cmp)
        .map(|y| y + LANDED)
}

/// The jumps onto the Slammin' Lids a run has down, or down by the time the feet come down on them
pub(super) fn leaps_at(judge: &Judge, run: &Running) -> Vec<Part> {
    use crate::bosslaw::{LID_CHARGE, LID_DOWN, LID_FALL, LID_WAIT};
    if run.at.in_air() || run.at.aboard() {
        return Vec::new();
    }
    let q = run.at.q();
    run.at
        .lids()
        .filter(|(_, at, state, age)| {
            crate::geom::flat(*at, q) <= crate::lidtop::LEAP_FROM[1] + 1.0
                && match *state {
                    LID_DOWN => true,
                    LID_FALL => true,
                    LID_CHARGE => *age >= 24.0,
                    LID_WAIT => *age <= 8.0,
                    _ => false,
                }
                && lands_at(
                    judge.brain(),
                    *at,
                    if *state == LID_WAIT { LID_DOWN } else { *state },
                )
                .is_some_and(|down| jumps_from(q, *at, down))
        })
        .map(|(key, at, ..)| Part {
            act: Act::Leap { to: at },
            gun: Gun::Boss(key).chose(Choice::First(key)),
            end: End::frames(75),
        })
        .collect()
}

/// Whether a jump from a place comes down on a Lid with its point at a height
fn jumps_from(q: [f32; 3], lid: [f32; 3], down: f32) -> bool {
    let [near, far] = crate::lidtop::LEAP_FROM;
    (near..=far).contains(&crate::geom::flat(lid, q))
        && (LEVEL[0]..=LEVEL[1]).contains(&(q[1] - down))
}

/// How far off its axis the feet set a hovering Lid off (its trigger is 4.5), and the frames it
/// takes from there to the ground (a charge of 40 and a fall of 14)
const UNDER: f32 = 4.2;

/// A way under a Lid cut where it first comes near enough to set it off, and that place
fn to_the_trigger(way: &mut Vec<Part>, from: [f32; 3], axis: [f32; 3]) -> Option<[f32; 3]> {
    const STEP: f32 = 0.25;
    let mut p = from;
    for k in 0..way.len() {
        match &mut way[k].act {
            Act::Go(r) => {
                let all: f32 = core::iter::once(&p)
                    .chain(&r.points)
                    .zip(&r.points)
                    .map(|(a, b)| crate::geom::flat(*a, *b))
                    .sum();
                let mut gone = 0.0;
                for i in 0..r.points.len() {
                    let to = r.points[i];
                    let len = crate::geom::flat(p, to);
                    for n in 0..=(len / STEP) as i32 {
                        let s = (n as f32 * STEP / len.max(0.01)).min(1.0);
                        let q: [f32; 3] = core::array::from_fn(|x| p[x] + (to[x] - p[x]) * s);
                        if crate::geom::flat(q, axis) <= UNDER && q[1] < axis[1] - 2.0 {
                            let share = (gone + len * s) / all.max(0.01);
                            r.points.truncate(i);
                            r.points.push(q);
                            r.to = q;
                            r.frames *= share;
                            way[k].end.frames = (way[k].end.frames as f32 * share) as u32 + 6;
                            way.truncate(k + 1);
                            return Some(q);
                        }
                    }
                    gone += len;
                    p = to;
                }
            }
            Act::Climb { up, .. } => p = up.top,
            _ => {}
        }
    }
    None
}

/// Under a Lid that hovers, out from under it on a side its top can be jumped onto from, and up there as it lands
fn lures(brain: &mut Brain, w: &World, ground: &Ground, s: &crate::world::Foe) -> Vec<Sequence> {
    let axis = s.pos;
    let mut under: Vec<[f32; 3]> = Vec::new();
    for q in &ground.spots {
        if crate::geom::flat(q.at, axis) <= UNDER
            && !q.up
            && !q.shore
            && q.at[1] < axis[1] - 2.0
            && under.iter().all(|u| crate::geom::flat(*u, q.at) >= UNDER)
        {
            under.push(q.at);
        }
        if under.len() >= 2 {
            break;
        }
    }
    let mut out = Vec::new();
    let ways: Vec<Vec<Part>> = under
        .into_iter()
        .flat_map(|at| {
            let mut ways = routes(brain, w, ground, w.pos(), at, NEAR, Gun::Meet);
            // The shortest, and the one painted ahead where there is one
            let painted = ways
                .iter()
                .position(|w| w.iter().any(|p| p.gun == Gun::PaintAhead));
            if let Some(k) = painted.filter(|k| *k > 1) {
                ways.swap(1, k);
            }
            ways.truncate(if painted.is_some() { 2 } else { 1 });
            ways
        })
        .collect();
    for mut way in ways {
        if to_the_trigger(&mut way, w.pos(), axis).is_none() {
            continue;
        }
        // From there the tree has the way out and the jump, with whatever stands about by then
        out.push(Sequence::new(RIDE, way));
    }
    out
}

/// Onto the Slammin' Lids that are down or coming down, and the gun on the pilot from up there ([`crate::lidtop`])
pub(super) fn rides(brain: &mut Brain, w: &World, ground: &Ground) -> Vec<Sequence> {
    use crate::bosslaw::{
        LID_CHARGE, LID_DOWN, LID_FALL, LID_LINEAR, LID_STANDBY, LID_STANDBY_START,
    };
    let from = w.pos();
    let mut out = Vec::new();
    // In the jump onto one the feet come down on it
    if brain.leaping(w) {
        let near = w
            .foes
            .iter()
            .filter(|s| s.raw.kind == crate::world::KIND_LID && s.alive())
            .min_by(|a, b| {
                crate::geom::flat(a.pos, from).total_cmp(&crate::geom::flat(b.pos, from))
            });
        out.extend(near.map(|s| onto(&[], s.key(), s.pos, 0.0)));
        return out;
    }
    if w.me.under_feet == crate::walls::AIR {
        return out;
    }
    for s in w
        .foes
        .iter()
        .filter(|s| s.raw.kind == crate::world::KIND_LID && s.alive())
    {
        let age = if s.raw.state_time.is_finite() {
            s.raw.state_time
        } else {
            0.0
        };
        if crate::lidtop::stands_on(s.pos, from) {
            let mut seq = onto(&[], s.key(), s.pos, 0.0);
            seq.parts.remove(0);
            out.push(seq);
            continue;
        }
        // The frames till it is down, and till its rim has gone up out of a jump's reach
        let (lands, leaves) = match s.raw.behaviour_state {
            LID_DOWN => (0.0, 108.0 - age),
            LID_FALL => (14.0 - age, 122.0 - age),
            LID_CHARGE => (54.0 - age, 162.0 - age),
            LID_LINEAR | LID_STANDBY_START | LID_STANDBY => {
                out.extend(lures(brain, w, ground, s));
                continue;
            }
            _ => continue,
        };
        let Some(down) = lands_at(brain, s.pos, s.raw.behaviour_state) else {
            continue;
        };
        if jumps_from(from, s.pos, down) {
            out.push(onto(&[], s.key(), s.pos, lands));
        }
        let mut at: Vec<(f32, [f32; 3])> = Vec::new();
        for r in OFF {
            for k in 0..ROUND {
                let a = k as f32 * core::f32::consts::TAU / ROUND as f32;
                let (x, z) = (s.pos[0] + a.cos() * r, s.pos[2] + a.sin() * r);
                let Some(nav) = brain.nav.as_ref() else {
                    continue;
                };
                let Some(y) = nav.grid.ground(x, down + LEVEL[1], z) else {
                    continue;
                };
                let q = [x, y, z];
                if jumps_from(q, s.pos, down) && !nav.is_shore(x, z) && nav.reachable(q) {
                    at.push((crate::geom::flat(q, from), q));
                }
            }
        }
        at.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut ways = 0;
        for (_, q) in at {
            if ways >= RIDES {
                break;
            }
            let Some(way) = routes(brain, w, ground, from, q, NEAR, Gun::Meet)
                .into_iter()
                .next()
            else {
                continue;
            };
            let takes: f32 = way
                .iter()
                .map(|p| match &p.act {
                    Act::Go(r) => r.frames,
                    Act::Climb { frames, .. } => *frames,
                    _ => 0.0,
                })
                .sum();
            if takes + crate::lidtop::LEAP_FLIES > leaves {
                continue;
            }
            ways += 1;
            out.push(onto(&way, s.key(), s.pos, lands - takes));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A quicker look's row has the stands of the tree's before it, as much nearer in time, and none of one long gone
    #[test]
    fn a_row_between_two_trees_knows_the_stands_of_the_last() {
        let f = 9_000_000_000;
        let pass = Pass {
            at: [1.0, 2.0, 3.0],
            from: 5.0,
            till: 30.0,
            lands: 0.8,
            place: None,
        };
        PASSES
            .lock()
            .unwrap()
            .push((f, std::sync::Arc::new(vec![pass])));
        let told = |f| {
            passes_at(f)
                .iter()
                .map(|p| (p.from, p.till))
                .collect::<Vec<_>>()
        };
        assert_eq!(told(f), [(5.0, 30.0)]);
        assert_eq!(told(f + 9), [(0.0, 21.0)]);
        assert!(told(f + 31).is_empty() && told(f + 60).is_empty() && told(f - 1).is_empty());
    }
}
