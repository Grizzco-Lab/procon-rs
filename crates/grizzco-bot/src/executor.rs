//! The executor: the chosen sequence ([`crate::decide`]) run part by part through the brain's
//! own drive ([`Brain::drive`]), made again when the world leaves it.

use crate::brain::{Brain, Choice, Decision, Feet, GunClass, Hands, Layer, Name, Proposal, Shot};
use crate::danger::Forecast;
use crate::geom::Hyp;
use crate::geom::{flat, toward, unit2};
use crate::goals::{Goal, Key};
use crate::judge::Sample;
use crate::planner::{Asked, Found, LOOK, Looks, Planner, PlannerFeed, Program, QUICK, Rest};
use crate::rollout::ON_BOSS;
use crate::rollout::mind::{GunOn, Mind, Scene};
use crate::sequences::{Act, Gun, Part, Sequence};
use crate::tactics;
use crate::world::{Foe, World};

/// A ring shot with the pitch the mind chose, including a lob.
pub(crate) const RING_PAINT: Name = "plan ring";

/// A wall's foot and top can be in adjacent cells on different floors.
fn same_destination(a: [f32; 3], b: [f32; 3]) -> bool {
    flat(a, b) < 1.0 && ((a[1] - b[1]).abs() <= crate::nav::STEP)
}

/// How far past the gun's reach a boss is held for the gun apart from the feet at a present: its
/// shots' point may lie off where it stands by as much
const BOSSES_NEAR: f32 = 4.0;

/// And of an Eel's head's, which the head off its foreseen place by half as much again is
const HEAD_P95: [(f32, f32); 5] = [
    (0.0, 1.0),
    (15.0, 1.12),
    (30.0, 2.37),
    (60.0, 3.5),
    (120.0, 5.63),
];
/// How far an Eel's head may be off its foreseen place at an age of a run, frames
pub(crate) fn head_error(age: f32) -> f32 {
    at_age(&HEAD_P95, age)
}

/// A stand with nothing to shoot at paints from this much of the tank, with no bite within so many
/// frames
const PAINT_FROM: f32 = 0.6;
const PAINT_BITE: f32 = 60.0;
/// A Fish Stick's stand is looked for this often while the gun is on it, frames (the old brain's every present)
const FISH_STAND_EVERY: u64 = 16;
const STUCK_BLOCK: u64 = 600;
/// How near a way's place the feet are there, flat, at the least: the judge's own (`judge`'s `THERE`), as [`part_done`] has it
const ARRIVE_NEAR: f32 = 1.2;
/// How near a way's point the mind's feet went by it, flat, for its level to be one they were on
const ON_LEVEL_NEAR: f32 = 1.0;
/// How near a climb's top the feet go before a chain is going, as the look's `place` and `point`
/// moves ask (`rollout`'s `PLACE_ARRIVE`), and how near the part's top the top of the chain going
/// is for it to be the part's
const CLIMB_TOP_NEAR: f32 = 1.0;
const CLIMB_SAME_TOP: f32 = 1.5;

/// Frames from a row to the update its line acts in (two lines on their way, measured)
const LINE_LAG: i32 = 2;
/// Feet on the ground so long after a jump of a part's own ([`Act::Leap`]) have come down from it, and none other begins before this
const LEAP_DOWN: u64 = 12;
const LEAP_ONE: u64 = 75;
/// Feet at rest so long with the program's run gone on have been held up by something of the hands' own, frames
const STOOD: u64 = 10;
/// How far ahead on the track the feet steer, frames
pub(crate) const TRACK_AHEAD: i32 = 8;
/// The feet this far off the track's place at the frame have left it
const TRACK_HELD: f32 = 1.5;

/// The place of a track at a frame between its samples and the pace of the step it is in; none before its first and past its last
fn track_at(track: &[Sample], t: i32) -> Option<([f32; 3], crate::rollout::Pace)> {
    let k = track.iter().position(|s| s.t >= t)?;
    let b = &track[k];
    if b.t == t || k == 0 {
        return (b.t == t).then_some((b.q, b.pace));
    }
    let a = &track[k - 1];
    let u = (t - a.t) as f32 / (b.t - a.t) as f32;
    let q = core::array::from_fn(|i| a.q[i] + (b.q[i] - a.q[i]) * u);
    Some((q, b.pace))
}

/// The program that has the hands
pub(crate) struct Committed {
    pub n: u32,
    pub seq: Sequence,
    /// Its run, a sample every few frames from `began_f`
    pub track: Vec<Sample>,
    /// The frame each of its parts ends at in its run, from `began_f`
    program_ends: Vec<i32>,
    /// Its run lives
    lives: bool,
    /// The row it was made of
    pub began_f: u64,
    /// The part going on, the row its clock runs from, the eggs banked then and the Eel its feet were on
    pub part: usize,
    pub part_f: u64,
    part_banked: i16,
    /// The present the part was taken up at
    part_began: u64,
    /// The row the program was first made of, and how many looks have kept it
    pub first_f: u64,
    pub kept: u32,
}

/// A value at an age, in line between the known ages, the last held on
fn at_age(table: &[(f32, f32)], age: f32) -> f32 {
    let Some(first) = table.first() else {
        return 0.0;
    };
    if age <= first.0 {
        return first.1;
    }
    for w in table.windows(2) {
        if age <= w[1].0 {
            return w[0].1 + (w[1].1 - w[0].1) * (age - w[0].0) / (w[1].0 - w[0].0);
        }
    }
    table[table.len() - 1].1
}

/// A set of threads that look ahead ([`crate::planner`]) and the look they have under way
pub(crate) struct Lookers {
    pub threads: Vec<Planner>,
    /// The programs found of the look under way, each with its row
    found: Vec<(World, Found)>,
    /// The row of the look under way, and of the last one
    asked_f: Option<u64>,
    last_asked: u64,
    /// How many threads the look under way was asked of
    asked_of: usize,
    /// How old the looks are as they come, frames: a high share of them, up at once and down slowly
    age_most: f32,
}

impl Lookers {
    fn new(another: impl Fn() -> Planner, looks: Looks) -> Self {
        Self {
            threads: (0..looks.threads).map(|_| another()).collect(),
            found: Vec::new(),
            asked_f: None,
            last_asked: 0,
            asked_of: 0,
            age_most: looks.late as f32 + if looks.size.quick { 0.0 } else { 5.0 },
        }
    }
}

/// The threads that look ahead of the drive, wide and quick, and the last wide look's programs whole from its row, its best first
pub(crate) struct Ahead {
    wide: Lookers,
    quick: Lookers,
    leaves: (u64, Vec<Vec<Part>>),
}

impl Ahead {
    pub(crate) fn threads(&mut self) -> impl Iterator<Item = &mut Planner> {
        self.wide.threads.iter_mut().chain(&mut self.quick.threads)
    }

    fn of(&mut self, quick: bool) -> &mut Lookers {
        if quick {
            &mut self.quick
        } else {
            &mut self.wide
        }
    }
}

impl Committed {
    /// Where a program judged from a row is `age` frames on: the part the hands have then, and the frame of the program it began at
    fn part_at(ends: &[i32], age: i32) -> (usize, i32) {
        let part = ends.iter().position(|e| *e > age).unwrap_or(ends.len());
        (part, if part == 0 { 0 } else { ends[part - 1] })
    }

    /// Whether the run of a way's part had it there some frames ago, and the feet are about where
    /// it was then
    fn run_there(&self, w: &World) -> bool {
        const LATE: i32 = 8;
        let Some((part, &end)) = self.part().zip(self.program_ends.get(self.part)) else {
            return false;
        };
        if !part.end.arrived || !matches!(part.act, Act::Go(_)) {
            return false;
        }
        let start = self.part.checked_sub(1).map_or(0, |i| self.program_ends[i]);
        let t = start + w.f.saturating_sub(self.part_f) as i32 + LINE_LAG;
        t >= end + LATE
            && end - start < part.end.frames as i32
            && w.me.under_feet != crate::walls::AIR
            && track_at(&self.track, end).is_some_and(|(q, _)| {
                flat(q, w.pos()) <= TRACK_HELD
                    && (q[1] - w.pos()[1]).abs() <= crate::judge::THERE_HIGH
            })
    }

    /// What the run has the gun on next, and the boss it has it on
    fn gun_on(&self, now: u64) -> Option<(u16, Option<Key>)> {
        let t = now.saturating_sub(self.began_f) as i32;
        self.track.iter().find(|s| s.t > t)?.gun
    }

    /// The part going on
    fn part(&self) -> Option<&Part> {
        self.seq.parts.get(self.part)
    }
}

/// Whether a part is done at a present, by the world: its time, its place, its boss, the head, the
/// tank, an egg, what it was to clear: as [`crate::judge`] ends it in a run. How far ahead a run
/// looks for the step it is to jump
const RUN_STEP: f32 = 1.6;

/// Whether the feet are down again from the jump of a part, begun at a frame. Where hops are a move one part's jump can follow another's at once: a part is
/// done with the first landing in it
fn leap_done(w: &World, part: &Part, leap_f: Option<u64>) -> bool {
    if !matches!(part.act, Act::Leap { .. }) {
        return false;
    }
    leap_f.is_some_and(|f| (f + LEAP_DOWN..f + LEAP_ONE).contains(&w.f))
        && w.me.under_feet != crate::walls::AIR
}

fn part_done(w: &World, part: &Part, part_f: u64, banked: i16) -> bool {
    let end = &part.end;
    let p = w.pos();
    if w.f.saturating_sub(part_f) >= u64::from(end.frames) {
        return true;
    }
    if end.arrived {
        let there = |to: [f32; 3], near: f32| {
            flat(p, to) <= near
                && (p[1] - to[1]).abs() <= crate::judge::THERE_HIGH
                && w.me.under_feet != 5
        };
        let arrived = match &part.act {
            Act::Go(r) => there(r.to, r.near.max(ARRIVE_NEAR)),
            // Hand the next leg the same landing the wall controller accepts. Stopping on the way
            // up can send the fallback away from the face
            Act::Climb { up, .. } => {
                let near = if up.ink_wall() { 3.0 } else { 1.2 };
                flat(p, up.top) <= near && up.supported_at_top(w)
            }
            // Standing on its top, at its middle as the mind's swim up the side puts them: at its
            // lip, where the kid's feet read ground for a row or two and its body holds it beside
            // the top, the next part let go of the stick and the feet fell
            // ([`crate::sequences`])
            Act::Column {
                axis,
                top,
                up: true,
                ..
            } => tactics::on_the_top(w, *axis, *top),
            _ => false,
        };
        if arrived {
            return true;
        }
    }
    // A Fish Stick's strip is done when the swim up it has begun
    if let Act::Column { up: false, .. } = part.act
        && crate::walls::on_wall(w)
    {
        return true;
    }
    if end.dead
        && let Some(k) = part.gun.boss()
        && !w.foes.iter().any(|s| s.key() == k && s.alive())
    {
        return true;
    }
    if end.ink.is_some_and(|x| w.me.ink >= x) {
        return true;
    }
    if end.banked && w.team_banked > banked {
        return true;
    }
    end.taken && w.held > 0
}

/// Whether a part held on a Fish Stick's top till what stands under it comes up ([`crate::sequences::End::rise`]) is done: it comes up
/// within the part's margin, `rise_in` being the frames before it does ([`Brain::rise_in`]), as the judge's run of it ends it
fn rise_done(part: &Part, rise_in: Option<f32>) -> bool {
    part.end
        .rise
        .is_some_and(|margin| rise_in.is_some_and(|t| t <= margin))
}

/// A Fish Stick's paint part is not done while the wall move paints its strip (`strip_of`: the top
/// of the wall whose strip is being painted, [`crate::walls::WallMove::painting`]): the drive's
/// climb is one wall move, the swim after the strip, and the plan's paint part ended by the mind's
/// clock with the strip half done had its swim part go on at the foot, overdue or "done early" by
/// turns
fn column_paint_held(part: &Part, strip_of: Option<[f32; 3]>) -> bool {
    match (&part.act, strip_of) {
        (
            Act::Column {
                axis,
                top,
                up: false,
                ..
            },
            Some(t),
        ) => flat(t, [axis[0], *top, axis[2]]) < 3.0 && (t[1] - top).abs() < 1.0,
        _ => false,
    }
}

impl Brain {
    /// Look ahead on threads: `make` builds each its brain, and again where one dies ([`crate::planner::Died`])
    pub fn start_planner(
        &mut self,
        make: impl Fn() -> anyhow::Result<Brain> + Send + Sync + 'static,
    ) {
        let make = alloc::sync::Arc::new(make);
        let another = || {
            let same = make.clone();
            Planner::start(move || same())
        };
        self.ahead = Some(Ahead {
            wide: Lookers::new(another, LOOK),
            quick: Lookers::new(another, QUICK),
            leaves: Default::default(),
        });
    }

    /// The threads' rows from a feed of their own from now on, that a row read goes to them at once
    pub fn planner_feed(&mut self) -> Option<PlannerFeed> {
        self.ahead.as_mut().map(|a| PlannerFeed::of(a.threads()))
    }

