//! The offline world a policy learns in: thousands of jobs an hour on the CPUs, the arrivals
//! drawn anew by a job's seed.
//!
//! A line of the list is `<state.bin> - <frame>...`, or `go` for each wave's start, or `/<n>`
//! for a moment every `n` frames. The last second of rows before each moment and the ink as of
//! it go to a folder each, and their own list is printed.
//!
//! `how`: `greedy` makes the net's best move, `sample` draws it, `look` looks ahead before each
//! ([`ahead`]), `teach` does so to learn from; weights of `-` play by the rules of the errands
//! alone.
use super::{Drift, Judge, Running};
use crate::brain::Brain;
use crate::geom::{dist, finite, flat, toward};
use crate::goals::{self, Key};
use crate::job;
use crate::paint::Owner;
use crate::rollout::{
    self,
    mind::{Mind, Scene, hit_name},
};
use crate::schedule::Spawns;
use crate::sequences::{Act, Choice, End, Gun, Part};
use crate::spawner::{AtHazard, Random, Rules, Spawner};
use crate::team::{fork, leave, wait4};
use crate::world::{Foe, Tracker, World, is_down, is_lesser};
use anyhow::{Context, Result, bail, ensure};
use gameplay_data::state::{ATTACK_EEL_POINT, FileHeader, Row};
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

mod ahead;
mod errands;
mod sets;
use ahead::{Ahead, Look};
use sets::Net;

/// The frames a move can go on for, the first the least, the last with a press of the special ([`volley`])
const EVERY: i32 = 12;
const LONG: [i32; 4] = [EVERY, 2 * EVERY, 4 * EVERY, EVERY];
/// The lengths every net has: the press comes after them
const LONGS: usize = 3;
/// How many of a move's first frames the one before still has the hands: a look takes so long
const LATE: i32 = 6;
/// The world's ways a move can go, 15 degrees apart from z toward x, and how far along each the ground is told of
pub(crate) const WAYS: usize = 24;
const RINGS: [f32; 4] = [1.5, 3.0, 5.0, 8.0];
/// The most of each a policy is told of, the nearest first
const LESSERS: usize = 10;
const BOSSES: usize = 5;
const THINGS: usize = 6;
const LANDS: usize = 5;
const EGGS: usize = 5;
/// How many numbers it is told of each
const ME: usize = 52;
const WAY: usize = 14;
const LESSER: usize = 14;
const BOSS: usize = 46;
const THING: usize = 16;
const LAND: usize = 9;
const EGG: usize = 5;
/// The wave itself: where its lessers come out and for how long still, how many there may be, the eggs that lie, the special
const WAVE: usize = 16;
/// How many numbers a policy sees of a moment ([`see`])
pub(crate) const SEES: usize = ME
    + WAYS * WAY
    + LESSERS * LESSER
    + BOSSES * BOSS
    + THINGS * THING
    + LANDS * LAND
    + EGGS * EGG
    + WAVE;
/// What the gun can be told: to meet what bites on a swim, what comes, the way ahead, a boss first
pub(crate) const GUNS: usize = 3 + BOSSES;
/// What the feet can be told: a stay, a way, a dive to rest, off from what is near, to the nearest egg and home with it
pub(crate) const ACTS: usize = 1 + WAYS + 3;
const HEADS: usize = ACTS + GUNS + LONGS;
/// What is written of a move besides what was seen: what the feet, the gun and the clock were told, the log of its chance, the state's own
/// numbers ([`tell`]), what the goal lost since the move before and whether there is one ([`GOAL`])
const TOLD: usize = 4 + 12 + 2;

/// A boss to kill as the policy is told of it, after the rest of its page: whether this job has goals, which of the five it is, what its
/// errand would do now (the way, a stay, a refill, the gun on it), how far it is
const GOAL: usize = 12;

/// `GB_GOALS=<share>`: the page has a goal's place, and so many of the jobs to learn from have goals; none without it
fn goals_share() -> Option<f32> {
    static SHARE: OnceLock<Option<f32>> = OnceLock::new();
    *SHARE.get_or_init(|| std::env::var("GB_GOALS").ok()?.parse().ok())
}

/// How a round is played, `NAME=value` each
struct Options {
    /// The most frames a job's judge sees, and those it is played for
    frames: i32,
    stop: Option<i32>,
    /// Of the rounds' order of moments
    seed: u64,
    /// Jobs from one moment in a row, and moments at once
    seeds: usize,
    jobs: usize,
    /// How far each foe strays from its forecast ([`Drift`]), and the feet at each move, units an axis
    drift: f32,
    feet: f32,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self> {
        let mut o = Self {
            frames: 3600,
            stop: None,
            seed: 1,
            seeds: 1,
            jobs: 1,
            drift: 0.0,
            feet: 0.0,
        };
        for arg in args {
            let (k, v) = arg.split_once('=').context("expected NAME=VALUE")?;
            match k {
                "frames" => o.frames = v.parse()?,
                "stop" => o.stop = Some(v.parse()?),
                "seed" => o.seed = v.parse()?,
                "seeds" => o.seeds = v.parse()?,
                "jobs" => o.jobs = v.parse()?,
                "drift" => o.drift = v.parse()?,
                "feet" => o.feet = v.parse()?,
                _ => bail!("unknown setting {arg}"),
            }
        }
        ensure!(o.frames > 0 && o.jobs > 0 && o.seeds > 0, "nothing to play");
        Ok(o)
    }
}

/// The HP taken off the player so far, by what took it
#[derive(Default)]
struct Damage {
    hp: f32,
    others: [f32; 3],
    by: BTreeMap<&'static str, f64>,
}

impl Damage {
    /// The hits since the last call: a step may have more of them than there was HP left
    fn record(&mut self, r: &mut Running) {
        let mut left = (self.hp - r.at.hp()).max(0.0);
        self.hp = r.at.hp();
        let mut takes = |who, hp: f32| {
            let lost = left.min(hp);
            if lost > 0.0 {
                *self.by.entry(who).or_default() += f64::from(lost);
                left -= lost;
            }
        };
        for h in r.at.take_hits() {
            takes(hit_name(h.kind), h.takes);
        }
        r.seen_hits = 0;
        for (last, (now, who)) in self.others.iter_mut().zip(r.at.other_losses()) {
            takes(who, now - *last);
            *last = now;
        }
        takes(if r.at.drowned() { "water" } else { "other" }, f32::MAX);
    }
}

impl Judge<'_> {
    /// The bosses that came out in the world played on are targets from here on
    fn arrivals(&mut self, at: &mut Mind) {
        for a in at.arrivals.clone() {
            self.shots.retain(|(k, _)| *k != a.key);
            if at.boss_dead(a.key) {
                continue;
            }
            let mut g = (*a.goal).clone();
            if let Some(shot) = at.shot_of(a.key) {
                self.shots.push((a.key, shot));
                if let Some(s) = &mut g.shot {
                    s.point = shot.place();
                }
            }
            at.salvo_comes(self.brain, &mut self.scene, a.key);
            let goals = self.goals.to_mut();
            if let Some(old) = goals.iter_mut().find(|o| o.key == a.key) {
                *old = g;
            } else {
                goals.push(g);
            }
        }
    }
}

/// The world's own steps, or a look's. With `GB_WORLD_DRAWS=1` each shot of the world goes by one draw of the spread, as a real shot does:
/// by its chances, as a look has it, every lesser would fall at the very shot the look had said
fn world_goes(on: bool) {
    static DRAWS: OnceLock<bool> = OnceLock::new();
    let draws = *DRAWS.get_or_init(|| std::env::var_os("GB_WORLD_DRAWS").is_some_and(|v| v == "1"));
    rollout::WORLD.set(on);
    if draws {
        crate::shot::set_drawn(on);
    }
}

/// The frames a goal is kept for at the most
const GOAL_LASTS: i32 = 480;

