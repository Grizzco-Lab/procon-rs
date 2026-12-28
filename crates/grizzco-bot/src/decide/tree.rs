//! The search over primitives: short moves of the feet and the gun pushed one after the other on
//! the mind's own state, the best of each slice of time going on, to a common horizon.
//!
//! A slice keeps one node for each cell of the ground and first move, so that what is kept apart
//! is where the feet get to and what they do now.

use super::HORIZON;
use crate::brain::{Brain, Proposal};
use crate::danger::Forecast;
use crate::geom::flat;
use crate::goals::Goal;
use crate::judge::{Drift, Running};
use crate::judge::{Judge, Verdict};
use crate::sequences::{Act, End, Gun, Part, Sequence};
use crate::walls::Up;
use crate::world::{World, is_lesser};

mod kills;
mod strike;

/// The name its sequences have
pub(crate) const NAME: &str = "a way found by the tree";
/// Where the slices end, frames from the run's start: each a step of the run's own, and past the
/// last every [`LATE_SLICE`] frames
const SLICES: [i32; 9] = [24, 48, 72, 96, 132, 168, 216, 264, 300];
const LATE_SLICE: i32 = 54;
/// How many of the slices have all the ways of [`WAYS`], the later ones every other
const FINE_SLICES: usize = 4;
const WAYS: usize = 16;
const OUT_OF_ONE: usize = 2;
/// The cell of the ground a slice keeps one node of, and the level's; and the finer cells of a
/// third of its nodes
const CELL: f32 = 1.5;
const FINE_CELL: f32 = 0.5;
/// The rings round the root that the slices keep a node of each eighth of
const RING: f32 = 7.0;
const LEVEL: f32 = 1.0;
/// How soon a chase that ends has to end to be as bad as half a death and more, frames
const TRAPPED: f32 = 400.0;
/// Frames to spare for the way out from under a strike under which a node is given up
pub(super) const DOOMED: f32 = 18.0;
/// How near a wall's foot is for its climb to be a move, how far apart their tops, and how many
const WALL_NEAR: f32 = 4.0;
const TOPS_APART: f32 = 2.0;
const CLIMBS: usize = 3;
/// A second set at the root can reach another face by the map. Approaches to the same top share its slot.
const HELD_TOPS: usize = 2 * CLIMBS;
/// The tank and the HP under which a rest is a move
const REST_UNDER: f32 = 0.7;
const HEAL_UNDER: f32 = 900.0;

/// How wide and how far
#[derive(Clone, Copy, Debug)]
pub(crate) struct Size {
    pub width: usize,
    pub frames: i32,
    /// A quicker look's: past the first moves only [`few_moves`], in fewer worlds
    pub quick: bool,
}

/// The slices' ends up to a frame
pub(crate) fn slices(frames: i32) -> Vec<i32> {
    let last = SLICES[SLICES.len() - 1];
    SLICES
        .into_iter()
        .chain((1..).map(|k| last + k * LATE_SLICE))
        .take_while(|t| *t <= frames)
        .collect()
}

/// A run got to a slice's end
#[derive(Clone)]
pub(crate) struct Node {
    pub run: Box<Running>,
    pub parts: Vec<Part>,
    /// Which of the first moves it began with
    first: usize,
    /// It goes on as before to begin with
    kept: bool,
    /// The name of the seed it began as, none for the moves'
    seed: &'static str,
    score: f32,
}

/// The tree as it grew: the moves pushed and their frames, the nodes that went on from each slice and how many of the last live
#[derive(Default)]
pub(crate) struct Grown {
    pub frames: u64,
    pub pushed: u32,
    pub alive: Vec<u32>,
    /// What going on as before comes to from here: its score, till when, its HP there and its [`Running::fate`]
    pub held: Option<(f32, i32, f32, f32)>,
}

/// The search grown from a share of the root's moves, each seed with whether it goes on
fn grow_in(
    judge: &Judge,
    goals: &[Goal],
    root: Running,
    seeds: &[(Sequence, bool)],
    ends: &[i32],
    wide: (usize, bool),
    share: (usize, usize),
) -> (Vec<Node>, Grown) {
    grow_of(judge, goals, root, seeds, ends, wide, share, None)
}

/// [`grow_in`], the root's moves those given in the place of all there are
#[allow(clippy::too_many_arguments)]
fn grow_of(
    judge: &Judge,
    goals: &[Goal],
    root: Running,
    seeds: &[(Sequence, bool)],
    ends: &[i32],
    (width, quick): (usize, bool),
    share: (usize, usize),
    only: Option<&[Part]>,
) -> (Vec<Node>, Grown) {
    let mut found = Grown::default();
    let Some(&end) = ends.last() else {
        return (Vec::new(), found);
    };
    let stakes = Stakes::of(judge, goals, &root);
    let score = |run: &Running| score(judge, run, &stakes);
    // The slices' nodes, the first the root's
    let mut slices: Vec<Vec<Node>> = (0..=ends.len()).map(|_| Vec::new()).collect();
    // A seed or a climb that stops between the last two slices still needs a move to the end.
    let slice_of = |t: i32| {
        let next = ends.partition_point(|e| *e < t) + 1;
        if t < end {
            next.min(ends.len() - 1)
        } else {
            ends.len()
        }
    };
    let mut root = root;
    root.wary = true;
    root.risk = 0.0;
    root.fate = 0.0;
    slices[0].push(Node {
        run: Box::new(root.clone()),
        parts: Vec::new(),
        first: usize::MAX,
        kept: false,
        seed: "",
        score: 0.0,
    });
    let mut firsts = 0;
    let programs: Vec<&[Part]> = seeds.iter().map(|s| &s.0.parts[..]).collect();
    let mut begun = Begun::of(&programs);
    // The run that dies the latest: what there is where every one dies; of each first move
    let mut dying: Vec<Node> = Vec::new();
    for (i, (seq, goes_on)) in seeds.iter().enumerate() {
        let (run, _, done) = begun.run(judge, &root, i, end);
        let parts = seq.parts[..done].to_vec();
        found.frames += (run.t() - root.t()).max(0) as u64;
        found.pushed += 1;
        if run.t() <= root.t() {
            continue;
        }
        if *goes_on {
            found.held = Some((score(&run), run.t(), run.at.hp(), run.fate));
        }
        let node = Node {
            score: score(&run) + more(*goes_on),
            kept: *goes_on,
            seed: seq.name,
            parts,
            first: firsts,
            run: Box::new(run),
        };
        if node.run.alive() {
            firsts += 1;
            slices[slice_of(node.run.t())].push(node);
        } else {
            dies(&mut dying, node);
        }
    }
    for k in 0..ends.len() {
        let till = ends[k];
        let level = core::mem::take(&mut slices[k]);
        let kept = if k == 0 {
            level
        } else {
            select(level, width, root.at.q())
        };
        found.alive.push(kept.len() as u32);
        for (rank, node) in kept.into_iter().enumerate() {
            // A run past this slice's end already, its last part a long one, waits for its own
            if node.run.t() >= till {
                slices[k + 1].push(node);
                continue;
            }
            let all = if let Some(only) = only.filter(|_| node.first == usize::MAX) {
                only.to_vec()
            } else if quick && k > 0 {
                let frames = till - node.run.t();
                let mut all = few_moves(judge, &node.run, frames);
                all.extend(ways_on(node.parts.last(), frames));
                all
            } else {
                moves(judge, &node.run, till - node.run.t(), k < FINE_SLICES)
            };
            // A thread's share of the first moves, every other way of them to another
            let (one, of) = if node.first == usize::MAX {
                share
            } else {
                (0, 1)
            };
            // At the root, all six ways to paint. In later slices spread
            // them over the beam, keeping the heading of a burst under way.
            let mut way = 0;
            for part in all.into_iter().skip(one).step_by(of.max(1)) {
                if node.first != usize::MAX && matches!(part.gun, Gun::Ring(_)) {
                    let take = match node.parts.last() {
                        Some(p) if p.gun == part.gun => p.act == part.act,
                        _ => way == (rank + share.0) % 6,
                    };
                    way = (way + 1) % 6;
                    if !take {
                        continue;
                    }
                }
                if let Gun::Ring(key) = part.gun
                    && !node.run.at.ring_in(key, till)
                {
                    continue;
                }
                let mut run = node.run.clone();
                let from = run.t();
                let goes_on = judge.push_to(&mut run, &part, end);
                found.pushed += 1;
                found.frames += (run.t() - from).max(0) as u64;
                if run.t() <= from {
                    continue;
                }
                let first = if node.first == usize::MAX {
                    firsts += 1;
                    firsts - 1
                } else {
                    node.first
                };
                let mut parts = node.parts.clone();
                join(&mut parts, part);
                if !goes_on {
                    dies(
                        &mut dying,
                        Node {
                            score: score(&run),
                            kept: node.kept,
                            seed: node.seed,
                            run,
                            parts,
                            first,
                        },
                    );
                    continue;
                }
                let at = slice_of(run.t()).max(k + 1);
                slices[at].push(Node {
                    score: score(&run) + more(node.kept),
                    kept: node.kept,
                    seed: node.seed,
                    run,
                    parts,
                    first,
                });
            }
        }
    }
    let mut leaves = core::mem::take(&mut slices[ends.len()]);
    found.alive.push(leaves.len() as u32);
    leaves.sort_by(|a, b| b.score.total_cmp(&a.score));
    if leaves.is_empty() {
        dying.sort_by_key(|n| -n.run.t());
        leaves = dying;
    }
    (leaves, found)
}