    /// The present by the program under way: past the parts that are done, and the part that goes on has the drive. The forecast back where
    /// there is none, for the brain's own move
    pub(crate) fn decide_by_plan(&mut self, w: &World) -> Result<Decision, Box<Forecast>> {
        let _decks = crate::lidtop::put_row(w);
        let noted = self.prepare_note(w);
        // The hands hold the world against the forecast the program's run had; the brain's own move, its own
        let flown = crate::decide::planner_forecast(&noted, w);
        let fc = &flown;
        for p in self.ahead.iter_mut().flat_map(Ahead::threads) {
            p.row(w, &self.paint, self.last_sent);
        }
        self.take_found(w, LOOK);
        self.take_found(w, QUICK);
        // The click owns the pad till the game has taken it, a retry and any missing rows included. The looks keep replacing its
        // continuation in the meantime
        if self.special.pressing().is_some() {
            let decision = self.press_special(w);
            self.ask_looks(w);
            return Ok(decision);
        }
        // Which Fish Stick's fish the gun is on
        let pillar = self
            .plan_running
            .as_ref()
            .and_then(|c| c.part()?.gun.boss())
            .is_some_and(|k| {
                w.foes
                    .iter()
                    .any(|s| s.key() == k && s.raw.kind == crate::world::KIND_PILLAR)
            });
        if pillar {
            self.fish_here(w);
        }
        // And for a climb up one for its eggs, its stand and strip
        let column = self
            .plan_running
            .as_ref()
            .and_then(|c| c.part())
            .is_some_and(|p| matches!(p.act, Act::Column { .. } | Act::Eggs));
        if column && (self.column_plan.is_none() || w.f.is_multiple_of(FISH_STAND_EVERY)) {
            self.plan_column(w, fc);
        }
        // Out of the water and off a drop the feet are the brain's reflex, but for a program made in this very flight that lives, whose run
        // flies as the feet do, and a part's own jump onto what no map has
        let mut reflex = Vec::new();
        self.water(w, &mut reflex);
        self.fall_clear(w, fc, &mut reflex);
        let flown = w.me.under_feet & 1 == 1
            && self
                .plan_running
                .as_ref()
                .is_some_and(|c| c.lives && c.began_f >= self.air_from.max(self.knocked_from));
        let leaps = self
            .plan_running
            .as_ref()
            .and_then(|c| c.part())
            .is_some_and(|p| matches!(p.act, Act::Leap { .. }));
        if flown && !leaps {
            self.swim_jump = None;
        }
        if !flown
            && !leaps
            && let Some(r) = reflex
                .into_iter()
                .max_by(|a, b| a.value.total_cmp(&b.value))
        {
            let choice = Choice::alone(r, "plan reflex");
            self.ask_looks(w);
            return Ok(self.drive(w, fc, choice));
        }
        // What stands under the feet on a Fish Stick's top comes up in so many frames ([`crate::sequences::End::rise`])
        let rise_in = self.rise_in(w);
        // The top of the wall whose strip the wall move is painting ([`column_paint_held`])
        let strip_of = self.wall.filter(|m| m.painting(w.f)).map(|m| m.up.top);
        while let Some(c) = self.plan_running.as_mut()
            && let Some(part) = c.seq.parts.get(c.part)
        {
            if let Act::Special(v) = &part.act {
                if !self.special.played() {
                    break;
                }
                self.special.retarget(w.f, v);
            } else if column_paint_held(part, strip_of)
                || (!part_done(w, part, c.part_f, c.part_banked)
                    && !c.run_there(w)
                    && !rise_done(part, rise_in)
                    && !leap_done(w, part, self.leap_f))
            {
                break;
            }
            c.part += 1;
            c.part_f = w.f;
            c.part_banked = w.team_banked;
            c.part_began = w.f;
        }
        if let Some(program) = self.plan_running.as_ref()
            && let Some(Part {
                act: Act::Special(v),
                ..
            }) = program.part()
        {
            if self.special.begin(w, program.began_f, v) {
                let decision = self.press_special(w);
                self.ask_looks(w);
                return Ok(decision);
            }
            // Stale forecast, empty stock or a different weapon
            self.plan_running = None;
        }
        self.ask_looks(w);
        // Past its last part the next program is on its way: where the feet are, the gun on what comes
        let part = match self.plan_running.as_ref() {
            Some(c) => c.part().cloned(),
            None => return Err(Box::new(noted)),
        };
        let part = part.unwrap_or_else(|| Part::hold(60, Gun::Comers));
        let choice = self.choice_of(w, fc, &part);
        Ok(self.drive(w, fc, choice))
    }

    /// What is left of the program under way, a Fish Stick's climb as its wall move has it left; none where nothing is
    fn rest_now(&self, w: &World) -> Option<Rest> {
        let c = self.plan_running.as_ref()?;
        c.part()?;
        let left = &c.seq.parts[c.part..];
        let (mut parts, mut part_f) = self
            .column_rest(w, left)
            .map_or_else(|| (left.to_vec(), c.part_f), |p| (p, w.f));
        if let Some(remaining) = self.special.left(w.f)
            && let Some(p) = parts
                .first_mut()
                .filter(|p| matches!(p.act, Act::Special(_)))
        {
            p.end.frames = remaining;
            part_f = w.f;
        }
        Some(Rest {
            n: c.n,
            part: c.part,
            began: c.part_f,
            part_f,
            parts,
        })
    }

    fn ask_looks(&mut self, w: &World) {
        self.ask_look(w, LOOK);
        self.ask_look(w, QUICK);
    }

    /// Ask a set of threads for the next program, of this row and what is left of the one under way, once the last look is done with: each
    /// that is free a share
    fn ask_look(&mut self, w: &World, looks: Looks) {
        let quick = looks.size.quick;
        // The quicker looks are of what a wide one has found
        if quick && self.plan_running.is_none() {
            return;
        }
        let Some(ahead) = self.ahead.as_mut() else {
            return;
        };
        let q = ahead.of(quick);
        let free = q.threads.iter().filter(|p| p.idle()).count();
        // The one left behind may still be on the last
        if q.asked_f.is_some()
            || w.f < q.last_asked + looks.every
            || free + 1 < q.threads.iter().filter(|p| !p.gone()).count()
        {
            return;
        }
        let late = q.age_most.ceil() as u32 + LINE_LAG as u32;
        let late = if quick {
            late.clamp(3, 12)
        } else {
            late.clamp(8, 26)
        };
        let leaves: Vec<Sequence> = if quick {
            let (from, all) = &ahead.leaves;
            let gone = w.f.saturating_sub(*from) as u32 + late;
            all.iter()
                .map(|parts| crate::decide::tree::cut(parts, gone).1)
                .filter(|parts| !parts.is_empty())
                .map(|parts| Sequence::new("the last tree's", parts))
                .collect()
        } else {
            Vec::new()
        };
        let rest = self.rest_now(w);
        self.tell_strips(w.f);
        self.plan_blocks.retain(|(_, until)| *until > w.f);
        let special = self.special.for_look(w.f);
        let Some(q) = self.ahead.as_mut().map(|a| a.of(quick)) else {
            return;
        };
        let mut sent = false;
        for (i, p) in q.threads.iter_mut().filter(|p| p.idle()).enumerate() {
            let asked = Asked {
                special: special.clone(),
                leaves: leaves.clone(),
                rest: rest.clone(),
                tree: crate::decide::tree::Ask {
                    size: looks.size,
                    late,
                    share: (i, free),
                    f: w.f,
                },
            };
            sent |= p.look(asked, &self.paint, &self.plan_blocks);
        }
        if sent {
            q.asked_f = Some(w.f);
            q.last_asked = w.f;
            q.asked_of = free;
        }
    }

    /// The threads' programs come since the last present: once all have, or the wait is over, the best of them has the hands. A wide look's are
    /// the quicker looks' to choose among, but where nothing is under way
    fn take_found(&mut self, w: &World, looks: Looks) {
        let quick = looks.size.quick;
        let Some(q) = self.ahead.as_mut().map(|a| a.of(quick)) else {
            return;
        };
        let of = q.asked_f;
        for p in &mut q.threads {
            while let Some(a) = p.come() {
                if let Some(found) = a.found
                    && Some(a.world.f) == of
                {
                    q.found.push((*a.world, *found));
                }
            }
            let died = p.take_died();
            self.plan_json
                .extend(died.into_iter().map(|(n, d)| d.json(n, w.f)));
        }
        let Some(of) = of else { return };
        let out = q.threads.iter().filter(|p| p.looking(of)).count();
        let (age, come) = (w.f.saturating_sub(of), q.found.len());
        let early = come == 0 || (come + 1 < q.asked_of && age < looks.wait);
        if out > 0 && (early || age < looks.wait.min(9)) {
            return;
        }
        let over = age as f32 - q.age_most;
        q.age_most += over * if over > 0.0 { 0.7 } else { 0.1 };
        q.asked_f = None;
        let mut all = core::mem::take(&mut q.found);
        // An answer already on its way when the feet failed to rise could put them straight back on the failed wall
        all.retain(|(_, q)| !self.repeats_failed_wall(&q.program.seq, w.f));
        all.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
        let lines: Vec<_> = all.iter().map(|(_, q)| q.line.clone()).collect();
        let n = all.len();
        if !quick
            && let Some(from) = all.first().map(|(made_of, _)| made_of.f)
            && let Some(ahead) = self.ahead.as_mut()
        {
            let whole = |(_, a): &(World, Found)| {
                core::iter::once(a.program.seq.parts.clone())
                    .chain(a.others.iter().cloned())
                    .collect::<Vec<_>>()
            };
            ahead.leaves = (from, all.iter().flat_map(whole).collect());
            if self
                .plan_running
                .as_ref()
                .is_some_and(|c| c.part().is_some())
            {
                self.plan_json.push(serde_json::json!({
                    "kind": "tree", "f": w.f, "made_of": from, "age": w.f - from, "score": all[0].1.score, "out": out, "shares": n, "of": lines,
                    "leaves": ahead.leaves.1.len(),
                }));
                return;
            }
        }
        let Some((made_of, found)) = all.into_iter().next() else {
            return;
        };
        // A late answer from before a refusal or click must not put that use back on the pad, nor one that knows nothing of the click
        // take it off
        let parts = &found.program.seq.parts;
        if self.special.stale(made_of.f)
            || self.special.current.as_ref().is_some_and(|cast| {
                (!cast.confirmed || made_of.f < cast.first)
                    && !matches!(parts.first().map(|p| &p.act), Some(Act::Special(v)) if **v == cast.volley)
            })
        {
            return;
        }
        self.special.forecast(&found.line);
        let kept = found.kept && self.plan_running.is_some();
        self.plan_n += u32::from(!kept);
        let v = &found.program.verdict;
        self.plan_json.push(serde_json::json!({
            "kind": "look", "n": self.plan_n, "f": w.f, "made_of": made_of.f, "age": w.f - made_of.f, "kept": kept, "score": found.score,
            "quick": quick, "out": out, "shares": n, "of": lines, "alive": v.alive, "ends_hp": v.hp,
            "kills": v.kills.iter().map(|k| serde_json::json!([k.key.0, k.at])).collect::<Vec<_>>(),
            "hits": v.hits.iter().map(|h| serde_json::json!([h.at, h.takes, h.by])).collect::<Vec<_>>(),
            "parts": parts.iter().take(4).map(|p| p.says()).collect::<Vec<_>>(),
            "track": track_json(&found.program.track),
        }));
        self.begin_program(w, &made_of, found.program, found.of);
    }

    /// A program has the hands from where it is now, its row some frames ago
    fn begin_program(
        &mut self,
        w: &World,
        made_of: &World,
        program: Program,
        of: Option<(u32, usize, u64)>,
    ) {
        let ends = program.verdict.part_ends.clone();
        let age = w.f.saturating_sub(made_of.f) as i32;
        let (due, _) = Committed::part_at(&ends, age);
        let mut c = Committed {
            n: self.plan_n,
            seq: program.seq,
            track: program.track,
            program_ends: ends,
            lives: program.verdict.alive,
            began_f: made_of.f,
            part: 0,
            part_f: made_of.f,
            part_banked: made_of.team_banked,
            part_began: made_of.f,
            first_f: made_of.f,
            kept: 0,
        };
        // An event already seen can no longer be read off this row. Carry the hands' progress over the common prefix, even if the run
        // arrived later
        if let Some((n, first, began)) = of
            && let Some(old) = self.plan_running.as_ref()
            && old.n == n
            && old.part >= first
            && (old.part > first || old.part_f == began)
        {
            if c.n == old.n {
                c.first_f = old.first_f;
                c.kept = old.kept + 1;
            }
            let same = |(a, b): (&Part, &Part)| a.act == b.act && a.gun == b.gun;
            let common = old.seq.parts[first..]
                .iter()
                .zip(&c.seq.parts)
                .take_while(|p| same(*p))
                .count();
            c.part = (old.part - first).min(common);
            if c.part > 0 {
                c.part_f = old.part_f;
                c.part_banked = old.part_banked;
            }
            if c.part < common && first + c.part == old.part {
                // `Rest::left` has already taken off the time before made_of
                c.part_began = old.part_began;
                c.part_banked = old.part_banked;
            } else {
                c.part_began = c.part_f;
            }
        }
        while c.part < due
            && let Some(p) = c.part()
        {
            if let Act::Special(v) = &p.act {
                if !self.special.played() {
                    break;
                }
                self.special.retarget(w.f, v);
            }
            if !part_done(w, p, c.part_f, c.part_banked)
                && !rise_done(p, self.rise_in(w))
                && !leap_done(w, p, self.leap_f)
            {
                break;
            }
            c.part_f = (c.part_f + u64::from(p.end.frames)).min(w.f);
            c.part += 1;
            c.part_began = c.part_f;
            c.part_banked = w.team_banked;
        }
        self.plan_running = Some(c);
    }

    /// The program that ends here before its end, and why: written down
    fn plan_ends(&mut self, w: &World, why: &str) {
        if let Some(c) = self.plan_running.take() {
            self.plan_json.push(serde_json::json!({
                "end": c.n, "f": w.f, "t": w.f.saturating_sub(c.first_f), "why": why, "part": c.part, "parts": c.seq.parts.len(),
                "hp": w.me.hp, "kept": c.kept,
            }));
        }
    }

    /// The programs taken up and their ends since the last call, a line of JSON each
    pub fn take_plan_lines(&mut self) -> Vec<serde_json::Value> {
        core::mem::take(&mut self.plan_json)
    }

    /// Whether the planner has the feet and the hands at a present: a wave going on, on one's feet, before its end
    pub(crate) fn plannable(&self, w: &World) -> bool {
        !w.before_go() && w.timer > 0 && w.me.hp > 0 && w.basket.is_some() && self.nav.is_some()
    }

    /// The eggs lying that are to be got, where they come down
    pub(crate) fn eggs_lying(&self, w: &World) -> Vec<[f32; 3]> {
        w.eggs
            .iter()
            .filter(|e| crate::geom::finite(e.position) && crate::world::egg_to_get(e))
            .map(|e| self.egg_at(e))
            .collect()
    }

    fn repeats_failed_wall(&self, seq: &Sequence, f: u64) -> bool {
        seq.parts.iter().any(|p| {
            matches!(p.act, Act::Climb { up, .. } if up.ink_wall() && self.wall_left(up.top, f))
        })
    }

    /// An inked lane that did not go needs a new plan now. The look ahead
    /// does not hear of it otherwise, so it is told as of a climb that got stuck.
    pub(crate) fn ink_wall_failed(&mut self, w: &World, up: crate::walls::Up, reason: &str) {
        self.plan_ends(w, reason);
        self.strips
            .retain(|m| !crate::wall_ink::same_lane(&m.up, &up));
        self.plan_blocks.retain(|(_, until)| *until > w.f);
        self.plan_blocks.push((up.base, w.f + STUCK_BLOCK));
    }

