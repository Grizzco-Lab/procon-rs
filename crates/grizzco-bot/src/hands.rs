//! A planner part's hands as one function of what they see, for the drive and the mind alike.
//!
//! The live view is the world's ([`crate::executor`]), a run's is the mind's state
//! (`Mind::view`). The planner runs its best few sequences again frame by frame by these hands,
//! so that what it ranks is what the drive will do.
//!
//! A way goes to the next point of its path, turned as the mind's step turns it
//! ([`turn_as_the_mind`]). The gun is on what the mind's gun picks from the view, ZR down while
//! it is on one. A way painted ahead fires on the enemy's ink. ZL is down where the part's feet
//! swim on our ink with nothing fired.

use crate::brain::Brain;
use crate::geom::{flat, toward};
use crate::paint::Owner;
use crate::sequences::{Act, Gun, Part};

/// What the hands read at a present, the world's or a run's
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub q: [f32; 3],
    /// A squid now, and in the air
    pub squid: bool,
    pub in_air: bool,
    /// The ground under the feet as the paint has it (a run's with its own paint)
    pub ground: Owner,
    pub ink: f32,
    /// Flat speed, units a frame
    pub speed: f32,
    /// Where the gun's target is to be hit, by the mind's pick from here, and whether the aim is within the mind's hold of it
    pub target: Option<[f32; 3]>,
    /// Flat velocity, units a frame (a jump's speed is its share along the gap's line)
    pub vel: [f32; 2],
    /// The camera's flat forward, a unit vector, and its pitch now (a row's `aim_pitch`): the thunder step's tap goes with the aim on its
    /// point ([`free_shot_on`]), as the drive's does
    pub aim: [f32; 2],
    pub pitch: f32,
    /// For a back-off ([`Act::Flee`]): the way off from what is near the feet as the reader has it, a run's own
    /// ([`crate::rollout::mind::Mind::away_dir`], the mind's [`crate::rollout::mind::Walk::Away`]) or the drive's way for its part; none
    /// for every other part
    pub away: Option<[f32; 2]>,
    /// For the eggs' part ([`Act::Eggs`]): where it has the feet going and whether a throw goes, as the reader has them (a run's, the mind's
    /// own way of eggs, `Brain::eggs_to`, and its throw; the drive's, its egg tactics' choice); none for every other part
    pub eggs: Option<EggWay>,
    /// A bank is safe on this present during an ordinary move, independently of the gun.
    pub pass_bank: bool,
    /// The world's frame (a run's: its start's and the run's own), for A's presses ([`A_PRESS`])
    pub frame: u64,
    /// What the hands kept of the presents before ([`Kept`])
    pub kept: Kept,
}

/// The eggs' part's way at a present ([`View::eggs`]): where the feet go (the egg to take, or home with one), none to stay, and whether
/// the egg held is being thrown
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EggWay {
    pub to: Option<[f32; 3]>,
    pub throw: bool,
}

/// A throw's A is pressed for this many frames of each twice as many, as the drive's (`brain`'s own): a press, then a release, so that
/// each is a press
pub(crate) const A_PRESS: u64 = 8;

/// What the hands keep of the presents before, the drive's and a run's alike
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kept {
    pub f: i64,
    pub leap: Option<([f32; 3], i64)>,
    pub zr_f: Option<i64>,
    pub swam: bool,
    pub tap_until: i64,
    pub reach: f32,
    /// The player's thunder step under a part: until when its tap's trigger is down, when its next
    /// press goes, and the side of its last tap's point
    pub step_until: i64,
    pub step_next: i64,
    pub step_side: f32,
    /// The tap at the feet on the enemy's ink ([`feet_tap`]): since when the aim is going down for one, until when its trigger is down,
    /// when the next may begin, and whether it has the hands at this present
    pub feet_wanted: Option<i64>,
    pub feet_until: i64,
    pub feet_next: i64,
    pub feet_tapping: bool,
}

/// The tap at the feet: its point this far along the way, the aim's pitch its press waits for or
/// [`FEET_AIM_MOST`] frames at the most (the drive's `FLICK_MOST`), the frames its trigger is down
/// (the drive's `FLICK_TAP`), and the frames from one press to the next
pub(crate) const FEET_REACH: f32 = 0.3;
pub(crate) const FEET_PRESS_PITCH: f32 = -0.7;
pub(crate) const FEET_AIM_MOST: i64 = 22;
pub(crate) const FEET_TAP: i64 = 2;
pub(crate) const FEET_AGAIN: i64 = 20;