/// A goal's numbers in the page, from its errand's advice; `paid`: a job that has goals
fn goal_page(advice: Option<(Move, Key)>, row: &World, q: [f32; 3], paid: bool) -> [f32; GOAL] {
    let mut p = [0.0; GOAL];
    p[0] = f32::from(u8::from(paid));
    let Some((m, key)) = advice else { return p };
    p[0] = 1.0;
    if let Some(k) = bosses(row, q).iter().position(|s| s.key() == key) {
        p[1 + k] = 1.0;
    }
    match m.way {
        0 => p[8] = 1.0,
        k if k <= WAYS => {
            (p[6], p[7]) = ((k - 1) as f32 * core::f32::consts::TAU / WAYS as f32).sin_cos()
        }
        _ => p[9] = 1.0,
    }
    p[10] = f32::from(u8::from(m.gun >= 3));
    p[11] = row
        .foes
        .iter()
        .find(|s| s.key() == key)
        .map_or(0.0, |s| (flat(s.pos, q) / 30.0).min(3.0));
    p
}

/// A goal drawn: every other time the boss soonest dead, else any there is a way to
fn draw_goal(
    world: &Brain,
    at: &Mind,
    row: &World,
    unit: &mut impl FnMut() -> f32,
) -> Option<errands::Errand> {
    let mut all: Vec<_> = row
        .foes
        .iter()
        .filter(|s| {
            s.alive() && !is_lesser(s.raw.kind) && s.raw.kind != crate::world::KIND_SNATCHER
        })
        .filter_map(|s| Some((errands::about(world, at, row, s)?, s.key())))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let k = if unit() < 0.5 {
        0
    } else {
        (unit() * all.len() as f32) as usize
    };
    all.get(k.min(all.len().checked_sub(1)?))
        .map(|a| errands::Errand::new(a.1))
}

/// What an egg at a place is worth now, by the time there from the basket and home
fn worth(home: [f32; 3], e: [f32; 3]) -> f32 {
    match way_home(e) {
        Some(s) => (-s / 8.0).exp(),
        None => (-flat(home, e) / 36.0).exp(),
    }
}

/// `GB_HOME_TIME=<file>`: the golden egg distance, how long three eggs that lie at a place take one
/// player home by carrying and throwing, seconds, over the stage's grid by its floors (AgentZero's
/// `rl.eggtime` writes it). None without the file, 20 off the grid
fn way_home(e: [f32; 3]) -> Option<f32> {
    struct Map {
        n: [usize; 3],
        from: [f32; 2],
        step: f32,
        /// By x, z and floor: its height and the seconds, NaN where there is none
        cells: Vec<[f32; 2]>,
    }
    static MAP: OnceLock<Option<Map>> = OnceLock::new();
    let map = MAP
        .get_or_init(|| {
            let b = std::fs::read(std::env::var("GB_HOME_TIME").ok()?).ok()?;
            let n = |k: usize| u32::from_le_bytes(core::array::from_fn(|j| b[4 * k + j])) as usize;
            let f = |k: usize| f32::from_le_bytes(core::array::from_fn(|j| b[4 * k + j]));
            let cells = (0..n(0) * n(1) * n(2))
                .map(|c| [f(6 + 2 * c), f(7 + 2 * c)])
                .collect();
            Some(Map {
                n: [n(0), n(1), n(2)],
                from: [f(3), f(4)],
                step: f(5),
                cells,
            })
        })
        .as_ref()?;
    let [i, j] = [(e[0], 0), (e[2], 1)].map(|(v, k)| ((v - map.from[k]) / map.step).round());
    if i < 0.0 || j < 0.0 || i as usize >= map.n[0] || j as usize >= map.n[1] {
        return Some(20.0);
    }
    map.cells[(i as usize * map.n[1] + j as usize) * map.n[2]..][..map.n[2]]
        .iter()
        .filter(|c| c[1].is_finite())
        .min_by(|a, b| (a[0] - e[1]).abs().total_cmp(&(b[0] - e[1]).abs()))
        .map_or(Some(20.0), |c| Some(c[1]))
}

/// A move: what the feet do ([`ACTS`]), the gun, and for how long ([`LONG`])
#[derive(Clone, Copy, Default, PartialEq)]
struct Move {
    way: usize,
    gun: usize,
    long: usize,
}

/// The policy in a live job, and the value it looks ahead with where it does
pub(crate) struct Live {
    net: Net,
    look: Option<(Net, Ahead)>,
}

/// `GB_NET=<weights>`: a net in the tree's place ([`crate::decide::tree::program`]); with `GB_NET_LOOK` it looks ahead ([`ahead`]) by the
/// value beside it (`<weights>.v`)
pub(crate) fn live() -> Option<&'static Live> {
    static ON: OnceLock<Option<Live>> = OnceLock::new();
    ON.get_or_init(|| {
        let path = std::env::var("GB_NET").ok()?;
        let made = || {
            let look = std::env::var_os("GB_NET_LOOK")
                .map(|_| anyhow::Ok((Net::read(&format!("{path}.v"), false)?, Ahead::set()?)));
            anyhow::Ok(Live {
                net: Net::read(&path, true)?,
                look: look.transpose()?,
            })
        };
        Some(made().unwrap_or_else(|e| panic!("GB_NET {path}: {e:#}")))
    })
    .as_ref()
}

/// The last look of a live job: its frame, the feet, the move and the errand it is of
static LAST: Mutex<Option<Looked>> = Mutex::new(None);
type Looked = (u64, [f32; 3], Move, Option<errands::Errand>);

impl Live {
    /// How many frames of a judge a look of it needs
    pub(crate) fn horizon(&self) -> i32 {
        let far = self
            .look
            .as_ref()
            .map_or(0, |l| l.1.frames.max(errands::LASTS));
        far + LATE + 2 * LONG[2]
    }

    /// Its move from a row, after what of the program under way is carried out before it can have the hands
    pub(crate) fn look(
        &self,
        brain: &Brain,
        judge: &Judge,
        w: &World,
        rest: &[Part],
        ask: crate::decide::tree::Ask,
    ) -> crate::decide::tree::Program {
        let mut root = judge.begin();
        let q = root.at.q();
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let (was, before, mut errand) = last
            .filter(|l| l.0 < w.f && w.f - l.0 <= 60)
            .map_or((q, Move::default(), None), |l| (l.1, l.2, l.3));
        let x = see(brain, judge, &root.at, w, was, before);
        let told: Vec<Key> = bosses(w, q).iter().map(|s| s.key()).collect();
        // A move goes on for as long as it was told to
        let again = self.look.as_ref().is_some_and(|l| l.1.again);
        let goes_on = last
            .filter(|l| l.0 < w.f && w.f - l.0 + (EVERY as u64) / 2 < LONG[l.2.long] as u64)
            .map(|l| l.2)
            .filter(|_| !again);
        let (mut parts, _) = crate::decide::tree::carried_out(judge, &mut root, rest, ask.late);
        if !root.alive() {
            parts.clear();
        }
        let mut looked = Vec::new();
        // What the copy that made the last look came to, told after its word
        let mut before_team = serde_json::Value::Null;
        let next = goes_on.unwrap_or_else(|| match &self.look {
            Some((value, of)) if root.alive() => {
                before_team = crate::team::before();
                let row = root.at.row(brain, &judge.scene, w);
                let state = tell(&root.at, &judge.scene, &row);
                let look = Look {
                    world: brain,
                    judge,
                    net: &self.net,
                    value,
                    of: *of,
                    wave: w.timer - 2,
                    noise: (0.015, 0.3),
                };
                let now = ahead::Now {
                    row: &row,
                    x: &x,
                    told: &told,
                    state: &state,
                    last: before,
                    keys: &told,
                    errand,
                    begun: true,
                };
                looked = look.tried(&root, &now, w.f as u32);
                errand = looked[0].errand;
                looked[0].of
            }
            _ => {
                let y = self.net.say(&x);
                let next = choose(&y, told.len(), &mut || None);
                if lob_try() > 0.0 {
                    lob_tried(brain, &root.at, &told, &y, next).0
                } else {
                    next.0
                }
            }
        });
        if goes_on.is_none() {
            *last = Some((w.f, q, next, errand));
        }
        drop(last);
        // The next look's move is there before this one's end
        let part = part_of(next, &root.at, &told, 3 * EVERY);
        if next.long == LONGS && goes_on.is_none() && root.at.can_special(&judge.scene) {
            let first = next.gun.checked_sub(3).and_then(|k| told.get(k)).copied();
            parts.push(volley(
                judge,
                &root,
                w.basket.unwrap_or(q),
                &part.act,
                first,
            ));
        }
        parts.push(part);
        let seq = crate::sequences::Sequence::new("the net's move", parts);
        let (verdict, track) = judge.tracked(&seq, None);
        crate::decide::tree::Program {
            seq,
            verdict,
            track,
            score: 0.0,
            kept: false,
            said: json!({"net": [next.way, next.gun, next.long], "on": goes_on.is_some(),
                "tried": looked.iter().map(|t| t.told()).collect::<Vec<_>>(), "team": before_team}),
            others: Vec::new(),
        }
    }
}