    /// A plan's parts from its part going on where that part is a Fish Stick's climb the drive's
    /// wall move is on (its top that column's, as [`crate::sequences::Enumerator`]'s climb under
    /// way finds it): its climb's parts as that move has them left from where the feet are
    /// ([`crate::walls::WallMove::column_left`]: the strip's paint left at the stand, then the swim
    /// up the side), part for part so that its own parts and its way on stay as many (a paint part
    /// whose strip is done kept for a frame), the parts after them as they were; none where nothing
    /// is changed
    fn column_rest(&self, w: &World, parts: &[Part]) -> Option<Vec<Part>> {
        let (axis, top, paints) = match parts.first().map(|p| &p.act) {
            Some(Act::Column { axis, top, up, .. }) => (*axis, *top, !*up),
            _ => return None,
        };
        let m = self.wall.filter(|m| {
            flat(m.up.top, [axis[0], top, axis[2]]) < 3.0 && (m.up.top[1] - top).abs() < 1.0
        })?;
        let (paint, swim) = m.column_left(w.pos())?;
        // Its swim part alone with the strip still being painted (its paint part ended by its frames): a part more, which is not done here
        if !paints && paint > 0.0 {
            return None;
        }
        let climb = parts
            .iter()
            .take_while(|p| matches!(p.act, Act::Column { axis: a, .. } if flat(a, axis) < 1.0))
            .count();
        let mut out =
            crate::sequences::column_parts(axis, top, paints.then_some(paint.max(1.0)), swim);
        if out.len() != climb {
            return None;
        }
        out.extend(parts[climb..].iter().cloned());
        Some(out)
    }

    /// A part as the drive's choice: the feet as it has them, the gun as the judge's mind has it on
    pub(crate) fn choice_of(&mut self, w: &World, fc: &Forecast, part: &Part) -> Choice {
        let name: Name = "plan";
        self.hands_said.clear();
        {
            // R is down for a bomb, or its bomb about to leave: it has the hands and the feet whatever the part is by now
            let mut hand = Vec::new();
            self.bomb_in_hand(w, &mut hand);
            if let Some(mut p) = hand.pop() {
                (p.hands_as_the_mind, p.turns_as_the_mind) = (true, true);
                let mut c = Choice::alone(p, "a bomb in the hands");
                c.throw_aimed = true;
                return c;
            }
        }
        if matches!(part.act, Act::Eggs) {
            let mut c = self.eggs_choice(w, fc, part);
            // The feet go the mind's way of eggs, as its runs of the part have them
            // ([`Brain::egg_way_of_world`], the one code of it), but for a throw, which the egg
            // tactics aim and make: the drive's own way to an egg, its router's path by the map's
            // cell centres, went 11 degrees off the mind's straight one at its first step on open
            // ground
            let throw_going = self.throw_under_way.is_some();
            let throws = matches!(c.hands, Hands::A | Hands::AB) || c.throw_aimed;
            let to = self.egg_way_of_world(w, throw_going);
            if !throws {
                let q = w.pos();
                // The mind's feet jump a small step on it. The body stops at its foot with every
                // way on free by the map
                let step = to.and_then(|t| self.step_on_the_way(q, t)).filter(|up| {
                    up.top[1] - q[1] <= crate::nav::JUMP_UP_ENEMY
                        || self.paint.owner(q[0], q[2], w.f).0 != crate::paint::Owner::Enemy
                });
                c.feet.feet = match (step, to.map(|t| toward(q, t)).filter(|d| *d != [0.0, 0.0])) {
                    (Some(up), _) => Feet::Wall(up),
                    (None, Some(d)) => Feet::Dir(d),
                    (None, None) => Feet::Stay,
                };
                c.feet.swim = true;
                c.feet.turns_as_the_mind = true;
                c.feet.hands_as_the_mind = step.is_none();
                self.hands_said.push(if step.is_some() {
                    "a step on the eggs' way"
                } else {
                    "the mind's egg way"
                });
                if step.is_none()
                    && c.gun.is_some()
                    && self.plan_gun_on.is_some_and(|r| r != ON_BOSS)
                {
                    c.feet.fires = true;
                    self.tap_waits(w.f);
                    self.hands_said.push("lesser hands");
                }
            }
            return c;
        }
        if matches!(part.act, Act::Column { .. }) {
            return self.column_choice(w, fc, part);
        }
        let says = part.says();
        let mut feet = Proposal::new(Layer::Work, 1.0, name, says.clone());
        feet.turns_as_the_mind = true;
        feet.paints_ahead = matches!(part.gun.own(), Gun::PaintAhead);
        feet.paint_way = match part.act {
            Act::Run(d) if feet.paints_ahead => Some(d),
            _ => None,
        };
        let silent = matches!(
            part.gun.own(),
            Gun::Meet | Gun::PaintAhead | Gun::Ring(_) | Gun::Bomb(_)
        );
        // A way to a wall's foot with the climb up it next: the climb's own ask from now on, as the
        // look's `point` and `place` go to a place up there by the map's way and the chain begins
        // where the way's next step is the wall, painting from where its band is
        let climb_next = match &part.act {
            Act::Go(r) => self.plan_running.as_ref().and_then(|c| {
                match c.seq.parts.get(c.part + 1).map(|p| &p.act) {
                    // Routing directly to the top can paint the tall face from the
                    // lower floor instead of jumping onto the planned approach.
                    Some(Act::Climb { up, .. })
                        if flat(up.base, r.to) < CLIMB_SAME_TOP
                            && (up.base[1] <= w.pos()[1] + crate::nav::STEP
                                && !self.wall.is_some_and(|m| m.jumping(w))) =>
                    {
                        Some(*up)
                    }
                    _ => None,
                }
            }),
            _ => None,
        };
        // A held wall needs no paint stand. Follow the planned route to its foot, including any
        // turn or drop, before taking the face
        let over = |up: &crate::walls::Up| {
            w.pos()[1] > up.base[1] + crate::nav::STEP
                && !crate::walls::on_wall(w)
                && !self.wall.is_some_and(|m| m.committed(w))
        };
        let climb_next = climb_next.filter(|up| {
            !over(up)
                && !(flat(w.pos(), up.base) > 1.25
                    && self.stage_ink(up, w.f).is_some_and(|h| h >= up.top[1]))
        });
        // A timed-out approach can end below its destination. Trimming the
        // path to that position would discard the very step needed to arrive.
        let step = match &part.act {
            Act::Go(r)
                if part.end.arrived && climb_next.is_none() && r.points.last() == Some(&r.to) =>
            {
                self.required_step(&r.points, w.pos())
            }
            Act::Run(d) => self.step_on_the_run(w, *d),
            Act::Flee => {
                let d = self.minds_way_off(w, fc);
                self.step_on_the_run(w, d)
            }
            _ => None,
        };
        match &part.act {
            Act::Go(_) | Act::Run(_) | Act::Flee if let Some(up) = step => {
                feet.feet = Feet::Wall(up);
                feet.swim = true;
                self.hands_said.push("required step");
            }
            Act::Go(route) if let Some(up) = climb_next => {
                self.climb_feet(&mut feet, &up, w);
                self.hands_said.push("climb next");
            }
            Act::Go(r) => {
                let mut r = self.as_the_mind_arrived(r);
                r.points = self.on_the_minds_levels(&r.points);
                // Over the place but a floor above it the feet are on a rim, and there is on past
                // it
                let near = if crate::rollout::floor_above(w.pos(), r.to) {
                    0.1
                } else {
                    r.near.max(0.6)
                };
                feet.feet = Feet::To(r.to, near);
                // A way to a place is swum with the trigger held ([`crate::swimway`])
                feet.swim = silent || crate::swimway::swum(part);
                self.lay_path(w, &r);
            }
            // Up a wall as the brain goes up one: to its top by the map's own way, the wall being
            // the way's next step up, the drive's chain on it (`up_next`); the plan's own foot of
            // it may be where the feet cannot stand As the brain's own climb asks it: the look's
            // `climb` move holds the wall's chain once one is going, by its own Up (`Feet::Wall`),
            // a squid, and before that a place up there goes by the map's way, the wall its next
            // step, as `point` and `place` do (`Feet::To` within `PLACE_ARRIVE`)
            Act::Climb { up, .. } => {
                self.climb_feet(&mut feet, up, w);
            }
            Act::Hold => {
                feet.feet = Feet::Stay;
                // A Fish Stick's top or over it short of its middle: to its middle, where the
                // mind's run of the part has the feet stand, straight and out of the air too
                if let Some(axis) = self.column_under(w)
                    && flat(w.pos(), axis) > tactics::PILLAR_MIDDLE
                {
                    feet.feet = Feet::Climb(toward(w.pos(), axis));
                    self.hands_said.push("to the top's middle");
                }
                feet.fires = !silent;
                // A kid's walk there: the top is no ink of ours to swim in
                feet.swim = silent && feet.feet == Feet::Stay;
            }
            // A run and a back-off go the part's way as the mind's run of it goes, one code with
            // the hands: the drive's own followed the track's lead from where the feet were and
            // went otherwise on 37% of the presents of a run with the feet on the track
            Act::Run(d) => {
                feet.feet = Feet::Dir(*d);
                feet.swim = silent;
            }
            Act::Flee => {
                feet.feet = Feet::Dir(self.minds_way_off(w, fc));
                feet.swim = silent;
            }
            Act::Refill => {
                feet.feet = Feet::Stay;
                feet.swim = true;
            }
            // One jump a part, and none again from where it came down
            Act::Leap { to } => {
                feet.feet = Feet::Climb(toward(w.pos(), *to));
                feet.swim = true;
                let d = toward(w.pos(), *to);
                let inward = w.me.velocity[0] * d[0] + w.me.velocity[2] * d[1];
                // None again in the part it came down in; the next part's may follow at once
                if w.me.under_feet != crate::walls::AIR
                    && (self.leap_f.is_none_or(|f| w.f >= f + LEAP_ONE))
                    && crate::lidtop::takes_off(flat(w.pos(), *to), inward)
                {
                    self.leap_f = Some(w.f);
                    self.swim_jump = Some(crate::brain::SwimJump {
                        to: *to,
                        took_f: w.f,
                    });
                    self.jump_until = w.f + crate::lidtop::LEAP_B as u64;
                    self.hands_said.push("leap");
                }
            }
            Act::Eggs | Act::Column { .. } | Act::Special(_) => {}
        }
        // Up a wall the gun is the chain's while it swims or jumps, and nothing else's, as in the
        // look's `climb` move (`MoveGun::Silent`): a shot on the swim up takes the squid
        let climbing =
            matches!(part.act, Act::Climb { .. }) || climb_next.is_some() || step.is_some();
        // The hands are the mind's run of the part, but up a wall, whose chain the mind's phases have ([`crate::judge`])
        feet.hands_as_the_mind = !climbing;
        // With the gun apart from the feet a way to a wall's foot is a way like any other, its gun
        // the rule's as its mind's runs have it; up the wall the chain's as ever
        let apart_way = !matches!(part.act, Act::Climb { .. });
        let (gun, look, ring_pitch) = if climbing && self.chain_swims() {
            (None, None, None)
        } else if climbing && !apart_way {
            self.part_gun(
                w,
                fc,
                &Part {
                    gun: Gun::Meet,
                    ..part.clone()
                },
                false,
            )
        } else {
            self.part_gun(w, fc, part, crate::sequences::gun_free(&part.act))
        };
        if ring_pitch.is_some() {
            feet.fires = true;
            feet.swim = false;
            self.tap_waits(w.f);
        }
        let lob = self.lob.take().filter(|_| gun.is_none());
        // What the gun meets has it before the strip does, from as soon as the mind's run of the
        // part meets it and not only once it is about to bite ([`crate::tactics::THROAT_FRAMES`],
        // 28): turned from the strip that late, to a Chum at the feet 45 degrees round and 50 down,
        // the aim had a kill to finish in what was left of the 28
        if climbing && gun.is_some() && self.chain_paints() {
            feet.fires = true;
        }
        // With the gun on a lesser the hands are the mind's: shots at it as the feet go, walking,
        // as its runs have them on a way, a run and a stay, and none of the drive's own on the
        // enemy's ink before them (its tap at the feet, the squid after one, the paint along the
        // way), which the mind has none of
        let on_lesser = gun.is_some() && self.plan_gun_on.is_some_and(|r| r != ON_BOSS);
        if on_lesser && (!climbing && matches!(part.act, Act::Go(_) | Act::Run(_) | Act::Hold)) {
            feet.fires = true;
            self.tap_waits(w.f);
            self.hands_said.push("lesser hands");
        }
        // A run's or a back-off's own way, the drive's steering, where the track did not give one
        if matches!(part.act, Act::Run(_) | Act::Flee) {
            self.hands_said.push("off the track");
        }
        if !climbing {
            feet.track = self.track_inputs(w);
            // At rest where the run has gone on, whatever holds them
            if self.rested(w.f) >= STOOD
                && w.me.under_feet != crate::walls::AIR
                && matches!(part.act, Act::Go(_) | Act::Run(_) | Act::Flee)
                && feet.track.is_none_or(|x| x.way.is_none())
                && let Some(x) = self.run_goes(w)
            {
                feet.track = Some(x);
                self.hands_said.push("stood");
            }
            // The track can be past the capture before this present's paint is.
            if ring_pitch.is_some()
                && let Some(x) = &mut feet.track
            {
                x.zl = false;
            }
        }
        if !climbing && crate::hands::has(part) {
            let mut view = self.view_of_world(w, gun.as_ref());
            if let (Act::Flee, Feet::Dir(d)) = (&part.act, &feet.feet) {
                view.away = Some(*d);
            }
            let f = w.f;
            let stepped = {
                let owner = |q: [f32; 3]| self.paint.owner(q[0], q[2], f).0;
                crate::hands::step(self, part, &view, &owner)
            };
            // The tap at the feet on the enemy's ink: its state kept in the brain's own fields, its
            // ZL, ZR and camera the drive's while it has the hands, one rule with the hands' and
            // the mind's ([`crate::hands::feet_tap`])
            if let Some((x, kept, look)) = stepped {
                self.keep_step(w.f, &kept);
                if kept.feet_tapping {
                    feet.thunder = look.map(|p| (x, p));
                    feet.feet_tap = true;
                    self.hands_said.push("feet tap");
                }
            }
        }
        let contract = gun.is_some();
        // A bomb for the part's boss: the camera to its throw, and R down once it is on it, the feet going on as they go
        let mut hands = Hands::None;
        if let Some((aim, pitch, cup, now)) = lob {
            self.hands_said.push("bomb");
            feet.hurry = true;
            let v = [w.me.velocity[0], w.me.velocity[2]];
            if now
                && self.bomb.is_none()
                && w.f >= self.bomb_f + tactics::BOMB_AGAIN
                && w.me.under_feet != crate::walls::AIR
                && tactics::aim_on(w, aim, Some(pitch), tactics::THROW_AIMED)
            {
                let way = (v[0].hyp(v[1]) >= crate::rollout::lives::LOB_GOING).then(|| unit2(v));
                feet.commit = crate::brain::Commit::StartBomb(crate::brain::Bomb {
                    aim,
                    pitch,
                    release_f: w.f + tactics::BOMB_HOLD as u64,
                    latest_f: w.f + tactics::BOMB_HOLD as u64 + tactics::BOMB_WAIT,
                    way,
                    within: None,
                    cup: Some(cup),
                });
                hands = Hands::HoldR;
                feet.feet = way.map_or(Feet::Stay, Feet::Dir);
                (feet.swim, feet.track, feet.exact, feet.thunder) = (false, None, None, None);
            }
        }
        // Nothing for the gun to be on: the ground round gets painted, as long as the tank and what
        // comes allow. Nothing for the gun to be on: the ground round gets painted, as long as the
        // tank and what comes allow; but not where the hands are the mind's, whose stay fires at
        // nothing then
        let (gun, gun_name) = match gun {
            Some(s) if ring_pitch.is_some() => (Some(s), RING_PAINT),
            Some(s) => (Some(s), name),
            None if feet.hands_as_the_mind
                || matches!(part.gun.own(), Gun::Ring(_) | Gun::Bomb(_)) =>
            {
                (None, "")
            }
            None => match self.paint_meanwhile(w, fc, part) {
                Some((n, s)) => {
                    self.hands_said.push("paint round");
                    (Some(s), n)
                }
                None => (None, ""),
            },
        };
        Choice {
            feet,
            hands,
            gun_name,
            gun,
            look: lob.map(|l| l.0).or(look),
            pitch: ring_pitch.or(lob.map(|l| l.1)),
            extra_commit: None,
            ring_commit: None,
            throw_aimed: lob.is_some(),
            contract,
            rejected: Vec::new(),
            plan: format!(
                "plan {}: {} {}",
                self.plan_running.as_ref().map_or(0, |c| c.n),
                part_number(self.plan_running.as_ref()),
                says
            ),
            sums: String::new(),
        }
    }