/// The tap at the feet at a present: on the enemy's ink, on the ground and not a squid at speed
/// riding over it (the drive's [`crate::brain::SWIM_CROSS_SPEED`]), with a way, a shot in the tank
/// and no egg's throw, the camera goes down on a point [`FEET_REACH`] along the way and the trigger
/// goes down [`FEET_TAP`] frames once the aim is at [`FEET_PRESS_PITCH`]; a tap begun is given up
/// where the feet are off the ink before its press
pub(crate) fn feet_tap(
    view: &View,
    way: Option<[f32; 2]>,
    throws: bool,
    kept: &mut Kept,
) -> (bool, Option<[f32; 3]>) {
    let f = view.kept.f;
    let on = (view.ground == Owner::Enemy || (view.ground == Owner::Neither))
        && !view.in_air
        && !(view.squid && view.speed >= crate::brain::SWIM_CROSS_SPEED)
        && !throws
        && kept.leap.is_none()
        && view.ink >= crate::brain::INK_FLOOR;
    kept.feet_tapping = false;
    let Some(d) = way.filter(|_| on || f < kept.feet_until) else {
        kept.feet_wanted = None;
        return (false, None);
    };
    if on && kept.feet_wanted.is_none() && f >= kept.feet_until && f >= kept.feet_next {
        kept.feet_wanted = Some(f);
    }
    if let Some(since) = kept.feet_wanted
        && (view.pitch <= FEET_PRESS_PITCH || f - since >= FEET_AIM_MOST)
    {
        kept.feet_until = f + FEET_TAP;
        kept.feet_next = f + FEET_AGAIN;
        kept.feet_wanted = None;
    }
    let zr = f < kept.feet_until;
    if !(zr || kept.feet_wanted.is_some()) {
        return (false, None);
    }
    kept.feet_tapping = true;
    (zr, Some(tap_point(view.q, d, FEET_REACH, 0.0)))
}

/// What the thunder step reads at a present, the drive's world ([`Brain::drive`]) and the hands' view alike, so that one rule says when
/// its tap begins ([`Thunder::begins`]) and when the run over ground not ours has the camera on the way ([`Thunder::runs`])
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Thunder {
    /// A way wished now
    pub way: bool,
    /// A squid the present before (the drive's `was_swimming`), the flat speed now and the tank
    pub swimming: bool,
    pub speed: f32,
    pub ink: f32,
    /// The feet on the enemy's ink
    pub enemy_here: bool,
    /// The way's ground [`tap_ahead`] on is ours, and the point 1.5 on takes ink in a clear line from the muzzle ([`thunder_ground`])
    pub ours_far: bool,
    pub ahead_takes: bool,
    /// Going somewhere or getting away (the drive's `getting_away`), and the gun on something (its `top`)
    pub getting_away: bool,
    pub gun_on: bool,
    /// Nothing else has the hands (the drive's `hands`, `flicking` and `wall_do`), and what cannot wait has the trigger (`cannot_wait`)
    pub free: bool,
    pub cannot_wait: bool,
    /// The paint watch's rest is over (`paint_rest_until`), and the way is long enough for a tap (the drive's path, or a part's)
    pub rested: bool,
    pub long: bool,
}

impl Thunder {
    /// The run over ground not ours wants the camera on the way, for the aim to be there when the tap goes (the drive's `thunder_way`)
    pub fn runs(&self) -> bool {
        self.getting_away
            && !self.ours_far
            && (!self.enemy_here || self.swimming)
            && !self.cannot_wait
            && self.way
            && self.free
            && self.ink > crate::brain::THUNDER_RUN_INK
    }

    /// A tap begins at frame `f`, the last one's rest over at `rest_until` (the drive's "thunder")
    pub fn begins(&self, f: i64, rest_until: i64) -> bool {
        self.free
            && f >= rest_until
            && (self.rested || self.getting_away)
            && (!self.gun_on || self.getting_away)
            && self.way
            && !self.ours_far
            && (!self.enemy_here || self.swimming)
            // On the swim it is a shot for feet going somewhere: a squid hardly moving is in a refill, or at the end of its way
            && (!self.swimming || self.speed >= crate::brain::SHOT_FROM_SPEED)
            && self.ink > crate::brain::THUNDER_RUN_INK
            && self.long
            && self.ahead_takes
    }
}