/// A move by a net's scores, drawn or the best, with the log of its chance; the gun on none of the bosses there are not
fn choose(y: &[f32], bosses: usize, by: &mut impl FnMut() -> Option<f32>) -> (Move, f32) {
    let (way, a) = pick(&y[..ACTS], by());
    let (gun, b) = pick(&y[ACTS..][..3 + bosses], by());
    let (long, c) = pick(&y[ACTS + GUNS..], by());
    (Move { way, gun, long }, a + b + c)
}

/// `GB_LOB_TRY=<share>`: in so many of the jobs a net learns from, and in every live one with any, the gun goes to a boss a bomb would go into
/// from here now, or the feet to where one would ([`Mind::lob_way`]), with the chance the net itself gives it: what it hardly ever tries
/// gets tried
fn lob_try() -> f32 {
    static SHARE: OnceLock<f32> = OnceLock::new();
    *SHARE.get_or_init(|| {
        std::env::var("GB_LOB_TRY")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0)
    })
}

fn lob_tried(
    world: &Brain,
    at: &Mind,
    told: &[Key],
    y: &[f32],
    (next, chance): (Move, f32),
) -> (Move, f32) {
    let Some(k) = told
        .iter()
        .position(|k| at.lob_point(world, *k).is_some_and(|l| l.1))
    else {
        let Some(d) = told.iter().find_map(|k| at.lob_way(*k)) else {
            return (next, chance);
        };
        let k = d[0].atan2(d[1]).rem_euclid(core::f32::consts::TAU);
        let way = 1 + (k / core::f32::consts::TAU * WAYS as f32).round() as usize % WAYS;
        return (Move { way, ..next }, chance + y[way] - y[next.way]);
    };
    let guns = &y[ACTS..];
    (
        Move { gun: 3 + k, ..next },
        chance + guns[3 + k] - guns[next.gun],
    )
}

/// One of the scores drawn (`by` from 0 to 1), or the best, and the log of its chance
fn pick(scores: &[f32], by: Option<f32>) -> (usize, f32) {
    let most = scores.iter().copied().fold(f32::MIN, f32::max);
    let e: Vec<f32> = scores.iter().map(|s| (s - most).exp()).collect();
    let sum: f32 = e.iter().sum();
    let k = match by {
        Some(mut by) => {
            by *= sum;
            let mut k = 0;
            while k + 1 < e.len() && by >= e[k] {
                by -= e[k];
                k += 1;
            }
            k
        }
        None => (0..e.len())
            .max_by(|a, b| e[*a].total_cmp(&e[*b]))
            .unwrap_or(0),
    };
    (k, (e[k] / sum).max(1e-12).ln())
}

/// Numbers written one after another, a fixed count for each thing
struct Page(Vec<f32>);

impl Page {
    fn put(&mut self, x: f32) {
        self.0.push(if x.is_finite() {
            x.clamp(-5.0, 5.0)
        } else {
            0.0
        });
    }
    fn on(&mut self, x: bool) {
        self.0.push(f32::from(u8::from(x)));
    }
    fn one_of(&mut self, k: usize, n: usize) {
        (0..n).for_each(|i| self.on(i == k));
    }
    fn to(&mut self, n: usize) {
        debug_assert!(self.0.len() <= n, "{} numbers for {n}", self.0.len());
        self.0.resize(n, 0.0);
    }
}

/// The bosses a policy is told of and may put the gun on, the nearest first
fn bosses(row: &World, q: [f32; 3]) -> Vec<&Foe> {
    let mut all: Vec<_> = row
        .foes
        .iter()
        .filter(|s| {
            s.alive() && !is_lesser(s.raw.kind) && s.raw.kind != crate::world::KIND_SNATCHER
        })
        .collect();
    all.sort_by(|a, b| flat(a.pos, q).total_cmp(&flat(b.pos, q)));
    all.truncate(BOSSES);
    all
}

/// [`left_of`] with what our bombs on their way are sure to take: the throw is what counts, a second or two before the launcher goes
fn left_now(at: &Mind, s: &Foe) -> f32 {
    let n = at.lobbed(s.key());
    let each = match s.raw.kind {
        crate::world::KIND_FLYFISH => {
            let most: i32 = s
                .raw
                .hp_max
                .iter()
                .chain(&s.raw.hp_max_past)
                .map(|v| (*v).max(0))
                .sum();
            3000.0 / (most as f32).max(3000.0)
        }
        _ => 1.0,
    };
    (left_of(s) - n as f32 * each).max(0.0)
}

fn left_of(s: &Foe) -> f32 {
    let sum = |a: &[i32], b: &[i32]| a.iter().chain(b).map(|v| (*v).max(0) as f32).sum::<f32>();
    let most = sum(&s.raw.hp_max, &s.raw.hp_max_past);
    (sum(&s.raw.hp, &s.raw.hp_past) / most.max(1.0)).clamp(0.0, 1.0)
}