/// The map's ways out from the feet ([`crate::sequences::Enumerator::ways_out`], its drops over a
/// Step from the Eel), seeds of the tree: with the Eel after them the feet need the way round a
/// corner some hundred frames before moves of a slice each find it.
pub(crate) fn ways_out(
    brain: &mut Brain,
    w: &World,
    fc: &Forecast,
    frames: i32,
    world: Option<(&Judge, &Running)>,
) -> Vec<Sequence> {
    let ink = world.is_some() || brain.paint.reading_fresh() || !brain.kept_strips.is_empty();
    let ground = crate::sequences::Ground::new(brain, w, fc);
    let mut seeds = Vec::new();
    {
        let mut e = crate::sequences::Enumerator {
            brain,
            w,
            fc,
            ground: &ground,
        };
        let mut ways = e.ways_out();
        ways.extend(e.step_drops());
        seeds.extend(
            ways.into_iter()
                .map(|parts| Sequence::new("a way out by the map", parts)),
        );
    }
    if ink {
        seeds.extend(held_ways(brain, w, &ground, frames, world));
    }
    seeds.extend(kills::ways(brain, w, fc, &ground, frames));
    seeds.extend(kills::rides(brain, w, &ground));
    seeds.extend(kills::homes(brain, w));
    seeds.extend(kills::over_eel(brain, w, fc, &ground));
    seeds
}

/// The map's ways to held strips and up, ending as soon as the feet land. From there the same moves and guns as anywhere else.
/// Use the swim's reach as a bound. The judge runs the actual path, including the slower ground, the bodies on it and the jump.
pub(super) fn held_ways(
    brain: &mut Brain,
    w: &World,
    ground: &crate::sequences::Ground,
    frames: i32,
    world: Option<(&Judge, &Running)>,
) -> Vec<Sequence> {
    let Some(nav) = brain.nav.as_ref() else {
        return Vec::new();
    };
    let frames = frames.min(horizon(w)).max(0);
    let from = w.pos();
    let reach = frames as f32 * crate::brain::SWIM;
    let mut faces = nav.wall_faces(from, reach, crate::nav::JUMP_UP, false);
    faces.sort_by(|a, b| flat(a.0, from).total_cmp(&flat(b.0, from)));
    let mut tops = Vec::new();
    let mut ways = Vec::new();
    for (base, top) in faces {
        if tops.len() >= HELD_TOPS {
            break;
        }
        let up = Up::step(base, top);
        // Exclude a top beyond even a straight swim and a fully painted climb before asking the atlas.
        let swim = frames - crate::wall_ink::Climb::new(up, base, true).frames();
        if tops.iter().any(|&t| crate::geom::dist(t, top) < TOPS_APART)
            || closed(brain, &up, w.f)
            || flat(base, from) > swim as f32 * crate::brain::SWIM
        {
            continue;
        }
        // In see=all the judge keeps the world's opening map and its shots. The projected rows have no later ink journal.
        let strip = match world {
            Some((judge, run)) => judge.wall_ink(run, &up),
            None => crate::wall_ink::in_run(&brain.paint, &up, &brain.kept_strips),
        };
        if !strip.held() {
            continue;
        }
        let rise = strip.frames();
        let approach = (frames as f32 - rise) * crate::brain::SWIM;
        // In that case the last free cell is one back along the normal. Keep the real foot and lip
        // for both the atlas and the hands.
        let back = [2.0 * base[0] - top[0], base[1], 2.0 * base[2] - top[2]];
        for to in [base, back] {
            if to == back
                && !brain.nav.as_ref().is_some_and(|n| {
                    n.grid
                        .ground(to[0], to[1], to[2])
                        .is_some_and(|y| (y - base[1]).abs() <= crate::nav::STEP)
                })
            {
                break;
            }
            let start = ways.len();
            let paths = crate::sequences::routes(
                brain,
                w,
                ground,
                from,
                to,
                crate::judge::PHASE_THERE,
                Gun::Meet,
            );
            for mut path in paths {
                let [walk] = path.as_slice() else { continue };
                let Act::Go(route) = &walk.act else { continue };
                let length = route
                    .points
                    .windows(2)
                    .map(|p| flat(p[0], p[1]))
                    .sum::<f32>();
                if length > approach || (route.to[1] - base[1]).abs() > 1.0 {
                    continue;
                }
                path.push(climb_part(up, rise));
                ways.push(Sequence::new("up a wall in our ink", path));
            }
            if ways.len() > start {
                tops.push(top);
                break;
            }
        }
    }
    ways
}

/// What a thread of the receding horizon is asked
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ask {
    pub size: Size,
    /// The frames of the program under way that will have been carried out when the answer is taken
    pub late: u32,
    /// Its share of the first moves and the seeds: which of how many
    pub share: (usize, usize),
    /// The row it is made of
    pub f: u64,
}

/// A thread's best program from a row, the frames the program under way still has the hands for in it
pub(crate) struct Program {
    pub seq: Sequence,
    pub verdict: Verdict,
    pub track: Vec<crate::judge::Sample>,
    pub score: f32,
    /// It goes on as before to begin with
    pub kept: bool,
    pub said: serde_json::Value,
    pub others: Vec<Vec<Part>>,
}

/// A running wave may have less than a single ordinary judge step left.
pub(crate) fn horizon(w: &World) -> i32 {
    if w.timer > 0 {
        w.timer.min(HORIZON)
    } else {
        HORIZON
    }
}

/// The live looks and the gym's compare the same set of moves at the same clock. A thrower's
/// first slices only show the lost gun and the price of the pouch. Branch from complete routes
/// so we do not prune the throws before their markers open.
fn grow_program(
    judge: &Judge,
    goals: &[Goal],
    root: &Running,
    seeds: &[(Sequence, bool)],
    size: Size,
    share: (usize, usize),
) -> (Vec<Node>, Grown, Option<i32>) {
    let mut ends = remaining(root.since, root.t(), size.frames, judge.horizon());
    let can = root.alive()
        && (root.at.can_special(judge.scene()) || root.at.aims_special())
        && strike::extend(
            &mut ends,
            root.t(),
            root.at.special_opens(2),
            judge.horizon(),
        );
    let wide = (size.width, size.quick);
    let (mut leaves, mut grown) = grow_in(judge, goals, root.clone(), seeds, &ends, wide, share);
    let end = ends.last().copied();
    if size.quick {
        return (leaves, grown, end);
    }
    if can && let Some(end) = end {
        strike::add(judge, goals, root, end, &mut leaves, &mut grown);
    }
    (leaves, grown, end)
}

/// A swim gone on with in a quicker look, the same way and an eighth to either side: past its first
/// 24 frames it had none but walks with the gun, so that a way out longer than that was only what a
/// tree had found
fn ways_on(last: Option<&Part>, frames: i32) -> Vec<Part> {
    let on = true;
    let Some(Act::Run([x, z])) = last.filter(|_| on).map(|p| &p.act) else {
        return Vec::new();
    };
    let a = z.atan2(*x);
    [0.0, 1.0, -1.0]
        .into_iter()
        .map(|k| {
            let a = a + k * core::f32::consts::FRAC_PI_4;
            Part::run([a.cos(), a.sin()], frames.max(1) as u32, Gun::Meet)
        })
        .collect()
}

/// The moves a run is gone on with by: a stay and a way off with the gun on what comes, a stay on each of the first bosses it can hurt, four
/// ways to run and the tank
fn few_moves(judge: &Judge, run: &Running, frames: i32) -> Vec<Part> {
    let part = |act: Act, gun: Gun| Part {
        act,
        gun,
        end: End::frames(frames.max(1) as u32),
    };
    let mut out = vec![part(Act::Hold, Gun::Comers), part(Act::Flee, Gun::Comers)];
    for &k in run.at.hurtable(judge.brain(), judge.scene()).iter().take(2) {
        let gun = Gun::Comers.chose(crate::sequences::Choice::First(k));
        out.push(part(Act::Hold, gun));
    }
    if run.at.ink() < REST_UNDER {
        out.push(part(Act::Flee, Gun::Meet));
    }
    out.extend(kills::leaps_at(judge, run));
    if !run.at.aboard() {
        for j in 0..4 {
            let a = j as f32 * core::f32::consts::FRAC_PI_2;
            out.push(part(Act::Run([a.cos(), a.sin()]), Gun::Comers));
        }
    }
    out
}