    /// The small step a run along a way comes to, for the drive to jump: from [`RUN_STEP`] before it, as the mind's feet do at its foot
    fn step_on_the_run(&self, w: &World, d: [f32; 2]) -> Option<crate::walls::Up> {
        let q = w.pos();
        if w.me.under_feet == crate::walls::AIR && !self.wall.is_some_and(|m| m.jumping(w)) {
            return None;
        }
        self.step_on_the_way(q, [q[0] + d[0] * RUN_STEP, q[1], q[2] + d[1] * RUN_STEP])
            .filter(|up| {
                up.top[1] - q[1] <= crate::nav::JUMP_UP_ENEMY
                    || self.paint.owner(q[0], q[2], w.f).0 != crate::paint::Owner::Enemy
            })
    }

    /// What the hands read of the live present ([`crate::hands::View`]), as a run's view has it: the feet, the form, the ground by the paint,
    /// the tank, and the part's shot's point with whether the aim is within the mind's hold of it
    fn view_of_world(&self, w: &World, gun: Option<&Shot>) -> crate::hands::View {
        let p = w.pos();
        let target = gun.map(|s| s.point);
        crate::hands::View {
            q: p,
            squid: w.squid(),
            in_air: w.me.under_feet == crate::walls::AIR,
            // Where the hands play, the game's own word of the ground under the feet, the memory's
            // where it has none
            ground: self.paint.owner(p[0], p[2], w.f).0,
            ink: w.me.ink,
            speed: w.me.velocity[0].hyp(w.me.velocity[2]),
            target,
            vel: [w.me.velocity[0], w.me.velocity[2]],
            // The camera's, as the drive's aim takes it (`gun::solve` from its flat forward), and the pitch the drive reads
            aim: w.view.map_or_else(
                || {
                    let n = w.me.aim[0].hypot(w.me.aim[2]).max(1e-6);
                    [w.me.aim[0] / n, w.me.aim[2] / n]
                },
                |v| v.forward_flat(),
            ),
            pitch: if w.me.aim_pitch.is_finite() {
                w.me.aim_pitch
            } else {
                0.0
            },
            away: None,
            eggs: None,
            pass_bank: self.pass_bank_now(w),
            frame: w.f,
            kept: self.hands_kept(w.f),
        }
    }

    /// Whether the wall's chain going is on its swim or its jump, which no shot may break into: a shot takes the squid off the wall, or out
    /// of a jump's flight
    fn chain_swims(&self) -> bool {
        self.wall
            .is_some_and(|m| m.stage != crate::walls::Stage::Paint)
    }

    /// Whether the wall's chain going is painting its strip, or on its way to where it paints from: what the gun meets is cleared first
    /// (`feet.fires`, the drive's `clearing`, which has a shot take the trigger from the strip)
    fn chain_paints(&self) -> bool {
        self.wall
            .is_some_and(|m| m.stage == crate::walls::Stage::Paint)
    }

    /// The feet of a climb up a wall, as the look's own moves ask them: the chain going up it held by its own Up (the look's `climb` move),
    /// else the map's way to its top, the wall its next step (its `point` and `place`)
    fn climb_feet(&mut self, feet: &mut Proposal, up: &crate::walls::Up, w: &World) {
        let (p, f) = (w.pos(), w.f);
        // Over its foot already: on to its top from the top's own level, down to its foot from a
        // ledge between, as the run of it goes
        if up.ink_wall()
            && p[1] > up.base[1] + crate::nav::STEP
            && !crate::walls::on_wall(w)
            && w.me.under_feet != crate::walls::AIR
            && !self.wall.is_some_and(|m| m.committed(w))
        {
            feet.feet = if p[1] >= up.top[1] - crate::nav::STEP {
                Feet::To(up.top, CLIMB_TOP_NEAR)
            } else {
                Feet::To(up.base, 0.6)
            };
            feet.swim = true;
            self.hands_said.push("over its foot");
            return;
        }
        // A fresh route to the same top can approach a different (bare) face at a corner.
        if self.stage_ink(up, f).is_some_and(|h| h > up.base[1]) || (up.ink_wall()) {
            feet.feet = Feet::Wall(*up);
            feet.swim = true;
            return;
        }
        match self
            .wall
            .as_ref()
            .filter(|m| flat(m.up.top, up.top) < CLIMB_SAME_TOP)
            .map(|m| m.up)
        {
            Some(m) => feet.feet = Feet::Wall(m),
            None => {
                let same =
                    matches!(self.path_goal, Some(Feet::To(g, _)) if same_destination(g, up.top));
                if !same {
                    self.path.clear();
                }
                feet.feet = Feet::To(up.top, CLIMB_TOP_NEAR);
            }
        }
        feet.swim = true;
    }

    /// What a stand with nothing to shoot at paints: the ground round the feet, by the brain's own choice of it
    fn paint_meanwhile(&self, w: &World, fc: &Forecast, part: &Part) -> Option<(Name, Shot)> {
        if !matches!(part.act, Act::Hold)
            || w.me.ink < PAINT_FROM
            || fc.next_bite().is_some_and(|c| c.t_bite < PAINT_BITE)
        {
            return None;
        }
        let mut out = Vec::new();
        self.paint_ground(w, fc, &mut out);
        out.into_iter()
            .filter(|p| {
                p.shot
                    .is_some_and(|s| s.class == GunClass::Paint && self.can_fire_at(w, &s))
            })
            .max_by(|a, b| a.value.total_cmp(&b.value))
            .and_then(|p| p.shot.map(|s| (p.name, s)))
    }

    /// A way's place where the mind's run of the part ended it on another level, within its arrival
    /// and more than a walker steps up or down from it ([`crate::nav::STEP`]): the way cut to where
    /// the mind's feet ended the part, the last of its track's places of it, so that the hands go
    /// no higher or lower than the mind went; else the part's own
    fn as_the_mind_arrived(&self, r: &crate::sequences::Route) -> crate::sequences::Route {
        let Some(end) = self
            .plan_running
            .as_ref()
            .and_then(|c| c.track.iter().rev().find(|s| s.part == c.part))
        else {
            return r.clone();
        };
        if flat(end.q, r.to) > r.near.max(ARRIVE_NEAR)
            || (end.q[1] - r.to[1]).abs() <= crate::nav::STEP
        {
            return r.clone();
        }
        // The points up to the one nearest where the mind's feet ended, then that place
        let nearest = r
            .points
            .iter()
            .enumerate()
            .min_by(|a, b| {
                crate::geom::dist(*a.1, end.q).total_cmp(&crate::geom::dist(*b.1, end.q))
            })
            .map_or(0, |(k, _)| k);
        let mut points = r.points[..nearest].to_vec();
        points.push(end.q);
        crate::sequences::Route {
            to: end.q,
            near: r.near,
            points,
            frames: r.frames,
        }
    }

    /// A way's points on the levels the mind's feet were on near them: a point the mind's run of
    /// the part went by (a place of its track within [`ON_LEVEL_NEAR`]) on no level within a
    /// walker's step of it ([`crate::nav::STEP`], the map's ground under each of those places, as
    /// the mind's feet stand on it) is left out, so that the drive takes no step up or down that
    /// the mind did not; the first is where the feet are, and one the mind went nowhere near stays
    fn on_the_minds_levels(&self, points: &[[f32; 3]]) -> Vec<[f32; 3]> {
        let (Some(c), Some(nav)) = (self.plan_running.as_ref(), self.nav.as_ref()) else {
            return points.to_vec();
        };
        let levels: Vec<([f32; 3], f32)> = c
            .track
            .iter()
            .filter(|s| s.part == c.part)
            .map(|s| {
                (
                    s.q,
                    nav.grid.ground(s.q[0], s.q[1], s.q[2]).unwrap_or(s.q[1]),
                )
            })
            .collect();
        points
            .iter()
            .enumerate()
            .filter(|(k, q)| {
                let near: Vec<f32> = levels
                    .iter()
                    .filter(|(at, _)| flat(*at, **q) <= ON_LEVEL_NEAR)
                    .map(|(_, level)| *level)
                    .collect();
                *k == 0
                    || near.is_empty()
                    || near
                        .iter()
                        .any(|level| (q[1] - level).abs() <= crate::nav::STEP)
            })
            .map(|(_, q)| *q)
            .collect()
    }

    /// The way a part goes by laid as the drive's path: the points it was weighed by, kept to while they last, the map's way where they are none
    fn lay_path(&mut self, w: &World, r: &crate::sequences::Route) {
        let wish = Feet::To(r.to, r.near.max(0.6));
        let same = matches!(&self.path_goal, Some(Feet::To(a, _)) if same_destination(*a, r.to))
            && !self.path.is_empty();
        if !same && r.points.len() >= 2 {
            self.path = r.points.clone();
            self.path_goal = Some(wish.clone());
        }
        // Kept as it was laid: the drive would search it again
        if !self.path.is_empty()
            && matches!(&self.path_goal, Some(Feet::To(a, _)) if same_destination(*a, r.to))
        {
            self.keep_path(w.f);
        }
    }

    /// The squid or the kid and the way of the plan's own run now: its pace at the frame the line
    /// of this present acts in ([`LINE_LAG`]) and toward its place [`TRACK_AHEAD`] on, so the feet
    /// are where the run had them then and not only on its way; at rest where the run stands and
    /// the feet are at its place
    fn track_inputs(&self, w: &World) -> Option<crate::hands::Inputs> {
        use crate::rollout::Pace;
        let c = self.plan_running.as_ref()?;
        let t = if c.program_ends.is_empty() {
            w.f.saturating_sub(c.began_f) as i32 + LINE_LAG
        } else {
            let end = *c.program_ends.get(c.part)?;
            let start = c.part.checked_sub(1).map_or(0, |i| c.program_ends[i]);
            let t = start + w.f.saturating_sub(c.part_f) as i32 + LINE_LAG;
            if t > end && end - start < c.part()?.end.frames as i32 {
                return None;
            }
            t
        };
        let at = |t: i32| track_at(&c.track, t);
        let (now, pace) = at(t)?;
        let (then, _) = at(t + TRACK_AHEAD).or_else(|| c.track.last().map(|s| (s.q, s.pace)))?;
        if pace == Pace::Stand && matches!(c.part()?.act, Act::Refill | Act::Hold) {
            return None;
        }
        let step = self.track_step(w.pos(), now, then, pace);
        if step.is_none_or(|x| x.way.is_some()) || flat(now, then) < 0.3 {
            return step;
        }
        // The run goes on where no straight step does: by what of it is nearer, round a corner; else on over the ground there is, whatever face the map has in
        // its cells, which the run went through
        [5, 3, 2]
            .into_iter()
            .filter_map(|k| at(t + k))
            .filter_map(|(q, _)| self.track_step(w.pos(), now, q, pace))
            .find(|x| x.way.is_some())
            .or_else(|| {
                let way = toward(w.pos(), then);
                let falls = at(t + TRACK_AHEAD).is_some_and(|(q, pace)| {
                    pace == Pace::Air || q[1] < w.pos()[1] - crate::nav::STEP
                });
                self.ground_to(w.pos(), then, falls)
                    .then_some(crate::hands::Inputs {
                        way: Some(way),
                        ..step?
                    })
            })
            .or(step)
    }

    /// Where the program's run goes from about now, straight from feet that have stood while it went on, over ground that is dry at whatever level; none
    /// where it stands itself, goes up, or is gone too far
    fn run_goes(&self, w: &World) -> Option<crate::hands::Inputs> {
        use crate::rollout::Pace;
        const ON: i32 = 12;
        const FAR: f32 = 5.0;
        let c = self.plan_running.as_ref()?;
        let p = w.pos();
        let t = w.f.saturating_sub(c.began_f) as i32 + LINE_LAG;
        let (now, _) = track_at(&c.track, t)?;
        let (then, pace) =
            track_at(&c.track, t + ON).or_else(|| c.track.last().map(|s| (s.q, s.pace)))?;
        let off = flat(p, then);
        if (flat(now, then) < 0.5 && flat(now, p) < 1.0)
            || !(0.5..FAR).contains(&off)
            || then[1] > p[1] + crate::nav::STEP
            || !self.ground_to(p, then, true)
        {
            return None;
        }
        Some(crate::hands::Inputs {
            way: Some(toward(p, then)),
            zl: matches!(pace, Pace::Swim | Pace::PaintSwim | Pace::Air),
            zr: false,
            b: false,
            a: false,
        })
    }