/// What a policy sees of a moment
fn see(
    world: &Brain,
    judge: &Judge,
    at: &Mind,
    row: &World,
    was: [f32; 3],
    last: Move,
) -> Vec<f32> {
    let scene = &judge.scene;
    let q = at.q();
    let home = row.basket.unwrap_or(q);
    let mut p = Page(Vec::with_capacity(SEES));
    let rel = |p: &mut Page, a: [f32; 3], by: f32, up: f32| {
        let (dx, dz) = (a[0] - q[0], a[2] - q[2]);
        p.put(dx / by);
        p.put(dz / by);
        p.put((dx * dx + dz * dz).sqrt() / by);
        p.put((a[1] - q[1]) / up);
    };
    // The player
    for (v, by) in [(q[0], 40.0), (q[2], 40.0), (q[1] - 15.0, 5.0)] {
        p.put(v / by);
    }
    for by in [8.0f32, 16.0, 32.0, 64.0] {
        for v in [q[0], q[2]] {
            let (s, c) = (v * core::f32::consts::TAU / by).sin_cos();
            p.put(s);
            p.put(c);
        }
    }
    p.put(at.hp() / 1000.0);
    p.on(at.hp() < 500.0);
    p.put(at.ink());
    p.on(at.ink() < 0.15);
    p.on(at.holding());
    p.on(at.squid());
    p.on(at.in_air());
    p.one_of(at.owner_at(world, scene, q) as usize, 3);
    p.put(row.timer as f32 / 6000.0);
    p.put(f32::from(row.quota - row.team_banked) / 10.0);
    p.put((q[0] - was[0]) / 2.0);
    p.put((q[2] - was[2]) / 2.0);
    p.put(row.me.aim[0]);
    p.put(row.me.aim[2]);
    p.put(row.me.aim_pitch);
    let way = (1..=WAYS)
        .contains(&last.way)
        .then(|| (last.way - 1) as f32 * core::f32::consts::TAU / WAYS as f32);
    p.on(last.way == 0);
    p.put(way.map_or(0.0, f32::sin));
    p.put(way.map_or(0.0, f32::cos));
    p.one_of(last.gun.min(3), 4);
    rel(&mut p, home, 20.0, 5.0);
    (1 + WAYS..ACTS).for_each(|k| p.on(last.way == k));
    p.put(at.turf(world, scene));
    p.put(at.to_spare(scene).map_or(1.0, |f| f / 60.0));
    p.to(ME);
    // What lands where, and how soon
    let lands: Vec<([f32; 3], f32, f32)> = at
        .to_land(scene)
        .into_iter()
        .map(|z| (z.1, z.2, z.3))
        .chain(row.attacks.iter().filter_map(|a| match a.kind {
            gameplay_data::state::ATTACK_MISSILE if finite(a.b) => Some((
                a.b,
                6.0,
                crate::danger::missile_lands_in(a.state, a.state_time),
            )),
            _ => None,
        }))
        .collect();
    // The ways, with the steps a run jumps
    let high = crate::nav::JUMP_UP;
    for k in 0..WAYS {
        let (x, z) = (k as f32 * core::f32::consts::TAU / WAYS as f32).sin_cos();
        let mut open = true;
        for r in RINGS {
            open = open && world.nav.as_ref().is_none_or(|n| n.dry_ahead(q, [x, z], r));
            p.on(open);
        }
        for r in RINGS {
            let there = [q[0] + x * r, q[1], q[2] + z * r];
            p.put(match at.owner_at(world, scene, there) {
                Owner::Ours => 1.0,
                Owner::Enemy => -1.0,
                Owner::Neither => 0.0,
            });
        }
        for r in [3.0, 6.0] {
            let there = [q[0] + x * r, q[1], q[2] + z * r];
            let up = world
                .nav
                .as_ref()
                .and_then(|n| n.grid.ground(there[0], there[1] + high, there[2]));
            p.put(up.map_or(-1.0, |g| (g - q[1]) / 3.0));
        }
        for r in RINGS {
            let there = [q[0] + x * r, q[1], q[2] + z * r];
            p.on(lands.iter().any(|(at, wide, _)| flat(*at, there) < *wide));
        }
    }
    // The lessers
    let start = p.0.len();
    let biting: Vec<u16> = at.comers().filter(|c| c.biting).map(|c| c.record).collect();
    let mut some: Vec<_> = row
        .foes
        .iter()
        .filter(|s| s.alive() && is_lesser(s.raw.kind))
        .collect();
    some.sort_by(|a, b| dist(a.pos, q).total_cmp(&dist(b.pos, q)));
    for (i, s) in some.iter().take(LESSERS).enumerate() {
        p.on(true);
        rel(&mut p, s.pos, 10.0, 3.0);
        p.put(s.vel[0] * 5.0);
        p.put(s.vel[2] * 5.0);
        p.put(left_of(s));
        p.one_of(s.raw.kind as usize, 3);
        p.on(biting.contains(&s.raw.record));
        let to = toward(s.pos, q);
        p.put(to[0] * s.raw.forward[0] + to[1] * s.raw.forward[2]);
        p.to(start + (i + 1) * LESSER);
    }
    p.to(start + LESSERS * LESSER);
    // The bosses
    let start = p.0.len();
    let bare = at.hurtable(world, scene);
    for (i, s) in bosses(row, q).into_iter().enumerate() {
        p.on(true);
        rel(&mut p, s.pos, 15.0, 5.0);
        p.put(left_now(at, s));
        p.one_of(usize::from(s.raw.kind).saturating_sub(4), 11);
        p.one_of(usize::from(s.raw.behaviour_state).min(12), 13);
        p.put(s.raw.state_time / 200.0);
        p.put(s.raw.forward[0]);
        p.put(s.raw.forward[2]);
        p.put(s.vel[0] * 5.0);
        p.put(s.vel[2] * 5.0);
        p.put(s.raw.progress);
        let lob = Some(at.lob_point(world, s.key())).flatten();
        let point = at
            .boss_point_of(scene, s.key())
            .or(lob.map(|l| l.0))
            .unwrap_or([f32::NAN; 3]);
        rel(&mut p, point, 11.0, 5.0);
        p.on(finite(point));
        p.on(bare.contains(&s.key()) || lob.is_some_and(|l| l.1));
        rel(&mut p, s.raw.aim, 15.0, 5.0);
        p.to(start + (i + 1) * BOSS);
    }
    p.to(start + BOSSES * BOSS);
    // What they throw
    let start = p.0.len();
    let mut some: Vec<_> = row
        .attacks
        .iter()
        .filter(|a| (1..=11).contains(&a.kind) && finite(a.position))
        .collect();
    some.sort_by(|a, b| flat(a.position, q).total_cmp(&flat(b.position, q)));
    for (i, a) in some.iter().take(THINGS).enumerate() {
        p.one_of(usize::from(a.kind) - 1, 11);
        rel(&mut p, a.position, 10.0, 5.0);
        p.put(a.state_time / 60.0);
        p.to(start + (i + 1) * THING);
    }
    p.to(start + THINGS * THING);
    let start = p.0.len();
    let mut lands = lands;
    lands.sort_by(|a, b| (flat(a.0, q) - a.1).total_cmp(&(flat(b.0, q) - b.1)));
    for (i, (at, wide, frames)) in lands.iter().take(LANDS).enumerate() {
        p.on(true);
        rel(&mut p, *at, 10.0, 5.0);
        p.put(wide / 10.0);
        p.put(frames / 60.0);
        p.put((flat(*at, q) - wide) / 5.0);
        p.on(flat(*at, q) < *wide);
        p.to(start + (i + 1) * LAND);
    }
    p.to(start + LANDS * LAND);
    // The eggs
    let start = p.0.len();
    let mut eggs = at.lying(scene);
    eggs.sort_by(|a, b| flat(*a, q).total_cmp(&flat(*b, q)));
    for (i, e) in eggs.iter().take(EGGS).enumerate() {
        p.on(true);
        rel(&mut p, *e, 15.0, 5.0);
        p.to(start + (i + 1) * EGG);
    }
    p.to(start + EGGS * EGG);
    // How the wave goes on, which live play does not know
    if let Some(sp) = at.spawner() {
        let every = sp.rules.gate_every;
        p.one_of(sp.gate, 3);
        p.put((every - sp.since_go.rem_euclid(every)) as f32 / 1000.0);
        p.put(every as f32 / 2160.0);
        p.put(sp.rules.at_once[1] as f32 / 20.0);
        let there = |lesser: bool| {
            row.foes
                .iter()
                .filter(|s| s.alive() && is_lesser(s.raw.kind) == lesser)
                .count() as f32
        };
        p.put(there(true) / 20.0);
        p.put(there(false) / 8.0);
        p.put(eggs.len() as f32 / 10.0);
        p.put(worth(home, q));
        let gate = world.spawns.points.as_ref().and_then(|a| {
            let of: Vec<_> = a.of(row.tide, sp.gate).map(|p| p.0).collect();
            (!of.is_empty()).then(|| {
                core::array::from_fn(|k| of.iter().map(|a| a[k]).sum::<f32>() / of.len() as f32)
            })
        });
        if let Some(gate) = gate {
            rel(&mut p, gate, 30.0, 5.0);
        }
    }
    p.to(SEES - 2);
    p.put(if row.me.special == TRIPLE {
        f32::from(2 - at.special_spent().min(2)) / 2.0
    } else {
        0.0
    });
    p.put(if at.can_special(scene) {
        1.0
    } else {
        -f32::from(u8::from(at.aims_special()))
    });
    p.to(SEES);
    p.0
}

/// The state's own numbers for a reward made elsewhere: HP, the tank, eggs banked, one held (its worth), the bosses alive, what is left of
/// them by their eggs' worth, their eggs' worth whole, the eggs that lie, bosses and lessers killed, alive, the frame
fn tell(at: &Mind, scene: &Scene, row: &World) -> [f32; 12] {
    let q = at.q();
    let home = row.basket.unwrap_or(q);
    let mut all = [0.0f32; 3];
    for s in row.foes.iter().filter(|s| {
        s.alive() && !is_lesser(s.raw.kind) && s.raw.kind != crate::world::KIND_SNATCHER
    }) {
        let w = worth(home, s.pos);
        all[0] += 1.0;
        all[1] += w * left_now(at, s);
        all[2] += w;
    }
    [
        at.hp(),
        at.ink(),
        at.banked() as f32,
        if at.holding() { worth(home, q) } else { 0.0 },
        all[0],
        all[1],
        all[2],
        at.lying(scene).iter().map(|e| worth(home, *e)).sum(),
        at.bosses_dead().len() as f32,
        at.lessers_died().len() as f32,
        f32::from(u8::from(at.dead_at().is_none() && !at.drowned())),
        at.t() as f32,
    ]
}