/// The best program of a thread's share: from where the program under way (`rest`) will have the feet, that program going on, the last full
/// look's (`pool`) and the tree's moves
#[allow(clippy::too_many_arguments)]
pub(crate) fn program(
    brain: &Brain,
    w: &World,
    fc: &Forecast,
    all: &[Proposal],
    goals: &[Goal],
    rest: &[Part],
    pool: &[Sequence],
    ask: Ask,
) -> Option<Program> {
    steady(ask.size.quick);
    if let Some(net) = crate::judge::gym::live() {
        let judge = Judge::new(brain, w, fc, all, goals, horizon(w).max(net.horizon()));
        return Some(net.look(brain, &judge, w, rest, ask));
    }
    let judge = Judge::new(brain, w, fc, all, goals, horizon(w));
    let mut root = judge.begin();
    let (mut parts, mut after) = carried_out(&judge, &mut root, rest, ask.late);
    let mut split = !after.is_empty() && parts.len() + after.len() > rest.len();
    // The program under way at its end before the next is there: what there is from here
    if !root.alive() {
        root = judge.begin();
        (parts, after, split) = (Vec::new(), Vec::new(), false);
    }
    let (one, of) = ask.share;
    let mut seeds: Vec<(Sequence, bool)> = Vec::new();
    if one == 0 && !after.is_empty() {
        seeds.push((Sequence::new(NAME, after), true));
    }
    seeds.extend(
        pool.iter()
            .filter(|s| climbable(&judge, &root, s))
            .skip(one)
            .step_by(of.max(1))
            .map(|s| (s.clone(), false)),
    );
    let (mut leaves, grown, end) = grow_program(&judge, goals, &root, &seeds, ask.size, ask.share);
    let judged = judged_in(&judge, goals, &root, &mut leaves, ask.size, w.f as u32);
    let worth = worth_of(leaves.first(), judged, 0);
    let others = others(&leaves, &parts);
    // What going on as before comes to, whether it is the best or not
    let as_before = leaves.iter().find(|n| n.kept).map(|n| {
        serde_json::json!([
            n.score,
            n.run.alive(),
            n.run.at.hp(),
            n.run.t(),
            judge
                .verdict(&n.run)
                .hits
                .iter()
                .map(|h| (h.at, h.takes))
                .collect::<Vec<_>>()
        ])
    });
    let best = leaves.into_iter().next()?;
    let end = end.map(|e| e.max(best.run.t()));
    let special = strike::report(&judge, &root, &best);
    let lives = best.run.alive();
    let take = parts.len();
    parts.extend(best.parts);
    let mut seq = Sequence::new(NAME, parts);
    let (mut verdict, mut track) = judge.tracked(&seq, end);
    let mut said = serde_json::json!({
        "alive": grown.alive, "pushed": grown.pushed, "score": best.score, "lives": lives,
        "hp": best.run.at.hp(), "fate": best.run.fate, "till": best.run.t(), "worlds": judged, "held": grown.held,
    });
    if let Some(v) = as_before {
        said["as_before"] = v;
    }
    said["seed"] = best.seed.into();
    if let Some(use_now) = special {
        said["special"] = use_now;
    }
    // Replay the step boundary the tree actually took. Only then restore
    // an interrupted incumbent's single event and deadline for the hands.
    if best.kept && split {
        rejoin(&mut seq.parts, take);
        if verdict.part_ends.len() > take {
            verdict.part_ends.remove(take - 1);
        }
        for sample in &mut track {
            if sample.part >= take {
                sample.part -= 1;
            }
        }
    }
    Some(Program {
        seq,
        verdict,
        track,
        score: worth,
        kept: best.kept,
        said,
        others,
    })
}

/// One more run that dies: the latest death is kept
fn dies(dying: &mut Vec<Node>, node: Node) {
    match dying.first_mut() {
        Some(n) if n.run.t() >= node.run.t() => {}
        Some(n) => *n = node,
        None => dying.push(node),
    }
}

/// What the shares' best are chosen by: the mean of the worlds where they were judged in some, else the score; one that dies after every
/// one that lives, the later death first
fn worth_of(best: Option<&Node>, judged: Option<(f32, f32)>, t0: i32) -> f32 {
    match (best, judged) {
        (Some(n), Some((_, mean))) if n.run.alive() => mean,
        (Some(n), None) if n.run.alive() => n.score,
        (Some(n), _) => -1000.0 + (n.run.t() - t0) as f32,
        (None, _) => f32::MIN,
    }
}

/// The tree's best runs are run again in several worlds, the feet and the foes a little off in each
#[derive(Clone, Copy)]
struct Worlds {
    k: usize,
    m: usize,
    feet: f32,
    off: f32,
    drift: f32,
}

impl Worlds {
    /// The noise of a look's `i`th world, a run's foes put off their places by it
    fn noise(&self, judge: &Judge, r: &mut Running, seed: u32, i: usize) -> Box<Drift> {
        let seed = seed.wrapping_mul(0x9e37_79b9) ^ (i as u32 + 1).wrapping_mul(0x85eb_ca6b);
        let noise = Drift::new(self.drift, seed).with_feet(self.feet);
        Box::new(noise.from(judge.brain(), &mut r.at, self.off))
    }
}

/// A look's best runs in its worlds
fn judged_in(
    judge: &Judge,
    goals: &[Goal],
    root: &Running,
    leaves: &mut Vec<Node>,
    size: Size,
    seed: u32,
) -> Option<(f32, f32)> {
    if size.quick {
        hold(leaves);
        Some(in_worlds(judge, goals, root, leaves, QUICK_WORLDS, seed))
    } else {
        Some(in_all_worlds(judge, goals, root, leaves, WORLDS, seed))
    }
}

/// The worlds a full look's best programs are run in, a quick look's, and how many the last two are judged in
const WORLDS: Worlds = Worlds {
    k: 6,
    m: 4,
    feet: 0.3,
    off: 0.2,
    drift: 0.015,
};
const QUICK_WORLDS: Worlds = Worlds {
    k: 3,
    m: 4,
    ..WORLDS
};
const FINAL_WORLDS: usize = 12;

/// What goes on as before is never lost on the way to the worlds
fn hold(leaves: &mut [Node]) {
    if let Some(i) = leaves.iter().position(|n| n.kept).filter(|i| *i > 1) {
        leaves[1..=i].rotate_right(1);
    }
}

/// [`in_worlds`], then the winner and what follows it, judged in worlds of their own
fn in_all_worlds(
    judge: &Judge,
    goals: &[Goal],
    root: &Running,
    leaves: &mut Vec<Node>,
    of: Worlds,
    seed: u32,
) -> (f32, f32) {
    if leaves.is_empty() {
        return in_worlds(judge, goals, root, leaves, of, seed);
    }
    hold(leaves);
    in_worlds(judge, goals, root, leaves, of, seed);
    hold(leaves);
    let of = Worlds {
        k: 2,
        m: FINAL_WORLDS,
        ..of
    };
    let mut after = leaves.split_off(leaves.len().min(2));
    let judged = in_worlds(judge, goals, root, leaves, of, seed ^ 0x5bd1_e995);
    leaves.append(&mut after);
    judged
}

/// What going on as before is worth over a program of the same score, eggs, and what it is worth to a quick look
const KEEP: f32 = 0.8;
const QUICK_KEEP: f32 = 2.8;

std::thread_local! {
    /// What the look under way has going on as before worth ([`steady`])
    static KEPT_MORE: core::cell::Cell<f32> = const { core::cell::Cell::new(KEEP) };
}

fn steady(quick: bool) {
    KEPT_MORE.set(if quick { QUICK_KEEP } else { KEEP });
}

/// What a program that goes on as before is worth over its score
fn more(kept: bool) -> f32 {
    if kept { KEPT_MORE.get() } else { 0.0 }
}

/// How many programs of a share's besides its best are told ([`others`])
const OTHERS: usize = 2;

/// The next best programs of a share that live, whole from the row, for the quicker looks to choose
/// among till the next
fn others(leaves: &[Node], first: &[Part]) -> Vec<Vec<Part>> {
    leaves
        .iter()
        .skip(1)
        .filter(|n| n.run.alive())
        .take(OTHERS)
        .map(|n| first.iter().chain(&n.parts).cloned().collect())
        .collect()
}

/// So many parts, the run after them, whether it lives and the parts it had
type Kept = (usize, Option<(Running, bool, usize)>);

/// Programs that go from one place, each run from where the one before it with the most parts in common at the beginning had got to after them
#[derive(Clone)]
struct Begun<'a> {
    programs: &'a [&'a [Part]],
    /// For each the one before it that begins the most like it, and in how many parts
    alike: Vec<(usize, usize)>,
    /// Each one's runs after as many parts as a later one goes on from: those parts, the run, whether it lives and the parts it had
    kept: Vec<Vec<Kept>>,
}

impl<'a> Begun<'a> {
    fn of(programs: &'a [&'a [Part]]) -> Self {
        let common = |a: &[Part], b: &[Part]| a.iter().zip(b).take_while(|(a, b)| a == b).count();
        let mut kept = vec![Vec::new(); programs.len()];
        let mut alike = Vec::with_capacity(programs.len());
        for (i, program) in programs.iter().enumerate() {
            // The first of those: it came through the place itself
            let most = (0..i)
                .map(|j| (common(programs[j], program), core::cmp::Reverse(j)))
                .max();
            let (parts, j) = most.map_or((0, 0), |(parts, j)| (parts, j.0));
            if parts > 0 && kept[j].iter().all(|k: &(usize, _)| k.0 != parts) {
                kept[j].push((parts, None));
            }
            alike.push((j, parts));
        }
        Self {
            programs,
            alike,
            kept,
        }
    }

    /// The `i`th run from the root till a frame, those before it run already: where it got to, whether it lives, and how many of its parts it had
    fn run(
        &mut self,
        judge: &Judge,
        root: &Running,
        i: usize,
        until: i32,
    ) -> (Running, bool, usize) {
        let (j, parts) = self.alike[i];
        let had = self.kept[j].iter().find(|k| k.0 == parts);
        let (mut run, mut lives, mut done) = had
            .and_then(|k| k.1.clone())
            .unwrap_or_else(|| (root.clone(), true, 0));
        loop {
            let over = !lives || run.t() >= until || done == self.programs[i].len();
            for (parts, at) in &mut self.kept[i] {
                if *parts == done || (over && *parts > done) {
                    *at = Some((run.clone(), lives, done));
                }
            }
            if over {
                return (run, lives, done);
            }
            lives = judge.push_to(&mut run, &self.programs[i][done], until);
            done += 1;
        }
    }
}