/// How far along the way its ground says whether a tap is wanted: on the swim the next patch is put down before this one ends, from a walk
/// further (the drive's `THUNDER_SWIM_AHEAD` and `THUNDER_TAP_AHEAD`)
pub(crate) fn tap_ahead(swimming: bool) -> f32 {
    if swimming {
        crate::brain::THUNDER_SWIM_AHEAD
    } else {
        crate::brain::THUNDER_TAP_AHEAD
    }
}

/// The way's ground for a tap from `q` along `d` ([`Thunder::ours_far`], [`Thunder::ahead_takes`]): whether `ours` has the ground
/// [`tap_ahead`] on, and whether the point 1.5 on takes ink in a clear line from the muzzle by the map (the drive's `ours_far` and `ahead`)
pub(crate) fn thunder_ground(
    brain: &Brain,
    q: [f32; 3],
    d: [f32; 2],
    swimming: bool,
    ours: &dyn Fn(f32, f32) -> bool,
) -> (bool, bool) {
    let k = tap_ahead(swimming);
    let ours_far = ours(q[0] + d[0] * k, q[2] + d[1] * k);
    let a = [q[0] + d[0] * 1.5, q[1], q[2] + d[1] * 1.5];
    let takes = brain.nav.as_ref().is_none_or(|n| {
        n.grid.takes_ink(a[0], q[1], a[2], n.water)
            && n.grid
                .clear_line([q[0], q[1] + crate::gun::MUZZLE_UP, q[2]], a)
    });
    (ours_far, takes)
}

/// The frames a tap's paint has from its start: on the swim the aim's to come down to it, from a walk its shot's
pub(crate) fn tap_window(swimming: bool) -> u64 {
    if swimming {
        crate::brain::THUNDER_AIM_WAITS
    } else {
        crate::brain::THUNDER_PAINT
    }
}

/// How far along the way the run's aim goes: on the swim to the tap under the feet, from a walk the run's
pub(crate) fn run_reach(swimming: bool) -> f32 {
    if swimming {
        crate::brain::THUNDER_SWIM_REACH
    } else {
        crate::brain::THUNDER_RUN_AHEAD
    }
}

/// How far along the way a tap's shot goes as it begins: short of a swim jump's takeoff near (its distance), else the run's ([`run_reach`])
pub(crate) fn tap_reach(swimming: bool, takeoff: Option<f32>) -> f32 {
    match takeoff {
        Some(d) => d.clamp(1.0, crate::brain::THUNDER_RUN_AHEAD),
        None => run_reach(swimming),
    }
}

/// Where a tap's shot goes: `reach` along the way and `side` across it (the drive's `way_point`)
pub(crate) fn tap_point(q: [f32; 3], d: [f32; 2], reach: f32, side: f32) -> [f32; 3] {
    [
        q[0] + d[0] * reach - d[1] * side,
        q[1],
        q[2] + d[1] * reach + d[0] * side,
    ]
}

/// Whether a free shot's aim is on its point, the drive's rule: within [`crate::brain::FREE_SHOT_ON`] of its bearing (as far as the run's
/// cone, [`crate::brain::thunder_cone`], for the run's tap) and its pitch within 1.3 times that, and on the swim's tap within
/// [`crate::brain::THUNDER_AIM_ON`] of its pitch
pub(crate) fn free_shot_on(bearing: f32, pitch_off: f32, cone: bool, swim_shot: bool) -> bool {
    let tolerance = crate::brain::FREE_SHOT_ON;
    let bearing_on = if cone {
        tolerance.max(crate::brain::thunder_cone())
    } else {
        tolerance
    };
    bearing.abs() <= bearing_on
        && pitch_off <= tolerance * 1.3
        && (!swim_shot || pitch_off <= crate::brain::THUNDER_AIM_ON)
}

/// The swim's tap once its trigger is down at `f`: until when its paint goes, and when the next may begin, its blot under the feet then
pub(crate) fn swim_pressed(f: i64) -> (i64, i64) {
    (
        f + crate::brain::THUNDER_PAINT_SWIMMING as i64,
        f + crate::brain::THUNDER_SHOT_LANDS as i64,
    )
}

/// One present's inputs: the stick's way in the world at a full push (none at rest), ZL, ZR, B and A (an egg's throw)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inputs {
    pub way: Option<[f32; 2]>,
    pub zl: bool,
    pub zr: bool,
    pub b: bool,
    pub a: bool,
}