/// A move as a part of the mind's
fn part_of(m: Move, at: &Mind, bosses: &[Key], frames: i32) -> Part {
    let way = (1..=WAYS).contains(&m.way).then(|| {
        let (x, z) = ((m.way - 1) as f32 * core::f32::consts::TAU / WAYS as f32).sin_cos();
        [x, z]
    });
    let gun = match m.gun {
        0 => Gun::Meet,
        1 => Gun::Comers,
        2 if way.is_some() => Gun::PaintAhead,
        2 => Gun::Comers,
        k => match bosses.get(k - 3) {
            Some(b) if at.rings().any(|r| r.0 == *b) => Gun::Ring(*b),
            Some(b) if at.lobs(*b) => Gun::Bomb(*b),
            Some(b) => Gun::Comers.chose(Choice::First(*b)),
            None => Gun::Comers,
        },
    };
    let act = match (way, m.way) {
        (Some(way), _) => Act::Run(way),
        (_, 0) => Act::Hold,
        (_, k) => [Act::Refill, Act::Flee, Act::Eggs][k - 1 - WAYS].clone(),
    };
    let gun = if act == Act::Refill { Gun::Meet } else { gun };
    Part {
        act,
        gun,
        end: End::frames(frames.max(1) as u32),
    }
}

/// The special pressed now as the feet go on: its three devices each where they do the most by the time their columns open, the first at the boss
/// the gun is told of
fn volley(
    judge: &Judge,
    root: &crate::judge::Running,
    home: [f32; 3],
    feet: &Act,
    first: Option<Key>,
) -> Part {
    let q = root.at.q();
    let way = match feet {
        Act::Run(d) => *d,
        _ => [0.0; 2],
    };
    let mut volley = crate::special::Volley {
        way,
        targets: [[q[0] + 10.0 * way[0], q[1], q[2] + 10.0 * way[1]]; 3],
    };
    let mut run = root.clone();
    run.at.preview_special(&volley);
    let goes = Part {
        act: feet.clone(),
        gun: Gun::Meet,
        end: End::frames(400),
    };
    let marks = core::array::from_fn(|i| {
        judge.push_to(&mut run, &goes, root.t() + root.at.special_opens(i));
        run.at.special_marks(&judge.scene)
    });
    let nav = judge.brain().nav.as_ref();
    let water = nav.map_or(-10.0, |n| n.water);
    let ground = |p: [f32; 3]| {
        let under = |x: f32, z: f32| {
            let y = nav?.grid.ground(x, p[1] + 0.5, z)?;
            (p[1] - y <= 19.0 && y > water + 0.3).then_some([x, y, z])
        };
        under(p[0], p[2]).or_else(|| {
            let round = |r: f32| {
                (0..12)
                    .filter_map(move |k| {
                        let (s, c) = (k as f32 * core::f32::consts::TAU / 12.0).sin_cos();
                        under(p[0] + r * s, p[2] + r * c)
                    })
                    .next()
            };
            [2.0, 4.0, 6.0].into_iter().find_map(round)
        })
    };
    let worth = |m: &crate::rollout::mind::strike::Mark| match m.kind {
        k if is_lesser(k) || k == crate::world::KIND_SNATCHER => 0.12,
        _ => 0.5 + 3.0 * worth(home, m.pos),
    };
    let best = crate::rollout::mind::strike::best_places(&marks, q, first, &worth, &ground);
    let mut to = best.iter().flatten().next().copied();
    for (t, b) in volley.targets.iter_mut().zip(best) {
        to = b.or(to);
        *t = to.unwrap_or(*t);
    }
    Part {
        act: Act::Special(Box::new(volley)),
        gun: Gun::Meet,
        end: End::frames(crate::special::PRESS),
    }
}

/// A player by rule alone: an egg in the hands or near home first, else the errand of the boss soonest dead
fn by_errands(
    world: &Brain,
    scene: &Scene,
    at: &Mind,
    row: &World,
    on: &mut Option<errands::Errand>,
) -> Move {
    let home = row.basket.unwrap_or(at.q());
    let eggs = at.holding() || at.lying(scene).iter().any(|e| worth(home, *e) > 0.55);
    if eggs {
        *on = None;
        let way = errands::Errand::eggs().next(world, scene, at, row);
        return way.unwrap_or(Move {
            way: ACTS - 1,
            gun: 0,
            long: 0,
        });
    }
    if let Some(m) = on.as_mut().and_then(|e| e.next(world, scene, at, row)) {
        return m;
    }
    let mut all: Vec<_> = row
        .foes
        .iter()
        .filter(|s| s.alive() && !is_lesser(s.raw.kind))
        .filter_map(|s| Some((errands::about(world, at, row, s)?, s.key())))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, key) in all {
        let mut e = errands::Errand::new(key);
        if let Some(m) = e.next(world, scene, at, row) {
            *on = Some(e);
            return m;
        }
    }
    *on = None;
    Move {
        way: if at.ink() < 0.9 { 1 + WAYS } else { 0 },
        gun: 1,
        long: 0,
    }
}

/// What a job wrote: `<out>.<n>` has the moves and the end's own state after them, u32 their count and the moment's frame, then as f32
/// [`TOLD`] numbers each, as f16 what was seen, and as f32 a look's tries, all of a kind together
#[derive(Default)]
struct Record {
    seen: Vec<f32>,
    /// A look ahead's moves and their worths, five numbers each ([`ahead::Try::told`]), -1 for none
    tries: Vec<f32>,
    told: Vec<f32>,
    moves: usize,
}

/// A job's start made another than the row's: at a lower level some of its Salmonids are not there, and one in three has other HP or ink
fn vary_start(w: &mut World, by: f32, any: bool, unit: &mut impl FnMut() -> f32) {
    if by > 1.0 {
        w.foes.retain(|s| {
            let less = if is_lesser(s.raw.kind) { 1.0 } else { 0.8 };
            // A dead Fish Stick's stem counts among those there, too
            let stem = !s.alive() && s.raw.kind == crate::world::KIND_PILLAR;
            !(s.alive() || stem) || unit() < by.powf(if stem { -1.0 } else { -less })
        });
        let eels: Vec<u16> = w
            .foes
            .iter()
            .filter(|s| s.raw.kind == crate::world::KIND_EEL)
            .map(|s| s.raw.activation)
            .collect();
        w.attacks
            .retain(|a| a.kind != ATTACK_EEL_POINT || eels.contains(&a.activation));
    }
    if any && unit() < 0.3 {
        w.me.hp = (200.0 + 800.0 * unit()) as i32;
    }
    if any && unit() < 0.3 {
        w.me.ink = 0.1 + 0.9 * unit();
    }
}

/// A wave drawn anew at its go, in place of what the recording had: nobody there yet, and the rules of a hazard between two. `first`: first
/// waves alone. The rules are the local table's, or a guess where it has none ([`Rules::guessed`])
fn fresh_wave(
    w: &mut World,
    table: &[AtHazard],
    (least, most): (f32, f32),
    first: bool,
    unit: &mut impl FnMut() -> f32,
) -> Rules {
    let fits: Vec<_> = table
        .iter()
        .filter(|r| r.0 >= least && r.0 <= most && (!first || r.1 == 0))
        .collect();
    let drawn = unit();
    let (wave, rules) = match fits.get((drawn * fits.len() as f32) as usize) {
        Some(&&(_, wave, rules)) => (wave, rules),
        None => (0, Rules::guessed(least + (most - least) * drawn)),
    };
    w.foes.clear();
    w.attacks.clear();
    w.eggs.clear();
    w.lid_starts.clear();
    w.wave = wave;
    rules
}