/// The best `k` runs of different beginnings run again in `m` worlds whose foes go off the mind's forecast, the same worlds for each, and
/// put in the order of what they come to there on the average, a death at the worth of one: the first's share alive and that mean
fn in_worlds(
    judge: &Judge,
    goals: &[Goal],
    root: &Running,
    leaves: &mut Vec<Node>,
    of: Worlds,
    seed: u32,
) -> (f32, f32) {
    let Worlds { k, m, .. } = of;
    let stakes = Stakes::of(judge, goals, root);
    let mut roots = Vec::with_capacity(m);
    for i in 0..m {
        let mut r = root.clone();
        r.drift = Some(of.noise(judge, &mut r, seed, i));
        r.risk = 0.0;
        r.fate = 0.0;
        r.wary = true;
        roots.push(r);
    }
    let mut picked: Vec<Node> = Vec::new();
    let mut of: Vec<usize> = Vec::new();
    // Save one place in the noisy reruns for the best of the opposite decision. A stack of
    // nearly identical routes should not decide whether to keep a pouch before the reruns.
    if k > 2 && !leaves.is_empty() && root.at.can_special(judge.scene()) {
        let first = leaves[0].run.at.special_spent();
        if let Some(i) = leaves
            .iter()
            .position(|n| n.run.at.special_spent() != first)
        {
            leaves[1..=i].rotate_right(1);
        }
    }
    for n in leaves.drain(..) {
        if picked.len() < k && of.iter().filter(|f| **f == n.first).count() < OUT_OF_ONE {
            of.push(n.first);
            picked.push(n);
        }
    }
    // Stop a long seed at the same frame as in the tree. Reaching the wave's end alive is a success.
    let until = picked
        .iter()
        .map(|n| n.run.t())
        .max()
        .unwrap_or(root.t())
        .min(judge.horizon());
    let end = (until - root.t()).max(1) as f32;
    let comparing = picked
        .iter()
        .any(|n| n.run.at.special_spent() > stakes.spent);
    let programs: Vec<Vec<Part>> = picked.iter().map(|n| n.parts.clone()).collect();
    let programs: Vec<&[Part]> = programs.iter().map(|p| &p[..]).collect();
    let mut begun = vec![Begun::of(&programs); roots.len()];
    let mut judged: Vec<(f32, f32, Node)> = picked
        .into_iter()
        .enumerate()
        .map(|(i, n)| {
            let (mut sum, mut lived) = (0.0, 0.0);
            for (r, begun) in roots.iter().zip(&mut begun) {
                let (mut run, mut lives, _) = begun.run(judge, r, i, until);
                if comparing && lives && run.t() < until {
                    let hold = Part::hold((until - run.t()) as u32, Gun::Comers);
                    lives = judge.push_to(&mut run, &hold, until);
                }
                sum += if lives {
                    lived += 1.0;
                    score(judge, &run, &stakes)
                } else {
                    stakes.banked(&run) - WEIGHTS.dying(judge, &run)
                        + (run.t() - root.t()) as f32 / end
                        - stakes.price(&run)
                };
            }
            let m = m.max(1) as f32;
            let on = more(n.kept);
            (sum / m + on, lived / m, n)
        })
        .collect();
    judged.sort_by(|a, b| b.0.total_cmp(&a.0));
    let said = judged.first().map_or((0.0, 0.0), |j| (j.1, j.0));
    leaves.extend(judged.into_iter().map(|j| j.2));
    said
}

/// The frames of fire at a boss whose kill the mind has no shots of
const UNKNOWN: f32 = 400.0;

/// The bosses to kill, each with what its kill is worth to a node
fn kill_of(g: &Goal) -> (crate::goals::Key, f32) {
    let w = WEIGHTS;
    let more = if g.kind == crate::world::KIND_EEL {
        w.eel / w.boss.max(0.1)
    } else {
        0.0
    };
    let of = if g.kind == crate::world::KIND_SNATCHER {
        w.snatch
    } else {
        1.0
    };
    (g.key, (1.0 + g.eggs + more) * of)
}

/// The bosses there are for a run, its row's alive and those come out in it, with their kinds
pub(super) fn bosses_of(judge: &Judge, run: &Running) -> Vec<(crate::goals::Key, u8)> {
    let mut out: Vec<(crate::goals::Key, u8)> = judge
        .world()
        .foes
        .iter()
        .filter(|s| s.alive() && !is_lesser(s.raw.kind))
        .map(|s| (s.key(), s.raw.kind))
        .collect();
    for a in &run.at.arrivals {
        if !out.iter().any(|b| b.0 == a.key) {
            out.push((a.key, a.goal.kind));
        }
    }
    out
}

/// What there is to gain from a look's root on: a look of the gym's from the state it carries on had the kills and eggs of the whole job in its
/// score, which the chance to live goes over, and so more to lose than the look of a row has
struct Stakes {
    /// The bosses alive, each with its kill's worth, the share of it still to go and the frames of fire that is
    kills: Vec<(crate::goals::Key, f32, f32, f32)>,
    eggs: usize,
    /// How many of the next eggs the quota still wants
    wants: usize,
    spent: u8,
    at: i32,
    from: i32,
    /// Where the Eel's driver passes ([`Weights::driver`])
    passes: std::sync::Arc<Vec<kills::Pass>>,
}

impl Stakes {
    fn of(judge: &Judge, goals: &[Goal], root: &Running) -> Self {
        let dead = root.at.bosses_dead();
        let come = root.at.arrivals.iter().map(|a| a.goal.as_ref());
        let mut kills: Vec<(crate::goals::Key, f32, f32, f32)> = Vec::new();
        for (key, worth) in goals.iter().chain(come).map(kill_of) {
            let left = judge.left_of(root, key);
            if left > 0.0 && !dead.iter().any(|d| d.0 == key) && !kills.iter().any(|k| k.0 == key) {
                kills.push((key, worth, left, root.at.boss_left(key).unwrap_or(UNKNOWN)));
            }
        }
        Self {
            kills,
            eggs: root.banks().len(),
            wants: usize::try_from(judge.world().quota - judge.world().team_banked)
                .unwrap_or(0)
                .saturating_sub(root.banks().len()),
            spent: root.at.special_spent(),
            at: root.at.t(),
            from: root.since,
            passes: kills::passes_at(judge.row_f() + root.since.max(0) as u64),
        }
    }

    /// What a gain at a frame counts of one at once (`disc`)
    fn told(&self, t: i32) -> f32 {
        (-((t - self.from).max(0) as f32) / WEIGHTS.disc).exp()
    }

    /// The eggs a run banked since
    fn banked(&self, run: &Running) -> f32 {
        run.banks()[self.eggs.min(run.banks().len())..]
            .iter()
            .map(|t| self.told(*t))
            .sum()
    }

    /// The pouches a run spent. Once paid it is sunk, including during the carried throws and the wait for impact.
    fn used(&self, run: &Running) -> f32 {
        f32::from(run.at.special_spent().saturating_sub(self.spent))
    }

    fn price(&self, run: &Running) -> f32 {
        self.price_by(&WEIGHTS, run)
    }

    fn price_by(&self, w: &Weights, run: &Running) -> f32 {
        self.used(run) * w.special
    }
}

/// What of the program under way is carried out before the next one's first frame: its first
/// frames, and a climb or special begun in them to its end. The feet half up a wall have no other
/// way than on: a program that took them off it left the mind's feet in the wall for good
pub(crate) fn carried_out(
    judge: &Judge,
    root: &mut Running,
    rest: &[Part],
    late: u32,
) -> (Vec<Part>, Vec<Part>) {
    let take = root.t().saturating_add_unsigned(late).min(judge.horizon());
    let mut first = Vec::new();
    root.wary = true;
    for (i, part) in rest.iter().enumerate() {
        let from = root.t();
        let volley = matches!(part.act, Act::Special(_));
        if from >= take && !(volley && root.at.special_active()) {
            return (first, rest[i..].to_vec());
        }
        // A timeout is only an upper bound. An arrival, kill or deposit
        // leaves time in the prefix for the following part.
        let climb = matches!(
            part.act,
            Act::Climb { .. } | Act::Column { up: true, .. } | Act::Leap { .. }
        );
        let until = if climb || volley {
            judge.horizon()
        } else {
            take
        };
        let finished = judge.carry_to(root, part, until);
        let mut carried = part.clone();
        if !climb && !volley && !finished {
            carried.end.frames = carried.end.frames.min((until - from) as u32);
        }
        first.push(carried);
        if !finished {
            let mut after = rest[i..].to_vec();
            after[0].end.frames = part.end.frames.saturating_sub((root.t() - from) as u32);
            return (first, after);
        }
    }
    if !rest.is_empty() && root.alive() && root.t() < take {
        let wait = Part::hold((take - root.t()) as u32, Gun::Comers);
        judge.push_to(root, &wait, take);
        first.push(wait);
    }
    (first, Vec::new())
}

/// Reassemble only the two pieces of a part we actually split. A new move
/// starts a new judge step even when its direction and gun happen to agree.
fn rejoin(parts: &mut Vec<Part>, take: usize) {
    let rest = parts.remove(take);
    parts[take - 1].end.frames += rest.end.frames;
}