/// Whether these hands have a part: a way, a run, a stay, a refill, a back-off, the eggs' way, as the gun on what meets the way, what
/// comes or a boss, or painting ahead; not a climb, a Fish Stick's side nor a relay, whose hands stay the drive's
pub(crate) fn has(part: &Part) -> bool {
    matches!(
        part.act,
        Act::Go(_) | Act::Run(_) | Act::Hold | Act::Refill | Act::Flee | Act::Eggs
    )
}

/// What the hands do with a part at a view, what they keep for the next one, and the point the camera goes to where it is not the gun's
pub(crate) fn step(
    brain: &Brain,
    part: &Part,
    view: &View,
    owner_at: &dyn Fn([f32; 3]) -> Owner,
) -> Option<(Inputs, Kept, Option<[f32; 3]>)> {
    if !has(part) {
        return None;
    }
    let enemy_at = |q: [f32; 3]| owner_at(q) == Owner::Enemy;
    let paints = matches!(part.gun.own(), Gun::PaintAhead);
    let q = view.q;
    let want = match &part.act {
        Act::Go(r) if flat(q, r.to) <= r.near.max(0.6) => None,
        Act::Go(r) => crate::rollout::path_next(&r.points, q)
            .or(Some(r.to))
            .map(|to| toward(q, to))
            .filter(|d| *d != [0.0, 0.0]),
        Act::Run(d) => Some(*d),
        Act::Flee => view.away,
        Act::Eggs => view
            .eggs
            .and_then(|e| e.to)
            .map(|to| toward(q, to))
            .filter(|d| *d != [0.0, 0.0]),
        _ => None,
    };
    let mut way =
        want.and_then(|d| turn_as_the_mind(brain, q, d, paints || enemy_at(q), &enemy_at));
    // A gap of the way's path is jumped as the drive jumps it under a part: B from the takeoff, the way along its line
    let jump = match &part.act {
        Act::Go(r) => leap(brain, &r.points, view),
        _ => Leap::None,
    };
    let mut b = false;
    let mut kept = view.kept;
    match jump {
        Leap::None => kept.leap = None,
        Leap::Going(to) => way = Some(toward(q, to)).filter(|d| *d != [0.0, 0.0]),
        Leap::Line(d) => way = Some(d),
        Leap::Wait => way = None,
        Leap::Goes(to, d) => {
            way = Some(d);
            kept.leap = Some((to, view.kept.f));
        }
    }
    if let Some((_, took)) = kept.leap
        && view.kept.f < took + JUMP_B
    {
        b = true;
    }
    let throws = view.eggs.is_some_and(|e| e.throw);
    let a = (throws && view.frame % (A_PRESS * 2) < A_PRESS)
        || (view.pass_bank && !b && view.eggs.is_none());
    // The tap at the feet on the enemy's ink ([`feet_tap`]) has the trigger and the camera before
    // the part's gun, ZL let go for it. For a dive it is a refill's, where the feet stand, down
    // before them as they look
    let taps = matches!(part.act, Act::Refill) && brain.lane_takes(q);
    let tap_way = Some(view.aim);
    if !taps {
        kept.feet_wanted = None;
        kept.feet_tapping = false;
    }
    if taps && let (zr, Some(look)) = feet_tap(view, tap_way, throws, &mut kept) {
        if zr {
            kept.zr_f = Some(view.kept.f);
        }
        kept.swam = false;
        return Some((
            Inputs {
                way,
                zl: false,
                zr,
                b,
                a,
            },
            kept,
            Some(look),
        ));
    }
    // The gun as the mind's: ZR down while its gun is on a target, the aim coming round to it
    // meanwhile, as the mind's feet go at a walk firing from the step its gun is on one
    // (`rollout`'s `firing`) and count its shots once the aim is within its hold (`look_fires`);
    // else, painting ahead, the way's shots on the enemy's ink
    let firing = view.target.is_some();
    let painting = paints
        && view.target.is_none()
        && view.ground == Owner::Enemy
        && !view.in_air
        && way.is_some()
        && view.ink >= crate::brain::INK_FLOOR + crate::gun::shot_ink()
        && !(view.squid && view.speed >= crate::brain::SWIM_CROSS_SPEED);
    // Where the hands play the way's paint goes as the drive's wade paint goes: the camera on its
    // point, and the trigger once the aim is on it ([`free_shot_on`]), for a shot goes where the
    // aim is and paints the way only from then. No squid on a grate or a step from one, nor toward
    // the sea, as the mind's step has it (`rollout`'s `swims`, `Brain::grate_near`, the drive's
    // "kid by a grate"): with a gap's jump at hand only the feet's own cell counts, as the drive's
    // own check has it then
    let grate = brain.grate_near(q, if jump == Leap::None { way } else { None });
    let zr = firing || painting;
    // A squid where the part's feet swim, on our ink, nothing fired; in the air as it went up. The swim's tap keeps ZL down through its
    // press, and its shot landing keeps the squid on over the enemy's ink, as the drive's `on_the_swim` and `shot_landing` (on bare ground
    // under a part the drive walks)
    let swims = match part.act {
        Act::Go(_) | Act::Refill | Act::Eggs => true,
        _ => matches!(
            part.gun.own(),
            Gun::Meet | Gun::PaintAhead | Gun::Ring(_) | Gun::Bomb(_)
        ),
    };
    let zl = if view.in_air {
        view.squid
    } else {
        swims && !zr && !grate && view.ground == Owner::Ours
    };
    if zr {
        kept.zr_f = Some(view.kept.f);
    }
    kept.swam = zl;
    Some((Inputs { way, zl, zr, b, a }, kept, None))
}