/// The rules a recorded wave goes on by, a hazard 100's: what the game had for it is not in a row
fn rules_of(w: &World, table: &[AtHazard]) -> Rules {
    table
        .iter()
        .rfind(|r| r.0 == 100.0 && r.1 <= w.wave)
        .map_or(Rules::guessed(100.0), |r| r.2)
}

/// The Triple Inkstrike's number
const TRIPLE: u16 = 20014;

/// How one job is played
struct Play<'a> {
    net: Option<&'a Net>,
    look: Option<(&'a Net, Ahead)>,
    /// `greedy`, `sample`, `look` or `teach`
    how: &'a str,
    /// How much fewer lessers, drawn where none is given, up to `thin`
    level: Option<f32>,
    thin: f32,
    /// A wave drawn anew at a hazard between two
    fresh: Option<(f32, f32)>,
    /// How many of the jobs have the special, and goals
    special: f32,
    goals: f32,
}

/// Whether so many of the jobs' seeds are among those with a thing, by a number of the thing's own
fn drawn(seed: u64, own: u32, share: f32) -> bool {
    (Random::init32(seed as u32 ^ own).next() as f32) < share * u32::MAX as f32
}

/// One job from a row on, for `o.stop` frames at the most, and what took the player's HP
fn job(
    world: &mut Brain,
    mut public: World,
    o: &Options,
    seed: u64,
    p: &Play,
) -> Result<(Record, BTreeMap<&'static str, f64>)> {
    let learns = ["sample", "teach"].contains(&p.how);
    // The one special there are hands for, whatever the recording's was
    public.me.special = if drawn(seed, 0x3c6e_f372, p.special) {
        TRIPLE
    } else {
        0
    };
    world.paint.run = Some(Default::default());
    let mut vary = Random::init32(seed as u32 ^ 0x2545_f491);
    let mut unit = || vary.next() as f32 / u32::MAX as f32;
    let mut rules = rules_of(&public, &world.spawns.rules);
    let by = match p.fresh {
        Some(hazards) => {
            rules = fresh_wave(
                &mut public,
                &world.spawns.rules,
                hazards,
                !learns,
                &mut unit,
            );
            1.0
        }
        // The game's lowest hazard has a fourth of a hazard 100's
        None => p.level.unwrap_or_else(|| {
            if unit() < 0.3 {
                1.0
            } else {
                p.thin.min(4.0).powf(unit())
            }
        }),
    };
    if p.fresh.is_none() {
        vary_start(&mut public, by, p.level.is_none(), &mut unit);
    }
    let w = public.clone();
    let fc = world.prepare_note(&w);
    let fc = crate::decide::planner_forecast(&fc, &w);
    let goals = goals::list(world, &w, &fc);
    let world = &*world;
    let none = Vec::new();
    let mut judge = Judge::new(world, &w, &fc, &none, &goals, o.frames);
    judge.scene.job();
    let mut r = judge.begin_at(judge.start.clone());
    r.real = true;
    if let (Some(points), Some(nav)) = (&world.spawns.points, &world.nav) {
        r.at.wave_goes(Spawner::new(
            &w,
            rules,
            points.clone(),
            nav.water,
            seed as u32,
        ));
    }
    if by > 1.0 {
        r.at.thin(by, || unit() < 1.0 / by);
    }
    r.drift = (o.drift > 0.0).then(|| Box::new(Drift::new(o.drift, seed as u32 ^ 0x5bd1_e995)));
    let mut row = public.clone();
    let mut rng = Random::init32(seed as u32 ^ 0x5851_f42d);
    let mut stray = Random::init32(seed as u32 ^ 0x1b87_3593);
    let end = judge.horizon.min(o.stop.unwrap_or(i32::MAX));
    let mut damage = Damage {
        hp: r.at.hp(),
        ..Damage::default()
    };
    // The wave is over so many frames on
    let wave = w.timer - 2;
    // Half the jobs to learn from looks go by the net's own moves: it is to know what is best where it gets to by itself, too
    let own = p.how == "teach" && unit() < 0.5;
    let tries = p.how == "sample" && drawn(seed, 0x1f83_d9ab, lob_try()) || lob_try() >= 1.0;
    let mut out = Record::default();
    let (mut last, mut was) = (Move::default(), r.at.q());
    let mut keys: Vec<Key> = Vec::new();
    let mut errand = None;
    // The goal the net is given to learn by, since when, and what was left of it at the last move
    let paid = goals_share().is_some() && drawn(seed, 0x9b05_688c, p.goals);
    let mut by_goal = Random::init32(seed as u32 ^ 0x510e_527f);
    let mut goal: Option<(errands::Errand, i32, f32)> = None;
    // The kinds of all that was there: what is killed is told without the Snatchers, which are no bosses
    let mut kinds = BTreeMap::new();
    loop {
        let t = r.t();
        let over = r.over || t >= end || r.at.dead_at().is_some() || r.at.drowned();
        judge.arrivals(&mut r.at);
        row = r.at.row(world, &judge.scene, &row);
        kinds.extend(row.foes.iter().map(|s| (s.key(), s.raw.kind)));
        let mut state = tell(&r.at, &judge.scene, &row);
        let snatcher = |k: &Key| kinds.get(k) == Some(&crate::world::KIND_SNATCHER);
        state[8] =
            r.at.bosses_dead()
                .iter()
                .filter(|d| !snatcher(&d.0))
                .count() as f32;
        // What the goal lost since the last move, and as much again for its death
        let mut pay = 0.0;
        if let Some((e, since, was)) = goal.as_mut() {
            let of = row
                .foes
                .iter()
                .find(|s| Some(s.key()) == e.key && s.alive())
                .map(|s| left_now(&r.at, s));
            let dead = r.at.bosses_dead().iter().any(|d| Some(d.0) == e.key);
            pay = if dead {
                *was + 1.0
            } else {
                of.map_or(0.0, |x| (*was - x).max(0.0))
            };
            *was = of.unwrap_or(0.0);
            if dead || of.is_none() || t - *since >= GOAL_LASTS {
                goal = None;
            }
        }
        let mut x = see(world, &judge, &r.at, &row, was, last);
        if over {
            // The end's own state, for the last move's reward and the value of what would come
            if goals_share().is_some() {
                x.extend(goal_page(None, &row, r.at.q(), paid));
            }
            out.seen.extend(x);
            out.told.extend([-1.0, -1.0, -1.0, 0.0]);
            out.told.extend(state);
            out.told.extend([pay, 0.0]);
            break;
        }
        let told: Vec<Key> = bosses(&row, r.at.q()).iter().map(|s| s.key()).collect();
        if goals_share().is_some() {
            let mut advice = None;
            if paid {
                if goal.is_none() {
                    let mut unit = || by_goal.next() as f32 / u32::MAX as f32;
                    goal = draw_goal(world, &r.at, &row, &mut unit).map(|e| {
                        let of = row
                            .foes
                            .iter()
                            .find(|s| Some(s.key()) == e.key)
                            .map_or(0.0, |s| left_now(&r.at, s));
                        (e, t, of)
                    });
                }
                advice = goal
                    .as_mut()
                    .and_then(|(e, ..)| Some((e.next(world, &judge.scene, &r.at, &row)?, e.key?)));
                if advice.is_none() {
                    goal = None;
                }
            }
            x.extend(goal_page(advice, &row, r.at.q(), paid));
        }
        was = r.at.q();
        let (next, chance) = match (p.net, p.look) {
            (Some(net), Some((value, of))) => {
                let look = Look {
                    world,
                    judge: &judge,
                    net,
                    value,
                    of,
                    wave,
                    noise: (o.drift, o.feet),
                };
                let now = ahead::Now {
                    row: &row,
                    x: &x,
                    told: &told,
                    state: &state,
                    last,
                    keys: &keys,
                    errand,
                    begun: false,
                };
                let tried = look.tried(&r, &now, rng.next());
                errand = tried[0].errand.filter(|_| !own);
                let page = tried.iter().flat_map(|t| t.told());
                out.tries
                    .extend(page.chain(std::iter::repeat(-1.0)).take(5 * look.most()));
                if own {
                    choose(&net.say(&x), told.len(), &mut || {
                        Some(rng.next() as f32 / u32::MAX as f32)
                    })
                } else {
                    (tried[0].of, 0.0)
                }
            }
            (Some(net), None) => {
                let y = net.say(&x);
                let mut by = || (p.how != "greedy").then(|| rng.next() as f32 / u32::MAX as f32);
                let next = choose(&y, told.len(), &mut by);
                if tries {
                    lob_tried(world, &r.at, &told, &y, next)
                } else {
                    next
                }
            }
            (None, _) => (
                by_errands(world, &judge.scene, &r.at, &row, &mut errand),
                0.0,
            ),
        };
        out.seen.extend(x);
        out.told
            .extend([next.way as f32, next.gun as f32, next.long as f32, chance]);
        out.told.extend(state);
        out.told.extend([pay, f32::from(u8::from(goal.is_some()))]);
        out.moves += 1;
        if o.feet > 0.0 {
            let off = crate::spawner::normals(&mut stray).map(|x| x * o.feet);
            r.at.shove(world, off);
        }
        world_goes(true);
        let long = if p.look.is_some_and(|l| l.1.again) {
            EVERY
        } else {
            LONG[next.long]
        };
        for (m, of, till) in [(last, &keys, t + LATE), (next, &told, t + long)] {
            let from = r.t();
            let till = till.min(end);
            if from < till && !r.over && r.at.dead_at().is_none() && !r.at.drowned() {
                let presses = core::ptr::eq(of, &told);
                go(
                    &judge,
                    &mut r,
                    m,
                    of,
                    till,
                    presses.then_some(public.basket.unwrap_or(was)),
                );
            }
        }
        world_goes(false);
        damage.record(&mut r);
        (last, keys) = (next, told);
        if r.t() <= t {
            r.over = true;
        }
    }
    Ok((out, damage.by))
}