/// Include a short last slice even when the wave ends before the first regular one.
fn remaining(start: i32, from: i32, frames: i32, horizon: i32) -> Vec<i32> {
    let end = start.saturating_add(frames).min(horizon);
    let mut ends: Vec<_> = slices(end - start)
        .into_iter()
        .map(|t| start + t)
        .filter(|t| *t >= from + 12 && *t < end)
        .collect();
    if end > from {
        ends.push(end);
    }
    ends
}

/// A program's first frames and what is after them
pub(crate) fn cut(parts: &[Part], frames: u32) -> (Vec<Part>, Vec<Part>) {
    let (mut first, mut after) = (Vec::new(), Vec::new());
    let mut left = frames;
    for part in parts {
        if left == 0 {
            after.push(part.clone());
        } else if part.end.frames <= left {
            left -= part.end.frames;
            first.push(part.clone());
        } else {
            let mut now = part.clone();
            now.end.frames = left;
            first.push(now);
            let mut then = part.clone();
            then.end.frames -= left;
            after.push(then);
            left = 0;
        }
    }
    (first, after)
}

/// A held strip goes straight up even where the hands stood painting the bare face. Otherwise keep
/// the earlier rule: a low wall, or a face the hands stayed up on at least half the time.
fn goes_up(up: &Up, held: bool) -> bool {
    const LOW: f32 = 2.2;
    held || up.top[1] - up.base[1] <= LOW
}

/// A recent failure leaves its top on the drive's list and its foot blocked on the workers' maps.
fn closed(brain: &Brain, up: &Up, f: u64) -> bool {
    brain.wall_left(up.top, f)
        || brain
            .nav
            .as_ref()
            .is_some_and(|nav| nav.blocked_at(up.base, f) || nav.blocked_at(up.top, f))
}

/// Whether the hands can carry a sequence out as far as its walls go
fn climbable(judge: &Judge, root: &Running, seq: &Sequence) -> bool {
    seq.parts.iter().all(|p| match &p.act {
        Act::Climb { up, .. } => {
            !(closed(judge.brain(), up, judge.row_f()))
                && goes_up(up, judge.wall_ink(root, up).held())
        }
        _ => true,
    })
}

fn climb_part(up: Up, frames: f32) -> Part {
    Part {
        act: Act::Climb { up, frames },
        gun: Gun::Meet,
        end: End {
            frames: (frames * 1.8 + 40.0) as u32,
            arrived: true,
            ..End::default()
        },
    }
}

/// The walls near a node, held strips first, then those admitted by the live record. Within each group the nearest first. Check the ink
/// before thinning the tops: a neighbouring strip that needs paint must not hide one that goes straight up.
fn climbs_at(judge: &Judge, run: &Running) -> Vec<Part> {
    let Some(nav) = judge.brain().nav.as_ref() else {
        return Vec::new();
    };
    let q = run.at.q();
    let mut walls = nav.walls_near(q, WALL_NEAR, crate::nav::JUMP_UP);
    walls.sort_by(|a, b| flat(a.0, q).total_cmp(&flat(b.0, q)));
    let mut out = Vec::new();
    let mut tops = Vec::new();
    let mut add = |(base, top), held_only| {
        let up = Up::step(base, top);
        if tops.len() >= CLIMBS
            || tops.iter().any(|&t| crate::geom::dist(t, top) < TOPS_APART)
            || (closed(judge.brain(), &up, judge.row_f()))
        {
            return;
        }
        let strip = Some(judge.wall_ink(run, &up));
        let held = strip.as_ref().is_some_and(|s| s.held());
        if (held_only && !held) || !goes_up(&up, held) {
            return;
        }
        tops.push(top);
        let height = top[1] - base[1];
        let frames = strip.map_or_else(
            || crate::walls::paint_frames_about(height) + height / crate::walls::SWIM_UP,
            |s| s.frames(),
        );
        out.push(climb_part(up, frames));
    };
    {
        let mut faces = nav.wall_faces(q, WALL_NEAR, crate::nav::JUMP_UP, false);
        faces.retain(|(base, _)| (base[1] - q[1]).abs() <= 1.0);
        faces.sort_by(|a, b| flat(a.0, q).total_cmp(&flat(b.0, q)));
        for face in faces {
            add(face, true);
        }
    }
    for face in walls {
        add(face, false);
    }
    out
}

/// A part after the others: the last one longer where it is the same move
fn join(parts: &mut Vec<Part>, part: Part) {
    if let Some(last) = parts.last_mut()
        && last.act == part.act
        && last.gun == part.gun
        && last.end == End::frames(last.end.frames)
        && part.end == End::frames(part.end.frames)
    {
        last.end.frames += part.end.frames;
        return;
    }
    parts.push(part);
}

/// The moves there are from a node for so many frames
fn moves(judge: &Judge, run: &Running, frames: i32, fine: bool) -> Vec<Part> {
    let frames = frames.max(1) as u32;
    let mut out = Vec::new();
    let part = |act: Act, gun: Gun| Part {
        act,
        gun,
        end: End::frames(frames),
    };
    let ways = if fine { WAYS } else { WAYS / 2 };
    // On the enemy's ink the feet wade at a third of a swim: a way out of it is painted ahead
    let wades = run.at.on_enemy_ink(judge.brain(), judge.scene());
    for k in 0..ways {
        let a = k as f32 * core::f32::consts::TAU / ways as f32;
        let way = [a.cos(), a.sin()];
        out.push(part(Act::Run(way), Gun::Meet));
        if k % 2 == 0 {
            out.push(part(Act::Run(way), Gun::Comers));
            if wades || (run.at.lane_open(judge.brain(), judge.scene(), way)) {
                out.push(part(Act::Run(way), Gun::PaintAhead));
            }
        }
    }
    out.push(part(Act::Hold, Gun::Comers));
    out.push(part(Act::Flee, Gun::Meet));
    out.push(part(Act::Flee, Gun::Comers));
    if run.at.ink() < REST_UNDER || run.at.hp() < HEAL_UNDER {
        out.push(part(Act::Refill, Gun::Meet));
    }
    out.push(part(Act::Eggs, Gun::Meet));
    out.push(part(Act::Eggs, Gun::Comers));
    if !run.at.in_air() {
        out.extend(climbs_at(judge, run));
        out.extend(kills::leaps_at(judge, run));
        // The gun goes to the first of the bosses it can hurt by their dues, and after a lesser it is on; any of them may be the one to kill now
        let bare = run.at.hurtable(judge.brain(), judge.scene());
        for &k in bare.iter().take(3) {
            let gun = Gun::Comers.chose(crate::sequences::Choice::First(k));
            out.push(part(Act::Hold, gun));
            for j in 0..4 {
                let a = j as f32 * core::f32::consts::FRAC_PI_2;
                out.push(part(Act::Run([a.cos(), a.sin()]), gun));
            }
        }
        for (i, &k) in bare.iter().take(3).enumerate() {
            let gun = Gun::Boss(k).chose(crate::sequences::Choice::First(k));
            out.push(part(Act::Hold, gun));
            for j in (0..4).filter(|_| i == 0) {
                let a = j as f32 * core::f32::consts::FRAC_PI_2;
                out.push(part(Act::Run([a.cos(), a.sin()]), gun));
            }
        }
    }
    // Append so the other first moves keep their shares.
    for (key, _) in run.at.rings() {
        let gun = Gun::Ring(key);
        out.push(part(Act::Hold, gun));
        out.push(part(Act::Flee, gun));
        for j in 0..4 {
            let a = j as f32 * core::f32::consts::FRAC_PI_2;
            out.push(part(Act::Run([a.cos(), a.sin()]), gun));
        }
    }
    out
}

/// What the parts of a node's score weigh
#[derive(Clone, Copy, Debug)]
struct Weights {
    /// Opportunity cost of spending one of the job's two pouches, in eggs.
    special: f32,
    /// The HP gone, its square, and the risk of the way, eggs a whole tank of HP
    lost: f32,
    low: f32,
    risk: f32,
    /// An empty tank at the end, eggs, less as it is nearer 0.4. At 0.4 of an egg nothing had the
    /// feet fill it
    ink: f32,
    /// A whole tank at the end, eggs, however full it is
    tank: f32,
    /// Each lesser by the feet at the end, the Eel's head there
    crowd: f32,
    head: f32,
    /// A boss's kill; one still to kill with the feet by it, a share of that; and each second it lives, eggs
    boss: f32,
    /// What the Eel's is worth more, eggs: with it dead the feet are hardly ever caught
    eel: f32,
    /// The feet by the boss they are the nearest to, whatever is left of it
    by: f32,
    /// The Eel alive by when its driver passes a stand the feet can be at by then, a share of what
    /// its kill and its eggs count ([`driver_passes`]). Nothing within a run's 168 frames says that
    /// a stand over its way is worth going up to before it comes
    driver: f32,
    /// What a kill or an egg counts falls to a third in so many frames, 0 not at all
    disc: f32,
    /// A Snatcher's kill, a share of what a boss's comes to by its eggs. Three shots gave back an egg that lay again for the next one, and had 8% of
    /// the hands' frames
    snatch: f32,
    /// The ground round the feet at the end all ours, and as much less than nothing all the enemy's ([`crate::rollout::mind::Mind::turf`])
    turf: f32,
    /// An egg banked, what all the rest is for (delivering eggs is the goal, the lessers are
    /// constraints)
    egg: f32,
    /// The eggs not home at a run's end, each by when it can be at the soonest from there
    /// ([`owed`]), a share of what one banked then counts
    owed: f32,
    /// The chance to die where the Eel has the feet in the end, at once
    trap: f32,
    /// The frames in which a stand over the Eel's way is worth a third of it, the look's own discount without ([`driver_passes`])
    pass: f32,
    /// The wave's quota met ([`quota_met`])
    quota: f32,
    /// The frames in which what is owed is worth a third of it, none for the look's own discount and [`owed`]'s
    lag: f32,
    /// A death, eggs
    death: f32,
    /// What one costs over that at the wave's end with the quota home, eggs, from nothing [`LAST`] frames before it: the waves to come are lost with it,
    /// and what lives so long mostly lives it out
    end: f32,
}