/// How far ahead of a kid's feet a way painted ahead ([`crate::sequences::Gun::PaintAhead`]) is
/// ours before it is swum, and of a squid's before the swim is left for the next shots
const LANE_KID: [f32; 3] = [1.5, 3.0, 4.5];
const LANE_SQUID: [f32; 1] = [1.2];

/// Whether the feet's way wants a shot from where they are: the ground ahead that takes ink not ours yet. `ours` says so of a place, none where
/// it takes none
pub(crate) fn lane_wants_paint(
    q: [f32; 3],
    way: [f32; 2],
    swims: bool,
    ours: impl Fn([f32; 3]) -> Option<bool>,
) -> bool {
    let ahead: &[f32] = if swims { &LANE_SQUID } else { &LANE_KID };
    ahead
        .iter()
        .any(|k| ours([q[0] + way[0] * k, q[1], q[2] + way[1] * k]) == Some(false))
}

impl Kept {}

/// What a swim jump over a gap of a way's path has the hands do now, as the drive has it under a part ([`Brain::drive`]'s swim jump,
/// `minds`): none near; a jump under way going on toward where it comes down ([`Leap::Going`]); on the gap's line before its takeoff, along
/// it ([`Leap::Line`]); at its takeoff, the jump at the speed it takes ([`Leap::Goes`], B for [`JUMP_B`] frames) or, short of that speed,
/// the feet standing at its edge ([`Leap::Wait`]); off its line, the path's own way
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Leap {
    None,
    Going([f32; 3]),
    Line([f32; 2]),
    Wait,
    Goes([f32; 3], [f32; 2]),
}

/// B held for a swim jump, frames, the most its flight is waited for, and how near the takeoff it is seen to, along and off its line
/// ([`Brain::drive`]'s own)
pub(crate) const JUMP_B: i64 = 16;
const JUMP_AIR_MOST: i64 = 120;
const JUMP_SEEN: f32 = 3.5;
const JUMP_TAKES_OFF: f32 = 0.8;
const JUMP_OFF_LINE: f32 = 1.0;
/// How many of the path's next stretches a gap is looked for in, and the frames after a shot a jump waits for
const JUMP_PATH_LOOK: usize = 12;
const RUN_UP_SHOT: i64 = 12;

/// The swim jump of a way's path at a present ([`Leap`]), as the drive takes it under a part: the path from the point nearest the feet on
/// (the drive drops what is behind it, `next_on_path`), its first gap in [`JUMP_PATH_LOOK`] stretches that a swim jump takes, seen from
/// within [`JUMP_SEEN`]; the jump goes from on its line at the speed it needs, a squid that swam the present before and fired none for
/// [`RUN_UP_SHOT`]
pub(crate) fn leap(brain: &Brain, points: &[[f32; 3]], view: &View) -> Leap {
    let (q, f) = (view.q, view.kept.f);
    if let Some((to, took)) = view.kept.leap {
        let landed = !view.in_air && f >= took + JUMP_B;
        return if landed || f >= took + JUMP_AIR_MOST {
            Leap::None
        } else {
            Leap::Going(to)
        };
    }
    let Some((a, l)) = gap_ahead(brain, points, q) else {
        return Leap::None;
    };
    let line = toward(a, l);
    let along = (q[0] - a[0]) * line[0] + (q[2] - a[2]) * line[1];
    let across = ((q[0] - a[0]) * line[1] - (q[2] - a[2]) * line[0]).abs();
    if across > JUMP_OFF_LINE || along > JUMP_TAKES_OFF {
        return Leap::None;
    }
    if along < -JUMP_TAKES_OFF {
        return Leap::Line(line);
    }
    let needs =
        crate::nav::jump_speed_for(flat(a, l), a[1] - l[1]).max(crate::nav::JUMP_SPEED_LEAST);
    let going = view.vel[0] * line[0] + view.vel[1] * line[1];
    if going >= needs * crate::brain::JUMP_GOING_ON
        && view.speed >= needs
        && view.squid
        && view.kept.swam
        && view.kept.zr_f.is_none_or(|z| f >= z + RUN_UP_SHOT)
    {
        Leap::Goes(l, line)
    } else {
        Leap::Wait
    }
}