    /// The track's stick and squid at the feet
    pub(crate) fn track_step(
        &self,
        p: [f32; 3],
        now: [f32; 3],
        then: [f32; 3],
        pace: crate::rollout::Pace,
    ) -> Option<crate::hands::Inputs> {
        use crate::rollout::Pace;
        if pace == Pace::Air
            || flat(now, p) > TRACK_HELD
            || (now[1] - p[1]).abs() > crate::nav::STEP
        {
            return None;
        }
        let off = flat(then, p);
        let way = toward(p, then);
        // A wade goes less than that in the frames ahead and is no rest: with the stick let go the
        // next look finds the feet where they were, and they stand in the enemy's ink
        let rests = flat(now, then) < 0.15 && off < 0.35 && pace != Pace::Wade;
        Some(crate::hands::Inputs {
            way: (!rests && way != [0.0, 0.0] && self.step_free(p, way, off.min(1.0), false))
                .then_some(way),
            zl: matches!(pace, Pace::Swim | Pace::PaintSwim),
            zr: false,
            b: false,
            a: false,
        })
    }

    /// The mind's own way off from what is near the feet, from the world as it is ([`Mind::away_dir`], the hands' of a back-off): the
    /// lessers, the hard zones, the mind's missiles and a bomb, round a Flyfish's ring, as the judge's runs of the part have it
    fn minds_way_off(&self, w: &World, fc: &Forecast) -> [f32; 2] {
        let scene = Scene::new(self, w, fc, &[], crate::decide::HORIZON);
        Mind::now(self, &scene).away_dir(self, &scene)
    }

    /// The gun of a part from the world as it is, where to look without a shot, and a ring shot's
    /// own pitch
    fn part_gun(
        &mut self,
        w: &World,
        fc: &Forecast,
        part: &Part,
        free: bool,
    ) -> (Option<Shot>, Option<[f32; 3]>, Option<f32>) {
        let key = part.gun.boss();
        let boss = key.and_then(|k| self.boss_goal_shot(w, fc, k));
        let aimed = boss.map(|(s, _)| s.point);
        // The reserve only buys a shot if the shared gun rule finds a lethal
        // hit on an imminent attacker. Never spend it on the boss here.
        if w.me.ink < crate::brain::INK_FLOOR {
            return (None, aimed, None);
        }
        let scene = Scene::new(self, w, fc, &[], crate::decide::HORIZON);
        let mut mind = Mind::now(self, &scene);
        let bosses = self.bosses_for_the_gun(w, fc);
        let told = self.plan_running.as_ref().and_then(|p| p.gun_on(w.f));
        let shots: Vec<(Key, crate::rollout::BossShots)> =
            bosses.iter().map(|(k, _, s)| (*k, *s)).collect();
        mind.hold_bosses(&shots, &crate::judge::target_order(self, w, &shots));
        let choice = match told {
            Some((ON_BOSS, Some(k))) => Some(crate::sequences::Choice::First(k)),
            _ => part.gun.choice(),
        };
        mind.gun_part(choice, free);
        let mut leg = crate::judge::leg_of(part, boss.map(|(_, b)| b));
        // The wall can start during the approach. Use the same close-threat
        // rule as the standing paint phase, leaving the walk and swim alone.
        if matches!(part.act, Act::Go(_) | Act::Climb { .. } | Act::Hold)
            && self.wall.as_ref().is_some_and(|m| m.sweeping(w.f))
        {
            leg.aim = crate::rollout::mind::Aim::Strip;
        }
        // A way to a place swum with the trigger held, as its mind's runs have it
        // ([`crate::swimway`])
        mind.way_part(part);
        mind.begin(&leg);
        mind.prefer(told.map(|t| t.0).or(self.plan_gun_on));
        mind.rule_now(self, &scene, &leg);
        let on = mind.gun_now(self, &scene, &leg);
        // What the part meets takes the gun first. The ring reads this present's paint.
        let ring = match leg.aim {
            crate::rollout::mind::Aim::Ring(k) if on.is_none() => mind.ring_aim(self, &scene, k),
            _ => None,
        };
        self.lob = match leg.aim {
            crate::rollout::mind::Aim::Bomb(k) if on.is_none() => mind.lob_aim(k),
            _ => None,
        };
        self.plan_gun_on = on.map(|o| match o {
            GunOn::Comer(r) => r,
            GunOn::Boss(_) => ON_BOSS,
        });
        if let Some((point, pitch)) = ring {
            return (
                Some(Shot::paint(GunClass::Window, point)),
                None,
                Some(pitch),
            );
        }
        let shot = match on {
            Some(GunOn::Comer(record)) => w
                .foes
                .iter()
                .find(|s| s.raw.record == record && s.alive())
                .map(|s| {
                    let soon = fc
                        .chasers
                        .iter()
                        .any(|c| c.key == s.key() && c.t_bite < crate::tactics::THROAT_FRAMES);
                    let class = if soon && s.raw.kind != crate::world::KIND_COHOCK {
                        GunClass::Throat
                    } else {
                        GunClass::Threat
                    };
                    Shot::at(class, s, tactics::body_of(s), tactics::width_of(s.raw.kind))
                }),
            // The boss the rule took up, which may be another than the part's own
            Some(GunOn::Boss(k)) => bosses
                .iter()
                .find(|x| x.0 == k)
                .map(|x| x.1)
                .or_else(|| boss.map(|(s, _)| s))
                .map(|mut s| {
                    if let Some((point, fires)) = mind.part_aim(self, &scene, k) {
                        s.point = point;
                        s.vel = [0.; 3];
                        s.hold_fire |= !fires;
                    }
                    s
                }),
            None => None,
        };
        (shot, aimed.filter(|_| shot.is_none()), None)
    }

    /// The bosses alive whose kill goal's shots the gun could reach from the feet now: each within
    /// the gun's reach and [`BOSSES_NEAR`] of the feet (an Eel's driver where the forecast has it),
    /// with its shot and what the mind takes it for
    fn bosses_for_the_gun(
        &self,
        w: &World,
        fc: &Forecast,
    ) -> Vec<(Key, Shot, crate::rollout::BossShots)> {
        let p = w.pos();
        let mut goals: Vec<_> = w
            .foes
            .iter()
            .filter(|s| s.alive() && !crate::world::is_lesser(s.raw.kind))
            .filter(|s| !crate::rollout::lives::goalless(s.raw.kind))
            .filter(|s| {
                let at = match (s.raw.kind, fc.eel.as_ref()) {
                    (crate::world::KIND_EEL, Some(eel)) => eel.driver.unwrap_or_else(|| eel.tail()),
                    _ => s.pos,
                };
                flat(at, p) <= crate::gun::reach() + BOSSES_NEAR
            })
            .filter_map(|s| crate::goals::kill_goal_of(self, w, fc, s))
            .collect();
        crate::goals::order_kills(&mut goals);
        goals
            .into_iter()
            .filter_map(|g| {
                let (shot, boss) = self.shot_of_kill(w, &g)?;
                Some((g.key, shot, boss))
            })
            .collect()
    }

    /// The bosses alive whose bodies the mind has, but the Steel Eel, each with its kill's shots
    pub(crate) fn bosses_with_bodies(
        &self,
        w: &World,
        fc: &Forecast,
    ) -> Vec<(Key, crate::rollout::BossShots)> {
        w.foes
            .iter()
            .filter(|s| s.alive() && s.raw.kind != crate::world::KIND_EEL)
            .filter(|s| crate::rollout::parts::health(s).is_some())
            .filter_map(|s| {
                let goal = crate::goals::kill_goal_of(self, w, fc, s)?;
                Some((s.key(), self.shot_of_kill(w, &goal)?.1))
            })
            .collect()
    }

    /// The shot of a boss's kill and what the mind takes it for, as of now
    fn boss_goal_shot(
        &self,
        w: &World,
        fc: &Forecast,
        key: Key,
    ) -> Option<(Shot, crate::rollout::BossShots)> {
        let s: &Foe = w.foes.iter().find(|s| s.key() == key && s.alive())?;
        if crate::rollout::lives::goalless(s.raw.kind) {
            return None;
        }
        let goal = crate::goals::kill_goal_of(self, w, fc, s)?;
        self.shot_of_kill(w, &goal)
    }

    fn shot_of_kill(&self, w: &World, goal: &Goal) -> Option<(Shot, crate::rollout::BossShots)> {
        let shot = goal.shot?;
        let boss = self.boss_as_shot(&shot, w)?;
        let boss = if goal.kind == crate::world::KIND_EEL {
            boss.on_trail()
        } else {
            boss
        };
        Some((shot, boss))
    }

    /// The egg's part: the drive's own tactics for it, the egg got, carried, thrown and banked as they have it
    fn eggs_choice(&mut self, w: &World, fc: &Forecast, part: &Part) -> Choice {
        let mut out: Vec<Proposal> = Vec::new();
        self.carry(w, fc, &mut out);
        if w.held <= 0 {
            self.fetch(w, fc, &mut out);
            self.climb_for_egg(w, &mut out);
        }
        self.tactic_choice(w, fc, part, out)
    }

    /// Up a Fish Stick's side to its top as the brain climbs one for what lies there ([`Brain::climb_for_egg`]: its stand, its strip, the
    /// swim), the gun on what meets the way
    fn column_choice(&mut self, w: &World, fc: &Forecast, part: &Part) -> Choice {
        let mut out: Vec<Proposal> = Vec::new();
        // Up the part's own Fish Stick while none of its eggs lies on its top (the climb for its
        // fish, or for what the plan does from up there): the climb for an egg finds none there and
        // stood the feet still
        match part.act {
            Act::Column { axis, top, .. }
                if !w.eggs.iter().any(|e| {
                    crate::geom::finite(e.position)
                        && self.up_high(e.position)
                        && flat(e.position, axis) < tactics::PILLAR_ON_TOP
                }) =>
            {
                self.climb_column(w, axis, top, &mut out)
            }
            _ => self.climb_for_egg(w, &mut out),
        }
        self.tactic_choice(w, fc, part, out)
    }

    /// The best of a tactic's proposals for a part, its feet and hands, with the gun on what meets the way alone
    fn tactic_choice(
        &mut self,
        w: &World,
        fc: &Forecast,
        part: &Part,
        out: Vec<Proposal>,
    ) -> Choice {
        let best = out
            .into_iter()
            .filter(|p| p.feet != Feet::None || p.hands != Hands::None)
            .max_by(|a, b| b.layer.cmp(&a.layer).then(a.value.total_cmp(&b.value)));
        let Some(mut p) = best else {
            let mut stay = Proposal::new(Layer::Work, 0.0, "plan", part.says());
            stay.feet = Feet::Stay;
            stay.turns_as_the_mind = true;
            stay.hands_as_the_mind = !matches!(part.act, Act::Column { .. });
            let mut c = Choice::alone(stay, "no way to an egg");
            // A kill may still be in progress when the approach ends. The judge
            // keeps aiming on this leg, even with no egg to walk toward.
            if matches!(part.act, Act::Eggs)
                && w.held == 0
                && self.throw_under_way.is_none()
                && !w.eggs.iter().any(crate::world::egg_to_get)
            {
                (c.gun, c.look, _) = self.part_gun(w, fc, part, true);
                if c.gun.is_some() {
                    c.contract = true;
                    c.gun_name = "plan";
                    c.plan = "cover while waiting for an egg".into();
                }
            }
            return c;
        };
        // Its turns are the mind's, as a part's own feet are ([`Brain::choice_of`]), and so are its hands but up a Fish Stick's side
        p.turns_as_the_mind = true;
        p.hands_as_the_mind = !matches!(part.act, Act::Column { .. });
        self.hands_said.push(p.name);
        // The gun is for what is met on the way alone; up a Fish Stick's side, while the chain
        // swims or jumps, for nothing but the chain, as up a wall ([`Brain::choice_of`])
        let (gun, look, _) = if matches!(part.act, Act::Column { .. }) && self.chain_swims() {
            (None, None, None)
        } else if matches!(part.act, Act::Column { up: false, .. }) {
            // Its strip's stand by its own leg: the gun on what is about to bite alone, as its
            // mind's is (`judge::leg_of`'s strip)
            self.part_gun(w, fc, part, false)
        } else {
            // With the gun apart from the feet the eggs' way has the rule's gun with its fork's
            // choice, as its mind's runs have it; a Fish Stick's side and a relay's throw what
            // meets the way as ever
            let free = crate::sequences::gun_free(&part.act);
            self.part_gun(
                w,
                fc,
                &Part {
                    // The eggs' way meets what bites on it, as the mind's run of it does
                    act: if matches!(part.act, Act::Eggs) {
                        Act::Eggs
                    } else {
                        Act::Hold
                    },
                    gun: if free { part.gun } else { Gun::Meet },
                    end: part.end.clone(),
                },
                free,
            )
        };
        let mut c = Choice::alone(p.clone(), "plan");
        // And what it meets is cleared before the strip is painted on, as up a wall
        // ([`Brain::choice_of`]); not a Fish Stick's: its strip has the trigger, and the part's
        // gun, on what is about to bite alone as its mind's is (`judge::leg_of`'s strip), takes it
        // as a throat's shot (`Brain::drive`'s `cannot_wait`)
        if gun.is_some() && self.chain_paints() && !(matches!(part.act, Act::Column { .. })) {
            c.feet.fires = true;
        }
        c.hands = p.hands;
        c.look = p.look.or(look);
        c.pitch = p.pitch;
        c.throw_aimed = p.aiming.is_some() || matches!(p.hands, Hands::A | Hands::AB);
        c.contract = gun.is_some();
        c.gun = gun;
        c.gun_name = if gun.is_some() { "plan" } else { "" };
        c.plan = format!(
            "plan {}: {} {}",
            self.plan_running.as_ref().map_or(0, |c| c.n),
            part_number(self.plan_running.as_ref()),
            part.says()
        );
        c
    }
}

/// Which part is on, for the words of a choice
fn part_number(c: Option<&Committed>) -> String {
    c.map_or(String::new(), |c| {
        if c.part < c.seq.parts.len() {
            format!("{} of {}", c.part + 1, c.seq.parts.len())
        } else {
            format!("all {} done, waiting for the next plan", c.seq.parts.len())
        }
    })
}

fn r2(v: f32) -> f32 {
    if v.is_finite() {
        (v * 100.0).round() / 100.0
    } else {
        -999.0
    }
}