/// The frames before the wave's end over which a death comes to cost [`Weights::end`] more
const LAST: f32 = 1800.0;

impl Weights {
    /// What a death costs a run where it has got to
    fn dying(&self, judge: &Judge, run: &Running) -> f32 {
        let w = judge.world();
        if w.quota <= 0 || w.team_banked < w.quota {
            return self.death;
        }
        let left = (w.timer - run.t()).max(0) as f32;
        self.death + self.end * (1.0 - left / LAST).max(0.0)
    }
}

const WEIGHTS: Weights = Weights {
    special: 3.0,
    lost: 0.5,
    low: 2.5,
    risk: 4.0,
    ink: 5.5,
    tank: 0.7,
    crowd: 0.1,
    head: 1.2,
    boss: 1.0,
    eel: 12.0,
    by: 1.2,
    driver: 2.0,
    disc: 300.0,
    snatch: 0.15,
    turf: 0.5,
    egg: 4.0,
    owed: 1.0,
    trap: 0.9,
    pass: 900.0,
    quota: 16.0,
    lag: 400.0,
    death: 8.0,
    end: 16.0,
};

/// What a run has come to and what stands around it, in eggs, for which nodes go on: no value of a plan
fn score(judge: &Judge, run: &Running, stakes: &Stakes) -> f32 {
    let s = score_by(&WEIGHTS, judge, run, stakes);
    // No number would sort as the best of all
    if s.is_nan() { f32::MIN } else { s }
}

/// The frames till each egg in hand and the nearest that lie can be home, one after another from where the run has the feet, and whether it lies
fn trips(judge: &Judge, run: &Running) -> Vec<(f32, bool)> {
    /// Units a frame there and back, and how many of the nearest
    const PACE: f32 = 0.1;
    const NEAREST: usize = 3;
    let at = &run.at;
    let Some(home) = judge.world().basket else {
        return Vec::new();
    };
    let mut from = at.q();
    let mut later = 0.0;
    let mut out = Vec::with_capacity(NEAREST + 1);
    if at.holding() {
        later = flat(home, from) / PACE;
        out.push((later, false));
        from = home;
    }
    // There from one place and home; another level's is a way round
    let way = |from: [f32; 3], e: [f32; 3]| {
        (flat(e, from) + 2.0 * (e[1] - from[1]).abs() + flat(e, home)) / PACE
    };
    let mut lie = judge.lying(run);
    for _ in 0..NEAREST {
        let soonest = |a: &usize, b: &usize| way(from, lie[*a]).total_cmp(&way(from, lie[*b]));
        let Some(k) = (0..lie.len()).min_by(soonest) else {
            break;
        };
        later += way(from, lie.swap_remove(k));
        out.push((later, true));
        from = home;
    }
    out
}

/// What the eggs not home at a run's end count of as many banked at the root: the one on the back
/// once the feet have gone home, then those that lie, the nearest first, each a way there and home
/// again, less for a Snatcher having it before them
fn owed(stakes: &Stakes, run: &Running, trips: &[(f32, bool)]) -> f32 {
    /// The frames in which two of three that lie are gone
    const LIE: f32 = 600.0;
    let at = &run.at;
    // With `lag` what is owed is discounted by the eggs' own losses and the feet's, and not by the
    // look's hurry too: by both an egg by the basket's side, 260 frames there and back, was a sixth
    // of its worth, and six of them lay there from the 12th second to the 33rd with the feet 35
    // off, on their way to a stand in the west
    let lag = WEIGHTS.lag;
    let told = |later: f32, lies: bool| {
        if lag > 0.0 {
            stakes.told(at.t()) * (-later / lag).exp()
        } else {
            let left = if lies { (-later / LIE).exp() } else { 1.0 };
            stakes.told(at.t() + later as i32) * left
        }
    };
    trips.iter().map(|(later, lies)| told(*later, *lies)).sum()
}

/// The chance that the wave's quota is met, by what of it is still wanted at a run's end, the
/// frames left then and the eggs under way ([`trips`]), less what it is at the look's root
fn quota_met(judge: &Judge, run: &Running, stakes: &Stakes, trips: &[(f32, bool)]) -> f32 {
    if stakes.wants == 0 {
        return 0.0;
    }
    let left = |t: i32| (judge.world().timer - t).max(0) as f32;
    let banked = run.banks().len().saturating_sub(stakes.eggs);
    let end = left(run.t());
    let met = |more: usize| quota_chance(stakes.wants.saturating_sub(banked + more), end);
    let mut sum = met(0);
    let mut had = 1.0;
    let lag = WEIGHTS.lag;
    for (k, (later, _)) in trips.iter().enumerate() {
        had *= if *later < end {
            (-later / lag).exp()
        } else {
            0.0
        };
        sum += had * (met(k + 1) - met(k));
    }
    sum - quota_chance(stakes.wants, left(stakes.at))
}

/// The chance of so many eggs more in the frames left
fn quota_chance(wants: usize, left: f32) -> f32 {
    /// The eggs still to come with 0, 10, 20... seconds left, on the average
    const COME: [f32; 10] = [0.0, 0.05, 0.25, 0.25, 0.74, 0.9, 1.7, 3.4, 4.9, 6.2];
    let k = (left / 600.0).clamp(0.0, COME.len() as f32 - 1.001);
    let i = k as usize;
    let come = COME[i] + (COME[i + 1] - COME[i]) * (k - i as f32);
    let mut term = (-come).exp();
    let mut fewer = 0.0;
    for n in 0..wants {
        fewer += term;
        term *= come / (n + 1) as f32;
    }
    (1.0 - fewer).max(0.0)
}

/// The frames of fire a whole Eel takes: 14 shots
const EEL_FIRE: f32 = 84.0;

/// What the Eel's driver passing a stand ([`kills::Pass`]) counts to feet that go there from where a run leaves them: its kill's worth and its eggs' for the
/// share of the fire it has yet to take (`left`, frames) that goes off in time, by when it would be dead; the best of the stands
fn driver_passes(
    w: &Weights,
    judge: &Judge,
    run: &Running,
    stakes: &Stakes,
    (worth, left): (f32, f32),
) -> f32 {
    /// The share of the frames in reach that the gun is on it, what the feet go a frame on the way
    /// there, and the frames a unit up takes
    const ON_IT: f32 = 0.75;
    const PACE: f32 = 0.1;
    const UP: f32 = 40.0;
    const NEAR_BY: f32 = 9.0;
    /// With so many frames to spare they are there in time every other time, and how that goes by
    /// them
    const LATE: f32 = 60.0;
    const LATE_BY: f32 = 40.0;
    let q = run.at.q();
    let home = judge.world().basket;
    let now = (run.t() - stakes.from) as f32;
    let ways = crate::threat::table().map(|t| (t, t.place(q)));
    let of = |p: &kills::Pass| {
        // As the crow flies and up its side from near by, else by the ways what walks has there ([`crate::threat`])
        let off = flat(p.at, q);
        let up = (p.at[1] - q[1] - 1.2).max(0.0) * UP;
        let straight = (off - 1.0).max(0.0) / PACE + up;
        let there = now
            + match ways.map(|(t, here)| t.between(here, p.place, q, p.at)) {
                Some(way) if off > NEAR_BY => (way / PACE).max(straight).min(3.0 * straight),
                _ => straight,
            };
        let from = p.from.max(there);
        let takes = left.max(12.0) / ON_IT / p.lands.max(0.1);
        let share = ((p.till - from) / takes).min(1.0);
        if share <= 0.0 {
            return 0.0;
        }
        // The later the feet would be there of the last frame the fire can begin at, the likelier something holds them up on the way
        let spare = p.till - takes.min(p.till - p.from) - there;
        let share = share / (1.0 + (-(spare - LATE) / LATE_BY).exp());
        let dead = stakes.from + (from + takes * share) as i32;
        let far = home.map_or(0.0, |b| flat(b, p.at)) / 0.1;
        // By a look's own hurry a driver that passes in 12 seconds is worth a tenth, and the feet
        // were 25 off when it did
        let told = |t: i32| (-((t - stakes.from).max(0) as f32) / w.pass).exp();
        // Its three eggs, fetched one after the other
        let eggs: f32 = (0..3)
            .map(|i| told(dead + ((2 * i + 1) as f32 * far) as i32))
            .sum();
        share * (worth * told(dead) + w.egg * w.owed * eggs)
    };
    stakes.passes.iter().map(of).fold(0.0, f32::max)
}