/// The first gap of a way's path from the point nearest the feet on (the drive drops what is behind it, `next_on_path`) in
/// [`JUMP_PATH_LOOK`] stretches that a swim jump takes, seen from within [`JUMP_SEEN`]: where it goes from and comes down (the drive's
/// `jump_ahead`)
pub(crate) fn gap_ahead(
    brain: &Brain,
    points: &[[f32; 3]],
    q: [f32; 3],
) -> Option<([f32; 3], [f32; 3])> {
    let nav = brain.nav.as_ref()?;
    let off = |p: &[f32; 3]| flat(*p, q) + (p[1] - q[1]).abs();
    let nearest = points
        .iter()
        .enumerate()
        .min_by(|a, b| off(a.1).total_cmp(&off(b.1)))
        .map_or(0, |(i, _)| i);
    points[nearest.min(points.len())..]
        .windows(2)
        .take(JUMP_PATH_LOOK)
        .find(|w| nav.jump_between(w[0], w[1]))
        .filter(|w| flat(q, w[0]) <= JUMP_SEEN)
        .map(|w| (w[0], w[1]))
}

/// A way turned as the mind's step turns its own (`rollout`'s `advance`): the first of the mind's
/// turns of it (`rollout::TURNS`: straight on, then 45 and 90 degrees either side) free of what
/// stands in the way and of the sea for a step ([`MIND_STEP`]), the first of those not onto the
/// enemy's ink unless `on_enemy` (the feet on it, or a way that paints across it); none where none
/// is free
pub(crate) fn turn_as_the_mind(
    brain: &Brain,
    q: [f32; 3],
    want: [f32; 2],
    on_enemy: bool,
    enemy_at: &dyn Fn([f32; 3]) -> bool,
) -> Option<[f32; 2]> {
    let mut first = None;
    for (s, c) in crate::rollout::TURNS {
        let way = [want[0] * c - want[1] * s, want[0] * s + want[1] * c];
        if !brain.step_free(q, way, MIND_STEP, false) {
            continue;
        }
        first.get_or_insert(way);
        let to = [q[0] + way[0] * MIND_STEP, q[1], q[2] + way[1] * MIND_STEP];
        if on_enemy || !enemy_at(to) {
            return Some(way);
        }
    }
    first
}

/// How far ahead a way is looked along for its turns, as a step of the mind's goes
pub(crate) const MIND_STEP: f32 = 1.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::Nav;

    use crate::terrain::Grid;

    /// The one rule of a shot into the basket ([`Brain::meets_basket`]): a level shot north at a wall 3 off meets the stage there, which is
    /// the basket where the basket stands at it and not where it stands 4 to a side; a basket further off than the shot's point and its
    /// width is not looked along for
    #[test]
    fn a_shot_meets_the_basket_where_the_basket_stands_in_its_arc() {
        let mut grid = Grid::flat(240, 240, 15.5).raised(126, 20.0);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let b = Brain::new(Some(Nav::new(grid, 9.0)));
        let q = [0.0, 15.5, 0.0];
        let point = [0.0, 16.2, 6.0];
        let no_body = |_: [f32; 3]| false;
        let pitch = crate::gun::solve(q, [0.0, 1.0], [0.0, 16.2, 3.0]).pitch;
        assert!(b.meets_basket(
            q,
            [0.0, 1.0],
            pitch,
            point,
            &no_body,
            Some([0.0, 15.5, 3.4])
        ));
        assert!(!b.meets_basket(
            q,
            [0.0, 1.0],
            pitch,
            point,
            &no_body,
            Some([4.0, 15.5, 3.4])
        ));
        assert!(!b.meets_basket(
            q,
            [0.0, 1.0],
            pitch,
            [0.0, 16.2, 1.0],
            &no_body,
            Some([0.0, 15.5, 6.0])
        ));
    }
}