/// A run goes on by a move till a frame of it. `home`: where the basket is, for a move that begins here and may press the special
fn go(judge: &Judge, r: &mut Running, m: Move, told: &[Key], till: i32, home: Option<[f32; 3]>) {
    let from = r.t();
    let mut part = part_of(m, &r.at, told, till - from);
    if m.long == LONGS
        && let Some(home) = home
        && r.at.can_special(&judge.scene)
    {
        let first = m.gun.checked_sub(3).and_then(|k| told.get(k)).copied();
        let press = volley(judge, r, home, &part.act, first);
        judge.push_to(r, &press, till.min(from + crate::special::PRESS as i32));
        part.end = End::frames((till - r.t()).max(1) as u32);
    }
    judge.push_to(r, &part, till);
}

/// How many rows before a moment a job's world is told of: speeds, our last shots, the towers' sway
const BEFORE: usize = 24;

/// Where jobs begin: the cut rows, their tide
struct Moment {
    path: std::path::PathBuf,
    tide: u8,
    /// The most its lessers may be thinned: 1 for a row of a low hazard
    thin: f32,
    /// A wave's start, from which every job draws a wave of its own ([`fresh_wave`])
    go: bool,
}

/// A round as the standard input asks for it
struct Round<'a> {
    net: Option<Net>,
    /// Its value's net and how far it looks ahead, where the round is to
    look: Option<(Net, Ahead)>,
    out: &'a str,
    jobs: usize,
    seed: u64,
    how: &'a str,
    level: Option<f32>,
    /// The hazards of the waves drawn anew
    hazards: (f32, f32),
    special: f32,
    goals: f32,
}

impl<'a> Round<'a> {
    fn read(line: &'a str) -> Result<Self> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [weights, out, jobs, seed, how, level] = words[..] else {
            bail!("a round is <weights> <out> <jobs> <seed> <how> <level>");
        };
        let learns = ["sample", "teach"].contains(&how);
        let ends = |c| f32::from(u8::from(level.ends_with(c)));
        let looks = ["look", "teach"].contains(&how);
        let hazards = match level.trim_end_matches(['s', 'g']).strip_prefix('h') {
            Some(h) => {
                let (a, b) = h.split_once('-').unwrap_or((h, h));
                (a.parse()?, b.parse()?)
            }
            None => (100.0, 100.0),
        };
        Ok(Self {
            net: (weights != "-")
                .then(|| Net::read(weights, true))
                .transpose()?,
            look: looks
                .then(|| anyhow::Ok((Net::read(&format!("{weights}.v"), false)?, Ahead::set()?)))
                .transpose()?,
            out,
            jobs: jobs.parse()?,
            seed: seed.parse()?,
            how,
            level: level.parse().ok(),
            hazards,
            special: if learns { 1.0 } else { ends('s') },
            goals: match how {
                "sample" => goals_share().unwrap_or(0.0),
                "teach" => 0.0,
                _ => ends('g'),
            },
        })
    }

    /// Whether it is to learn from, and no exam
    fn learns(&self) -> bool {
        ["sample", "teach"].contains(&self.how)
    }
}

/// A brain that knows the rows before a moment, and the moment's own world
fn ready(world: &mut Brain, m: &Moment) -> Result<World> {
    let (_, mut rows) = gameplay_data::state::read_rows(&m.path)?;
    let foes = rows.iter_mut().filter_map(|r| r.salmonids.as_mut());
    foes.flatten().for_each(crate::fishlaw::place);
    let (last, before) = rows.split_last().context("no rows")?;
    if let Some(mut ink) = job::KeptInk::open(&m.path)? {
        ink.give(world, last.f);
    }
    let mut tracker = Tracker::default();
    for row in &before[before.len().saturating_sub(BEFORE)..] {
        if let Some(w) = tracker.see(row).filter(|w| w.in_job) {
            world.prepare_note(&w);
        }
    }
    tracker.see(last).context("no moment")
}

/// Some of a round's jobs from one moment, each in a copy of this process, which knows the rows before it
fn visit(
    world: &mut Brain,
    m: &Moment,
    o: &Options,
    r: &Round,
    slots: core::ops::Range<usize>,
) -> Result<()> {
    let w = ready(world, m)?;
    let play = Play {
        net: r.net.as_ref(),
        look: r.look.as_ref().map(|(v, of)| (v, *of)),
        how: r.how,
        level: r.level,
        thin: m.thin,
        fresh: m.go.then_some(r.hazards),
        special: r.special,
        goals: r.goals,
    };
    for slot in slots {
        // SAFETY: single-threaded; the copy plays and leaves
        let pid = unsafe { fork() };
        if pid == 0 {
            let one = || -> Result<()> {
                let (j, by) = job(world, w.clone(), o, r.seed.wrapping_add(slot as u64), &play)?;
                let mut bytes = Vec::with_capacity(8 + j.told.len() * 4 + j.seen.len() * 2);
                bytes.extend((j.moves as u32 + 1).to_le_bytes());
                bytes.extend((w.f as u32).to_le_bytes());
                j.told.iter().for_each(|x| bytes.extend(x.to_le_bytes()));
                j.seen
                    .iter()
                    .for_each(|x| bytes.extend(half(*x).to_le_bytes()));
                j.tries.iter().for_each(|x| bytes.extend(x.to_le_bytes()));
                if !r.learns() {
                    std::fs::write(format!("{}.{slot}.json", r.out), json!(by).to_string())?;
                }
                Ok(std::fs::write(format!("{}.{slot}", r.out), bytes)?)
            };
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(one));
            if let Ok(Err(e)) = &done {
                eprintln!("a job from {}: {e:#}", m.path.display());
            }
            leave(i32::from(!matches!(done, Ok(Ok(())))));
        }
        // SAFETY: our own child
        unsafe { wait4(pid, core::ptr::null_mut(), 0, core::ptr::null_mut()) };
    }
    Ok(())
}

/// An f32 as a half
fn half(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let e = ((b >> 23) & 0xff) as i32 - 112;
    let m = b & 0x7f_ffff;
    if e <= 0 {
        return sign;
    }
    if e >= 31 {
        return sign | 0x7bff;
    }
    let r = ((e as u32) << 10) | (m >> 13);
    let up = u32::from(m & 0x1fff > 0x1000 || (m & 0x3fff) == 0x3000);
    sign | (r + up).min(0x7bff) as u16
}