fn score_by(w: &Weights, judge: &Judge, run: &Running, stakes: &Stakes) -> f32 {
    let at = &run.at;
    let q = at.q();
    let mut s = w.egg * stakes.banked(run);
    let trips = trips(judge, run);
    s += w.owed * w.egg * owed(stakes, run, &trips)
        + w.quota * quota_met(judge, run, stakes, &trips);
    let dead = at.bosses_dead();
    // What came out since the root; one dead before it is nothing to gain
    let extra = at
        .arrivals
        .iter()
        .filter(|a| a.came >= stakes.from && !stakes.kills.iter().any(|k| k.0 == a.key))
        .map(|a| kill_of(&a.goal))
        .map(|(key, worth)| {
            let all = at.shot_of(key).map_or(UNKNOWN, |b| b.frames());
            (key, worth, 1.0, all)
        });
    let mut by = 0.0f32;
    let kinds = bosses_of(judge, run);
    let eel = kinds
        .iter()
        .find(|b| b.1 == crate::world::KIND_EEL)
        .map(|b| b.0);
    for (key, worth, had, fire) in stakes.kills.iter().copied().chain(extra) {
        let whole = (worth / 4.0).min(1.0);
        let worth = worth * w.boss;
        let mut left = (judge.left_of(run, key) / had).min(1.0);
        left *= 1. - at.ring_credit(key);
        let till = dead.iter().find(|d| d.0 == key).map_or(at.t(), |d| d.1);
        // By its likely death from here, in the place of the share of its HP gone and the feet near it
        s += worth * (1.0 - left) * stakes.told(till);
        if left > 0.0
            && let Some(at) = judge.boss_place(run, key)
        {
            let near = (1.0 - (flat(at, q) - 8.0).max(0.0) / 40.0).max(0.0);
            by = by.max(whole * near);
        }
        if left > 0.0 && eel == Some(key) {
            s += w.driver * driver_passes(w, judge, run, stakes, (worth * left, fire * left));
        }
    }
    // One yet to come out has its stands already
    if eel.is_none() && !stakes.passes.is_empty() {
        let whole = (4.0 * w.boss + w.eel, EEL_FIRE);
        s += w.driver * driver_passes(w, judge, run, stakes, whole);
    }
    s += w.by * by;
    // A column can kill a boss for which the gun has no kill goal. The judge still drops
    // its three eggs. Give that kill the same credit, once and only after this look's root.
    if !at.special_kills().is_empty() {
        for &(key, t, _) in &dead {
            if t > stakes.at
                && !stakes.kills.iter().any(|k| k.0 == key)
                && !at.arrivals.iter().any(|a| a.goal.key == key)
                && let Some((kind, _)) = at.special_drop(key)
            {
                let more = if kind == crate::world::KIND_EEL {
                    w.eel
                } else {
                    0.0
                };
                s += (4.0 * w.boss + more) * stakes.told(t);
            }
        }
    }
    let lost = 1.0 - (at.hp() / 1000.0).clamp(0.0, 1.0);
    s -= w.lost * lost + w.low * lost * lost + w.risk * run.risk / 1000.0;
    // What stands at the foot of a Fish Stick, or round a Slammin' Lid, is no crowd to feet on its top
    let perched = judge.brain().top_under(q).is_some() || at.aboard();
    for c in at
        .comers()
        .filter(|c| is_lesser(c.kind) && c.hp > 0.0 && !perched)
    {
        let off = flat(c.pos, q);
        s -= w.crowd * (1.0 - off / 9.0).max(0.0);
    }
    if let Some(off) = head_off(judge, run) {
        s -= w.head * (1.0 - off / 14.0).max(0.0);
    }
    s -= w.ink * (1.0 - at.ink() / 0.4).max(0.0);
    s += w.tank * at.ink();
    s += w.turf * at.turf(judge.brain(), judge.scene());
    // With too little time left to be out from under a strike it is as good as dead: by what it has got done alone, the nodes that stay
    // under one filled the slices, and the ones on their way out were none of them when it landed
    let doomed = at
        .to_spare(judge.scene())
        .is_some_and(|spare| spare < DOOMED);
    // Where its head has the feet in the end whatever they do, they have so long to find another way or to kill it
    let trapped = at
        .eel_head()
        .and_then(|(head, _)| crate::pursuit::table()?.caught_in(q, head))
        .map_or(0.0, |left| w.trap * (-(left / TRAPPED)).exp());
    let lives = (-run.fate - crate::judge::heals_by(at.hp())).exp()
        * if doomed { 0.1 } else { 1.0 }
        * (1.0 - trapped);
    lives * s - (1.0 - lives) * w.dying(judge, run) - stakes.price_by(w, run)
}

/// How far off the Eel's head is by its way to the feet: under the edge of a platform it is 10 s away
fn head_off(judge: &Judge, run: &Running) -> Option<f32> {
    let (head, off) = run.at.eel_head()?;
    // By the table of ways where there is one: its search is a tenth of a look's time
    let way = match crate::threat::table() {
        Some(ways) => Some(ways.off(head, run.at.q(), true)),
        None => run.at.eel_way(judge.scene()),
    };
    Some(way.map_or(off, |way| way.max(off)))
}