/// A run's track as `plan.jsonl` keeps it: each sample `[t, place, hp, head, part, pace]`
fn track_json(track: &[Sample]) -> Vec<serde_json::Value> {
    let p3 = |p: [f32; 3]| [r2(p[0]), r2(p[1]), r2(p[2])];
    track
        .iter()
        .map(|s| {
            let pace = format!("{:?}", s.pace);
            serde_json::json!([s.t, p3(s.q), r2(s.hp), s.head.map(p3), s.part, pace])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::Nav;
    use crate::sequences::End;
    use crate::terrain::Grid;
    use crate::world::testing::*;
    use crate::world::{KIND_CHUM, KIND_STINGER, Tracker};

    fn committed(seq: Sequence, track: Vec<Sample>, began_f: u64, w: &World) -> Committed {
        Committed {
            n: 1,
            seq,
            track,
            program_ends: Vec::new(),
            lives: true,
            began_f,
            part: 0,
            part_f: began_f,
            part_banked: w.team_banked,
            part_began: began_f,
            first_f: began_f,
            kept: 0,
        }
    }

    fn brain() -> Brain {
        let mut grid = Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        Brain::new(Some(Nav::new(grid, 9.0)))
    }

    /// A world at a frame with the feet somewhere, HP and salmonids as given
    fn world(f: u64, at: [f32; 3], hp: i32, foes: Vec<gameplay_data::state::Entity>) -> World {
        let mut me = player(at);
        me.hp = hp;
        let mut w = Tracker::default().see(&row(f, me, foes)).unwrap();
        w.basket = Some([30.0, 15.5, 30.0]);
        w.f = f;
        w.timer = 3000;
        w
    }

    /// A run south whose run in the mind went east, the feet 20 frames into it and a little behind
    /// the mind's
    #[test]
    fn a_runs_hands_go_the_parts_way_as_the_mind_runs_it() {
        let mut b = brain();
        let w = world(120, [1.0, 15.5, 0.0], 1000, vec![]);
        let run = Part {
            act: Act::Run([0.0, -1.0]),
            gun: Gun::Meet,
            end: End::frames(48),
        };
        let seq = Sequence::new("a way to live", vec![run.clone()]);
        let east: Vec<Sample> = (0..9)
            .map(|k| Sample {
                t: k * 6,
                q: [k as f32 * 0.6, 15.5, 0.0],
                hp: 1000.0,
                head: None,
                part: 0,
                pace: crate::rollout::Pace::Walk,
                gun: Default::default(),
            })
            .collect();
        for track in [east, Vec::new()] {
            b.plan_running = Some(committed(seq.clone(), track, 100, &w));
            let fc = Forecast::new(&w);
            let c = b.choice_of(&w, &fc, &run);
            assert!(c.feet.hands_as_the_mind);
            assert!(
                matches!(c.feet.feet, Feet::Dir(d) if d[1] < -0.99),
                "{:?}",
                c.feet.feet
            );
        }
    }

    /// A squid at speed on our ink and a planner part's way back behind it, far: the turn is the
    /// swim's alone, with no roll and no cancel, as the mind's run of the part turns it by the
    /// steering's ordinary branch (`rollout::steer_by` with no shot of late); the brain's own wish
    /// of the same way rolls
    #[test]
    fn a_planner_parts_turn_back_at_speed_takes_no_roll() {
        let at = |f: u64| {
            let mut me = player([10.0, 15.5, 10.0]);
            me.under_feet = 0;
            me.motion = 0x96;
            me.velocity = [0.0, 0.0, 0.19];
            let mut w = Tracker::default().see(&row(f, me, vec![])).unwrap();
            w.basket = Some([30.0, 15.5, 30.0]);
            w.f = f;
            w.timer = 3000;
            w
        };
        let painted = || {
            let mut b = brain();
            for x in -60..60 {
                for z in -60..60 {
                    b.paint.feet(x as f32, z as f32, 0, 1);
                }
            }
            b
        };
        let back = Part {
            act: Act::Go(crate::sequences::Route {
                to: [10.0, 15.5, -10.0],
                near: 1.0,
                points: (0..=40)
                    .map(|k| [10.0, 15.5, 10.0 - 0.5 * k as f32])
                    .collect(),
                frames: 120.0,
            }),
            gun: Gun::Meet,
            end: End::frames(300),
        };
        let seq = Sequence::new("a way back", vec![back.clone()]);
        let mut b = painted();
        let w = at(120);
        b.plan_running = Some(committed(seq, Vec::new(), 100, &w));
        let fc = Forecast::new(&w);
        let c = b.choice_of(&w, &fc, &back);
        assert!(c.feet.turns_as_the_mind);
        let own = c.feet.clone();
        let d = b.drive(&w, &fc, c);
        assert_eq!(b.rolls, 0, "{:?}", d.action);
        assert!(d.action.buttons.contains(&"zl"), "{:?}", d.action);
        assert!(!d.action.buttons.contains(&"b"), "{:?}", d.action);
        // A present on, a squid swimming yet at speed: no cancel either, which the mind's turn has none of
        let w = at(121);
        let fc = Forecast::new(&w);
        let c = b.choice_of(&w, &fc, &back);
        let d = b.drive(&w, &fc, c);
        assert_eq!(b.rolls, 0, "{:?}", d.action);
        assert!(!d.action.buttons.contains(&"r"), "{:?}", d.action);
        assert!(d.action.buttons.contains(&"zl"), "{:?}", d.action);
        // The brain's own wish of the same way: a roll
        let mut b = painted();
        let mut wish = own;
        wish.turns_as_the_mind = false;
        b.drive_for_test(&at(120), wish);
        assert_eq!(b.rolls, 1);
    }

    /// A way whose place is a step up from where the mind's run of it ended, within its arrival:
    /// its hands go to the mind's end and no higher, the way laid to there; where the mind went up,
    /// to the place as the part says
    #[test]
    fn a_ways_hands_go_no_higher_than_the_minds_run_of_it() {
        // The lip: a cell at 16.5 along x 3.0 to 3.5
        let lipped = || {
            let mut grid = Grid::flat(240, 240, 15.5);
            grid.ox = -60.0;
            grid.oz = -60.0;
            Brain::new(Some(Nav::new(
                grid.platform((126, 127), (110, 130), 16.5),
                9.0,
            )))
        };
        let w = world(120, [0.0, 15.5, 0.0], 1000, vec![]);
        let fc = Forecast::new(&w);
        let lip = [3.0, 16.5, 0.0];
        let go = Part {
            act: Act::Go(crate::sequences::Route {
                to: lip,
                near: 1.0,
                points: vec![[0.0, 15.5, 0.0], [1.5, 15.5, 0.0], [2.5, 15.5, 0.0], lip],
                frames: 40.0,
            }),
            gun: Gun::Meet,
            end: End {
                frames: 300,
                arrived: true,
                ..End::default()
            },
        };
        let seq = Sequence::new("a way out", vec![go.clone()]);
        let track = |last: [f32; 3]| -> Vec<Sample> {
            (0..5)
                .map(|k| Sample {
                    t: k * 6,
                    q: if k < 4 {
                        [k as f32 * 0.6, 15.5, 0.0]
                    } else {
                        last
                    },
                    hp: 1000.0,
                    head: None,
                    part: 0,
                    pace: crate::rollout::Pace::Walk,
                    gun: Default::default(),
                })
                .collect()
        };
        // The mind ended it at the lip's foot, 0.7 off and 1.0 under
        let foot = [2.3, 15.5, 0.0];
        let mut b = lipped();
        b.plan_running = Some(committed(seq.clone(), track(foot), 100, &w));
        let c = b.choice_of(&w, &fc, &go);
        assert!(
            matches!(c.feet.feet, Feet::To(q, _) if q == foot),
            "{:?}",
            c.feet.feet
        );
        assert_eq!(b.path.last().copied(), Some(foot));
        assert!(b.path.iter().all(|q| q[1] < 16.0), "{:?}", b.path);
        // The mind went up: the place as the part says
        let mut b = lipped();
        b.plan_running = Some(committed(seq, track(lip), 100, &w));
        let c = b.choice_of(&w, &fc, &go);
        assert!(
            matches!(c.feet.feet, Feet::To(q, _) if q == lip),
            "{:?}",
            c.feet.feet
        );
        assert_eq!(b.path.last().copied(), Some(lip));
    }

    /// A way whose points go up onto a strip one cell wide and down again where the mind's feet
    /// walked beside it: the drive's path leaves the strip out; a step the mind went up stays
    #[test]
    fn a_ways_path_keeps_to_the_levels_the_mind_was_on() {
        // A strip at 16.0 one cell wide along z 1.0 to 1.5, a platform at 17.0 from x 5
        let mut grid = Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let grid =
            grid.platform((110, 130), (122, 123), 16.0)
                .platform((130, 140), (110, 130), 17.0);
        let mut b = Brain::new(Some(Nav::new(grid, 9.0)));
        let w = world(120, [0.0, 15.5, 0.0], 1000, vec![]);
        let fc = Forecast::new(&w);
        let strip = [2.25, 16.0, 1.25];
        let points = vec![
            [0.0, 15.5, 0.5],
            [1.5, 15.5, 0.5],
            strip,
            [3.0, 15.5, 0.5],
            [4.5, 15.5, 0.5],
            [5.25, 17.0, 0.5],
            [6.0, 17.0, 0.5],
        ];
        let go = Part {
            act: Act::Go(crate::sequences::Route {
                to: [6.0, 17.0, 0.5],
                near: 1.0,
                points,
                frames: 60.0,
            }),
            gun: Gun::Meet,
            end: End {
                frames: 300,
                arrived: true,
                ..End::default()
            },
        };
        // The mind walked at 15.5 beside the strip, 0.45 off its point, then up the platform's step
        let track: Vec<Sample> = [
            [0.0, 15.5, 0.8],
            [1.0, 15.5, 0.8],
            [2.2, 15.5, 0.8],
            [3.3, 15.5, 0.8],
            [4.4, 15.5, 0.8],
            [5.1, 16.4, 0.6],
            [5.5, 17.0, 0.5],
            [6.0, 17.0, 0.5],
        ]
        .iter()
        .enumerate()
        .map(|(k, q)| Sample {
            t: k as i32 * 6,
            q: *q,
            hp: 1000.0,
            head: None,
            part: 0,
            pace: crate::rollout::Pace::Walk,
            gun: Default::default(),
        })
        .collect();
        let seq = Sequence::new("a way out", vec![go.clone()]);
        b.plan_running = Some(committed(seq, track, 100, &w));
        b.choice_of(&w, &fc, &go);
        assert!(!b.path.contains(&strip), "{:?}", b.path);
        assert!(b.path.contains(&[5.25, 17.0, 0.5]), "{:?}", b.path);
        assert_eq!(b.path.len(), 6, "{:?}", b.path);
    }

    /// On a Fish Stick's top a part held till what stands under it comes up ([`End::rise`]) ends in the drive as the judge's run ends it: by
    /// the clock from the frame each lesser came to stand under the feet ([`Brain::rise_in`]), at once with one leaping up under them; a part
    /// without that end, or the feet off the top, never so
    #[test]
    fn a_hold_on_a_top_ends_as_what_stands_under_it_is_about_to_come_up() {
        let axis = [0.0, 15.5, 0.0];
        let top = [0.0, 15.5 + tactics::PILLAR_TOP, 0.0];
        let mut b = brain();
        b.pillars.push(axis);
        let w = world(
            400,
            top,
            1000,
            vec![salmonid(KIND_CHUM, [2.0, 15.5, 0.0], 1000)],
        );
        let key = w.foes[0].key();
        let mut hold = Part::hold(600, Gun::Meet);
        hold.end.rise = Some(60.0);
        b.under_since.push((key, 200));
        assert_eq!(b.rise_in(&w), Some(crate::rollout::RISE_WAIT - 200.0));
        assert!(!rise_done(&hold, b.rise_in(&w)));
        b.under_since[0].1 = 170;
        assert!(rise_done(&hold, b.rise_in(&w)), "{:?}", b.rise_in(&w));
        assert!(!rise_done(&Part::hold(600, Gun::Meet), b.rise_in(&w)));
        let below = world(400, [6.0, 15.5, 0.0], 1000, vec![]);
        assert_eq!(b.rise_in(&below), None);
        b.under_since.clear();
        let mut leaping = salmonid(KIND_CHUM, [2.0, 17.0, 0.0], 1000);
        leaping.behaviour_state = crate::danger::LESSER_LEAP;
        let w = world(400, top, 1000, vec![leaping]);
        assert_eq!(b.rise_in(&w), Some(0.0));
        assert!(rise_done(&hold, b.rise_in(&w)));
    }

    /// Up a wall, a Chum walking up to the feet as they paint the wall's strip has the gun, as the
    /// mind's run of the part has it shot; once the chain swims nothing has it
    #[test]
    fn a_wall_being_painted_has_the_gun_meet_what_bites_and_its_swim_has_none() {
        let mut b = brain();
        let w = world(
            100,
            [0.0, 15.5, 0.0],
            1000,
            vec![salmonid(KIND_CHUM, [2.0, 15.5, 1.0], 1000)],
        );
        let fc = Forecast::new(&w);
        let up = crate::walls::Up::step([0.5, 15.5, 0.0], [1.0, 19.5, 0.0]);
        let climb = Part {
            act: Act::Climb { up, frames: 60.0 },
            gun: Gun::Meet,
            end: End::frames(200),
        };
        b.wall = Some(crate::walls::WallMove::new(up, 100));
        assert!(
            b.wall
                .is_some_and(|m| m.stage == crate::walls::Stage::Paint)
        );
        let c = b.choice_of(&w, &fc, &climb);
        assert!(
            c.gun.is_some_and(|s| s.foe == Some(w.foes[0].key())),
            "the Chum 2 off is met: {:?}",
            c.gun
        );
        assert!(c.feet.fires, "and cleared before the strip is painted on");
        if let Some(m) = b.wall.as_mut() {
            m.stage = crate::walls::Stage::Swim;
        }
        let c = b.choice_of(&w, &fc, &climb);
        assert!(c.gun.is_none(), "the swim keeps the squid: {:?}", c.gun);
    }

    /// With the gun on a lesser the feet on the enemy's ink fire at it, as the mind's runs have
    /// them, and no tap at the feet takes the camera once they are stuck there
    #[test]
    fn a_lesser_on_the_gun_has_the_hands_on_the_enemys_ink() {
        let mut b = brain();
        let go = Part {
            act: Act::Go(crate::sequences::Route {
                to: [3.0, 15.5, -3.0],
                near: 0.6,
                points: Vec::new(),
                frames: 60.0,
            }),
            gun: Gun::Comers,
            end: End::frames(200),
        };
        let (mut taps, mut shots) = (0, 0);
        for f in 100..150 {
            let mut me = player([0.0, 15.5, 0.0]);
            me.under_feet = 2;
            let near = salmonid(KIND_CHUM, [0.6, 15.5, 2.2], 1000);
            let mut far = salmonid(KIND_CHUM, [1.5, 15.5, 4.0], 1000);
            far.record = 2;
            let mut w = Tracker::default()
                .see(&row(f, me, vec![near, far]))
                .unwrap();
            w.basket = Some([30.0, 15.5, 30.0]);
            w.timer = 3000;
            let fc = Forecast::new(&w);
            let c = b.choice_of(&w, &fc, &go);
            assert!(c.feet.fires, "a walk firing at {f}");
            let d = b.drive(&w, &fc, c);
            taps += usize::from(d.flick > 0);
            shots += usize::from(d.action.buttons.contains(&"zr"));
        }
        assert_eq!(taps, 0, "no tap at the feet");
        assert!(shots > 20, "the Chums shot: {shots} of 50 presents");
    }

    /// A world for the drive's tests: the feet at a place on ground of a kind (`under_feet`), with a velocity and a motion, Salmonids as given
    fn feet_on(f: u64, at: [f32; 3], under: u8, velocity: [f32; 3], motion: u16) -> World {
        let mut me = player(at);
        me.under_feet = under;
        me.velocity = velocity;
        me.motion = motion;
        let mut w = Tracker::default().see(&row(f, me, vec![])).unwrap();
        w.basket = Some([30.0, 15.5, 30.0]);
        w.f = f;
        w.timer = 3000;
        w
    }

    /// The ground's paint over the test's whole stage, by what the feet read on it (0 ours, 2 the enemy's), and a band of another across it
    fn painted_with(under: u8, band: Option<(u8, f32, f32)>) -> Brain {
        let mut b = brain();
        for x in -60..60 {
            for z in -60..60 {
                let kind = match band {
                    Some((k, from, to)) if (z as f32) >= from && (z as f32) < to => k,
                    _ => under,
                };
                b.paint.feet(x as f32, z as f32, kind, 1);
            }
        }
        b
    }

    /// A way north along +z as a planner part, its points every half unit
    fn north(gun: Gun) -> Part {
        Part {
            act: Act::Go(crate::sequences::Route {
                to: [0.0, 15.5, 20.0],
                near: 1.0,
                points: (0..=40).map(|k| [0.0, 15.5, 0.5 * k as f32]).collect(),
                frames: 200.0,
            }),
            gun,
            end: End::frames(400),
        }
    }

    /// A wade a hair a frame is still a push of the stick, a stand's drift none
    #[test]
    fn the_track_wades_on_where_the_mind_does() {
        use crate::rollout::Pace;
        let brain = Brain::new(None);
        let (p, on) = ([0.0, 15.5, 0.0], [0.07, 15.5, 0.0]);
        let way = |pace| brain.track_step(p, p, on, pace).unwrap().way;
        assert_eq!(way(Pace::Wade), Some([1.0, 0.0]));
        assert_eq!(way(Pace::Walk), None);
    }

    /// The hands of a planner part are the mind's, but up a wall
    #[test]
    fn a_planner_parts_hands_are_the_minds_but_up_a_wall() {
        let mut b = brain();
        let w = world(100, [0.0, 15.5, 0.0], 1000, vec![]);
        let fc = Forecast::new(&w);
        let go = north(Gun::Meet);
        b.plan_running = Some(committed(
            Sequence::new("a way", vec![go.clone()]),
            Vec::new(),
            100,
            &w,
        ));
        assert!(b.choice_of(&w, &fc, &go).feet.hands_as_the_mind);
        let hold = Part::hold(60, Gun::Comers);
        assert!(b.choice_of(&w, &fc, &hold).feet.hands_as_the_mind);
        let climb = Part {
            act: Act::Climb {
                up: crate::walls::Up::step([0.0, 15.5, 2.0], [0.0, 18.5, 3.0]),
                frames: 60.0,
            },
            gun: Gun::Meet,
            end: End::frames(200),
        };
        assert!(!b.choice_of(&w, &fc, &climb).feet.hands_as_the_mind);
    }

    /// On the enemy's ink a planner part's way goes on as the mind's wade of it: no shot along the
    /// way, no tap at the feet; the brain's own wish of the same way paints it (the decisions'
    /// `hands` say "wade paint" and "paint shot")
    #[test]
    fn a_planner_part_on_the_enemys_ink_wades_as_its_mind_with_no_paint_or_tap() {
        let go = north(Gun::Meet);
        let run = |minds: bool| {
            let mut b = painted_with(2, None);
            let (mut shots, mut taps, mut asked) = (0, 0, 0);
            for f in 100..160 {
                let w = feet_on(f, [0.0, 15.5, 0.0], 2, [0.0, 0.0, 0.03], 0);
                let fc = Forecast::new(&w);
                b.plan_running = Some(committed(
                    Sequence::new("a way", vec![go.clone()]),
                    Vec::new(),
                    100,
                    &w,
                ));
                let mut c = b.choice_of(&w, &fc, &go);
                c.feet.hands_as_the_mind = minds;
                let d = b.drive(&w, &fc, c);
                shots += usize::from(d.action.buttons.contains(&"zr"));
                taps += usize::from(d.flick > 0);
                asked += usize::from(d.asked.is_some());
            }
            (shots, taps, asked)
        };
        let (shots, taps, asked) = run(true);
        assert_eq!((shots, taps), (0, 0), "no paint and no tap");
        assert_eq!(asked, 60, "the feet go on");
        let (shots, _, _) = run(false);
        assert!(shots > 10, "the drive's own paints the way: {shots}");
    }

    /// A planner part crossing the enemy's ink painting ahead has the hands' way paint, as its mind's run fires its shots, however long the
    /// feet are on it; a plain one has none (the test above)
    #[test]
    fn a_planner_part_painting_ahead_paints_the_enemys_ink_as_its_mind() {
        let go = Part {
            gun: Gun::PaintAhead,
            ..north(Gun::Meet)
        };
        let mut b = painted_with(2, None);
        let mut shots = 0;
        for f in 100..160 {
            let w = feet_on(f, [0.0, 15.5, 0.0], 2, [0.0, 0.0, 0.03], 0);
            let fc = Forecast::new(&w);
            b.plan_running = Some(committed(
                Sequence::new("a way", vec![go.clone()]),
                Vec::new(),
                100,
                &w,
            ));
            let c = b.choice_of(&w, &fc, &go);
            assert!(c.feet.hands_as_the_mind && c.feet.paints_ahead);
            let d = b.drive(&w, &fc, c);
            shots += usize::from(d.action.buttons.contains(&"zr"));
            assert!(
                d.asked.is_some_and(|a| a[1] > 0.99),
                "straight on: {:?}",
                d.asked
            );
        }
        assert!(shots > 20, "painted ahead: {shots} of 60");
    }

    /// Where a way's points cross the enemy's ink with the gun free it is also offered painted ahead, its ways' parts with that gun; not
    /// with the gun on something, nor over no enemy's ink
    #[test]
    fn a_way_over_the_enemys_ink_is_also_offered_painted_ahead() {
        let b = painted_with(0, Some((2, 2.0, 4.0)));
        let w = world(100, [0.0, 15.5, 0.0], 1000, vec![]);
        let points: Vec<[f32; 3]> = (0..=20).map(|k| [0.0, 15.5, 0.5 * k as f32]).collect();
        let parts = vec![north(Gun::Meet)];
        let painted = crate::sequences::painted_ahead(&b, &w, Gun::Meet, &points, &parts).unwrap();
        assert_eq!(painted[0].gun, Gun::PaintAhead);
        assert!(crate::sequences::painted_ahead(&b, &w, Gun::Comers, &points, &parts).is_none());
        let dry = painted_with(0, None);
        assert!(crate::sequences::painted_ahead(&dry, &w, Gun::Meet, &points, &parts).is_none());
    }

    /// Short of a band of the enemy's ink across the way a planner part's feet go on, as its mind's do, with no tap ahead and no stop for
    /// its blot; the brain's own wish stops at the edge (live: the edge's tap on 3,286 presents under a part, its wait on 1,690)
    #[test]
    fn a_planner_part_short_of_the_enemys_ink_does_not_stop_for_a_tap() {
        let go = north(Gun::Meet);
        let run = |minds: bool| {
            let mut b = painted_with(0, Some((2, 1.0, 4.0)));
            let (mut stops, mut shots) = (0, 0);
            for f in 100..130 {
                let w = feet_on(f, [0.0, 15.5, 0.2], 0, [0.0, 0.0, 0.05], 0);
                let fc = Forecast::new(&w);
                b.plan_running = Some(committed(
                    Sequence::new("a way", vec![go.clone()]),
                    Vec::new(),
                    100,
                    &w,
                ));
                let mut c = b.choice_of(&w, &fc, &go);
                c.feet.hands_as_the_mind = minds;
                let d = b.drive(&w, &fc, c);
                stops += usize::from(d.asked.is_none());
                shots += usize::from(d.action.buttons.contains(&"zr"));
            }
            (stops, shots)
        };
        assert_eq!(run(true), (0, 0));
        let (stops, shots) = run(false);
        assert!(
            stops + shots > 0,
            "the drive's own edge: {stops} stops, {shots} shots"
        );
    }

    /// A planner part's stand firing keeps the stick at rest, as its mind's stand has the feet still: no nudge side to side (live: 8,034
    /// presents under a part, 19% of them)
    #[test]
    fn a_planner_stand_firing_keeps_the_stick_at_rest() {
        let chum = || salmonid(KIND_CHUM, [0.0, 15.5, 4.0], 1000);
        let run = |minds: bool| {
            let mut b = brain();
            let (mut fired, mut nudged) = (0, 0);
            for f in 100..140 {
                let w = world(f, [0.0, 15.5, 0.0], 1000, vec![chum()]);
                let fc = Forecast::new(&w);
                let s = w.foes.first().unwrap();
                let mut p = Proposal::new(Layer::Work, 1.0, "plan", "stay");
                p.feet = Feet::Stay;
                p.fires = true;
                p.hands_as_the_mind = minds;
                let mut c = Choice::alone(p, "plan");
                c.gun = Some(Shot::at(
                    GunClass::Threat,
                    s,
                    tactics::body_of(s),
                    tactics::width_of(s.raw.kind),
                ));
                c.gun_name = "plan";
                c.contract = true;
                let d = b.drive(&w, &fc, c);
                fired += usize::from(d.fired);
                nudged += usize::from(d.action.left_stick != Some(crate::control::stick_rest()));
            }
            (fired, nudged)
        };
        let (fired, nudged) = run(true);
        assert!(fired > 20, "{fired}");
        assert_eq!(nudged, 0);
        let (_, nudged) = run(false);
        assert!(nudged > 0, "the drive's own nudges");
    }

    /// Feet asked north under a planner part that do not move take no jump: the executor's stuck news makes the plan again, and its mind
    /// has no stuck jump; the brain's own wish jumps (live: 244 presents of B held so under a part, 16 jumps)
    #[test]
    fn a_planner_part_stuck_takes_no_jump() {
        let run = |minds: bool| {
            let mut b = brain();
            let mut jumps = 0;
            for f in 100..180 {
                let w = feet_on(f, [0.0, 15.5, 0.0], 4, [0.0; 3], 0);
                let fc = Forecast::new(&w);
                let mut p = Proposal::new(Layer::Work, 1.0, "plan", "run");
                p.feet = Feet::Dir([0.0, 1.0]);
                p.hands_as_the_mind = minds;
                let d = b.drive(&w, &fc, Choice::alone(p, "plan"));
                jumps += usize::from(d.action.buttons.contains(&"b"));
            }
            jumps
        };
        assert_eq!(run(true), 0);
        assert!(run(false) > 0);
    }

    /// A roll begun by the brain's own present runs on into the next, unless that is a planner part's, whose mind has no roll: it ends there
    #[test]
    fn a_roll_begun_before_a_planner_part_ends_as_the_part_begins() {
        for minds in [true, false] {
            let mut b = painted_with(0, None);
            b.roll_until = 140;
            b.roll_dir = [1.0, 0.0];
            let w = feet_on(110, [0.0, 15.5, 0.0], 0, [0.15, 0.0, 0.0], 0x96);
            let fc = Forecast::new(&w);
            let mut p = Proposal::new(Layer::Work, 1.0, "plan", "run");
            p.feet = Feet::Dir([0.0, 1.0]);
            p.turns_as_the_mind = true;
            p.hands_as_the_mind = minds;
            let d = b.drive(&w, &fc, Choice::alone(p, "plan"));
            let asked = d.asked.unwrap();
            if minds {
                assert!(asked[1] > 0.99, "the part's way: {asked:?}");
                assert_eq!(b.roll_until, 0);
            } else {
                assert!(asked[0] > 0.99, "the roll's: {asked:?}");
            }
        }
    }

    /// A planner part's stay with a gun of its own, nothing to shoot, on our ink: the kid stands as the mind's does, and no squid fills the
    /// tank; a stay whose gun only meets what comes swims and fills, as its mind's does
    #[test]
    fn a_planner_stay_with_a_gun_does_not_fill_as_a_squid() {
        for (swim, zl) in [(false, false), (true, true)] {
            let mut b = painted_with(0, None);
            let mut w = feet_on(100, [0.0, 15.5, 0.0], 0, [0.0; 3], 0);
            w.me.ink = 0.5;
            let fc = Forecast::new(&w);
            let mut p = Proposal::new(Layer::Work, 1.0, "plan", "stay");
            p.feet = Feet::Stay;
            p.swim = swim;
            p.hands_as_the_mind = true;
            let d = b.drive(&w, &fc, Choice::alone(p, "plan"));
            assert_eq!(
                d.action.buttons.contains(&"zl"),
                zl,
                "{swim} {:?}",
                d.action
            );
        }
    }

    /// A planner part's stay with nothing to shoot paints nothing: its mind's stay fires at nothing then (`paint_meanwhile` is the brain's)
    #[test]
    fn a_planner_stay_with_nothing_to_shoot_paints_nothing() {
        let mut b = brain();
        let w = world(100, [0.0, 15.5, 0.0], 1000, vec![]);
        let fc = Forecast::new(&w);
        let hold = Part::hold(120, Gun::Comers);
        b.plan_running = Some(committed(
            Sequence::new("a stay", vec![hold.clone()]),
            Vec::new(),
            100,
            &w,
        ));
        let c = b.choice_of(&w, &fc, &hold);
        assert!(c.gun.is_none(), "{:?}", c.gun_name);
    }

    /// A planner part's run along the shore goes on along it, as its mind's steps go a way that is
    /// free, and is not turned off it 3 units as the drive's own steer turns it
    #[test]
    fn a_planner_parts_run_turns_as_the_mind_and_not_from_the_shore() {
        let shore = || {
            let mut grid = Grid::flat(240, 240, 15.5);
            grid.ox = -60.0;
            grid.oz = -60.0;
            // The sea west of x -1.5
            Brain::new(Some(Nav::new(grid.platform((0, 117), (0, 240), 5.0), 9.0)))
        };
        for minds in [true, false] {
            let mut b = shore();
            // On the shore's margin (`nav::SHORE_REACH`, 1.5 from the water)
            let w = feet_on(100, [-0.5, 15.5, 0.0], 4, [0.0; 3], 0);
            let fc = Forecast::new(&w);
            let mut p = Proposal::new(Layer::Work, 1.0, "plan", "run");
            p.feet = Feet::Dir([0.0, 1.0]);
            p.hands_as_the_mind = minds;
            let d = b.drive(&w, &fc, Choice::alone(p, "plan"));
            let asked = d.asked.unwrap();
            if minds {
                assert!(asked[1] > 0.99, "along the shore: {asked:?}");
            } else {
                assert!(asked[1] < 0.99, "the drive's own turned it: {asked:?}");
            }
        }
    }

    /// A squid going north under a planner part onto bare ground walks there, as its mind's feet do: no ZL on bare ground (the decisions'
    /// `hands`: a squid on bare ground on 2.0% of the presents under a part in open-loop replays)
    #[test]
    fn a_planner_part_has_no_squid_on_bare_ground() {
        let mut b = painted_with(4, Some((0, 2.0, 30.0)));
        b.was_swimming = true;
        let w = feet_on(100, [0.0, 15.5, 1.0], 4, [0.0, 0.0, 0.15], 0x96);
        let fc = Forecast::new(&w);
        let mut p = Proposal::new(Layer::Work, 1.0, "plan", "run");
        p.feet = Feet::Dir([0.0, 1.0]);
        p.swim = true;
        p.hands_as_the_mind = true;
        let d = b.drive(&w, &fc, Choice::alone(p, "plan"));
        assert!(!d.action.buttons.contains(&"zl"), "{:?}", d.action);
    }

    /// The hands' inputs are what the drive sends for a part of theirs: the stick's way, ZL and ZR
    /// as they are, and no button of the drive's own
    #[test]
    fn the_hands_inputs_are_what_the_drive_sends() {
        for (zl, zr) in [(true, false), (false, true), (false, false)] {
            let mut b = painted_with(0, None);
            let w = feet_on(100, [0.0, 15.5, 0.0], 0, [0.0, 0.0, 0.1], 0x96);
            let fc = Forecast::new(&w);
            let mut p = Proposal::new(Layer::Work, 1.0, "plan", "go");
            p.feet = Feet::Dir([0.0, 1.0]);
            p.hands_as_the_mind = true;
            p.exact = Some(crate::hands::Inputs {
                way: Some([0.0, 1.0]),
                zl,
                zr,
                ..Default::default()
            });
            let d = b.drive(&w, &fc, Choice::alone(p, "plan"));
            let want: Vec<&str> = [("zl", zl), ("zr", zr)]
                .iter()
                .filter(|(_, on)| *on)
                .map(|(b, _)| *b)
                .collect();
            assert_eq!(d.action.buttons, want);
            assert!(d.asked.is_some_and(|a| a[1] > 0.99), "{:?}", d.asked);
        }
    }

    #[test]
    fn pass_bank_requires_a_real_egg_ground_and_a_safe_press() {
        let b = brain();
        let mut w = world(100, [0.0, 17.0, 0.0], 1000, vec![]);
        w.basket = Some([4.19, 18.1, 0.0]);
        assert!(!b.pass_bank_now(&w));
        w.held = 1;
        w.taking = true;
        assert!(!b.pass_bank_now(&w));
        w.taking = false;
        assert!(b.pass_bank_now(&w));
        w.me.normal[1] = 0.0;
        assert!(!b.pass_bank_now(&w));
        w.me.normal[1] = 1.0;
        w.me.under_feet = crate::walls::AIR;
        assert!(!b.pass_bank_now(&w));
        w.me.under_feet = 2;
        w.f = 104;
        assert!(!b.pass_bank_now(&w));
        w.f = 112;
        assert!(b.pass_bank_now(&w));
        w.basket = Some([4.51, 18.1, 0.0]);
        assert!(!b.pass_bank_now(&w));
        w.basket = Some([1.0, 21.0, 0.0]);
        assert!(!b.pass_bank_now(&w));
    }

    /// A wall to the west of feet at the origin, its foot `d` off, four high
    fn wall_west(d: f32) -> crate::walls::Up {
        crate::walls::Up::step([-d, 15.5, 0.0], [-d - 0.5, 19.5, 0.0])
    }

    #[test]
    fn an_active_sweep_leaves_a_distant_chum_but_still_meets_a_close_one() {
        let feet = [0.0, 15.5, 0.0];
        let at = |d| {
            world(
                100,
                feet,
                1000,
                vec![salmonid(KIND_CHUM, [0.0, 15.5, d], 1000)],
            )
        };
        let far = at(7.0);
        let mut wall = (4..24)
            .find_map(|k| {
                let mut m = crate::walls::WallMove::new(wall_west(k as f32 * 0.25), 100);
                matches!(m.step(&far), crate::walls::Do::Paint(_)).then_some(m)
            })
            .unwrap();
        let part = Part {
            act: Act::Climb {
                up: wall.up,
                frames: 77.0,
            },
            gun: Gun::Meet,
            end: End::frames(200),
        };
        let aims = |m, w: &World| {
            let mut b = brain();
            b.wall = Some(m);
            b.part_gun(w, &Forecast::new(w), &part, false).0.is_some()
        };
        assert!(!aims(wall, &far));
        assert!(aims(wall, &at(3.0)));
        wall.stage = crate::walls::Stage::Swim;
        assert!(aims(wall, &far));
    }

    #[test]
    fn a_program_is_taken_up_where_it_is_by_now() {
        let ends = [10, 30, 60];
        assert_eq!(Committed::part_at(&ends, 0), (0, 0));
        assert_eq!(Committed::part_at(&ends, 9), (0, 0));
        assert_eq!(Committed::part_at(&ends, 10), (1, 10));
        assert_eq!(Committed::part_at(&ends, 45), (2, 30));
        assert_eq!(Committed::part_at(&ends, 60), (3, 60));
    }

    /// A program of these parts that lives, each part's end at its frame
    fn program_of(parts: Vec<Part>, part_ends: Vec<i32>) -> crate::planner::Program {
        crate::planner::Program {
            seq: Sequence::new("a test's", parts),
            verdict: crate::judge::Verdict {
                alive: true,
                part_ends,
                ..Default::default()
            },
            track: Vec::new(),
        }
    }

    #[test]
    fn a_program_track_follows_an_early_arrival_and_waits_for_a_late_one() {
        use crate::rollout::Pace;
        let mut b = brain();
        let w = world(105, [0.0, 15.5, 0.0], 1000, vec![]);
        let mut go = Part::hold(60, Gun::Comers);
        go.act = Act::Go(crate::sequences::Route {
            to: [2.0, 15.5, 0.0],
            near: 0.5,
            points: vec![],
            frames: 18.0,
        });
        go.end.arrived = true;
        let c = program_of(vec![go, Part::run([1., 0.], 18, Gun::Meet)], vec![18, 36]);
        let mut plan = c;
        plan.track = (0..=6)
            .map(|i| Sample {
                t: 6 * i,
                q: w.pos(),
                hp: 1000.0,
                head: None,
                gun: Default::default(),
                part: usize::from(i > 3),
                pace: if i > 3 { Pace::Swim } else { Pace::Firing },
            })
            .collect();
        b.begin_program(&w, &w, plan, None);
        let mut late = w.clone();
        late.f += 24;
        let waits = b.track_inputs(&late).is_none();
        let c = b.plan_running.as_mut().unwrap();
        c.part = 1;
        c.part_f = w.f + 4;
        let mut early = w.clone();
        early.f += 4;
        assert_eq!((waits, b.track_inputs(&early).unwrap().zl), (true, true));
    }

    #[test]
    fn a_new_program_keeps_the_throws_clock_from_the_actual_acceptance() {
        let mut b = brain();
        let mut w = world(100, [1., 15.5, 1.], 1000, vec![]);
        w.me.special = 20014;
        let volley = crate::special::Volley {
            way: [1., 0.],
            targets: [[5., 15.5, 10.]; 3],
        };
        let part = Part {
            act: Act::Special(Box::new(volley)),
            gun: Gun::Meet,
            end: End::frames(crate::special::PRESS),
        };
        let seq = Sequence::new("test", vec![part, Part::hold(90, Gun::Comers)]);
        b.plan_running = Some(committed(seq, vec![], 100, &w));
        assert!(b.special.begin(&w, 100, &volley));
        assert_eq!(b.press_special(&w).action.buttons, ["r_stick"]);
        w.f = 101;
        // Not taken yet: the press has the pad and the part goes on
        {
            let decision = b.decide_by_plan(&w).ok().unwrap();
            assert_eq!(decision.action.buttons, ["r_stick"]);
            assert_eq!(b.rest_now(&w).unwrap().parts[0].end.frames, 1);
            w.f = 103;
            w.me.motion = 343;
            b.decide_by_plan(&w).ok().unwrap();
        }
        // Taken: the next part has the feet
        let running = b.plan_running.as_ref().unwrap();
        assert_eq!((running.part, b.special.stock), (1, 1));
        let rest = b.rest_now(&w).unwrap();
        let of = Some((rest.n, rest.part, rest.began));
        let other = crate::special::Volley {
            targets: [[9., 15.5, 1.]; 3],
            ..volley
        };
        let aim = Part {
            act: Act::Special(Box::new(other)),
            gun: Gun::Meet,
            end: End::frames(1),
        };
        let c = program_of(vec![aim, Part::hold(67, Gun::Comers)], vec![1, 68]);
        let mut now = w.clone();
        now.f = 111;
        // A newer program's places for the devices in the hand, the clock the acceptance's
        b.begin_program(&now, &w, c, of);
        assert_eq!(b.plan_running.as_ref().unwrap().part, 1);
        let cast = b.special.current.as_ref().unwrap();
        assert_eq!((cast.start, cast.volley.targets), (103, other.targets));
        assert_eq!(b.special.stock, 1);
    }

    #[test]
    fn a_retreat_from_a_distant_boss_agrees_on_a_nearby_chum() {
        let mut b = brain();
        let mut two = salmonid(KIND_CHUM, [0., 15.5, 2.], 300);
        two.record = 2;
        let one = salmonid(KIND_STINGER, [0., 15.5, 25.], 300);
        let w = world(100, [0., 15.5, 0.], 1000, vec![two, one]);
        let fc = Forecast::new(&w);
        let goals = crate::goals::list(&b, &w, &fc);
        let mut part = Part::hold(60, Gun::Boss((1, 1)));
        part.act = Act::Flee;
        let judge = crate::judge::Judge::new(&b, &w, &fc, &[], &goals, 60);
        let mut run = judge.begin();
        judge.push_to(&mut run, &part, 6);
        let ran = run.at.first_target();
        let live = b
            .part_gun(&w, &fc, &part, true)
            .0
            .and_then(|s| s.foe.map(|k| k.0));
        assert_eq!(ran, live);
    }

    #[test]
    fn a_program_and_its_seed_agree_on_tied_bosses() {
        let mut b = brain();
        let mut two = salmonid(KIND_STINGER, [-3., 15.5, 6.], 300);
        two.record = 2;
        let one = salmonid(KIND_STINGER, [3., 15.5, 6.], 300);
        let w = world(100, [0., 15.5, 0.], 1000, vec![two, one]);
        let fc = Forecast::new(&w);
        let goals = crate::goals::list(&b, &w, &fc);
        let part = Part::hold(60, Gun::Boss((1, 1)));
        let judge = crate::judge::Judge::new(&b, &w, &fc, &[], &goals, 60);
        let mut run = judge.begin();
        judge.push_to(&mut run, &part, 6);
        let ran = run.at.first_target();
        let live = b
            .part_gun(&w, &fc, &part, true)
            .0
            .and_then(|s| s.foe.map(|k| k.0));
        assert!(ran.is_some());
        assert_eq!(ran, live);
    }

    #[test]
    fn a_program_does_not_replay_an_arrival_seen_while_waiting() {
        let mut b = brain();
        let row = world(100, [0.0, 15.5, 0.0], 1000, vec![]);
        let now = world(105, [2.5, 15.5, 0.0], 1000, vec![]);
        let mut go = Part::hold(60, Gun::Meet);
        go.act = Act::Go(crate::sequences::Route {
            to: [1., 15.5, 0.],
            near: 0.5,
            points: vec![],
            frames: 18.,
        });
        go.end.arrived = true;
        let c = program_of(vec![go, Part::run([1., 0.], 18, Gun::Meet)], vec![18, 36]);
        let mut old = committed(c.seq.clone(), vec![], row.f, &row);
        old.part = 1;
        old.part_f = 103;
        old.part_began = 103;
        b.plan_running = Some(old);
        b.begin_program(&now, &row, c, Some((1, 0, 100)));
        let current = b.plan_running.as_ref().unwrap();
        assert_eq!((current.part, current.part_f), (1, 103));
    }

    #[test]
    fn a_program_does_not_skip_a_boss_that_is_still_alive() {
        let mut b = brain();
        let row = world(
            100,
            [0.0, 15.5, 0.0],
            1000,
            vec![salmonid(KIND_STINGER, [8.0, 15.5, 0.0], 300)],
        );
        let mut now = row.clone();
        now.f = 108;
        let c = program_of(
            vec![
                Part::hold(30, Gun::Boss(row.foes[0].key())),
                Part::hold(54, Gun::Meet),
            ],
            vec![6, 60],
        );
        b.begin_program(&now, &row, c, None);
        let c = b.plan_running.as_ref().unwrap();
        assert_eq!((c.part, c.part_f), (0, 100));
    }
}