/// `gym-cut` ([the module](self))
pub fn cut(file: &str, folder: &Path) -> Result<()> {
    const BEFORE: usize = 60;
    let mut n = 0;
    for line in std::fs::read_to_string(file)?.lines() {
        let mut words = line.split_whitespace();
        let (Some(path), Some(_)) = (words.next(), words.next()) else {
            continue;
        };
        let bytes = std::fs::read(path)?;
        let layout = FileHeader::parse(&bytes)?.layout;
        let head = usize::from(layout.file_header);
        let mut rows: Vec<(usize, Row)> = Vec::new();
        let mut at = head;
        while let Some((row, size)) = Row::parse(&bytes[at..], &layout) {
            rows.push((at, row));
            at += size;
        }
        rows.iter_mut()
            .filter_map(|r| r.1.salmonids.as_mut())
            .flatten()
            .for_each(crate::fishlaw::place);
        let mut ink = ink_map::Journal::open(&Path::new(path).with_file_name(job::INK_FILE))?;
        let (mut reading, mut map) = (1, None);
        // `go`: the first row some frames after each wave's go;: a moment every so many frames of
        // the job
        let goes = || {
            let timer = |r: &(usize, Row)| r.1.timer_frames;
            let first = |k: &usize| {
                timer(&rows[*k]) <= 5992
                    && timer(&rows[*k]) > 5900
                    && *k > 0
                    && timer(&rows[*k - 1]) > 5992
            };
            (1..rows.len())
                .filter(first)
                .map(|k| rows[k].1.f)
                .collect::<Vec<u64>>()
        };
        let ends = [rows.first(), rows.last()].map(|r| r.map_or(0, |r| r.1.f));
        let frames = words
            .map(|f| match f.strip_prefix('+') {
                None if f == "go" => Ok(goes()),
                Some(by) => Ok((ends[0]..ends[1]).step_by(by.parse::<usize>()?).collect()),
                None => Ok(vec![f.parse()?]),
            })
            .collect::<Result<Vec<Vec<u64>>>>()?;
        for f in frames.into_iter().flatten() {
            let Some(i) = rows.partition_point(|r| r.1.f <= f).checked_sub(1) else {
                continue;
            };
            let from = i.saturating_sub(BEFORE);
            let mut tracker = Tracker::default();
            let w = rows[from..=i]
                .iter()
                .map(|r| tracker.see(&r.1))
                .last()
                .flatten();
            let good =
                |w: &World| w.in_job && !is_down(&w.me) && w.timer > 600 && w.basket.is_some();
            let Some(w) = w.filter(good) else { continue };
            while let Some(j) = ink.as_mut()
                && let Some(m) = j.at(reading).filter(|m| m.f <= w.f)
            {
                map = Some((m, j.atlas().to_vec()));
                reading += 1;
            }
            let Some((map, atlas)) = &map else { continue };
            let to = folder.join(format!("{n:05}"));
            std::fs::create_dir_all(&to)?;
            let end = rows.get(i + 1).map_or(at, |r| r.0);
            let kept = [&bytes[..head], &bytes[rows[from].0..end]].concat();
            std::fs::write(to.join("state.bin"), kept)?;
            ink_map::Writer::keep(&to.join(job::INK_FILE), map, atlas);
            println!("{} {} {}", to.join("state.bin").display(), w.tide, w.f);
            n += 1;
        }
    }
    Ok(())
}

/// What the waves are played without where a local file is not there: they go on, but in a world unlike
/// the game's
fn tell_missing(world: &Brain, stage: u8) {
    if crate::navtable::loaded(stage).is_none() {
        eprintln!("gym: no mesh of the stage (--navtable): lessers only walk straight at the feet");
    }
    if world.spawns.points.is_none() {
        eprintln!("gym: no spawn points (GB_SPAWN_POINTS): nobody comes after a moment's start");
    }
    if world.spawns.rules.is_empty() {
        eprintln!("gym: no table of hazards (--spawn-table): their numbers are a rough guess");
    }
}

/// `gym` ([the module](self))
pub fn run(
    file: &str,
    args: &[String],
    grid: &Path,
    spawns: impl Fn(&Path) -> Spawns,
) -> Result<()> {
    let o = Options::parse(args)?;
    let mut brains = BTreeMap::<u8, Brain>::new();
    let mut moments = Vec::new();
    for line in std::fs::read_to_string(file)?.lines() {
        let mut words = line.split_whitespace();
        let (Some(path), Some(tide)) = (words.next(), words.next()) else {
            continue;
        };
        let word = words.nth(1);
        let moment = Moment {
            path: Path::new(path).to_path_buf(),
            tide: tide.parse()?,
            thin: word.and_then(|w| w.parse().ok()).unwrap_or(8.0),
            go: word == Some("go"),
        };
        if let std::collections::btree_map::Entry::Vacant(e) = brains.entry(moment.tide) {
            let make = || -> Result<Brain> {
                let mut b = Brain::new(job::navigator(Some(grid), job::water_line(moment.tide))?);
                b.spawns = spawns(&moment.path);
                Ok(b)
            };
            // A short job here first, in a brain of its own: what the process reads once, its copies have
            let mut first = make()?;
            let w = ready(&mut first, &moment)?;
            tell_missing(&first, w.stage);
            errands::prepare(&mut first, moment.tide, w.pos());
            let short = Options {
                stop: Some(120),
                ..Options::parse(args)?
            };
            let plain = Play {
                net: None,
                look: None,
                how: "greedy",
                level: Some(1.0),
                thin: 1.0,
                fresh: None,
                special: 0.0,
                goals: 0.0,
            };
            job(&mut first, w, &short, 1, &plain)?;
            e.insert(make()?);
        }
        moments.push(moment);
    }
    ensure!(!moments.is_empty(), "no moment");
    println!(
        "ready {} moments, {} seen, {ACTS} acts, {GUNS} guns, {LONGS} longs, {TOLD} told",
        moments.len(),
        SEES + goals_share().map_or(0, |_| GOAL),
    );
    std::io::stdout().flush()?;
    let mut rng = Random::init32(o.seed as u32);
    let mut order: Vec<usize> = Vec::new();
    for line in std::io::stdin().lines() {
        let line = line?;
        let r = match Round::read(&line) {
            Ok(r) => r,
            Err(e) => {
                println!("{e:#}");
                continue;
            }
        };
        let (mut begun, mut running) = (0, 0);
        // An exam is always of the same moments, spread over all of them
        let visits = r.jobs.div_ceil(o.seeds);
        let mut exam: Vec<usize> = (0..visits).map(|i| i * moments.len() / visits).collect();
        while begun < r.jobs || running > 0 {
            if begun < r.jobs && running < o.jobs {
                if r.learns() && order.is_empty() {
                    order = (0..moments.len()).collect();
                    for k in (1..order.len()).rev() {
                        order.swap(k, rng.below(k as u32 + 1) as usize);
                    }
                }
                let from = if r.learns() { &mut order } else { &mut exam };
                let m = &moments[from.pop().expect("a moment")];
                let slots = begun..r.jobs.min(begun + o.seeds);
                begun = slots.end;
                // SAFETY: single-threaded; the copy plays its jobs and leaves
                let pid = unsafe { fork() };
                if pid == 0 {
                    let world = brains.get_mut(&m.tide).expect("its brain");
                    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        visit(world, m, &o, &r, slots)
                    }));
                    if let Ok(Err(e)) = &done {
                        eprintln!("{}: {e:#}", m.path.display());
                    }
                    leave(i32::from(!matches!(done, Ok(Ok(())))));
                }
                ensure!(pid > 0, "fork failed");
                running += 1;
                continue;
            }
            // SAFETY: any child of ours
            unsafe { wait4(-1, core::ptr::null_mut(), 0, core::ptr::null_mut()) };
            running -= 1;
        }
        println!("done {}", r.jobs);
        std::io::stdout().flush()?;
    }
    Ok(())
}