/// The nodes that go on
fn select(mut level: Vec<Node>, width: usize, root: [f32; 3]) -> Vec<Node> {
    level.sort_by(|a, b| b.score.total_cmp(&a.score));
    let most = (width / 4).max(2);
    let round = |n: &Node| {
        let q = n.run.at.q();
        let (x, z) = (q[0] - root[0], q[2] - root[2]);
        let eighth = (z.atan2(x) / core::f32::consts::FRAC_PI_4).round() as i32;
        [eighth.rem_euclid(8), (x.hypot(z) / RING) as i32, 0]
    };
    let at = |n: &Node, cell: f32| {
        let q = n.run.at.q();
        [q[0] / cell, q[1] / LEVEL, q[2] / cell].map(|x| x.round() as i32)
    };
    type Of<'a> = &'a dyn Fn(&Node) -> [i32; 3];
    let passes: [(Of, usize); 3] = [
        (&round, width / 2),
        (&|n| at(n, CELL), width - width / 4),
        (&|n| at(n, FINE_CELL), width),
    ];
    let mut of: Vec<usize> = Vec::new();
    let mut taken = vec![false; level.len()];
    let mut out: Vec<usize> = Vec::new();
    for (key, till) in passes {
        let mut had: Vec<[i32; 3]> = out.iter().map(|k| key(&level[*k])).collect();
        for (k, node) in level.iter().enumerate() {
            if out.len() >= till {
                break;
            }
            if taken[k]
                || had.contains(&key(node))
                || of.iter().filter(|f| **f == node.first).count() >= most
            {
                continue;
            }
            had.push(key(node));
            of.push(node.first);
            taken[k] = true;
            out.push(k);
        }
    }
    // The best that began on its way to a boss, whatever the rest have to show by now
    for way in kills::KEPT {
        if !out.iter().any(|k| level[*k].seed == way)
            && let Some(k) = level.iter().position(|n| n.seed == way)
        {
            out.push(k);
        }
    }
    // And the best on its way to an egg or home with one, whatever it began as
    let for_egg =
        |n: &Node| n.run.at.holding() || matches!(n.parts.last(), Some(p) if p.act == Act::Eggs);
    if !out.iter().any(|k| for_egg(&level[*k]))
        && let Some(k) = level.iter().position(for_egg)
    {
        out.push(k);
    }
    // And the best of what goes on, or there is nothing to hold the others against: a rest a few
    // frames short of the last slice was one node of its level, and gone where two others had more
    // by then
    if !out.iter().any(|k| level[*k].kept)
        && let Some(k) = level.iter().position(|n| n.kept)
    {
        out.push(k);
    }
    let mut level: Vec<Option<Node>> = level.into_iter().map(Some).collect();
    out.into_iter().filter_map(|k| level[k].take()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::testing::{player, row, salmonid};
    use crate::world::{KIND_CHUM, Tracker};

    /// The leaves of a tree from the world as it stands, its seeds what goes on
    fn grow(
        judge: &Judge,
        goals: &[Goal],
        seeds: &[Sequence],
        ends: &[i32],
        width: usize,
    ) -> (Vec<Node>, Grown) {
        grow_from(judge, goals, judge.begin(), seeds, ends, width)
    }

    /// [`grow`] from a run begun already
    fn grow_from(
        judge: &Judge,
        goals: &[Goal],
        root: Running,
        seeds: &[Sequence],
        ends: &[i32],
        width: usize,
    ) -> (Vec<Node>, Grown) {
        let seeds: Vec<(Sequence, bool)> = seeds.iter().map(|s| (s.clone(), true)).collect();
        grow_in(judge, goals, root, &seeds, ends, (width, false), (0, 1))
    }

    #[test]
    fn a_program_runs_the_inherited_seven_frames_even_past_an_arrival() {
        let b = Brain::new(None);
        let at = [0.0, 15.5, 0.0];
        let w = Tracker::default()
            .see(&row(10, player(at), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let mut go = Part::hold(60, Gun::Meet);
        go.act = Act::Go(crate::sequences::Route {
            to: at,
            near: 1.0,
            points: vec![],
            frames: 60.0,
        });
        go.end.arrived = true;
        let ask = Ask {
            size: Size {
                width: 2,
                frames: 24,
                quick: false,
            },
            late: 7,
            share: (1, 32),
            f: w.f,
        };
        let hold = Part::hold(50, Gun::Comers);
        for rest in [vec![go, hold.clone()], vec![hold.clone()]] {
            let p = program(&b, &w, &fc, &[], &[], &rest, &[], ask).unwrap();
            let i = rest.len() - 1;
            assert_eq!(p.seq.parts[i], Part::hold(7, Gun::Comers));
            assert_eq!(p.verdict.part_ends[i], 7);
            assert_eq!(p.verdict.frames(), 24);
            if i > 0 {
                // A forecast arrival is not the hands' deadline for arriving.
                assert_eq!(p.seq.parts[0].end.frames, 60);
            }
        }
    }

    #[test]
    fn a_short_rest_waits_firing_until_the_take() {
        let b = Brain::new(None);
        let w = Tracker::default()
            .see(&row(10, player([0., 15.5, 0.]), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let judge = Judge::new(&b, &w, &fc, &[], &[], 60);
        let mut root = judge.begin();
        let (first, after) = carried_out(&judge, &mut root, &[Part::hold(3, Gun::Meet)], 7);
        assert_eq!(root.t(), 7);
        assert_eq!(first[1], Part::hold(4, Gun::Comers));
        assert!(after.is_empty());
    }

    #[test]
    fn replay_keeps_the_winning_steps_at_an_odd_take() {
        let mut grid = crate::terrain::Grid::flat(80, 80, 15.5);
        grid.ox = -20.;
        grid.oz = -20.;
        let b = Brain::new(Some(crate::nav::Nav::new(grid, 9.0)));
        let w = Tracker::default()
            .see(&row(10, player([0.0, 15.5, 0.0]), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let judge = Judge::new(&b, &w, &fc, &[], &[], 300);
        let mut root = judge.begin();
        let run = |frames| Part::run([1.0, 0.0], frames, Gun::Meet);
        let ask = Ask {
            size: Size {
                width: 1,
                frames: 24,
                quick: false,
            },
            late: 7,
            share: (0, 99),
            f: w.f,
        };
        let _p = program(&b, &w, &fc, &[], &[], &[run(7)], &[], ask).unwrap();
        assert!(judge.push_to(&mut root, &run(7), 24));
        assert!(judge.push_to(&mut root, &run(17), 24));
        let kept = program(&b, &w, &fc, &[], &[], &[run(24)], &[], ask).unwrap();
        assert!(kept.kept);
        assert_eq!(kept.verdict.part_ends, [24]);
        assert_eq!(kept.seq.parts, [run(24)]);
        assert!(kept.track.iter().all(|s| s.part == 0));
    }

    #[test]
    fn a_seed_and_the_same_first_move_see_the_same_risk() {
        let b = Brain::new(None);
        let chum = salmonid(KIND_CHUM, [0.0, 15.5, 2.0], 10000);
        let w = Tracker::default()
            .see(&row(10, player([0.0, 15.5, 0.0]), vec![chum]))
            .unwrap();
        let fc = Forecast::new(&w);
        let judge = Judge::new(&b, &w, &fc, &[], &[], 300);
        let hold = Part::hold(24, Gun::Comers);
        let seed = Sequence::new(NAME, vec![hold.clone()]);
        let (leaves, _) = grow(&judge, &[], &[seed], &[24], 8);
        let seeded = &leaves.iter().find(|n| n.kept).unwrap().run;
        let moved = &leaves
            .iter()
            .find(|n| !n.kept && n.parts == core::slice::from_ref(&hold))
            .unwrap()
            .run;
        assert!(seeded.risk > 0.0);
        assert_eq!(moved.risk, seeded.risk);
    }

    #[test]
    fn seeds_are_scored_at_the_last_slice_even_at_the_wave_end() {
        let b = Brain::new(None);
        let w = Tracker::default()
            .see(&row(10, player([0.0, 15.5, 0.0]), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let two = &[24, 48][..];
        for (frames, horizon, slices) in [
            (240, 300, two),
            (30, 300, two),
            (240, 48, two),
            (12, 48, &[48]),
        ] {
            let judge = Judge::new(&b, &w, &fc, &[], &[], horizon);
            let seed = Sequence::new(NAME, vec![Part::hold(frames, Gun::Comers)]);
            let (leaves, _) = grow(&judge, &[], &[seed], slices, 8);
            assert!(leaves.iter().any(|n| n.kept), "{frames}, {horizon}");
            assert!(leaves.iter().any(|n| !n.kept));
            for n in leaves {
                assert_eq!(n.run.t(), 48, "{frames}, {horizon}");
                assert!(n.run.alive());
            }
        }
    }

    /// Programs with the same first parts, one in the other, cut by the last frame or with nothing in common end as each does run alone
    #[test]
    fn a_run_goes_on_from_the_one_before_it_with_the_same_beginning() {
        let b = Brain::new(None);
        let w = Tracker::default()
            .see(&row(10, player([0.0, 15.5, 0.0]), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let judge = Judge::new(&b, &w, &fc, &[], &[], HORIZON);
        let root = judge.begin();
        let go = |a: f32, frames: u32| Part {
            act: Act::Run([a.cos(), a.sin()]),
            gun: Gun::Meet,
            end: End::frames(frames),
        };
        let (x, y, z) = (go(0.0, 24), go(1.0, 36), go(2.0, 48));
        let programs = [
            vec![x.clone(), y.clone(), z.clone()],
            vec![z.clone(), x.clone()],
            vec![x.clone(), y.clone(), x.clone(), y.clone()],
            vec![x.clone()],
            vec![x.clone(), y.clone(), x.clone(), z.clone()],
            vec![],
        ];
        let programs: Vec<&[Part]> = programs.iter().map(|p| &p[..]).collect();
        let mut begun = Begun::of(&programs);
        assert_eq!(begun.alike[2..5], [(0, 2), (0, 1), (2, 3)]);
        for (i, program) in programs.iter().enumerate() {
            let mut alone = root.clone();
            let done = program
                .iter()
                .take_while(|p| alone.t() < 100 && judge.push_to(&mut alone, p, 100))
                .count();
            let (run, lives, had) = begun.run(&judge, &root, i, 100);
            assert_eq!((run.t(), run.at.q()), (alone.t(), alone.at.q()), "{i}");
            assert_eq!((lives, had), (true, done), "{i}");
        }
    }

    #[test]
    fn a_seed_already_done_at_a_later_look_gets_no_keep_bonus() {
        let b = Brain::new(None);
        let w = Tracker::default()
            .see(&row(10, player([0.0, 15.5, 0.0]), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let judge = Judge::new(&b, &w, &fc, &[], &[], 300);
        let mut root = judge.begin();
        assert!(judge.push(&mut root, &Part::hold(24, Gun::Comers)));
        let mut part = Part::hold(96, Gun::Meet);
        part.end.ink = Some(0.5);
        let seed = Sequence::new(NAME, vec![part]);
        let (leaves, _) = grow_from(&judge, &[], root, &[seed], &[48], 8);
        assert!(!leaves.is_empty());
        assert!(!leaves.iter().any(|n| n.kept));
    }

    #[test]
    fn consecutive_deposits_still_need_two_eggs() {
        let mut egg = Part::hold(60, Gun::Meet);
        egg.act = Act::Eggs;
        egg.end.banked = true;
        let mut parts = vec![egg.clone()];
        join(&mut parts, egg);
        assert_eq!(parts.len(), 2);
    }

    #[test]
    fn a_track_has_the_last_frame_of_a_short_step() {
        let b = Brain::new(None);
        let w = Tracker::default()
            .see(&row(100, player([0., 15.5, 0.]), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let judge = Judge::new(&b, &w, &fc, &[], &[], 60);
        let seq = Sequence::new(
            NAME,
            vec![
                Part::hold(7, Gun::Comers),
                Part::run([1., 0.], 17, Gun::Meet),
            ],
        );
        let (_, track) = judge.tracked(&seq, Some(24));
        assert!(track.iter().any(|s| s.t == 7 && s.part == 0));
    }

    #[test]
    fn the_last_live_look_stops_at_the_wave_end() {
        let b = Brain::new(None);
        let mut w = Tracker::default()
            .see(&row(100, player([0., 15.5, 0.]), vec![]))
            .unwrap();
        w.timer = 3;
        let ask = Ask {
            size: Size {
                width: 2,
                frames: 168,
                quick: false,
            },
            late: 7,
            share: (0, 1),
            f: w.f,
        };
        let p = program(&b, &w, &Forecast::new(&w), &[], &[], &[], &[], ask).unwrap();
        assert_eq!(p.verdict.frames(), 3);
    }

    #[test]
    fn a_move_gone_on_with_is_one_part() {
        let run = |a: f32, frames| Part::run([a, 0.0], frames, Gun::Meet);
        let mut parts = Vec::new();
        for p in [run(1.0, 24), run(1.0, 24), run(-1.0, 24), run(1.0, 36)] {
            join(&mut parts, p);
        }
        assert_eq!(parts, [run(1.0, 48), run(-1.0, 24), run(1.0, 36)]);
    }

    #[test]
    fn a_program_is_cut_at_a_frame_whatever_the_parts() {
        let run = |a: f32, frames| Part::run([a, 0.0], frames, Gun::Meet);
        let parts = [run(1.0, 10), run(-1.0, 20), run(1.0, 30)];
        let (first, after) = cut(&parts, 16);
        assert_eq!(first, [run(1.0, 10), run(-1.0, 6)]);
        assert_eq!(after, [run(-1.0, 14), run(1.0, 30)]);
        assert_eq!(cut(&parts, 0), (vec![], parts.to_vec()));
        assert_eq!(cut(&parts, 30).1, [run(1.0, 30)]);
        assert_eq!(cut(&parts, 99).1, []);
    }

    #[test]
    fn slices_end_on_the_runs_own_steps_and_no_later_than_asked() {
        assert_eq!(slices(100), [24, 48, 72, 96]);
        assert_eq!(slices(420).last(), Some(&408));
        assert!(slices(20).is_empty());
    }
}
