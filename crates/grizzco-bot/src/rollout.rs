//! The forward check: every decision of the feet goes through it, in one place. Each move there is to make now is taken
//! five seconds on in the mind, as the first of a few: then to the eggs, or standing and shooting, or getting away, or on
//! with what it was, whichever comes out best, in steps that grow coarser further out. What comes on meanwhile comes on:
//! Chums and Cohocks by the chase model and their measured bites, a Maws and an Eel's head after the feet, a Steelhead's
//! bomb by its cycle, zones at their times; the ground as it is, falls included, onto whatever ink or water is under them;
//! eggs that lie there and what can be banked by then, and the gun as it fires.
//!
//! All the moves there are weigh in one sum, and the best goes: what the tactics propose, standing
//! with the trigger held, backing firing and swimming off along each way, which are no rules of
//! their own.
//!
//! Constants are marked as in [`crate::tactics`]: F fitted on rows, R read, G a guess.

use crate::brain::{
    Brain, DEPOSIT_GOAL, DEPOSIT_NEAR, EGGS_ONLY, Feet, GunClass, INK_FLOOR, Layer, Name, Proposal,
    SWIM, WALK, WALK_FIRING, arc_clear,
};
use crate::danger::{self, EEL_HEAD_RADIUS, EEL_SPEED, Forecast, Zone};
use crate::geom::Hyp;
use crate::geom::{dist, finite, flat, toward, unit2};
use crate::gun;
use crate::paint::Owner;
use crate::tactics::{PILLAR_TOP, STINGER_SHOT};
use crate::world::{KIND_FLYFISH, KIND_MAWS, KIND_STEELHEAD, KIND_STINGER, World};

mod bite;
pub(crate) mod bodies;
mod boss_paint;
mod dying;
pub(crate) mod flight;
mod hazards;
pub(crate) mod hopthrow;
pub(crate) mod lives;
pub(crate) mod mind;
pub(crate) mod parts;
mod rings;
pub(crate) mod run_paint;
mod track;

std::thread_local! {
    /// The move being stepped is a frame of inputs given from outside, the hands': its ZL and ZR
    /// are the input's, on any ground and with or without a target, Keep A too so only a sent bank
    /// earns credit.
    static GIVEN: core::cell::Cell<Option<crate::hands::Inputs>> = const { core::cell::Cell::new(None) };
}

/// The given inputs of the move being stepped ([`GIVEN`]), none where its inputs are the look's own; and setting them
fn given() -> Option<crate::hands::Inputs> {
    GIVEN.with(|g| g.get())
}

pub(crate) fn set_given(inputs: Option<crate::hands::Inputs>) {
    GIVEN.with(|g| g.set(inputs));
}

/// The stages of a plan: frames, and how long a step of the mind is in them. Ten seconds in all:
/// the first three branch, and the fourth goes on from each as the feet would go on by then, to the
/// plan's first task with the gun on what comes
const STAGES: [(i32, i32); 4] = [(45, 6), (90, 12), (165, 24), (0, 30)];
/// How far a look goes, frames: all its stages
pub(crate) const LOOK_FRAMES: i32 = STAGES[0].0 + STAGES[1].0 + STAGES[2].0 + STAGES[3].0;
/// Further out the world will have changed: what is lost counts for this much from these frames on
const LATER: [(i32, f32); 2] = [(120, 0.7), (200, 0.5)];
/// Past this a death in the mind is not sure enough to turn a move down for, and counts for this
/// much
const DEAD_SURE: i32 = 180;
const DEAD_LATER: f32 = 0.6;
/// At the high hazard levels, the share of a death a lesser's whole bite is that a look foresees
/// and the feet live through, in a look that lives (in one that dies the death is what its bites
/// came to, and a death in the look counted a bite before it as all of one): the look's own verdict
/// of living is that much more often wrong when it has such a bite in it than when it has none,
/// where its HP was priced as hazard 0's odds, about 0.03 a bite from full ([`death_odds`])
const BITE_DIES_HIGH: f32 = 0.16;
/// The same of an Eel's head, its bites on its level and up a step alike, by their share of a whole
/// bite
const EEL_BITE_DIES_HIGH: f32 = 0.14;
/// The share from which a bite that kills is taken to land: the likelier of a bite and none
const SURE_BITE: f32 = 0.5;
const SUM_GAP: u64 = 5;
/// How many plans go on to the last stage from each first move
const PLANS_KEPT: usize = 2;
/// The feet in the air: gravity a frame on a fall, and how much they still go along it
const FALL_FROM: f32 = 0.02;
const FALL_G: f32 = 0.0068;
const AIR_ALONG: f32 = 0.06;
/// The same as a squid, ZL held through the fall
const AIR_SQUID: f32 = 0.1;
/// How near its place a jump of a path goes, in the mind's steps
const JUMP_AT: f32 = 1.2;
/// A step down from this much is in the air, and from this much over the sea no walk into it
const IN_THE_AIR: f32 = 0.1;
const OFF_A_HEIGHT: f32 = 1.0;
/// How far over the feet a step is taken in stride, and what a wall takes up over that (as [`crate::nav`])
const STEP_UP: f32 = 0.6;
/// A Fish Stick's top: how wide, and how far under it the feet still count as on it
const COLUMN_ON_TOP: f32 = 3.0;
const COLUMN_UNDER: f32 = 0.6;
/// How far from its axis its top stops a line, and its stem
const COLUMN_TOP_WIDE: f32 = 2.7;
const COLUMN_STEM: f32 = 1.2;
/// What leaving a Fish Stick's top costs, in HP: the long way back up to what is there, for the player a thing to avoid
const COLUMN_LEFT: f32 = 250.0;
/// And for each egg left up there
const COLUMN_EGG_LEFT: f32 = 200.0;
const WALL_FROM: f32 = 0.6;
const WALL_TO: f32 = 1.4;
/// A small step in the mind: how far ahead of the feet its edge is looked for, out to where a squid takes off for it, how far past the edge the
/// jump lands and what height the landing may differ by; its frames are the drive's jump's, by its form (a squid's or a kid's)
const STEP_LOOKS: [f32; 5] = [0.5, 1.0, 1.5, 2.0, 2.5];
const STEP_LANDS: f32 = 0.5;
const STEP_SPARE: f32 = 0.1;
/// A way that meets what stands in it turns, as the feet will, by sine and cosine: on, then the nearer turns
pub(crate) const TURNS: [(f32, f32); 5] = [
    (0.0, 1.0),
    (0.707, 0.707),
    (-0.707, 0.707),
    (1.0, 0.0),
    (-1.0, 0.0),
];
/// A bite: it begins at a Salmonid's reach and it goes on coming at this speed until it lands, this
/// far over or under the feet at most, and how long it is before it comes on again
const BITE_LUNGE: f32 = 0.05;
pub(crate) const BITE_HIGH: f32 = 2.5;
/// What walks under a squid held on a wall reaches it after this long, frames: the longest one was
/// seen under one, 2.5 and more over it, and did not hit
const WALL_REACHES: f32 = 61.0;
/// How near the feet what comes up its ramp is on their level
const RAMP_ARRIVES: f32 = 1.0;
const BITE_REST: f32 = 60.0;
/// An Eel's head after a bite: it comes straight on, with no rest, while the bite's knock carries
/// the feet so far along the way from it over so many frames, their own way waiting
const EEL_KNOCK: f32 = 4.3;
const EEL_KNOCK_FRAMES: f32 = 24.0;
/// What of a job's end a bite on a Fish Stick's top is
const KNOCKED_OFF_DIES: f32 = 0.65;
/// A bite's knock: how far on it carries the feet, and how much of a job's end it is when that is
/// over the sea
const KNOCKED_IN_DIES: f32 = 0.7;
/// How far a bite's knock carries the feet along the way from what bit them, by kind: its first
/// quartile, median, third quartile and 90th percentile. One reach of 4.0 for all had a Cohock's
/// knock into the sea from 4.6 off it unpriced
pub fn knock_reach(kind: u8) -> [f32; 4] {
    match kind {
        crate::world::KIND_COHOCK => [2.7, 4.8, 6.1, 6.7],
        crate::world::KIND_SMALLFRY => [1.0, 1.9, 3.2, 4.2],
        crate::world::KIND_EEL => [0.3, 4.0, 5.4, 6.2],
        _ => [2.6, 3.6, 4.2, 5.5],
    }
}

/// The share of a kind's knocks that carry the feet at least so far: all of them to nothing, then by its quartiles and 90th, none a unit past
/// that
pub(crate) fn knock_share(kind: u8, far: f32) -> f32 {
    let [q1, q2, q3, q9] = knock_reach(kind);
    let points = [
        (0.0, 1.0),
        (q1, 0.75),
        (q2, 0.5),
        (q3, 0.25),
        (q9, 0.1),
        (q9 + 1.0, 0.0),
    ];
    points.windows(2).find(|w| far <= w[1].0).map_or(0.0, |w| {
        let t = ((far - w[0].0) / (w[1].0 - w[0].0).max(1e-3)).clamp(0.0, 1.0);
        w[0].1 + (w[1].1 - w[0].1) * t
    })
}

/// How far along a way from feet at a place the sea is, out to where the furthest knocks of a kind go: the first point with no ground or
/// ground under the water, half a unit apart
const KNOCK_LOOK_STEP: f32 = 0.5;

/// How far along a way from feet at a place a knock's sea is, out to so far: the first point with
/// no ground or ground under the water, a [`KNOCK_LOOK_STEP`] apart; None with none within that.
/// A walk that no wall stops
pub fn sea_along(
    grid: &crate::terrain::Grid,
    water: f32,
    q: [f32; 3],
    way: [f32; 2],
    most: f32,
) -> Option<f32> {
    let mut d = KNOCK_LOOK_STEP;
    while d <= most {
        let (x, z) = (q[0] + way[0] * d, q[2] + way[1] * d);
        if grid
            .ground(x, q[1], z)
            .is_none_or(|g| g < water + IN_THE_AIR)
        {
            return Some(d);
        }
        d += KNOCK_LOOK_STEP;
    }
    None
}
/// How near under feet over it a Salmonid comes
const UNDER_FEET: f32 = 0.8;
/// Within this of its reach it counts as there (for the steps' sums)
const REACHED: f32 = 0.01;
/// This near past its reach the steps of the mind stay fine
const CLOSE: f32 = 3.0;
/// What stands in its straight way has a Salmonid go round: this much of its speed gets on with it
const GOING_ROUND: f32 = 0.5;
/// One coming up what the feet stand on, as a row shows it (`danger::LESSER_LEAP`): how fast, and
/// from how far under it is up. A crowd merely standing at the foot does not come up in the mind:
/// its 5 s there were no warning of anything
const LEAP_SPEED: f32 = 0.18;
const LEAP_REACH: f32 = 2.2;
/// Frames up there before it comes on, with its windup its bite's 34
const LEAP_LANDS: f32 = 18.0;
const MAWS_REACH: f32 = 1.7;
const MAWS_SWALLOW: f32 = 2.5;
/// How far off a Maws come up the mind's way out of what lands takes the feet: its swallow and a
/// body's margin
const MAWS_OUT: f32 = 3.0;
/// How near home the feet keep while a Maws comes: within it a way round is no way off (the check's `@maws_home`)
const MAWS_HOME: f32 = 4.0;
/// What the feet further than that from home at the end of a plan's first stage cost it while a
/// Maws comes, HP a unit: it comes up where they are, and away from home its kill's eggs are
/// carries, its swallow where nothing else is done
const MAWS_AWAY: f32 = 100.0;
/// Frames from a Maws coming up to its kill by a bomb in its mouth, its eggs where it came up: the
/// bomb leaves to get there some 5 frames into its Attack, whose first 15 swallow
const MAWS_BOMB_KILLS: f32 = 10.0;
const MAWS_WINDUP: f32 = danger::MAWS_RISES;
/// The escape deadline is earlier than the HP update.
const MAWS_BITE: f32 = 10000.0;
/// Attack, age below one, and Fall's player branch.
const FLIPPER_BITE: f32 = 1800.0;
const LID_INNER: f32 = 3.0;
const LID_EDGE: f32 = 500.0;
/// A Maws' states coming up, in which it is a zone
const MAWS_UP: [u8; 2] = [5, 6];
/// An Eel's head after the feet: what it takes, and its bite's wind-up from its front coming within
/// its reach
const EEL_BITE: f32 = 500.0;
const EEL_BITE_WINDUP: f32 = 5.0;
/// A Flyfish's salvo before it shows: its launchers' frames into their state of firing, its states
/// of that and after it and how long they and the one before take, frames from a missile showing to
/// its place being fixed and from there to its landing, and what it takes where it lands
pub(crate) const SALVO_LEFT: [f32; 4] = [200.0, 240.0, 280.0, 320.0];
pub(crate) const SALVO_RIGHT: [f32; 4] = [180.0, 220.0, 260.0, 300.0];
const FLYFISH_SHOT: u8 = 5;
pub(crate) const FLYFISH_AFTER: u8 = 6;
pub(crate) const FLYFISH_AFTER_FRAMES: f32 = 129.0;
/// Frames between two shots of its salvo
pub(crate) const FLYFISH_MOVES_FRAMES: f32 = 180.0;
const MISSILE_FIXED_AFTER: f32 = 95.0;
const MISSILE_FIXED_LEAST: f32 = 6.0;
const MISSILE_LANDS_AFTER: f32 = 73.0;
/// A launcher a bomb is thrown at is the one within this of the bomb's aim (as `tactics`)
const LAUNCHER_SAME: f32 = 2.0;
/// A map's way that ends this near the feet, flat and in height, is there already
const OVER_THERE: f32 = 1.0;
const OVER_THERE_HIGH: f32 = 0.5;
/// How far round a landing the ground goes to the enemy
const MISSILE_INKS: f32 = 3.0;

const STEEL_THROWS_AT: f32 = 164.0;
const STEEL_WALK_FRAMES: f32 = 181.0;
const STEEL_HIGH: f32 = 7.0;
const STEEL_NEAR_THROW: f32 = 10.0;
const BOMB_AIM_HELD: f32 = 90.0;
const BOMB_RANGE_NEAR: f32 = 6.6;
const BOMB_RANGE_FAR: f32 = 16.2;
const BOMB_LEAVES_HIGH: f32 = 8.0;

/// The gun in the mind: frames a shot, and frames onto a target before it: these, and a frame more
/// for this many degrees it is off, up to the most, and more for a gun that is not firing yet. The
/// mind had 8 and no more, at any angle, and no turn from a kill to the next: it killed three
/// Smallfry and a Chum in 78 frames where the gun took 130, and the Chum bit at full HP
const ACQUIRE: f32 = 6.0;
const ACQUIRE_DEGREES: f32 = 3.0;
const ACQUIRE_MOST: f32 = 40.0;
const GUN_UP: f32 = 12.0;
/// The frames from a press of the trigger to its first shot: a press from a walk or a swim fires 10
/// frames on, where the mind's gun waited [`GUN_UP`] and a shot's frames, 18
const FIRST_SHOT: f32 = 10.0;
/// With the trigger and the aim given, the aim's ray is on a lesser within this, degrees, past the
/// angle its width takes ([`Brain::aimed_comer`]; `predictgate`'s cone, the same)
const AIMED_CONE: f32 = 10.0;

/// Whether a shot goes where a given aim is, its trigger given
fn given_gun() -> bool {
    given().is_some()
}

/// Whether a given trigger's shots fly where the camera sends them and meet what they meet
fn given_flight() -> bool {
    given().is_some()
}

/// The frames the gun waits from a press before a shot's own frames begin to count: [`GUN_UP`], or
/// what makes its first shot [`FIRST_SHOT`] on
fn gun_up() -> f32 {
    (FIRST_SHOT - gun::shot_frames()).max(0.0)
}

/// Elapsed updates toward the next shot. A planner worker can start from a
/// live burst without having driven the trigger itself. Idle cadence can
/// stay at 5/6, so require the emission flag as well as the shooter action.
fn initial_shots_due(recent: bool) -> f32 {
    if recent { 0.0 } else { -gun_up() }
}

/// The camera's turn onto a target far off ([`acquire`]): frames before it moves, the trigger's hold (`brain::HOLD_AIM`), frames a degree past it
const TURN_DEAD: f32 = 5.0;
const TURN_HELD: f32 = 30.0;
const TURN_PER_DEGREE: f32 = 0.06;
/// What a lesser takes to kill, on the whole, frames
pub(crate) const KILL_TAKES: f32 = 50.0;
/// What a change of the gun's target between a boss and a lesser costs a look that makes it, HP.
/// Nothing for a lesser about to bite, nor for a target that can no longer be hit
const GUN_SWITCH: f32 = EGG_VALUE;

/// How far past the gun's reach what comes counts as coming into it soon, for a move with the gun
/// on it from the start
const COMES_SOON: f32 = 5.0;

/// How near the plan's lanes a lesser is in the way of them
const LESSER_IN_THE_WAY: f32 = 4.0;

/// Whether what stands at a place is in the way of a stretch: near it, and on its level there, not
/// under a Fish Stick's top the stretch starts on
fn on_the_way(q: [f32; 3], a: [f32; 3], b: [f32; 3]) -> bool {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let len2 = (dx * dx + dz * dz).max(1e-4);
    let s = (((q[0] - a[0]) * dx + (q[2] - a[2]) * dz) / len2).clamp(0.0, 1.0);
    crate::schedule::off_segment(q, a, b) <= LESSER_IN_THE_WAY
        && (q[1] - (a[1] + (b[1] - a[1]) * s)).abs() <= BITE_HIGH
}

/// The first point past the one nearest them that is more than a unit off, so what is behind them
/// is not gone back to; none once they are within a unit of its end
pub(crate) fn path_next(points: &[[f32; 3]], q: [f32; 3]) -> Option<[f32; 3]> {
    let near = points
        .iter()
        .enumerate()
        .min_by(|a, b| flat(q, *a.1).total_cmp(&flat(q, *b.1)))?
        .0;
    points[near..]
        .iter()
        .find(|n| flat(q, **n) > 1.0)
        .or_else(|| points.last().filter(|end| floor_above(q, **end)))
        .copied()
}

/// Feet by a place and a floor over it, on the rim they are to drop from
pub(crate) fn floor_above(q: [f32; 3], to: [f32; 3]) -> bool {
    q[1] - to[1] > 2.0 * crate::nav::STEP && flat(q, to) > 0.1
}

/// The lessers the gun has killed in the mind: out of it, each worth what it costs while it lives
/// over the wave left (`lesser_worth`), sooner counting for more, by what it does for the plan:
/// while the plan waits, the gun free, every one; else only one in the way of what the plan does
/// next, and the rest a constraint whose bites count Where the boss the look's gun has killed
/// stands, when it has and the boss is of a kind: what it does ends with its kill in the mind as in
/// the game (an Eel at its driver, a Steelhead at its bomb, a Scrapper at its rear, a Stinger at
/// its pot)
fn killed_boss(look: &Look, st: &State, kind: u8) -> Option<[f32; 3]> {
    st.boss_dead?;
    let b = st.boss?;
    look.w
        .foes
        .iter()
        .find(|s| s.key() == b.key && s.raw.kind == kind)
        .map(|s| s.pos)
        .or_else(|| {
            // The target may have come out after the opening row.
            if b.key.0 < SPAWNED_EEL.0 || b.key.1 != 0 {
                return None;
            }
            st.comers
                .iter()
                .find(|c| c.record == b.key.0 && c.kind == kind)
                .map(|c| c.pos)
                .or_else(|| {
                    st.bosses_at
                        .iter()
                        .find(|a| a.key == b.key && a.kind == kind)
                        .map(|a| a.pos)
                })
        })
}

/// How much of a ring a share of it painted is done, as the game counts it: all of it at [`crate::tactics::RING_DONE`], rising to that over
/// [`crate::tactics::RING_SPREAD`] short of it for the rate's spread from ring to ring
fn ring_done_share(share: f32) -> f32 {
    ((share - crate::tactics::RING_DONE) / crate::tactics::RING_SPREAD + 1.0).clamp(0.0, 1.0)
}

/// The records of the lessers a run's spawner lets out, from this on: none of the game's pools has so many
const SPAWNED_RECORDS: u16 = 60_000;

/// A lesser come out of the game's spawner in a run ([`crate::spawner`]): at its point at rest,
/// facing the feet, its whole HP (Chum 1000, Cohock 4000, Smallfry 400), by the game's own bite
/// where the look has it ([`LesserBite`]), its way to be found by the stage's tables as it comes
fn fresh_lesser(kind: u8, record: u16, at: [f32; 3], q: [f32; 3]) -> Comer {
    let (windup, bite) = danger::bite_of(kind);
    let lb = LesserBite::of(kind);
    let hp = match kind {
        crate::world::KIND_COHOCK => 4000.0,
        crate::world::KIND_SMALLFRY => 400.0,
        _ => 1000.0,
    };
    Comer {
        track: track::Track::default(),
        track_from: [0.; 3],
        kind,
        record,
        pos: at,
        speed: lb.map_or(0.077, |b| b.walk),
        reach: lb.map_or(2.5, |b| b.ahead + b.radius + PLAYER_RADIUS),
        windup: lb.map_or(windup, |b| b.right.0.0),
        bite,
        lunge: BITE_LUNGE,
        hp,
        hp_at_first: hp,
        biting: None,
        ram_after: 0,
        life: lives::Chase::default(),
        rest: 0.0,
        rising: false,
        under: 0.0,
        under_wall: 0.0,
        roar: 0.0,
        charge: 0.0,
        leap: 0.0,
        at_foot: None,
        log: None,
        ramp: false,
        exact: lb.is_some(),
        attack: None,
        attack_left: false,
        attack_hit: false,
        dying: false,
        slow: None,
        fwd: toward(at, q),
        touching: false,
        omega: 0.0,
        vel: None,
        way: None,
        way_t: 0.0,
        corridor: None,
        asked: None,
        way_face: None,
        slope: 1.0,
        odds: None,
    }
}

/// An egg's A throw's blast: its reach and damage, and its centre over the thrower's feet
const THROW_BLAST_REACH: f32 = 2.0;
/// How far over a Flipper-Flopper's strike's ground the feet are out of its reach
const FLIPPER_STRIKE_UP: f32 = 5.0;
const THROW_BLAST_DAMAGE: f32 = 1000.0;
const THROW_BLAST_UP: f32 = 0.1;

/// The lessers an egg's throw's blast at the feet reaches, and what it takes from each: within
/// [`THROW_BLAST_REACH`] of their body, their capsule's radius off its point
fn throw_blast(look: &Look, st: &mut State) {
    let o = [st.q[0], st.q[1] + THROW_BLAST_UP, st.q[2]];
    for c in st
        .comers
        .iter_mut()
        .filter(|c| crate::world::is_lesser(c.kind) && c.hp > 0.0)
    {
        let body = LesserBite::of(c.kind).map_or(0.75, |b| b.body);
        let p = [c.pos[0], c.pos[1] + crate::tactics::BODY, c.pos[2]];
        if dist(o, p) - body <= THROW_BLAST_REACH {
            c.hp -= THROW_BLAST_DAMAGE;
        }
    }
    count_kills(look, st);
}

/// A shot given from outside the mind, flown a game's update a frame by its law
#[derive(Clone, Copy, Debug)]
pub struct GivenShot {
    /// Its flight as it is now
    pub flight: crate::shot::Flight,
    /// Its key in the rows, and the frame it was launched
    pub key: (u16, u16, i32),
}

/// What a given shot met along its last update ([`fly_given`]): a lesser by its record (with the damage it took), the Steel Eel's driver
/// as [`ON_BOSS`], or the stage or the Eel's head or body boxes (`None`, spent with no damage), at the shot's age
#[derive(Clone, Copy, Debug)]
pub struct GivenMet {
    pub key: (u16, u16, i32),
    pub record: Option<u16>,
    pub age: u32,
}

/// What a given shot's step meets first ([`fly_given`])
enum FirstMet {
    Lesser(usize),
    Driver,
    /// A boss whose body the run has, and which of its holders
    Part((u16, u16), usize),
    Spent,
}

/// Given shots each one update on ([`crate::shot::Flight::step`]): the first along its step of the
/// lessers' bullet receivers where they stand now ([`crate::shot::lesser_body`], at rest), the
/// Steel Eel's driver where the gun's boss is the Eel ([`Brain::boss_target`]), the Eel's head and
/// body boxes ([`crate::shot::eel_solids`]) and the stage ([`crate::shot::stage_meets`]) takes it:
/// a lesser its damage at the shot's age ([`crate::shot::damage_at`]; into its cases over the
/// spread where it has them, as [`Brain::odds_take`] puts the gun's), the driver the boss's (its
/// kill's frames as the gun's shots at it take them, [`Brain::boss_shot_lands`]), the Eel's boxes
/// and the stage none, the shot spent on them
fn fly_given(
    brain: &Brain,
    look: &Look,
    st: &mut State,
    shots: &mut Vec<GivenShot>,
) -> Vec<GivenMet> {
    let grid = brain.nav.as_ref().map(|n| &n.grid);
    let mut met = Vec::new();
    let bodies: Vec<(usize, crate::shot::Body)> = st
        .comers
        .iter()
        .enumerate()
        .filter(|(_, c)| c.hp > 0.0)
        .filter_map(|(k, c)| {
            // A Maws up and a Scrapper too, where the run has their lives ([`lives::told`] reads what they took)
            let body = if crate::world::is_lesser(c.kind) {
                crate::shot::lesser_body(c.kind, c.pos, c.fwd, [0.0; 3])
            } else {
                (c.hp.is_finite()).then(|| lives::body(c)).flatten()
            };
            Some((k, body?))
        })
        .collect();
    // The Steel Eel where the run has it: its head's and bodies' boxes, and its driver where it is the gun's boss and alive
    let eel_points = eel_body(look, st).filter(|p| p.len() >= 2);
    let solids = eel_points
        .as_ref()
        .map_or_else(Vec::new, |p| crate::shot::eel_solids(p));
    let driver = st
        .boss
        .filter(|b| {
            st.boss_dead.is_none()
                && look
                    .w
                    .foes
                    .iter()
                    .any(|s| s.key() == b.key && s.raw.kind == crate::world::KIND_EEL)
        })
        .map(|b| Brain::boss_target(look, &b, st.q, st.t as f32, eel_points.as_deref()).1)
        // And the driver of one that came out in the run, where its body has it now
        .or_else(|| {
            let b = st
                .boss
                .filter(|b| b.key == SPAWNED_EEL && st.boss_dead.is_none())?;
            let at = eel_pose(st.eel_new.as_ref()?, st)?.0.driver?;
            Some(crate::shot::Body {
                a: at,
                b: at,
                r: b.receiver,
                v: [0.0; 3],
            })
        });
    let comers = st.comers.len();
    shots.retain_mut(|s| {
        let p = s.flight.at;
        let age = s.flight.age;
        s.flight.step();
        let q = s.flight.at;
        let mut first: Option<(f32, FirstMet)> = bodies
            .iter()
            // A boss's death at an earlier shot of the frame takes it out of the comers: the rest are met again from the next frame on
            .filter(|(k, _)| st.comers.len() == comers && st.comers[*k].hp > 0.0)
            .filter_map(|(k, b)| crate::shot::meets_now(p, q, b).map(|t| (t, FirstMet::Lesser(*k))))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let mut take = |t: Option<f32>, what: FirstMet| {
            if let Some(t) = t
                && first.as_ref().is_none_or(|f| t < f.0)
            {
                first = Some((t, what));
            }
        };
        take(
            driver
                .as_ref()
                .and_then(|d| crate::shot::meets_now(p, q, d)),
            FirstMet::Driver,
        );
        if let Some((at, key, slot)) = parts::step_meets(look, st, p, q) {
            take(Some(at), FirstMet::Part(key, slot));
        }
        take(
            solids
                .iter()
                .filter_map(|x| crate::shot::meets_solid(p, q, x))
                .min_by(f32::total_cmp),
            FirstMet::Spent,
        );
        take(
            grid.and_then(|g| crate::shot::stage_meets(g, p, q)),
            FirstMet::Spent,
        );
        // Its damage by its age as the step that meets begins, as the mind's own shots
        // ([`crate::shot::body_odds`])
        let damage = crate::shot::damage_at(age);
        match first.map(|f| f.1) {
            Some(FirstMet::Lesser(k)) => {
                let c = &mut st.comers[k];
                if let Some(odds) = c.odds.as_mut() {
                    odds.shot(&[(
                        crate::shot::Hit {
                            damage: damage as i16,
                            age: age.min(255) as u8,
                        },
                        1.0,
                    )]);
                    c.hp = if odds.dead() >= crate::fishlaw::KILL_AT {
                        -1.0
                    } else {
                        odds.left_mean()
                    };
                } else {
                    c.hp -= damage;
                }
                met.push(GivenMet {
                    key: s.key,
                    record: Some(c.record),
                    age,
                });
                false
            }
            Some(FirstMet::Driver) => {
                // The boss's as the gun's shots at it are taken: over its cases where the spread's
                // law has them, else its frames of fire by the damage, and its kill landed
                let d = if let Some(b) = st.boss
                    && let Some(parts) = st.parts.iter_mut().find(|p| p.key == b.key)
                {
                    let loss = (damage as i32).min(parts.hp[0]);
                    parts.hp[0] -= loss;
                    loss as f32
                } else if !crate::shot::drawn() {
                    let shot = crate::shot::BodyOdds {
                        outcomes: vec![(
                            crate::shot::Hit {
                                damage: damage as i16,
                                age: age.min(255) as u8,
                            },
                            1.0,
                        )],
                        age: age as f32,
                    };
                    brain.odds_take(st, ON_BOSS, &shot)
                } else {
                    damage
                };
                st.boss_left -= gun::shot_frames() * d / gun::shot_damage();
                brain.boss_shot_lands(look, st);
                met.push(GivenMet {
                    key: s.key,
                    record: Some(ON_BOSS),
                    age,
                });
                false
            }
            Some(FirstMet::Part(key, slot)) => {
                parts::given_hit(st, key, slot, damage);
                let was = st.boss.map(|b| b.key);
                st.take_up(Some(key));
                brain.boss_shots_land(look, st);
                st.take_up(was);
                met.push(GivenMet {
                    key: s.key,
                    record: Some(ON_BOSS),
                    age,
                });
                false
            }
            Some(FirstMet::Spent) => {
                met.push(GivenMet {
                    key: s.key,
                    record: None,
                    age,
                });
                false
            }
            None => s.flight.age < crate::shot::MOST_AGES,
        }
    });
    count_kills(look, st);
    met
}

/// A Steelhead's death's blast: its reach, its damage to Salmonids, and its centre over the
/// Steelhead
const DEATH_BLAST_REACH: f32 = 9.0;
const DEATH_BLAST_DAMAGE: f32 = 5000.0;
const DEATH_BLAST_UP: f32 = 0.05;

/// The lessers a Steelhead's death's blast at `at` reaches, by their body's point
fn death_blast(look: &Look, st: &mut State, at: [f32; 3]) {
    let o = [at[0], at[1] + DEATH_BLAST_UP, at[2]];
    for c in st
        .comers
        .iter_mut()
        .filter(|c| crate::world::is_lesser(c.kind) && c.hp > 0.0)
    {
        let p = [c.pos[0], c.pos[1] + crate::tactics::BODY, c.pos[2]];
        if dist(o, p) <= DEATH_BLAST_REACH {
            c.hp -= DEATH_BLAST_DAMAGE;
        }
    }
    count_kills(look, st);
}

// The blast follows the Steelhead's loss of HP, then the nearby lessers' HP falls.
fn death_blasts_due(look: &Look, st: &mut State) {
    while let Some(i) = st.blasts.iter().position(|b| b.0 <= st.t) {
        let (_, at) = st.blasts.swap_remove(i);
        death_blast(look, st, at);
    }
}

/// What a Slammin' Lid crushes as it comes down, each of them once a descent.
fn lid_crush(
    brain: &Brain,
    look: &Look,
    st: &mut State,
    key: (u16, u16),
    sweep: crate::bosslaw::Sweep,
) {
    if sweep.first {
        st.receivers.begin(key);
    }
    {
        let mut killed = false;
        for c in st
            .comers
            .iter_mut()
            .filter(|c| crate::world::is_lesser(c.kind) && c.hp > 0.)
        {
            let mut root = c.pos;
            root[1] += match c.kind {
                crate::world::KIND_COHOCK => 2.287,
                crate::world::KIND_SMALLFRY => 0.3,
                _ => 0.585,
            };
            if let Some(body) = crate::shot::lesser_body(c.kind, root, c.fwd, [0.; 3])
                && sweep.meets(body.b, body.r)
                && st.receivers.admit(key, (c.record, 0), 0)
            {
                c.hp -= sweep.damage() as f32;
                killed |= c.hp <= 0.;
                if c.hp > 0. && c.odds.is_some() {
                    c.odds = Some(crate::shot::HpOdds::sure(c.hp));
                }
            }
        }
        if killed {
            count_kills(look, st);
        }
        st.lid_bosses(brain, look, key, sweep);
    }
    // Down, it no longer hurts. A hit by its rim is the one hit of this descent, wherever the feet
    // go then.
    let (r, _, top) = danger::PLAYER_BODIES[1];
    if !sweep.crash
        && sweep.meets([st.q[0], st.q[1] + top, st.q[2]], r)
        && st.receivers.admit(key, (u16::MAX, u16::MAX), 0)
    {
        let off = flat(sweep.at, st.q);
        let takes = lid_damage(off);
        st.lands_beside(off, |d| {
            if d <= danger::LID_FALL_RADIUS {
                lid_damage(d)
            } else {
                0.
            }
        });
        st.hp -= takes;
        st.lost += takes;
        st.cost += takes * later(st.t);
        st.zone_hit(takes);
        st.foresight.hit(st.t, takes, FROM_ZONE, zone_id("lid"));
    }
}

fn lid_damage(off: f32) -> f32 {
    if off <= LID_INNER { 4000. } else { LID_EDGE }
}

/// Whether feet at height `y` are in the sea: under the water's surface, over no ground above it
/// (`under`, the ground under the feet as [`Brain::ground_under`] has it: none, or under the
/// surface but for the look's air)
fn under_the_sea(y: f32, under: Option<f32>, water: f32) -> bool {
    y < water && under.is_none_or(|g| g < water + IN_THE_AIR)
}

fn count_kills(look: &Look, st: &mut State) {
    lives::told(st);
    let w = look.w;
    let fade = (-(st.t as f32) / PLAN_FADES).exp();
    for c in st.comers.iter().filter(|c| c.hp <= 0.0 && !c.dying) {
        // The game's spawner counts it through its death
        if let Some(sp) = st.spawner.as_mut() {
            sp.killed(c.kind);
        }
        st.foresight.kill(st.t, c.record);
        if crate::world::is_lesser(c.kind) && (look.play) {
            st.lessers_died.push((st.t, c.record));
        }
        let left = (w.timer as f32 - st.t as f32).max(0.0);
        // In the way by where it is now, not by where the look has it come to the feet and die
        let now = w
            .foes
            .iter()
            .find(|s| s.key().0 == c.record)
            .map_or(c.pos, |s| s.pos);
        let in_the_way = look
            .lesser_lanes
            .as_ref()
            .is_none_or(|lanes| lanes.iter().any(|(a, b)| on_the_way(now, *a, *b)));
        if in_the_way {
            st.killed += EGG_VALUE * crate::schedule::lesser_worth(c.kind, w.tide, left) * fade;
        }
    }
    // One killed with its attack under way and not yet bitten takes its frame's update yet, counted
    // dead already
    for c in st.comers.iter_mut().filter(|c| c.hp <= 0.0 && !c.dying) {
        c.dying = c.exact && c.attack.is_some() && !c.attack_hit && crate::world::is_lesser(c.kind);
    }
    st.comers.retain(|c| c.hp > 0.0 || c.dying);
}

/// Whether what comes is met by the gun on the way somewhere: in reach, and at the feet within two of its kills' time
pub(crate) fn met_on_the_way(
    pos: [f32; 3],
    kind: u8,
    reach: f32,
    speed: f32,
    feet: [f32; 3],
) -> bool {
    flat(pos, feet) <= gun_reach_to(feet, pos, kind)
        && flat(pos, feet) - reach <= speed * KILL_TAKES * 2.0
}

/// Whether something comes to bite the feet within the drive's throat ([`crate::tactics::THROAT_FRAMES`]), a lesser but a Cohock, as the drive
/// classes a shot `GunClass::Throat` (`Brain::part_gun`): what a strip's paint stops for ([`MoveGun::Strip`])
fn throat_now(st: &State) -> bool {
    st.comers.iter().any(|c| throat(c, st.q))
}

/// [`throat_now`] of one
fn throat(c: &Comer, feet: [f32; 3]) -> bool {
    crate::world::is_lesser(c.kind)
        && c.kind != crate::world::KIND_COHOCK
        && bites_before(c, feet, crate::tactics::THROAT_FRAMES)
}

/// Whether what comes bites feet standing at a place within so many frames: at them by its speed, on their level, or biting already
fn bites_before(c: &Comer, feet: [f32; 3], frames: f32) -> bool {
    c.hp.is_finite()
        && c.hp > 0.0
        && (c.biting.is_some()
            || ((c.pos[1] - feet[1]).abs() <= BITE_HIGH
                && flat(c.pos, feet) - c.reach <= c.speed * frames.max(0.0)))
}

/// Frames for the aim to turn from one point to another, seen from feet at a place, by the larger of the way and the pitch ([`acquire`])
fn turn_between(feet: [f32; 3], from: [f32; 3], to: [f32; 3]) -> f32 {
    let (a, b) = (toward(feet, from), toward(feet, to));
    let way = (a[0] * b[1] - a[1] * b[0])
        .atan2(a[0] * b[0] + a[1] * b[1])
        .abs()
        .to_degrees();
    let pitch = |q: [f32; 3]| gun::solve(feet, toward(feet, q), q).pitch.clamp(-1.0, 1.0);
    let up = (pitch([from[0], from[1] + crate::tactics::BODY, from[2]]) - pitch(to)).abs()
        * gun::ELEVATION_PER_PITCH;
    acquire(way.max(up))
}

/// How many places along the rest of the feet's way are looked at for what comes meeting them there
const WAY_SAMPLES: usize = 4;

/// Whether what comes gets onto the feet's way before they have gone past: at some place of what is
/// left of it, from where they are to where they go in so many frames at the pace they go on at
/// when the gun is silent, it is there first, by its speed after its rest
fn meets_the_way(c: &Comer, q: [f32; 3], to: [f32; 3], frames: f32, stay: f32) -> bool {
    let speed = c.speed.max(1e-3);
    (0..=WAY_SAMPLES).any(|k| {
        let s = k as f32 / WAY_SAMPLES as f32;
        let at = [
            q[0] + (to[0] - q[0]) * s,
            q[1] + (to[1] - q[1]) * s,
            q[2] + (to[2] - q[2]) * s,
        ];
        let there = frames.max(0.0) * s + if k == WAY_SAMPLES { stay } else { 0.0 };
        c.rest + (flat(c.pos, at) - c.reach).max(0.0) / speed <= there
    })
}

/// What a swum way meets, a lesser biting the feet already or standing on the straight way ahead
/// from them to its end ([`crate::swimway::stands_on_the_way`])
fn stands_on(c: &Comer, q: [f32; 3], to: [f32; 3]) -> bool {
    c.biting.is_some() || crate::swimway::stands_on_the_way(c.pos, c.reach, q, to, BITE_HIGH)
}

/// What the feet stay for at the end of a move's way: a boss's shots left
fn stays_for(st: &State, mv: &Move) -> f32 {
    match mv.gun {
        MoveGun::Boss(_) => st.boss_left.max(0.0),
        _ => 0.0,
    }
}

/// How far along the ground the gun from feet here gets to a Salmonid of a kind standing at a
/// place: to its body by the shot's flight, and its width
pub(crate) fn gun_reach_to(feet: [f32; 3], pos: [f32; 3], kind: u8) -> f32 {
    gun::reach_over(pos[1] + crate::tactics::BODY - (feet[1] + gun::MUZZLE_UP))
        + crate::tactics::width_of(kind)
}

/// Whether the gun from feet here gets to a Salmonid of a kind standing at a place
pub fn in_gun_reach(feet: [f32; 3], pos: [f32; 3], kind: u8) -> bool {
    flat(pos, feet) <= gun_reach_to(feet, pos, kind)
}
/// And what a gun that has not fired takes onto a task's target, on the whole
const GUN_TO_TASK: f32 = GUN_UP + ACQUIRE + 15.0;
/// The boss, as what the gun is on
pub(crate) const ON_BOSS: u16 = u16::MAX;
/// How long a lesser stands under feet on a Fish Stick's top before it comes up, from how far
/// under, and how far off flat
pub(crate) const RISE_WAIT: f32 = 286.0;
const RISE_UNDER: f32 = 7.0;
const RISE_FROM: f32 = PILLAR_TOP + 1.5;
pub(crate) const RISE_NEAR: f32 = 8.0;
/// What stands under feet up a Fish Stick comes up by its own jump's charge: the charge as the row
/// has it, one more a frame while it stands at the post's foot under the feet within [`LEAP_FROM`]
/// of its axis. A Chum can hit on its way up: the top is left before [`LEAP_HITS`]
pub(crate) const CHARGE_FULL: f32 = 240.0;
const LEAP_FROM: f32 = 2.6;
const LEAP_FLIGHT: f32 = 65.0;
const LEAP_RIM: f32 = 2.0;
const LEAP_HITS: f32 = 50.0;

/// Whether a lesser charges its jump at the post whose axis is given, with the feet at `q`: at the
/// post's foot within [`LEAP_FROM`] of its axis, the feet over it
fn charges_at(c: &Comer, q: [f32; 3], axis: [f32; 3]) -> bool {
    c.hp > 0.0
        && crate::world::is_lesser(c.kind)
        && (c.pos[1] - axis[1]).abs() <= 1.0
        && flat(c.pos, axis) <= LEAP_FROM
        && q[1] - c.pos[1] > 1.0
}

/// The frames before a lesser can hurt feet up on the post whose axis is given: its jump's
/// [`LEAP_HITS`] from when it leaves, by its charge where it charges at the post; none for one that
/// does not
fn leap_hits_in(c: &Comer, q: [f32; 3], axis: [f32; 3]) -> Option<f32> {
    if c.rising {
        Some((LEAP_HITS - c.leap).max(0.0))
    } else if charges_at(c, q, axis) {
        Some((CHARGE_FULL - c.charge).max(0.0) + LEAP_HITS)
    } else {
        None
    }
}

/// One step of `dt` frames of a lesser's charge at the post: whether it leaves on its jump in it
fn charge_step(c: &mut Comer, q: [f32; 3], axis: [f32; 3], dt: f32) -> bool {
    if charges_at(c, q, axis) {
        c.charge += dt;
        if c.charge >= CHARGE_FULL {
            c.charge = 0.0;
            c.rising = true;
            c.leap = 0.0;
            return true;
        }
    } else {
        c.charge = (c.charge - dt).max(0.0);
    }
    false
}
/// Frames a job's plan takes to an egg, for what a frame of it is worth
const FRAMES_AN_EGG: f32 = 600.0;
/// The place a plan ends at: what a unit from the basket costs, about a fifth of a unit's frames to
/// an egg at 600 frames an egg, the next thing not always being home
const PLACE_FAR: f32 = 1.0;
/// A grate to end at: for being one, for the tank it cannot fill, and for each walker near, which
/// has the feet at a walk
const PLACE_GRATE: f32 = 150.0;
const PLACE_GRATE_INK: f32 = 300.0;
const PLACE_GRATE_AFTER: f32 = 100.0;
const PLACE_GRATE_NEAR: f32 = 12.0;
/// How near where the plan's own tactic took the feet counts as there still
const PLAN_SPOT_NEAR: f32 = 2.0;
/// How near a place of those looked at counts as there
const PLACE_ARRIVE: f32 = 1.0;
/// The points near the feet: how many are weighed in full of those the first score ranks best, how far apart they are, and that score's
/// terms: HP a frame of the way, our ink under them
const POINTS_TRIED: usize = 12;
const POINTS_APART: f32 = 3.0;
const POINT_FRAME: f32 = 1.0;
const POINT_OURS: f32 = 50.0;
/// How much later than a window's kill can start and still make it, frames
const WINDOW_SPARE: f32 = 30.0;
/// How far from where it throws from the feet still throw a bomb, and frames from its release to
/// its kill
const BOMB_STAND: f32 = 1.0;
/// How far under or over a launcher the feet may be for a throw from anywhere in its reach
const BOMB_LEVELS: f32 = 4.0;
/// A throw due this many frames past the first stage's end is still seen through to its release in
/// the first move: a later one, the tank's wait, leaves the later stages to move the feet
/// meanwhile, and the throw goes from wherever they are in reach once the tank is back
const BOMB_HELD_PAST: f32 = 30.0;
pub(crate) const BOMB_FLIES: f32 = 112.0;
/// A bomb's share of the tank
pub(crate) const BOMB_INK: f32 = 0.72;
/// Frames after a bomb's throw before the tank fills again, from its paid launch, the tank's fall
/// in one row
pub(crate) const BOMB_INK_LOCK: f32 = 60.0;
/// Frames of R held before a bomb leaves, its aim on: a second one thrown from where the first went (`tactics::BOMB_HOLD`)
const BOMB_HOLD: f32 = 6.0;
/// A frame of a squid on our ink, in the tank
pub(crate) const TANK_FILLS: f32 = 1.0 / 180.0;
/// A frame of a kid's, in the tank, wherever it stands, the enemy's ink too
pub(crate) const KID_FILLS: f32 = 1.0 / 600.0;
/// Frames after the gun's last shot before the tank fills again, a squid's or a kid's
pub(crate) const TANK_LOCK: f32 = 20.0;

/// An egg banked, in the HP it is worth losing for: a bite and a bit
const EGG_VALUE: f32 = 450.0;
/// An egg on the back at the end of a look, and the nearest on the ground, count for this much of
/// an egg, all of it at the basket or on the feet and none from this far off
const HELD_WORTH: f32 = 0.5;
/// Of a follower's eggs, what bringing it to the basket is worth, as an egg got nearer home
const HOME_EGG_SHARE: f32 = 0.25;
/// What a boss leaves (the game's: 3 golden eggs), and a carry's speed home, units a frame: what is
/// still banked of it by the wave's end, one egg a trip there and back
const BOSS_EGGS: f32 = 3.0;
pub(crate) const CARRY: f32 = 0.13;
const LYING_WORTH: f32 = 0.2;
const WORTH_OFF: f32 = 40.0;
/// What an egg comes to the feet from, a throw from how far, its ink and the frames of its aim
const PICKUP: f32 = 1.4;

/// A pickup starts the return immediately. The ordinary local pickup flight takes 30 frames before
/// A can bank or throw.
const PICKUP_FLIGHT: i32 = 30;

/// Frame in this forecast when the game should first credit the incoming egg.
/// A fresh observation of an unfinished flight always wins over its estimate.
fn pickup_remaining(w: &World) -> i32 {
    if !w.taking {
        return 0;
    }
    let elapsed = w.taking_since.map_or(0, |f| w.f.saturating_sub(f));
    PICKUP_FLIGHT - elapsed.min((PICKUP_FLIGHT - 1) as u64) as i32
}

/// Earliest A-down frame at or after entering deposit range, relative to the look.
fn deposit_press(start: u64, entry: f32) -> i32 {
    let at = entry.ceil() as i32;
    let period = 2 * crate::hands::A_PRESS;
    let phase = (start + at as u64) % period;
    if phase < crate::hands::A_PRESS {
        at
    } else {
        at + (period - phase) as i32
    }
}

/// How near the running path's goal a proposal's place is for its look to go by that path
const SAME_GOAL: f32 = 1.5;
/// How near the ground under them the feet are for a bank in the mind
const BANK_ON_GROUND: f32 = 0.5;
const PICKUP_HIGH: f32 = 1.2;
const EGG_GOT: f32 = 1.0;
const THROW_FROM: f32 = 10.0;
const THROW_TILL: f32 = 25.0;
const THROW_INK: f32 = 0.7;
const THROW_FRAMES: i32 = 24;
/// A step of a carry this fast is a throw on the move: the drive's jump throw's least speed along (`tactics::JUMP_THROW_SPEED`)
const THROW_GOING: f32 = 0.07;
/// What a death costs a frame: the eggs the rest of the wave would bank, eggs a second alive
const JOB_EGG_RATE: f32 = 0.0377;
/// What a death costs with so many frames of the job left, the wave's own of them so many, and a
/// plan worth so many eggs. The plan prices a frame of delay by what the frame takes from it, and a
/// death takes all of it
fn death_price(left: f32, wave_left: f32, plan_eggs: f32) -> f32 {
    let looked = wave_left.min(crate::schedule::LOOKS).clamp(0.0, left);
    let by_plan = plan_eggs.max(0.0) + JOB_EGG_RATE * (left - looked) / 60.0;
    let floor = if left <= wave_left { JOB_FRAMES } else { left };
    EGG_VALUE * by_plan.max(JOB_EGG_RATE * floor / 60.0)
}

/// A touch of an Eel's body takes HP only this many frames after the last that did
const EEL_SENDER_FRAMES: i32 = 6;
/// What a touch's knock moves the feet the frame after, the head's and the body's, and what of it
/// is left each frame after, and below what it is gone
const EEL_HEAD_KNOCK: f32 = 0.3;
const EEL_BODY_KNOCK: f32 = 0.2;
pub(crate) const EEL_KNOCK_DECAY: f32 = 0.95;
const EEL_KNOCK_LEAST: f32 = 0.01;
/// How long a knock keeps the feet from steering, seconds: an Eel's and another's
const EEL_KNOCK_HOLD: f32 = 1.0;
const LESSER_KNOCK_HOLD: f32 = 0.5;

/// A lesser's bite's knock by the game's law
pub(crate) fn law_knock(kind: u8) -> Option<f32> {
    match kind {
        crate::world::KIND_CHUM => Some(0.22),
        crate::world::KIND_SMALLFRY => Some(0.14),
        crate::world::KIND_COHOCK => Some(0.40),
        _ => None,
    }
}

/// How far past a knock's whole way the sea is looked for before the law's run of it
/// ([`Brain::law_drowns`]), and the most frames that run goes
const LAW_SEA_SPARE: f32 = 2.0;
const LAW_FRAMES_MOST: u32 = 120;

/// A bite's knock by the game's law, its pace a frame and its hold, seconds: an Eel's head's ([`EEL_HEAD_KNOCK`], [`EEL_KNOCK_HOLD`]) and a
/// lesser's ([`law_knock`], [`LAW_KNOCK_HOLD`]); none for another kind
pub fn bite_knock(kind: u8) -> Option<(f32, f32)> {
    if kind == crate::world::KIND_EEL {
        return Some((EEL_HEAD_KNOCK, EEL_KNOCK_HOLD));
    }
    law_knock(kind).map(|p| (p, LAW_KNOCK_HOLD))
}

/// How long a lesser's bite's knock keeps the feet from steering, seconds
const LAW_KNOCK_HOLD: f32 = 1.0;

/// A run's shots painting ahead, as the drive's way paint fires them and its memory marks what they
/// paint ([`crate::sequences::Gun::PaintAhead`]; `Brain::mark_shot`): each at the gun's rate, low
/// along the way to [`crate::brain::WADE_AHEAD`] (3.5) ahead, its strip ours from a unit ahead of
/// the feet to the landing and the run of its paint past it (`THUNDER_RUNS`, 3, a kid's), so wide
/// either side (the memory's three cells across), down a flight's frames after the shot
const PAINT_AHEAD_FROM: f32 = 1.0;

/// The tap at the feet in the look's own steps ([`Brain::feet_tap_step`]): its blot under the feet
/// this many frames after it began, the blot's strip from so far behind the feet to so far ahead
/// along its way, and the frames the gun takes back to its target after it
const FEET_FREE: i32 = 24;
const FEET_PATCH_BACK: f32 = 1.0;
const FEET_PATCH_AHEAD: f32 = 1.5;
const FEET_AIM_BACK: i32 = 12;
/// A knock's pace under which a dive's shot is aimed at the feet, units a frame
const DIVE_UNDER: f32 = 0.03;
const PAINT_AHEAD_RUNS: f32 = 3.0;
const PAINT_AHEAD_HALF: f32 = 0.75;
const PAINTED_KEPT: usize = 24;

/// The knock's loss of control: of the steering's correction toward what the stick asks, `delta`
/// (asked less had, a frame), the share of its cap that goes, with `knock` the last knock a frame
/// and `ctl` its hold, both falling every frame: none where
/// `delta` runs against the knock by `|delta|^2 / ctl` or more, all where it does not run against
/// it, by how much between; all where `delta` or the hold is next to nothing (`0.001`, `0.01`)
pub(crate) fn knock_weight(delta: [f32; 2], knock: [f32; 2], ctl: f32) -> f32 {
    let n = delta[0].hyp(delta[1]);
    if n <= 0.001 || ctl <= 0.01 {
        return 1.0;
    }
    let lo = -(n * n) / ctl;
    let q = delta[0] * knock[0] + delta[1] * knock[1];
    if q <= lo {
        0.0
    } else if q >= 0.0 {
        1.0
    } else {
        (q - lo) / -lo
    }
}

/// What a frame lived counts in a look that dies, judged: later is better among looks
/// that die, and none of them is worth a look that lives
const JUDGE_LIVED: f32 = 1.0;

/// Judged, the proposal the fallback would take: its key ([`fallback_key`]), its place in the proposals, its outcome and move
type Fallen = ((i32, u32), usize, Outcome, Move);

/// Judged, where no move lives, what goes: strictly by the frame its feet die at, the latest first,
/// and then by the eggs it banked, with nothing of the sums in a tie, which goes to the move
/// weighed first Judged, how far into a look a death it foresees counts, whatever the age its
/// places are trusted to ([`trusted_until`]): as far as a foreseen death comes true more often than
/// not
///
/// With the contacts past the trusted age the model's own, measured again open loop
const TRUST_DEATH_TO: f32 = 90.0;

fn fallback_key(o: &Outcome) -> (i32, u32) {
    (o.dies_at.unwrap_or(i32::MAX), o.banked)
}

std::thread_local! {
    /// This thread's looks have no envelope
    static ENVELOPE_HELD: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// This thread's looks go without the envelope ([`envelope`])
pub fn set_envelope_held(held: bool) {
    ENVELOPE_HELD.with(|h| h.set(held));
}

/// The ages the envelope's errors are measured at, frames from a look's start
const ENVELOPE_AT: [f32; 8] = [15.0, 30.0, 60.0, 120.0, 240.0, 480.0, 720.0, 930.0];
/// An age with no place near is the age before's, and a row never falls with age. Between ages in
/// line, from 0 at age 0, and the last past the last. The places near the feet at 120 frames: Chum
/// n 1,120, Smallfry 311, Cohock 70, the head 528, the body's points 759
const ENVELOPE_CHUM: [f32; 8] = [1.10, 1.60, 2.36, 5.27, 8.83, 14.80, 18.99, 19.25];
const ENVELOPE_SMALLFRY: [f32; 8] = [1.08, 1.27, 2.19, 6.12, 6.42, 14.13, 15.26, 16.45];
const ENVELOPE_COHOCK: [f32; 8] = [0.67, 1.14, 1.72, 2.91, 6.46, 10.25, 18.31, 21.63];
const ENVELOPE_EEL_HEAD: [f32; 8] = [1.38, 2.05, 3.38, 6.38, 7.89, 22.94, 22.94, 22.94];
const ENVELOPE_EEL_BODY: [f32; 8] = [0.59, 0.74, 1.48, 4.81, 8.10, 21.90, 29.69, 31.40];

/// The frames without a hurt before HP comes back, and how much a frame: for a squid in our ink, and else
const HEAL_WAIT: f32 = 60.0;
const HEAL_SQUID: f32 = 1000.0 / 60.0;
const HEAL_KID: f32 = 125.0 / 60.0;

/// The reach from a Salmonid's place within which its bite or touch is decided: a lesser's sphere
/// ahead of it with the player's body ([`LesserBite`]
fn bite_reach(kind: u8) -> f32 {
    match kind {
        crate::world::KIND_EEL => danger::EEL_HEAD_AHEAD.hyp(1.0) + PLAYER_RADIUS,
        EEL_BODY_HIT => 2.0f32.hyp(0.5) + PLAYER_RADIUS,
        k => LesserBite::of(k).map_or(0.0, |b| b.ahead + b.radius + PLAYER_RADIUS),
    }
}

/// Judged, the age in a look past which its contacts with a kind cannot be trusted. The Eel's head
/// at 38 frames, a Smallfry at 46, a Chum at 50, a Cohock at 147
fn trusted_until(kind: u8) -> f32 {
    let reach = bite_reach(kind);
    let mut before = (0.0f32, 0.0f32);
    for a in ENVELOPE_AT {
        let e = envelope(kind, a);
        if e > reach {
            let k = ((reach - before.1) / (e - before.1).max(1e-6)).clamp(0.0, 1.0);
            return before.0 + (a - before.0) * k;
        }
        before = (a, e);
    }
    f32::INFINITY
}

/// How much more than its gap a survival contact of a kind may be at a look's frame `age` and still
/// land, judged
fn envelope(kind: u8, age: f32) -> f32 {
    if ENVELOPE_HELD.with(|h| h.get()) {
        return 0.0;
    }
    let row = match kind {
        crate::world::KIND_CHUM => &ENVELOPE_CHUM,
        crate::world::KIND_SMALLFRY => &ENVELOPE_SMALLFRY,
        crate::world::KIND_COHOCK => &ENVELOPE_COHOCK,
        crate::world::KIND_EEL => &ENVELOPE_EEL_HEAD,
        EEL_BODY_HIT => &ENVELOPE_EEL_BODY,
        _ => return 0.0,
    };
    let mut before = (0.0, 0.0);
    for (a, e) in ENVELOPE_AT.iter().zip(row) {
        if age <= *a {
            let k = ((age - before.0) / (a - before.0)).clamp(0.0, 1.0);
            return before.1 + (e - before.1) * k;
        }
        before = (*a, *e);
    }
    before.1
}

/// A squid's speed over ink it has just painted, its camera round to the way ([`run_camera`]), units a frame
const PAINT_SWIM: f32 = 0.150;

fn run_camera(st: &mut State, d: [f32; 2], dt: f32) -> f32 {
    let (ahead, cone) = (
        crate::brain::THUNDER_RUN_AHEAD,
        crate::brain::thunder_cone(),
    );
    camera_ahead(st, d, ahead, cone, dt)
}

/// The camera turned to a point so far ahead by its law over a step: the share of its frames within the cone of it
fn camera_ahead(st: &mut State, d: [f32; 2], ahead: f32, cone: f32, dt: f32) -> f32 {
    let frames = dt.max(1.0) as u32;
    let q = st.q;
    let tap = [q[0] + d[0] * ahead, q[1], q[2] + d[1] * ahead];
    let wanted = gun::solve(q, d, tap).pitch.clamp(-1.0, 1.0);
    let mut on = 0;
    for _ in 0..frames {
        let b = st.aim_ahead.bearing_to(d);
        if b.abs() <= cone {
            on += 1;
        }
        st.aim_ahead.frame(b, crate::control::YAW_CAP, wanted);
    }
    let a = st.aim_ahead.aim();
    st.aim = [a[0], a[2]];
    st.pitch = st.aim_ahead.aim_pitch();
    st.aim_t = st.t as f32;
    on as f32 / frames as f32
}

/// Which of the feet's paces a step of the look went at, as the feet gate sorts them
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pace {
    /// A squid on our ink, [`SWIM`]
    Swim,
    /// On the enemy's ink, [`enemy_wade`]
    Wade,
    /// Firing, or a walk on from a shot, [`WALK_FIRING`]
    Firing,
    /// The run's chain over bare ground, [`PAINT_SWIM`]
    PaintSwim,
    /// A walk, [`WALK`]
    Walk,
    /// In the air
    Air,
    /// Nowhere to go
    Stand,
}

/// How long past a look's end its feet have to live along a way out ([`Brain::way_out`])
const ESCAPE_FRAMES: u32 = 600;
/// Judged, how long past a look's end its feet have to live along a way out with no Eel's head
/// after them, only lessers: the redesign's 300 ("600 with a living Eel head that can reach the end
/// place within 600, else 300"; C)
const ESCAPE_FRAMES_LESSERS: u32 = 300;

/// The frames a way out from a look's end goes on for ([`ESCAPE_FRAMES`],
/// [`ESCAPE_FRAMES_LESSERS`]): with an Eel's head that can get to the end place in them at its walk
/// the longer, else the shorter; unjudged always the longer
fn escape_frames(st: &State) -> u32 {
    let head = st.comers.iter().any(|c| {
        c.kind == crate::world::KIND_EEL
            && flat(c.pos, st.q) - ESCAPE_HEAD_REACH
                <= EEL_WALK * ESCAPE_HEAD_PACE * ESCAPE_FRAMES as f32
    });
    if head {
        ESCAPE_FRAMES
    } else {
        ESCAPE_FRAMES_LESSERS
    }
}
/// The frames of a way out's steps, the feet's and the head's
const ESCAPE_STEP: u32 = 12;
/// For how many frames the answers of [`Brain::way_out`] are kept, by the end's frame and not the
/// look's: the next frames' looks end where these did
const ESCAPE_KEPT: u64 = 15;
/// How far the Eel's head's box reaches past its head point, and its fastest pace over its walk,
/// with a margin
const ESCAPE_HEAD_REACH: f32 = 3.0;
const ESCAPE_HEAD_PACE: f32 = 1.1;
/// How many of the ground's ways out are tried, those ending farthest from the head
const ESCAPE_WAYS: usize = 3;
/// Judged, how near a look's end a modelled lesser goes after the feet in its way out, and how many
/// of what goes after them at most, the nearest
const ESCAPE_LESSERS_NEAR: f32 = 12.0;
const ESCAPE_AFTER_MOST: usize = 6;

std::thread_local! {
    /// This thread's way outs since it was last taken: calls, answers kept, routes run,
    /// comer-frames stepped, ns, and the routes checked, those whose living differed lazy and not,
    /// and those dying at another frame; the ns and calls of those asked at a look's second stage's
    /// end; the decisions judged that fell back, no move living; and the ns and calls of the way
    /// outs with no Eel in them; and those asked past the age the look is trusted to
    /// ([`trusted_until`])
    static ESCAPE_COST: core::cell::Cell<[u64; 14]> = const { core::cell::Cell::new([0; 14]) };
    /// A look's outcome at its second stage's end, for the ranking of the ways on from there, is being had
    static ESCAPE_MID: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    /// This thread's outcomes leave their way out for later
    static ESCAPE_DEFER: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    /// This thread's way outs are run whole, to their last frame and by nothing an age takes off them, and none of the kept answers is
    /// theirs: the planner's ([`mind::Mind::way_out`])
    pub(crate) static WAY_OUT_WHOLE: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

fn escape_cost(k: usize, n: u64) {
    ESCAPE_COST.with(|c| {
        let mut v = c.get();
        v[k] += n;
        c.set(v);
    });
}

/// Whether a way out's comer may sleep
fn escape_sleeps(c: &Comer) -> bool {
    c.exact
        && c.kind != crate::world::KIND_EEL
        && c.attack.is_none()
        && c.slow.is_none()
        && c.biting.is_none()
        && !c.rising
        && c.rest <= 0.0
        && c.under <= 0.0
        && c.under_wall <= 0.0
}

/// How far from where it fell asleep a lesser may be in `frames` and reach the feet: its walk at the most it goes (in the water half
/// as fast again, [`water_pace`]), with a margin ([`ESCAPE_HEAD_PACE`]), and its bite's reach and the envelope's widest
fn escape_bound(c: &Comer, water: f32, frames: i32) -> f32 {
    let reach = LesserBite::of(c.kind).map_or(c.reach, |b| {
        b.ahead + b.radius + PLAYER_RADIUS.max(danger::PLAYER_BODIES[0].0)
    });
    let pace = water_pace(c.speed, c.pos[1].min(water - 3.0), water);
    reach
        + envelope(c.kind, f32::INFINITY)
        + REACHED
        + pace * ESCAPE_HEAD_PACE * frames.max(0) as f32
}

/// A look's stages after its first, each with its frames and step
type Path = [Option<(Then, (i32, i32))>; 3];

/// A plan's outcome as heard, its state kept while its way out is left for later ([`Brain::settled`]), and its stages after the first
type Heard = (Outcome, Option<State>, [Then; 2]);

/// The highest an outcome's score can come to: its own, or with its way out left for later the most that can make of it
fn hi(o: &Outcome) -> f32 {
    o.deferred.map_or(o.score, |d| d.0)
}

/// Whether a comer goes after the feet in a way out from a place: an Eel's head, and judged a modelled lesser alive near it
fn escape_after(c: &Comer, q: [f32; 3]) -> bool {
    c.kind == crate::world::KIND_EEL
        || (c.exact && c.hp.is_finite() && c.hp > 0.0 && flat(c.pos, q) < ESCAPE_LESSERS_NEAR)
}
/// Frames before the head's way is found again in a way out: its search is most of the way out's
/// cost
const ESCAPE_REPLAN: f32 = 180.0;
/// How far the ways out are flooded from the look's end, and the least a way's place is along to be
/// one: the same flood the dead end's ways on take ([`crate::tactics::EEL_ONWARD_FAR`]), kept by
/// place, so most looks' ends find theirs made; a way's end is gone on from straight away from the
/// head ([`Brain::escapes_by`])
const ESCAPE_FAR: f32 = crate::tactics::EEL_ONWARD_FAR;
const ESCAPE_LEAST: f32 = 6.0;

std::thread_local! {
    /// Whether this thread is running the gym's own world, not a look into it
    pub(crate) static WORLD: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// The most of a boss's shots on their way at once: a lob's 60 frames at 6 a shot
const SHOTS_IN_FLIGHT: usize = 12;

/// Frames an Eel's driver's motion is read over
const DRIVER_STEP: f32 = 10.0;

/// From this frame of a look, past its first stage, a step's later shots at the target of its first
/// do as that one did
const FIRED_EVERY_FROM: i32 = STAGES[0].0;

/// A whole job's frames: three waves of 100 s (the game's)
const JOB_FRAMES: f32 = 18_000.0;
/// What a share of a death adds to what a look has come to already, the chance of coming through it all going down by it: so shares of a death
/// add up to a death at the most
fn death_part(spared: &mut f32, dead: f32, share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    let part = dead * *spared * share;
    *spared *= 1.0 - share;
    part
}
/// How much a move's sum swings from one frame to the next with nothing changing: its 90th and 95th
/// percentiles, in the sum's currency, eggs at [`EGG_VALUE`]
const SUM_NOISE: f32 = 55.0;
const SUM_NOISE_HIGH: f32 = 107.0;
/// What the sum needs to take the feet from what the layers put first, and from what is running: a
/// choice that swings from frame to frame is no choice, the sums' own noise; what is just started
/// holds past most of it
const FIRST_KEEPS: f32 = SUM_NOISE;
/// A climb under way up a wall too high for a jump, as a move of its own in the look, and what
/// another has to beat it by: the switch margin, one egg
pub(crate) const CLIMB: crate::brain::Name = "climb";
const CLIMB_KEEPS: f32 = EGG_VALUE;
const FIRST_KEEPS_EGG: f32 = 450.0;
/// Over less than this a straight line to a place is its way, and no guess at one
const GUESS_FROM: f32 = 6.0;
const RUNNING_KEEPS: f32 = SUM_NOISE;
/// A way of meeting what comes that has just started keeps more for these frames: given up after 4
/// frames it has done nothing, its aim not there nor its speed made, a bite and a bit, HP
const JUST_STARTED_FOR: u64 = 24;
const JUST_STARTED_KEEPS: f32 = SUM_NOISE_HIGH;
const LEAP_KEEPS: f32 = 600.0;
const LEAP_KEEPS_FOR: u64 = 120;
/// Frames up a wall before a bite no longer reaches the feet: what bites at its foot knocks them
/// off it, over the sea or not
const WALL_OUT_OF_REACH: f32 = 22.0;
/// Over the enemy's ink the feet go at this, by each 6 frames on it and at the last from then on,
/// by how the stretch was entered: a squid at [`ENEMY_RUN_FROM`] and more carries its speed some
/// frames, anything slower wades from the first
const ENEMY_RUN: [f32; 7] = [0.143, 0.105, 0.067, 0.046, 0.034, 0.028, 0.022];
const ENEMY_WADE: [f32; 7] = [0.067, 0.059, 0.046, 0.036, 0.029, 0.025, 0.024];
const ENEMY_WADE_EVERY: f32 = 6.0;
pub(crate) const ENEMY_RUN_FROM: f32 = 0.12;

/// A walker keeps a shot's pace this many frames after its last shot, then picks up to its own
const SHOT_WALK_FRAMES: f32 = 22.0;

/// The feet's speed over the enemy's ink so many frames into a stretch of it, entered at speed as a squid or not
fn enemy_wade(frames: f32, fast: bool) -> f32 {
    let k = ((frames / ENEMY_WADE_EVERY) as usize).min(ENEMY_WADE.len() - 1);
    if fast { ENEMY_RUN[k] } else { WADE_PLAN[k] }
}

/// Over the enemy's ink with ZR down on a lesser, by each 6 frames on it as [`ENEMY_WADE`]: no tap
/// at the feet then, and a kid's shooting walk
const WADE_FIRING: [f32; 7] = [0.053, 0.052, 0.042, 0.032, 0.027, 0.024, 0.030];
/// Over the enemy's ink as the planner's own hands go it, a kid with the stick pushed, by each 6
/// frames on it as [`ENEMY_WADE`], quiet and with ZR down
const WADE_PLAN: [f32; 7] = [0.068, 0.055, 0.041, 0.031, 0.025, 0.020, 0.016];
const WADE_PLAN_FIRING: [f32; 7] = [0.065, 0.055, 0.041, 0.032, 0.025, 0.019, 0.014];
/// The HP the enemy's ink takes a frame by the same bins, whatever the hands do
const ENEMY_INK_BY: [f32; 7] = [1.87, 2.27, 2.44, 2.47, 2.45, 2.41, 2.33];

/// The bin of [`WADE_FIRING`] and [`ENEMY_INK_BY`] for so many frames into a stretch of the enemy's ink
fn wade_bin(frames: f32) -> usize {
    ((frames / ENEMY_WADE_EVERY) as usize).min(WADE_FIRING.len() - 1)
}
/// How many of the proposals are looked at, and the ways round the feet
const MOST_TRIED: usize = 12;
const WAYS: usize = 8;
/// How far on a way the ground goes on for it to be one: what a stop slides, of a walk's 0.6 and a
/// swim's 2.5
const WAY_DRY: f32 = 2.5;
/// Nothing this near, flat, any height, and no zone or egg to reckon with: nothing a look ahead can meet
pub(crate) const NOTHING_NEAR: f32 = 30.0;
/// A zone that is now holds this long in the mind: it moves with what it is
const ZONE_NOW_FRAMES: i32 = 24;
/// How much going the way the feet are counts between equal moves, HP for a unit a frame
const KEEPS_WAY: f32 = 20.0;
/// How near the best of the plain moves one has to be for keeping the way to count
const KEEPS_AMONG: f32 = 15.0;
/// A flat way of the map's is done when the feet are this near its place, or this many times its
/// frames on
const OVER_ARRIVED: f32 = 0.1;
const OVER_MOST: f32 = 2.0;
/// The game steers the feet's velocity toward the stick's, by at most so much a frame (units a
/// frame, a frame): with the stick held [`STEER`], times `0.8 + 0.2 (1 - q)^STEER_ALPHA` for `q`
/// the share of the new velocity the old one opposes; with the stick let go a kid's [`STEER_STOP`],
/// a squid's that times `(speed / 0.192)^STEER_ALPHA`; and with the sub's fast branch, which the
/// drive's inertia cancel and turns at speed take as a squid, [`STEER_FAST`] in place of both
const STEER: f32 = 0.010;
const STEER_STOP: f32 = 0.008;
const STEER_FAST: f32 = 0.020;
const STEER_ALPHA: f32 = 0.321_928_1;
/// The squid's speed its stop's cap is reckoned against, and the speed and the turn's cosine from which the drive cancels as a squid or
/// rolls (`brain::CANCEL_SPEED`, `brain::ROLL_COS`)
const STEER_SQUID_FULL: f32 = 0.192;
const STEER_FAST_FROM: f32 = 0.1;
const STEER_FAST_COS: f32 = 0.34;
/// What the way it took last is worth among moves as safe, in HP: a way changed by 30 degrees each
/// 6 frames made good 0.063 a frame, slower than the Chums at 0.077 it was running from
const AWAY_KEEPS: f32 = 100.0;
/// What going toward the plan's next place is worth among moves as safe, in HP: less than a bite's chance
const GOAL_PULL: f32 = 60.0;
/// How many plain moves' sums a decision line tells
const SUMS_TOLD: usize = 6;
/// The race after a look: how far on what comes is counted, frames; how far back the ground is
/// looked at, units, and by what steps; what a frame of the gun costs, HP; and a bite each this
/// many frames at the least while one stands at the feet
const RACE_LOOK: f32 = 180.0;
const RACE_BACK_MOST: f32 = 20.0;
const RACE_BACK_STEP: f32 = 1.0;
const RACE_FRAME: f32 = 0.5;
const RACE_BITE_EVERY: f32 = 40.0;
/// The race's share is taken over the way in steps of this, units
const RACE_STEP: f32 = 0.5;
/// Of equals, backing keeps the room and the time that standing spends: what it is worth, HP
const BACKING_KEEPS: f32 = 10.0;
/// Of the frames until the plan's kill, the share a tank fills in: a swim is not always there to be
/// had
const INK_FILLS_SHARE: f32 = 0.6;
/// Frames that take an egg's worth down by a factor of e, sooner being better on the wave's scale: a kill 10 s later keeps 70% of it (it was 5 s,
/// what a look sees, which left every kill past the look worth next to nothing)
pub(crate) const PLAN_FADES: f32 = 1800.0;
const ENEMY_INK_STOPS: f32 = 600.0;

/// What a plan comes to. What a plan's sum is made of, term by term, as `check` prints it
#[derive(Clone, Copy, Debug, Default)]
pub struct Terms {
    pub banked: f32,
    pub lessers: f32,
    pub place: f32,
    pub home: f32,
    pub ring: f32,
    pub boss: f32,
    pub plan: f32,
    pub after: f32,
    pub done: f32,
    pub egg: f32,
    pub column: f32,
    pub dead: f32,
    pub odds: f32,
    /// The feet out of a firing Flyfish's bomb reach ([`RING_OFF`])
    pub flyfish: f32,
    /// The feet away from home while a Maws comes ([`MAWS_AWAY`])
    pub maws: f32,
    /// Judged, the frames a look that dies lived, its own and its way out's
    pub lived: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Outcome {
    /// Higher is better: eggs in the HP they are worth, less all it costs
    pub score: f32,
    /// Its terms
    pub terms: Terms,
    /// What it costs at the least, whatever comes after the move: what the move is judged by, the eggs being for which
    /// plan to take and not for turning one down (a plan a little slower to the eggs is no danger)
    pub danger: f32,
    /// Its safest plan dies soon enough to go by
    pub no_way_out: bool,
    /// The chance of a death its plan comes to: knocks, a dead end, a death in it and the odds of the HP it ends at, as one chance ([`death_part`])
    pub dies: f32,
    /// HP gone by the end of the look
    pub lost: f32,
    /// Frames until no HP is left, if that comes
    pub dead_at: Option<i32>,
    /// Judged, the frame the feet die at, in the look or in its way out after it: the verdict, and what the fallback goes
    /// by where nothing lives ([`fallback_key`])
    pub dies_at: Option<i32>,
    /// Judged and deferred: the way out not yet run, the outcome as if it lived, and what the way
    /// out could make of it at the most and the least, the score's highest and the danger's lowest
    /// ([`Brain::settled`])
    pub deferred: Option<(f32, f32)>,
    /// What took the most
    pub cause: &'static str,
    /// HP of it gone to zones and the enemy's ink on the first move's way to its place, which a path of the map's goes round and a straight
    /// guess does not: none of what lands where the move ends and stays
    pub to_zones: f32,
    /// Eggs banked by the end
    pub banked: u32,
    /// The stages after the first: what they were
    pub then: [Then; 2],
    /// Its hits as they come
    pub foresight: Foresight,
    /// What its gun went on first, and at which frame: what the drive fires at when it wins
    pub gun_first: Option<((u16, u16), i32)>,
    /// Whether its first step went as a squid, no shot fired: what the drive's hands then do ([`State::squid_first`])
    pub squid_first: Option<bool>,
    /// Frames from now until the gun in the mind first turns from a boss back to a lesser, if it does
    pub back_from_boss: Option<i32>,
}

/// Whether a bomb thrown from a place goes into a Flyfish's launcher: within the ring its stands are in (`tactics::flyfish_ring`), not on a
/// level far off the launcher's. The throw's own arc is the tactic's; this is the mind's, cheap enough for every step of a look
fn bomb_reaches(q: [f32; 3], cup: [f32; 3]) -> bool {
    let r = flat(q, cup);
    (crate::tactics::FLYFISH_TOO_NEAR..=crate::tactics::FLYFISH_REACH).contains(&r)
        && (cup[1] - q[1]).abs() <= BOMB_LEVELS
}

impl BossShots {
    /// Where it stands
    pub(crate) fn place(&self) -> [f32; 3] {
        self.at
    }

    /// The share of its kill a look has done: of a bomb's, the launchers its throws killed of those left; of the rest, the gun's frames on it
    fn done_by(&self, st: &State) -> f32 {
        if self.bomb_from.is_some() {
            (f32::from(st.bombs) / f32::from(self.cups.max(1))).min(1.0)
        } else {
            1.0 - st.boss_left.max(0.0) / self.frames.max(1.0)
        }
    }

    /// Whether shots from a place tell: in reach by the shot's own width, as the drive has it ([`gun::reaches`]), and behind it for what takes
    /// them only there
    fn tells_from(&self, q: [f32; 3]) -> bool {
        if let Some((from, _)) = self.bomb_from {
            return flat(q, from) <= BOMB_STAND;
        }
        // A Fish Stick's fish by the law: where its spot from the feet is ([`crate::fishlaw::spot`])
        if let Some(fish) = self.fish {
            return crate::fishlaw::spot(fish.axis, q).is_some();
        }
        gun::reaches(q, self.at, self.radius)
            && self.back.is_none_or(|(middle, back)| {
                let to = toward(middle, q);
                to[0] * back[0] + to[1] * back[1] >= crate::tactics::SCRAPPER_REAR_HITS
            })
    }
}

impl Outcome {
    /// In a few words, for the log
    fn says(&self) -> String {
        match self.dead_at {
            Some(t) => format!("dead in {t} by {}", self.cause),
            None => format!(
                "{:.0} lost by {}, {} banked, then {:?} {:?}",
                self.lost, self.cause, self.banked, self.then[0], self.then[1]
            ),
        }
    }
}

/// What the look ahead made of the move taken, for what the job is likely to come to
#[derive(Clone, Copy, Debug, Default)]
pub struct Risk {
    /// The look ahead ran: something was there to meet
    pub looked: bool,
    /// What the move costs at the least
    pub danger: f32,
    /// HP gone in its best plan
    pub lost: f32,
    /// There is no way out of it
    pub no_way_out: bool,
    /// Its best plan's hits as they come
    pub foresight: Foresight,
}

impl Risk {
    fn of(o: &Outcome) -> Self {
        Self {
            looked: true,
            danger: o.danger,
            lost: o.lost,
            no_way_out: o.no_way_out,
            foresight: o.foresight,
        }
    }
}

/// A hit a plan comes to take, for holding the look ahead against what then happens
#[derive(Clone, Copy, Debug, Default)]
pub struct Foreseen {
    /// Frames from now
    pub at: i32,
    /// HP, by the share of such hits that land
    pub takes: f32,
    /// By what: the Salmonid's kind and record, [`FROM_ZONE`] for what lands on a place
    pub kind: u8,
    pub record: u16,
}

/// A hit from no Salmonid's bite: a zone, a bomb
pub const FROM_ZONE: u8 = 255;
/// How many hits of a plan are kept
const FORESEEN_KEPT: usize = 6;

/// What a plan foresees: its first hits and kills, and where it has the feet at the end of each stage
#[derive(Clone, Copy, Debug, Default)]
pub struct Foresight {
    pub hits: [Foreseen; FORESEEN_KEPT],
    pub n: usize,
    /// Frames from now, and the record of what the gun killed
    pub kills: [(i32, u16); FORESEEN_KEPT],
    pub kills_n: usize,
    pub feet: [[f32; 2]; STAGES.len()],
    /// The frame from now each stage ended at: a throw's first runs to its release, so not every first stage is [`STAGES`]'s
    pub ends: [i32; STAGES.len()],
    /// An Eel's head in the mind at the end of each stage, and the least it came off the feet over the stage, `[x, z, off]`: to hold
    /// against the real head and feet (`decisions.jsonl`'s `look.eel`)
    pub eel: [Option<[f32; 3]>; STAGES.len()],
    eel_off: Option<f32>,
    stage: usize,
}

impl Foresight {
    fn hit(&mut self, at: i32, takes: f32, kind: u8, record: u16) {
        if self.n < FORESEEN_KEPT {
            self.hits[self.n] = Foreseen {
                at,
                takes,
                kind,
                record,
            };
            self.n += 1;
        }
    }

    fn kill(&mut self, at: i32, record: u16) {
        if self.kills_n < FORESEEN_KEPT {
            self.kills[self.kills_n] = (at, record);
            self.kills_n += 1;
        }
    }

    /// An Eel's head this far off the feet at a step of the look
    fn eel_at(&mut self, off: f32) {
        self.eel_off = Some(self.eel_off.map_or(off, |o| o.min(off)));
    }

    fn stage_ends(&mut self, q: [f32; 3], t: i32, eel: Option<[f32; 3]>) {
        if self.stage < STAGES.len() {
            self.feet[self.stage] = [q[0], q[2]];
            self.ends[self.stage] = t;
            self.eel[self.stage] = eel.map(|h| [h[0], h[2], self.eel_off.unwrap_or(flat(h, q))]);
            self.eel_off = None;
            self.stage += 1;
        }
    }
}

/// What a later stage of a plan does
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Then {
    /// On with the first move
    #[default]
    On,
    /// Away from what is near
    Away,
    /// Stand, and shoot what is in reach
    Shoot,
    /// To the eggs, and home with one
    Eggs,
    /// To the point near the feet a boss's kill is best had from, the gun on it: what comes met
    /// first, then the kill
    Boss,
    /// To the plan's first task by the short way, the gun on what comes: what a stand and its kill
    /// leave open
    Plan,
    /// To the nearest of our ink by the map's way, a swim that fills the tank, the gun on what
    /// meets the way: after a throw, the next one got ready
    Refill,
}

/// Where the feet go in a look ahead
#[derive(Clone, Debug)]
enum Way {
    /// They stay
    Stand,
    /// Along a direction
    Along([f32; 2]),
    /// To within some way of a place
    To([f32; 3], f32),
    /// Along a path
    Path(Vec<[f32; 3]>),
    /// To the eggs, and home with one
    Eggs,
    /// To a place by the map's way, up walls and all, in so many frames: nothing the stick does in the mind gets up a wall
    Over([f32; 3], f32),
    /// A jump toward a place
    Leap([f32; 3]),
}

/// Which move a sum is the sum of: what it is called, the way or the place, and what the gun is on
pub(crate) type SumKey = (Name, i32, i32, i32);

/// The lessers a Slammin' Lid on the ground keeps out from under its rim (a solid cylinder of its
/// own for them from its landing till the tenth frame of its rise, [`crate::lidtop::KEEPS_OUT`])
fn kept_out(st: &mut State) {
    use crate::bosslaw::{LID_DOWN, LID_WAIT, Law};
    for b in &st.bosses_at {
        let Law::Lid(l) = b.law else { continue };
        if !(l.state == LID_DOWN || (l.state == LID_WAIT && l.age < 10.0)) {
            continue;
        }
        for c in st
            .comers
            .iter_mut()
            .filter(|c| c.hp > 0.0 && crate::world::is_lesser(c.kind))
        {
            if c.pos[1] > b.pos[1] + 0.5 || b.pos[1] - c.pos[1] > 2.5 {
                continue;
            }
            let body =
                crate::shot::lesser_body(c.kind, c.pos, c.fwd, [0.0; 3]).map_or(0.6, |b| b.r);
            let (off, least) = (flat(b.pos, c.pos), crate::lidtop::KEEPS_OUT + body);
            if off < least && off > 0.01 {
                let out = toward(b.pos, c.pos);
                c.pos[0] = b.pos[0] + out[0] * least;
                c.pos[2] = b.pos[2] + out[1] * least;
            }
        }
    }
}

/// Whether the feet ride a Slammin' Lid ([`crate::lidtop`]) and a lesser stands too far under them to bite
fn below_the_lid(st: &State, c: &Comer) -> bool {
    c.pos[1] < st.q[1] - crate::lidtop::UNDER_REACH
        && !st.in_air
        && st
            .bosses_at
            .iter()
            .any(|b| b.kind == crate::world::KIND_LID && crate::lidtop::stands_on(b.pos, st.q))
}

/// Where a way goes, to tell it from another
fn going_of(way: &Way) -> crate::brain::Going {
    use crate::brain::Going;
    match way {
        Way::Along(d) => Going::Along(*d),
        Way::To(q, _) | Way::Over(q, _) | Way::Leap(q) => Going::To(*q),
        Way::Path(points) => points.last().map_or(Going::Nowhere, |q| Going::To(*q)),
        Way::Stand | Way::Eggs => Going::Nowhere,
    }
}

/// How a move made for a boss's window has its gun in the mind: the three ways it is weighed ([`Brain::plan_from`])
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gun {
    /// As it ranks what comes, held on what it is on
    Held,
    /// The hold on a lesser let go, the boss first but for what is about to bite
    Released,
    /// The boss whenever its shots tell, whatever comes
    BossFirst,
}

/// What the gun is on in a move, in the mind
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
enum MoveGun {
    /// Nothing: going somewhere is a swim
    Silent,
    /// What comes
    Comers,
    /// A boss, then what comes after that
    Boss(BossShots),
    /// A point on the floor and the pitch to reach it, straight or lobbed
    Ring([f32; 3], f32),
    /// What the mind does not have: a ring's paint, the ground, a side of a Fish Stick
    Elsewhere,
    /// The chain's own going from a Fish Stick's stand to its side and up it: nothing fired and nothing met on the way, as the drive's gun has
    /// it while the chain swims (`Brain::tactic_choice`; the planner's mind, [`crate::judge`]'s phases of the climb)
    Chain,
    /// A Fish Stick's strip being painted from its stand: the strip has the trigger, and the gun
    /// fires only at what is about to bite ([`throat_now`]), as the drive's shot takes it from the
    /// strip only then (`Brain::drive`'s `cannot_wait`)
    Strip,
}

/// The odds the feet die within 10 s at an HP, as measured with nothing of a boss's near: what a
/// boss does is its attacks' own, each as the forecast has it, and no nearness of its body. What is
/// left to bite after the look is the race's, whose bites until the gun kills it come off the HP
/// first
fn death_odds(hp: f32) -> f32 {
    const ALONE: [(f32, f32); 4] = [(200.0, 0.15), (550.0, 0.04), (850.0, 0.02), (1000.0, 0.011)];
    odds_by(&ALONE, hp)
}

/// The same under a Flyfish's salvo, its missiles in the air or on their way: HP lost there is the
/// chance of a death it gives, and that is no boss-free table's
fn salvo_death_odds(hp: f32) -> f32 {
    // Under 200 the rows are few and healing: read down to a death, which 0 HP is
    const SALVO: [(f32, f32); 7] = [
        (0.0, 1.0),
        (200.0, 0.65),
        (350.0, 0.44),
        (500.0, 0.30),
        (650.0, 0.22),
        (850.0, 0.17),
        (1000.0, 0.13),
    ];
    odds_by(&SALVO, hp)
}

/// A table of the odds of a death by HP, read between its points
fn odds_by(table: &[(f32, f32)], hp: f32) -> f32 {
    let hp = hp.clamp(table[0].0, 1000.0);
    for w in table.windows(2) {
        if hp <= w[1].0 {
            let t = (hp - w[0].0) / (w[1].0 - w[0].0);
            return w[0].1 + (w[1].1 - w[0].1) * t;
        }
    }
    table[table.len() - 1].1
}

/// The share of so many eggs lying at a place at a frame from now that can still be banked before
/// the wave ends, one a trip there and back: what makes eggs win a wave's last seconds, an egg
/// there and back counting as long as it gets home and a kill as long as its eggs do
pub(crate) fn banked_by_the_end(w: &World, at: [f32; 3], from_now: f32, eggs: f32) -> f32 {
    if w.timer <= 0 {
        return 1.0;
    }
    let Some(basket) = w.basket else {
        return 0.0;
    };
    let trip = flat(at, basket) / CARRY;
    let left = w.timer as f32 - from_now - trip;
    if left < 0.0 {
        return 0.0;
    }
    ((1.0 + (left / (2.0 * trip).max(1.0)).floor()).min(eggs) / eggs).clamp(0.0, 1.0)
}

/// What a kill's eggs are worth by when they are banked: its kill this many frames from now, then
/// the carry from where they come down to the basket
fn fade_home(w: &World, drops: [f32; 3], kill_at: f32) -> f32 {
    let carry = w.basket.map_or(0.0, |b| flat(drops, b) / CARRY);
    (-(kill_at + carry) / PLAN_FADES).exp()
}

/// A boss the gun can be on, in the mind
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BossShots {
    key: (u16, u16),
    /// Where it stands: shots reach it from so far, past the gun's reach by its width, and what stands round it and stops a shot coming in low
    at: [f32; 3],
    radius: f32,
    rim: Option<crate::brain::Rim>,
    /// A bomb's throw from here: its kill tells while the feet stay where they throw from, and the gun is silent till its release
    bomb_from: Option<([f32; 3], f32)>,
    /// Frames the feet take to get to where it is thrown from (none for where they are: the release then is the aim's), and the other launcher,
    /// thrown at from there once the tank is back to a bomb's, and how many launchers are left, of which each throw is a share
    arrive: f32,
    second: Option<[f32; 3]>,
    cups: u8,
    /// Frames from now until a throw from wherever the feet are in a bomb's reach can go, but for the tank ([`crate::brain::Throw::ready`])
    ready: f32,
    /// And till the release but for the aim ([`crate::brain::Throw::due`]): what bites before then has the gun
    due: f32,
    /// Frames of shots its kill takes
    frames: f32,
    /// What its kill is worth, in eggs
    worth: f32,
    /// How long from now shots do it any good: a window opens and closes
    from: f32,
    until: f32,
    /// What takes shots only from behind: its middle and the way its back faces
    back: Option<([f32; 3], [f32; 2])>,
    /// Each shot that lands keeps the window open this many frames on: a downed Scrapper's 240 (`tactics::scrapper_down_left`)
    kept_by_hits: Option<f32>,
    /// An Eel's tail's way on past its head, as the shot has it ([`crate::brain::Shot::tail_toward`])
    tail_toward: Option<[f32; 3]>,
    /// The radius of its receiver at its point, for the modelled shot ([`crate::shot::boss_radius`])
    receiver: f32,
    /// An Eel's driver where its body has got to in the mind ([`eel_body`]), and not by a straight line on from where the look begins: the
    /// judge's ([`mind`])
    by_trail: bool,
    /// A Fish Stick's fish by the game's law: where they turn and their HP as the look begins; the
    /// gun's point on them is then the law's spot from the feet that fire
    /// ([`crate::fishlaw::spot`])
    fish: Option<crate::fishlaw::Fish>,
}

impl BossShots {
    /// An Eel's driver over the ground where the mind has its body now, behind its tail's last point as far as it rides behind it at the
    /// look's start (`body` the points of it, head first): none without a body to say
    fn driver_on(&self, eel: &danger::EelNow, body: Option<&[[f32; 3]]>) -> Option<[f32; 3]> {
        let body = body.filter(|b| self.by_trail && b.len() >= 2)?;
        let (tail, before) = (body[body.len() - 1], body[body.len() - 2]);
        let behind = eel.driver.map_or(0.0, |d| flat(d, eel.tail()));
        let d = toward(before, tail);
        Some([tail[0] + d[0] * behind, tail[1], tail[2] + d[1] * behind])
    }
}

/// What the look ahead says of the gun, along with the feet: what its gun went on first in the
/// winning look, which the drive fires at and at nothing else
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum GunSay {
    /// No look ran: the shots rank as ever
    #[default]
    NoSay,
    /// The look's gun goes on nothing in its first stage: no shot
    Hold,
    /// On this one, the look's first, and how many frames on it fires at it ([`GUN_NOW`]: now), aimed at meanwhile; [`GUN_LATER`] when the
    /// look does not say when
    Foe((u16, u16), i32),
    /// On the shot of the move's own: a ring, the ground, a side of a Fish Stick, a wall
    Own,
}

/// How far into a look its gun's first target is the drive's to aim at, and how soon it is to be fired at now: the first stage, its first step
const GUN_SAYS_FOR: i32 = STAGES[0].0;
pub(crate) const GUN_NOW: i32 = STAGES[0].1;
/// A look that says what the gun goes on and not when
pub(crate) const GUN_LATER: i32 = i32::MAX;

/// What a move's look says the gun does: on what its gun goes on first in its first stage, else on
/// the boss it is for, its shots to come (the aim there for when its window opens, as a Lid's head
/// as it comes down), else its own shot that the mind has nothing of, else nothing
fn say_of(mv: &Move, o: &Outcome) -> GunSay {
    let after_the_throw = |t: i32| matches!(mv.gun, MoveGun::Boss(b) if b.bomb_from.is_some_and(|(_, release)| t as f32 >= release));
    match (o.gun_first, mv.gun) {
        (Some((key, t)), _) if t <= GUN_SAYS_FOR && !after_the_throw(t) => GunSay::Foe(key, t),
        (_, MoveGun::Boss(b)) => GunSay::Foe(b.key, GUN_LATER),
        (_, MoveGun::Elsewhere) => GunSay::Own,
        _ => GunSay::Hold,
    }
}

/// What the look ahead came to
#[derive(Debug, Default)]
pub(crate) struct Checked {
    /// The move to take, in the proposals
    pub at: usize,
    /// What it displaced, and what that came to
    pub rejected: Vec<(Name, String)>,
    /// What the move came to, in a few words
    pub plan: String,
    /// The sums it was chosen by: what the tactics had first, and the best of each plain move
    pub sums: String,
    pub risk: Risk,
    pub gun: GunSay,
    /// Whether the move's look went its first step as a squid with no shot ([`Outcome::squid_first`])
    pub squid_first: Option<bool>,
}

/// A plan the feet hold to: the proposal's name or a plain move's, where it goes, and what its look
/// had: the feet at its first stage's end, its hits, and what stood near and attacked when it was
/// chosen
#[derive(Clone, Debug)]
pub(crate) struct Committed {
    name: Name,
    going: crate::brain::Going,
}

impl Committed {
    /// Whether a move is this plan's: its name, and where it goes
    fn is(&self, name: Name, mv: &Move) -> bool {
        use crate::brain::Going;
        let going = going_of(&mv.way);
        name == self.name
            && match (&self.going, &going) {
                (Going::Nowhere, Going::Nowhere) => true,
                (a, b) => a.same(b),
            }
    }
}

/// A move to look at
#[derive(Clone, Debug)]
struct Move {
    way: Way,
    /// As a squid over our ink, firing nothing
    swim: bool,
    /// What the gun is on as it goes
    gun: MoveGun,
    /// The stick and nothing else: it may have the feet come off a height over the sea
    sheer: bool,
    /// It is the plan's first task's own
    does_plan: bool,
    /// While a ring is painted, what the move does with it
    ring: Ring,
    /// Once at its place, on by the map's way to another: from so many frames from now, in so many ([`Proposal::then_over`])
    then_over: Option<([f32; 3], f32, f32)>,
}

/// What a move does with a ring being painted
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ring {
    /// The gun stays on it as the move goes
    Held,
    /// The move is free of it, a swim as any other, and what comes after paints it again: a refill
    Free,
    /// Let go for the rest of the look, out of its dive: a swim out followed by stands that paint
    /// it was a plan the drive, deciding again each frame, never got to, and with every look's
    /// share past the mark its paint now was worth nothing
    LetGo,
}

/// A missile on its way in the mind: when its place is fixed, where the feet then are, and when it lands; one yet to leave, when it leaves
/// and from which launcher, whose kill before then sends none
#[derive(Clone, Copy, Default)]
struct Missile {
    fixes_at: f32,
    lands_at: f32,
    place: Option<[f32; 3]>,
    from: Option<([f32; 3], f32)>,
}

/// How many missiles the mind keeps count of, and places their ink went on
const MISSILES_KEPT: usize = 16;

/// A Salmonid in the mind
#[derive(Clone)]
struct Comer {
    track: track::Track,
    track_from: [f32; 3],
    /// Its kind and record, for what is foreseen: an Eel's head and a Maws by their own
    kind: u8,
    record: u16,
    pos: [f32; 3],
    speed: f32,
    reach: f32,
    windup: f32,
    bite: f32,
    lunge: f32,
    /// HP, and what it had when the look began; what shots do not go for has none to speak of
    hp: f32,
    hp_at_first: f32,
    /// Frames until its bite lands, once begun
    biting: Option<f32>,
    /// Frames until it comes on again
    rest: f32,
    /// A running Scrapper keeps moving while its per-player contact is barred.
    ram_after: i32,
    /// What a Maws or a Scrapper is at
    life: lives::Chase,
    /// It is on its way up what the feet stand on, and no shot gets to it there
    rising: bool,
    /// Frames it has stood under the feet on a top
    under: f32,
    /// Frames it has stood under the feet held on a wall
    under_wall: f32,
    /// Time left in Cohock's post-hit Roar, independent of waits for the route.
    roar: f32,
    /// A lesser's charge for its jump, and the frames into its jump once it leaps
    /// (`danger::LESSER_LEAP`'s time)
    charge: f32,
    leap: f32,
    /// An Eel's head: when in the look it came to the foot of the plan's step stand, from which its way round goes ([`crate::brain::EelClimb`])
    at_foot: Option<f32>,
    /// What the gun found firing at it: where it was out of bounds from ([`gun::FireLog::blocked`]), as the drive keeps off it
    log: Option<gun::FireLog>,
    /// Off the feet's level, it has a way to them on the ground, its length over a straight line counted as a wait: it comes on at its
    /// speed and is on their level when it gets to them
    ramp: bool,
    /// A lesser by the game's own bite ([`LesserBite`]): frames into its `Attack`, whether that attack has bitten, and frames since its
    /// slow-down began
    exact: bool,
    attack: Option<f32>,
    /// The feet were on its left when its attack began: the clip it plays ([`LesserBite::clip`])
    attack_left: bool,
    /// Its bite landed: it does not hurt again in the same attack, and a Cohock roars after it.
    attack_hit: bool,
    /// Killed with its attack under way and not yet bitten: counted dead, it takes its frame's
    /// update yet, its bite landing if its window opens then ([`count_kills`],
    /// [`Brain::comers_come`])
    dying: bool,
    slow: Option<f32>,
    /// Its facing, flat, a unit vector: where its bite's sphere is, and an Eel's head's box
    fwd: [f32; 2],
    /// It touched the feet in the step before
    touching: bool,
    /// How fast its facing turns, radians a second about up, which its turning law keeps ([`TurnLaw`])
    omega: f32,
    /// Flat controller velocity in units a second, for an Eel's head or an attacking lesser.
    vel: Option<[f32; 2]>,
    /// The game's way to the feet as last found ([`crate::navtable`]), what of it is left, and where the feet were then; and when in the
    /// look it was found
    way: Option<(Vec<[f32; 3]>, [f32; 3])>,
    way_t: f32,
    /// The faces its searched way goes through, and how far along them it is.
    corridor: Option<crate::navtable::Corridor>,
    /// Where a lesser's dynamic way goes: the feet where they were when it last asked; none, not
    /// asked yet
    asked: Option<[f32; 3]>,
    /// The feet's face its table's way was found to, and the share of its walk its slope leaves, as its last step had it
    way_face: Option<u32>,
    slope: f32,
    /// Its HP as the look's shots leave it over the spread's own law: `hp` is then what is left of
    /// it as an expectation, none once it is dead in half the cases ([`Brain::odds_take`]); none
    /// before the first such shot
    odds: Option<crate::shot::HpOdds>,
}

/// How high over a Cohock's origin its reach is centred
pub const COHOCK_ROOT: f32 = 1.5 * 1.524_609_6;
/// The same in the frame of its swing
const COHOCK_SPHERE_UP: f32 = -1.0;

/// A lesser Salmonid's bite as the game has it
#[derive(Clone, Copy, Debug)]
pub(crate) struct LesserBite {
    /// Its walk, units a frame, faster under the water ([`water_pace`])
    pub walk: f32,
    pub ahead: f32,
    /// Its sphere's height over its origin
    pub up: f32,
    pub radius: f32,
    /// The strike's window of state time and the attack's length with the feet on its right, and on its left
    pub right: ((f32, f32), f32),
    pub left: ((f32, f32), f32),
    /// Its `Main` capsule's radius and how far ahead of its root it stands, for what keeps lessers apart
    pub body: f32,
    pub body_ahead: f32,
}

/// What a lesser walks at, its walk by how far under the water it is
fn water_pace(walk: f32, y: f32, water: f32) -> f32 {
    if y <= water {
        walk * (1.0 + ((water - y) / 3.0).min(1.0) * 0.5)
    } else {
        walk
    }
}

/// A walker's step up a slope, from where it was to where its walk on the flat took it: as far
/// along the ground as it walked, the flat part shortened by the rise (`hypot(flat, rise)` the
/// walk); down a slope, or on the flat, as it was
fn uphill(from: [f32; 3], to: [f32; 3], y: f32) -> [f32; 3] {
    let run = flat(from, to);
    let rise = to[1] - from[1];
    if rise <= 0.0 || run < 1e-4 {
        return [to[0], y, to[2]];
    }
    let k = run / run.hyp(rise);
    [
        from[0] + (to[0] - from[0]) * k,
        from[1] + rise * k,
        from[2] + (to[2] - from[2]) * k,
    ]
}

/// What a lesser's straight walk is looked at by for its support, flat, units: its step is gone
/// along in pieces this long at most, so that no wall is stepped over in a far step of many frames
const SUPPORT_PROBE: f32 = 0.5;
/// How fast a lesser falls once its ground drops away, units a frame
const LESSER_FALL: f32 = 0.16;

/// What holds a lesser up at a place, for its height from `y` ([`lesser_support`])
#[derive(Clone, Copy, Debug, PartialEq)]
enum Support {
    /// The ground it stands on: the highest face of the mesh under the place at most [`STEP_UP`] over `y`, off the mesh the grid's
    Ground(f32),
    /// Only ground more than a step over `y` there: a wall it does not go up
    Wall,
    /// Neither the mesh nor the grid there
    Off,
}

/// What holds a lesser up at `(x, z)` for its height `y`: the mesh's faces over or under the place
/// first, else the grid's ground (the grid misses the sea floor under the west platform's overhang
/// and puts a step's edge a cell off, so it stands in only off the mesh)
fn support_at(
    table: Option<&crate::navtable::NavTable>,
    grid: Option<&crate::terrain::Grid>,
    x: f32,
    y: f32,
    z: f32,
) -> Support {
    if let Some(t) = table {
        let (any, floor) = t.floor_between([x, y, z], f32::NEG_INFINITY, y + STEP_UP);
        if any {
            return floor.map_or(Support::Wall, Support::Ground);
        }
    }
    match grid.and_then(|g| g.ground(x, y + STEP_UP, z)) {
        Some(g) if g <= y + STEP_UP => Support::Ground(g),
        Some(_) => Support::Wall,
        None => Support::Off,
    }
}

/// Prefer the nearby collision floor while walking. A fan triangle on a large
/// navigation face can dip below an adjoining, level floor by more than a step.
/// Interpolate only between reachable samples, never across a cliff.
fn walker_floor(grid: &crate::terrain::Grid, p: [f32; 3]) -> Option<f32> {
    let [x, y, z] = p;
    let (i, j) = grid.cell_of(x, z)?;
    let h = grid.support(i, j, y + STEP_UP, false)?;
    if h < y - STEP_UP {
        return None;
    }
    let c = grid.centre(i, j, h);
    let (dx, dz) = ((x - c[0]) / grid.cell, (z - c[2]) / grid.cell);
    let i1 = if dx < 0.0 {
        i.saturating_sub(1)
    } else {
        (i + 1).min(grid.nx - 1)
    };
    let j1 = if dz < 0.0 {
        j.saturating_sub(1)
    } else {
        (j + 1).min(grid.nz - 1)
    };
    let at = |i, j| {
        grid.support(i, j, h + STEP_UP, false)
            .filter(|v| *v >= h - STEP_UP)
            .unwrap_or(h)
    };
    let a = h + (at(i1, j) - h) * dx.abs();
    let b = at(i, j1);
    let b = b + (at(i1, j1) - b) * dx.abs();
    Some(a + (b - a) * dz.abs())
}

/// A lesser's straight walk on its own support, from `before` to where the walk took it in XZ, over
/// `frames` frames: gone along in pieces of [`SUPPORT_PROBE`], each place's ground from its height
/// then ([`support_at`]); a rise of more than a step stops it where it was, a drop it falls at
/// [`LESSER_FALL`], walking on, and up a slope or a step its walk is along the ground ([`uphill`])
fn lesser_support(
    table: Option<&crate::navtable::NavTable>,
    grid: Option<&crate::terrain::Grid>,
    before: [f32; 3],
    to: [f32; 3],
    frames: f32,
) -> [f32; 3] {
    let run = flat(before, to);
    let pieces = (run / SUPPORT_PROBE).ceil().max(1.0);
    let fall = LESSER_FALL * frames / pieces;
    let (mut x, mut y, mut z) = (before[0], before[1], before[2]);
    for k in 1..=pieces as i32 {
        let s = k as f32 / pieces;
        let (nx, nz) = (
            before[0] + (to[0] - before[0]) * s,
            before[2] + (to[2] - before[2]) * s,
        );
        if table.is_some()
            && let Some(h) = grid.and_then(|g| walker_floor(g, [nx, y, nz]))
        {
            (x, y, z) = (nx, h, nz);
            continue;
        }
        match support_at(table, grid, nx, y, nz) {
            Support::Wall => {
                // Rejecting every short step then traps it there. Recover the adjacent edge on this
                // level, never the roof.
                if let Some(t) = table
                    && let Some(edge) = lesser_wall_edge(t, grid, [x, y, z], [nx, y, nz])
                {
                    (x, z) = (edge[0], edge[2]);
                    y = (y - fall).max(edge[1]);
                }
                break;
            }
            Support::Ground(g) => {
                (x, z) = (nx, nz);
                y = if g >= y { g } else { (y - fall).max(g) };
            }
            Support::Off => (x, z) = (nx, nz),
        }
    }
    let at = [x, y, z];
    if y > before[1] {
        uphill(before, at, y)
    } else {
        at
    }
}

fn lesser_wall_edge(
    t: &crate::navtable::NavTable,
    grid: Option<&crate::terrain::Grid>,
    from: [f32; 3],
    to: [f32; 3],
) -> Option<[f32; 3]> {
    let (_, edge) = t.face_below(to, from[1] + STEP_UP)?;
    // A legal origin may slide along the wall, but cannot gain distance.
    if flat(from, edge) > flat(from, to)
        && (grid.and_then(|g| walker_floor(g, from)).is_some()
            || support_at(Some(t), grid, from[0], from[1], from[2]) != Support::Wall)
    {
        return None;
    }
    Some(edge)
}

/// Whether a place is on a walker's left, which decides the side it bites from.
pub(crate) fn on_its_left(fwd: [f32; 2], pos: [f32; 3], q: [f32; 3]) -> bool {
    let side = (-fwd[0]).mul_add(q[2] - pos[2], fwd[1] * (q[0] - pos[0]));
    side <= 0.0 || side.is_nan()
}

impl LesserBite {
    /// The window and length of the clip it plays at the feet on a side
    pub(crate) fn clip(&self, left: bool) -> ((f32, f32), f32) {
        if left { self.left } else { self.right }
    }

    /// Its sphere's centre for an actor at `pos` facing `fwd` (flat): [`LesserBite::ahead`] along its facing, [`LesserBite::up`] over it
    pub(crate) fn centre(&self, pos: [f32; 3], fwd: [f32; 2]) -> [f32; 3] {
        [
            pos[0] + fwd[0] * self.ahead,
            pos[1] + self.up,
            pos[2] + fwd[1] * self.ahead,
        ]
    }

    /// How far from its origin, flat and straight ahead of it, its sphere takes in the player's bodies over feet `dy` over its origin
    /// ([`danger::sphere_gap`] at 0); none where no body of theirs meets it at that height
    pub(crate) fn reach_at(&self, dy: f32) -> Option<f32> {
        danger::PLAYER_BODIES
            .iter()
            .filter_map(|(r, from, to)| {
                let ey = (self.up - (dy + to)).max(dy + from - self.up).max(0.0);
                let k = (r + self.radius) * (r + self.radius) - ey * ey;
                (k >= 0.0).then(|| self.ahead + k.sqrt())
            })
            .reduce(f32::max)
    }

    /// Frames to its strike as its clips have it: in its attack at state time `attack`, its side's window still to come, or with it gone
    /// the rest of its clip and a new attack's on the side the feet are on now (another begins at once where they are in its sphere);
    /// walking, its way to where its sphere takes them in, `off` less its reach at their height, at its walk, then its wind-up on that side
    pub(crate) fn strike_in(
        &self,
        attack: Option<(f32, bool)>,
        left_now: bool,
        off: f32,
        reach: f32,
    ) -> f32 {
        let windup = self.clip(left_now).0.0;
        match attack {
            Some((t, left)) => {
                let ((from, to), length) = self.clip(left);
                if t <= to {
                    (from - t).max(0.0)
                } else {
                    (length - t).max(0.0) + windup
                }
            }
            None => (off - reach).max(0.0) / self.walk + windup,
        }
    }
}

/// How far the feet may go from where a lesser's way was found to before it is found again, units
const WAY_KEPT: f32 = 4.0;
/// How many frames into its window a lesser's bite lands, at most, where the feet are in its reach
/// at all
const LESSER_BITES_WITHIN: f32 = 2.0;
/// The player's body, an upright capsule
const PLAYER_RADIUS: f32 = 0.6;
/// The pace a lesser drops to after its strike, and the frames it takes to come back
const ATTACK_SLOW: f32 = 0.3;
const ATTACK_SLOW_FRAMES: f32 = 60.0;

/// How near the feet a lesser walks, flat: their body and its own
const LESSER_NEAR: f32 = 1.0;

impl LesserBite {
    /// Capsules: Chum 0.75 standing 0.2 ahead, Smallfry 0.5, Cohock 1.1
    pub fn of(kind: u8) -> Option<Self> {
        match kind {
            crate::world::KIND_CHUM => Some(Self {
                walk: 0.0768,
                ahead: 0.4,
                up: 0.782_316_9, // As it walks; it goes up and down as it bites
                radius: 1.1,
                right: ((15.0, 22.0), 60.0),
                left: ((15.0, 22.0), 60.0),
                body: 0.75,
                body_ahead: 0.2,
            }),
            crate::world::KIND_SMALLFRY => Some(Self {
                walk: 0.096,
                ahead: 0.32,
                up: 0.9,
                radius: 0.85,
                right: ((10.0, 15.0), 60.0),
                left: ((15.0, 20.0), 60.0),
                body: 0.5,
                body_ahead: 0.0,
            }),
            crate::world::KIND_COHOCK => Some(Self {
                walk: 0.0576,
                ahead: 1.8,
                up: COHOCK_ROOT + COHOCK_SPHERE_UP,
                radius: 1.3,
                right: ((43.0, 50.0), 79.0),
                left: ((57.0, 59.0), 100.0),
                body: 1.1,
                body_ahead: 0.0,
            }),
            _ => None,
        }
    }
}

/// Main's local mass for a side contact. The character navigator itself excludes other characters.
fn contact_mass(kind: u8, inward: bool, pushed: bool) -> f32 {
    let (mass, base, other) = match kind {
        crate::world::KIND_SMALLFRY => (10.0, 0.1, 0.5),
        crate::world::KIND_COHOCK => (100.0, 0.5, 4.0),
        _ => (100.0, 0.5, 1.0),
    };
    mass * if inward { base } else { 1.0 } * if pushed { other } else { 1.0 }
}

/// Walkers that overlap push each other apart, each by the other's weight. Off the mesh only the
/// one farther from the feet is held back.
fn separate_walkers(comers: &mut [Comer], q: [f32; 3], own: bool, law: bool) {
    let body = |c: &Comer| {
        let b = LesserBite::of(c.kind)?;
        Some((
            [
                c.pos[0] + c.fwd[0] * b.body_ahead,
                c.pos[2] + c.fwd[1] * b.body_ahead,
            ],
            b.body,
        ))
    };
    for i in 0..comers.len() {
        let (a, rest) = comers.split_at_mut(i + 1);
        let a = &mut a[i];
        if !a.exact || (own && a.rising) {
            continue;
        }
        let Some((mut ca, ra)) = body(a) else {
            continue;
        };
        for b in rest {
            let striking = law && (a.attack.is_some() || b.attack.is_some());
            if !b.exact || (own && b.rising) || (!striking && (a.pos[1] - b.pos[1]).abs() > 1.0) {
                continue;
            }
            let Some((cb, rb)) = body(b) else { continue };
            let (x, z) = (cb[0] - ca[0], cb[1] - ca[1]);
            let d2 = x * x + z * z;
            let apart = ra + rb;
            if d2 >= apart * apart {
                continue;
            }
            let apart = if striking {
                let (al, ah) = bite::segment(a.kind);
                let (bl, bh) = bite::segment(b.kind);
                let dy = (a.pos[1] + al - (b.pos[1] + bh))
                    .max(b.pos[1] + bl - (a.pos[1] + ah))
                    .max(0.0);
                if d2 + dy * dy >= apart * apart {
                    continue;
                }
                (apart * apart - dy * dy).sqrt()
            } else {
                apart
            };
            let d = d2.sqrt();
            if !own && (!striking || d <= 1e-4) {
                let u = if d > 1e-4 { [x / d, z / d] } else { [1.0, 0.0] };
                let front = flat(a.pos, q) <= flat(b.pos, q);
                for (k, j) in [(0, 0), (2, 1)] {
                    let push = (apart - d) * u[j];
                    if front {
                        b.pos[k] += push;
                    } else {
                        a.pos[k] -= push;
                        ca[j] -= push;
                    }
                }
                continue;
            }
            if d2 < 1e-8 {
                continue;
            }
            let along = |c: &Comer| c.vel.map_or(0.0, |v| v[0] * x + v[1] * z);
            let (ia, ib) = (along(a) > 0.0, along(b) < 0.0);
            let ma = contact_mass(a.kind, ia, ib);
            let mb = contact_mass(b.kind, ib, ia);
            let push = (apart - d) / (d * (ma + mb));
            for (k, j, u) in [(0, 0, x), (2, 1, z)] {
                let da = u * push * mb;
                a.pos[k] -= da;
                ca[j] -= da;
                b.pos[k] += u * push * ma;
            }
        }
    }
}

/// The heavy Main bodies that can meet a lesser. Hold the much heavier
/// boss in place. Airborne, absent and killed bodies do not block the walk.
fn separate_bosses(st: &mut State) {
    for b in &st.bosses_at {
        let r = match b.kind {
            crate::world::KIND_STEELHEAD => 1.6,
            crate::world::KIND_SCRAPPER | crate::world::KIND_BIG_SHOT => 1.2,
            crate::world::KIND_DRIZZLER => 1.3,
            _ => continue,
        };
        if b.came > st.t
            || st
                .boss_of(b.key)
                .is_some_and(|(_, left, dead)| left <= 0.0 || dead.is_some())
        {
            continue;
        }
        let p = st
            .comers
            .iter()
            .find(|c| c.kind == b.kind && c.record == b.key.0)
            .map_or(b.pos, |c| c.pos);
        for c in &mut st.comers {
            if !c.exact || c.rising || (p[1] - c.pos[1]).abs() > 1.0 {
                continue;
            }
            let Some(body) = LesserBite::of(c.kind) else {
                continue;
            };
            let x = c.pos[0] + c.fwd[0] * body.body_ahead - p[0];
            let z = c.pos[2] + c.fwd[1] * body.body_ahead - p[2];
            let d2 = x * x + z * z;
            let apart = r + body.body;
            if d2 < apart * apart && d2 > 1e-8 {
                let by = apart / d2.sqrt() - 1.0;
                c.pos[0] += x * by;
                c.pos[2] += z * by;
            }
        }
    }
}

/// How far ahead a Fish Stick's shots are worked out, frames: a look's most
const LOOK_AHEAD_FISH: i32 = 330;

std::thread_local! {
    /// An Eel's head's steps in this thread's looks: all, held where it was by its ground
    /// ([`Brain::eel_ground_left`]), and put back to what its ground leaves
    static EEL_HEAD_STEPS: core::cell::Cell<[u64; 3]> = const { core::cell::Cell::new([0; 3]) };
}

/// How an Eel's head finds its way: the navmesh's search, without the lessers' tables. How many
/// frames of a look go before an Eel's head's way is found again
const EEL_REPLAN: f32 = 90.0;
const EEL_RULES: crate::navtable::Rules = crate::navtable::Rules {
    table: false,
    flooded: true,
    links: true,
    large: false,
    partial: false,
};
/// How the game's Eel searches
const EEL_GAME_RULES: crate::navtable::Rules = crate::navtable::Rules {
    table: false,
    flooded: true,
    links: false,
    large: true,
    partial: true,
};

/// How near the feet an Eel's head by its boxes goes in the mind: its box's front on them, past
/// which the game's head pushes them on. Its head is [`danger::EEL_HEAD_AHEAD`] ahead of its actor,
/// and its box 2
const EEL_BOX_STOPS: f32 = 0.5;

/// Where the Eel's actor is in the rows
fn eel_actor_now(w: &World) -> Option<[f32; 3]> {
    w.foes
        .iter()
        .find(|s| s.alive() && s.raw.kind == crate::world::KIND_EEL)
        .map(|s| s.pos)
}

/// Where an Eel's actor is, behind its head in the mind
fn eel_actor(c: &Comer) -> [f32; 3] {
    [
        c.pos[0] - c.fwd[0] * danger::EEL_HEAD_AHEAD,
        c.pos[1],
        c.pos[2] - c.fwd[1] * danger::EEL_HEAD_AHEAD,
    ]
}

/// A hit of a Steel Eel's body by its box, in what a look foresaw
pub const EEL_BODY_HIT: u8 = 250;

/// Every point of an Eel's body on its head's trail, as far behind the head along it as the point
/// was along the body at the start, in one walk along it, by its place in
/// [`danger::EelNow::points`]
pub(crate) fn trailed_all(eel: &danger::EelNow, trail: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(eel.points.len());
    let mut behind = 0.0f32;
    let (mut k, mut from) = (0usize, 0.0f32);
    for (i, p) in eel.points.iter().enumerate() {
        if i > 0 {
            behind += flat(eel.points[i - 1], *p);
        }
        // On along the trail to the stretch this far behind its head
        while k + 1 < trail.len() && from + flat(trail[k], trail[k + 1]) < behind {
            from += flat(trail[k], trail[k + 1]);
            k += 1;
        }
        if k + 1 >= trail.len() {
            out.push(trail[trail.len() - 1]);
            continue;
        }
        let d = flat(trail[k], trail[k + 1]);
        let s = if d > 1e-4 { (behind - from) / d } else { 0.0 };
        out.push(core::array::from_fn(|j| {
            trail[k][j] + (trail[k + 1][j] - trail[k][j]) * s
        }));
    }
    out
}

std::thread_local! {
    /// The frames the last way out looked, and the way that lived
    static WAY_OUT_SEEN: core::cell::RefCell<(u32, Option<Vec<[f32; 2]>>)> =
        const { core::cell::RefCell::new((0, None)) };
    /// Of the last way out run whole ([`WAY_OUT_WHOLE`]) where none lived, the frames the longest
    /// lived and its way, flat (empty for staying): what the planner's choice goes on with where
    /// nothing lives
    static WAY_OUT_LONGEST: core::cell::RefCell<Option<(u32, Vec<[f32; 2]>)>> =
        const { core::cell::RefCell::new(None) };
}

/// A lesser's follower's radius, the same for Chum, Cohock and Smallfry
const LESSER_FOLLOWER: f32 = 1.0;
/// How near a point of its cached route, in space, a lesser goes on to the next
const LESSER_REACHES: f32 = 2.0;
/// How many frames a lesser's heading by its corridor and the slope under it are kept in the mind,
/// for its cost
const LESSER_HEADING_FOR: i32 = 4;

/// Keep movement and separation on the same model, including in a look without a mesh.
fn own_lesser_way(stage: u8) -> bool {
    crate::navtable::loaded(stage).is_some()
}

/// A Steel Eel's search's corridor from its actor to a place
fn eel_corridor_to(
    t: &crate::navtable::NavTable,
    actor: [f32; 3],
    to: [f32; 3],
    tide: u8,
) -> Option<crate::navtable::Corridor> {
    t.corridor_between(
        t.clear_at(actor, EEL_CORNER)?,
        t.clear_at(to, EEL_CORNER)?,
        tide,
        EEL_GAME_RULES,
        EEL_CORNER,
    )
}

/// Why a Steel Eel's head has no lead on a place
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoLead {
    /// The place has no ground of the mesh under it as the chasers' point's query finds it, or none clear of the border near that
    OffTheMesh,
    /// Its face is one the Eel's search does not get to from where its actor is: by no way it takes
    Unreached,
}

/// A Steel Eel's search from its actor to every face of the stage's mesh, by the game's rules for it ([`EEL_GAME_RULES`]: no Step, no face
/// that is closed to large ones, flooded faces at their cost) from the place its search starts from ([`NavTable::clear_at`] at its radius),
/// for the frames its head takes to many places in one go
///
/// [`NavTable::clear_at`]: crate::navtable::NavTable::clear_at
#[derive(Clone, Debug)]
pub struct EelFlood {
    flood: crate::navtable::Flood,
}

impl EelFlood {
    /// From an Eel's actor at a tide: none where the actor has no clear place on the mesh
    pub fn new(t: &crate::navtable::NavTable, actor: [f32; 3], tide: u8) -> Option<Self> {
        let start = t.clear_at(actor, EEL_CORNER)?;
        Some(EelFlood {
            flood: t.flood(start, tide, EEL_GAME_RULES, f32::MAX),
        })
    }

    /// The way to a place on the face it is on ([`crate::navtable::NavTable::face_at`]), not where the chasers' point would have the feet
    /// there: for places the feet are not at yet
    pub fn way_on_face(
        &self,
        t: &crate::navtable::NavTable,
        at: [f32; 3],
    ) -> Result<(Vec<[f32; 3]>, f32), NoLead> {
        let goal = t.face_at(at).ok_or(NoLead::OffTheMesh)?;
        self.flood.way_to(t, goal).ok_or(NoLead::Unreached)
    }

    /// Where its search starts: its actor's clear place
    pub fn start(&self) -> [f32; 3] {
        self.flood.start().1
    }
}

/// How often a Steel Eel takes a new destination, the feet where they were, simulation frames, and
/// on which: those a multiple of it
pub(crate) const EEL_ASKS_EVERY: i32 = 11;

/// How long since a lesser last took a new destination, an estimate from how long it has walked: the rows do not say
pub(crate) fn lesser_ask_age(age: f32) -> i32 {
    (age.round() as i32).saturating_sub(1).max(0) % 120 % EEL_ASKS_EVERY
}

/// How many frames before the frame it is taken on the feet a Steel Eel's destination is
const EEL_ASKS_FEET_BEFORE: i32 = 1;

/// A Steel Eel's head a frame on: along its facing at a speed (units a second), slower the more it is turned from its way, its wave beside
/// it where it has one, its height the mesh's, and its facing turned toward the way asked
fn eel_frame(t: Option<&crate::navtable::NavTable>, c: &mut Comer, to: [f32; 2], speed: f32) {
    let a = danger::EEL_HEAD_AHEAD;
    let actor = eel_actor(c);
    let pace = eel_turned_pace(c.fwd[0] * to[0] + c.fwd[1] * to[1]);
    let v = EEL_MOVE.step(c.vel.unwrap_or([0.0; 2]), c.fwd, speed * pace);
    let (x, z) = (actor[0] + v[0] / 60.0, actor[2] + v[1] / 60.0);
    let y = t.map_or(actor[1], |t| Brain::eel_ground_y(t, x, z, actor[1]));
    c.vel = Some(v);
    (c.fwd, c.omega) = EEL_TURN.step(c.fwd, c.omega, to);
    c.pos = [x + c.fwd[0] * a, y, z + c.fwd[1] * a];
}

/// The last frame at or before `sim` on which a Steel Eel takes a destination ([`EEL_ASKS_EVERY`])
fn eel_asked_at(sim: i32) -> i32 {
    sim - sim.rem_euclid(EEL_ASKS_EVERY)
}

/// How a character moves: its speed and its rates of speeding up and slowing down, units a second and a second squared
#[derive(Clone, Copy, Debug)]
struct MoveLaw {
    acc: f32,
    ctrl: f32,
}

impl MoveLaw {
    /// One frame of the law's position-goal branch on the flat: the velocity `v`, units a second,
    /// split along the request `n` (a unit vector) and across it
    fn step(&self, v: [f32; 2], n: [f32; 2], speed: f32) -> [f32; 2] {
        const DT: f32 = 1.0 / 60.0;
        let toward = v[0] * n[0] + v[1] * n[1];
        let mut side = [v[0] - n[0] * toward, v[1] - n[1] * toward];
        let next = if toward < 0.0 {
            (toward + self.ctrl * DT).min(speed)
        } else {
            let a = if toward > speed { self.ctrl } else { self.acc };
            if toward >= speed {
                (toward - a * DT).max(speed)
            } else {
                (toward + a * DT).min(speed)
            }
        };
        let (across, step) = (side[0].hyp(side[1]), self.ctrl * DT);
        if across > 0.0 {
            let k = if across - step > 0.0 {
                (across - step) / across
            } else {
                0.0
            };
            side = [side[0] * k, side[1] * k];
        }
        [n[0] * next + side[0], n[1] * next + side[1]]
    }
}

/// A Steel Eel's translation law
const EEL_MOVE: MoveLaw = MoveLaw {
    acc: 21.6,
    ctrl: 90.0,
};

/// How a character turns: its speed and its rates of speeding up and slowing down, radians a second and a second squared
#[derive(Clone, Copy, Debug)]
struct TurnLaw {
    speed: f32,
    acc: f32,
    dec: f32,
    ctrl: f32,
}

impl TurnLaw {
    const fn degrees(speed: f32, acc: f32, dec: f32, ctrl: f32) -> Self {
        let r = core::f32::consts::PI / 180.0;
        Self {
            speed: speed * r,
            acc: acc * r,
            dec: dec * r,
            ctrl: ctrl * r,
        }
    }

    /// One frame of the law on flat, upright ground, yaw alone: the angular velocity `omega`,
    /// radians a second, toward the error at `ctrl` up to `speed` (`acc` above it), braked to stop
    /// on the asked facing when what stopping takes passes `dec`, and never past the facing in a
    /// frame; the facing turned by it
    ///
    /// The frame's order is the rows': the facing turns by the turn it had, then the turn is
    /// updated from the facing so turned
    fn step(&self, fwd: [f32; 2], omega: f32, to: [f32; 2]) -> ([f32; 2], f32) {
        let fwd = turned(fwd, omega);
        (fwd, self.rate(fwd, omega, to))
    }

    /// The law's new turn, radians a second, from the facing as it is, the turn it had and the facing asked for
    fn rate(&self, fwd: [f32; 2], omega: f32, to: [f32; 2]) -> f32 {
        const DT: f32 = 1.0 / 60.0;
        let error = (fwd[0] * to[1] - fwd[1] * to[0]).atan2(fwd[0] * to[0] + fwd[1] * to[1]);
        let remaining = error.abs();
        if remaining <= 1e-6 {
            // No error: what it turns is all to one side of it, and damped
            let (side, step) = (omega.abs(), self.ctrl * DT);
            if side > step && step != 0.0 {
                omega * (side - step) / side
            } else {
                0.0
            }
        } else {
            let n = error.signum();
            let toward = omega * n;
            let magnitude = omega.abs();
            let mut next = None;
            if toward > 0.0 && self.dec != 0.0 && magnitude > 0.0 {
                let inv = 1.0 / DT;
                // What stops it over what is left, at most all of it in this frame
                let required = magnitude * (magnitude / (2.0 * remaining)).min(inv);
                if required > self.dec {
                    next = Some((toward - required * DT).max(0.0));
                }
            }
            let v = next.unwrap_or_else(|| {
                let a = if magnitude > self.speed {
                    self.acc
                } else {
                    self.ctrl
                };
                let v = if a * DT == 0.0 {
                    self.speed
                } else if toward < self.speed {
                    (toward + a * DT).min(self.speed)
                } else {
                    (toward - a * DT).max(self.speed)
                };
                v.min(remaining / DT)
            });
            n * v
        }
    }
}

/// A flat facing turned by a turn, radians a second, over a frame (left positive, x to z)
fn turned(fwd: [f32; 2], omega: f32) -> [f32; 2] {
    const DT: f32 = 1.0 / 60.0;
    let (sn, cs) = (omega * DT).sin_cos();
    [fwd[0] * cs - fwd[1] * sn, fwd[0] * sn + fwd[1] * cs]
}

/// A lesser Salmonid's turning law
const LESSER_TURN_LAW: TurnLaw = TurnLaw::degrees(900.0, 360.0, 360.0, 3000.0);

/// How a Steel Eel turns
const EEL_TURN: TurnLaw = TurnLaw::degrees(210.0, 300.0, 300.0, 3000.0);

/// Whether the feet at `q` are in reach of an Eel's head
fn eel_head_touches(c: &Comer, q: [f32; 3], reach: f32) -> bool {
    let actor = eel_actor(c);
    danger::head_touches(q, &danger::eel_head_frame(actor, c.fwd), reach)
}

/// Whether a Steel Eel's head begins to hurt the feet at a frame of the look: its box on them,
/// judged within its envelope at this age, once as a touch begins
fn eel_touches(c: &mut Comer, q: [f32; 3], sent: &mut Option<i32>, at: i32) -> bool {
    let touch = eel_head_touches(c, q, envelope(crate::world::KIND_EEL, at as f32));
    let begins = touch && sent.is_none_or(|t| at - t >= EEL_SENDER_FRAMES);
    if begins {
        *sent = Some(at);
    }
    c.touching = touch;
    begins
}

/// The frames an Eel's parts go out of the world one after another in its Die, tail first: its head
/// more than 14 of these after it begins, `Body i` more than `13 - i`
const EEL_DEAD_STEP: i32 = 5;
const EEL_DEAD_HEAD: i32 = 14 * EEL_DEAD_STEP;
const EEL_DEAD_BODY: i32 = 13 * EEL_DEAD_STEP;

/// Radians a frame
const DYING_TURN: f32 = 1.6 * core::f32::consts::PI / 180.0;

/// A dying Eel's actor and its way some frames after its last: `now` and `was` since the kill
fn dies_on(at: [f32; 3], way: [f32; 2], q: [f32; 3], was: f32, now: f32) -> ([f32; 3], [f32; 2]) {
    let want = toward(at, q);
    let off = (way[0] * want[1] - way[1] * want[0]).atan2(way[0] * want[0] + way[1] * want[1]);
    let most = DYING_TURN * (now - was).max(0.0);
    let (sin, cos) = off.clamp(-most, most).sin_cos();
    let way = [way[0] * cos - way[1] * sin, way[0] * sin + way[1] * cos];
    let on = danger::eel_slid(now) - danger::eel_slid(was);
    ([at[0] + way[0] * on, at[1], at[2] + way[1] * on], way)
}

/// An Eel dying at a look's start as [`State::eel_died`] has one the look killed: where its actor
/// was at its kill along its way, its way toward the feet, and its kill's frame before the look's
/// first; none where an Eel lives, whose look is its own
fn eel_dying_now(
    w: &World,
    fc: &Forecast,
    motion: &mut Option<Box<dying::Motion>>,
) -> Option<([f32; 3], [f32; 2], i32)> {
    if fc.eel.is_some() {
        return None;
    }
    let s = w.foes.iter().find(|s| {
        s.raw.kind == crate::world::KIND_EEL
            && !s.alive()
            && s.raw.behaviour_state == danger::EEL_DYING
            && s.raw.state_time.is_finite()
            && s.raw.state_time < EEL_DEAD_HEAD as f32
    })?;
    let since = s.raw.state_time.max(0.0);
    *motion = dying::Motion::from_row(&s.raw);
    let f = [s.raw.forward[0], s.raw.forward[2]];
    let long = f[0].hyp(f[1]).max(1e-3);
    Some((s.pos, f.map(|x| x / long), -(since.round() as i32)))
}

/// How far down the ground is gone down to with the feet on it, less the step's own length
const FOLLOW_DOWN: f32 = 0.5;
/// Frames after a shot before ZL has the squid
const SQUID_AFTER_SHOT: f32 = 5.0;
/// Frames after a shot the steering's fast branch is on
const STEER_SHOT_FRAMES: f32 = 20.0;

/// How near what it asked for, in space, a Steel Eel's way there ends, and it goes straight on
/// along its facing till it asks again
const EEL_REACHES: f32 = 2.0;

/// What the feet stand on as the chasers' point tells it in a run ([`crate::navtable::Support`]): in the air, held on a wall, and on a Fish
/// Stick's top or come off it through the air (`was` the run's before)
fn feet_support(brain: &Brain, st: &State, q: [f32; 3]) -> crate::navtable::Support {
    let air = st.in_air;
    let wall = st.wall_hold.is_some() || st.on_face.is_some();
    let on_top = !air && brain.top_under(q).is_some();
    crate::navtable::Support {
        air,
        wall,
        out: st.on_face.unwrap_or_default(),
        dynamic: crate::navtable::Support::on_body(st.eel_body, air, wall, on_top),
    }
}

/// A Steel Eel's head with no target goes on along its facing at its walk
fn eel_waits(t: &crate::navtable::NavTable, c: &mut Comer, frames: i32) {
    let a = danger::EEL_HEAD_AHEAD;
    for _ in 0..frames.max(0) {
        let actor = eel_actor(c);
        let (x, z) = (
            actor[0] + c.fwd[0] * EEL_WALK,
            actor[2] + c.fwd[1] * EEL_WALK,
        );
        let y = Brain::eel_ground_y(t, x, z, actor[1]);
        c.pos = [x + c.fwd[0] * a, y, z + c.fwd[1] * a];
    }
    c.omega = 0.0;
}

/// A Steel Eel's walk, units a frame
const EEL_WALK: f32 = 0.096 * 0.9;
/// Its walk turned away from its way, by how far
fn eel_turned_pace(d: f32) -> f32 {
    if d < 0.0 {
        (d + 1.0).mul_add(0.5, 1.0 - 0.5)
    } else {
        1.0
    }
}
/// How near the corner of its way an Eel's head goes on to the next: its way's character's radius,
/// 1.2; what the game's own path follower does at a corner is not read
const EEL_CORNER: f32 = 1.2;

/// The frames ago of the two poses of its actor a Steel Eel's body's point `i` is between
fn eel_body_ages(i: usize) -> (i32, i32) {
    if i == 0 {
        (0, 30)
    } else {
        let i = i as i32;
        (10 + 20 * i, 30 + 20 * i)
    }
}

/// Where an Eel's actor was at a frame of the look, by its ring ([`State::eel_ring`]); before the
/// look, through the points its body had at the start, each at the middle of its two poses' ages,
/// as for a body going straight at an even pace
fn eel_actor_at(e: &danger::EelNow, ring: &[(i32, [f32; 3])], f: i32) -> [f32; 3] {
    let lerp = |a: (f32, [f32; 3]), b: (f32, [f32; 3]), t: f32| -> [f32; 3] {
        let k = if (b.0 - a.0).abs() > 1e-4 {
            ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        core::array::from_fn(|j| a.1[j] + (b.1[j] - a.1[j]) * k)
    };
    let t = f as f32;
    if f >= 0 {
        let k = ring.partition_point(|r| r.0 <= f);
        return match (k.checked_sub(1).map(|i| ring[i]), ring.get(k)) {
            (Some(a), Some(b)) => lerp((a.0 as f32, a.1), (b.0 as f32, b.1), t),
            (Some(a), None) => a.1,
            (None, _) => ring[0].1,
        };
    }
    // Back through the body's points at the start: `Body i` at the middle of its ages
    let mut last = (0.0f32, ring[0].1);
    for (i, p) in e.points.iter().skip(1).enumerate() {
        let (a, b) = eel_body_ages(i);
        let knot = (-((a + b) as f32) / 2.0, *p);
        if t >= knot.0 {
            return lerp(last, knot, t);
        }
        last = knot;
    }
    last.1
}

/// Every point of an Eel's body now on its pose ring, as [`danger::EelNow::points`] has them
fn ringed_all(
    e: &danger::EelNow,
    ring: &[(i32, [f32; 3])],
    head: [f32; 3],
    t: i32,
) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(e.points.len());
    out.push(head);
    // A point's older pose is the next one's newer where their ages meet ([`eel_body_ages`]): worked out once
    let mut older: Option<(i32, [f32; 3])> = None;
    for i in 0..e.points.len().saturating_sub(1) {
        let (a, b) = eel_body_ages(i);
        let p = match older {
            Some((age, at)) if age == a => at,
            _ => eel_actor_at(e, ring, t - a),
        };
        let q = eel_actor_at(e, ring, t - b);
        older = Some((b, q));
        out.push(core::array::from_fn(|j| (p[j] + q[j]) / 2.0));
    }
    out
}

/// An Eel's body now in a look, where it has an Eel: [`eel_body_now`]
fn eel_body(look: &Look, st: &State) -> Option<Vec<[f32; 3]>> {
    eel_of(look, st).and_then(|e| eel_body_now(e, st))
}

/// A Steel Eel's head and body boxes where a run has its body at its frame
/// ([`crate::shot::eel_solids`] over [`eel_body`], as `fly_given` spends shots on them), the rows'
/// own head box at the run's start and the start's points where the run has none of its own; none
/// without an Eel or once its body is gone
fn eel_solids_in(look: &Look, st: &State) -> Vec<crate::shot::Solid> {
    let Some(e) = eel_of(look, st) else {
        return Vec::new();
    };
    match eel_body(look, st) {
        Some(points) if points.len() >= 2 => crate::shot::eel_solids(&points),
        Some(_) => Vec::new(),
        None if e.points.len() >= 2 => crate::shot::eel_solids(&e.points),
        None => Vec::new(),
    }
}

/// Whether a Steel Eel's boxes stand in the gun's straight line from feet at a place to a target's
/// middle short of the target itself: a target behind the head or the body is none the gun can be
/// on, as the shots at it are spent on them
fn eel_in_line(solids: &[crate::shot::Solid], q: [f32; 3], point: [f32; 3], radius: f32) -> bool {
    crate::shot::solids_in_line([q[0], q[1] + gun::MUZZLE_UP, q[2]], point, radius, solids)
}

/// The Steel Eel a run has, in the forecast's model of one: the look's own, or one come out in the run ([`State::eel_new`])
fn eel_of<'a>(look: &'a Look, st: &'a State) -> Option<&'a danger::EelNow> {
    look.fc.eel.as_ref().or(st.eel_new.as_ref())
}

/// A Steel Eel's driver as it comes out: behind its actor along its facing, and over it
const EEL_DRIVER_BEHIND_AT_FIRST: f32 = 1.25;
const EEL_DRIVER_UP_AT_FIRST: f32 = 1.5;
/// Its driver's HP as it comes out
const EEL_HP_AT_FIRST: i32 = 5000;
/// Frames it rises for from its first row alive before its chase
const EEL_RISES: f32 = 2.0;

/// A Steel Eel come out of the game's spawner at a frame of a run, as the mind models one: its
/// actor at its point facing as the point does, its head [`danger::EEL_HEAD_AHEAD`] ahead of it on
/// its ground, its 13 body points at the point and its driver over and behind it as on its first
/// row alive, rising for [`EEL_RISES`] frames before its chase, its tail still for
/// [`danger::EEL_TAIL_STILL`] frames of the chase (`t` the run's frame it comes out at); its way
/// asked for on its clock's next frame
fn fresh_eel(at: [f32; 3], fwd: [f32; 2], t: i32) -> (Comer, danger::EelNow) {
    let a = danger::EEL_HEAD_AHEAD;
    let head = [at[0] + fwd[0] * a, at[1], at[2] + fwd[1] * a];
    let behind = EEL_DRIVER_BEHIND_AT_FIRST;
    let driver = [
        at[0] - fwd[0] * behind,
        at[1] + EEL_DRIVER_UP_AT_FIRST,
        at[2] - fwd[1] * behind,
    ];
    let eel = danger::EelNow {
        points: core::iter::once(head)
            .chain(core::iter::repeat_n(at, danger::EEL_BODIES))
            .collect(),
        driver: Some(driver),
        hp: EEL_HP_AT_FIRST,
        still: t as f32 + EEL_RISES + danger::EEL_TAIL_STILL,
    };
    let c = Comer {
        track: track::Track::default(),
        track_from: [0.; 3],
        kind: crate::world::KIND_EEL,
        record: 0,
        pos: head,
        speed: EEL_SPEED,
        reach: EEL_HEAD_RADIUS,
        windup: EEL_BITE_WINDUP,
        bite: EEL_BITE,
        lunge: 0.0,
        hp: f32::INFINITY,
        hp_at_first: 1.0,
        biting: None,
        ram_after: 0,
        life: lives::Chase::default(),
        rest: EEL_RISES,
        ramp: false,
        rising: false,
        under: 0.0,
        under_wall: 0.0,
        roar: 0.0,
        charge: 0.0,
        leap: 0.0,
        at_foot: None,
        log: None,
        exact: false,
        attack: None,
        attack_left: false,
        attack_hit: false,
        dying: false,
        slow: None,
        fwd,
        touching: false,
        omega: 0.0,
        vel: None,
        way: None,
        corridor: None,
        asked: None,
        way_face: None,
        slope: 1.0,
        odds: None,
        way_t: t as f32,
    };
    (c, eel)
}

/// A boss of a run but the Steel Eel, which the run has among its comers: its key in the rows (a
/// run's own record from [`SPAWNED_BOSSES`] for one its director made), its kind, where it is (NaN
/// where it came out at a place not known) and its flat facing, and the frame of the run it came
/// out alive at
#[derive(Clone, Copy, Debug)]
pub struct BossAt {
    pub key: (u16, u16),
    pub kind: u8,
    pub pos: [f32; 3],
    pub fwd: [f32; 2],
    pub came: i32,
    /// How it moves: held without the part
    pub law: crate::bosslaw::Law,
    /// A Fish Stick's chosen post and its facing there, from the stage's placement.
    landing: Option<([f32; 3], [f32; 2])>,
}

impl BossAt {
    /// Receivers at birth. Unknown placement or no law of the vulnerable part: no target.
    pub(crate) fn receivers(&self) -> Option<(usize, i32)> {
        use crate::world::*;
        if !finite(self.pos) {
            return None;
        }
        match self.kind {
            KIND_PILLAR if self.landing.is_some() => {
                Some((gameplay_data::state::WEAK_POINTS, crate::fishlaw::HP))
            }
            KIND_STINGER => Some((crate::beam::POTS, crate::beam::POT_HP)),
            KIND_FLIPPER => Some((1, crate::goals::FLIPPER_HP)),
            KIND_LID => Some((1, 5000)),
            KIND_SNATCHER => Some((1, 1000)),
            k => lives::receivers(k),
        }
    }
}

/// The records a run gives the bosses its director makes, up from this
const SPAWNED_BOSSES: u16 = 61_000;

/// The director's Eel is kept among the comers, outside the BossAt list.
pub(crate) const SPAWNED_EEL: (u16, u16) = (SPAWNED_BOSSES - 1, 0);

/// An offline row can already contain actors made by an earlier run of the spawner. Continue after
/// the living lessers. The pending ones are in arrival order and will acquire HP under those same
/// records. A BossAt can have no HP even after arrival, so reserve all of its records.
fn spawn_bases(w: &World) -> (u16, u16) {
    let mut lesser = SPAWNED_RECORDS;
    let mut pending = None;
    let mut boss = SPAWNED_BOSSES;
    for s in &w.foes {
        let (record, activation) = s.key();
        if record < SPAWNED_RECORDS || activation != 0 {
            continue;
        }
        if record < SPAWNED_EEL.0 {
            if s.alive() {
                lesser = lesser.max(record + 1);
            } else {
                pending = Some(record.min(pending.unwrap_or(record)));
            }
        } else if (SPAWNED_BOSSES..u16::MAX - 1).contains(&record) {
            boss = boss.max(record + 1);
        }
    }
    (lesser.max(pending.unwrap_or(lesser)), boss)
}

/// A golden egg's state while it falls from where it dropped, and the frames it falls for before it
/// lies settled (`Wait`, 5)
pub(crate) const EGG_DROPPING: u8 = 1;
pub(crate) const EGG_DROP_FRAMES: i32 = 100;

/// Whether the run has a golden egg lying that no Snatcher is on, for the Snatchers' maker: the
/// look's eggs lying and the run's drops, those not taken, in that order; each Snatcher, the row's
/// and those the run made, taken to be on the egg nearest it, its egg reserved and its place a
/// cached target; true with none on any, else where the last egg not reserved lies farther than
/// [`crate::spawner::SNATCHER_RADIUS`] from every one. The golden eggs a run has lying settled by
/// the frame it is at: the look's and the run's drops not taken, a falling one not yet
/// ([`Look::egg_settle`])
fn settled_eggs(look: &Look, st: &State) -> Vec<[f32; 3]> {
    look.eggs
        .iter()
        .chain(st.drops.iter())
        .enumerate()
        .filter(|(k, _)| *k >= 32 || st.taken & (1 << k) == 0)
        .filter(|(k, _)| look.egg_settle.get(*k).is_none_or(|s| *s <= st.t))
        .map(|(_, e)| *e)
        .collect()
}

fn eggs_free_of_snatchers(look: &Look, st: &State) -> bool {
    let eggs = settled_eggs(look, st);
    if eggs.is_empty() {
        return false;
    }
    // The row's alive are on the egg nearest them; those the director has made in the pool or in the run, on the one it made each for, the
    // last in the eggs' order that is free as they are made one after the other (all of them on the egg nearest the place they come out at,
    // there was a free one always, and a Snatcher every 30 ticks)
    let mut targets: Vec<usize> = look
        .w
        .foes
        .iter()
        .filter(|s| s.raw.kind == crate::world::KIND_SNATCHER && s.alive())
        .map(|s| (s.pos, st.bosses_at.iter().find(|b| b.key == s.key())))
        .filter(|(_, b)| b.is_none_or(|b| on_an_egg(st, b)))
        .filter_map(|(at, b)| {
            let at = b.map_or(at, |b| b.pos);
            let off = |k: &usize| dist(eggs[*k], at);
            (0..eggs.len()).min_by(|a, b| off(a).total_cmp(&off(b)))
        })
        .collect();
    let free = |targets: &[usize]| {
        (0..eggs.len())
            .rev()
            .find(|k| !targets.contains(k))
            .filter(|k| {
                targets
                    .iter()
                    .all(|t| dist(eggs[*k], eggs[*t]) > crate::spawner::SNATCHER_RADIUS)
            })
    };
    let coming = st.spawner.as_ref().map_or(0, |sp| {
        sp.coming
            .iter()
            .filter(|b| b.kind == crate::world::KIND_SNATCHER)
            .count()
    });
    let out = st
        .bosses_at
        .iter()
        .filter(|b| b.came > 0 && b.kind == crate::world::KIND_SNATCHER && on_an_egg(st, b))
        .count();
    for _ in 0..coming + out {
        match free(&targets) {
            Some(k) => targets.push(k),
            None => return false,
        }
    }
    free(&targets).is_some()
}

/// Whether a Snatcher of the run is on an egg that lies: alive, and not off with it
fn on_an_egg(st: &State, b: &BossAt) -> bool {
    use crate::bosslaw::{Law, SNATCH_DOWN, SNATCH_MOVE, SNATCH_PICKUP};
    st.boss_of(b.key).is_none_or(|x| x.2.is_none())
        && match b.law {
            Law::Snatcher(s) => matches!(s.state, SNATCH_MOVE | SNATCH_DOWN | SNATCH_PICKUP),
            _ => finite(b.pos),
        }
}

/// A boss of the run's wave comes out alive at its frame `t`: on the run's boss log and among its bosses ([`BossAt`]) by its law from
/// there ([`Brain::law_of_arrival`]), a Fish Stick on its way to a post; a Steel Eel where the run has none, among what comes
fn boss_comes(brain: &Brain, look: &Look, st: &mut State, t: i32, b: crate::spawner::Coming) {
    let (at, fwd) = b.place;
    if b.kind != crate::world::KIND_EEL {
        let record = look.first_boss.saturating_add(st.bosses_at.len() as u16);
        let law = brain.law_of_arrival(look, st, b.kind, at);
        let near = |p: [f32; 3], q: [f32; 3]| (p[0] - q[0]).hypot(p[2] - q[2]) < 2.0;
        let landing = (b.kind == crate::world::KIND_PILLAR)
            .then(|| {
                let bosses = &st.bosses_at;
                let taken = |p: [f32; 3]| {
                    look.w.foes.iter().any(|f| {
                        f.raw.kind == crate::world::KIND_PILLAR
                            && near(crate::tactics::landing_of(f).unwrap_or(f.pos), p)
                    }) || bosses
                        .iter()
                        .any(|b| b.landing.is_some_and(|l| near(l.0, p)))
                };
                st.spawner.as_mut()?.post(at, taken)
            })
            .flatten();
        if st.paint_run.is_some()
            && let Some((axis, facing)) = landing
        {
            st.stick_paint = Some(boss_paint::Arrival::new(
                (record, 0),
                t,
                axis,
                facing,
                st.stick_paint.take(),
            ));
        }
        st.bosses_at.push(BossAt {
            landing,
            key: (record, 0),
            kind: b.kind,
            pos: at,
            fwd,
            came: t,
            law,
        });
        brain.life_begins(st, (record, 0), b.kind, at);
        if let Some(p) = st.bosses_at.last().and_then(parts::Parts::born) {
            st.parts.push(p);
        }
        st.boss_log.push((t, b.kind, at));
        return;
    }
    if eel_of(look, st).is_some()
        || st.eel_died.is_some()
        || st.comers.iter().any(|c| c.kind == crate::world::KIND_EEL)
    {
        return;
    }
    let (mut c, eel) = fresh_eel(at, fwd, t);
    c.record = SPAWNED_EEL.0;
    st.parts.push(parts::Parts::eel(eel.hp));
    st.comers.push(c);
    st.eel_ring = vec![(t, at)];
    st.eel_new = Some(eel);
    st.boss_log.push((t, b.kind, at));
}

/// The salvos of a row's looks of a horizon ([`Brain::salvos_for`]), and what they were worked out for: the row's frame, its towers and
/// Stingers ([`crate::beam::Towers::fingerprint`]) and the horizon
pub(crate) struct KeptSalvos {
    f: u64,
    print: u64,
    horizon: i32,
    salvos: alloc::sync::Arc<Vec<crate::beam::Salvo>>,
}

thread_local! {
    /// The lessers the hands know nothing of
    static HIDDEN: std::cell::RefCell<Vec<u16>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn hidden(record: u16) -> bool {
    HIDDEN.with(|h| h.borrow().contains(&record))
}

/// Where the feet go for the eggs that lie, by the stage's roads: to the one whose turn now has them all home soonest, each worth the less the
/// later it is home, straight where the line to it is free
fn egg_by_road(
    r: &crate::nav::Roads,
    nav: &crate::nav::Nav,
    eggs: &[[f32; 3]],
    q: [f32; 3],
    basket: Option<[f32; 3]>,
) -> Option<[f32; 3]> {
    /// An egg's worth falls by e in so many frames
    const FADES: f32 = 480.0;
    /// Of a round trip, taking it and putting it in
    const HANDS: f32 = 33.0;
    let i = r.place(nav, q)?;
    let homes = r.homes(basket?)?;
    let ways: Vec<([f32; 3], usize, f32, f32)> = eggs
        .iter()
        .filter_map(|e| {
            let j = r
                .place(nav, *e)
                .filter(|j| (r.at[*j][1] - e[1]).abs() < 2.0)?;
            Some((*e, j, r.frames(i, j)?, homes[j].1)).filter(|w| w.3.is_finite())
        })
        .collect();
    let mut by_home: Vec<f32> = ways.iter().map(|w| w.3).collect();
    by_home.sort_by(f32::total_cmp);
    let comes_to = |w: &([f32; 3], usize, f32, f32)| {
        let mut t = w.2 + w.3 + HANDS;
        let mut sum = (-t / FADES).exp();
        let mut own = true;
        for h in &by_home {
            if own && *h == w.3 {
                own = false;
                continue;
            }
            t += 2.0 * h + HANDS;
            sum += (-t / FADES).exp();
        }
        sum
    };
    let (e, j, ..) = ways
        .iter()
        .max_by(|a, b| comes_to(a).total_cmp(&comes_to(b)))?;
    Some(if i == *j || flat(q, *e) < 1.5 || nav.walk_clear(q, *e) {
        *e
    } else {
        r.next(i, *j)
    })
}

impl Brain {
    /// The Stingers' salvos a look of `horizon` updates has, worked out once a row and horizon: those in their Search or Shot
    /// ([`crate::beam::Towers::salvos`]) and those of Stingers on their way to a tower point ([`crate::beam::on_its_way`])
    pub(crate) fn salvos_for(
        &self,
        w: &World,
        horizon: i32,
    ) -> alloc::sync::Arc<Vec<crate::beam::Salvo>> {
        let print = self.towers.fingerprint(w);
        let mut now = self.salvos_now.borrow_mut();
        now.retain(|k| (k.f, k.print) == (w.f, print));
        if let Some(kept) = now.iter().find(|k| k.horizon == horizon) {
            return kept.salvos.clone();
        }
        let mut salvos = self.towers.salvos(w, horizon);
        salvos.extend(self.stingers_coming(w, horizon));
        salvos.truncate(crate::beam::SALVOS);
        let salvos = alloc::sync::Arc::new(salvos);
        now.push(KeptSalvos {
            f: w.f,
            print,
            horizon,
            salvos: salvos.clone(),
        });
        salvos
    }

    /// The salvos within `horizon` updates of the Stingers alive that have not come to their Search, on the tower point each goes to
    fn stingers_coming(&self, w: &World, horizon: i32) -> Vec<crate::beam::Salvo> {
        let towers = self.towers_at(w);
        if towers.is_empty() {
            return Vec::new();
        }
        let (lessers, occupied) = self.stinger_places(w);
        let ground = |p: [f32; 3]| self.boss_ground(p);
        w.foes
            .iter()
            .filter_map(|s| crate::beam::on_its_way(s, &towers, &occupied, &lessers, &ground))
            .filter_map(|c| c.salvo(horizon))
            .collect()
    }
}

/// An Eel's body now in the look: on its pose ring, or its head's trail; none while it stays where it was
fn eel_body_now(e: &danger::EelNow, st: &State) -> Option<Vec<[f32; 3]>> {
    if st.eel_dying_for().is_some_and(|t| t > EEL_DEAD_BODY) {
        return Some(Vec::new());
    }
    if !st.eel_ring.is_empty() {
        let head = st
            .comers
            .iter()
            .find(|c| c.kind == crate::world::KIND_EEL)
            .map_or(e.head(), |c| c.pos);
        return Some(ringed_all(e, &st.eel_ring, head, st.t));
    }
    (st.eel_trail.len() >= 2).then(|| trailed_all(e, &st.eel_trail))
}

/// The same pose for an Eel that the spawner made after the start.
fn eel_pose(e: &danger::EelNow, st: &State) -> Option<(danger::EelNow, [f32; 3])> {
    if st.eel_died.is_some() || e.points.len() < 2 {
        return None;
    }
    let c = st
        .comers
        .iter()
        .find(|c| c.kind == crate::world::KIND_EEL)?;
    let points = eel_body_now(e, st)
        .filter(|b| b.len() >= 2)
        .unwrap_or_else(|| e.points.clone());
    let n = points.len();
    let (tail, before) = (points[n - 1], points[n - 2]);
    let driver = e.driver.map(|d| {
        let behind = flat(d, e.tail());
        let way = toward(before, tail);
        [
            tail[0] + way[0] * behind,
            tail[1] + (d[1] - e.tail()[1]),
            tail[2] + way[1] * behind,
        ]
    });
    Some((
        danger::EelNow {
            points,
            driver,
            hp: e.hp,
            still: (e.still - st.t as f32).max(0.0),
        },
        eel_actor(c),
    ))
}

/// Where a plan has got to
#[derive(Clone)]
struct State {
    t: i32,
    /// How far off the feet may be from where the run has them, units, for a run that is to be wary of what lands beside them; 0 for any
    /// other. And what that has come to: the HP, and the chances to die ([`State::beside`])
    wary: f32,
    beside: (f32, f32),
    /// The game's lesser spawner as the run has it, and how many it has let out ([`crate::spawner`])
    spawner: Option<crate::spawner::Spawner>,
    spawned: u16,
    /// What it let out: the frame of the run, the kind and where
    spawn_log: Vec<(i32, u8, [f32; 3])>,
    /// The lessers the gun killed: the frame of the run and the record, for the lessers' price;
    /// kept only where it is asked for
    lessers_died: Vec<(i32, u16)>,
    /// The bosses it made that the run has come out, in the mind's own models of them: the frame of the run each comes out alive at, its
    /// kind and where
    boss_log: Vec<(i32, u8, [f32; 3])>,
    /// A Steel Eel come out in the run where the look began with none, in the forecast's model of one as it comes out ([`fresh_eel`]): its
    /// body and driver at its point, its tail still till its chase has gone on [`danger::EEL_TAIL_STILL`] frames ([`eel_of`])
    eel_new: Option<danger::EelNow>,
    /// The share of a ring being painted, as the gun paints it in the mind, and whether the move had the gun on it at its last step
    ring_share: f32,
    ring_on: bool,
    /// A move of the look let the ring go: no later one paints it
    ring_gone: bool,
    q: [f32; 3],
    fall: f32,
    in_air: bool,
    /// The feet in the air by the game's channels ([`flight::Air`]), and whether the air moved them
    /// up and down this step, which the fall then leaves ([`Brain::air_frames`])
    air: Option<flight::Air>,
    air_moved: bool,
    hp: f32,
    lost: f32,
    /// What it costs, later losses counting for less
    cost: f32,
    /// Of that, what is a death's share and no HP: a knock into the sea or off a Fish Stick's top
    knocks: f32,
    /// The chance the feet come through those, each share of a death taken as a chance of its own: a look dies once
    spared: f32,
    /// At the high hazard levels, the chance the feet come through the lessers' and an Eel's bites they live through in the look, each its
    /// share of a death ([`BITE_DIES_HIGH`], [`EEL_BITE_DIES_HIGH`]): counted only where the look lives, where it was measured
    bitten_spared: f32,
    /// Of `lost`, what the modelled actors took: their bites, judged, are HP and nothing else
    lost_modelled: f32,
    /// Judged, the frame from which the look cannot say what comes: a modelled bite lived through, whose knock the look does not run by the
    /// game's law (a lesser's knock is not moved at all; an Eel's goes by a way from its head, its contact normal not had)
    unknown_at: Option<i32>,
    /// The chance that the bites taken whole all land: each is taken whole for being likelier than not, and a death they bring is as likely as
    /// all of them
    sure: f32,
    bites: f32,
    /// HP to a downed Scrapper's front: an attack where the feet stand, no line's guess to forgive
    front: f32,
    /// HP to zones and to the enemy's ink while the feet are on the first move's way to its place: a straight line's guess at a way, which
    /// the map's goes round what is due to land and its ink ([`Outcome::to_zones`])
    zones: f32,
    /// HP to a zone round the feet where the look began: no line's guess goes round what they are already in
    zones_here: f32,
    ink_lost: f32,
    /// The feet are still on the first move's way to its place: once there, or once a later stage
    /// has them do something else, what lands on them and the ink they stand on are where they are,
    /// which no way goes round
    on_the_way: bool,
    /// A later stage of the look: what the feet will be deciding then, which keeps them out of what is about to land on them
    later: bool,
    /// In a refill stage ([`Then::Refill`]): a squid on our ink on its way there outruns what walks
    refilling: bool,
    /// HP to zones and to the enemy's ink after that: at the place a move ends at and stays, or on a later stage's way
    zones_there: f32,
    ink_there: f32,
    beam: f32,
    water: bool,
    comers: Vec<Comer>,
    hit: u64,
    eel_hit: bool,
    /// When the feet came into a downed Scrapper's front, and when it hits again as they stay
    front_in: Option<f32>,
    /// Where the move under way goes by a route, which goes round what hurts: none for a stand or a way along
    routed_to: Option<[f32; 3]>,
    front_next: f32,
    last_way: Option<[f32; 2]>,
    /// Frames of the gun toward its next shot, starting behind by its aim
    shots_due: f32,
    /// What the gun went on first, and at which frame of the look
    gun_first: Option<((u16, u16), i32)>,
    /// When and where a Maws came up in the look, and whether it dies there: a bomb in the tank for its mouth, or so little HP left that the
    /// gun does it in its time up
    maws_up: Option<(i32, [f32; 3], bool)>,
    /// The lives of the Steelheads, Flyfish and Drizzlers, the bombs in the air with when each
    /// bursts, and the chasers the gun has killed since the last look at them
    lives: Vec<lives::Life>,
    /// A bomb of ours being thrown, R down, and those on their way ([`lives`]'s lobs)
    lob: Option<lives::Lob>,
    own_bombs: Vec<lives::Bomb>,
    thrown: Vec<([f32; 3], f32, [f32; 3])>,
    fell: Vec<(u16, u8, [f32; 3])>,
    /// While the feet go somewhere with the gun only for what bites on the way: where to, in how many frames and for how many there, the gun
    /// on nothing that does not get onto that way first ([`meets_the_way`])
    meet_way: Option<([f32; 3], f32, f32)>,
    /// What the gun is on, by its record, and which way and how high it points
    on: Option<u16>,
    /// What the camera was turning to at the frame before, by its record or [`ON_BOSS`]: the gun stays with it while it can be hit, a boss
    /// till a lesser is about to bite ([`Brain::gun_pick`])
    prefer: Option<u16>,
    /// The hold on a lesser let go for a move's boss: the other of the two ways a move made for a boss's window is weighed
    /// ([`Brain::plan_from`])
    hold_released: bool,
    /// And what is about to bite let go too: the gun on the move's boss whenever its shots tell, a third way a move made for a boss's window
    /// is weighed ([`Brain::plan_from`])
    boss_first: bool,
    /// The boss the gun is on is the one the part chose of those that count ([`crate::sequences::Choice::First`])
    boss_chosen: bool,
    /// The record of the boss the part chose, a Maws's or a Scrapper's among the comers ([`lives::chases`])
    chosen: Option<u16>,
    /// When the gun first turned from a boss back to a lesser
    back_from_boss: Option<i32>,
    aim: [f32; 2],
    pitch: f32,
    /// The aim by the camera law and the game's camera ([`crate::control::AimAhead`]), the look's
    /// frame it was stepped to, the firing action (the spread's bias and the jump's time) and the
    /// frame of its last shot: the modelled gun
    aim_ahead: crate::control::AimAhead,
    aim_t: f32,
    action: crate::shot::Action,
    shot_last: f32,
    /// The last modelled shot of the look's step it was in, its target and damage: in the last stage a step's later shots at the same target do
    /// as it did ([`FIRED_EVERY_FROM`])
    fired_last: Option<(i32, u16, f32)>,
    /// The age that shot met its body at, and the boss's shots on their way: when each lands, and
    /// its damage
    fired_age: f32,
    /// The shots at lessers on their way, each with the frame it lands, whose and its damage
    lesser_flight: [(f32, u16, f32); LESSER_SHOTS],
    lesser_flight_n: usize,
    in_flight: [(f32, f32); SHOTS_IN_FLIGHT],
    in_flight_n: usize,
    /// A squid when it last had ground under it
    squid: bool,
    bite_form: bite::Form,
    /// Where the feet were at the last step of what comes ([`Brain::comers_come`]): within a step they go evenly from there
    feet_last: [f32; 3],
    /// The Stingers' beams as far as they have gone ([`Look::salvos`])
    beams: Option<crate::beam::Beams>,
    /// Salvos whose Stingers are gone, in the rows or killed in this run
    salvos_gone: [Option<u16>; crate::beam::SALVOS],
    /// On a swim jump, where to
    jump_to: Option<[f32; 3]>,
    /// How fast it goes, along
    jump_along: f32,
    /// Eggs a boss killed in the mind dropped, after the scene's own by number ([`mind`]): none in a look of the brain's
    drops: Vec<[f32; 3]>,
    /// The feet's speed of late, along the ground
    speed: f32,
    /// What the lessers the gun has killed are worth, HP, each by how soon: what can be killed now
    /// counts for less put off
    killed: f32,
    /// Frames of shots still to go into the boss the gun is on, what they were at first, and when it died
    boss_left: f32,
    boss_dead: Option<i32>,
    /// How likely its kill in the look is done in the game inside its window: an Eel's driver by
    /// the spread of the time kills take, any other boss surely
    boss_sure: f32,
    /// Where the feet were when it fell
    boss_dead_q: Option<[f32; 3]>,
    boss: Option<BossShots>,
    /// A Fish Stick's fish's HP in the look as the law's shots leave them, for the boss they are of
    fish_hp: Option<((u16, u16), [i32; gameplay_data::state::WEAK_POINTS])>,
    /// And over the spread's own law, their cases
    fish_odds: Option<((u16, u16), crate::fishlaw::FishOdds)>,
    /// Any other boss's HP over the spread's own law, for the boss it is of: `boss_left` is then
    /// the frames of shots left of it as an expectation, none once it is dead in half the cases
    /// ([`Brain::odds_take`])
    boss_odds: Option<((u16, u16), crate::shot::HpOdds)>,
    /// The step's first shot's outcomes over the spread's own law, which its later shots at the same target have again
    /// ([`FIRED_EVERY_FROM`], `fired_last`)
    fired_odds: Option<crate::shot::BodyOdds>,
    /// Every boss the run holds but the one the gun is on: each as far as its kill has got, which
    /// stands when the gun comes back to it ([`State::take_up`])
    held: Vec<Held>,
    /// When the feet got to where the plan's first task is done from, and where its own tactic took them for it
    plan_there: Option<i32>,
    /// The frames the gun fired at something else since the feet got there: what puts off the shots at a kill no look's gun can have
    plan_busy: f32,
    plan_spot: Option<[f32; 3]>,
    /// When the plan's first task, an egg to get, was got
    plan_fetched: Option<i32>,
    ink: f32,
    holding: bool,
    /// Earliest forecast frame for a bank or throw. Steering uses holding.
    egg_ready: i32,
    taken: u32,
    banked: u32,
    /// The eggs banked, each faded by when: one banked now is worth more than one banked at the
    /// look's end
    banked_worth: f32,
    /// Frames left of a throw being aimed
    throwing: i32,
    /// Frames left of coming down
    landing: f32,
    /// Whether the first step went as a squid, with no shot: the form the drive goes in when the
    /// move wins
    squid_first: Option<bool>,
    /// Which of the feet's paces the last step went at ([`Pace`]), for the feet gate
    pace: Pace,
    /// The feet's velocity, flat, as the mind's steps had it last ([`STEER`])
    vel_was: [f32; 2],
    vel_off: [f32; 2],
    /// A bite's knock carrying the feet: the way it goes and its frames left, the feet's own way waiting
    knock: Option<([f32; 2], f32)>,
    /// An Eel's knock carrying the feet by the game's law: its displacement this frame, which falls
    /// by [`EEL_KNOCK_DECAY`] a frame; 0 for the measured carry ([`EEL_KNOCK`])
    knock_pace: f32,
    /// What is left of the knock's hold on the feet's steering
    knock_ctl: f32,
    /// The part paints the way ahead where the feet are on the enemy's ink ([`crate::sequences::Gun::PaintAhead`]), the frames toward its
    /// next shot, and the strips its shots have painted ours: where each begins, its way and length, and the frame it is down
    paint_ahead: bool,
    paint_due: f32,
    painted: [([f32; 3], [f32; 2], f32, f32); PAINTED_KEPT],
    painted_n: usize,
    /// None for ordinary live looks. A run owns its in-flight paint and shares the floor at a fork.
    paint_run: Option<run_paint::RunPaint>,
    /// Frames before HP comes back
    heal_wait: i32,
    /// The tap at the feet on the enemy's ink: the frame one began and its way, the first frame
    /// another may begin, and the first the gun has its target again after one
    feet_tap: Option<(i32, [f32; 2])>,
    feet_next: i32,
    gun_back: i32,
    /// The look's frame an Eel's part last took HP: it takes none again within [`EEL_SENDER_FRAMES`]
    eel_sent: Option<i32>,
    /// Frames before an Eel's head's way is found again ([`EEL_REPLAN`], or [`ESCAPE_REPLAN`] in a way out)
    eel_replan: f32,
    /// Frames since the gun last fired, for the walk's pace ([`SHOT_WALK_FRAMES`])
    shot_ago: f32,
    /// Frames since a step's shots last took ink from the tank ([`TANK_LOCK`])
    spent_ago: f32,
    /// Frames into the stretch of the enemy's ink the feet are on, and whether they came onto it as a squid at speed ([`enemy_wade`])
    enemy_run: f32,
    enemy_fast: bool,
    dead_at: Option<i32>,
    foresight: Foresight,
    /// On the map's way to a place: from where and how much of it is gone, to where, how many frames in all
    over: Option<([f32; 3], f32, [f32; 3], f32)>,
    /// The top of a small step's jump under way as the game's rise: the over to it goes at the
    /// jump's pace whatever the gun does
    step_over: Option<[f32; 3]>,
    /// A move's way on from its place has begun ([`Move::then_over`])
    then_over_gone: bool,
    /// The part's jump has begun ([`Way::Leap`])
    leapt: bool,
    /// The part going on is a way to a place swum with the trigger held, and the boss whose kill is
    /// its goal: on the way the gun fires only at what stands on it and reaches the feet before
    /// they pass ([`Brain::swum_meet`]) and at that boss where its shots count
    /// ([`Brain::goal_fires`])
    swum: bool,
    swum_for: Option<(u16, u16)>,
    /// A place on a wall the feet are held at, once there
    wall_hold: Option<[f32; 3]>,
    /// Swimming up a face ([`mind::Mind`]'s climb), where the chasers' point keeps its point at the foot
    /// at it; the way out from the wall
    on_face: Option<[f32; 2]>,
    /// The flight is the row's own: the program has the feet in it, the hands' reflexes over the sea those in one before it
    row_flight: bool,
    /// B is held till then in a flight, frames of the run: a leap's, or what the hands hold at the row
    b_until: i32,
    /// Where the body faces in a flight ([`flight::turned`]); none said at [0, 0], its way then
    face: [f32; 2],
    /// Bombs thrown in the look, since when the feet have stood where they are thrown from, and each launcher killed with its frame
    bombs: u8,
    bomb_stood: Option<i32>,
    /// The frame from which the bomb still to go can leave after the gun met what bit before it: the aim's turn back onto the launcher
    bomb_back: f32,
    cups_dead: [Option<([f32; 3], f32)>; 2],
    /// A bomb thrown before the look on its way: what it was thrown at and the frame of the look it kills it
    cup_flying: Option<([f32; 3], f32)>,
    /// Until this frame the tank does not fill: a bomb's lock ([`BOMB_INK_LOCK`])
    ink_locked: f32,
    /// What is still to land, and the places it has landed
    missiles: [Missile; MISSILES_KEPT],
    missiles_n: usize,
    inked: [[f32; 3]; MISSILES_KEPT],
    inked_n: usize,
    /// Where an Eel's head has been, the newest first, its body's points at the start after: its body rides it ([`trailed_all`]); empty
    /// while the head is held by its ground, whose body stays where it was
    eel_trail: Vec<[f32; 3]>,
    /// Where an Eel's actor has been in the look, by the frame, from its place at the start: its body's poses are the actor's of so many
    /// frames ago ([`ringed_all`]); empty without the ring
    eel_ring: Vec<(i32, [f32; 3])>,
    /// Which of the Fish Sticks' shots have landed ([`Look::fish_shots`]), and the HP they took
    fish_hit: u64,
    /// Active rain volumes, Big Shot shells and their unspent waves.
    hazards: Vec<gameplay_data::state::Attack>,
    fish: f32,
    /// Forecasts of Sticks born in this branch, shared with its descendants.
    stick_paint: Option<alloc::sync::Arc<boss_paint::Arrival>>,
    /// Which Stinger beams have already made their first surface contact.
    beam_painted: u8,
    /// The stages gone on with after the first
    path: Path,
    /// The point of the feet ([`crate::navtable::NavTable::chase_point`])
    eel_reg: Option<[f32; 3]>,
    /// Route: the chasers' point as the lessers go for it, whether it marks the feet, and the
    /// feet on a moving body as it has them ([`crate::navtable::NavTable::chase_point_held`])
    les_reg: Option<[f32; 3]>,
    les_marked: bool,
    les_body: bool,
    /// The feet on a Fish Stick's top or come off it through the air, as the chasers' point has them, and
    /// marked by it, so that the Eel has no target ([`crate::navtable::NavTable::chase_point_law`])
    eel_body: bool,
    eel_marked: bool,
    /// An Eel the gun killed in the look: its place and facing at its kill, and the kill's frame
    eel_died: Option<([f32; 3], [f32; 2], i32)>,
    /// The body goes on for a while once its driver is dead
    dying_motion: Option<Box<dying::Motion>>,
    /// Our own shots' paint by the game's rule: the run's shots on their way (those of the rows
    /// still flying at its start too) and the stamps they laid; the firing action's cycle byte; the
    /// last shot's flight and where it met a body, for a step's later shots at the same target
    /// ([`FIRED_EVERY_FROM`]); and the feet at the last steps, newest first: the game's sample
    /// lags the feet
    own: crate::own_paint::OwnShots,
    /// The world's own draws, for the spread of a shot
    draws: crate::spawner::Random,
    own_last: Option<(crate::shot::Flight, Option<u32>)>,
    /// The gun's shots on their way, a given trigger's along its given aim, each flown an update a
    /// frame till it meets a lesser or the stage ([`fly_given`]): none without the part
    flying: Vec<GivenShot>,
    /// Arrive the bosses the run's director made that came out in it, but the Steel Eel
    /// ([`boss_comes`])
    bosses_at: Vec<BossAt>,
    receivers: mind::Receivers,
    blasts: Vec<(i32, [f32; 3])>,
    parts: Vec<parts::Parts>,
    // The frame the parts stand at: a shot can go within a step, before the bosses have moved
    parts_t: i32,
}

/// A boss of a run's as far as its kill has got ([`State::boss_of`]): its shots, its kill's frames of shots left, and its death with where
/// the feet were then
type BossNow = (BossShots, f32, Option<(i32, [f32; 3])>);

/// A boss a run holds while the gun is on another or on none: its shots and how far its kill has
/// got (frames of shots left, its death and where the feet were then, how sure an Eel's is), the
/// shots on their way to it and the cases of its fish and of its HP over the spread's law, all as
/// [`State`] keeps them of the boss the gun is on
#[derive(Clone)]
struct Held {
    boss: BossShots,
    left: f32,
    dead: Option<i32>,
    dead_q: Option<[f32; 3]>,
    sure: f32,
    in_flight: [(f32, f32); SHOTS_IN_FLIGHT],
    in_flight_n: usize,
    fish_hp: Option<((u16, u16), [i32; gameplay_data::state::WEAK_POINTS])>,
    fish_odds: Option<((u16, u16), crate::fishlaw::FishOdds)>,
    boss_odds: Option<((u16, u16), crate::shot::HpOdds)>,
}

impl Held {
    /// A boss as no shot of the run's has touched it yet
    fn fresh(boss: BossShots) -> Self {
        Self {
            boss,
            left: boss.frames,
            dead: None,
            dead_q: None,
            sure: 1.0,
            in_flight: [(0.0, 0.0); SHOTS_IN_FLIGHT],
            in_flight_n: 0,
            fish_hp: None,
            fish_odds: None,
            boss_odds: None,
        }
    }
}

impl State {
    fn bank(&mut self, at: f32) {
        self.holding = false;
        self.banked += 1;
        self.banked_worth += (-at.max(0.0) / PLAN_FADES).exp();
    }

    /// The boss the gun is on put by with the rest the run holds, and the one of `key` taken up, as
    /// far as its kill had got; none, the gun on no boss
    fn take_up(&mut self, key: Option<(u16, u16)>) {
        if self.boss.map(|b| b.key) == key {
            return;
        }
        if let Some(boss) = self.boss.take() {
            self.held.push(Held {
                boss,
                left: self.boss_left,
                dead: self.boss_dead.take(),
                dead_q: self.boss_dead_q.take(),
                sure: self.boss_sure,
                in_flight: self.in_flight,
                in_flight_n: self.in_flight_n,
                fish_hp: self.fish_hp.take(),
                fish_odds: self.fish_odds.take(),
                boss_odds: self.boss_odds.take(),
            });
            self.boss_left = 0.0;
            self.boss_sure = 1.0;
            self.in_flight_n = 0;
            // Held by key, so that what is held is in one order whatever was taken up when
            self.held.sort_by_key(|h| h.boss.key);
        }
        self.fired_last = None;
        self.fired_odds = None;
        let Some(k) = key else {
            return;
        };
        if let Some(i) = self.held.iter().position(|h| h.boss.key == k) {
            let h = self.held.remove(i);
            self.boss = Some(h.boss);
            self.boss_left = h.left;
            self.boss_dead = h.dead;
            self.boss_dead_q = h.dead_q;
            self.boss_sure = h.sure;
            self.in_flight = h.in_flight;
            self.in_flight_n = h.in_flight_n;
            self.fish_hp = h.fish_hp;
            self.fish_odds = h.fish_odds;
            self.boss_odds = h.boss_odds;
        }
    }

    /// A boss of the run's by its key, the one the gun is on or one held ([`State::held`]): its shots, its kill's frames of shots left and
    /// its death with where the feet were then
    fn boss_of(&self, key: (u16, u16)) -> Option<BossNow> {
        match self.boss.filter(|b| b.key == key) {
            Some(b) => Some((b, self.boss_left, self.boss_dead.zip(self.boss_dead_q))),
            None => self
                .held
                .iter()
                .find(|h| h.boss.key == key)
                .map(|h| (h.boss, h.left, h.dead.zip(h.dead_q))),
        }
    }

    /// How many frames the Eel killed in the look has been dying
    fn eel_dying_for(&self) -> Option<i32> {
        self.eel_died.map(|(_, _, at)| self.t - at)
    }

    /// An Eel's head or body hurts the feet now: its HP, its Sender's frame and its knock, along `way`
    fn eel_hurts(&mut self, kind: u8, way: [f32; 2], pace: f32, weight: f32) {
        self.eel_hit = true;
        self.eel_sent = Some(self.t);
        self.knock = Some((way, 0.0));
        self.knock_pace = self.knock_pace.max(pace);
        self.over = None;
        self.step_over = None;
        self.knock_begins(way, pace, EEL_KNOCK_HOLD);
        let takes = EEL_BITE;
        self.hp -= takes;
        self.lost += takes;
        self.cost += takes * weight;
        self.zone_hit(takes);
        self.foresight.hit(self.t, takes, kind, 0);
        // Judged, a modelled touch as a modelled bite is: HP, and unknown after it where the feet live,
        // its knock's way the segment's
        self.lost_modelled += takes;
    }

    fn strip(&mut self, from: [f32; 3], d: [f32; 2], len: f32, down: f32) {
        if let Some(paint) = &mut self.paint_run {
            paint.strip(from, d, len, down);
            paint.land(self.t);
        } else {
            self.painted[self.painted_n] = (from, d, len, down);
            self.painted_n += 1;
        }
    }

    /// Whether a place is under a strip the run's own shots painted ours by now ([`State::painted`])
    fn painted_over(&self, q: [f32; 3]) -> bool {
        self.painted_over_since(q, f32::NEG_INFINITY)
    }

    /// Whether a strip of the part's shots down after the frame `since` is under feet at `q` by now: a landing's ink before it is
    /// painted ours
    fn painted_over_since(&self, q: [f32; 3], since: f32) -> bool {
        let now = self.t as f32;
        self.painted[..self.painted_n]
            .iter()
            .any(|(from, way, len, down)| {
                if *down > now || *down <= since {
                    return false;
                }
                let along = (q[0] - from[0]) * way[0] + (q[2] - from[2]) * way[1];
                let off = ((q[0] - from[0]) * way[1] - (q[2] - from[2]) * way[0]).abs();
                (PAINT_AHEAD_FROM..=PAINT_AHEAD_FROM + len).contains(&along)
                    && off <= PAINT_AHEAD_HALF
            })
    }

    /// A knock taken, as the game takes it on the feet's control (the player's knock)
    fn knock_begins(&mut self, way: [f32; 2], knock: f32, hold: f32) {
        self.knock_ctl = hold;
        let v = [
            self.vel_was[0] + self.vel_off[0],
            self.vel_was[1] + self.vel_off[1],
        ];
        let len = v[0].hyp(v[1]);
        if len > 0.001 {
            let dir = [v[0] / len, v[1] / len];
            let projected = (knock * (way[0] * dir[0] + way[1] * dir[1])) * hold.min(1.0);
            if projected < 0.0 {
                let amount = projected.max(-len);
                let scalar = (dir[0] * amount) * way[0] + (dir[1] * amount) * way[1];
                self.vel_was = [v[0] + way[0] * scalar, v[1] + way[1] * scalar];
                self.vel_off = [0.0, 0.0];
            }
        }
    }

    /// HP to what lands, as met on the first move's way or where the feet are once off it.
    /// Something lands `off` from the feet and takes `takes(off)`: what it would take more with the
    /// feet a little nearer or farther, for a wary run ([`State::wary`])
    fn lands_beside(&mut self, off: f32, takes: impl Fn(f32) -> f32) {
        /// The normal in five pieces: their middles, in its own units, and shares
        const PIECES: [(f32, f32); 5] = [
            (-1.6, 0.11),
            (-0.8, 0.24),
            (0.0, 0.3),
            (0.8, 0.24),
            (1.6, 0.11),
        ];
        if self.wary <= 0.0 {
            return;
        }
        let now = takes(off);
        for (z, share) in PIECES {
            let there = takes((off + z * self.wary).max(0.0));
            self.beside.0 += share * (there - now).max(0.0);
            if there >= self.hp && now < self.hp {
                self.beside.1 += share;
            }
        }
    }

    fn zone_hit(&mut self, takes: f32) {
        if self.on_the_way {
            self.zones += takes;
        } else {
            self.zones_there += takes;
        }
    }
}

/// What every plan of a frame has in common
struct Look<'a> {
    stationary: Vec<usize>,
    w: &'a World,
    /// One thrown hoop has the same floor in every branch of the look.
    hoop: std::sync::OnceLock<([f32; 3], alloc::sync::Arc<crate::ring::Cells>)>,
    /// Usually borrowed. A persistent job can displace an actor together with the pose the run began with.
    fc: alloc::borrow::Cow<'a, Forecast>,
    /// The persistent offline job. Its last step can be split at the arrival of a new plan.
    play: bool,
    /// Bases for the records of new arrivals in this look (see [`spawn_bases`]).
    first_lesser: u16,
    first_boss: u16,
    /// Eggs on the ground, on the feet's level of things
    eggs: Vec<[f32; 3]>,
    /// The frame of the look each of `eggs` lies settled from ([`Brain::egg_settles`])
    egg_settle: Vec<i32>,
    /// As far as it looks: the wave's end stops everything
    horizon: i32,
    dead: f32,
    /// The Fish Stick whose top the feet are on, if any: its top is worth something
    column: Option<[f32; 3]>,
    /// What the plan has first
    plan: Option<crate::schedule::PlanFirst>,
    /// The boss in reach that can be hurt, the most worth having first
    boss: Option<BossShots>,
    /// Whether a move of this frame has its gun on the boss the plan's first task kills ([`Brain::gun_of`]): its kill is then had in that
    /// move's look, and no stay elsewhere counts for it
    plan_kill_shot: bool,
    /// Eggs on it
    eggs_up: usize,
    /// The Fish Sticks' shots by the game's law ([`crate::pillar`]), none without it
    fish_shots: crate::pillar::Shots,
    /// Both projectiles of each fish over the whole run, independent of the gun's hit bitset.
    stick_paint: std::sync::OnceLock<Vec<crate::pillar::Landing>>,
    /// The Stingers' salvos by the game's law ([`crate::beam`]), none without it; the row's, as its other looks have them
    /// ([`Brain::salvos_for`])
    salvos: alloc::sync::Arc<Vec<crate::beam::Salvo>>,
    /// The point near the feet best for a boss's kill, its frames from here and the boss: a plan's later stage may go there
    boss_point: Option<([f32; 3], f32, BossShots)>,
    /// When the plan's first task gets done with the feet going for it from here now, frames: what a move's delay of it is counted against
    plan_done_now: f32,
    /// Where a lesser's kill is worth anything of its own: near these stretches, the ways of what the plan does next; none while the plan
    /// waits, when every one is
    lesser_lanes: Option<Vec<([f32; 3], [f32; 3])>>,
    /// A squid roll under way: the way its arc goes and its frames left, which every move goes through first
    roll: Option<([f32; 2], f32)>,
    /// A Flyfish's salvo is on: its missiles in the air, or on their way out of an open launcher ([`salvo_death_odds`])
    salvo: bool,
    /// The soonest a missile's zone that holds the feet now lands, within [`LANDS_ON_FEET_MOST`]: the first stage of every move goes on to it
    lands_on_feet: Option<f32>,
    /// A Flyfish's live launcher and the ring round it a bomb still goes in from, where every way of meeting what comes keeps the feet
    /// ([`Brain::flyfish_ring`])
    ring: Option<([f32; 3], f32, f32)>,
    /// Home, while a Maws comes after the feet under the ground: every way of meeting what comes goes nearer it or stays by it, for it comes up
    /// where the feet are and its kill banks at once there ([`Look::keeps_home`])
    maws_home: Option<[f32; 3]>,
    /// What the gun is on now, as the drive last aimed it, and whether that is a boss: what a look's gun goes to first is weighed against it
    /// ([`GUN_SWITCH`])
    held: Option<((u16, u16), bool)>,
    /// Each lesser's way to the feet by the game's tables as they stand, by its record, where they are loaded ([`LesserBite`]): every
    /// plan's lessers start on them
    lesser_ways: Vec<(u16, Vec<[f32; 3]>)>,
    /// An Eel's head's way likewise ([`EEL_RULES`]), and where it goes: the feet, or where they
    /// were when it last asked
    eel_way: Option<(Vec<[f32; 3]>, [f32; 3])>,
    /// The same search's corridor
    eel_corridor: Option<crate::navtable::Corridor>,
}

/// How soon a landing on the feet is seen through in the first stage, frames: a missile's place is fixed 71 to 73 frames before it lands
const LANDS_ON_FEET_MOST: f32 = 90.0;

/// How far a plain way's first stage goes at a swim, for whether it keeps a Flyfish's throw range (45 frames at [`SWIM`]'s 0.17)
const RING_RUN: f32 = 7.5;
/// What the feet out of a firing Flyfish's bomb reach at the end of a plan's first stage cost it,
/// HP a unit out: its next throw late or lost and its missiles coming all the same, wherever the
/// feet are
const RING_OFF: f32 = 150.0;
/// What the mind's way out of a landing pays a unit further out of that range than it is, HP: more
/// than a landing's most, and nothing for going round or in, which the landings decide
const RING_OUT: f32 = 600.0;

impl Look<'_> {
    /// A forecast made before its Stinger came out has its arrival frame but no actor record yet.
    fn salvo_of(&self, st: &State, key: (u16, u16)) -> Option<usize> {
        self.salvos.iter().position(|s| match s.came {
            None => s.record == key.0,
            Some(t) => st
                .bosses_at
                .iter()
                .any(|b| b.kind == KIND_STINGER && b.key == key && b.came == t),
        })
    }

    fn zone_live(&self, st: &State, i: usize) -> bool {
        if self.fc.zones[i].name == "flipper"
            && let Some(key) = self.fc.zone_source(i)
            && st.bosses_at.iter().any(|b| {
                b.key == key && matches!(b.law, crate::bosslaw::Law::Flipper(f) if f.captured)
            })
        {
            return false;
        }
        self.fc
            .zone_source(i)
            .is_none_or(|key| st.boss_of(key).is_none_or(|(_, _, dead)| dead.is_none()))
    }

    /// Whether a way of meeting what comes that ends at a place keeps a Flyfish's throw range: inside it, or back toward it by half the way
    /// gone at least, not round it out there
    fn keeps(&self, q: [f32; 3]) -> bool {
        self.keeps_ring(q) && self.keeps_home(q)
    }

    /// Whether a way of meeting what comes that ends at a place keeps home while a Maws comes:
    /// within [`MAWS_HOME`] of it, or nearer it by half the way gone
    fn keeps_home(&self, q: [f32; 3]) -> bool {
        self.maws_home.is_none_or(|home| {
            let p = self.w.pos();
            flat(q, home) <= MAWS_HOME || flat(q, home) <= flat(p, home) - flat(p, q) / 2.0
        })
    }

    fn keeps_ring(&self, q: [f32; 3]) -> bool {
        self.ring.is_none_or(|ring| {
            let p = self.w.pos();
            let out = crate::tactics::into_ring(q, ring).1;
            out <= 0.0 || out <= crate::tactics::into_ring(p, ring).1 - flat(p, q) / 2.0
        })
    }
}

/// How fast a squid roll's arc carries the feet, units a frame
const ROLL_GOES: f32 = 0.104;

/// What a landing takes from a place this far from its middle
fn zone_takes(z: &Zone, off: f32) -> f32 {
    match z.name {
        "bomb" => bomb_takes(off),
        "missile" => missile_takes(off),
        "maws" => MAWS_BITE,
        "flipper" => FLIPPER_BITE,
        "lid" => lid_damage(off),
        "drill" => 50.0,
        "eel" => EEL_BITE,
        "scrapper" | danger::SCRAPPER_DOWN_FRONT => 300.0,
        _ => 0.0,
    }
}

/// Where a blast touches the feet: the nearest point of their capsule, given the flat distance and the blast's height above the feet
fn blast_gap(off: f32, up: f32) -> f32 {
    let (radius, from, to) = danger::PLAYER_BODIES[0];
    let gap = if up > to {
        up - to
    } else if up < from {
        from - up
    } else {
        0.0
    };
    (off.hyp(gap) - radius).max(0.0)
}

fn bomb_blast_takes(centre: [f32; 3], q: [f32; 3]) -> f32 {
    bomb_takes(blast_gap(flat(centre, q), centre[1] - q[1]))
}

/// What a zone's hit is told apart by, in the place of a biter's record
pub(crate) fn zone_id(name: &str) -> u16 {
    [
        "bomb", "missile", "maws", "flipper", "lid", "shot", "eel", "scrapper", "drill", "rain",
        "wave",
    ]
    .iter()
    .position(|n| *n == name)
    .map_or(99, |k| k as u16 + 1)
}

/// What a Steelhead's bomb takes this far off
fn bomb_takes(off: f32) -> f32 {
    if off <= 5.0 {
        1800.0
    } else if off <= 8.0 {
        800.0
    } else if off <= 10.0 {
        300.0
    } else {
        0.0
    }
}

/// Whether a lesser stands where it waits to come up at feet on a top
pub(crate) fn stands_under(c: [f32; 3], q: [f32; 3]) -> bool {
    (RISE_UNDER..=RISE_FROM).contains(&(q[1] - c[1])) && flat(c, q) <= RISE_NEAR
}

/// Whether a Fish Stick stands in a line, which the stage's grid knows nothing of: through its top on the way down, or its stem
pub(crate) fn column_blocks(axis: [f32; 3], a: [f32; 3], b: [f32; 3]) -> bool {
    let top = axis[1] + PILLAR_TOP;
    let along = |s: f32| {
        [
            a[0] + (b[0] - a[0]) * s,
            a[1] + (b[1] - a[1]) * s,
            a[2] + (b[2] - a[2]) * s,
        ]
    };
    if (a[1] - top) * (b[1] - top) < 0.0
        && flat(axis, along((a[1] - top) / (a[1] - b[1]))) < COLUMN_TOP_WIDE
    {
        return true;
    }
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let len2 = dx * dx + dz * dz;
    if len2 < 1e-4 {
        return false;
    }
    let s = (((axis[0] - a[0]) * dx + (axis[2] - a[2]) * dz) / len2).clamp(0.0, 1.0);
    let p = along(s);
    flat(axis, p) < COLUMN_STEM && p[1] > axis[1] && p[1] < top
}

/// The share of bites that land on feet this far past where the bite began, as it lands
fn bite_share(past: f32) -> f32 {
    if past <= -0.1 {
        0.95
    } else if past <= 0.4 {
        0.33
    } else if past <= 0.9 {
        0.1
    } else {
        0.0
    }
}

/// The share of an Eel's bites that land on feet this far past its reach as it lands, its wind-up
/// after its front came within it: by how far the feet go in those frames, for its head comes on
/// all the while
fn eel_bite_share(past: f32) -> f32 {
    if past <= 0.1 {
        1.0
    } else if past <= 0.5 {
        0.9
    } else if past <= 1.0 {
        0.74
    } else {
        0.0
    }
}

/// An Eel's bites a frame on feet this far off flat and from [`EEL_UP_FROM`] to [`EEL_UP_TO`] over
/// its head. Staying up over its head cost most of a bite in the look, and coming down onto its
/// level beside it read as the safer
fn eel_up_bites(off: f32) -> f32 {
    let in_ten = if off < 2.0 {
        145.0 / 511.0
    } else if off < 3.0 {
        114.0 / 1732.0
    } else if off < 4.0 {
        18.0 / 3530.0
    } else if off < 5.0 {
        11.0 / 4333.0
    } else if off < 6.0 {
        9.0 / 5687.0
    } else {
        0.0
    };
    -(1.0f32 - in_ten).ln() / 10.0
}
const EEL_UP_FROM: f32 = 1.0;
const EEL_UP_TO: f32 = 2.7;

/// What of the shots a run has at a lesser the hands land too: a run's aim comes onto the next one by the camera's law and stays there,
/// where the hands' goes past it now and then and comes back
const GUN_SHARE: f32 = 0.9;

/// The most of them on their way at once
const LESSER_SHOTS: usize = 6;

impl State {
    /// A shot at a lesser that left at a frame: its damage at once, or as it lands
    fn hurts_lesser(&mut self, k: usize, shot_t: f32, d: f32) {
        if self.lesser_flight_n == LESSER_SHOTS {
            self.comers[k].hp -= d;
        } else if d > 0.0 {
            let lands = shot_t + self.fired_age + 1.0;
            self.lesser_flight[self.lesser_flight_n] = (lands, self.comers[k].record, d);
            self.lesser_flight_n += 1;
        }
    }

    /// The shots at lessers that have landed by now: whether any did
    fn lesser_shots_land(&mut self) -> bool {
        let mut kept = 0;
        for i in 0..self.lesser_flight_n {
            let (at, record, d) = self.lesser_flight[i];
            if at > self.t as f32 {
                self.lesser_flight[kept] = (at, record, d);
                kept += 1;
            } else if let Some(c) = self
                .comers
                .iter_mut()
                .find(|c| c.record == record && c.hp > 0.0)
            {
                c.hp -= d;
            }
        }
        let landed = kept < self.lesser_flight_n;
        self.lesser_flight_n = kept;
        landed
    }
}

/// The share of a shot's damage that reaches one of a kind this far off, by the physics of it: the
/// share of the shot's spread its body takes at the distance (a cone of `SPREAD_TAN`, the body a
/// disc of its kind's width), and past full damage's reach the far damage's share
pub(crate) fn share_on(kind: u8, off: f32) -> f32 {
    let body = match kind {
        crate::world::KIND_COHOCK => COHOCK_BODY,
        crate::world::KIND_CHUM => CHUM_BODY,
        crate::world::KIND_SMALLFRY => SMALLFRY_BODY,
        _ => OTHER_BODY,
    };
    let spread = (off * SPREAD_TAN).max(0.01);
    let takes = (body / spread).powi(2).min(1.0);
    let falls = if off <= gun::full_damage() {
        1.0
    } else {
        gun::far_damage_share()
    };
    takes * falls
}
/// The shot's spread as a cone, its tangent; each kind's body as a disc, half its width, units; the
/// far damage against the near is the weapon's, [`gun::far_damage_share`]
const SPREAD_TAN: f32 = 0.105;
const COHOCK_BODY: f32 = 1.5;
const CHUM_BODY: f32 = 0.7;
const SMALLFRY_BODY: f32 = 0.45;
const OTHER_BODY: f32 = 1.0;

/// What a Flyfish has to send that shows in no zone yet: what has left and has no place, and what is yet to leave
fn salvo_to_come(w: &World) -> ([Missile; MISSILES_KEPT], usize) {
    let mut out = [Missile::default(); MISSILES_KEPT];
    let mut n = 0;
    let mut push = |fixes_at: f32, from: Option<([f32; 3], f32)>| {
        if n < MISSILES_KEPT && fixes_at <= STAGES.iter().map(|s| s.0).sum::<i32>() as f32 {
            out[n] = Missile {
                fixes_at,
                lands_at: fixes_at + MISSILE_LANDS_AFTER,
                place: None,
                from,
            };
            n += 1;
        }
    };
    for a in w.attacks.iter().filter(|a| {
        a.kind == gameplay_data::state::ATTACK_MISSILE && !finite(a.b) && a.state_time.is_finite()
    }) {
        push(
            (MISSILE_FIXED_AFTER - a.state_time).max(MISSILE_FIXED_LEAST),
            None,
        );
    }
    (out, n)
}

/// The level-ground reach of the blast to the feet.
const MISSILE_OUT: f32 = danger::MISSILE_RADIUS;

/// The missile itself can hit for 1500. A predicted landing alone gives us only its blast.
const MISSILE_BLAST_UP: f32 = 0.5;

/// What a missile's blast takes at a distance.
fn missile_takes(off: f32) -> f32 {
    if off <= 1.1 {
        500.0
    } else if off <= 2.1 {
        300.0
    } else if off <= 5.0 {
        150.0
    } else {
        0.0
    }
}

/// Frames onto a target this many degrees off the gun: near it, the aim's own settling; far off,
/// the camera's turn as the drive makes it, some dead frames and then a turn that comes within the
/// trigger's hold at about 0.06 a degree past it
pub(crate) fn acquire(off: f32) -> f32 {
    ACQUIRE
        + (off / ACQUIRE_DEGREES)
            .min(ACQUIRE_MOST - ACQUIRE)
            .min(TURN_DEAD + (off - TURN_HELD).max(0.0) * TURN_PER_DEGREE)
}

/// Whether the look's trigger is down with the aim this far off what it is for: its bearing,
/// degrees right, and `aim_pitch` against the one wanted, within the drive's hold of the trigger on
/// what is in reach
pub(crate) fn look_fires(bearing: f32, wanted: f32, now: f32) -> bool {
    bearing.abs() <= crate::brain::HOLD_AIM
        && ((wanted - now) * gun::ELEVATION_PER_PITCH).abs() <= crate::brain::HOLD_AIM
}

/// The first thing the gun in the mind goes on, by its record or [`ON_BOSS`], as the Salmonid's key, and when: once, with the frame of the look
fn note_gun_first(look: &Look, st: &mut State, on: Option<u16>) {
    let key = match on {
        Some(ON_BOSS) => st.boss.map(|b| b.key),
        Some(record) => look
            .w
            .foes
            .iter()
            .find(|s| s.key().0 == record && s.alive())
            .map(|s| s.key()),
        None => None,
    };
    if let Some(key) = key {
        st.gun_first = Some((key, st.t));
    }
}

/// A proposal's look as it is weighed: a straight line is only a guess at a way the map will find,
/// which goes round what is due to land, so what the line runs into on its way there does not count
/// against it, nor a death that came of that; what lands where the move ends and stays does
fn weighed(look: &Look, o: &Outcome, mv: &Move) -> f32 {
    let guess = matches!(mv.way, Way::To(q, _) if flat(look.w.pos(), q) > GUESS_FROM);
    let by_zones = guess && matches!(o.cause, "zones" | "ink");
    o.score
        + if guess { o.to_zones } else { 0.0 }
        + if by_zones && o.no_way_out {
            look.dead
        } else {
            0.0
        }
}

/// A body the feet do not go through
struct Bodily {
    /// How near its middle the feet's come, how far ahead of its place that is, and how high it stands
    round: f32,
    ahead: f32,
    high: f32,
    /// What of a push into it goes on
    through: f32,
}

/// The bodies that stop the feet. The runs went through them
fn bodily(kind: u8) -> Option<Bodily> {
    const FEET: f32 = 0.39;
    let (radius, ahead, high, through) = match kind {
        crate::world::KIND_CHUM => (0.75, 0.2, 2.5, 0.3),
        crate::world::KIND_SMALLFRY => (0.5, 0.0, 1.6, 0.8),
        crate::world::KIND_COHOCK => (1.1, 0.0, 3.5, 0.0),
        crate::world::KIND_STINGER | crate::world::KIND_PILLAR => (1.05, 0.0, 9.0, 0.0),
        _ => return None,
    };
    Some(Bodily {
        round: FEET + radius,
        ahead,
        high,
        through,
    })
}

/// How long into a run a Steelhead, which walks on, is still about where the row had it, frames
const STEELHEAD_STANDS: i32 = 36;

/// A way `d` from `f`, a body's middle the origin, slid along its round `r`: what goes into it stops there but for the share `through`
fn slid(f: [f32; 2], d: [f32; 2], r: f32, through: f32) -> [f32; 2] {
    let dot = |a: [f32; 2], b: [f32; 2]| a[0] * b[0] + a[1] * b[1];
    let (a, b, c) = (dot(d, d), dot(f, d), dot(f, f) - r * r);
    if a < 1e-9 || b >= 0.0 {
        return d;
    }
    // Where on the way it comes to the round, at once from within
    let at = if c <= 0.0 {
        0.0
    } else {
        let disc = b * b - a * c;
        if disc <= 0.0 {
            return d;
        }
        (-b - disc.sqrt()) / a
    };
    if at >= 1.0 {
        return d;
    }
    let p = [f[0] + d[0] * at, f[1] + d[1] * at];
    let off = p[0].hyp(p[1]);
    if off < 1e-3 {
        return d;
    }
    let n = [p[0] / off, p[1] / off];
    let left = [d[0] * (1.0 - at), d[1] * (1.0 - at)];
    let into = dot(left, n).min(0.0) * (1.0 - through);
    [
        d[0] * at + left[0] - n[0] * into,
        d[1] * at + left[1] - n[1] * into,
    ]
}

/// The steering of a step ([`STEER`]): with the move's velocity over it, the way the real feet go on off that, how far over the step and
/// how much of the difference is left after it; none with nothing to steer. Not in the air, a knock or a jump, which have velocities of
/// their own
fn steer_off(st: &mut State, u: [f32; 2], dt: f32, steered: bool) -> Option<([f32; 2], f32, f32)> {
    if !steered {
        st.vel_was = u;
        st.vel_off = [0.0, 0.0];
        return None;
    }
    let out = steer_by(st, u, dt);
    st.vel_was = u;
    st.vel_off = out.map_or([0.0, 0.0], |(d, _, left)| [d[0] * left, d[1] * left]);
    out
}

/// A step's steering at `u` by the law the look has
fn steer_by(st: &State, u: [f32; 2], dt: f32) -> Option<([f32; 2], f32, f32)> {
    if st.shot_ago <= STEER_SHOT_FRAMES {
        steer_after_shot(st.vel_off, st.vel_was, st.squid, u, dt, true)
    } else {
        steer_of(st.vel_off, st.vel_was, st.squid, u, dt, false)
    }
}

/// The feet's steering as [`steer_of`] has it, but with the quicker turn they have for some frames after a shot
fn steer_after_shot(
    vel_off: [f32; 2],
    vel_was: [f32; 2],
    squid: bool,
    u: [f32; 2],
    dt: f32,
    recent: bool,
) -> Option<([f32; 2], f32, f32)> {
    let off = [
        vel_off[0] + vel_was[0] - u[0],
        vel_off[1] + vel_was[1] - u[1],
    ];
    let w = off[0].hyp(off[1]);
    if w < 1e-4 {
        return None;
    }
    let v = [u[0] + off[0], u[1] + off[1]];
    let (speed, aim) = (v[0].hyp(v[1]), u[0].hyp(u[1]));
    let cap = if aim < 0.005 {
        if recent {
            STEER_FAST
        } else if squid {
            STEER_STOP * (speed / STEER_SQUID_FULL).powf(STEER_ALPHA).max(0.1)
        } else {
            STEER_STOP
        }
    } else {
        let base = if recent { STEER_FAST } else { STEER };
        let q = (-(v[0] * u[0] + v[1] * u[1]) / (aim * aim)).clamp(0.0, 1.0);
        base * (0.8 + 0.2 * (1.0 - q).powf(STEER_ALPHA))
    };
    let n = dt.min(w / cap);
    let goes = w * n - cap * n * n / 2.0;
    Some(([off[0] / w, off[1] / w], goes, (w - cap * dt).max(0.0)))
}

/// [`steer_off`] without the state. A squid at [`STEER_FAST_FROM`] and more stops by the fast
/// branch, which the drive's stop has, and where `turns_fast` it turns past [`STEER_FAST_COS`] by
/// it too, as the brain's own look has it
fn steer_of(
    vel_off: [f32; 2],
    vel_was: [f32; 2],
    squid: bool,
    u: [f32; 2],
    dt: f32,
    turns_fast: bool,
) -> Option<([f32; 2], f32, f32)> {
    let off = [
        vel_off[0] + vel_was[0] - u[0],
        vel_off[1] + vel_was[1] - u[1],
    ];
    let w = off[0].hyp(off[1]);
    if w < 1e-4 {
        return None;
    }
    let v = [u[0] + off[0], u[1] + off[1]];
    let (speed, aim) = (v[0].hyp(v[1]), u[0].hyp(u[1]));
    let fast = squid && speed >= STEER_FAST_FROM;
    let cap = if aim < 0.005 {
        if fast {
            STEER_FAST
        } else if squid {
            STEER_STOP * (speed / STEER_SQUID_FULL).powf(STEER_ALPHA).max(0.1)
        } else {
            STEER_STOP
        }
    } else {
        let base =
            if turns_fast && fast && (v[0] * u[0] + v[1] * u[1]) / (speed * aim) < STEER_FAST_COS {
                STEER_FAST
            } else {
                STEER
            };
        let q = (-(v[0] * u[0] + v[1] * u[1]) / (aim * aim)).clamp(0.0, 1.0);
        base * (0.8 + 0.2 * (1.0 - q).powf(STEER_ALPHA))
    };
    let n = dt.min(w / cap);
    let goes = w * n - cap * n * n / 2.0;
    let d = [off[0] / w, off[1] / w];
    let left = (w - cap * dt).max(0.0);
    Some((d, goes, left))
}

/// How much what is lost at a frame of the look counts
fn later(t: i32) -> f32 {
    LATER
        .iter()
        .rev()
        .find(|(from, _)| t >= *from)
        .map_or(1.0, |(_, share)| *share)
}

impl Brain {
    /// A short jump needs a reachable landing and clearance along the way.
    fn step_up_ahead(&self, q: [f32; 3], d: [f32; 2]) -> Option<[f32; 3]> {
        let grid = &self.nav.as_ref()?.grid;
        let high = q[1] + crate::nav::JUMP_UP;
        let ground = |x, z| {
            let (i, j) = grid.cell_of(x, z)?;
            grid.support(i, j, high, false)
        };
        STEP_LOOKS.iter().find_map(|k| {
            let (x, z) = (q[0] + d[0] * k, q[2] + d[1] * k);
            let g = ground(x, z)?;
            if g <= q[1] + crate::nav::STEP {
                return None;
            }
            let (lx, lz) = (x + d[0] * STEP_LANDS, z + d[1] * STEP_LANDS);
            let h = ground(lx, lz)?;
            ((h - g).abs() <= STEP_SPARE
                && h > q[1] + crate::nav::STEP
                && self.air_free([q[0], high, q[2]], d, k + STEP_LANDS))
            .then_some([lx, h, lz])
        })
    }

    /// The small step up on the straight way to a place, from the last low cell before it to where a jump lands: the mind's feet take it once
    /// the way is no longer free ([`Brain::step_up_ahead`]). None with the place before it
    pub(crate) fn step_on_the_way(&self, q: [f32; 3], to: [f32; 3]) -> Option<crate::walls::Up> {
        const LOOK: f32 = 0.25;
        let grid = &self.nav.as_ref()?.grid;
        let d = toward(q, to);
        let top = self.step_up_ahead(q, d)?;
        let far = flat(q, top);
        if far > flat(q, to) + STEP_LANDS {
            return None;
        }
        let foot = (0..=(far / LOOK) as i32).rev().find_map(|k| {
            let k = k as f32 * LOOK;
            let (i, j) = grid.cell_of(q[0] + d[0] * k, q[2] + d[1] * k)?;
            let y = grid.support(i, j, q[1] + crate::nav::STEP, false)?;
            Some(grid.centre(i, j, y))
        })?;
        let (i, j) = grid.cell_of(top[0], top[2])?;
        Some(crate::walls::Up::step(foot, grid.centre(i, j, top[1])))
    }

    /// A flat path can end within one unit while the feet are still too low
    /// to arrive. Use only a short, explicit rise into the goal's level.
    /// The terrain probe must also find space to land in the jump direction.
    pub(crate) fn required_step(
        &self,
        points: &[[f32; 3]],
        q: [f32; 3],
    ) -> Option<crate::walls::Up> {
        let goal = *points.last()?;
        if goal[1] - q[1] <= crate::judge::THERE_HIGH || flat(goal, q) > crate::walls::STEP_KID_TO {
            return None;
        }
        let edge = points
            .windows(2)
            .rev()
            .take_while(|s| flat(s[1], goal) <= 1.0)
            .find(|s| s[1][1] - s[0][1] > crate::nav::STEP)?;
        let up = crate::walls::Up::step(edge[0], edge[1]);
        let rise = up.top[1] - up.base[1];
        if rise > crate::nav::JUMP_UP
            || flat(up.base, up.top) > 1.0
            || flat(up.base, q) > 1.0
            || (up.base[1] - q[1]).abs() > crate::nav::STEP
            || (up.top[1] - goal[1]).abs() > crate::nav::STEP
            || up.passed(q)
        {
            return None;
        }
        let landing = self.step_up_ahead(q, toward(up.base, up.top))?;
        ((landing[1] - up.top[1]).abs() <= crate::nav::STEP && flat(landing, up.top) <= 1.0)
            .then_some(up)
    }

    /// A later stage of [`Then::Refill`]: to the nearest of our ink by the map's way, a swim with the gun on what meets the way, then on away
    /// from what comes over it, the swim filling the tank: no stand where what chases gets to the feet
    fn refill_stage(&self, look: &Look, st: &mut State, stage: (i32, i32)) {
        let Some((at, frames)) = self.ours_near(look, st) else {
            return;
        };
        let until = st.t + stage.0;
        st.over = Some((st.q, 0.0, at, frames.max(1.0)));
        let mv = Move {
            way: Way::Over(at, frames),
            swim: true,
            gun: MoveGun::Silent,
            sheer: false,
            does_plan: false,
            ring: Ring::Held,
            then_over: None,
        };
        let arrive = (frames.ceil() as i32).clamp(stage.1, stage.0);
        st.refilling = true;
        self.advance(look, st, &mv, arrive, stage.1, false);
        // A way steered from where the feet were going gets there a few frames after its own ([`STEER`]): on to it first
        while st.over.is_some() && st.t < until && st.dead_at.is_none() {
            self.advance(look, st, &mv, stage.1, stage.1, false);
        }
        if st.t < until && st.dead_at.is_none() {
            self.advance(look, st, &mv, until - st.t, stage.1, true);
        }
        st.refilling = false;
    }

    /// The nearest of our ink to a place of the mind's, among the places there are to be (`Brain::plan_places`), and its frames from there:
    /// the flood's from the feet as they are, by how far each is from where the mind has them. None with none on our ink
    fn ours_near(&self, look: &Look, st: &State) -> Option<([f32; 3], f32)> {
        let q = st.q;
        let feet = look.w.pos();
        self.places
            .iter()
            .filter(|d| !d.up && self.run_owner(look, st, d.at) == Owner::Ours)
            .map(|d| {
                let frames = d.frames * dist(q, d.at) / dist(feet, d.at).max(1.0);
                (d.at, frames)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// How far along a way from a place the sea is, out to so far ([`sea_along`]). None with no map, or no sea within that
    pub(crate) fn sea_along(&self, q: [f32; 3], way: [f32; 2], most: f32) -> Option<f32> {
        let nav = self.nav.as_ref()?;
        sea_along(&nav.grid, nav.water, q, way, most)
    }

    /// Whether a step takes the feet into the column of a Fish Stick that stands, nearer to its axis than they are
    fn enters_post(&self, q: [f32; 3], to: [f32; 3]) -> bool {
        self.posts_feet.iter().any(|post| post.enters(q, to))
    }

    /// Air can cross a void. A cell whose lowest surface is above the
    /// feet is solid even when its vertical face is in a neighbour.
    fn air_free(&self, q: [f32; 3], d: [f32; 2], len: f32) -> bool {
        let Some(nav) = self.nav.as_ref() else {
            return true;
        };
        let to = [q[0] + d[0] * len, q[1], q[2] + d[1] * len];
        if self.enters_post(q, to) {
            return false;
        }
        nav.grid.across(q, to, |i, j| {
            !nav.grid.wall(i, j, q[1] + WALL_FROM, q[1] + WALL_TO)
                && (nav.grid.surface(i, j, 0).is_nan()
                    || nav.grid.support(i, j, q[1], false).is_some())
        })
    }

    pub(crate) fn step_free(&self, q: [f32; 3], d: [f32; 2], len: f32, sheer: bool) -> bool {
        // Off a Lid's top the feet go wherever they like, and come down there
        if crate::lidtop::holds(q) {
            return true;
        }
        let to = [q[0] + d[0] * len, q[1], q[2] + d[1] * len];
        self.stride_free(q, to, sheer)
    }

    /// Whether there is ground a step's height from the feet all the way to a place, a face in its cells or not; with `falls` at any level under them
    pub(crate) fn ground_to(&self, q: [f32; 3], to: [f32; 3], falls: bool) -> bool {
        self.nav.as_ref().is_none_or(|nav| {
            nav.grid.across(q, to, |i, j| {
                nav.grid
                    .support(i, j, q[1] + crate::nav::STEP, false)
                    .is_some_and(|g| {
                        g >= nav.water + IN_THE_AIR && (falls || q[1] - g <= crate::nav::STEP)
                    })
            })
        })
    }

    fn stride_free(&self, q: [f32; 3], to: [f32; 3], sheer: bool) -> bool {
        let Some(nav) = self.nav.as_ref() else {
            return true;
        };
        if self.enters_post(q, to) {
            return false;
        }
        let clear = |i, j| !nav.grid.wall(i, j, q[1] + WALL_FROM, q[1] + WALL_TO);
        let holds = |(i, j)| {
            nav.grid
                .support(i, j, q[1] + crate::nav::STEP, false)
                .is_some_and(|g| g >= nav.water + IN_THE_AIR || (sheer && q[1] - g > OFF_A_HEIGHT))
        };
        // The body rests on a rim with its centre out over the water: a step back onto ground is
        // free over what is between
        let end = nav.grid.cell_of(to[0], to[2]);
        let own = nav.grid.cell_of(q[0], q[2]);
        if let Some(own) = own {
            if !holds(own) {
                return end.is_some_and(holds) && nav.grid.across(q, to, clear);
            }
            // A cell with a face in it is no wall to feet that stand there: with a kid's short
            // steps they never got out of one
            if end == Some(own) {
                return true;
            }
        }
        // Nor to a longer one out of it: by the kerb on the west rim of the 19.5 platform, a tenth
        // under its top, a squid's steps were free no way at all and the feet stood a second there
        // till they slid off it into the water, HP 1000
        nav.grid.across(q, to, |i, j| {
            (own == Some((i, j)) || clear(i, j)) && holds((i, j))
        })
    }

    /// Where a knock of `len` along a way takes feet at `q`, and whether it takes them into the
    /// water: on in half-unit steps over drops and up to a step's height, a wall stopping it, the
    /// feet on the ground they come to; ground under the water or none drowns the player
    /// there
    pub(crate) fn knocked_to(&self, q: [f32; 3], way: [f32; 2], len: f32) -> ([f32; 3], bool) {
        let Some(nav) = self.nav.as_ref() else {
            return ([q[0] + way[0] * len, q[1], q[2] + way[1] * len], false);
        };
        let mut at = q;
        let mut gone = 0.0;
        let walled = |x: f32, z: f32, y: f32| {
            nav.grid
                .cell_of(x, z)
                .is_some_and(|(ix, iz)| nav.grid.wall(ix, iz, y + WALL_FROM, y + WALL_TO))
        };
        while gone < len {
            let d = KNOCK_LOOK_STEP.min(len - gone);
            let (mut x, mut z) = (at[0] + way[0] * d, at[2] + way[1] * d);
            if nav.grid.cell_of(x, z).is_none() {
                return ([x, at[1], z], true);
            }
            if walled(x, z, at[1]) {
                // Along the wall by the law: the step's part along the axis that is free, the
                // larger first, as the game's collision response slides the feet along one
                let along = [(at[0] + way[0] * d, at[2]), (at[0], at[2] + way[1] * d)];
                let order = if way[0].abs() >= way[1].abs() {
                    [along[0], along[1]]
                } else {
                    [along[1], along[0]]
                };
                match order.into_iter().find(|&(sx, sz)| !walled(sx, sz, at[1])) {
                    Some((sx, sz)) => (x, z) = (sx, sz),
                    None => break,
                }
            }
            let Some((i, j)) = nav.grid.cell_of(x, z) else {
                return ([x, at[1], z], true);
            };
            match nav.grid.support(i, j, at[1] + crate::nav::STEP, false) {
                None if !nav.grid.surface(i, j, 0).is_nan() => break,
                Some(g) if g >= nav.water + IN_THE_AIR => at = [x, g, z],
                _ => return ([x, nav.water, z], true),
            }
            gone += d;
        }
        (at, false)
    }

    /// What the gun in the mind fires at from a place, by its place in the comers: what it is on
    /// while that is there, else the nearest it has a line to. What it stands on is no line: from a
    /// Fish Stick's top what is under the rim cannot be hit The points near the feet the first
    /// score ranks best, apart from each other, each with the gun on the boss it would be shot from
    /// there
    fn best_points(
        &self,
        w: &World,
        fc: &Forecast,
        look: &Look,
        all: &[Proposal],
    ) -> Vec<(crate::stands::Place, MoveGun)> {
        if self.points.is_empty() {
            return Vec::new();
        }
        let gone = w.f.saturating_sub(self.places_f) as f32;
        // Held on a wall now, staying there is one of them
        let held = self
            .wall
            .as_ref()
            .filter(|_| crate::walls::on_wall(w))
            .and_then(|m| {
                m.up.hold.map(|h| crate::stands::Place {
                    at: [m.up.face[0], h, m.up.face[2]],
                    frames: gone + 1.0,
                    up: true,
                    wall: Some(m.up),
                })
            });
        let mut bosses: Vec<BossShots> = all
            .iter()
            .filter_map(|p| p.shot)
            // From there, not from here: its reach and line are the point's
            .filter(|s| s.class <= GunClass::Task && !s.bomb)
            .filter_map(|s| self.boss_shots(&s, w))
            .collect();
        bosses.dedup_by_key(|b| b.key);
        let mut ranked: Vec<(f32, crate::stands::Place, Option<BossShots>)> = self
            .points
            .iter()
            .chain(held.iter())
            .map(|d| {
                let arrive = if d.wall.is_some() && Some(d.at) == held.map(|h| h.at) {
                    (d.frames - gone).max(1.0)
                } else {
                    self.frames_from_here(d, w.pos())
                };
                let q = d.at;
                let mut score = -arrive * POINT_FRAME;
                // What lands there once the feet are there
                if fc
                    .zones
                    .iter()
                    .any(|z| z.holds(q, 0.5) && z.frames >= arrive)
                {
                    score -= look.dead;
                }
                // What chases is no part of it: the race's, with the gun on it on the way,
                // whichever point is taken
                if self.paint.ours(q[0], q[2], w.f) {
                    score += POINT_OURS;
                }
                // Where the feet go serves what they do next: the way from there to the plan's
                // first task With nothing due, home is where they serve it
                let serves = look
                    .plan
                    .as_ref()
                    .map(|plan| plan.place)
                    .or(finite(self.home).then_some(self.home));
                if let Some(at) = serves {
                    score -= (flat(q, at) - flat(w.pos(), at)).max(0.0) / SWIM * POINT_FRAME;
                }
                // A boss's kill from there, in its window
                let boss = bosses
                    .iter()
                    .filter(|b| {
                        b.tells_from(q)
                            && arrive + gun_up() + b.frames <= b.until
                            && self.shot_line(q, b.at, b.radius, b.rim.as_ref())
                    })
                    .map(|b| {
                        (
                            EGG_VALUE * b.worth * (-(arrive + b.frames) / PLAN_FADES).exp(),
                            *b,
                        )
                    })
                    .max_by(|a, b| a.0.total_cmp(&b.0));
                score += boss.map_or(0.0, |b| b.0);
                (
                    score,
                    crate::stands::Place {
                        frames: arrive,
                        ..*d
                    },
                    boss.map(|b| b.1),
                )
            })
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut out: Vec<(crate::stands::Place, MoveGun)> = Vec::with_capacity(POINTS_TRIED);
        for (_, d, boss) in ranked {
            if out.len() >= POINTS_TRIED {
                break;
            }
            if out.iter().any(|(o, _)| dist(o.at, d.at) < POINTS_APART) {
                continue;
            }
            out.push((d, boss.map_or(MoveGun::Silent, MoveGun::Boss)));
        }
        out
    }

    /// A downed Scrapper in reach and in the line of fire is kept down by a tap from wherever the
    /// feet are, as the gun does whatever the feet do (`tactics::scrapper`'s `hold_fire`, a tap
    /// before its 240 frames run out): only its rear's shots kill, but none is needed to keep the
    /// window open
    fn keep_down(&self, st: &mut State, mv: &Move) {
        if st.in_air
            || st.ink < INK_FLOOR
            || matches!(
                mv.gun,
                MoveGun::Silent | MoveGun::Elsewhere | MoveGun::Chain | MoveGun::Strip
            )
        {
            return;
        }
        let (t, q) = (st.t as f32, st.q);
        if let Some(b) = st.boss.as_mut()
            && let Some(keep) = b.kept_by_hits
            && t <= b.until
            && gun::reaches(q, b.at, b.radius)
            && self.shot_line(q, b.at, b.radius, b.rim.as_ref())
        {
            b.until = b.until.max(t + keep - crate::tactics::SCRAPPER_TAP_AT);
        }
    }

    /// The modelled gun's shot at a frame of the look: the aim stepped by the camera law onto a point
    /// from where it was stepped to ([`crate::control::AimAhead`]: the drive's bearing and its
    /// `gun::solve` pitch, a frame at a time), the trigger down only as the look holds it
    /// ([`look_fires`]), and then the shot by the game's law ([`crate::shot::Action::fire`]: the
    /// spread's draw at the frame, the bias, the feet's motion) swept against the body
    /// and the stage ([`crate::shot::sweep`])
    #[allow(clippy::too_many_arguments)]
    fn fired_shot(
        &self,
        look: &Look,
        st: &mut State,
        shot_t: f32,
        point: [f32; 3],
        body: crate::shot::Body,
        cap: f32,
        record: u16,
        radius: f32,
    ) -> Option<f32> {
        // A Fish Stick's fish by the law: each shot its own, the fish going round between them
        let fish = st
            .boss
            .filter(|_| record == ON_BOSS)
            .and_then(|b| b.fish.map(|f| (b, f)));
        // Every other shot over the spread's own law, not one draw
        let all = !crate::shot::drawn();
        if let Some((t, r, d)) = st.fired_last
            && t == st.t
            && r == record
            && st.t > FIRED_EVERY_FROM
            && fish.is_none()
            && !(record == ON_BOSS && st.boss.is_some_and(|b| st.parts_of(b.key).is_some()))
            && (!all || st.fired_odds.is_some())
        {
            st.aim_t = st.aim_t.max(shot_t);
            st.shot_last = shot_t;
            if let Some((flight, body)) = st.own_last {
                self.own_fires(look, st, flight, body, shot_t);
            }
            // Over the spread's law the first shot's outcomes again, into the target's cases
            if all && let Some(shot) = st.fired_odds.take() {
                let d = self.odds_take(st, record, &shot);
                st.fired_odds = Some(shot);
                return Some(d);
            }
            return Some(d);
        }
        let q = st.q;
        let frames = (shot_t - st.aim_t).clamp(0.0, 60.0) as u32;
        let flat_aim = |a: &crate::control::AimAhead| {
            let d = a.aim();
            [d[0], d[2]]
        };
        // The pitch the drive asks for, from the aim on its bearing (the muzzle's side by the aim moves it little: once a shot)
        // A Steel Eel's driver under the law: its solids, and its lead by the intercept of the shot's own flight, the hands' rule
        let solids = self.driver_solids(look, st, record);
        let (to, wanted) =
            self.drives_aim(q, point, &body, radius, record == ON_BOSS, solids.is_some());
        for _ in 0..frames {
            let b = st.aim_ahead.bearing_to(to);
            if st.aim_ahead.settled(b, wanted) {
                break;
            }
            st.aim_ahead.frame(b, cap, wanted);
        }
        st.aim_t = st.aim_t.max(shot_t);
        st.aim = flat_aim(&st.aim_ahead);
        st.pitch = st.aim_ahead.aim_pitch();
        // A Steel Eel's driver by the game's solids: its own boxes where the run has its body, and
        // the trigger down only while the shot the aim as it is would fire meets the driver before
        // them and the stage, the hands' own rule, in place of the hold within
        // [`crate::brain::HOLD_AIM`]
        let fires = match solids.as_deref() {
            Some(solids) => crate::shot::driver_shot_on(
                &crate::shot::Launch::of(
                    q,
                    [st.vel_was[0], 0.0, st.vel_was[1]],
                    st.aim_ahead.aim(),
                    st.aim_ahead.aim_pitch(),
                ),
                &body,
                solids,
                self.nav.as_ref().map(|n| &n.grid),
            ),
            // A trigger given is down whatever the look's hold of the aim
            None if given_gun() => true,
            None => look_fires(
                st.aim_ahead.bearing_to(to),
                wanted,
                st.aim_ahead.aim_pitch(),
            ),
        };
        if !fires {
            return None;
        }
        if record == ON_BOSS
            && let Some(b) = st.boss
            && st.parts_of(b.key).is_some()
            && solids.is_none()
        {
            let launch = crate::shot::Launch::of(
                q,
                [st.vel_was[0], 0., st.vel_was[1]],
                st.aim_ahead.aim(),
                st.aim_ahead.aim_pitch(),
            );
            if !self.part_trigger(look, st, &b, &body, launch, shot_t as i32) {
                return None;
            }
        }
        self.released(
            look,
            st,
            shot_t,
            body,
            record,
            &solids.unwrap_or_default(),
            q,
        )
    }

    /// After the camera and trigger, shared by the look and the recorded-launch gate.
    #[allow(clippy::too_many_arguments)]
    fn released(
        &self,
        look: &Look,
        st: &mut State,
        shot_t: f32,
        body: crate::shot::Body,
        record: u16,
        solids: &[crate::shot::Solid],
        q: [f32; 3],
    ) -> Option<f32> {
        let fish = st
            .boss
            .filter(|_| record == ON_BOSS)
            .and_then(|b| b.fish.map(|f| (b, f)));
        let all = !crate::shot::drawn();
        st.action
            .idle((shot_t - st.shot_last - gun::shot_frames()).max(0.0));
        st.shot_last = shot_t;
        let vel = [st.vel_was[0], 0.0, st.vel_was[1]];
        // The action as the shot leaves, for its odds over the spread
        let shaped = (st.action.bias, st.action.jump, st.action.off);
        let mut flight = st.fire(q, vel);
        let grid = self.nav.as_ref().map(|n| &n.grid);
        if record == ON_BOSS
            && let Some(b) = st.boss
            && st.parts_of(b.key).is_some()
        {
            return Some(self.parts_shot(look, st, &b, &body, flight, shot_t, solids));
        }
        if let Some((b, f)) = fish {
            {
                let launch =
                    crate::shot::Launch::of(q, vel, st.aim_ahead.aim(), st.aim_ahead.aim_pitch());
                return Some(self.law_fish_odds(
                    look,
                    st,
                    (&b, &f),
                    (launch, shaped, flight),
                    shot_t,
                    grid,
                ));
            }
        }
        let from = flight;
        let most = crate::shot::LOB_AGES;
        if all {
            // Our own paint is the drawn flight's, to where it meets the body
            {
                let met = crate::shot::meets_body(&mut flight, None, &body, most);
                self.own_fires(look, st, from, met, shot_t);
            }
            let launch =
                crate::shot::Launch::of(q, vel, st.aim_ahead.aim(), st.aim_ahead.aim_pitch());
            let shot = crate::shot::body_odds_first(&launch, shaped, &body, solids, grid, most);
            st.fired_last = Some((st.t, record, 0.0));
            st.fired_age = shot.age;
            let d = self.odds_take(st, record, &shot);
            st.fired_odds = Some(shot);
            return Some(d);
        }
        let met = crate::shot::meets_body_first(&mut flight, None, &body, solids, most);
        self.own_fires(look, st, from, met, shot_t);
        let Some(age) = met else {
            st.fired_last = Some((st.t, record, 0.0));
            st.fired_age = 0.0;
            return Some(0.0);
        };
        let quarter = |v: f32| (v * 4.0).round() as i32;
        let key = [
            quarter(q[0]),
            quarter(q[1]),
            quarter(q[2]),
            quarter(flight.at[0]),
            quarter(flight.at[1]),
            quarter(flight.at[2]),
            // A lob and a straight shot meet the stage apart
            quarter(st.aim_ahead.aim_pitch() * 4.0),
        ];
        let known = self.stage_now.borrow().get(&key).copied();
        let blocked = known.unwrap_or_else(|| {
            let mut again = from;
            let blocked = grid.is_some()
                && crate::shot::meets_body_first(&mut again, grid, &body, solids, most).is_none();
            self.stage_now.borrow_mut().insert(key, blocked);
            blocked
        });
        let d = if blocked {
            0.0
        } else {
            crate::shot::damage_at(age)
        };
        st.fired_last = Some((st.t, record, d));
        st.fired_age = age as f32;
        Some(d)
    }

    /// The kill's frames left are its frames by the fish alive as an expectation, of those alive as
    /// the look began; it is had at the first shot after which all are dead in half the cases or
    /// more, the median of the last one's death ([`crate::fishlaw::KILL_AT`]); given back as the
    /// damage that takes off ([`Brain::fired_shot`]'s answer)
    fn law_fish_odds(
        &self,
        look: &Look,
        st: &mut State,
        (b, fish): (&BossShots, &crate::fishlaw::Fish),
        (launch, shaped, drawn): (crate::shot::Launch, (f32, i32, bool), crate::shot::Flight),
        shot_t: f32,
        grid: Option<&crate::terrain::Grid>,
    ) -> f32 {
        use crate::fishlaw::{Contact, Fish, FishOdds};
        let mut odds = match st.fish_odds.take() {
            Some((key, odds)) if key == b.key => odds,
            _ => FishOdds::sure(fish.hp),
        };
        // Our own paint is the drawn flight's, to its first contact against the fish likelier alive than not
        {
            let likely: [i32; gameplay_data::state::WEAK_POINTS] =
                core::array::from_fn(|k| i32::from(odds.alive_chance(k) > 0.5));
            let met = match crate::fishlaw::first_contact(fish, &likely, drawn, shot_t, grid) {
                Contact::Fish(_, age) | Contact::Column(age) => Some(age),
                Contact::Stage(_) | Contact::Nothing => None,
            };
            self.own_fires(look, st, drawn, met, shot_t);
        }
        let outcomes = crate::fishlaw::shot_odds(fish, &odds, &launch, shot_t, shaped, grid);
        st.fired_last = Some((st.t, ON_BOSS, 0.0));
        st.fired_age = crate::fishlaw::met_age(&outcomes);
        odds.shot(&outcomes);
        let left = if odds.all_dead() >= crate::fishlaw::KILL_AT {
            -1.0
        } else {
            b.frames * odds.alive_mean() / Fish::alive(&fish.hp).max(1) as f32
        };
        st.fish_odds = Some((b.key, odds));
        // What the shots on their way take off when they land is taken off already
        let landing: f32 = st.in_flight[..st.in_flight_n]
            .iter()
            .map(|(_, d)| d)
            .sum::<f32>()
            * gun::shot_frames()
            / gun::shot_damage();
        (st.boss_left - landing - left).max(0.0) * gun::shot_damage() / gun::shot_frames()
    }

    /// A shot's outcomes over the spread's own law into its target's HP as cases
    /// ([`crate::shot::HpOdds`]): a lesser's by its record, from its HP as the first such shot
    /// finds it; a boss's for the boss they are of, from its kill's frames of shots as the look
    /// began, as damage
    fn odds_take(&self, st: &mut State, record: u16, shot: &crate::shot::BodyOdds) -> f32 {
        use crate::shot::HpOdds;
        let (frames, damage) = (gun::shot_frames(), gun::shot_damage());
        if record == ON_BOSS {
            let Some(b) = st.boss else {
                return 0.0;
            };
            let mut odds = match st.boss_odds.take() {
                Some((key, odds)) if key == b.key => odds,
                _ => HpOdds::sure(b.frames * damage / frames),
            };
            odds.shot(&shot.outcomes);
            let left = if odds.dead() >= crate::fishlaw::KILL_AT {
                -1.0
            } else {
                odds.left_mean() * frames / damage
            };
            st.boss_odds = Some((b.key, odds));
            let landing: f32 = st.in_flight[..st.in_flight_n]
                .iter()
                .map(|(_, d)| d)
                .sum::<f32>()
                * frames
                / damage;
            return (st.boss_left - landing - left).max(0.0) * damage / frames;
        }
        let Some(c) = st.comers.iter_mut().find(|c| c.record == record) else {
            return 0.0;
        };
        let hp = c.hp;
        let odds = c.odds.get_or_insert_with(|| HpOdds::sure(hp));
        odds.shot(&shot.outcomes);
        let left = if odds.dead() >= crate::fishlaw::KILL_AT {
            -1.0
        } else {
            odds.left_mean()
        };
        hp - left
    }

    fn own_fires(
        &self,
        look: &Look,
        st: &mut State,
        flight: crate::shot::Flight,
        body: Option<u32>,
        shot_t: f32,
    ) {
        st.own_last = Some((flight, body));
        st.own.fire(flight, look.w.f as i32 + shot_t as i32, body);
    }

    /// Our own shots on their way over a step's frames, and the feet at its end
    fn own_steps(&self, look: &Look, st: &mut State, step: i32) {
        if let Some(paint) = &mut st.paint_run {
            paint.land(st.t);
        }
        if let Some(nav) = self.nav.as_ref()
            && st.own.any_flying()
        {
            for k in 0..step {
                let at = look.w.f as f32 + (st.t - step + k + 1) as f32;
                st.own.step(&nav.grid, nav.water, at);
            }
        }
        if let Some(paint) = &mut st.paint_run
            && !st.own.stamps.is_empty()
        {
            paint.shots(&mut st.own.stamps);
            paint.land(st.t);
        }
    }

    /// The way the drive's aim goes onto a point that moves as a body does, and its `aim_pitch`: straight where the arc there is clear, the
    /// body led by the shot's flight for a boss ([`crate::brain`]'s `lead_of`), else by a lob over what is in the way, led by the lob's own
    fn drives_aim(
        &self,
        q: [f32; 3],
        point: [f32; 3],
        body: &crate::shot::Body,
        radius: f32,
        boss: bool,
        eel: bool,
    ) -> ([f32; 2], f32) {
        // An Eel's driver under the law: led by the intercept of the shot's own flight
        // ([`crate::brain::driver_intercept`]) along its way, the hands' own rule
        let led_at = |t: f32| Some(crate::geom::along(point, body.v, t));
        let straight_at = if eel {
            crate::brain::driver_intercept(q, led_at, None).unwrap_or(point)
        } else if boss {
            crate::geom::along(
                point,
                body.v,
                gun::flight_frames(dist(q, point)) + crate::brain::LINE_TO_SHOT,
            )
        } else {
            point
        };
        let solved = |at: [f32; 3]| gun::solve(q, toward(q, at), at);
        let straight = solved(straight_at);
        let mut aim = (toward(q, straight_at), straight.pitch.clamp(-1.0, 1.0));
        let Some(nav) = self.nav.as_ref() else {
            return aim;
        };
        let quarter = |v: f32| (v * 4.0).round() as i32;
        let lob = |at: [f32; 3], solution: &gun::Solution| -> Option<f32> {
            let key = [q[0], q[1], q[2], at[0], at[1], at[2]].map(quarter);
            if let Some(known) = self.lobs_now.borrow().get(&key) {
                return *known;
            }
            let found = (!arc_clear(nav, solution.muzzle, at, solution.pitch))
                .then(|| self.lob_on_stage(solution, at, radius, None))
                .flatten();
            self.lobs_now.borrow_mut().insert(key, found);
            found
        };
        if let Some(pitch) = lob(straight_at, &straight) {
            aim.1 = pitch.clamp(-1.0, 1.0);
            if let Some(frames) =
                gun::lob_frames(gun::elevation_of(pitch), point[1] - straight.muzzle[1])
                && frames > gun::flight_frames(dist(q, point))
            {
                let led = if eel {
                    crate::brain::driver_intercept(q, led_at, Some(pitch)).unwrap_or_else(|| {
                        crate::geom::along(point, body.v, frames + crate::brain::LINE_TO_SHOT)
                    })
                } else {
                    crate::geom::along(point, body.v, frames + crate::brain::LINE_TO_SHOT)
                };
                if let Some(pitch) = lob(led, &solved(led)) {
                    aim = (toward(q, led), pitch.clamp(-1.0, 1.0));
                }
            }
        }
        aim
    }

    /// A Steel Eel's own solids for a shot at its driver, where the run has its body ([`eel_body`],
    /// [`crate::shot::eel_solids`]): only, for the boss the gun is on, when that boss is an Eel
    fn driver_solids(
        &self,
        look: &Look,
        st: &State,
        record: u16,
    ) -> Option<Vec<crate::shot::Solid>> {
        if record != ON_BOSS {
            return None;
        }
        let b = st.boss?;
        if !(b.key == SPAWNED_EEL)
            && !look
                .w
                .foes
                .iter()
                .any(|s| s.key() == b.key && s.raw.kind == crate::world::KIND_EEL)
        {
            return None;
        }
        let points = eel_body(look, st).filter(|p| p.len() >= 2)?;
        Some(crate::shot::eel_solids(&points))
    }

    fn driver_clear(&self, q: [f32; 3], driver: [f32; 3], blocked: impl FnOnce() -> bool) -> bool {
        gun::reaches(q, driver, crate::tactics::EEL_DRIVER_WIDE)
            && !blocked()
            && self.shot_line(q, driver, crate::tactics::EEL_DRIVER_WIDE, None)
    }

    /// A comer's receiver for the modelled shot, going on to the feet at its pace while it does not bite
    fn comer_body(c: &Comer, q: [f32; 3]) -> Option<crate::shot::Body> {
        if let Some(b) = lives::body(c) {
            return Some(b);
        }
        let v = if c.biting.is_some() || c.rest > 0.0 {
            [0.0; 3]
        } else {
            let t = toward(c.pos, q);
            [t[0] * c.speed, 0.0, t[1] * c.speed]
        };
        crate::shot::lesser_body(c.kind, c.pos, c.fwd, v)
    }

    /// Where the gun aims at the boss it is on at a frame of the look, and its receiver there: an Eel's driver where it is then, any other the
    /// point of its shot
    fn boss_target(
        look: &Look,
        b: &BossShots,
        q: [f32; 3],
        t: f32,
        body: Option<&[[f32; 3]]>,
    ) -> ([f32; 3], crate::shot::Body) {
        let mut v = [0.0; 3];
        let at = match look.fc.eel.as_ref() {
            Some(eel)
                if look
                    .w
                    .foes
                    .iter()
                    .any(|s| s.key() == b.key && s.raw.kind == crate::world::KIND_EEL) =>
            {
                let under = |t: f32| {
                    b.driver_on(eel, body)
                        .unwrap_or_else(|| eel.under_driver(t, b.tail_toward))
                };
                let at = eel.driver_over(under(t));
                {
                    let on = eel.driver_over(eel.under_driver(t + DRIVER_STEP, b.tail_toward));
                    let now = eel.driver_over(eel.under_driver(t, b.tail_toward));
                    v = core::array::from_fn(|i| (on[i] - now[i]) / DRIVER_STEP);
                }
                at
            }
            // A Fish Stick's fish by the law: the spot from the feet that fire, as the drive's and the hands' ([`crate::fishlaw::spot`])
            _ => b
                .fish
                .and_then(|f| crate::fishlaw::spot(f.axis, q))
                .unwrap_or(b.at),
        };
        (
            at,
            crate::shot::Body {
                a: at,
                b: at,
                r: b.receiver,
                v,
            },
        )
    }

    /// The boss's shots that have landed by now take their damage
    fn boss_shots_land(&self, look: &Look, st: &mut State) {
        let mut kept = 0;
        for k in 0..st.in_flight_n {
            let (at, d) = st.in_flight[k];
            if at > st.t as f32 {
                st.in_flight[kept] = (at, d);
                kept += 1;
            } else {
                if let Some(b) = st.boss
                    && let Some(parts) = st.parts.iter_mut().find(|p| p.key == b.key)
                    && let Some(hp) = parts.land(at)
                {
                    st.boss_left = hp as f32 * gun::shot_frames() / gun::shot_damage();
                } else {
                    st.boss_left -= gun::shot_frames() * d / gun::shot_damage();
                }
                self.boss_shot_lands(look, st);
            }
        }
        st.in_flight_n = kept;
    }

    /// What a shot that lands on the boss does but for its damage: the window it keeps open, and the kill
    fn boss_shot_lands(&self, look: &Look, st: &mut State) {
        self.boss_damage_lands(look, st, true);
    }

    /// A column can finish the same kill without the fitted gun's
    /// uncertainty about reaching the driver within its firing window.
    fn boss_damage_lands(&self, look: &Look, st: &mut State, from_gun: bool) {
        // A downed Scrapper stays down 240 frames from each hit, as in the game: its window in the
        // mind closed where it was at the look's start, so that the rear's shots begun after a
        // fight with what came stopped half done
        if let Some(b) = st.boss.as_mut()
            && let Some(keep) = b.kept_by_hits
        {
            b.until = b.until.max(st.t as f32 + keep);
        }
        if st.boss_left <= 0.0 && st.boss_dead.is_none() {
            st.boss_dead = Some(st.t);
            st.boss_dead_q = Some(st.q);
            if let Some(b) = st.boss {
                let actor = st.bosses_at.iter_mut().find(|a| a.key == b.key);
                let kind = actor
                    .as_ref()
                    .map(|a| a.kind)
                    .or_else(|| {
                        look.w
                            .foes
                            .iter()
                            .find(|s| s.key() == b.key)
                            .map(|s| s.raw.kind)
                    })
                    .unwrap_or(crate::world::KIND_EEL);
                if let Some(sp) = st.spawner.as_mut() {
                    sp.killed(kind);
                }
                if let Some(actor) = actor {
                    // A killed pilot preempts Charge or Fall with a fresh Crash sender.
                    if kind == crate::world::KIND_LID {
                        actor.law = crate::bosslaw::Law::Lid(crate::bosslaw::Lid::of_row(
                            crate::bosslaw::LID_CRASH,
                            0.,
                        ));
                    } else {
                        actor.law = crate::bosslaw::Law::Held;
                    }
                }
                if kind == KIND_STINGER
                    && let Some(i) = look.salvo_of(st, b.key)
                {
                    st.salvos_gone[i] = Some(look.salvos[i].record);
                }
                if kind == crate::world::KIND_PILLAR {
                    st.fish_hit |= look.fish_shots.cancelled_by(b.key, st.t);
                }
            }
            // An Eel dies at its driver, its one receiver, and its head bites no more: in the mind
            // it went on after the feet and bit them to death on the step's top where its kill had
            // been done A driver's kill is done in the game within as many frames of fire as the
            // look's only half the time: it counts by how likely it is done before its window
            // shuts, and the head is gone only where it likelier is
            if killed_boss(look, st, crate::world::KIND_EEL).is_some() {
                if !from_gun {
                    st.boss_sure = 1.0;
                }
                if st.boss_sure > 0.5 {
                    st.eel_died = st
                        .comers
                        .iter()
                        .find(|c| c.kind == crate::world::KIND_EEL)
                        .map(|c| (eel_actor(c), c.fwd, st.t));
                    if let Some(c) = st.comers.iter().find(|c| c.kind == crate::world::KIND_EEL) {
                        st.dying_motion = Some(dying::Motion::killed(c.clone()));
                    }
                    st.comers.retain(|c| c.kind != crate::world::KIND_EEL);
                }
            }
            // A Steelhead's kill is its bomb popped on it: the throw to come goes nowhere (one thrown is on its way)
            if let Some(at) = killed_boss(look, st, KIND_STEELHEAD) {
                // And its death's blast takes the lessers by it
                st.blasts.push((st.t + 2, at));
            }
        }
    }

    /// A step's fire: as it stands or backs, shots while there is something in reach, the trigger held
    fn fire_step(&self, look: &Look, st: &mut State, mv: &Move, dt: f32, ring_held: bool) {
        let q = st.q;
        // What the gun goes on first is what the drive is to fire at, the look having weighed it
        // ([`Outcome::gun_first`]); while the move's bomb is still to leave the hands have R and
        // the gun is on nothing, its first target only after the release: the look had the gun on a
        // Chum from its first step of a throw's wait, the drive fired at it with the camera off the
        // launcher, and no bomb went Till then only what bites before the release has it, which the
        // drive meets as the look does: the throw waits for the aim's turn back onto the launcher
        // after it
        let bomb_due = st.boss.and_then(|b| {
            b.bomb_from
                .map(|(_, release)| release)
                .filter(|release| st.bombs == 0 && (st.t as f32) < release.max(st.bomb_back))
                .map(|_| b.due)
        });
        let bomb_to_go = bomb_due.is_some();
        // And only with the bomb's ink and the shot's in the tank: short of it the throw waits on
        // the tank, which a shot puts off
        let before_release = |st: &State, k: usize| {
            bomb_due.is_none_or(|due| {
                st.ink >= BOMB_INK + gun::shot_ink()
                    && bites_before(&st.comers[k], q, due.max(st.bomb_back) - st.t as f32)
            })
        };
        if st.gun_first.is_none() && !ring_held && mv.gun != MoveGun::Elsewhere {
            let (target, on_boss) = self.gun_pick(look, st, mv, q);
            let target = target.filter(|&k| before_release(st, k));
            let on_boss = on_boss && !bomb_to_go;
            if !bomb_to_go || target.is_some() {
                note_gun_first(
                    look,
                    st,
                    if on_boss {
                        Some(ON_BOSS)
                    } else {
                        target.map(|k| st.comers[k].record)
                    },
                );
            }
        }
        st.shots_due += dt;
        while st.shots_due >= gun::shot_frames() {
            st.shots_due -= gun::shot_frames();
            if ring_held || mv.gun == MoveGun::Elsewhere {
                st.ink -= gun::shot_ink();
                continue;
            }
            let (target, on_boss) = self.gun_pick(look, st, mv, q);
            // A given trigger's shot goes where the camera is, whatever the mind would pick:
            // launched with the spread's own draw at its frame and flown from the next
            // frame on till it meets a lesser or the stage ([`fly_given`]); a boss the gun is on
            // keeps its own shots
            if !on_boss && given_flight() {
                let shot_t = st.t as f32 - st.shots_due.max(0.0);
                st.action
                    .idle((shot_t - st.shot_last - gun::shot_frames()).max(0.0));
                st.shot_last = shot_t;
                st.aim_t = st.aim_t.max(shot_t);
                let vel = [st.vel_was[0], 0.0, st.vel_was[1]];
                let sim = look.w.f as i32 + shot_t as i32;
                let flight = st.fire(q, vel);
                self.own_fires(look, st, flight, None, shot_t);
                st.ink -= gun::shot_ink();
                st.flying.push(GivenShot {
                    flight,
                    key: (0, 0, sim),
                });
                continue;
            }
            // With the trigger and the aim given, the lesser the aim is on
            let target = if !on_boss && given_gun() {
                self.aimed_comer(st, q).or(target)
            } else {
                target
            };
            let target = target.filter(|&k| before_release(st, k));
            if bomb_to_go && target.is_none() {
                st.shots_due = st.shots_due.min(0.0);
                break;
            }
            let turned_to = match target {
                _ if on_boss => {
                    (st.on != Some(ON_BOSS)).then(|| (ON_BOSS, st.boss.map_or(q, |b| b.at)))
                }
                Some(k) if st.on != Some(st.comers[k].record) => {
                    let at = st.comers[k].pos;
                    Some((
                        st.comers[k].record,
                        [at[0], at[1] + crate::tactics::BODY, at[2]],
                    ))
                }
                _ => None,
            };
            // Turning onto it comes first, and it takes as long as it is off; the modelled gun's camera turns as the law turns it
            if let Some((record, _)) = turned_to {
                if st.on == Some(ON_BOSS) && record != ON_BOSS {
                    st.back_from_boss.get_or_insert(st.t);
                }
                st.on = Some(record);
            }
            let shot_t = st.t as f32 - st.shots_due.max(0.0);
            if on_boss {
                if let Some(b) = st.boss {
                    let now = b.by_trail.then(|| eel_body(look, st)).flatten();
                    let (point, body) = Self::target_now(look, st, &b, shot_t, now.as_deref());
                    match self.fired_shot(
                        look,
                        st,
                        shot_t,
                        point,
                        body,
                        crate::control::YAW_AIM,
                        ON_BOSS,
                        b.radius,
                    ) {
                        Some(d) => {
                            st.ink -= gun::shot_ink();
                            if d > 0.0 && st.in_flight_n < SHOTS_IN_FLIGHT {
                                st.in_flight[st.in_flight_n] = (shot_t + st.fired_age + 1.0, d);
                                st.in_flight_n += 1;
                            }
                            continue;
                        }
                        None => continue,
                    }
                }
                self.boss_shot_lands(look, st);
                continue;
            }
            let Some(k) = target.filter(|&k| !st.comers[k].rising) else {
                // On an empty trigger each full period is lost. The last
                // partial period has still elapsed since that attempt.
                st.shots_due = st.shots_due.min(0.0);
                break;
            };
            {
                let c = &st.comers[k];
                let point = [c.pos[0], c.pos[1] + crate::tactics::BODY, c.pos[2]];
                let Some(body) = Self::comer_body(c, q) else {
                    continue;
                };
                let record = st.comers[k].record;
                let got = self.fired_shot(
                    look,
                    st,
                    shot_t,
                    point,
                    body,
                    crate::control::YAW_CAP,
                    record,
                    crate::tactics::width_of(st.comers[k].kind),
                );
                match got {
                    Some(d) => {
                        st.ink -= gun::shot_ink();
                        st.hurts_lesser(k, shot_t, d * GUN_SHARE);
                    }
                    None => {
                        continue;
                    }
                }
            }
            // The bomb to go waits for the aim back on its launcher
            if bomb_to_go && let Some(cup) = st.boss.map(|b| b.at) {
                st.bomb_back = st.t as f32 + turn_between(q, st.comers[k].pos, cup);
            }
            // After a kill the next due shot still belongs to this step.
            // gun_target already excludes dead bodies.
            if st.comers[k].hp <= 0.0 {
                break;
            }
        }
        count_kills(look, st);
    }

    /// Shots at what comes in reach, for some frames: whether the gun fired
    fn shoot_comers(&self, look: &Look, st: &mut State, dt: f32) -> bool {
        let q = st.q;
        let Some(first) = self.gun_target(look, st, q) else {
            st.on = None;
            st.shots_due = st.shots_due.min(0.0);
            st.aim_t = st.t as f32;
            return false;
        };
        if st.gun_first.is_none() {
            note_gun_first(look, st, Some(st.comers[first].record));
        }
        st.shots_due += dt;
        while st.shots_due >= gun::shot_frames() {
            st.shots_due -= gun::shot_frames();
            let Some(k) = self.gun_target(look, st, q) else {
                break;
            };
            if st.on != Some(st.comers[k].record) {
                st.on = Some(st.comers[k].record);
            }
            {
                let c = &st.comers[k];
                let point = [c.pos[0], c.pos[1] + crate::tactics::BODY, c.pos[2]];
                let Some(body) = Self::comer_body(c, q) else {
                    continue;
                };
                let shot_t = st.t as f32 - st.shots_due.max(0.0);
                let record = st.comers[k].record;
                let shot = self.fired_shot(
                    look,
                    st,
                    shot_t,
                    point,
                    body,
                    crate::control::YAW_CAP,
                    record,
                    crate::tactics::width_of(st.comers[k].kind),
                );
                if let Some(d) = shot {
                    st.ink -= gun::shot_ink();
                    st.hurts_lesser(k, shot_t, d * GUN_SHARE);
                }
                if st.comers[k].hp <= 0.0 {
                    break;
                }
                continue;
            }
        }
        count_kills(look, st);
        true
    }

    /// The rest of a way swum with the trigger held as its gun meets it, where something stands on
    /// it: the way's end, the feet's frames there at their own pace (a squid's on our ink, a walk's
    /// elsewhere) and no stay at the end, with one at least of what comes in the gun's reach that
    /// gets within its bite of the way ahead before the feet pass ([`meets_the_way`]); none where
    /// nothing does, or the move is no way to a place
    fn swum_meet(
        &self,
        look: &Look,
        st: &State,
        mv: &Move,
        owner: Owner,
    ) -> Option<([f32; 3], f32, f32)> {
        let to = match &mv.way {
            Way::To(q, _) => *q,
            Way::Path(points) => *points.last()?,
            _ => return None,
        };
        let pace = if owner == Owner::Ours && mv.swim {
            SWIM
        } else {
            WALK
        };
        let frames = flat(st.q, to) / pace;
        let swim_on_ours =
            (st.refilling || look.salvo) && mv.swim && owner == Owner::Ours && !st.in_air;
        let on_a_top = self.top_under(st.q).is_some();
        st.comers
            .iter()
            .any(|c| {
                c.hp.is_finite()
                    && c.hp > 0.0
                    && !(swim_on_ours && c.speed < SWIM && c.biting.is_none())
                    && !(on_a_top && c.pos[1] < st.q[1] - PILLAR_TOP / 2.0)
                    && in_gun_reach(st.q, c.pos, c.kind)
                    && stands_on(c, st.q, to)
            })
            .then_some((to, frames, 0.0))
    }

    /// Whether a swum way's gun is on the boss whose kill is the part's goal, and its shots tell
    /// from the feet: the one boss it fires at from the way, walking, as before
    /// ([`crate::swimway`])
    fn goal_fires(&self, look: &Look, st: &State, mv: &Move) -> bool {
        matches!(mv.gun, MoveGun::Boss(b) if Some(b.key) == st.swum_for && {
            let body = eel_body(look, st);
            self.counts_now(look, st, &b, body.as_deref())
        })
    }

    /// A swum way's gun at a present, as the mind's step has it ([`crate::swimway`]): none where
    /// the rule has no say (no swum way, or its goal's boss is the gun's and tells: the gun,
    /// [`Brain::goal_fires`]), else what it meets standing on the way ([`Brain::swum_meet`]), the
    /// one the gun would be on of those, or nothing: the trigger held
    fn swum_gun(&self, look: &Look, st: &State, mv: &Move) -> Option<Option<mind::GunOn>> {
        if !st.swum
            || !matches!(mv.way, Way::To(..) | Way::Path(_))
            || self.goal_fires(look, st, mv)
        {
            return None;
        }
        let Some(meet) = self.swum_meet(look, st, mv, self.ground_of(look, st, st.q).0) else {
            return Some(None);
        };
        let mut met = st.clone();
        met.meet_way = Some(meet);
        Some(
            self.gun_target(look, &met, met.q)
                .map(|k| mind::GunOn::Comer(st.comers[k].record)),
        )
    }

    /// What the gun in the mind goes on from a place as it fires, by its place in the comers, or the boss: on what comes, a boss only with
    /// nothing of that in reach; on a boss it stays but for what is about to bite, it taking this long to kill at the speed it comes, and what
    /// takes less than that, the boss's last shots, goes first whatever comes
    fn gun_pick(&self, look: &Look, st: &State, mv: &Move, q: [f32; 3]) -> (Option<usize>, bool) {
        let target = self.gun_target(look, st, q);
        // A way swum with the trigger held fires at no boss but the one whose kill is its goal
        let held_off = st.swum
            && matches!(mv.way, Way::To(..) | Way::Path(_))
            && st.boss.map(|b| b.key) != st.swum_for;
        // A bomb's kill is the throw's: the gun has no shot of it
        let boss_open = !held_off
            && st.boss_left > 0.0
            && st.boss.is_some_and(|b| {
                b.bomb_from.is_none()
                    && (b.from..=b.until).contains(&(st.t as f32))
                    && self.counts_now(look, st, &b, eel_body(look, st).as_deref())
            });
        // What is about to bite goes first
        let bites_soon = !st.boss_first
            && target.is_some_and(|k| {
                let c = &st.comers[k];
                flat(c.pos, q) <= c.reach + c.speed * KILL_TAKES && !below_the_lid(st, c)
            });
        // What the camera turned to it stays on: a lesser while it can be hit, a boss till a lesser
        // is about to bite. Each look chose for itself, and the frames' looks went from one to the
        // other with the camera after them
        let held_lesser = !st.hold_released
            && !st.boss_chosen
            && st
                .prefer
                .is_some_and(|p| p != ON_BOSS && target.is_some_and(|k| st.comers[k].record == p));
        // A boss the look's gun is on stays its too, into the later stages that shoot what comes,
        // till a lesser is about to bite
        let held_boss = (st.on == Some(ON_BOSS) || (st.prefer == Some(ON_BOSS) && st.on.is_none()))
            && !bites_soon;
        let on_boss = boss_open
            && !held_lesser
            && ((matches!(mv.gun, MoveGun::Boss(..)) && !bites_soon)
                || target.is_none()
                || held_boss);
        (target, on_boss)
    }

    /// With the trigger and the aim given, the lesser the aim's ray from the muzzle is on: its
    /// body's point within [`AIMED_CONE`] degrees of the ray past the angle its width takes at its
    /// distance, in the gun's reach, the one nearest the ray; none where the ray is on none
    fn aimed_comer(&self, st: &State, q: [f32; 3]) -> Option<usize> {
        let a = st.aim_ahead.aim();
        let n = a[0].hyp(a[2]);
        if n.is_nan() || n <= 0.1 {
            return None;
        }
        let s = st.aim_ahead.aim_pitch().clamp(-1.0, 1.0);
        let c = (1.0 - s * s).sqrt();
        let d = [a[0] / n * c, s, a[2] / n * c];
        let o = [q[0], q[1] + gun::MUZZLE_UP, q[2]];
        let mut best: Option<(usize, f32)> = None;
        for (k, cm) in st.comers.iter().enumerate() {
            if !(crate::world::is_lesser(cm.kind) && cm.hp.is_finite() && cm.hp > 0.0)
                || !in_gun_reach(q, cm.pos, cm.kind)
            {
                continue;
            }
            let v = [
                cm.pos[0] - o[0],
                cm.pos[1] + crate::tactics::BODY - o[1],
                cm.pos[2] - o[2],
            ];
            let far = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if far < 0.3 {
                continue;
            }
            let angle = ((v[0] * d[0] + v[1] * d[1] + v[2] * d[2]) / far)
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            let cone = AIMED_CONE
                + (crate::tactics::width_of(cm.kind) / far)
                    .atan()
                    .to_degrees();
            if angle <= cone && best.is_none_or(|b| angle < b.1) {
                best = Some((k, angle));
            }
        }
        best.map(|b| b.0)
    }

    /// What the gun in the mind can be on from a place, by its place in the comers: what it is on
    /// while that can still be hit, else the nearest. By the drive's own tests: its reach to the
    /// body ([`gun_reach_to`]), its line, and nothing it found it cannot hit from about here
    /// ([`gun::FireLog::blocked`])
    fn gun_target(&self, look: &Look, st: &State, q: [f32; 3]) -> Option<usize> {
        let f = look.w.f;
        let can_hit = |c: &Comer| {
            c.hp.is_finite()
                && c.hp > 0.0
                && !hidden(c.record)
                && in_gun_reach(q, c.pos, c.kind)
                && c.log.is_none_or(|log| !log.blocked(q, f))
                && st.meet_way.is_none_or(|(to, frames, stay)| {
                    // A swum way's met: what stands on it ([`stands_on`])
                    if st.swum {
                        stands_on(c, q, to)
                    } else {
                        meets_the_way(c, q, to, frames, stay)
                    }
                })
        };
        // The Eel's boxes where the run has them, worked out once a call and only where a line asks
        let solids: core::cell::OnceCell<Vec<crate::shot::Solid>> = core::cell::OnceCell::new();
        let eel_between = |c: &Comer| {
            eel_in_line(
                solids.get_or_init(|| eel_solids_in(look, st)),
                q,
                [c.pos[0], c.pos[1] + crate::tactics::BODY, c.pos[2]],
                crate::tactics::width_of(c.kind),
            )
        };
        let line = |c: &Comer| {
            // One on its way up is met where it comes over the rim: the gun turns to it now
            (c.rising
                || self.shot_line(
                    q,
                    [c.pos[0], c.pos[1] + crate::tactics::BODY, c.pos[2]],
                    crate::tactics::width_of(c.kind),
                    None,
                ))
                && !eel_between(c)
        };
        // Frames before one bites the feet here, as it comes on
        let bites_in = |c: &Comer| {
            c.biting
                .unwrap_or_else(|| (flat(c.pos, q) - c.reach).max(0.0) / c.speed.max(0.01))
        };
        // The part's own first, a Maws up or a Scrapper, but for a downed one's front
        let chosen = st.comers.iter().find(|c| {
            Some(c.record) == st.chosen && lives::chases(c.kind) && can_hit(c) && line(c)
        });
        if let Some(on) = chosen.map(|c| c.record).or(st.on.or(st.prefer))
            && let Some(k) = st
                .comers
                .iter()
                .position(|c| c.record == on && can_hit(c) && line(c))
        {
            // What it stays on gives way to one that bites first, within a kill's time: the camera
            // turned to a Chum 7 off is no reason to let one by the feet bite
            let held = bites_in(&st.comers[k]);
            let first = st
                .comers
                .iter()
                .enumerate()
                .filter(|(_, c)| c.kind != crate::world::KIND_EEL && can_hit(c))
                .map(|(j, c)| (j, bites_in(c)))
                .filter(|(_, t)| *t <= KILL_TAKES && *t < held)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|(j, _)| line(&st.comers[*j]));
            return Some(first.map_or(k, |(j, _)| j));
        }
        let mut best: Option<(usize, f32)> = None;
        for (k, c) in st.comers.iter().enumerate() {
            if !can_hit(c) {
                continue;
            }
            let d = dist(c.pos, q);
            if best.is_some_and(|b| b.1 <= d) {
                continue;
            }
            if line(c) {
                best = Some((k, d));
            }
        }
        best.map(|b| b.0)
    }

    /// Feet in a part's own jump ([`crate::sequences::Act::Leap`]): the row has its class of the
    /// ground they left, our ink, for most of the flight
    pub(crate) fn leaping(&self, w: &World) -> bool {
        self.leap_f.is_some_and(|f| w.f > f && w.f < f + 60)
            && finite(w.me.velocity)
            && w.me.velocity[1].abs() > 0.02
            && !crate::walls::on_wall(w)
    }

    /// Everything as it stands, in the mind
    fn state_now(&self, look: &Look) -> State {
        let (w, fc) = (look.w, look.fc.as_ref());
        // The drive's own word of its last shot and of its way onto the enemy's ink, else the rows' ([`Brain::hands_seen`])
        let fired = self.firing_at;
        let fired = fired.map_or(f32::INFINITY, |f| w.f.saturating_sub(f) as f32);
        let (since, fast) = match self.enemy_seen {
            Some(seen) if self.enemy_since < seen.0 => seen,
            _ => (self.enemy_since, self.enemy_fast),
        };
        let own_way = own_lesser_way(w.stage);
        let q = w.pos();
        let blown = self.blown;
        let mut comers: Vec<Comer> = fc
            .chasers
            .iter()
            .chain(fc.out_of_height.iter())
            .map(|c| {
                let (windup, bite) = danger::bite_of(c.kind);
                let at_it = flat(c.pos, q) <= c.reach
                    && c.t_bite <= windup
                    && (c.pos[1] - q[1]).abs() <= BITE_HIGH;
                // By the game's own bite: its `Attack` as the row has it
                let exact = LesserBite::of(c.kind).is_some();
                let raw = w.foes.iter().find(|s| s.key() == c.key).map(|s| s.raw);
                let attack = raw
                    .filter(|r| exact && r.behaviour_state == danger::LESSER_ATTACK)
                    .map(|r| {
                        if r.state_time.is_finite() {
                            r.state_time.max(0.0)
                        } else {
                            0.0
                        }
                    });
                let lb = LesserBite::of(c.kind);
                // Its side as the rows had it when its attack began, else as it faces now
                let attack_left = self
                    .attack_sides
                    .iter()
                    .find(|a| a.0 == c.key)
                    .map(|a| a.1)
                    .unwrap_or_else(|| {
                        raw.is_some_and(|r| {
                            on_its_left(unit2([r.forward[0], r.forward[2]]), c.pos, q)
                        })
                    });
                let slow = attack.zip(lb).and_then(|(t, b)| {
                    let elapsed = t - b.clip(attack_left).0.0 - 1.0;
                    (0.0..ATTACK_SLOW_FRAMES)
                        .contains(&elapsed)
                        .then_some(elapsed)
                });
                Comer {
                    track: track::Track::default(),
                    track_from: [0.; 3],
                    exact,
                    way: None,
                    corridor: None,
                    asked: None,
                    way_face: None,
                    slope: 1.0,
                    odds: None,
                    way_t: 0.0,
                    fwd: raw
                        .map(|r| [r.forward[0], r.forward[2]])
                        .filter(|f| f[0].is_finite() && f[1].is_finite() && f[0].hyp(f[1]) > 0.1)
                        .map_or_else(|| toward(c.pos, q), unit2),
                    touching: false,
                    omega: w
                        .foes
                        .iter()
                        .find(|s| s.key() == c.key)
                        .map_or(0.0, |s| s.turn * 60.0),
                    vel: None,
                    attack,
                    attack_left,
                    attack_hit: attack.zip(lb).is_some_and(|(t, b)| {
                        let elapsed = t - b.clip(attack_left).0.0;
                        elapsed > LESSER_BITES_WITHIN
                    }),
                    dying: false,
                    slow,
                    kind: c.kind,
                    record: c.key.0,
                    pos: c.pos,
                    speed: lb.filter(|_| exact).map_or(c.speed, |b| b.walk),
                    reach: lb
                        .filter(|_| exact)
                        .map_or(c.reach, |b| b.ahead + b.radius + PLAYER_RADIUS),
                    windup: lb.filter(|_| exact).map_or(windup, |b| b.right.0.0),
                    bite,
                    lunge: BITE_LUNGE,
                    // A running Scrapper is stopped by its first shot, and stopped it bites no more
                    hp: if c.kind == crate::world::KIND_SCRAPPER {
                        gun::shot_damage()
                    } else {
                        w.foes
                            .iter()
                            .find(|s| s.key() == c.key)
                            .map_or(1000.0, |s| s.hp as f32)
                    },
                    hp_at_first: w
                        .foes
                        .iter()
                        .find(|s| s.key() == c.key)
                        .map_or(1000.0, |s| s.hp as f32)
                        .max(1.0),
                    biting: if exact {
                        attack
                            .zip(lb)
                            .map(|(t, b)| b.clip(attack_left).0.0 - t)
                            .filter(|left| *left > 0.0)
                    } else {
                        at_it.then_some(c.t_bite)
                    },
                    // Off the feet's level, the time its ground way to them takes over a straight line: the ramp's wait
                    ram_after: 0,
                    life: lives::Chase::default(),
                    rest: if exact && crate::navtable::loaded(w.stage).is_some() {
                        0.0
                    } else {
                        self.walk_rounds
                            .iter()
                            .find(|r| r.0 == c.key.0)
                            .map_or(0.0, |r| r.1)
                    },
                    ramp: !(exact && crate::navtable::loaded(w.stage).is_some())
                        && self.walk_rounds.iter().any(|r| r.0 == c.key.0),
                    rising: c.pos[1] < q[1] - BITE_HIGH
                        && w.foes.iter().any(|s| {
                            s.key() == c.key && s.raw.behaviour_state == danger::LESSER_LEAP
                        }),
                    under: self
                        .under_since
                        .iter()
                        .find(|u| u.0 == c.key)
                        .map_or(0.0, |u| w.f.saturating_sub(u.1) as f32),
                    under_wall: 0.0,
                    roar: raw
                        .filter(|r| {
                            (own_way)
                                && exact
                                && c.kind == crate::world::KIND_COHOCK
                                && r.behaviour_state == 7
                        })
                        .map_or(0., |r| (bite::ROAR - r.state_time).max(0.)),
                    charge: 0.0,
                    leap: raw
                        .filter(|r| r.behaviour_state == danger::LESSER_LEAP)
                        .map_or(0.0, |r| r.state_time.max(0.0)),
                    at_foot: None,
                    log: self.fire_logs.get(&c.key).copied(),
                }
            })
            .collect();
        // Where each lesser by its dynamic way last asked for the feet
        {
            let asked = if own_way {
                self.les_reg.unwrap_or(w.pos())
            } else {
                self.eel_asked_for(w)
            };
            for c in comers.iter_mut().filter(|c| c.exact) {
                c.asked = Some(asked);
            }
        }
        // The lessers' ways to the feet as they stand, found once for every move's look
        let way_face = crate::navtable::loaded(w.stage)
            .and_then(|t| t.face_at(q))
            .map(|f| f.0);
        for c in comers.iter_mut().filter(|c| c.exact) {
            c.way_face = way_face;
            c.way = look
                .lesser_ways
                .iter()
                .find(|(r, _)| *r == c.record)
                .map(|(_, points)| (points.clone(), q));
            if own_way
                && let Some(r) = w
                    .foes
                    .iter()
                    .find(|s| s.raw.record == c.record)
                    .map(|s| &s.raw)
            {
                if c.way.is_some() {
                    c.way_face = u32::try_from(r.route_faces[1]).ok();
                }
                if let Some(&(_, tick, to)) = self
                    .les_asks
                    .iter()
                    .find(|a| a.0 == (r.record, r.activation) && a.1 != i32::MIN)
                {
                    c.way_t = tick.saturating_sub(w.f as i32) as f32;
                    c.asked = Some(to);
                } else {
                    c.way_t = -lesser_ask_age(r.state_time) as f32;
                }
            }
        }
        // What goes after the feet and takes no shots to stop
        if let Some(eel) = &fc.eel {
            comers.push(Comer {
                track: track::Track::default(),
                track_from: [0.; 3],
                kind: crate::world::KIND_EEL,
                record: 0,
                pos: eel.head(),
                speed: EEL_SPEED,
                reach: EEL_HEAD_RADIUS,
                windup: EEL_BITE_WINDUP,
                bite: EEL_BITE,
                lunge: 0.0,
                hp: f32::INFINITY,
                hp_at_first: 1.0,
                biting: None,
                ram_after: 0,
                life: lives::Chase::default(),
                rest: 0.0,
                ramp: false,
                rising: false,
                under: 0.0,
                under_wall: 0.0,
                roar: 0.0,
                charge: 0.0,
                leap: 0.0,
                at_foot: None,
                log: None,
                exact: false,
                attack: None,
                attack_left: false,
                attack_hit: false,
                dying: false,
                slow: None,
                // Its actor's facing, which its head's box is on ([`danger::eel_head_touches`])
                fwd: w
                    .foes
                    .iter()
                    .find(|s| s.alive() && s.raw.kind == crate::world::KIND_EEL)
                    .map(|s| [s.raw.forward[0], s.raw.forward[2]])
                    .filter(|f| f[0].is_finite() && f[1].is_finite() && f[0].hyp(f[1]) > 0.1)
                    .map_or([1.0, 0.0], unit2),
                touching: false,
                // The turn velocity its controller kept (radians a second), the facing's yaw
                // turning against its sign
                omega: w
                    .foes
                    .iter()
                    .find(|s| s.alive() && s.raw.kind == crate::world::KIND_EEL)
                    .map_or(0.0, |s| s.turn * 60.0),
                vel: None,
                way: look.eel_way.clone(),
                corridor: look.eel_corridor.clone(),
                asked: None,
                way_face: None,
                slope: 1.0,
                odds: None,
                way_t: 0.0,
            });
        }
        // An Eel's head already on the feet has hurt them as it came: its contact hurts once as it
        // begins. Its head's box goes by its place and facing where the rows have them
        for c in comers
            .iter_mut()
            .filter(|c| c.kind == crate::world::KIND_EEL)
        {
            c.touching = eel_head_touches(c, q, 0.0);
        }
        comers.retain(|c| !lives::chases(c.kind));
        comers.extend(lives::chasers_of(w));
        for c in comers.iter_mut().filter(|c| lives::chases(c.kind)) {
            let key = w
                .foes
                .iter()
                .find(|s| s.raw.record == c.record && s.raw.kind == c.kind)
                .map(|s| s.key());
            if let Some(hit) = key
                .and_then(|k| self.fire_logs.get(&k))
                .map(|l| l.hit_f)
                .filter(|f| *f > 0)
            {
                lives::hit_ago(c, w.f.saturating_sub(hit).min(100_000) as i32);
            }
        }
        let (missiles, missiles_n) = salvo_to_come(w);
        let prefer = self
            .gun_aim
            .filter(|(_, f, _)| w.f <= f + 3)
            .and_then(|(key, _, _)| {
                if comers.iter().any(|c| c.record == key.0) {
                    Some(key.0)
                } else {
                    w.foes
                        .iter()
                        .any(|s| {
                            s.key() == key && s.alive() && !crate::world::is_lesser(s.raw.kind)
                        })
                        .then_some(ON_BOSS)
                }
            });
        let mut dying_motion = None;
        let eel_died = eel_dying_now(w, fc, &mut dying_motion);
        let mut st = State {
            t: 0,
            ring_share: self.ring_kill.map_or(0.0, |r| r.share),
            ring_on: false,
            ring_gone: false,
            q,
            fall: 0.0,
            in_air: false,
            air: None,
            air_moved: false,
            hp: w.me.hp.max(1) as f32,
            lost: 0.0,
            cost: 0.0,
            knocks: 0.0,
            spared: 1.0,
            bitten_spared: 1.0,
            lost_modelled: 0.0,
            unknown_at: None,
            sure: 1.0,
            bites: 0.0,
            front: 0.0,
            zones: 0.0,
            zones_here: 0.0,
            wary: 0.0,
            beside: (0.0, 0.0),
            ink_lost: 0.0,
            on_the_way: true,
            later: false,
            refilling: false,
            zones_there: 0.0,
            ink_there: 0.0,
            beam: 0.0,
            water: false,
            comers,
            hit: 0,
            eel_hit: false,
            front_in: None,
            routed_to: None,
            front_next: 0.0,
            last_way: None,
            aim_ahead: crate::control::AimAhead::of_aim(w.me.aim, w.me.aim_pitch)
                .turning(w.turning),
            aim_t: 0.0,
            action: crate::shot::Action::at_rest(),
            draws: crate::spawner::Random::init32(0),
            shot_last: -100.0,
            fired_last: None,
            fired_age: 0.0,
            lesser_flight: [(0.0, 0, 0.0); LESSER_SHOTS],
            lesser_flight_n: 0,
            in_flight: [(0.0, 0.0); SHOTS_IN_FLIGHT],
            in_flight_n: 0,
            shots_due: initial_shots_due(self.firing_at.is_some_and(|f| w.f <= f + 3)),
            // On what it fired at just now, with no turn onto it to come
            on: self
                .last_shot
                .filter(|_| w.f <= self.last_shot_f + 3)
                .and_then(|(s, _)| s.foe)
                .map(|key| key.0),
            prefer,
            gun_first: None,
            hold_released: false,
            boss_first: false,
            boss_chosen: false,
            chosen: None,
            back_from_boss: None,
            maws_up: None,
            lives: lives::lives_of(w),
            thrown: Vec::new(),
            fell: Vec::new(),
            meet_way: None,
            aim: w.view.map_or([1.0, 0.0], |view| view.forward_flat()),
            pitch: if w.me.aim_pitch.is_finite() {
                w.me.aim_pitch
            } else {
                0.0
            },
            squid: false,
            bite_form: bite::Form::new(w.squid()),
            feet_last: q,
            salvos_gone: [None; crate::beam::SALVOS],
            beams: (look.play || !look.salvos.is_empty()).then(|| self.towers.beams(w)),
            jump_to: None,
            jump_along: 0.0,
            drops: Vec::new(),
            speed: w.me.velocity[0].hyp(w.me.velocity[2]),
            killed: 0.0,
            spawner: None,
            spawned: 0,
            spawn_log: Vec::new(),
            lessers_died: Vec::new(),
            boss_log: Vec::new(),
            eel_new: None,
            boss_left: 0.0,
            boss_dead: None,
            fish_hp: None,
            fish_odds: None,
            boss_odds: None,
            fired_odds: None,
            boss_sure: 1.0,
            boss_dead_q: None,
            boss: None,
            held: Vec::new(),
            plan_there: None,
            plan_busy: 0.0,
            plan_spot: None,
            plan_fetched: None,
            ink: w.me.ink,
            holding: w.held > 0,
            egg_ready: pickup_remaining(w),
            taken: 0,
            banked: 0,
            banked_worth: 0.0,
            throwing: 0,
            landing: 0.0,
            squid_first: None,
            pace: Pace::Stand,
            vel_was: [w.me.velocity[0], w.me.velocity[2]],
            vel_off: [0.0, 0.0],
            knock: blown.map(|b| (b.0, 0.0)),
            knock_pace: blown.map_or(0.0, |b| b.1 * EEL_KNOCK_DECAY),
            knock_ctl: blown.map_or(0.0, |_| {
                let since = w.f.saturating_sub(self.knocked_from).min(99) as i32;
                LAW_KNOCK_HOLD * EEL_KNOCK_DECAY.powi(since + 1)
            }),
            paint_ahead: false,
            paint_due: 0.0,
            painted: [([0.0; 3], [0.0; 2], 0.0, 0.0); PAINTED_KEPT],
            painted_n: 0,
            paint_run: Some(run_paint::RunPaint::new(self, w.f)),
            heal_wait: HEAL_WAIT as i32,
            feet_tap: None,
            feet_next: 0,
            gun_back: 0,
            eel_sent: None,
            eel_replan: EEL_REPLAN,
            shot_ago: fired,
            spent_ago: fired,
            enemy_run: if w.me.under_feet == 2 {
                w.f.saturating_sub(since) as f32
            } else {
                0.0
            },
            enemy_fast: w.me.under_feet == 2 && fast,
            dead_at: None,
            foresight: Foresight::default(),
            over: None,
            step_over: None,
            then_over_gone: false,
            leapt: false,
            swum: false,
            swum_for: None,
            wall_hold: None,
            on_face: None,
            row_flight: false,
            b_until: 0,
            face: [0.0; 2],
            bombs: 0,
            bomb_stood: None,
            lob: None,
            own_bombs: Vec::new(),
            bomb_back: 0.0,
            cups_dead: [None; 2],
            cup_flying: self
                .bomb_ink_f
                .filter(|f| *f >= self.bomb_f && w.f <= f + BOMB_FLIES as u64)
                .map(|f| (self.bomb_aim, f as f32 + BOMB_FLIES - w.f as f32)),
            ink_locked: self
                .bomb_ink_f
                .map_or(0.0, |f| (f as f32 + BOMB_INK_LOCK - w.f as f32).max(0.0)),
            missiles,
            missiles_n,
            inked: [[0.0; 3]; MISSILES_KEPT],
            inked_n: 0,
            eel_trail: match &fc.eel {
                Some(e) if crate::navtable::loaded(w.stage).is_some() => e.points.clone(),
                _ => Vec::new(),
            },
            eel_ring: match &fc.eel {
                Some(_) => w
                    .foes
                    .iter()
                    .find(|s| s.alive() && s.raw.kind == crate::world::KIND_EEL)
                    .map(|s| vec![(0, s.pos)])
                    .unwrap_or_default(),
                _ => Vec::new(),
            },
            fish_hit: 0,
            hazards: w.attacks.iter().copied().filter(hazards::tracked).collect(),
            fish: 0.0,
            path: [None; 3],
            eel_reg: self.chase_point,
            les_reg: self.les_reg,
            les_marked: self.les_marked,
            les_body: self.les_body,
            eel_body: self.body_marked,
            eel_marked: self.feet_marked,
            eel_died,
            dying_motion,
            own: Default::default(),
            own_last: None,
            flying: Vec::new(),
            bosses_at: Vec::new(),
            receivers: Default::default(),
            blasts: Vec::new(),
            parts: Vec::new(),
            parts_t: 0,
            stick_paint: None,
            beam_painted: 0,
        };
        st.parts = w
            .foes
            .iter()
            .filter(|s| s.alive())
            .filter_map(parts::Parts::row)
            .collect();
        {
            let bosses: Vec<BossAt> = w
                .foes
                .iter()
                .filter(|s| {
                    let lid = s.raw.kind == crate::world::KIND_LID;
                    (s.alive() || (lid && s.raw.behaviour_state == crate::bosslaw::LID_CRASH))
                        && !crate::world::is_lesser(s.raw.kind)
                        && s.raw.kind != crate::world::KIND_EEL
                        && finite(s.pos)
                })
                .map(|s| BossAt {
                    key: s.key(),
                    kind: s.raw.kind,
                    pos: s.pos,
                    fwd: unit2([s.raw.forward[0], s.raw.forward[2]]),
                    came: 0,
                    landing: None,
                    law: self.law_of_row(look, &st, s),
                })
                .collect();
            st.bosses_at = bosses;
            self.rings_at_start(look, &mut st);
        }
        // Jump feet in the air at the row go on in the air from its velocity in its form
        // ([`flight::Air::of_row`]): the run began them on the ground, its velocity dropped, and
        // stepped them flat only where the ground under was free of the sea
        let flight = look.roll.is_none()
            && self.nav.is_some()
            && finite(w.me.velocity)
            && !crate::walls::on_wall(w);
        if w.me.under_feet & 1 == 1 || self.leaping(w) {
            st.row_flight = flight;
            if flight {
                let face = [w.me.basis[2], w.me.basis[8]];
                st.face = if finite([face[0], 0.0, face[1]]) {
                    unit2(face)
                } else {
                    [0.0; 2]
                };
            }
            st.b_until = self.jump_until.saturating_sub(w.f).min(99) as i32;
            st.air = Some(flight::Air::of_row(w.me.velocity));
            st.in_air = true;
            st.squid = w.squid();
        }
        if !st.in_air
            && w.me.under_feet & 1 == 0
            && let Some(on) = self.rim_of(st.q)
        {
            st.q = on;
        }
        st
    }

    /// The ground at the feet's height next to feet with none under them: the game rests the body
    /// on a rim with its centre out past it, and from there the mind had the feet fall at once;
    /// none where they have ground under them, or no rim
    fn rim_of(&self, q: [f32; 3]) -> Option<[f32; 3]> {
        const BODY: f32 = 0.75;
        let level = |at: [f32; 3]| {
            self.ground_under(at)
                .filter(|g| (g - q[1]).abs() < crate::nav::STEP)
        };
        self.nav.as_ref()?;
        if level(q).is_some() {
            return None;
        }
        (1..=5)
            .flat_map(|r| (0..16).map(move |k| (r, k)))
            .find_map(|(r, k)| {
                let (s, c) = (k as f32 * core::f32::consts::FRAC_PI_8).sin_cos();
                let r = r as f32 * BODY / 5.0;
                let at = [q[0] + r * c, q[1], q[2] + r * s];
                Some([at[0], level(at)?, at[2]])
            })
    }

    /// Who holds the floor by the map's reading as the game's sample round the feet has it and not
    /// by the one cell they are over, ours from a quarter of its texels on
    fn floor_owner(&self, q: [f32; 3], f: u64) -> Owner {
        self.paint.base_owner(q[0], q[2], f).0
    }

    /// Who holds this floor now and whether a landing in this run established it.
    fn ground_of(&self, look: &Look, st: &State, q: [f32; 3]) -> (Owner, Option<Owner>) {
        if crate::lidtop::holds(q) {
            return (Owner::Neither, None);
        }
        if let Some(paint) = &st.paint_run {
            let [x, y, z] = q.map(f32::to_bits);
            let [a, b] = [paint.as_of, paint.as_of >> 32].map(|n| n as u32);
            let key = [x, y, z, st.t as u32, a, b];
            if let Some(kept) = self.grounds_now.borrow().get(&key) {
                return kept;
            }
            let painted = self.stamp_at(paint, q, st.t);
            let owner = painted.unwrap_or_else(|| self.floor_owner(q, look.w.f));
            self.grounds_now.borrow_mut().keep(key, (owner, painted));
            return (owner, painted);
        }
        let inked = (0..st.inked_n).any(|k| flat(st.inked[k], q) < MISSILE_INKS);
        let painted = if inked {
            Some(Owner::Enemy)
        } else if st.painted_over(q) {
            Some(Owner::Ours)
        } else {
            None
        };
        let owner = painted.unwrap_or_else(|| self.paint.owner(q[0], q[2], look.w.f).0);
        (owner, painted)
    }

    /// Top: feet with no height over a Fish Stick's top, within [`flight::TOP_HOLD`] of its axis,
    /// stand on its top
    fn feet_on_a_top(&self, st: &mut State) {
        if st.q[1].is_finite() || !(st.q[0].is_finite() && st.q[2].is_finite()) {
            return;
        }
        let top = self
            .pillars
            .iter()
            .chain(&self.pillars_coming)
            .find(|a| flat(**a, st.q) < flight::TOP_HOLD)
            .map(|a| a[1] + PILLAR_TOP);
        if let Some(y) = top {
            st.q[1] = y;
            if !st.feet_last[1].is_finite() {
                st.feet_last = st.q;
            }
        }
    }

    fn advance(&self, look: &Look, st: &mut State, mv: &Move, frames: i32, step: i32, away: bool) {
        self.feet_on_a_top(st);
        let w = look.w;
        let ends_there = !away && matches!(mv.way, Way::To(..) | Way::Path(_)) && st.t == 0;
        let until = (st.t + frames).min(look.horizon);
        let sheer = mv.sheer && !away;
        // Getting away goes one way for all its stretch
        let off = away.then(|| self.away_from_near(look, st));
        st.routed_to = match &mv.way {
            _ if away => None,
            Way::To(q, _) | Way::Over(q, _) => Some(*q),
            Way::Path(points) => points.last().copied(),
            Way::Stand | Way::Along(_) | Way::Eggs | Way::Leap(_) => None,
        };
        while st.t < until && st.dead_at.is_none() {
            // A Slammin' Lid's top is ground while it lives, and while its body goes down after ([`crate::lidtop`])
            let _decks = Some({
                let lids = st
                    .bosses_at
                    .iter()
                    .filter(|b| b.kind == crate::world::KIND_LID && b.came <= st.t && finite(b.pos))
                    .filter(|b| !matches!(b.law, crate::bosslaw::Law::Lid(l) if l.state == 1))
                    .map(|b| b.pos);
                crate::lidtop::put(lids, st.q, st.in_air)
            });
            // Fine steps with something at the feet: a bite's 16 frames are what getting away is measured against
            let q = st.q;
            let close = step != 1
                && st
                    .comers
                    .iter()
                    .any(|c| c.biting.is_some() || flat(c.pos, q) < c.reach + CLOSE);
            // And with something to land within the step: it lands at its own frame, where the feet
            // then are, and not at the step's end
            let (from_t, to_t) = (st.t as f32, (st.t + step) as f32);
            // Check the feet before the step, never along a segment traversed
            // between two presses. Exact runs must have actually sent A.
            let pass_bank = st.holding
                && !matches!(mv.way, Way::Eggs | Way::Over(..))
                && given().is_none_or(|x| x.a && !x.b)
                && self.pass_bank_in_mind(look, st);
            let lands = step != 1
                && !close
                && (look.fc.zones.iter().enumerate().any(|(i, z)| {
                    z.hard && z.frames > from_t && z.frames <= to_t && look.zone_live(st, i)
                }) || st.missiles[..st.missiles_n]
                    .iter()
                    .any(|m| m.lands_at > from_t && m.lands_at <= to_t));
            let step = if close || lands { STAGES[0].1 } else { step };
            // A world's late start need not be in step with the horizon. Even a close contact must end at the cap.
            let step = if look.play || matches!(mv.gun, MoveGun::Ring(..)) {
                step.min(until - st.t)
            } else {
                step
            };
            let dt = step as f32;
            let hp_before = st.hp;
            st.t += step;
            // A roll under way goes on where it was begun, whatever the move: its arc first, the
            // move's own way from where it comes down. Every move was its arc unweighed instead,
            // the one it was begun for or what the layers had first, for its 46 frames
            if let Some((d, left)) = look.roll
                && (st.t as f32) - dt < left
            {
                let before = st.q;
                let goes = ROLL_GOES * dt.min(left - ((st.t as f32) - dt));
                let goes = if self.step_free(st.q, d, goes, true) {
                    goes
                } else {
                    0.
                };
                st.q[0] += d[0] * goes;
                st.q[2] += d[1] * goes;
                if let Some(y) = self.ground_for(st.q, st.squid) {
                    st.q[1] = y;
                }
                st.speed = goes / dt;
                st.last_way = Some(d);
                st.vel_was = [d[0] * st.speed, d[1] * st.speed];
                st.vel_off = [0.0, 0.0];
                self.stopped_by_bodies(look, st, before, dt, false);
                if let Some(over) = st.over.as_mut() {
                    over.0 = st.q;
                }
                self.comers_come(look, st, dt);
                self.what_lands(look, st, step);
                self.own_steps(look, st, step);
                if st.paint_run.is_some() {
                    let owner = self.run_owner(look, st, st.q);
                    self.ink_step(look, st, step, owner, hp_before);
                }
                if st.hp <= 0.0 {
                    st.dead_at = Some(st.t);
                }
                continue;
            }
            // A move's way on from its place, when its frame comes: up a step from its foot, the feet held there until then
            if !away
                && !st.then_over_gone
                && st.over.is_none()
                && let Some((to, from_t, frames)) = mv.then_over
                && st.t as f32 >= from_t
            {
                st.over = Some((st.q, 0.0, to, frames.max(1.0)));
                st.then_over_gone = true;
            }
            // On the map's way it goes where that goes, whatever the later stages would have it do, and nothing it does there is the gun's
            if let Some((from, gone, to, frames)) = st.over {
                // A ring being painted has the gun on the way too, at a walk firing, and its share
                // rises as anywhere: a way there that left it out weighed every point and place in
                // a ring with nothing painted
                st.ring_gone |= mv.ring == Ring::LetGo && self.ring_held_for > 0.0;
                let ring_held = mv.ring == Ring::Held
                    && !st.ring_gone
                    && (st.t as f32) < self.ring_held_for
                    && st.ink >= INK_FLOOR;
                st.ring_on = ring_held;
                if ring_held
                    && !st.in_air
                    && let Some(r) = self.ring_kill
                {
                    let off = flat(st.q, r.centre);
                    let reached = ((crate::tactics::ring_reaches(st.q, r.centre).0
                        + danger::FLIPPER_RING
                        - off)
                        / (2.0 * danger::FLIPPER_RING))
                        .clamp(0.0, 1.0);
                    st.ring_share += crate::tactics::RING_SHARE_A_FRAME
                        * crate::tactics::ring_rate_from(st.q[1], r.centre[1])
                        * reached
                        * dt;
                }
                // Else what would bite on the way is met with the gun, at a walk firing, which puts
                // off getting there: what bites is a constraint on the way and no reason to give it
                // up, and the rest no target While the plan waits every lesser counts, met on the
                // way or not
                let waits = look.lesser_lanes.is_none();
                let left = (frames - gone).max(0.0);
                // A cut or a different approach can leave the start farther
                // away than the route assumed. It still has to cover the gap.
                // The vertical timing belongs to the particular climb (a
                // Fish Stick, a painted wall, or a small jump).
                let frames = frames.max(flat(from, to) / crate::brain::SWIM_TOP);
                let was_gone = gone;
                // A swum way's step up: what stands on it, with no stay at its end
                let stay = if st.swum { 0.0 } else { stays_for(st, mv) };
                // A squid on our ink outruns what walks, as on the stick's way: with missiles in
                // the air, or the refill's swim, no shot slows it on the map's way either for one
                // that is not biting already
                let outruns = (st.refilling || look.salvo)
                    && mv.swim
                    && !st.in_air
                    && self.run_owner(look, st, st.q) == Owner::Ours;
                let biting = st.comers.iter().any(|c| {
                    c.hp.is_finite()
                        && !(outruns && c.speed < SWIM && c.biting.is_none())
                        && met_on_the_way(c.pos, c.kind, c.reach, c.speed, st.q)
                        && (waits
                            || if st.swum {
                                // A swum way's met: what stands on it ([`stands_on`])
                                stands_on(c, st.q, to)
                            } else {
                                meets_the_way(c, st.q, to, left, stay)
                            })
                });
                st.meet_way = (!waits).then_some((to, left, stay));
                // A chain's way to a Fish Stick's side and up it has the gun silent, as the drive's
                // while the chain swims (`Executor::tactic_choice`): a squid climbing does not
                // fire, nor go at a walk firing
                let chain_swims = mv.gun == MoveGun::Chain && crate::walls::strip_climb();
                let fired = !ring_held
                    && !chain_swims
                    && biting
                    && !st.in_air
                    && st.ink >= INK_FLOOR
                    && self.shoot_comers(look, st, dt);
                if st.squid_first.is_none() {
                    st.squid_first = Some(
                        !fired
                            && !ring_held
                            && !st.in_air
                            && mv.swim
                            && self.run_owner(look, st, st.q) == Owner::Ours,
                    );
                }
                // A small step's jump as the game's rise goes at the jump's pace, the gun's shots
                // or none: they slow no rise
                let rising = st.step_over == Some(to);
                let mut rate = if (fired || ring_held) && !rising {
                    WALK_FIRING
                } else {
                    SWIM
                };
                if st.paint_run.is_some()
                    && !rising
                    && !st.in_air
                    && (to[1] - from[1]).abs() < STEP_UP
                {
                    let ground = self.run_owner(look, st, st.q);
                    if ground == Owner::Enemy {
                        if st.enemy_run == 0. {
                            st.enemy_fast = st.squid && st.speed >= ENEMY_RUN_FROM;
                        }
                        rate = enemy_wade(st.enemy_run, st.enemy_fast);
                        st.enemy_run += dt;
                        st.pace = Pace::Wade;
                    } else {
                        st.enemy_run = 0.;
                        st.pace = if fired || ring_held {
                            Pace::Firing
                        } else if mv.swim && ground == Owner::Ours {
                            Pace::Swim
                        } else {
                            Pace::Walk
                        };
                    }
                    st.squid = st.pace == Pace::Swim;
                    st.speed = rate;
                }
                let gone = gone + if rate == SWIM { dt } else { dt * rate / SWIM };
                // On flat ground the map's way goes to its place from where the feet are, steered
                // as a stick's way is ([`STEER`]), and ends there
                let len = flat(from, to);
                let done = if (to[1] - from[1]).abs() <= crate::nav::STEP && len > 0.01 {
                    let before = st.q;
                    let step = len / frames * (gone - was_gone);
                    let left = flat(st.q, to);
                    let d = toward(st.q, to);
                    let goes = step.min(left).min(dt * crate::brain::SWIM_TOP);
                    let clear = self.step_free(before, d, goes, false);
                    if clear {
                        st.q[0] += d[0] * goes;
                        st.q[2] += d[1] * goes;
                    }
                    self.steer_feet(st, before, dt, !st.in_air);
                    let mut arrived = clear && left - goes < OVER_ARRIVED;
                    {
                        let attempted = st.q;
                        self.stopped_by_bodies(look, st, before, dt, false);
                        if st.over.is_none() {
                            arrived = true;
                        } else if st.q != attempted {
                            arrived = flat(st.q, to) < OVER_ARRIVED;
                        }
                    }
                    self.fall_and_water(st, dt);
                    // There, or long past its frames: what the steering carries the feet on by from there is the stop's slide, the
                    // stick's ways' to weigh
                    if arrived || gone >= frames * OVER_MOST {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    steer_off(st, [0.0, 0.0], dt, false);
                    let left = (frames - was_gone).max(flat(st.q, to) / crate::brain::SWIM_TOP);
                    let part = ((gone - was_gone) / left).min(1.);
                    for (x, end) in st.q.iter_mut().zip(to) {
                        *x += (end - *x) * part;
                    }
                    // A climb may have taken over from a jump. Neither
                    // keeps the feet airborne once they reach the top.
                    if st.step_over == Some(to) || part >= 1. {
                        st.in_air = part < 1.;
                    }
                    part
                };
                st.over = (done < 1.0).then_some((from, gone, to, frames));
                if st.over.is_none() {
                    st.step_over = None;
                }
                self.comers_come(look, st, dt);
                if !ring_held {
                    self.keep_down(st, mv);
                }
                self.what_lands(look, st, step);
                if st.paint_run.is_some() {
                    self.own_steps(look, st, step);
                }
                if st.paint_run.is_some() {
                    let owner = self.run_owner(look, st, st.q);
                    self.ink_step(look, st, step, owner, hp_before);
                }
                if st.hp <= 0.0 {
                    st.dead_at = Some(st.t);
                }
                continue;
            }
            // Where the feet were as the step began: what they come to on the way is come to at its own frame of the step
            let from = st.q;
            // Takeoff is the first update, even when the outer clock has
            // already been advanced to the last update of a batch.
            let jump_at = || st.t;
            // A gap of the path is jumped, from a swim, in the arc that was measured: with the
            // speed it takes, as the hands have it, or the feet stand at its edge
            if !st.in_air
                && st.jump_to.is_none()
                && let Way::Path(points) = &mv.way
                && let Some(to) = self.jump_on_path(points, st.q)
                && st.squid
                && st.speed
                    >= crate::nav::jump_speed_for(flat(st.q, to), st.q[1] - to[1])
                        .max(crate::nav::JUMP_SPEED_LEAST)
                        * crate::brain::JUMP_GOING_ON
            {
                st.jump_to = Some(to);
                st.in_air = true;
                st.fall = -crate::nav::JUMP_RISE;
                st.squid = true;
                {
                    let v = [st.vel_was[0] + st.vel_off[0], st.vel_was[1] + st.vel_off[1]];
                    st.air = Some(flight::Air::jump(v));
                    st.b_until = jump_at() + crate::hands::JUMP_B as i32;
                }
                // At what a jump the map takes goes, or as much as its gap asks: what the map says clears is not to come down in it in the mind
                st.jump_along = crate::nav::JUMP_ALONG
                    .max(flat(st.q, to) / crate::nav::jump_frames(st.q[1] - to[1]).max(1.0))
                    .min(crate::brain::SWIM_TOP);
            }
            // A jump toward a place, B held from where it takes the feet onto it ([`crate::sequences::Act::Leap`])
            let v = [st.vel_was[0] + st.vel_off[0], st.vel_was[1] + st.vel_off[1]];
            if let Way::Leap(to) = &mv.way
                && !st.leapt
                && !st.in_air
                && st.knock.is_none()
                && let d = toward(st.q, *to)
                && crate::lidtop::takes_off(flat(st.q, *to), v[0] * d[0] + v[1] * d[1])
            {
                st.leapt = true;
                st.in_air = true;
                st.fall = -crate::nav::JUMP_RISE;
                st.air = Some(flight::Air::jump(v));
                st.b_until = jump_at() + crate::lidtop::LEAP_B;
            }
            // A way with somewhere to get to, which the drive takes up a step by the map's way; a stick's way goes no further than it goes
            let goal_way = !away
                && st.jump_to.is_none()
                && matches!(mv.way, Way::Eggs | Way::To(..) | Way::Path(_));
            let dir = if let Some(to) = st.jump_to {
                Some(toward(st.q, to))
            } else if away {
                off.filter(|d| d[0] != 0.0 || d[1] != 0.0)
            } else {
                self.way_at(look, st, mv)
            };
            // Its place reached, the feet are no longer on a way: what lands on them from here lands where the move has them stay
            if !away
                && dir.is_none()
                && st.jump_to.is_none()
                && matches!(mv.way, Way::To(..) | Way::Path(_))
            {
                st.on_the_way = false;
            }
            // A move with a place to go to is over when it is there: what comes next starts from
            // then, and no plan stands about for its stage's end
            if ends_there && dir.is_none() && !st.in_air {
                st.t -= step;
                break;
            }
            // A later stage under a missile about to land gets out of it first, a swim with no
            // shot, and steps into none that would land on it, as the drive's `under_fire` has the
            // feet do: what the feet will be deciding then, and no stand of the mind's waits for
            // what is fixed on it By the game's laws given inputs are what the feet go by: no dodge
            // or reflex of the mind's over them ([`law`]); given whatever the law: a person's rows,
            // and the hands' own frames, whose reflexes are in their inputs already
            let as_given = given().is_some();
            let dodge = (st.later && !away && !st.in_air && st.jump_to.is_none() && !as_given)
                .then(|| self.out_of_landing(look, st, step, dir))
                .flatten();
            let dir = dodge.unwrap_or(dir);
            let dodge = dodge.flatten();
            // Falling, the feet are the brain's reflexes', whatever the move, as the drive has them
            // (`executor`'s `water` and `fall_clear`): over the sea a squid for the nearest land,
            // else a squid off what stands below
            let reflexes = st.in_air && st.jump_to.is_none() && !st.row_flight && !as_given;
            let dir = match reflexes.then(|| self.reflex_in_air(st)).flatten() {
                Some(d) => {
                    st.squid = true;
                    Some(d)
                }
                None => dir,
            };
            // The look's own paint at the feet, the enemy's landed or a strip of ours, and else the map's
            let owner = self.ground_of(look, st, st.q).0;
            // An Eel's body where the look has it now, which may stand between the feet and its driver
            let body = match mv.gun {
                MoveGun::Boss(_) => eel_body(look, st),
                _ => None,
            };
            let boss_far = matches!(mv.gun, MoveGun::Boss(b)
                if !self.counts_now(look, st, &b, body.as_deref()));
            // Where no squid goes the feet walk, whatever is wished; a gap of the way is gone to for the speed
            let for_a_gap = !away
                && matches!(&mv.way, Way::Path(points)
                    if self.nav.as_ref().is_some_and(|n| points.windows(2).any(|p| n.jump_between(p[0], p[1]))));
            // While a ring is painted the gun is on it whatever the move: the feet walk firing and what comes is not shot
            st.ring_gone |= mv.ring == Ring::LetGo && self.ring_held_for > 0.0;
            let ring_held = mv.ring == Ring::Held
                && !st.ring_gone
                && (st.t as f32) < self.ring_held_for
                && st.ink >= INK_FLOOR;
            st.ring_on = ring_held;
            // Its share rises at the measured rate, for the part of it the shots come down on from where the feet are
            if ring_held
                && !st.in_air
                && let Some(r) = self.ring_kill
            {
                let off = flat(st.q, r.centre);
                let reached =
                    ((crate::tactics::ring_reaches(st.q, r.centre).0 + danger::FLIPPER_RING - off)
                        / (2.0 * danger::FLIPPER_RING))
                        .clamp(0.0, 1.0);
                st.ring_share += crate::tactics::RING_SHARE_A_FRAME
                    * crate::tactics::ring_rate_from(st.q[1], r.centre[1])
                    * reached
                    * dt;
            }
            // A boss's window ahead with the feet not in reach of it yet: they go, and the gun
            // waits, but for what would bite on the way, which the gun meets as it goes, walking:
            // what bites is a constraint on the kill and no reason to give it up Nothing but the
            // ring's progress has changed since the feet's shots were last asked after
            let boss_ahead = boss_far;
            // So with any move going somewhere with no shot of its own, the boss's way round included, but a run along a way and a jump, for
            // what gets onto the rest of the way first, as on the map's way
            let pace = if owner == Owner::Ours && (mv.swim || boss_far) {
                SWIM
            } else {
                WALK
            };
            let way_left = st
                .routed_to
                .filter(|_| look.lesser_lanes.is_some())
                .map(|to| (to, flat(st.q, to) / pace, stays_for(st, mv)));
            // A squid on our ink on its way outruns what walks: no shot slows it for one that is
            // not biting already
            let swim_on_ours = mv.swim && owner == Owner::Ours && !st.in_air;
            // On a Fish Stick's top in the planner's mind nothing far below is met
            let on_a_top = self.top_under(st.q).is_some();
            // A way to a place swum with the trigger held: the gun meets only what stands on the
            // way and reaches the feet before they pass, at their own pace and with no stay at its
            // end ([`Brain::swum_meet`]), a short burst at it and the swim again; and it fires
            // anyway only at the boss whose kill is the part's goal where its shots tell from the
            // way
            let swum = st.swum && !away && matches!(mv.way, Way::To(..) | Way::Path(_));
            let goal_fires = swum
                && !boss_ahead
                && matches!(mv.gun, MoveGun::Boss(b) if Some(b.key) == st.swum_for);
            let swum_meet = (swum && !goal_fires && !for_a_gap && st.ink >= INK_FLOOR)
                .then(|| self.swum_meet(look, st, mv, owner))
                .flatten();
            let met_on_the_way = if swum && !goal_fires {
                swum_meet.is_some()
            } else {
                (boss_ahead || mv.gun == MoveGun::Silent)
                    && !away
                    && !for_a_gap
                    && !matches!(mv.way, Way::Along(_) | Way::Stand)
                    && st.ink >= INK_FLOOR
                    && st.comers.iter().any(|c| {
                        c.hp.is_finite()
                            && !(swim_on_ours && c.speed < SWIM && c.biting.is_none())
                            && !(on_a_top && c.pos[1] < st.q[1] - PILLAR_TOP / 2.0)
                            && met_on_the_way(c.pos, c.kind, c.reach, c.speed, st.q)
                            && way_left.is_none_or(|(to, frames, stay)| {
                                meets_the_way(c, st.q, to, frames, stay)
                            })
                    })
            };
            let swims = !ring_held
                && !met_on_the_way
                && (away || mv.swim || boss_far || dodge.is_some())
                && (for_a_gap
                    || st.lob.as_ref().is_some_and(lives::Lob::hops)
                    || !self.grate_near(st.q, dir));
            let stands = dir.is_none();
            // The gun, as long as the move leaves it free
            let throws = st.throwing > 0 || self.throw_due(look, st, mv);
            // A kid in the air off a ledge fires on the boss as the hands do; a squid's flight
            // holds fire
            let air_boss = st.in_air
                && !st.squid
                && st.jump_to.is_none()
                && matches!(mv.gun, MoveGun::Boss(_));
            // And air on what comes as well: the game's kid fires in the air as on the ground
            let air_kid = st.in_air
                && !st.squid
                && st.jump_to.is_none()
                && matches!(
                    mv.gun,
                    MoveGun::Boss(_) | MoveGun::Comers | MoveGun::Ring(..)
                );
            let air_boss = air_boss || air_kid;
            let fires_anyway = !away
                && dodge.is_none()
                && (!st.in_air || air_boss)
                && !throws
                && st.ink >= INK_FLOOR
                && !boss_ahead
                && mv.gun != MoveGun::Chain
                && (mv.gun != MoveGun::Strip || (stands && throat_now(st)))
                && (mv.gun != MoveGun::Silent || (stands && !swims))
                && (!swum || goal_fires || stands);
            let firing = (ring_held && !st.in_air)
                || (met_on_the_way && (!st.in_air || air_kid) && !throws)
                || fires_anyway;
            // The tap at the feet on the enemy's ink has the gun before what it is on ([`Brain::feet_tap_step`])
            let tap_holds = self.feet_tap_step(st, owner, throws);
            let firing = firing && !tap_holds;
            // Fired only for what bites on the way, the gun is on nothing else
            st.meet_way = if swum && !goal_fires {
                swum_meet.filter(|_| !fires_anyway)
            } else {
                way_left.filter(|_| met_on_the_way && !fires_anyway)
            };
            // On the enemy's ink a way painted ahead fires its shots along the way, the gun free of what bites, and the feet go as a kid
            // firing till they are on what the shots laid ([`crate::sequences::Gun::PaintAhead`])
            let painting = st.paint_ahead
                && !st.in_air
                && if owner == Owner::Enemy {
                    // A squid at speed rides over a patch of it, as the drive's does (`brain`'s `SWIM_CROSS_SPEED`)
                    !(st.squid && st.speed >= crate::brain::SWIM_CROSS_SPEED)
                } else {
                    self.lane_open(look, st, dir)
                }
                && !firing
                && !throws
                && st.ink >= INK_FLOOR + gun::shot_ink()
                && dir.is_some();
            // A shot is a kid's: a step that fires goes at a walk firing, as the drive's does, and
            // no squid's swim, which the hands cannot give it at once
            let swimming = swims && !firing && !painting && st.shot_ago >= SQUID_AFTER_SHOT;
            if !st.in_air {
                st.squid = swimming && owner == Owner::Ours;
            }
            // ZR down on a lesser: no tap for a crossing of the enemy's ink
            let wades_firing = firing && st.on.is_some_and(|r| r != ON_BOSS);
            // A chain's way to a Fish Stick's side has the gun silent, as the drive's while the
            // chain swims (`Executor::tactic_choice`): nothing painted ahead of it, a squid on our
            // ink and a kid on bare ground (`walls`' swim)
            let chain_silent = mv.gun == MoveGun::Chain && crate::walls::strip_climb();
            let (speed, pace) = if st.in_air {
                if st.squid || away {
                    (AIR_SQUID, Pace::Air)
                } else {
                    (AIR_ALONG, Pace::Air)
                }
            } else {
                match owner {
                    Owner::Ours if swimming => (STEER_SQUID_FULL, Pace::Swim),
                    Owner::Enemy if (firing || painting) && !st.enemy_fast => {
                        (WADE_PLAN_FIRING[wade_bin(st.enemy_run)], Pace::Wade)
                    }
                    Owner::Enemy if wades_firing => {
                        (WADE_FIRING[wade_bin(st.enemy_run)], Pace::Wade)
                    }
                    Owner::Enemy => {
                        let wade = enemy_wade(st.enemy_run, st.enemy_fast);
                        (wade, Pace::Wade)
                    }
                    _ if firing || st.shot_ago < SHOT_WALK_FRAMES => (WALK_FIRING, Pace::Firing),
                    // The run's chain as the drive's own rule has it (`thunder_way`): going, the
                    // gun free, the hands empty, the tank above the tap's and no grate ahead; a
                    // walk until the camera, turning to the way by its law, is within the tap's
                    // cone. Not by the game's laws ([`law`]): the hands have no tap, nor its camera
                    Owner::Neither
                        if !chain_silent
                            && !st.holding
                            && st.throwing == 0
                            && st.ink > crate::brain::THUNDER_RUN_INK
                            && !self.grate_near(st.q, dir) =>
                    {
                        match dir {
                            Some(d) => {
                                let on = run_camera(st, d, dt);
                                let pace = if on >= 0.5 {
                                    Pace::PaintSwim
                                } else {
                                    Pace::Walk
                                };
                                (on * PAINT_SWIM + (1.0 - on) * WALK, pace)
                            }
                            None => (WALK, Pace::Walk),
                        }
                    }
                    _ => (WALK, Pace::Walk),
                }
            };
            // A given B off the ground begins a jump, held as long as it is given
            if let Some(x) = given() {
                if x.b && !st.in_air && st.jump_to.is_none() && st.knock.is_none() {
                    let v = [st.vel_was[0] + st.vel_off[0], st.vel_was[1] + st.vel_off[1]];
                    st.in_air = true;
                    st.fall = -crate::nav::JUMP_RISE;
                    st.air = Some(flight::Air::taking_off(v));
                }
                st.b_until = st.t + i32::from(x.b);
            }
            // A surface sample or a world's pace variation can ask for
            // more than a full swim. Knockback has its own impulse below.
            let speed = speed.min(crate::brain::SWIM_TOP);
            st.pace = if dir.is_none() { Pace::Stand } else { pace };
            if st.squid_first.is_none() {
                st.squid_first = Some(st.squid && !firing && !st.in_air);
            }
            st.shot_ago = if firing || painting {
                0.0
            } else {
                st.shot_ago + dt
            };
            if painting && let Some(d) = dir {
                // The trigger goes once the camera is on the way
                let cone = crate::brain::FREE_SHOT_ON;
                let on = camera_ahead(st, d, crate::brain::WADE_AHEAD, cone, dt);
                self.paint_ahead_shots(look, st, d, on * dt);
            } else {
                st.paint_due = if firing { 0.0 } else { -gun_up() };
            }
            // Frames into a stretch of the enemy's ink, which the feet slow on the longer they are on it, and how they came onto it
            if owner == Owner::Enemy && st.enemy_run == 0.0 {
                st.enemy_fast = st.squid && st.speed >= ENEMY_RUN_FROM;
            }
            st.enemy_run = match owner {
                Owner::Enemy => st.enemy_run + dt,
                _ => 0.0,
            };
            st.landing = (st.landing - dt).max(0.0);
            st.speed = if st.landing > 0.0 || dir.is_none() {
                0.0
            } else {
                speed
            };
            let stepped_from = st.q;
            let steered = st.knock.is_none() && st.jump_to.is_none() && !st.in_air;
            // Jump the feet in the air by the game's channels ([`Brain::air_frames`])
            let airborne = st.air.is_some();
            // A knock frame by frame with the feet's own way as the game lets it ([`Brain::knock_frames`]), its velocity its own
            let knock_frames = st.knock.is_some() && !(airborne);
            if let Some((way, left)) = st.knock.filter(|_| knock_frames) {
                let asked = dir
                    .filter(|_| st.landing <= 0.0)
                    .map(|d| [d[0] * speed, d[1] * speed]);
                self.knock_frames(look, st, way, left, asked, dt);
            } else if let Some((way, left)) = st.knock.filter(|_| !(airborne)) {
                // Carried by a bite's knock, whatever the move wished
                let len = if st.knock_pace > 0.0 {
                    // The game's: a displacement a frame that falls by its factor
                    let frames = dt.max(1.0);
                    let len = st.knock_pace * (1.0 - EEL_KNOCK_DECAY.powf(frames))
                        / (1.0 - EEL_KNOCK_DECAY);
                    st.knock_pace *= EEL_KNOCK_DECAY.powf(frames);
                    len
                } else {
                    EEL_KNOCK / EEL_KNOCK_FRAMES * dt.min(left)
                };
                if st.knock_pace > 0.0 {
                    let (q, drowned) = self.knocked_to(st.q, way, len);
                    st.q = q;
                    if drowned {
                        // Keep the cause for the job report. This knock
                        // already zeroes HP before the ground check.
                        st.water |= look.play;
                        st.hp = 0.0;
                    }
                } else if self.step_free(st.q, way, len, false) {
                    st.q[0] += way[0] * len;
                    st.q[2] += way[1] * len;
                }
                st.knock = if st.knock_pace > 0.0 {
                    (st.knock_pace >= EEL_KNOCK_LEAST).then_some((way, left))
                } else {
                    (left > dt).then_some((way, left - dt))
                };
            } else if airborne {
                // The form by the given ZL where the inputs are given, else the step's own wish
                let swim = if given().is_some() { mv.swim } else { swimming };
                self.air_frames(st, dir, swim, firing, dt);
            } else if let Some(to) = st.jump_to {
                // At what it was measured: at a knock's 0.1 the mind's jump came down in the gap it
                // was to clear
                let len = (st.jump_along * dt)
                    .min(dt * crate::brain::SWIM_TOP)
                    .min(flat(st.q, to));
                let d = toward(st.q, to);
                if self.air_free(st.q, d, len) {
                    st.q[0] += d[0] * len;
                    st.q[2] += d[1] * len;
                }
            } else if let Some(d) = dir.filter(|_| st.landing <= 0.0) {
                let len = speed * dt;
                // A small step on the way somewhere is jumped, as the drive's wall does, B held to
                // the landing: a straight line in the mind stopped at its foot
                let hops = given().is_none() && matches!(mv.way, Way::Along(_));
                let up = ((goal_way || hops) && !st.in_air && !self.step_free(st.q, d, len, false))
                    .then(|| self.step_up_ahead(st.q, d))
                    .flatten()
                    .filter(|top| {
                        top[1] - st.q[1] <= crate::nav::JUMP_UP_ENEMY
                            || self.run_owner(look, st, st.q) != Owner::Enemy
                    });
                if let Some(top) = up {
                    let frames = crate::walls::STEP_RISE;
                    st.over = Some((st.q, 0.0, top, frames));
                    st.step_over = Some(top);
                } else {
                    // Round the enemy's ink where a turn of the way keeps off it, as the drive's
                    // routes go round it: straight through, a stretch of it takes the feet at its
                    // wade's crawl
                    let ways = TURNS
                        .iter()
                        .map(|(s, c)| [d[0] * c - d[1] * s, d[0] * s + d[1] * c])
                        .filter(|way| self.step_free(st.q, *way, len, sheer));
                    // A landing's ink is there from the frame it lands, which is by the step's end
                    // when that comes within the step
                    let now = st.t as f32;
                    let lands_by = |q: [f32; 3]| {
                        look.fc.zones.iter().any(|z| {
                            z.name == "missile"
                                && z.frames > 0.0
                                && z.frames <= now
                                && flat(z.centre, q) < MISSILE_INKS
                        }) || st.missiles[..st.missiles_n].iter().any(|m| {
                            m.lands_at <= now && m.place.is_some_and(|p| flat(p, q) < MISSILE_INKS)
                        })
                    };
                    let landed_at = |q: [f32; 3]| {
                        (0..st.inked_n).any(|k| flat(st.inked[k], q) < MISSILE_INKS) || lands_by(q)
                    };
                    let mut first = None;
                    let mut dry = None;
                    for way in ways {
                        first.get_or_insert(way);
                        // A landing's ink where the step ends once the game has steered it
                        // ([`steer_after_shot`])
                        let drift = steered
                            .then(|| steer_by(st, [way[0] * len / dt, way[1] * len / dt], dt))
                            .flatten()
                            .map_or([0.0, 0.0], |(d, goes, _)| [d[0] * goes, d[1] * goes]);
                        let to = [st.q[0] + way[0] * len, st.q[1], st.q[2] + way[1] * len];
                        let steered_to = [to[0] + drift[0], to[1], to[2] + drift[1]];
                        if owner == Owner::Enemy
                            || st.paint_ahead
                            || if st.paint_run.is_some() {
                                self.run_owner(look, st, steered_to) != Owner::Enemy
                            } else {
                                !(landed_at(steered_to)
                                    || (self.paint.owner(to[0], to[2], w.f).0 == Owner::Enemy
                                        && !st.painted_over(to)))
                            }
                        {
                            dry = Some(way);
                            break;
                        }
                    }
                    if let Some(way) = dry.or(first) {
                        st.q[0] += way[0] * len;
                        st.q[2] += way[1] * len;
                        st.last_way = Some(way);
                    }
                }
            }
            if !knock_frames && st.over.is_none() {
                self.steer_feet(st, stepped_from, dt, steered);
            }
            if steered && st.over.is_none() {
                self.follow_down(st, stepped_from, dt);
            }
            self.stopped_by_bodies(look, st, stepped_from, dt, !st.in_air);
            // The tank as a squid on our ink: a stand on a Fish Stick's top for its next throw is
            // one; not while a bomb's lock holds it
            let unlocked = (st.spent_ago - TANK_LOCK).clamp(0.0, dt);
            let fill_ground = if st.paint_run.is_some() {
                self.run_owner(look, st, st.q)
            } else {
                owner
            };
            let can_fill = st.paint_run.is_none() || fill_ground != Owner::Enemy;
            if can_fill
                && (fill_ground == Owner::Ours || (self.top_under(st.q).is_some()))
                && (swims || matches!(mv.way, Way::Eggs))
                && !firing
                && st.t as f32 > st.ink_locked
            {
                st.ink = (st.ink + TANK_FILLS * unlocked).min(1.0);
            } else if can_fill && !st.squid && st.t as f32 > st.ink_locked {
                st.ink = (st.ink + KID_FILLS * unlocked).min(1.0);
            }
            // The tank as the step's shots and throws find it: what they take of it begins the lock again
            let ink_was = st.ink;
            self.fall_and_water(st, dt);
            if !st.in_air {
                st.jump_to = None;
            }
            if pass_bank {
                st.bank(from_t);
            } else {
                self.eggs_in_the_mind(look, st, mv, step, from);
            }
            if st.in_flight_n > 0 {
                self.boss_shots_land(look, st);
            }
            if st.lesser_flight_n > 0 && st.lesser_shots_land() {
                count_kills(look, st);
            }
            // The given trigger's shots on their way an update on, at what is where it is now
            // ([`fly_given`])
            if !st.flying.is_empty() {
                let mut flying = core::mem::take(&mut st.flying);
                for _ in 0..step.max(1) {
                    if flying.is_empty() {
                        break;
                    }
                    for m in fly_given(self, look, st, &mut flying) {
                        if m.record.is_some() && m.key.0 == 0 {
                            st.own.met_body(m.key.2, m.age);
                        }
                    }
                }
                st.flying = flying;
            }
            if let MoveGun::Ring(point, pitch) = mv.gun
                && firing
            {
                if given().is_none() {
                    st.ring_camera(point, pitch, step);
                }
                st.on = None;
            } else if firing {
                self.fire_step(look, st, mv, dt, ring_held);
            } else {
                st.on = None;
                st.shots_due = if painting {
                    st.paint_due.min(0.0)
                } else {
                    -gun_up()
                };
                st.aim_t = st.t as f32;
            }
            self.keep_down(st, mv);
            // A bomb to throw goes at its release with the feet where it is thrown from, its aim's
            // frames after they get there, and its kill comes a flight later wherever they are by
            // then; the other launcher's from the same place once the tank is back to a bomb's
            // after the throw's lock, the feet moving meanwhile as they will; and none past the
            // window, when the launchers are going up. From anywhere else in a bomb's reach of the
            // launcher it goes too, once the launchers are low, the aim on and the tank back: the
            // feet swim between the throws, filling it
            let cup_next = st.boss.and_then(|b| match st.bombs {
                0 => Some(b.at),
                1 => b.second,
                _ => None,
            });
            let elsewhere = st.boss.is_some_and(|b| {
                b.bomb_from
                    .is_some_and(|(from, _)| flat(st.q, from) > BOMB_STAND)
                    && cup_next.is_some_and(|c| bomb_reaches(st.q, c))
            });
            if let Some(b) = st.boss
                && let Some((from, release)) = b.bomb_from
                && !st.in_air
                && (flat(st.q, from) <= BOMB_STAND || elsewhere)
            {
                let tank_ready = st.ink >= BOMB_INK && st.t as f32 >= st.ink_locked + BOMB_HOLD;
                let at = if elsewhere {
                    (st.bombs < b.cups
                        && tank_ready
                        && st.t as f32 >= b.ready
                        && st.t as f32 >= st.bomb_back)
                        .then_some(st.t as f32)
                } else {
                    let stood = *st.bomb_stood.get_or_insert(st.t - step) as f32;
                    let first = release
                        .max(stood + (release - b.arrive).max(0.0))
                        .max(st.bomb_back);
                    match st.bombs {
                        0 if st.t as f32 >= first => Some(first),
                        1 if b.second.is_some() && tank_ready => Some(st.t as f32),
                        _ => None,
                    }
                }
                .filter(|at| at + BOMB_FLIES <= b.until);
                if let Some(at) = at {
                    let cup = if st.bombs == 0 { Some(b.at) } else { b.second };
                    st.cups_dead[st.bombs as usize] = cup.map(|c| (c, at + BOMB_FLIES));
                    st.bombs += 1;
                    st.ink -= BOMB_INK;
                    st.ink_locked = at + BOMB_INK_LOCK;
                    if st.bombs >= b.cups {
                        st.boss_dead = Some((at + BOMB_FLIES).round() as i32);
                        st.boss_dead_q = Some(st.q);
                        st.boss_left = 0.0;
                    }
                }
            } else if !st.in_air {
                st.bomb_stood = None;
            }
            // There for the plan's first task for as long as it stays there
            if let Some(t) = &look.plan {
                // Or where the plan's own tactic has the feet go for it, which knows the place better: at the end of its way
                if mv.does_plan && !away && dir.is_none() && !st.in_air {
                    st.plan_spot = Some(st.q);
                }
                let at_spot = st
                    .plan_spot
                    .is_some_and(|q| flat(st.q, q) <= PLAN_SPOT_NEAR);
                // Under an egg on a Fish Stick's top is not at it
                if (flat(st.q, t.place) > t.near && !at_spot) || t.climb_from(st.q) > 0.0 {
                    st.plan_there = None;
                } else if st.plan_there.is_none() {
                    st.plan_there = Some(st.t);
                    st.plan_busy = 0.0;
                } else if firing
                    && st
                        .on
                        .is_some_and(|r| st.comers.iter().any(|c| c.record == r && c.hp > 0.0))
                {
                    st.plan_busy += dt;
                }
            }
            self.comers_come(look, st, dt);
            // Let the ring see this step's stamps by the frame each one lands.
            let watching = st.paint_run.as_ref().is_some_and(|p| !p.rings.is_empty());
            if watching {
                self.own_steps(look, st, step);
            }
            self.what_lands(look, st, step);
            if !watching {
                self.own_steps(look, st, step);
            }
            if firing && matches!(mv.gun, MoveGun::Ring(..)) {
                self.ring_fire(look, st, dt);
            }
            self.ink_step(look, st, step, owner, hp_before);
            if st.hp <= 0.0 {
                st.dead_at = Some(st.t);
            }
            // The step's shots (or a throw) took ink: the tank's lock begins again
            st.spent_ago = if st.ink < ink_was - 1e-6 {
                0.0
            } else {
                st.spent_ago + dt
            };
        }
        let eel = st
            .comers
            .iter()
            .find(|c| c.kind == crate::world::KIND_EEL)
            .map(|c| c.pos);
        st.foresight.stage_ends(st.q, st.t, eel);
    }

    /// A step on the floor, including a roll or a map segment. Damage is
    /// accumulated independently of HP restored after the lock expires.
    fn ink_step(&self, look: &Look, st: &mut State, step: i32, previous: Owner, hp_before: f32) {
        // For a coarse step we only know the total of the other hits, charged at the start and
        // holding recovery through the step.
        let hurt = st.hp < hp_before;
        let takes = {
            let owner = if st.in_air {
                Owner::Neither
            } else if st.paint_run.is_some() {
                self.run_owner(look, st, st.q)
            } else {
                previous
            };
            let dt = step as f32;
            let takes = if owner != Owner::Enemy || hp_before <= ENEMY_INK_STOPS {
                0.
            } else {
                ENEMY_INK_BY[wade_bin(st.enemy_run)] * dt
            };
            let takes = takes.min((hp_before - ENEMY_INK_STOPS).max(0.));
            st.hp -= takes;
            st.recover(owner, step, hurt);
            takes
        };
        st.lost += takes;
        st.cost += takes * later(st.t);
        if st.on_the_way {
            st.ink_lost += takes;
        } else {
            st.ink_there += takes;
        }
    }

    /// A step's shots painting ahead along a way ([`crate::sequences::Gun::PaintAhead`]): at the
    /// gun's rate, each the tank's shot, its strip ours from where the feet are, down a flight's
    /// frames on ([`PAINT_AHEAD_FROM`]). The tap at the feet on the enemy's ink in the look's own
    /// steps, the hands' rule: a kid on it, on the ground, not a squid at speed riding over it,
    /// with a way, a shot in the tank and no throw, begins one; its blot is under the feet
    /// [`FEET_FREE`] frames on, a strip of ours from [`FEET_PATCH_BACK`] behind them to
    /// [`FEET_PATCH_AHEAD`] along its way (`painted`, as the part's own paint ahead has its shots,
    /// so the feet swim on it where the part swims and walk firing where it fires), one shot of the
    /// tank; the next no sooner than [`crate::hands::FEET_AGAIN`] on
    fn feet_tap_step(&self, st: &mut State, owner: Owner, throws: bool) -> bool {
        let t = st.t;
        if !st.refilling {
            st.feet_tap = None;
            return t < st.gun_back;
        }
        let dir = Some(st.aim);
        let foul = owner != Owner::Ours && self.lane_takes(st.q);
        if let Some((t0, d)) = st.feet_tap
            && t >= t0 + FEET_FREE
        {
            st.feet_tap = None;
            st.feet_next = t0 + crate::hands::FEET_AGAIN as i32;
            st.gun_back = t + FEET_AIM_BACK;
            if (st.paint_run.is_some() || st.painted_n < PAINTED_KEPT) && st.ink >= gun::shot_ink()
            {
                st.ink -= gun::shot_ink();
                let back = PAINT_AHEAD_FROM + FEET_PATCH_BACK;
                let from = [st.q[0] - d[0] * back, st.q[1], st.q[2] - d[1] * back];
                st.strip(from, d, FEET_PATCH_BACK + FEET_PATCH_AHEAD, t as f32);
            }
        }
        let on = foul
            && !st.in_air
            && !(st.squid && st.speed >= crate::brain::SWIM_CROSS_SPEED)
            && !throws
            && (st.knock.is_none() || (st.knock_pace < DIVE_UNDER))
            && st.ink >= INK_FLOOR;
        match (st.feet_tap, dir) {
            (None, Some(d)) if on && t >= st.feet_next => st.feet_tap = Some((t, d)),
            // Off the ink before its blot: given up
            (Some(_), _) if !foul => st.feet_tap = None,
            _ => {}
        }
        st.feet_tap.is_some() || t < st.gun_back
    }

    /// Whether the feet's way wants a shot of a way painted ahead ([`crate::hands::lane_wants_paint`]), by the run's own ground
    fn lane_open(&self, look: &Look, st: &State, dir: Option<[f32; 2]>) -> bool {
        let Some(d) = dir else { return false };
        crate::hands::lane_wants_paint(st.q, d, st.squid, |q| {
            self.lane_takes(q)
                .then(|| self.run_owner(look, st, q) == Owner::Ours)
        })
    }

    /// Whether the ground at a place, near the height given, takes ink
    pub(crate) fn lane_takes(&self, q: [f32; 3]) -> bool {
        self.nav
            .as_ref()
            .is_none_or(|n| n.grid.takes_ink(q[0], q[1], q[2], n.water))
    }

    fn paint_ahead_shots(&self, look: &Look, st: &mut State, d: [f32; 2], dt: f32) {
        let every = gun::shot_frames().max(1.0);
        st.paint_due += dt;
        while st.paint_due >= every {
            st.paint_due -= every;
            if st.ink < gun::shot_ink() || (st.paint_run.is_none() && st.painted_n >= PAINTED_KEPT)
            {
                st.paint_due = 0.0;
                break;
            }
            st.ink -= gun::shot_ink();
            // Its shots hold the tank as any other's do
            st.spent_ago = 0.0;
            let shot_t = st.t as f32 - st.paint_due;
            // By the game's own law of paint: the shot flies as the camera has it and lays its stamps where it lands and drops
            if st.paint_run.is_some() {
                st.action
                    .idle((shot_t - st.shot_last - gun::shot_frames()).max(0.0));
                st.shot_last = shot_t;
                let vel = [st.vel_was[0], 0.0, st.vel_was[1]];
                let flight = st.fire(st.q, vel);
                self.own_fires(look, st, flight, None, shot_t);
                continue;
            }
            st.strip(
                st.q,
                d,
                crate::brain::WADE_AHEAD + PAINT_AHEAD_RUNS - PAINT_AHEAD_FROM,
                shot_t + gun::flight_frames(crate::brain::WADE_AHEAD),
            );
        }
    }

    /// Where falling feet go by the brain's reflexes, as the drive's `land` and `fall_clear` have
    /// them: over the sea the nearest land ([`Brain::land_way`]), else, a fall from high enough,
    /// off what comes after them below ([`crate::tactics::fall_clear_way`]); none where neither has
    /// them
    fn reflex_in_air(&self, st: &State) -> Option<[f32; 2]> {
        let on_a_column = self.top_under(st.q).is_some();
        if self.falls_in(st.q, on_a_column) {
            return self.land_way(st.q, -st.fall);
        }
        if st.fall > 0.0 && self.falls_clear_from(st.q, on_a_column) {
            return crate::tactics::fall_clear_way(
                st.q,
                st.comers.iter().filter(|c| c.hp > 0.0).map(|c| c.pos),
            );
        }
        None
    }

    /// A step's frames under a knock, as the game has them: each frame the knock's displacement as
    /// before (an Eel's by the game's law, into the sea a drowning; a lesser's by the measured
    /// carry), and the feet's own velocity steered toward what the stick asks by the steering's law
    /// ([`steer_by`]) with its cap cut by the knock's loss of control ([`knock_weight`]); what is
    /// asked is the brain's `knocked` way, back against a carry that goes to the sea before it
    /// stops ([`Brain::carried_to_sea`]), a squid on our ink, else the move's own (`asked`, a
    /// frame's)
    fn knock_frames(
        &self,
        look: &Look,
        st: &mut State,
        way: [f32; 2],
        mut left: f32,
        asked: Option<[f32; 2]>,
        dt: f32,
    ) {
        let mut v = [st.vel_was[0] + st.vel_off[0], st.vel_was[1] + st.vel_off[1]];
        for _ in 0..dt.max(1.0) as u32 {
            let modelled = st.knock_pace > 0.0;
            let k = match st.knock {
                None => 0.0,
                Some(_) if modelled => st.knock_pace,
                Some(_) => EEL_KNOCK / EEL_KNOCK_FRAMES,
            };
            let knock = [way[0] * k, way[1] * k];
            if k > 0.0 {
                if modelled {
                    let (q, drowned) = self.knocked_to(st.q, way, k);
                    if drowned || st.q[1] - q[1] > STEP_UP {
                        st.q = [q[0], st.q[1], q[2]];
                        st.in_air = true;
                        st.air = Some(flight::Air::off(v));
                        st.vel_was = v;
                        st.vel_off = [0.0, 0.0];
                        return;
                    }
                    st.q = q;
                    if drowned {
                        // Keep the cause for the job report. This knock
                        // already zeroes HP before the ground check.
                        st.water |= look.play;
                        st.hp = 0.0;
                        break;
                    }
                } else if self.step_free(st.q, way, k, false) {
                    st.q[0] += way[0] * k;
                    st.q[2] += way[1] * k;
                }
            }
            // What the stick asks
            let carry = [knock[0] + v[0], knock[1] + v[1]];
            let carried = carry[0].hyp(carry[1]);
            let to_sea = st.knock.is_some()
                && !st.row_flight
                && carried >= crate::tactics::KNOCK_SPEED_LAST
                && self.carried_to_sea(
                    st.q,
                    [carry[0] / carried, carry[1] / carried],
                    carried,
                    true,
                );
            let u = if to_sea {
                let ours = self.run_owner(look, st, st.q) == Owner::Ours;
                st.squid = ours;
                let pace = if ours { STEER_SQUID_FULL } else { WALK };
                [-carry[0] / carried * pace, -carry[1] / carried * pace]
            } else {
                asked.unwrap_or([0.0, 0.0])
            };
            // Toward it by the steering, its cap cut by the knock's hold
            let share = knock_weight([u[0] - v[0], u[1] - v[1]], knock, st.knock_ctl);
            st.vel_was = v;
            st.vel_off = [0.0, 0.0];
            v = match steer_by(st, u, 1.0) {
                Some((d, _, rest)) => {
                    let off = (v[0] - u[0]).hyp(v[1] - u[1]);
                    let cap = (off - rest).max(0.0) * share;
                    let rest = (off - cap).max(0.0);
                    [u[0] + d[0] * rest, u[1] + d[1] * rest]
                }
                None => u,
            };
            let len = v[0].hyp(v[1]);
            if len > 1e-4 {
                if self.step_free(st.q, [v[0] / len, v[1] / len], len, false) {
                    st.q[0] += v[0];
                    st.q[2] += v[1];
                } else {
                    v = [0.0, 0.0];
                }
            }
            if let Some(y) = self
                .ground_under(st.q)
                .filter(|y| (y - st.q[1]).abs() < STEP_UP)
            {
                st.q[1] = y;
            }
            st.knock_ctl *= EEL_KNOCK_DECAY;
            if modelled {
                st.knock_pace *= EEL_KNOCK_DECAY;
                if st.knock_pace < EEL_KNOCK_LEAST {
                    st.knock = None;
                    st.knock_pace = 0.0;
                }
            } else if st.knock.is_some() {
                left -= 1.0;
                st.knock = (left > 0.0).then_some((way, left));
            }
        }
        st.vel_was = v;
        st.vel_off = [0.0, 0.0];
    }

    /// Whether a bite's knock taken now carries feet in a state into the water, by the game's law:
    /// the knock of `pace` a frame along `way`, held `hold` seconds, taken as a bite in the mind
    /// takes it ([`State::knock_begins`]), then the mind's knock frames till it is spent
    /// ([`Brain::knock_frames`]: over drops, a wall stopping it, the stick against a carry that
    /// goes to the sea, the feet standing else); where they go in, how far from where they were
    fn law_drowns(
        &self,
        look: &Look,
        st: &State,
        way: [f32; 2],
        pace: f32,
        hold: f32,
    ) -> Option<f32> {
        self.sea_along(st.q, way, pace / (1.0 - EEL_KNOCK_DECAY) + LAW_SEA_SPARE)?;
        let mut s = st.clone();
        s.knock = Some((way, 0.0));
        s.knock_pace = pace;
        s.over = None;
        s.knock_begins(way, pace, hold);
        for _ in 0..LAW_FRAMES_MOST {
            // Past an edge back for the nearest land, as the hands' reflex goes
            if s.in_air && s.air.is_some() {
                let back = self.reflex_in_air(&s);
                self.air_frames(&mut s, back, true, false, 1.0);
                if !s.in_air {
                    let sea = self.nav.as_ref().is_some_and(|n| s.q[1] < n.water);
                    return sea.then(|| flat(st.q, s.q));
                }
                continue;
            }
            self.knock_frames(look, &mut s, way, 0.0, None, 1.0);
            if s.hp <= 0.0 {
                return Some(flat(st.q, s.q));
            }
            if s.knock.is_none() && !s.in_air {
                break;
            }
        }
        None
    }

    /// The feet's real velocity steered as the game steers it ([`STEER`]): a step of the mind moved
    /// them from a place at the move's own velocity, and the real one, off that by what the step
    /// before left and by the change of velocity the step asks, comes onto it by the steering's cap
    /// a frame, the feet going on by the difference meanwhile, where the ground lets them
    fn steer_feet(&self, st: &mut State, from: [f32; 3], dt: f32, steered: bool) {
        let u = [(st.q[0] - from[0]) / dt, (st.q[2] - from[2]) / dt];
        let Some((d, goes, left)) = steer_off(st, u, dt, steered) else {
            return;
        };
        let to = [st.q[0] + d[0] * goes, st.q[1], st.q[2] + d[1] * goes];
        if goes > 0.01 && self.stride_free(from, to, false) {
            st.q = to;
            if let Some(y) = self
                .ground_under(st.q)
                .filter(|y| (y - st.q[1]).abs() < STEP_UP)
            {
                st.q[1] = y;
            }
            st.vel_off = [d[0] * left, d[1] * left];
        } else {
            // Against what stops it, the difference is gone
            st.vel_off = if goes > 0.01 {
                [0.0, 0.0]
            } else {
                [d[0] * left, d[1] * left]
            };
        }
    }

    /// The feet's step from a place stopped by the bodies on it and slid round them ([`bodily`]).
    /// The caller says whether lessers count: they do for a jump off a wall, not for a roll.
    fn stopped_by_bodies(
        &self,
        look: &Look,
        st: &mut State,
        from: [f32; 3],
        dt: f32,
        lessers: bool,
    ) {
        let was = [st.q[0] - from[0], st.q[2] - from[2]];
        let mut d = bodies::resolve(look, st, from, dt, lessers);
        if d == was {
            return;
        }
        // A slide can enter a different cell from the tested stride.
        let to = [from[0] + d[0], st.q[1], from[2] + d[1]];
        let airborne = st.in_air;
        let clear = if airborne {
            self.air_free([from[0], st.q[1], from[2]], d, 1.)
        } else {
            self.stride_free(from, to, true)
        };
        if clear {
            st.q = to;
        } else {
            st.q = [from[0], if airborne { st.q[1] } else { from[1] }, from[2]];
            d = [0.; 2];
        }
        // The controller can still be driving inward while the inside of the umbrella pushes the
        // player out. Do not turn a separating displacement into stick momentum on release.
        if st.knock.is_some() || d[0] * (d[0] - was[0]) + d[1] * (d[1] - was[1]) > 1e-6 {
            return;
        }
        st.vel_was = [d[0] / dt, d[1] / dt];
        st.vel_off = [0.0, 0.0];
    }

    /// Where a move has the feet going from where they have got to, if anywhere
    fn way_at(&self, look: &Look, st: &State, mv: &Move) -> Option<[f32; 2]> {
        let q = st.q;
        // Got on from its place, it stays where that took it
        if st.then_over_gone && mv.then_over.is_some() {
            return None;
        }
        match &mv.way {
            Way::Stand => None,
            Way::Along(d) => Some(*d),
            Way::To(goal, r) => {
                (flat(q, *goal) > *r || floor_above(q, *goal)).then(|| toward(q, *goal))
            }
            Way::Over(..) => None,
            Way::Leap(to) => {
                ((st.in_air || !st.leapt) && flat(q, *to) > 0.3).then(|| toward(q, *to))
            }
            Way::Path(points) => self
                .required_step(points, q)
                .map(|up| toward(up.base, up.top))
                .or_else(|| path_next(points, q).map(|next| toward(q, next))),
            Way::Eggs => self.eggs_to(look, st).map(|to| toward(q, to)),
        }
    }

    /// Where the eggs' way has the feet going from where they have got to ([`Way::Eggs`]), from the run's state ([`Brain::egg_way`])
    fn eggs_to(&self, look: &Look, st: &State) -> Option<[f32; 3]> {
        let eggs = look
            .eggs
            .iter()
            .chain(st.drops.iter())
            .enumerate()
            .filter(|(k, _)| st.taken & (1 << k) == 0)
            .map(|(_, e)| *e);
        self.egg_way(
            eggs,
            st.q,
            st.holding,
            st.throwing > 0,
            look.column,
            look.w.basket,
            look.w.tide,
        )
    }

    /// The eggs' way as the drive takes it under a planner's part from the world as it is:
    /// [`Brain::egg_way`] of the eggs the look has (`look_at`'s), the egg held, a throw under way
    /// and the Fish Stick under the feet, so that its feet are the mind's run of the part's
    pub(crate) fn egg_way_of_world(&self, w: &World, throwing: bool) -> Option<[f32; 3]> {
        let column = self.column_under(w);
        let eggs = w
            .eggs
            .iter()
            .filter(|e| finite(e.position) && crate::world::egg_to_get(e))
            .map(|e| self.egg_at(e))
            .filter(|e| column.is_some() || !self.up_high(*e) || self.top_under(*e).is_some())
            .take(32);
        self.egg_way(
            eggs,
            w.pos(),
            w.held > 0,
            throwing,
            column,
            w.basket,
            w.tide,
        )
    }

    /// The one code of the eggs' way, the mind's runs' and the drive's under a part: none while a throw goes or with the egg on a Fish
    /// Stick's top; with an egg, home till within [`DEPOSIT_GOAL`] of the basket; else to the nearest of the eggs there is to take from here
    /// ([`Brain::egg_for`])
    #[allow(clippy::too_many_arguments)]
    fn egg_way(
        &self,
        eggs: impl Iterator<Item = [f32; 3]>,
        q: [f32; 3],
        holding: bool,
        throwing: bool,
        column: Option<[f32; 3]>,
        basket: Option<[f32; 3]>,
        tide: u8,
    ) -> Option<[f32; 3]> {
        let roads = || {
            Some(crate::nav::roads_kept(tide))
                .flatten()
                .zip(self.nav.as_ref())
        };
        let on_it = column.is_some_and(|axis| {
            flat(axis, q) < COLUMN_ON_TOP && q[1] >= axis[1] + PILLAR_TOP - COLUMN_UNDER
        }) || self.top_under(q).is_some();
        if throwing {
            None
        } else if holding && on_it {
            // On a Fish Stick's top it stays: the tank fills there, and the egg goes from there
            None
        } else if holding {
            let b = basket?;
            (flat(q, b) > DEPOSIT_GOAL).then(|| {
                let by_road =
                    roads()
                        .filter(|(_, nav)| !nav.walk_clear(q, b))
                        .and_then(|(r, nav)| {
                            let i = r.place(nav, q)?;
                            let (j, t) = r.homes(b)?[i];
                            t.is_finite().then(|| r.next(i, usize::from(j)))
                        });
                by_road.unwrap_or(b)
            })
        } else if let Some((r, nav)) = roads() {
            let there: Vec<[f32; 3]> = eggs.filter(|e| self.egg_for(*e, q)).collect();
            egg_by_road(r, nav, &there, q, basket).or_else(|| {
                there
                    .into_iter()
                    .min_by(|a, b| flat(*a, q).total_cmp(&flat(*b, q)))
            })
        } else {
            eggs.filter(|e| self.egg_for(*e, q))
                .min_by(|a, b| flat(*a, q).total_cmp(&flat(*b, q)))
        }
    }

    /// What a later stage's feet do about the missiles to land, as the drive's `under_fire` has
    /// them: out of the soonest landing that reaches them before a swim from now would be out of
    /// it, its centre behind them (`Some(ome(way))`), or, out of reach, no step into one that lands
    /// before they could be out again (`Some(None)`, a wait where they are); `None` leaves the
    /// move's way as it is
    fn out_of_landing(
        &self,
        look: &Look,
        st: &State,
        step: i32,
        dir: Option<[f32; 2]>,
    ) -> Option<Option<[f32; 2]>> {
        let q = st.q;
        let now = st.t as f32;
        let speed = if self.run_owner(look, st, q) == Owner::Ours {
            SWIM
        } else {
            WALK
        };
        // What lands: missiles, and a Maws come up and holding still for its strike there, met as
        // one
        let landings = || {
            st.missiles[..st.missiles_n]
                .iter()
                .filter_map(|m| m.place.map(|at| (at, m.lands_at, false)))
                .chain(
                    look.fc
                        .zones
                        .iter()
                        .filter(|z| z.hard && z.name == "missile")
                        .map(|z| (z.centre, z.frames, false)),
                )
                .chain(st.comers.iter().filter_map(move |c| {
                    (c.kind == KIND_MAWS)
                        .then_some(c.biting)
                        .flatten()
                        .map(|left| (c.pos, now + left, true))
                }))
                .filter(move |(_, lands, _)| *lands > now)
        };
        let out_of = |maws: bool| if maws { MAWS_OUT } else { MISSILE_OUT };
        // Due on a place: it lands before a swim from there would be out of its reach, a step's frames to spare
        let due = |at: [f32; 3], lands: f32, maws: bool, from: [f32; 3], spare: f32| {
            let off = flat(at, from);
            let out = out_of(maws);
            off < out && lands - now <= (out - off) / speed + spare
        };
        // The way of the eight that takes the least of every landing due, kept on ground the stick
        // goes on: out of one alone into the next, the feet went back and forth between two, and
        // into the sea's edge, for the whole stage
        let due_soon: Vec<([f32; 3], f32, bool)> = landings()
            .filter(|(at, lands, maws)| due(*at, *lands, *maws, q, 2.0 * step as f32))
            .collect();
        if due_soon
            .iter()
            .any(|(at, lands, maws)| due(*at, *lands, *maws, q, step as f32))
        {
            let soonest = due_soon.iter().map(|z| z.1).fold(f32::MAX, f32::min);
            let takes = |d: [f32; 2]| -> f32 {
                let ring = look.ring.map_or(0.0, |ring| {
                    let go = speed * (soonest - now).max(0.0);
                    let end = [q[0] + d[0] * go, q[1], q[2] + d[1] * go];
                    RING_OUT
                        * (crate::tactics::into_ring(end, ring).1
                            - crate::tactics::into_ring(q, ring).1)
                            .max(0.0)
                });
                ring + due_soon
                    .iter()
                    .map(|(at, lands, maws)| {
                        let go = speed * (lands - now).max(0.0);
                        let off = flat(*at, [q[0] + d[0] * go, q[1], q[2] + d[1] * go]);
                        if *maws {
                            if off < MAWS_SWALLOW { MAWS_BITE } else { 0.0 }
                        } else {
                            missile_takes(blast_gap(off, at[1] + MISSILE_BLAST_UP - q[1]))
                        }
                    })
                    .sum::<f32>()
            };
            let len = speed * step as f32;
            let out = (0..WAYS)
                .map(|k| {
                    let a = k as f32 * core::f32::consts::TAU / WAYS as f32;
                    [a.cos(), a.sin()]
                })
                .filter(|d| {
                    self.step_free(q, *d, len, false)
                        && self
                            .nav
                            .as_ref()
                            .is_none_or(|n| n.dry_ahead(q, *d, WAY_DRY))
                })
                .min_by(|a, b| takes(*a).total_cmp(&takes(*b)));
            return Some(out);
        }
        let d = dir?;
        let len = speed * step as f32;
        let next = [q[0] + d[0] * len, q[1], q[2] + d[1] * len];
        landings()
            .any(|(at, lands, maws)| due(at, lands, maws, next, 2.0 * step as f32))
            .then_some(None)
    }

    /// Away from what comes and what is due to land, along what it was going with nothing to say which
    fn away_from_near(&self, look: &Look, st: &State) -> [f32; 2] {
        let q = st.q;
        let mut v = [0.0f32, 0.0];
        // A Maws is no chase to run from: it follows under the ground wherever the feet go, and it
        // is met by stepping off where it comes up ([`Brain::out_of_landing`]), at home for its
        // kill to bank at once
        for c in st.comers.iter().filter(|c| c.kind != KIND_MAWS) {
            let d = flat(c.pos, q).max(0.5);
            if d < NOTHING_NEAR && (c.pos[1] - q[1]).abs() <= BITE_HIGH * 2.0 {
                let to = toward(c.pos, q);
                v[0] += to[0] / (d * d);
                v[1] += to[1] / (d * d);
            }
        }
        for (i, z) in look.fc.zones.iter().enumerate() {
            if !z.hard || !z.holds(q, 1.0) || !look.zone_live(st, i) {
                continue;
            }
            let d = flat(z.centre, q);
            if d > 0.1 {
                let to = toward(z.centre, q);
                v[0] += to[0] / d;
                v[1] += to[1] / d;
            } else {
                let on = st
                    .last_way
                    .unwrap_or_else(|| look.w.view.map_or([1.0, 0.0], |view| view.forward_flat()));
                v[0] += on[0];
                v[1] += on[1];
            }
        }
        // And the mind's own missiles, fixed where the feet were and still to land
        for m in &st.missiles[..st.missiles_n] {
            let Some(at) = m.place else { continue };
            let d = flat(at, q);
            if d >= MISSILE_OUT || m.lands_at <= st.t as f32 {
                continue;
            }
            let on = if d > 0.1 {
                toward(at, q)
            } else {
                st.last_way
                    .unwrap_or_else(|| look.w.view.map_or([1.0, 0.0], |view| view.forward_flat()))
            };
            v[0] += on[0] / d.max(1.0);
            v[1] += on[1] / d.max(1.0);
        }
        let v = if v[0].hyp(v[1]) > 1e-4 {
            unit2(v)
        } else {
            st.last_way.unwrap_or([0.0, 0.0])
        };
        // Round a Flyfish's live launcher at its throw range, not away from it: at the ring's edge what goes out of it is let go
        match look.ring {
            Some((c, near, far)) => {
                let r = flat(q, c);
                let out = if r > 1e-3 { toward(c, q) } else { [0.0, 0.0] };
                let radial = v[0] * out[0] + v[1] * out[1];
                if (r >= far - 0.5 && radial > 0.0) || (r <= near + 0.5 && radial < 0.0) {
                    let t = [v[0] - out[0] * radial, v[1] - out[1] * radial];
                    if t[0].hyp(t[1]) > 1e-3 {
                        unit2(t)
                    } else {
                        [-out[1], out[0]]
                    }
                } else {
                    v
                }
            }
            None => v,
        }
    }

    fn ground_under(&self, q: [f32; 3]) -> Option<f32> {
        self.support_below(q, false, q[1] + crate::nav::STEP)
    }

    fn ground_for(&self, q: [f32; 3], squid: bool) -> Option<f32> {
        self.support_below(q, squid, q[1] + crate::nav::STEP)
    }

    /// Standing feet may step up. A landing may only cross a surface
    /// from above, including a Fish Stick top or a grate that holds a kid.
    fn support_below(&self, q: [f32; 3], squid: bool, ceiling: f32) -> Option<f32> {
        let grid = &self.nav.as_ref()?.grid;
        let hold = flight::TOP_HOLD;
        let lid = crate::lidtop::under(q, ceiling);
        let stage = self
            .pillars
            .iter()
            .chain(&self.pillars_coming)
            .find(|a| a[1] + PILLAR_TOP <= ceiling && flat(**a, q) < hold)
            .map(|a| a[1] + PILLAR_TOP)
            .or_else(|| {
                let (i, j) = grid.cell_of(q[0], q[2])?;
                grid.support(i, j, ceiling, squid)
            });
        lid.into_iter().chain(stage).max_by(f32::total_cmp)
    }

    /// A step's frames of the feet in the air by the game's channels ([`flight::Air`]): the stick
    /// the move's way, a squid where the step swims and fires nothing, else a kid, its shot's
    /// action on while it fires; a kid firing faces its aim, else the body faces its way; flat as
    /// far as a wall at the feet's height lets them ([`Brain::air_free`]: not the sea under them,
    /// which the look's step refused), and down onto what is under them for their form
    /// ([`Brain::ground_for`]), or into the sea
    fn air_frames(&self, st: &mut State, dir: Option<[f32; 2]>, swim: bool, firing: bool, dt: f32) {
        let Some(nav) = self.nav.as_ref() else {
            return;
        };
        let squid = swim && !firing;
        let aim = unit2(st.aim);
        for _ in 0..dt.round().max(1.0) as i32 {
            let Some(air) = st.air.as_mut() else {
                break;
            };
            let knock = st.knock.filter(|_| st.knock_pace > 0.0).map(|(way, _)| {
                (
                    [way[0] * st.knock_pace, way[1] * st.knock_pace],
                    st.knock_ctl,
                )
            });
            let b = given().map_or(st.t < st.b_until, |x| x.b);
            let moving = air.flat[0].hyp(air.flat[1]);
            {
                let face = if st.face != [0.0; 2] {
                    st.face
                } else if moving > 1e-4 {
                    [air.flat[0] / moving, air.flat[1] / moving]
                } else {
                    dir.unwrap_or(aim)
                };
                st.face = match dir {
                    _ if firing => aim,
                    Some(d) => flight::turned(face, d),
                    None => face,
                };
            }
            let facing = st.face;
            let mut d = air.step(dir, squid, b, facing, knock);
            if let Some((k, _)) = knock {
                (d[0], d[2]) = (d[0] + k[0], d[2] + k[1]);
                st.knock_pace *= EEL_KNOCK_DECAY;
                st.knock_ctl *= EEL_KNOCK_DECAY;
                if st.knock_pace < EEL_KNOCK_LEAST {
                    st.knock = None;
                    st.knock_pace = 0.0;
                }
            }
            let along = d[0].hyp(d[2]);
            if along > 1e-6 && self.air_free(st.q, [d[0] / along, d[2] / along], along) {
                st.q[0] += d[0];
                st.q[2] += d[2];
                st.last_way = Some([d[0] / along, d[2] / along]);
            } else {
                air.flat = [0.0, 0.0];
            }
            let before_y = st.q[1];
            st.q[1] += d[1];
            st.squid = squid;
            st.speed = along;
            st.fall = -d[1];
            let mut lands = self
                .support_below(st.q, squid, before_y)
                .filter(|g| d[1] <= 0.0 && st.q[1] <= *g);
            // The body is a sphere of 0.6 that rests on a step's rim before the grid's cell of its top begins: with the inputs given it
            // comes down onto a top that close along the stick's way
            if lands.is_none()
                && d[1] <= 0.0
                && given().is_some()
                && let Some(way) = dir
            {
                for r in [0.12, 0.24, 0.36] {
                    let p = [st.q[0] + way[0] * r, before_y, st.q[2] + way[1] * r];
                    if let Some(g) = self
                        .support_below(p, squid, before_y)
                        .filter(|g| st.q[1] <= *g)
                    {
                        (st.q[0], st.q[2]) = (p[0], p[2]);
                        lands = Some(g);
                        break;
                    }
                }
            }
            if let Some(g) = lands {
                st.q[1] = g;
                st.vel_was = air.flat;
                st.vel_off = [0.0, 0.0];
                st.air = None;
                st.in_air = false;
                st.row_flight = false;
                st.face = [0.0; 2];
                st.fall = 0.0;
                break;
            }
            if st.q[1] < nav.water {
                st.air = None;
                st.in_air = false;
                break;
            }
        }
        st.air_moved = true;
    }

    /// Feet on the ground as a step began go down with it, a frame of the step at a time, as far as it is no more than [`FOLLOW_DOWN`] and the
    /// frame's way under them
    fn follow_down(&self, st: &mut State, from: [f32; 3], dt: f32) {
        let frames = dt.max(1.0).round();
        let per = [(st.q[0] - from[0]) / frames, (st.q[2] - from[2]) / frames];
        let reach = FOLLOW_DOWN + per[0].hyp(per[1]);
        let mut y = st.q[1];
        for k in 1..=frames as i32 {
            let at = [from[0] + per[0] * k as f32, y, from[2] + per[1] * k as f32];
            match self.ground_under(at) {
                Some(g) if g <= y && y - g <= reach => y = g,
                Some(g) if g > y => {}
                _ => break,
            }
        }
        st.q[1] = y;
    }

    /// The feet come down, and the sea is the end of them
    fn fall_and_water(&self, st: &mut State, dt: f32) {
        let Some(nav) = self.nav.as_ref() else { return };
        let q = st.q;
        let under = if st.in_air {
            self.support_below(q, st.squid, q[1])
        } else {
            self.ground_for(q, st.squid)
        };
        // Jump the air moved the feet up and down this step ([`Brain::air_frames`]), and feet off
        // an edge go on in the air by the game's channels from the next ([`flight::Air::off`]);
        // else the look's own fall, the air let go (a knock, a path's jump)
        let air_moved = core::mem::take(&mut st.air_moved);
        // Knocked past an edge in this step the feet are in the air from the next ([`Brain::knock_frames`])
        if !air_moved && st.in_air && st.air.is_some() {
            return;
        }
        if !air_moved && !st.in_air && under.is_some_and(|g| q[1] > g + IN_THE_AIR) {
            let way = st.last_way.unwrap_or([0.0, 0.0]);
            st.air = Some(flight::Air::off([way[0] * st.speed, way[1] * st.speed]));
            st.in_air = true;
        } else if !air_moved {
            st.air = None;
            match under {
                Some(ground) if q[1] > ground + IN_THE_AIR => {
                    st.fall = if st.in_air {
                        st.fall + FALL_G * dt
                    } else {
                        FALL_FROM
                    };
                    st.q[1] = (q[1] - st.fall * dt).max(ground);
                    st.in_air = st.q[1] > ground + IN_THE_AIR;
                }
                Some(ground) => {
                    st.q[1] = ground;
                    st.in_air = false;
                }
                None if st.in_air => {
                    st.fall += FALL_G * dt;
                    st.q[1] -= st.fall * dt;
                    if st.q[1] < nav.water {
                        st.in_air = false;
                    }
                }
                None => {}
            }
        }
        // Water the sea takes the feet at its surface, in the air too ([`under_the_sea`])
        let under_water = under_the_sea(st.q[1], under, nav.water);
        if (!st.in_air || under_water) && under.is_none_or(|g| g < nav.water + IN_THE_AIR) {
            st.lost += st.hp;
            st.water = true;
            st.hp = 0.0;
        }
    }

    /// Eggs come to the feet, and a move for them takes one home: each at the frame of the step the
    /// feet got there, from `from` as the step began, so a wait on the way costs its frames
    fn eggs_in_the_mind(&self, look: &Look, st: &mut State, mv: &Move, step: i32, from: [f32; 3]) {
        let q = st.q;
        let began = (st.t - step) as f32;
        let frame_at = |s: f32| began + s * step as f32;
        // How far into the step the feet held an egg: from its start when they held one before it
        let mut held_from = 0.0;
        if !st.holding && !st.in_air {
            let got = look
                .eggs
                .iter()
                .chain(st.drops.iter())
                .enumerate()
                .filter(|(k, _)| st.taken & (1 << k) == 0)
                .filter_map(|(k, e)| {
                    let s = crate::geom::first_within(from, q, *e, PICKUP, 0.0)?;
                    let y = from[1] + (q[1] - from[1]) * s;
                    ((e[1] - y).abs() <= PICKUP_HIGH).then_some((k, s))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((k, s)) = got {
                let e = look
                    .eggs
                    .iter()
                    .chain(st.drops.iter())
                    .copied()
                    .nth(k)
                    .unwrap_or(q);
                st.taken |= 1 << k;
                st.holding = true;
                st.egg_ready = frame_at(s).ceil() as i32 + PICKUP_FLIGHT;
                held_from = s;
                if st.plan_fetched.is_none()
                    && look
                        .plan
                        .as_ref()
                        .is_some_and(|p| p.kills().is_none() && flat(e, p.place) <= p.near)
                {
                    st.plan_fetched = Some(frame_at(s).round() as i32);
                }
            }
        }
        if !matches!(mv.way, Way::Eggs) || !st.holding || st.t < st.egg_ready {
            return;
        }
        // A long step can enter and leave the basket before credit arrives.
        if st.egg_ready > st.t - step {
            held_from = held_from.max((st.egg_ready as f32 - began) / step as f32);
        }
        let Some(b) = look.w.basket else { return };
        let off = flat(q, b);
        let can = off <= THROW_TILL && st.ink >= THROW_INK;
        if st.throwing > 0 {
            st.throwing -= step;
            if st.throwing <= 0 {
                let at = (st.t + st.throwing) as f32;
                st.bank(at);
                st.ink -= THROW_INK;
                throw_blast(look, st);
            }
        } else if st.in_air {
            // Nothing is banked or thrown from the air
        } else if crate::brain::bank_level(q[1], b)
            // Nor from a wall: a way over a place goes up it in a line, and the face of the block
            // behind the basket is 5.15 off it
            && self.on_bank_ground(q)
            && let Some(s) =
                crate::geom::first_within(from, q, b, crate::brain::bank_reach(q[1], b), held_from)
        {
            let entry = frame_at(s);
            let press = deposit_press(look.w.f, entry);
            if press <= st.t {
                let at = (press as f32 - began) / step as f32;
                let feet = core::array::from_fn(|i| from[i] + (q[i] - from[i]) * at);
                if crate::brain::bank_level(feet[1], b)
                    && flat(feet, b) < crate::brain::bank_reach(feet[1], b)
                {
                    st.bank(press as f32);
                }
            }
        } else if (look.column.is_some()
            || self.top_under(q).is_some()
            || (off >= THROW_FROM
                && self.throws_if(can, q, b, flat(from, q) >= THROW_GOING * step as f32)))
            && can
        {
            // The throw began where the feet came within its reach, and the rest of the step was its aim
            let s = crate::geom::first_within(from, q, b, THROW_TILL, held_from).unwrap_or(1.0);
            let aimed = ((1.0 - s) * step as f32).floor() as i32;
            st.throwing = THROW_FRAMES - aimed;
            if st.throwing <= 0 {
                let at = (st.t + st.throwing) as f32;
                st.bank(at);
                st.ink -= THROW_INK;
                throw_blast(look, st);
            }
        }
    }

    fn on_bank_ground(&self, q: [f32; 3]) -> bool {
        self.nav.as_ref().is_none_or(|n| {
            n.grid
                .ground(q[0], q[1] + BANK_ON_GROUND, q[2])
                .is_some_and(|g| q[1] - g <= BANK_ON_GROUND)
        })
    }

    /// At the observation use actual possession. Later the forecast can bank
    /// a newly acquired egg only after its pickup flight has finished.
    fn pass_bank_in_mind(&self, look: &Look, st: &State) -> bool {
        if !st.holding || st.t < st.egg_ready || st.throwing > 0 || st.in_air || st.over.is_some() {
            return false;
        }
        if st.t == 0 {
            return self.pass_bank_now(look.w);
        }
        let q = st.q;
        let f = look.w.f + st.t.max(0) as u64;
        let can_press = if st.taken != 0 || look.w.taking_since.is_some() {
            crate::brain::pass_bank_window(look.w, q, f)
        } else {
            st.taken == 0 && crate::brain::pass_bank_at(look.w, q, f)
        };
        can_press && self.top_under(q).is_none() && self.on_bank_ground(q)
    }

    /// The Fish Stick whose top a place is on, if any: it is no part of the map, so what lies up
    /// there is had only from up there, by its climb
    pub(crate) fn top_under(&self, q: [f32; 3]) -> Option<[f32; 3]> {
        self.pillars
            .iter()
            .chain(&self.pillars_coming)
            .copied()
            .find(|a| flat(*a, q) < COLUMN_ON_TOP && q[1] >= a[1] + PILLAR_TOP - COLUMN_UNDER)
    }

    /// The Fish Stick whose side or top a place is up: within the reach of its side's foot and over
    /// its foot (as [`Brain::top_under`], its own or one on its way)
    pub(crate) fn post_up(&self, q: [f32; 3]) -> Option<[f32; 3]> {
        self.pillars
            .iter()
            .chain(&self.pillars_coming)
            .copied()
            .find(|a| flat(*a, q) < COLUMN_ON_TOP && q[1] >= a[1] + 1.0)
    }

    /// The Fish Stick at whose foot a lesser at a place leaps: within reach of its side's foot
    fn post_by(&self, p: [f32; 3]) -> Option<[f32; 3]> {
        self.pillars
            .iter()
            .chain(&self.pillars_coming)
            .copied()
            .find(|a| flat(*a, p) <= LEAP_FROM + 1.0)
    }

    /// Whether what stands under feet at a place on a Fish Stick's top comes up within `margin` frames by its clock ([`RISE_WAIT`]), or
    /// is coming up: the end of a part held up there till then ([`crate::sequences::End::rise`])
    fn rise_due_at(&self, comers: &[Comer], q: [f32; 3], margin: f32) -> bool {
        // By each lesser's jump: the first it can hurt the feet up there within the margin
        self.top_under(q).is_some_and(|axis| {
            comers.iter().any(|c| {
                flat(c.pos, q) <= RISE_NEAR && leap_hits_in(c, q, axis).is_some_and(|t| t <= margin)
            })
        })
    }

    /// Whether a throw goes from a place to a boss where the rest lets it (`can`)
    fn throws_if(&self, can: bool, q: [f32; 3], b: [f32; 3], swims: bool) -> bool {
        let half = |v: f32| (v * 2.0).round() as i16;
        let key = core::iter::once(b)
            .chain(self.pillars.iter().copied())
            .flat_map(|a| a.map(half));
        let mut kept = self.throws.borrow_mut();
        if !kept.0.iter().copied().eq(key.clone()) {
            kept.0.clear();
            kept.0.extend(key);
            kept.1.clear();
        }
        let [q, b] = *kept.1.entry(q.map(half)).or_insert([q, b]);
        if !can {
            return false;
        }
        let mut worked = self.throws_worked.borrow_mut();
        if worked.0 != self.pillars {
            worked.0.clone_from(&self.pillars);
            worked.1.clear();
        }
        let [standing, going] = worked
            .1
            .entry([q, b].map(|p| p.map(f32::to_bits)))
            .or_default();
        let gets = |going: gun::Going| {
            gun::egg_solve_going(flat(q, b), b[1] - q[1], &self.egg_clear(q, b), going).is_some()
        };
        *standing.get_or_insert_with(|| gets(gun::Going::default()))
            || (swims
                && *going.get_or_insert_with(|| {
                    gets(gun::Going::on(SWIM)) || gets(gun::Going::jump(SWIM))
                }))
    }

    /// Whether an egg is one feet at a place can go for on their own level: not one up on a Fish Stick's top they are not on
    pub(crate) fn egg_for(&self, e: [f32; 3], q: [f32; 3]) -> bool {
        self.top_under(e)
            .is_none_or(|axis| self.top_under(q) == Some(axis))
    }

    /// Whether a throw of the egg held begins at this step of the look, as
    /// [`Brain::eggs_in_the_mind`] has it: the gun waits for it, as the drive's does for a throw
    /// being aimed
    fn throw_due(&self, look: &Look, st: &State, mv: &Move) -> bool {
        let Some(b) = look.w.basket else {
            return false;
        };
        let off = flat(st.q, b);
        let can = off <= THROW_TILL && st.ink >= THROW_INK;
        matches!(mv.way, Way::Eggs)
            && st.holding
            && st.t >= st.egg_ready
            && st.throwing <= 0
            && !st.in_air
            && (look.column.is_some()
                || self.top_under(st.q).is_some()
                || (off >= THROW_FROM && self.throws_if(can, st.q, b, mv.swim)))
            && can
    }

    /// Whether shots from a place tell on a boss at a frame of the look: an Eel's driver where its
    /// tail has got to along its body by then, at its own height, with its body not in the way and
    /// the gun's straight arc over the stage to it
    fn boss_tells(
        &self,
        look: &Look,
        b: &BossShots,
        q: [f32; 3],
        t: f32,
        body: Option<&[[f32; 3]]>,
    ) -> bool {
        match look.fc.eel.as_ref() {
            Some(eel)
                if look
                    .w
                    .foes
                    .iter()
                    .any(|s| s.key() == b.key && s.raw.kind == crate::world::KIND_EEL) =>
            {
                // By the reach and the line the tactic's shot is fired by
                // (`tactics::EEL_DRIVER_WIDE`, `Brain::shot_line`), its tail where the tactic has
                // it: on along its head's way where that is the stand's, the driver itself on its
                // own way behind the tail's last point ([`crate::danger::EelNow::under_driver`])
                let tail = b
                    .driver_on(eel, body)
                    .unwrap_or_else(|| eel.under_driver(t, b.tail_toward));
                let driver = eel.driver_over(tail);
                self.driver_clear(q, driver, || {
                    body.map_or_else(
                        || danger::body_blocks(&eel.body_in(t), q, tail),
                        |points| danger::body_blocks(points, q, tail),
                    )
                })
            }
            _ if b.key == SPAWNED_EEL => {
                // The run already moved the point with this driver's trail.
                let mut tail = b.at;
                tail[1] -= EEL_DRIVER_UP_AT_FIRST;
                self.driver_clear(q, b.at, || {
                    body.is_some_and(|p| danger::body_blocks(p, q, tail))
                })
            }
            // And over a clear arc, as the gun takes its shots (`brain::can_fire_at`): a stopped
            // Scrapper's front from under its level's lip told in the mind while the game's shots
            // met the stage. a Steel Eel's head and bodies where the run has them stand in that
            // line too ([`eel_in_line`]): a Stinger behind the head takes none of its shots
            _ => {
                let at = b
                    .fish
                    .and_then(|f| crate::fishlaw::spot(f.axis, q))
                    .unwrap_or(b.at);
                let eel_between = || {
                    let solids = match (body, look.fc.eel.as_ref()) {
                        (Some(points), _) if points.len() >= 2 => crate::shot::eel_solids(points),
                        (None, Some(eel)) => crate::shot::eel_solids(&eel.body_in(t)),
                        _ => Vec::new(),
                    };
                    eel_in_line(&solids, q, at, b.radius)
                };
                b.tells_from(q)
                    && (b.bomb_from.is_some() || self.shot_line(q, at, b.radius, b.rim.as_ref()))
                    && (b.bomb_from.is_some() || !eel_between())
            }
        }
    }

    /// Frames an Eel's head has yet to go by its own ground to feet at a place, at a frame of the look: from where it was when its ground was
    /// read, and once it has come to the foot of the plan's step stand, its way round from there, whichever is later; none past what is known
    fn eel_ground_left(&self, look: &Look, c: &mut Comer, q: [f32; 3], t: f32) -> f32 {
        let Some(nav) = self.nav.as_ref() else {
            return 0.0;
        };
        let Some((ix, iz)) = nav.grid.cell_of(q[0], q[2]) else {
            return 0.0;
        };
        let i = iz * nav.grid.nx + ix;
        let mut left = 0.0f32;
        if let Some((times, made_f)) = self.eel_ground.as_ref() {
            let gone = look.w.f.saturating_sub(*made_f) as f32;
            if let Some(g) = times.get(i).filter(|g| g.is_finite()) {
                left = left.max(g - self.eel_ground_eights(nav, i) - gone - t);
            }
        }
        if let Some(climb) = self.eel_climb.as_ref() {
            // At the foot is on the foot's level: a head already up the step is on the feet's own
            // ground, and its way round from the foot is none of its way
            let below =
                (c.pos[1] - climb.foot[1]).abs() < (climb.top[1] - climb.foot[1]).abs() / 2.0;
            Self::eel_to_foot(climb, c, t);
            // Its way round from when the climb began, once it has: a look made with the feet already up had its whole way round from the
            // look's start
            if below && let Some(round) = climb.round_left(i, look.w.f, t, c.at_foot) {
                left = left.max(round);
            }
        }
        left
    }

    /// When in the look an Eel's head came to the foot of the plan's step stand, on the foot's
    /// level, from which its way round goes ([`Comer::at_foot`]): for the head held by its ground
    /// and the head on the mesh alike, so that what the place a look ends at is worth counts its
    /// way round from there on both
    fn eel_to_foot(climb: &crate::brain::EelClimb, c: &mut Comer, t: f32) {
        let below = (c.pos[1] - climb.foot[1]).abs() < (climb.top[1] - climb.foot[1]).abs() / 2.0;
        if c.at_foot.is_none() && below && flat(c.pos, climb.foot) <= crate::tactics::EEL_CLIMB_AT {
            c.at_foot = Some(t);
        }
    }

    /// An Eel's head's height where it moves to on its way: the ground under it, not its way's
    /// height. The game moves its actor along its forward toward the way's point in XZ, the point's
    /// height unused, and the character controller keeps it on the ground it goes over
    fn eel_ground_y(t: &crate::navtable::NavTable, x: f32, z: f32, y: f32) -> f32 {
        t.face_at([x, y, z]).map_or(y, |(_, q)| q[1])
    }

    /// Frames the grid's eight ways add to the straight way from where an Eel's head was when its
    /// ground was spread to a cell: none where it was not
    fn eel_ground_eights(&self, nav: &crate::nav::Nav, cell: usize) -> f32 {
        let Some(from) = self.eel_ground_from else {
            return 0.0;
        };
        let nx = nav.grid.nx;
        let dx = ((cell % nx) as f32 - (from % nx) as f32).abs();
        let dz = ((cell / nx) as f32 - (from / nx) as f32).abs();
        let eight = dx.max(dz) - dx.min(dz) + 1.414 * dx.min(dz);
        (eight - dx.hyp(dz)) * nav.grid.cell / EEL_SPEED
    }

    /// The lessers' destination a step on, the chasers' point's point as the feet stand at the
    /// step's end by its branches with the airborne hold
    /// ([`crate::navtable::NavTable::chase_point_held`]) and the face it is on; none where it has no
    /// point or marks the feet (on a Fish Stick's top, or off it through the air), the lessers then
    /// straight for the feet.
    fn les_goal(&self, look: &Look, st: &mut State, q: [f32; 3]) -> Option<(u32, [f32; 3])> {
        let t = crate::navtable::loaded(look.w.stage)?;
        let air = st.in_air;
        // On a face they still go for its foot: with the nearest ground in its place what came
        // after the feet turned round for the way up as a climb began
        let wall = st.wall_hold.is_some() || st.on_face.is_some();
        let on_top = !air && self.top_under(q).is_some();
        let on = crate::navtable::Support {
            air,
            wall,
            out: st.on_face.unwrap_or_default(),
            dynamic: crate::navtable::Support::on_body(st.les_body, air, wall, on_top),
        };
        st.les_body = on.dynamic;
        let (reg, marked) = t.chase_point_held(st.les_reg, q, on);
        st.les_reg = reg.or(st.les_reg);
        st.les_marked = marked;
        if marked {
            return None;
        }
        let r = st.les_reg?;
        t.face_at(r).map(|(f, _)| (f, r))
    }

    fn comers_come(&self, look: &Look, st: &mut State, dt: f32) {
        kept_out(st);
        // What the run's wave lets out over the step's frames ([`crate::spawner`]), the Snatchers for the eggs lying as the step begins
        if let Some(mut sp) = st.spawner.take() {
            let mut bosses = Vec::new();
            sp.eggs_free = eggs_free_of_snatchers(look, st);
            let frames = (dt.round() as i32).max(1);
            for t in st.t - frames + 1..=st.t {
                for c in sp.frame() {
                    if crate::world::is_lesser(c.kind) {
                        let record = look.first_lesser.saturating_add(st.spawned);
                        st.spawned = st.spawned.saturating_add(1);
                        st.comers
                            .push(fresh_lesser(c.kind, record, c.place.0, st.q));
                        st.spawn_log.push((t, c.kind, c.place.0));
                    } else {
                        bosses.push((t, c));
                    }
                }
            }
            st.spawner = Some(sp);
            for (t, c) in bosses {
                boss_comes(self, look, st, t, c);
            }
        }
        let q = st.q;
        // The feet at each frame of the step, evenly from where they were at the last
        let was = q;
        let step_frames = (dt.round() as i32).max(1);
        let feet_at = |k: i32| -> [f32; 3] {
            let s = (k + 1) as f32 / step_frames as f32;
            core::array::from_fn(|i| was[i] + (q[i] - was[i]) * s)
        };
        let lesser_was = st.feet_last;
        let bite_form = st.bite_form;
        let own = own_lesser_way(look.w.stage);
        let by_body = own && look.column.is_none();
        for _ in 0..step_frames {
            st.bite_form.step(st.squid);
        }
        let lesser_feet_at = |k: i32| -> [f32; 3] {
            // What touches the feet does so where it was a frame before.
            let k = k - 1;
            if k < 0 {
                return lesser_was;
            }
            let s = (k + 1) as f32 / step_frames as f32;
            core::array::from_fn(|i| lesser_was[i] + (q[i] - lesser_was[i]) * s)
        };
        let lesser_travel = (0..step_frames)
            .map(|k| flat(lesser_feet_at(k), q))
            .fold(0.0, f32::max);
        st.feet_last = q;
        // The feet's face, once for everything that asks for it in this step; the chasers' point's point
        // as the feet stand at the step's end and its face, none where it has none or marks the
        // feet ([`les_goal`])
        let goal = self.les_goal(look, st, q);
        // A bite on a Fish Stick's top is mostly a knock off it, down into what stands under it;
        // and what stands under it comes up by its clock
        let on_a_column = self.top_under(q).is_some();
        let knock = if on_a_column {
            look.dead * KNOCKED_OFF_DIES
        } else {
            0.0
        };
        let lip_axis = self.post_up(q);
        let (mut hp, mut lost, mut cost, mut bites) = (st.hp, st.lost, st.cost, st.bites);
        let mut knocks = st.knocks;
        let mut spared = st.spared;
        let mut bitten_spared = st.bitten_spared;
        let mut lost_modelled = st.lost_modelled;
        let unknown_at = st.unknown_at;
        let mut sure = st.sure;
        let share_of = |death: f32| (death / look.dead.max(1.0)).clamp(0.0, 1.0);
        let mut knocked = None;
        let st_wall_hold = st.wall_hold;
        let weight = later(st.t);
        let at = st.t;
        let high = crate::schedule::high_hazard(look.w);
        // Or the gun, in its time up, where what it has left is that little
        let mut maws_up = None;
        // The chasers' point and mark as the feet stand at this step's end, by the game's
        // branches: the Eel's goal, and with the mark no target for it
        let law_now = crate::navtable::loaded(look.w.stage)
            .filter(|_| {
                st.dying_motion.is_some()
                    || st.comers.iter().any(|c| c.kind == crate::world::KIND_EEL)
            })
            .map(|t| {
                let on = feet_support(self, st, q);
                let (reg, marked) = t.chase_point_law(st.eel_reg, q, on);
                (reg, marked, on.dynamic)
            });
        let foresight = &mut st.foresight;
        let mut eel_sent = st.eel_sent;
        let mut eel_knock: Option<[f32; 2]> = None;
        let mut lesser_knock: Option<([f32; 2], f32)> = None;
        for c in st.comers.iter_mut() {
            if st.paint_run.is_some() {
                c.track_from = if c.kind == crate::world::KIND_EEL {
                    eel_actor(c)
                } else {
                    c.pos
                };
                if c.rising || c.rest > 0.0 {
                    c.track_from = [f32::NAN; 3];
                }
            }
            // Its jump by its clock: on the top's rim on its own side LEAP_FLIGHT frames after it
            // left, on the feet's level, where its own bite goes on
            if c.rising
                && let Some(axis) = lip_axis.or_else(|| self.post_by(c.pos))
            {
                c.leap += dt;
                if c.leap >= LEAP_FLIGHT {
                    let u = toward(axis, c.pos);
                    c.pos = [
                        axis[0] + u[0] * LEAP_RIM,
                        axis[1] + PILLAR_TOP,
                        axis[2] + u[1] * LEAP_RIM,
                    ];
                    c.rising = false;
                    c.leap = 0.0;
                }
                continue;
            }
            if c.rising {
                c.pos[1] += LEAP_SPEED * dt;
                if q[1] - c.pos[1] <= LEAP_REACH {
                    c.pos[1] = q[1];
                    c.rising = false;
                    c.rest = LEAP_LANDS;
                }
                continue;
            }
            if lives::chases(c.kind) {
                c.rest = 0.0;
                if !self.chase(look, c, q, at, step_frames) {
                    continue;
                }
                // The bite lands now, by what follows
                c.biting = Some(0.0);
            }
            if c.rest > 0.0 {
                c.rest -= dt;
                continue;
            }
            // A lesser by the game's own bite, frame by frame: its attack begun, its window, its
            // pace. One killed with its attack under way has its frame's update alone: its attack a
            // frame on, its bite if its window opens then
            if c.exact {
                if c.dying {
                } else if let Some(axis) = lip_axis {
                    if charge_step(c, q, axis, dt) {
                        continue;
                    }
                } else {
                    c.charge = (c.charge - dt).max(0.0);
                }
                if !self.lesser_frames(
                    look,
                    c,
                    q,
                    (&lesser_feet_at, lesser_travel, bite_form, st.squid),
                    goal,
                    if c.dying { 1.0 } else { dt },
                    knock > 0.0,
                    at as f32,
                ) {
                    continue;
                }
                // The bite lands now, whole, by what follows
                c.biting = Some(0.0);
                c.lunge = 0.0;
            }
            // An Eel's head walking the navmesh's search to the feet at its pace, the search
            // without the lessers' tables: its own ground's hold and the straight chase below give
            // way to it. With the feet marked by the chasers' point the Eel has no target: on in
            // its Wait till they are not, its box touching as it goes; its way and corridor gone,
            // so that it asks again on its clock once it has a target
            if c.kind == crate::world::KIND_EEL
                && c.biting.is_none()
                && law_now.is_some_and(|l| l.1)
                && let Some(t) = crate::navtable::loaded(look.w.stage)
            {
                eel_waits(t, c, (dt.round() as i32).max(1));
                if eel_touches(c, q, &mut eel_sent, at) {
                    c.biting = Some(0.0);
                }
                c.way = None;
                c.corridor = None;
                continue;
            }
            let mut mesh = false;
            // Whether its box was looked at frame by frame in this step, and began to touch the feet in it
            let (touched, mut began) = (false, false);
            // An Eel by its contact boxes: its head comes on until its box is on the feet, which it hurts as it begins to touch them
            let boxed = c.kind == crate::world::KIND_EEL;
            if c.kind == crate::world::KIND_EEL
                && c.biting.is_none()
                && let Some(t) = crate::navtable::loaded(look.w.stage)
            {
                mesh = true;
                // From its actor, as the game's request is; a search that finds no face for the
                // feet leaves the way it had (no search input without both endpoints' faces)
                let find = |c: &mut Comer, q: [f32; 3]| {
                    let to = if let Some((reg, _, _)) = law_now {
                        reg.unwrap_or(q)
                    } else {
                        t.chase_point(st.eel_reg, q).unwrap_or(q)
                    };
                    let found = t.way(eel_actor(c), q, look.w.tide, EEL_GAME_RULES);
                    if found.is_some() {
                        c.way = found.map(|w| (w.points, q));
                        c.corridor = eel_corridor_to(t, eel_actor(c), to, look.w.tide);
                    }
                    c.way_t = at as f32;
                };
                // The frames of this step, and the game's clock at the first
                let frames = (dt.round() as i32).max(1);
                let tick0 = look.w.f as i32 + at - frames + 1;
                let asks = |k: i32| (tick0 + k).rem_euclid(EEL_ASKS_EVERY) == 0;

                let stop = if boxed { EEL_BOX_STOPS } else { c.reach };
                if c.way.is_none()
                    && let Some(k) = (0..frames).find(|k| asks(*k))
                {
                    find(c, feet_at(k));
                }
                if c.way.is_some() {
                    // Frame by frame, as the game moves it: on its facing at its walk, slower
                    // turned away from its way, and its facing turned toward the way by its law;
                    // from corner to corner of the way
                    let a = danger::EEL_HEAD_AHEAD;
                    for k in 0..frames {
                        if asks(k) {
                            find(c, feet_at(k));
                        }
                        let actor = [c.pos[0] - c.fwd[0] * a, c.pos[1], c.pos[2] - c.fwd[1] * a];
                        let Some((points, _)) = c.way.as_mut() else {
                            break;
                        };
                        while points.len() > 1 && flat(actor, points[0]) < EEL_CORNER {
                            points.remove(0);
                        }
                        let Some(&p) = points.first() else { break };
                        if flat(c.pos, feet_at(k)) <= stop {
                            continue;
                        }
                        let to = match c.corridor.as_mut() {
                            Some(k) => k.heading(actor).unwrap_or(toward(actor, p)),
                            None => toward(actor, p),
                        };
                        let pace = eel_turned_pace(c.fwd[0] * to[0] + c.fwd[1] * to[1]);
                        // Its request is along its facing as it is before it turns
                        let step = match c.vel.as_mut() {
                            Some(v) => {
                                *v = EEL_MOVE.step(*v, c.fwd, EEL_WALK * 60.0 * pace);
                                [v[0] / 60.0, v[1] / 60.0]
                            }
                            None => [c.fwd[0] * EEL_WALK * pace, c.fwd[1] * EEL_WALK * pace],
                        };
                        let (x, z) = (actor[0] + step[0], actor[2] + step[1]);
                        let mut at = [x, Self::eel_ground_y(t, x, z, actor[1]), z];
                        at = uphill(actor, at, at[1]);
                        (c.fwd, c.omega) = EEL_TURN.step(c.fwd, c.omega, to);
                        c.pos = [at[0] + c.fwd[0] * a, at[1], at[2] + c.fwd[1] * a];
                    }
                } else if let Some((points, _)) = c.way.as_mut() {
                    let mut left = (c.speed * dt).min((flat(c.pos, q) - stop).max(0.0));
                    let from = c.pos;
                    let mut gone = 0;
                    for p in points.iter() {
                        let d = flat(c.pos, *p);
                        let k = if d <= left {
                            left -= d;
                            gone += 1;
                            1.0
                        } else {
                            left / d.max(1e-4)
                        };
                        let (x, z) = (
                            c.pos[0] + (p[0] - c.pos[0]) * k,
                            c.pos[2] + (p[2] - c.pos[2]) * k,
                        );
                        c.pos = [x, Self::eel_ground_y(t, x, z, c.pos[1]), z];
                        if k < 1.0 {
                            break;
                        }
                    }
                    points.drain(..gone);
                    c.pos = uphill(from, c.pos, c.pos[1]);
                    // It goes on its facing
                    if let Some(f) = Some([c.pos[0] - from[0], c.pos[2] - from[2]])
                        .filter(|f| f[0].hyp(f[1]) > 1e-3)
                    {
                        c.fwd = unit2(f);
                    }
                }
            }
            if boxed && c.biting.is_none() {
                // Off the mesh straight at the feet, on its level, till its box is on them
                if !mesh {
                    let off = flat(c.pos, q);
                    if off > EEL_BOX_STOPS {
                        let to = toward(c.pos, q);
                        let go = (c.speed * dt).min(off - EEL_BOX_STOPS);
                        c.pos[0] += to[0] * go;
                        c.pos[2] += to[1] * go;
                        c.fwd = to;
                    }
                }
                if !touched {
                    began = eel_touches(c, q, &mut eel_sent, at);
                }
                if began {
                    c.biting = Some(0.0);
                }
            }
            // An Eel's head goes to the feet by its own ground, which a climb takes from it: it is
            // no nearer them than that leaves it, and what it then has to go is a wait
            let held = if c.kind == crate::world::KIND_EEL && !mesh {
                self.eel_ground_left(look, c, q, at as f32)
            } else {
                0.0
            };
            if mesh && let Some(climb) = self.eel_climb.as_ref() {
                Self::eel_to_foot(climb, c, at as f32);
            }
            let off = flat(c.pos, q);
            // Up its ramp, it is on the feet's level when it gets to them
            if c.ramp && off <= c.reach + RAMP_ARRIVES && (c.pos[1] - q[1]).abs() > BITE_HIGH {
                c.pos[1] = q[1];
            }
            // Under a squid held on a wall it gets there in the end: it is let reach the feet past the longest it was seen under one unhit
            if !boxed
                && st_wall_hold.is_some_and(|h| flat(h, q) < 0.5 && q[1] - h[1] > -0.5)
                && off <= c.reach
            {
                c.under_wall += dt;
                if c.under_wall >= WALL_REACHES {
                    c.pos[1] = q[1];
                }
            }
            // An Eel's box takes in what its height does
            let level = (c.exact && by_body && !on_a_column)
                || (c.pos[1] - q[1]).abs() <= BITE_HIGH
                || boxed;
            // Under feet on a top it waits, and comes up
            if let Some(axis) = lip_axis {
                if !c.exact && charge_step(c, q, axis, dt) {
                    continue;
                }
            } else {
                if !c.exact {
                    c.charge = (c.charge - dt).max(0.0);
                }
            }
            // An Eel's head on the level under feet up a step bites up it from close by, by the rate measured, in whole bites
            if c.kind == crate::world::KIND_EEL
                && !boxed
                && !level
                && c.biting.is_none()
                && (EEL_UP_FROM..=EEL_UP_TO).contains(&(q[1] - c.pos[1]))
            {
                let share = (eel_up_bites(off) * dt).min(1.0);
                if share > 0.0 {
                    let takes = if c.bite < hp {
                        c.bite * share
                    } else {
                        let death =
                            look.dead * share * if at <= DEAD_SURE { 1.0 } else { DEAD_LATER };
                        cost += death * weight;
                        knocks += death;
                        spared *= 1.0 - share_of(death);
                        bites += death;
                        0.0
                    };
                    hp -= takes;
                    lost += takes;
                    cost += takes * weight;
                    bites += takes;
                    if takes > 0.0 {
                        foresight.hit(at, takes, c.kind, c.record);
                    }
                    // At the high hazard levels its share of a death of its own, as of a bite on its level ([`EEL_BITE_DIES_HIGH`])
                    if high && takes > 0.0 && hp > 0.0 {
                        bitten_spared *=
                            1.0 - EEL_BITE_DIES_HIGH * (takes / c.bite.max(1.0)).min(1.0);
                    }
                }
            }
            let ram = c.kind == crate::world::KIND_SCRAPPER;
            if ram {
                c.biting = (level && off <= c.reach && at > c.ram_after).then_some(0.0);
                c.lunge = 0.0;
            }
            if let Some(left) = c.biting {
                let left = left - dt;
                if off > 0.5 && c.lunge > 0.0 {
                    let to = toward(c.pos, q);
                    c.pos[0] += to[0] * c.lunge * dt;
                    c.pos[2] += to[1] * c.lunge * dt;
                }
                if left > 0.0 {
                    c.biting = Some(left);
                } else {
                    // A Maws up here: its kill is a bomb in its mouth, its eggs here
                    if c.kind == KIND_MAWS {
                        maws_up = Some((at, c.pos, false));
                    }
                    if level {
                        // The planner's uncertain kill order keeps its own `whole` and `trade`
                        // choices.
                        let whole = ram || boxed || c.exact;
                        let share = if c.kind == KIND_MAWS {
                            let takes = lives::MAWS_TAKES;
                            if off < takes { 0.95 } else { 0.0 }
                        } else if c.exact || boxed || ram {
                            1.0
                        } else if c.kind == crate::world::KIND_EEL {
                            eel_bite_share(off - c.reach)
                        } else {
                            bite_share(off - c.reach)
                        } * if whole {
                            1.0
                        } else {
                            (c.hp / c.hp_at_first).min(1.0)
                        };
                        // A bite whole is what lands, or none. Likelier than not, it lands whole,
                        // and one that kills is the look's end; else one that kills at its size is
                        // the death's price at its share, the look going on unbitten, and one that
                        // does not its share of HP
                        let takes = if share >= SURE_BITE {
                            sure *= share;
                            c.bite.min(hp)
                        } else if c.bite < hp {
                            c.bite * share
                        } else {
                            let death =
                                look.dead * share * if at <= DEAD_SURE { 1.0 } else { DEAD_LATER };
                            cost += death * weight;
                            knocks += death;
                            spared *= 1.0 - share_of(death);
                            bites += death;
                            0.0
                        };
                        hp -= takes;
                        lost += takes;
                        cost += takes * weight;
                        bites += takes;
                        if takes > 0.0 {
                            foresight.hit(at, takes, c.kind, c.record);
                        }
                        // At the high hazard levels a lesser's or an Eel's bite lived through is a share of a death of its own, by its share of a
                        // whole bite: what was measured is the real outcome of the bites the looks foresaw, so no later weight on it
                        // ([`BITE_DIES_HIGH`], [`EEL_BITE_DIES_HIGH`])
                        let dies = if crate::world::is_lesser(c.kind) {
                            BITE_DIES_HIGH
                        } else if c.kind == crate::world::KIND_EEL {
                            EEL_BITE_DIES_HIGH
                        } else {
                            0.0
                        };
                        let modelled_bite = c.exact || boxed;
                        if modelled_bite {
                            lost_modelled += takes;
                        } else if high && takes > 0.0 && hp > 0.0 {
                            bitten_spared *= 1.0 - dies * (takes / c.bite.max(1.0)).min(1.0);
                        }
                        // Its knock goes on the way it came, and over the sea that is most of a job's end: by the share of its kind's knocks
                        // that go as far as the sea is along that way
                        let to = toward(c.pos, q);
                        let eel = c.kind == crate::world::KIND_EEL;
                        let in_share = self
                            .sea_along(q, to, knock_reach(c.kind)[3] + 1.0)
                            .map_or(0.0, |d| knock_share(c.kind, d));
                        // An Eel's bite whole carries the feet off, and its head comes straight on
                        // after them; by the game's law where its knock ends is what it costs, the
                        // water a death there
                        let modelled = eel && boxed;
                        if eel && !modelled && share >= SURE_BITE && hp > 0.0 && in_share < 0.5 {
                            knocked = Some(to);
                        }
                        if modelled && hp > 0.0 {
                            eel_knock = Some(to);
                        }
                        // A lesser's by the game's law where it has one: its pace a frame from away
                        // from it, the strongest of the step's
                        if modelled_bite
                            && hp > 0.0
                            && let Some(pace) = law_knock(c.kind)
                            && lesser_knock.is_none_or(|(_, p)| pace > p)
                        {
                            lesser_knock = Some((to, pace));
                        }
                        let in_share = if modelled { 0.0 } else { in_share };
                        if in_share > 0.0 {
                            let sea = look.dead * KNOCKED_IN_DIES * share * in_share;
                            cost += sea * weight;
                            knocks += sea * weight;
                            spared *= 1.0 - share_of(sea * weight);
                            bites += sea;
                        }
                        cost += knock * share * weight;
                        knocks += knock * share * weight;
                        spared *= 1.0 - share_of(knock * share * weight);
                        bites += knock * share;
                    }
                    c.biting = None;
                    c.rest = if ram {
                        c.ram_after = at + 10;
                        0.0
                    } else if c.kind == crate::world::KIND_EEL || c.exact {
                        0.0
                    } else {
                        BITE_REST
                    };
                }
                continue;
            }
            // Off the feet's level there is nothing to stop for: it goes on until it stands right
            // under them, and so feet coming down land on it
            let stops = if boxed {
                EEL_BOX_STOPS
            } else if level {
                c.reach
            } else {
                UNDER_FEET
            };
            let before = c.pos;
            if off > stops && !mesh && !boxed {
                let to = toward(c.pos, q);
                // A wall or the sea in the way: the long way round, which is what a jump over it gains
                let free = self.nav.as_ref().is_none_or(|nav| {
                    let (x, z) = (c.pos[0] + to[0], c.pos[2] + to[1]);
                    nav.grid.cell_of(x, z).is_none_or(|(ix, iz)| {
                        !nav.grid
                            .wall(ix, iz, c.pos[1] + WALL_FROM, c.pos[1] + WALL_TO)
                            && nav
                                .grid
                                .ground(x, c.pos[1] + STEP_UP, z)
                                .is_some_and(|g| g >= nav.water)
                    })
                });
                let speed = if free || c.ramp {
                    c.speed
                } else {
                    c.speed * GOING_ROUND
                };
                let go = (speed * dt).min(off - stops);
                c.pos[0] += to[0] * go;
                c.pos[2] += to[1] * go;
                // Off the feet's level it is on the ground as it goes: what comes down a ramp or
                // off a ledge is level with them when it gets there
                if free
                    && (!level || knock <= 0.0)
                    && let Some(nav) = self.nav.as_ref()
                    && let Some(g) = nav
                        .grid
                        .ground(c.pos[0], c.pos[1] + STEP_UP, c.pos[2])
                        .filter(|g| *g >= nav.water)
                {
                    c.pos[1] = g;
                }
            }
            // No nearer than the ground it has yet to go, and its bite from as near as its reach.
            // What it has yet to go stops it coming on, and puts it no farther off than it is: feet
            // that go up a step have it wait below, where it is when they come down again
            let keep = held * c.speed;
            if c.kind == crate::world::KIND_EEL {
                EEL_HEAD_STEPS.with(|n| {
                    let mut v = n.get();
                    v[0] += 1;
                    if keep > c.reach + REACHED && flat(c.pos, q) < keep {
                        v[if flat(before, q) < keep { 1 } else { 2 }] += 1;
                    }
                    n.set(v);
                });
            }
            if keep > c.reach + REACHED {
                if flat(c.pos, q) < keep {
                    if flat(before, q) < keep {
                        c.pos = before;
                    } else {
                        let from = toward(q, c.pos);
                        c.pos[0] = q[0] + from[0] * keep;
                        c.pos[2] = q[2] + from[1] * keep;
                    }
                }
                continue;
            }
            if boxed {
                // Its box's touch is looked at with its next step
                continue;
            }
            if flat(c.pos, q) <= c.reach + REACHED && level {
                c.biting = Some(c.windup);
                continue;
            }
            // Up at feet standing over it, not at feet in the air, one at a time
        }
        if let Some(c) = st.comers.iter().find(|c| c.kind == crate::world::KIND_EEL) {
            st.foresight.eel_at(flat(c.pos, q));
            // Its body rides where its head went
            if st.eel_trail.first().is_some_and(|h| flat(*h, c.pos) > 0.05) {
                st.eel_trail.insert(0, c.pos);
            }
            // Or the poses of its actor of so many frames ago
            if !st.eel_ring.is_empty() {
                st.eel_ring.push((st.t, eel_actor(c)));
            }
        }
        st.maws_up = st.maws_up.or(maws_up);
        // Those killed with their attack under way have had their frame's update: gone
        // ([`count_kills`])
        st.comers.retain(|c| !c.dying);
        self.tracks(look, st, step_frames);
        separate_walkers(&mut st.comers, q, own, by_body && !on_a_column);
        if own {
            separate_bosses(st);
        }
        // And with a bomb for its mouth it is dead as it comes up, swallowing it: it chases no more
        // in the look, and its eggs are the plan's ([`crate::schedule::PlanFirst::comes_to_feet`])
        if let Some(t) = crate::navtable::loaded(look.w.stage)
            && (st.dying_motion.is_some() || eel_of(look, st).is_some())
        {
            st.eel_reg = t.chase_point(st.eel_reg, q);
        }
        if let Some((reg, marked, body)) = law_now {
            st.eel_reg = reg;
            st.eel_marked = marked;
            st.eel_body = body;
        }
        st.hp = hp;
        st.lost = lost;
        st.cost = cost;
        st.knocks = knocks;
        st.spared = spared;
        st.bitten_spared = bitten_spared;
        st.lost_modelled = lost_modelled;
        st.unknown_at = unknown_at;
        st.sure = sure;
        st.bites = bites;
        st.eel_sent = eel_sent;
        if let Some(way) = eel_knock {
            // The head's knock by the game's law, from away from the head; a fresh one no stronger
            // than the larger of it and what is left
            st.knock = Some((way, 0.0));
            st.knock_pace = st.knock_pace.max(EEL_HEAD_KNOCK);
            st.over = None;
            st.step_over = None;
            st.knock_begins(way, EEL_HEAD_KNOCK, EEL_KNOCK_HOLD);
        } else if let Some(way) = knocked {
            st.knock = Some((way, EEL_KNOCK_FRAMES));
            st.knock_pace = 0.0;
            st.over = None;
            st.step_over = None;
            st.knock_begins(way, EEL_KNOCK / EEL_KNOCK_FRAMES, LESSER_KNOCK_HOLD);
        } else if let Some((way, pace)) = lesser_knock {
            // A lesser's by the game's law, as the head's: a fresh one no stronger than the larger of it and what is left
            st.knock = Some((way, 0.0));
            st.knock_pace = st.knock_pace.max(pace);
            st.over = None;
            st.step_over = None;
            st.knock_begins(way, pace, LAW_KNOCK_HOLD);
        }
    }

    /// A lesser by the game's own bite ([`LesserBite`]) for some frames, the feet standing at `q`:
    /// on along the game's way to them where its tables are loaded, else straight, at its walk by
    /// its slow-down; turning toward where it goes, and in its attack toward the feet; its attack
    /// begun where the feet are in its sphere's reach as it faces, and its bite landing in its
    /// window
    #[allow(clippy::too_many_arguments)]
    fn lesser_frames(
        &self,
        look: &Look,
        c: &mut Comer,
        q: [f32; 3],
        feet: (&dyn Fn(i32) -> [f32; 3], f32, bite::Form, bool),
        goal: Option<(u32, [f32; 3])>,
        dt: f32,
        on_top: bool,
        age: f32,
    ) -> bool {
        let (feet_at, travel, mut form, squid) = feet;
        let Some(b) = LesserBite::of(c.kind) else {
            return false;
        };
        // Judged, its reach more by its kind's envelope at this age: a bite that may land, lands ([`envelope`])
        let env = envelope(c.kind, age);
        let water = crate::job::water_line(look.w.tide);
        let nav = crate::navtable::loaded(look.w.stage);
        let own = nav.is_some();
        let levels = own;
        // The follower owns the walking layer, including walls and Step links.
        // Resolve the displaced lower spheres on triangles in Attack. Smallfry
        // stands directly on its feet, so preserve the follower's layer at a
        // ledge even in Attack. Fish Stick tops keep their temporary support.
        let law = (own) && !on_top && look.column.is_none();
        let dest = goal.map_or(q, |g| g.1);
        // Near its destination by the game's dynamic helper
        let near = nav.is_some()
            && flat(c.pos, dest) <= crate::navtable::NEAR_GOAL
            && dest[1] >= water - crate::navtable::NEAR_WATER;
        // Its way as found before, while the feet are still near where it went to and some of it is left; else found again
        let stale = c.way.as_ref().is_none_or(|(points, to)| {
            points.is_empty()
                || (!own && flat(*to, dest) > WAY_KEPT)
                || (goal.map(|g| g.0) != c.way_face)
        });
        // Where its tables have nothing it goes by the dynamic helper too
        let mut dynamic = near && c.attack.is_none();
        if own {
            if near || goal.is_none() || c.attack.is_some() {
                c.way = None;
            } else if stale && let (Some(t), Some((face, _))) = (nav, goal) {
                c.way_face = Some(face);
                c.way = t.lesser_prefix(c.pos, face, look.w.tide).map(|v| (v, dest));
            }
            dynamic = c.way.is_none();
            if !dynamic {
                c.asked = None;
            }
        } else if c.attack.is_some() || near {
            c.way = None;
        } else if stale {
            // Nothing for this face from here: asked again when the face is another
            let asked_already =
                c.way.is_none() && c.corridor.is_some() && goal.map(|g| g.0) == c.way_face;
            c.way_face = goal.map(|g| g.0);
            if !asked_already {
                c.way = crate::navtable::loaded(look.w.stage)
                    .and_then(|t| {
                        let rules = crate::navtable::Rules::of(c.kind)?;
                        t.way_by_table(c.pos, dest, look.w.tide, rules)
                    })
                    .map(|w| (w.points, dest));
            }
            dynamic = nav.is_some() && c.way.is_none();
        }
        if !dynamic {
            c.corridor = None;
        }
        let way = c.way.take().map(|(points, _)| crate::navtable::Way {
            points,
            ..Default::default()
        });
        // Without the game's way: straight, the long way round past a wall or the sea, as the fitted chase has it
        let straight = if c.attack.is_none() && way.is_none() && !dynamic {
            let to = toward(c.pos, q);
            let free = self.nav.as_ref().is_none_or(|nav| {
                let (x, z) = (c.pos[0] + to[0], c.pos[2] + to[1]);
                nav.grid.cell_of(x, z).is_none_or(|(ix, iz)| {
                    !nav.grid
                        .wall(ix, iz, c.pos[1] + WALL_FROM, c.pos[1] + WALL_TO)
                        && nav
                            .grid
                            .ground(x, c.pos[1] + STEP_UP, z)
                            .is_some_and(|g| g >= nav.water)
                })
            });
            Some(free)
        } else {
            None
        };
        let mut bit = false;
        let mut next = 0;
        // Far from the feet and walking at its full pace, the step's frames go as one: nothing begins in them (where the feet are on each
        // frame, nothing begins where they are at their nearest to it in the step either)
        let frames = (dt.round() as i32).max(1);
        let far = c.attack.is_none()
            && !c.touching
            && c.roar <= 0.0
            && c.slow.is_none()
            && flat(c.pos, q)
                > b.ahead + b.radius + PLAYER_RADIUS + c.speed * frames as f32 + 1.0 + travel;
        let (frames, each) = if far {
            (1, frames as f32)
        } else {
            (frames, 1.0)
        };
        // On the game's clock it asks for the feet where they are, and goes by that search's corridor
        let frames_all = (dt.round() as i32).max(1);
        let tick0 = look.w.f as i32 + age as i32 - frames_all + 1;
        let asks = |k: i32| (tick0 + k).rem_euclid(EEL_ASKS_EVERY) == 0;
        // Where its corridor goes, and the share of its walk its slope leaves
        let mut by_corridor: Option<([f32; 2], f32)> = None;
        let q_end = q;
        let began_at = c.pos;
        for k in 0..frames {
            if law {
                form.step(squid);
            }
            if c.roar > 0.0 {
                c.vel = Some([0.0; 2]);
                c.omega = 0.0;
                c.roar -= each;
                c.slow = c.slow.map(|t| t + each).filter(|t| *t < ATTACK_SLOW_FRAMES);
                c.touching = false;
                continue;
            }
            // It touches from where it was a frame before, and steers by where the feet are now.
            let at_frame = if far { q_end } else { feet_at(k) };
            let command = if k + 1 < frames {
                feet_at(k + 1)
            } else {
                q_end
            };
            // The chooser follows the current state's input. The last Move command still drives the
            // age-zero frame.
            let attacking = c.attack.is_some();
            let q = if attacking { command } else { q_end };
            let mut corner = None;
            if own
                && dynamic
                && let Some(t) = nav
            {
                let tick = age as i32 - frames_all + k + each as i32;
                let first = tick <= each as i32;
                if attacking || goal.is_none() {
                    c.corridor = None;
                    c.asked = None;
                    by_corridor = None;
                } else {
                    // W+68 gates service, Q's new path usually appears a tick later.
                    // A batched step uses the latest point available to the look.
                    let since = tick - c.way_t as i32;
                    let mut install = first || since == each as i32 || c.asked.is_none();
                    if c.asked.is_none() || since >= EEL_ASKS_EVERY {
                        let past = if c.asked.is_none() {
                            0
                        } else {
                            since % EEL_ASKS_EVERY
                        };
                        c.asked = Some(dest);
                        c.way_t = (tick - past) as f32;
                        install |= past > 0;
                    }
                    let to = c.asked.unwrap_or(dest);
                    // A refreshed path can start behind the walker mid-Step. Finish crossing the
                    // old one before taking another entry.
                    if install
                        && !c.corridor.as_ref().is_some_and(|p| {
                            p.crossing_step() && !(levels && p.landed(c.pos[1], STEP_UP))
                        })
                        && let Some(found) = t.lesser_corridor(c.pos, to, look.w.tide)
                    {
                        c.corridor = Some(found);
                    }
                    let mut extend = false;
                    by_corridor = c.corridor.as_mut().and_then(|path| {
                        if path.goal.is_some_and(|g| dist(c.pos, g) < 2.0) {
                            return Some((toward(c.pos, to), c.slope));
                        }
                        let left = path.portals().len();
                        let (d, p) = path.heading_to(c.pos)?;
                        corner = Some(p);
                        extend = path.goal.is_none() && left > 5 && path.portals().len() <= 5;
                        Some((d, c.slope))
                    });
                    if extend && let Some(found) = t.lesser_corridor(c.pos, to, look.w.tide) {
                        c.corridor = Some(found);
                    }
                }
            } else if !attacking
                && dynamic
                && let Some(t) = nav
            {
                let asked_now = if far {
                    (0..frames_all).any(asks)
                } else {
                    asks(k)
                };
                if asked_now || c.corridor.is_none() {
                    // The chasers' point, the step's end's (`dest`)
                    let now = dest;
                    let to = if asked_now {
                        now
                    } else {
                        c.asked.unwrap_or(now)
                    };
                    c.asked = Some(to);
                    let rules = crate::navtable::Rules {
                        table: false,
                        partial: true,
                        ..crate::navtable::Rules::of(c.kind).unwrap_or(EEL_RULES)
                    };
                    // Asked in the step the feet's face is its end's; as the look begins, where they were when it last asked
                    let face = if asked_now { goal } else { t.face_at(to) };
                    // With the feet on no face (in the air, on a Fish Stick's top) the follower's
                    // steer is the feet themselves and its way is given up
                    if face.is_none() {
                        c.corridor = None;
                    }
                    match c.corridor.as_mut() {
                        Some(held)
                            if held.goal.is_some()
                                && face.is_some_and(|f| f.0 == held.goal_face) =>
                        {
                            held.goal = Some(to);
                        }
                        _ => {
                            if let Some(found) = face.and_then(|f| {
                                t.corridor_to(c.pos, f, look.w.tide, rules, LESSER_FOLLOWER)
                            }) {
                                c.corridor = Some(found);
                            }
                        }
                    }
                    by_corridor = None;
                }
                if by_corridor.is_none() || k % LESSER_HEADING_FOR == 0 {
                    let at = c.pos;
                    let slope = c.slope;
                    by_corridor = c
                        .corridor
                        .as_mut()
                        .and_then(|k| k.heading(at))
                        .map(|d| (d, slope));
                }
            }
            let off = flat(c.pos, q);
            let level = (c.pos[1] - q[1]).abs() <= BITE_HIGH;
            let sample = c.attack.map(|t| t + 1.);
            let active = sample.is_none_or(|t| {
                let ((from, to), _) = b.clip(c.attack_left);
                (from..=to).contains(&t)
            });
            let pose = if law { form } else { bite::Form::new(squid) };
            let contact = if attacking { at_frame } else { command };
            let in_reach = if !active || !contact[1].is_finite() {
                false
            } else {
                let centre = b.sensor(c, sample);
                if attacking {
                    danger::sphere_gap(contact, centre, b.radius) <= env
                } else {
                    b.senses(c, contact, centre, pose, env)
                }
            };
            let enter = c.touching;
            c.touching = !attacking && in_reach;
            if let Some(t) = c.attack.as_mut() {
                *t += 1.0;
                let t = *t;
                let (_, length) = b.clip(c.attack_left);
                if in_reach {
                    bit |= !c.attack_hit;
                    c.attack_hit = true;
                    c.slow = Some(0.0);
                }
                if t >= length {
                    c.attack = None;
                    c.touching = b.meets(at_frame, b.sensor(c, None), false, pose, env);
                    c.attack_hit = false;
                }
            } else if enter {
                c.attack = Some(0.0);
                c.touching = false;
                c.attack_left = on_its_left(c.fwd, c.pos, at_frame);
                c.attack_hit = false;
            }
            let pace = c.slow.map_or(1.0, |s| {
                (ATTACK_SLOW + (1.0 - ATTACK_SLOW) * s / ATTACK_SLOW_FRAMES).min(1.0)
            });
            if let Some(s) = c.slow.as_mut() {
                *s += 1.0;
                if *s >= ATTACK_SLOW_FRAMES {
                    c.slow = None;
                }
            }
            let mut left = water_pace(c.speed, c.pos[1], water) * pace * each;
            if !attacking || !law {
                let stop = if level { LESSER_NEAR } else { UNDER_FEET };
                // Horizontal overlap with the player doesn't finish a route
                // up or down. The corner can even lead away from the player.
                let detour =
                    levels && (corner.is_some() || way.is_some()) && (c.pos[1] - q[1]).abs() > stop;
                if !detour {
                    left = left.min((off - stop).max(0.0));
                }
            }
            // In a long step, use the next leg after reaching a point. The
            // stored velocity still carries it through the first frame.
            if own
                && each > 1.0
                && let Some(w) = &way
                && next + 1 < w.points.len()
                && dist(c.pos, w.points[next]) < LESSER_REACHES
            {
                next += 1;
            }
            // Where it goes this frame
            let goes = match &way {
                _ if attacking => toward(c.pos, q),
                _ if by_corridor.is_some() => by_corridor.map_or([0.0; 2], |b| b.0),
                Some(way) => way
                    .points
                    .get(next)
                    .map_or_else(|| toward(c.pos, q), |p| toward(c.pos, *p)),
                None => toward(c.pos, q),
            };
            if far && (!own || each > 1.0) {
                c.fwd = goes;
                if own {
                    c.omega = 0.0;
                }
            } else {
                // Its facing by the turning law, its turn kept from frame to frame ([`LESSER_TURN_LAW`])
                (c.fwd, c.omega) = LESSER_TURN_LAW.step(c.fwd, c.omega, goes);
            }
            let before = c.pos;
            match (&way, straight) {
                _ if attacking && law => b.pursue(c, q, goes, off, left, form),
                _ if own => {
                    if let Some(p) = way.as_ref().and_then(|w| w.points.get(next))
                        && dist(before, *p) < LESSER_REACHES
                    {
                        next += 1;
                    }
                    // The row's velocity moves it first. A long straight step
                    // usually reaches the requested velocity on its first tick.
                    let speed = left * 60.0 / each;
                    let mut v = c.vel.unwrap_or_else(|| goes.map(|d| d * speed));
                    let mut ticks = each as i32;
                    while ticks > 0 {
                        let after = EEL_MOVE.step(v, goes, speed);
                        let n = if after == v { ticks } else { 1 };
                        c.pos[0] += v[0] * (n as f32 / 60.0);
                        c.pos[2] += v[1] * (n as f32 / 60.0);
                        ticks -= n;
                        v = after;
                    }
                    c.vel = Some(v);
                }
                _ if attacking => {
                    c.pos[0] += goes[0] * left;
                    c.pos[2] += goes[1] * left;
                }
                _ if by_corridor.is_some() => {
                    let slope = by_corridor.map_or(1.0, |b| b.1);
                    c.pos[0] += goes[0] * left * slope;
                    c.pos[2] += goes[1] * left * slope;
                }
                (Some(way), _) => {
                    while left > 0.0 && next < way.points.len() {
                        let p = way.points[next];
                        // A route's point is reached within its follower's reach
                        if next + 1 < way.points.len() && dist(c.pos, p) < LESSER_REACHES {
                            next += 1;
                            continue;
                        }
                        let d = flat(c.pos, p);
                        if d <= left {
                            c.pos = p;
                            left -= d;
                            next += 1;
                        } else {
                            let k = left / d;
                            for (x, p) in c.pos.iter_mut().zip(p) {
                                *x += (p - *x) * k;
                            }
                            left = 0.0;
                        }
                    }
                }
                (None, free) => {
                    let free = free.unwrap_or(true);
                    let go = if free || c.ramp {
                        left
                    } else {
                        left * GOING_ROUND
                    };
                    c.pos[0] += goes[0] * go;
                    c.pos[2] += goes[1] * go;
                }
            }
            // The legacy walker has no controller. Seed pursuit before any
            // lateral wave or support correction, never over the retained command.
            if law && !own && !attacking {
                let v = 60.0 / each;
                c.vel = Some([(c.pos[0] - before[0]) * v, (c.pos[2] - before[2]) * v]);
            }
            // The stage triangles have no temporary Fish Stick stem. Slide
            // Main around a standing post before choosing ground beneath it.
            // Actors already on top and the separate jump keep their own motion.
            for axis in &self.pillars {
                if before[1] >= axis[1] + PILLAR_TOP - COLUMN_UNDER
                    || before[1] + bite::segment(c.kind).1 + b.body < axis[1]
                {
                    continue;
                }
                let from = [
                    before[0] + c.fwd[0] * b.body_ahead - axis[0],
                    before[2] + c.fwd[1] * b.body_ahead - axis[2],
                ];
                let delta = [c.pos[0] - before[0], c.pos[2] - before[2]];
                let [x, z] = slid(from, delta, crate::fishlaw::POST_ROUND + b.body, 0.);
                c.pos[0] = before[0] + x;
                c.pos[2] = before[2] + z;
            }
            if own || (way.is_none() && by_corridor.is_none()) {
                // On its own support, as the game's character controller keeps it: the mesh's face under it, never the water line; a
                // wall stops it, a drop it falls ([`lesser_support`])
                c.pos = lesser_support(
                    crate::navtable::loaded(look.w.stage),
                    self.nav.as_ref().map(|n| &n.grid),
                    before,
                    c.pos,
                    each,
                );
            } else if by_corridor.is_none() {
                // Up a slope its walk is along the ground: the ground's rise where it got to, its way's height or the grid's
                let rise = match (&way, self.nav.as_ref()) {
                    (None, Some(nav)) => nav
                        .grid
                        .ground(c.pos[0], before[1] + STEP_UP, c.pos[2])
                        .map_or(c.pos[1], |g| g.max(nav.water)),
                    _ => c.pos[1],
                };
                c.pos = uphill(
                    [before[0], before[1], before[2]],
                    [c.pos[0], rise, c.pos[2]],
                    c.pos[1],
                );
            }
        }
        // On its own support its height is the face under it, falling to one lower
        // ([`support_at`]), not the face whose edge is nearest
        let held = (!own && by_corridor.is_some() && !on_top)
            .then(|| {
                let grid = self.nav.as_ref().map(|n| &n.grid);
                match support_at(
                    crate::navtable::loaded(look.w.stage),
                    grid,
                    c.pos[0],
                    c.pos[1],
                    c.pos[2],
                ) {
                    Support::Ground(g) if g < c.pos[1] => {
                        Some((c.pos[1] - LESSER_FALL * frames_all as f32).max(g))
                    }
                    Support::Ground(g) => Some(g),
                    _ => None,
                }
            })
            .flatten();
        if let Some(h) = held {
            let (run, rise) = (flat(began_at, c.pos), h - c.pos[1]);
            c.slope = if rise > 0.0 && run > 0.05 {
                run / run.hyp(rise)
            } else {
                1.0
            };
            c.pos[1] = h;
        } else if !own
            && by_corridor.is_some()
            && !on_top
            && let Some((_, p)) = nav.and_then(|t| t.face_at(c.pos))
        {
            let (run, rise) = (flat(began_at, c.pos), p[1] - c.pos[1]);
            c.slope = if rise > 0.0 && run > 0.05 {
                run / run.hyp(rise)
            } else {
                1.0
            };
            c.pos[1] = p[1];
        }
        // What is left of its way, kept for the next step
        if c.attack.is_some() {
            c.corridor = None;
            c.asked = None;
        } else if let Some(mut w) = way {
            w.points.drain(..next.min(w.points.len()));
            // The feet's own place is where it ends
            if !own && let Some(last) = w.points.last_mut() {
                *last = q;
            }
            c.way = Some((w.points, q));
        }
        // For the gun, as the fitted chase has it: frames to its bite while it is still to come
        c.biting = c
            .attack
            .filter(|_| !c.attack_hit)
            .map(|t| (b.clip(c.attack_left).0.0 - t).max(0.0));
        bit
    }

    /// Whether the stage stands between a blast on the ground and the feet: such a one takes
    /// nothing
    pub(crate) fn behind(&self, blast: [f32; 3], q: [f32; 3]) -> bool {
        let from = [blast[0], blast[1] + 0.5, blast[2]];
        self.nav.as_ref().is_some_and(|nav| {
            crate::shot::stage_meets(&nav.grid, from, [q[0], q[1] + 1.0, q[2]]).is_some()
        })
    }

    /// Where a Steelhead's throw from `from` along `way` comes down: on the ground there, none in the water
    fn bomb_lands(&self, from: [f32; 3], way: [f32; 2], near: bool) -> Option<[f32; 3]> {
        let range = if near {
            BOMB_RANGE_NEAR
        } else {
            BOMB_RANGE_FAR
        };
        let (x, z) = (from[0] + way[0] * range, from[2] + way[1] * range);
        let Some(nav) = self.nav.as_ref() else {
            return Some([x, from[1], z]);
        };
        let ground = nav.grid.ground(x, from[1] + BOMB_LEAVES_HIGH, z)?;
        (ground > nav.water).then_some([x, ground, z])
    }

    /// The lessers' points at the row's tide and the Stingers' places, for a Stinger's way to its tower ([`crate::beam::tower_for`])
    fn stinger_places(&self, w: &World) -> (Vec<[f32; 3]>, Vec<[f32; 3]>) {
        let lessers = self
            .spawns
            .points
            .as_deref()
            .map_or(Vec::new(), |p| p.all(crate::spawner::What::Lesser, w.tide));
        let occupied = w
            .foes
            .iter()
            .filter(|s| s.raw.kind == crate::world::KIND_STINGER && finite(s.pos))
            .map(|s| s.pos)
            .collect();
        (lessers, occupied)
    }

    /// The tower points at the row's tide
    fn towers_at(&self, w: &World) -> Vec<[f32; 3]> {
        (self.spawns.points.as_deref())
            .map_or(Vec::new(), |p| p.all(crate::spawner::What::Tower, w.tide))
    }

    /// The stage's ground under a place, for what stands or floats there (as the Stingers' walks have it, [`Brain::stingers_coming`])
    fn boss_ground(&self, p: [f32; 3]) -> Option<f32> {
        self.nav
            .as_ref()
            .and_then(|nav| nav.grid.ground(p[0], p[1] + STEP_UP, p[2]))
    }

    /// A boss's law where it comes out at `at` in a run: a Stinger rising and then walking to its
    /// tower point ([`crate::beam::tower_for`]), a Snatcher on its arc to the nearest egg lying, a
    /// Slammin' Lid climbing to its float; the rest held
    fn law_of_arrival(
        &self,
        look: &Look,
        st: &State,
        kind: u8,
        at: [f32; 3],
    ) -> crate::bosslaw::Law {
        use crate::bosslaw::{Law, Lid, STINGER_RISE, Snatch};
        let water = self.nav.as_ref().map_or(0.0, |n| n.water);
        match kind {
            crate::world::KIND_STINGER => {
                let towers = self.towers_at(look.w);
                let (lessers, mut occupied) = self.stinger_places(look.w);
                occupied.extend(st.bosses_at.iter().filter_map(|b| match b.law {
                    Law::Stinger { to, .. } => Some(to),
                    _ => None,
                }));
                crate::beam::tower_for(at, &towers, &occupied, &lessers).map_or(Law::Held, |to| {
                    Law::Stinger {
                        wait: STINGER_RISE,
                        k: 0.0,
                        to,
                    }
                })
            }
            crate::world::KIND_SNATCHER => {
                Law::Snatcher(Snatch::came(at, &settled_eggs(look, st), water))
            }
            crate::world::KIND_LID => {
                let way = toward(at, look.w.basket.unwrap_or(look.w.pos()));
                Law::Lid(Lid::of_row(crate::bosslaw::LID_WAIT, 0.).bank(0, way))
            }
            // Its first wait is 30 frames, the later ones 151
            crate::world::KIND_FLIPPER => Law::Flipper(crate::bosslaw::Flipper::of_row(
                crate::bosslaw::FLIP_WAIT,
                121.0,
                at,
                [f32::NAN; 3],
                &|p| self.boss_ground(p),
            )),
            _ => Law::Held,
        }
    }

    /// A boss's law from its row at a run's start: a Stinger walking to its tower point by the
    /// forecast's own reading of it or rising to its walk; a Snatcher
    /// from its state, its home the wave's place; a Slammin' Lid from its state; the rest, and a
    /// Stinger standing, held
    fn law_of_row(&self, look: &Look, st: &State, s: &crate::world::Foe) -> crate::bosslaw::Law {
        use crate::bosslaw::{Law, Lid, Snatch};
        let w = look.w;
        let water = self.nav.as_ref().map_or(0.0, |n| n.water);
        let ground = |p: [f32; 3]| self.boss_ground(p);
        let beh = s.raw.behaviour_state;
        match s.raw.kind {
            crate::world::KIND_STINGER => {
                let towers = self.towers_at(w);
                let (lessers, occupied) = self.stinger_places(w);
                // Walking: its tower point ahead of it, its generator read or not (a Studio row has none: its motion needs none)
                if beh == crate::beam::WALKING
                    && let Some((to, _)) = crate::beam::tower_ahead(s, &towers)
                {
                    return Law::Stinger {
                        wait: 0,
                        k: if s.raw.state_time.is_finite() {
                            s.raw.state_time
                        } else {
                            99.0
                        },
                        to,
                    };
                }
                // Rising: its tower point by its own lookup, its generator read or not ([`crate::beam::tower_for`])
                if beh == crate::beam::RISING || beh == 0 {
                    let others: Vec<[f32; 3]> = occupied
                        .iter()
                        .copied()
                        .filter(|o| crate::geom::dist(*o, s.pos) > 0.01)
                        .collect();
                    if let Some(to) = crate::beam::tower_for(s.pos, &towers, &others, &lessers) {
                        return Law::Stinger {
                            wait: if beh == crate::beam::RISING && s.raw.state_time.is_finite() {
                                (crate::bosslaw::STINGER_RISE - s.raw.state_time as i32).max(0)
                            } else {
                                0
                            },
                            k: 0.0,
                            to,
                        };
                    }
                }
                Law::Held
            }
            crate::world::KIND_SNATCHER => Law::Snatcher(Snatch::of_row(
                beh,
                s.raw.state_time,
                s.pos,
                s.pos,
                &settled_eggs(look, st),
                water,
            )),
            crate::world::KIND_LID => {
                let mut lid = Lid::of_row(beh, s.raw.state_time);
                if let Some(&(_, start)) = w.lid_starts.iter().find(|e| e.0 == s.key()) {
                    let mut way = unit2([s.raw.forward[0], s.raw.forward[2]]);
                    if beh != crate::bosslaw::LID_PATH || way == [0.; 2] {
                        way = toward(s.pos, w.basket.unwrap_or(w.pos()));
                    }
                    lid = lid.bank(w.f as i32 - start, way);
                }
                Law::Lid(lid)
            }
            crate::world::KIND_STEELHEAD => Law::Steelhead(crate::bosslaw::Steelhead::of_row(
                beh,
                s.raw.state_time,
                s.raw.flags & 1 != 0,
            )),
            crate::world::KIND_DRIZZLER => {
                let d = crate::bosslaw::Drizzler::of_row(beh, s.raw.state_time);
                Law::Drizzler(d.flying(s.pos, s.raw.aim, &ground))
            }
            crate::world::KIND_FLIPPER => Law::Flipper(crate::bosslaw::Flipper::of_row(
                beh,
                s.raw.state_time,
                s.pos,
                s.raw.aim,
                &ground,
            )),
            _ => Law::Held,
        }
    }

    /// Step each boss a frame at a time ([`crate::bosslaw::Law::step`]), the feet where they
    /// are now. A descending Lid handles both the worker and the enemies in [`lid_crush`].
    fn bosses_move(&self, look: &Look, st: &mut State, step: i32) {
        if st.bosses_at.is_empty() {
            return;
        }
        let ground = |p: [f32; 3]| self.boss_ground(p);
        let eggs = settled_eggs(look, st);
        let ctx = crate::bosslaw::Ctx {
            feet: st.q,
            ground: &ground,
            eggs: &eggs,
            water: self.nav.as_ref().map_or(0.0, |n| n.water),
        };
        let mut slams = Vec::new();
        let t = st.t;
        st.parts_t = t;
        let own = |kind| kind == KIND_STEELHEAD;
        for b in st
            .bosses_at
            .iter_mut()
            .filter(|b| b.came <= t && !own(b.kind))
        {
            // A coarse step can straddle the actor's first frame.
            let arrived = b.came > 0;
            let frames = if arrived {
                step.min(t - b.came)
            } else {
                step.max(1)
            };
            let before = b.pos;
            let mut tower = (b.kind == KIND_STINGER)
                .then(|| st.parts.iter_mut().find(|p| p.key == b.key))
                .flatten();
            for i in 0..frames {
                let last = b.pos;
                if let crate::bosslaw::Law::Flipper(ref mut f) = b.law
                    && let Some(paint) = &mut st.paint_run
                {
                    self.sample_ring(look, paint, b.key, f, t - frames + i + 1);
                }
                let was = b.law;
                if let Some(lands) = b.law.step(&mut b.pos, &ctx) {
                    slams.push((b.key, lands));
                }
                if let crate::bosslaw::Law::Flipper(f) = was
                    && f.state == crate::bosslaw::FLIP_DIVE
                    && !f.captured
                    && matches!(b.law, crate::bosslaw::Law::Flipper(next) if next.state == crate::bosslaw::FLIP_WAIT)
                    && let Some(paint) = &mut st.paint_run
                {
                    paint.rings.retain(|r| r.key != b.key);
                }
                if let crate::bosslaw::Law::Snatcher(now) = b.law
                    && was != b.law
                {
                    use crate::bosslaw::{SNATCH_ESCAPE, SNATCH_GONE, SNATCH_PICKUP};
                    let state = match was {
                        crate::bosslaw::Law::Snatcher(s) => s.state,
                        _ => now.state,
                    };
                    // Its egg is in the air with it once it has picked it up
                    if state == SNATCH_PICKUP
                        && now.state != state
                        && let Some(egg) = now.egg
                        && let Some(k) = look
                            .eggs
                            .iter()
                            .chain(st.drops.iter())
                            .take(32)
                            .position(|e| dist(*e, egg) < 0.5)
                    {
                        st.taken |= 1 << k;
                    }
                    if state == SNATCH_ESCAPE && now.state == SNATCH_GONE {
                        b.pos = [f32::NAN; 3];
                        b.law = crate::bosslaw::Law::Held;
                        if let Some(sp) = st.spawner.as_mut() {
                            sp.killed(b.kind);
                        }
                        break;
                    }
                }
                if let Some(p) = tower.as_deref_mut() {
                    if b.pos != last {
                        b.fwd = toward(last, b.pos);
                    }
                    p.move_pots(b.pos, t - frames + i);
                }
            }
            if b.kind == crate::world::KIND_LID
                && !st.in_air
                && let Some(q) = crate::lidtop::carried_with_pilot(
                    st.q,
                    before,
                    b.pos,
                    !matches!(b.law, crate::bosslaw::Law::Lid(l) if matches!(l.state, 1 | crate::bosslaw::LID_CRASH)),
                )
            {
                st.q = q;
            }
            if let Some((axis, facing)) = b.landing
                && crate::schedule::fish_state((t - b.came) as f32).0 >= 8
            {
                if crate::schedule::fish_state((t - frames - b.came) as f32).0 < 8 {
                    slams.push((b.key, crate::bosslaw::Lands::Drill(axis)));
                }
                (b.pos, b.fwd) = (axis, facing);
            }
            if arrived && before != b.pos && finite(b.pos) && b.landing.is_none() {
                if matches!(b.law, crate::bosslaw::Law::Stinger { .. }) {
                    b.fwd = crate::geom::toward(before, b.pos);
                }
                if let Some(shot) = st
                    .boss
                    .iter_mut()
                    .chain(st.held.iter_mut().map(|h| &mut h.boss))
                    .find(|s| s.key == b.key)
                {
                    *shot = shot.moved(core::array::from_fn(|i| b.pos[i] - before[i]));
                }
            }
        }
        for (key, lands) in slams {
            let z = match lands {
                crate::bosslaw::Lands::Down => {
                    st.down(key);
                    continue;
                }
                crate::bosslaw::Lands::Drill(c) => danger::drill(c, t as f32),
                crate::bosslaw::Lands::Slam(sweep) => {
                    lid_crush(self, look, st, key, sweep);
                    continue;
                }
                // A Flipper-Flopper's strike at its ring, as the forecast's zone of one
                crate::bosslaw::Lands::Strike(c) => Zone {
                    centre: c,
                    radius: danger::FLIPPER_STRIKE,
                    frames: st.t as f32,
                    name: "flipper",
                    hard: true,
                },
            };
            let over_it = z.name == "flipper" && st.q[1] - z.centre[1] > FLIPPER_STRIKE_UP;
            let c = z.centre;
            if !over_it {
                let inside = |d: f32| {
                    if d <= z.radius {
                        zone_takes(&z, d)
                    } else {
                        0.0
                    }
                };
                st.lands_beside(flat(c, st.q), inside);
            }
            if z.holds(st.q, 0.0) && !over_it {
                let takes = zone_takes(&z, flat(c, st.q));
                st.hp -= takes;
                st.lost += takes;
                st.cost += takes * later(st.t);
                st.zone_hit(takes);
                st.foresight.hit(st.t, takes, FROM_ZONE, zone_id(z.name));
            }
        }
    }

    fn what_lands(&self, look: &Look, st: &mut State, step: i32) {
        death_blasts_due(look, st);
        self.bosses_move(look, st, step);
        self.lives_go(look, st, step);
        st.hazards_step(step);
        if st.paint_run.is_some() {
            boss_paint::sticks(self, look, st, step);
        }
        let q = st.q;
        let weight = later(st.t);
        // The Stingers' beams, update by update along the step's way ([`crate::beam`]); one killed in the mind beams no more
        if let Some(mut beams) = st.beams {
            let loc = if st.squid {
                crate::beam::LOCATOR_SQUID
            } else {
                crate::beam::LOCATOR
            };
            let cancelled = st.salvos_gone;
            let gone = |s: &crate::beam::Salvo| cancelled.contains(&Some(s.record));
            let n = if st.paint_run.is_some()
                && let Some(nav) = &self.nav
            {
                beams.go_with(&look.salvos, st.t, q, loc, &gone, |i, t, from, aim| {
                    boss_paint::beam(nav, st, i, t, from, aim);
                })
            } else {
                beams.go(&look.salvos, st.t, q, loc, &gone)
            };
            st.beams = Some(beams);
            if n > 0 {
                let takes = n as f32 * crate::beam::BEAM_HP;
                st.hp -= takes;
                st.lost += takes;
                st.cost += takes * weight;
                st.beam += takes;
            }
        }
        // A Fish Stick's shots, update by update
        if !look.fish_shots.is_empty() {
            let clear = |p: [f32; 3]| {
                self.nav.as_ref().is_none_or(|nav| {
                    nav.grid
                        .ground(p[0], p[1] + STEP_UP, p[2])
                        .is_none_or(|g| g < p[1])
                })
            };
            let n = look
                .fish_shots
                .hits(st.t - step, st.t, q, &mut st.fish_hit, &clear);
            if n > 0 {
                let takes = n as f32 * crate::pillar::SHOT_HP;
                st.hp -= takes;
                st.lost += takes;
                st.cost += takes * weight;
                st.fish += takes;
            }
        }
        // One killed in the look goes on and hurts till it is out of the world
        if st.dying_motion.is_some() && st.eel_dying_for().is_some_and(|age| age > EEL_DEAD_HEAD) {
            st.dying_motion = None;
        }
        if let Some((from, way, at)) = st.eel_died
            && st.t - at <= EEL_DEAD_HEAD
        {
            let (actor, way) = {
                let now = (st.t - at) as f32;
                let on = if let Some(m) = st.dying_motion.as_mut() {
                    let goal = (!st.eel_marked).then_some(st.eel_reg.unwrap_or(q));
                    m.advance(look.w, st.t, st.t - at, step, goal)
                } else {
                    dies_on(from, way, q, (now - step as f32).max(0.0), now)
                };
                st.eel_died = Some((on.0, on.1, at));
                on
            };
            if !st.eel_ring.is_empty() {
                st.eel_ring.push((st.t, actor));
            }
            let free = st.eel_sent.is_none_or(|t| st.t - t >= EEL_SENDER_FRAMES);
            let gap = { danger::eel_head_gap(actor, way, q) };
            if free && gap <= envelope(crate::world::KIND_EEL, st.t as f32) {
                let head = [
                    actor[0] + way[0] * danger::EEL_HEAD_AHEAD,
                    actor[1],
                    actor[2] + way[1] * danger::EEL_HEAD_AHEAD,
                ];
                st.eel_hurts(
                    crate::world::KIND_EEL,
                    toward(head, q),
                    EEL_HEAD_KNOCK,
                    weight,
                );
            }
        }
        // An Eel's body's points on its head's trail, once for all its zones ([`trailed_all`]): the look's, or one come out in the run
        let eel_now = look.fc.eel.as_ref().or(st.eel_new.as_ref());
        let body: Vec<[f32; 3]> = eel_now
            .and_then(|e| eel_body_now(e, st))
            .unwrap_or_default();
        let sender_free = st.eel_sent.is_none_or(|t| st.t - t >= EEL_SENDER_FRAMES);
        let body_knock = if (sender_free) && let Some(e) = eel_now {
            let points = if body.len() == e.points.len() {
                &body
            } else {
                &e.points
            };
            // One killed in the look: `Body i` out of the world `(13 - i) * 5` frames into its dying
            let dying = st.eel_dying_for();
            let touching = points.windows(2).enumerate().find(|(i, w)| {
                dying.is_none_or(|t| t <= (13 - *i as i32) * EEL_DEAD_STEP)
                    && danger::eel_body_gap(*i, w[1], w[0], q)
                        <= envelope(EEL_BODY_HIT, st.t as f32)
            });
            // The body's knock: across its segment, toward the feet; the segment's way stands in
            // for its matrix
            touching.map(|(_, w)| {
                let along = toward(w[1], w[0]);
                let mut side = [along[1], -along[0]];
                if side[0] * (q[0] - w[0][0]) + side[1] * (q[2] - w[0][2]) < 0.0 {
                    side = [-side[0], -side[1]];
                }
                side
            })
        } else {
            None
        };
        // The second Eel track casts down from just one body wrapper per turn.
        if st.eel_died.is_none()
            && st.paint_run.is_some()
            && let Some(e) = eel_now
        {
            let points = if body.is_empty() { &e.points } else { &body };
            let clock = look.w.f as i32;
            for t in st.t - step + 1..=st.t {
                if let Some(i) = track::body_index(clock + t)
                    && let Some(&p) = points.get(i + 1)
                    && let Some(paint) = &mut st.paint_run
                {
                    self.footprint(paint, t, p, track::EEL_RADIUS);
                }
            }
        }
        if let Some(side) = body_knock {
            st.eel_hurts(EEL_BODY_HIT, side, EEL_BODY_KNOCK, weight);
        }
        for (i, z) in look.fc.zones.iter().enumerate() {
            // A downed Scrapper's front hits on its level as the feet stand in it, and again while
            // they stay (`danger::SCRAPPER_DOWN_FRONT`). A way to a place outside it goes round it:
            // a route weighs a hard zone (`Forecast::risk`), and the mind's straight line to the
            // place is no way through it
            if z.name == danger::SCRAPPER_DOWN_FRONT {
                let t = st.t as f32;
                // Its own Scrapper killed in the mind, it hits no more
                let dead = killed_boss(look, st, crate::world::KIND_SCRAPPER).is_some_and(|at| {
                    flat(at, z.centre)
                        <= danger::SCRAPPER_FRONT_AHEAD + danger::SCRAPPER_FRONT_REACH
                });
                if dead
                    || st.routed_to.is_some_and(|d| !z.holds(d, 0.0))
                    || !z.holds(q, 0.0)
                    || (q[1] - z.centre[1]).abs() >= danger::SCRAPPER_FRONT_HIGH
                {
                    st.front_in = None;
                    continue;
                }
                let since = *st.front_in.get_or_insert(t);
                if t - since >= danger::SCRAPPER_FRONT_FIRST && t >= st.front_next {
                    st.front_next = t + danger::SCRAPPER_FRONT_EVERY;
                    // Not the zones' count, which a straight line's guess at a way gives back
                    // (`weighed`): the feet stand in it at the way's end
                    let takes = zone_takes(z, 0.0);
                    st.hp -= takes;
                    st.lost += takes;
                    st.cost += takes * weight;
                    st.front += takes;
                    st.foresight.hit(st.t, takes, FROM_ZONE, zone_id(z.name));
                }
                continue;
            }
            // A hard zone can still hurt for several frames.
            if st.paint_run.is_some()
                && matches!(z.name, "missile" | "bomb")
                && look.zone_live(st, i)
            {
                let at = (z.frames.ceil() as i32).max(1);
                if st.t - step < at && at <= st.t {
                    boss_paint::blast(self, st, at, z.centre, z.name);
                }
            }
            let bit = 1u64 << (i % 64);
            if !z.hard
                || st.hit & bit != 0
                // The moving ram is already in comers_come. The zone is for routing.
                || z.name == "scrapper"
                || z.name == danger::SCRAPPER_STANDING
                || (z.name == "maws")
                || !look.zone_live(st, i)
            {
                continue;
            }
            // A dying Eel's head as the look has it from its start ([`eel_dying_now`]), and not along its facing as the forecast's zones have it
            if z.name == "eel" && look.fc.eel.is_none() && st.eel_died.is_some() {
                continue;
            }
            // An Eel's head is after the feet in the mind, and its body counts once
            let head = look
                .fc
                .eel
                .as_ref()
                .is_some_and(|e| flat(z.centre, e.head()) < 0.1);
            // By its boxes its body is judged above, every point of it
            let body_point = look
                .fc
                .eel
                .as_ref()
                .is_some_and(|e| e.points.iter().skip(1).any(|p| flat(*p, z.centre) < 0.01));
            if z.name == "eel" && (st.eel_hit || head || body_point) {
                continue;
            }
            // A point of its body where the head's trail has it now, and touching whenever the feet are in it
            let moved = (z.name == "eel")
                .then(|| {
                    let e = look.fc.eel.as_ref()?;
                    let i = e.points.iter().position(|p| flat(*p, z.centre) < 0.01)?;
                    body.get(i).copied()
                })
                .flatten();
            let z = &match moved {
                Some(centre) => Zone { centre, ..*z },
                None => *z,
            };
            let due = if moved.is_some() {
                true
            } else if z.frames <= 0.0 && z.name == "flipper" {
                st.t - step == 0
            } else if z.frames <= 0.0 {
                st.t <= ZONE_NOW_FRAMES
            } else {
                z.frames <= st.t as f32 && z.frames > (st.t - step) as f32
            };
            // The moving body owns this hit, including a Charge or Fall already in the row.
            if z.name == "lid"
                && look
                    .fc
                    .zone_source(i)
                    .is_some_and(|key| st.bosses_at.iter().any(|b| b.key == key))
            {
                continue;
            }
            if due && z.name == "missile" && st.paint_run.is_none() && st.inked_n < MISSILES_KEPT {
                st.inked[st.inked_n] = z.centre;
                st.inked_n += 1;
            }
            if !due {
                continue;
            }
            // The missile's fixed landing stands in for the point of impact. Bring a bomb still in flight down to its ground.
            let blast_up = if z.name == "missile" {
                Some(z.centre[1] + MISSILE_BLAST_UP - q[1])
            } else if z.name == "bomb" {
                let c = z.centre;
                let ground = self
                    .nav
                    .as_ref()
                    .and_then(|n| n.grid.ground(c[0], c[1], c[2]))
                    .unwrap_or(c[1]);
                Some(ground.min(c[1]) - q[1])
            } else {
                None
            };
            let blast = |d| blast_up.map(|up| zone_takes(z, blast_gap(d, up)));
            // A Flipper-Flopper's strike comes up from the ground at its destination: feet high
            // over it are out of its reach
            let over_it = z.name == "flipper" && q[1] - z.centre[1] > FLIPPER_STRIKE_UP;
            if !over_it && z.name != "eel" {
                let inside = |d: f32| {
                    if let Some(takes) = blast(d) {
                        takes
                    } else if z.name == "bomb" || d <= z.radius {
                        zone_takes(z, d)
                    } else {
                        0.0
                    }
                };
                st.lands_beside(flat(z.centre, q), inside);
            }
            let blast = blast(flat(z.centre, q));
            if !over_it && blast.map_or_else(|| z.holds(q, 0.0), |takes| takes > 0.0) {
                st.hit |= bit;
                st.eel_hit |= z.name == "eel";
                // A Flipper's dive into a ring painted done in the mind puts it on its side and
                // splats nothing, by the share of the ring done as its kill counts it
                let undone = 1.0;
                let takes = blast.unwrap_or_else(|| zone_takes(z, flat(z.centre, q))) * undone;
                st.hp -= takes;
                st.lost += takes;
                st.cost += takes * weight;
                // What holds the feet already is no zone a way to elsewhere goes round: a straight
                // line out of it is as good as the map's
                if z.holds(look.w.pos(), 0.0) {
                    st.zones_here += takes;
                } else {
                    st.zone_hit(takes);
                }
                st.foresight.hit(st.t, takes, FROM_ZONE, zone_id(z.name));
            }
        }
        // What a Flyfish has yet to send: its place where the feet are as it is fixed
        let now = st.t as f32;
        // A launcher a bomb kills sends nothing after: the throw's worth is the salvo it saves too,
        // its blasts at the feet and the ink they leave
        let cups_dead = st.cups_dead;
        let mut k = 0;
        while k < st.missiles_n {
            if let Some((cup, leaves)) = st.missiles[k].from
                && cups_dead
                    .iter()
                    .flatten()
                    .chain(st.cup_flying.iter())
                    .any(|(at, dead)| flat(cup, *at) < LAUNCHER_SAME && *dead <= leaves)
            {
                st.missiles_n -= 1;
                st.missiles[k] = st.missiles[st.missiles_n];
                continue;
            }
            if st.missiles[k].place.is_none() && now >= st.missiles[k].fixes_at {
                st.missiles[k].place = Some(q);
            }
            if now >= st.missiles[k].lands_at {
                let place = st.missiles[k].place.unwrap_or(q);
                let hit = |off| missile_takes(blast_gap(off, place[1] + MISSILE_BLAST_UP - q[1]));
                let takes = hit(flat(place, q));
                st.lands_beside(flat(place, q), hit);
                if takes > 0.0 {
                    st.hp -= takes;
                    st.lost += takes;
                    st.cost += takes * weight;
                    st.zone_hit(takes);
                    st.foresight.hit(st.t, takes, FROM_ZONE, zone_id("missile"));
                }
                if st.paint_run.is_some() {
                    let at = st.missiles[k].lands_at.ceil() as i32;
                    boss_paint::blast(self, st, at, place, "missile");
                } else if st.inked_n < MISSILES_KEPT {
                    st.inked[st.inked_n] = place;
                    st.inked_n += 1;
                }
                st.missiles_n -= 1;
                st.missiles[k] = st.missiles[st.missiles_n];
            } else {
                k += 1;
            }
        }
        // Those of the run's own Steelheads burst by the same
        while let Some((place, at)) = st.thrown.iter().position(|b| st.t as f32 >= b.1).map(|k| {
            let b = st.thrown.swap_remove(k);
            (b.0, b.1)
        }) {
            if st.paint_run.is_some() {
                boss_paint::blast(self, st, at.ceil() as i32, place, "bomb");
            }
            let takes = {
                let takes = if self.behind(place, q) {
                    0.0
                } else {
                    bomb_blast_takes(place, q)
                };
                st.lands_beside(flat(place, q), |d| {
                    if takes > 0.0 || d <= 5.0 {
                        bomb_takes(blast_gap(d, place[1] - q[1]))
                    } else {
                        0.0
                    }
                });
                takes
            };
            st.hp -= takes;
            st.lost += takes;
            st.cost += takes * weight;
            st.zone_hit(takes);
            st.foresight.hit(st.t, takes, FROM_ZONE, zone_id("bomb"));
        }
    }

    /// What is left alive at a look's end costs in its race with the gun, HP: each lesser in the order it gets to the feet, by its way there (none
    /// up a wall, on a Fish Stick's top or past what it cannot cross), against the gun from where they stand at the measured shares with the
    /// tank they have, a few units of backing firing where the ground behind is ours and no grate; what the gun kills before it arrives costs
    /// the frames, what arrives first its bites until it dies
    fn race_after(&self, look: &Look, st: &State) -> (f32, f32) {
        let q = st.q;
        // The top the look began on, or any the feet are on at its end
        let on_top = self.top_under(q).is_some();
        // Backing firing, facing it at the held weapon's walk, as far as the ground behind goes:
        // walkable, no wall, no edge, no sea. Against what walks no faster than that it never
        // arrives while there is ground
        let walk = WALK_FIRING;
        let room = |from: [f32; 3]| -> f32 {
            let Some(nav) = self.nav.as_ref() else {
                return 0.0;
            };
            let back = toward(from, q);
            let mut at = q;
            let mut went = 0.0;
            while went < RACE_BACK_MOST
                && self.step_free(at, back, RACE_BACK_STEP, false)
                && nav.dry_ahead(at, back, RACE_BACK_STEP)
            {
                at = [
                    at[0] + back[0] * RACE_BACK_STEP,
                    at[1],
                    at[2] + back[1] * RACE_BACK_STEP,
                ];
                went += RACE_BACK_STEP;
            }
            went
        };
        // What the backing gives in frames before it gets there, for a walker of a speed starting so far out of its reach
        let backed = |gap: f32, speed: f32, room: f32| -> f32 {
            let backing = room / walk.max(0.01);
            let closes = speed - walk;
            if closes <= 0.0 || gap / closes > backing {
                // Never there while the ground lasts: after it, the gap it is at by then at its own speed
                backing + (gap - closes * backing).max(0.0) / speed.max(0.01)
            } else {
                gap / closes
            }
        };
        let arrives = |c: &Comer| -> Option<f32> {
            // By the game's own way to the feet where its tables are loaded, whatever the level: a long way is a late arrival, not none
            let w = look.w;
            let table = crate::navtable::loaded(w.stage).and_then(|t| {
                let rules = crate::navtable::Rules::of(c.kind)?;
                t.way(c.pos, q, w.tide, rules)
            });
            match table {
                Some(way) => Some(backed(
                    (way.length - c.reach).max(0.0),
                    c.speed,
                    room(c.pos),
                )),
                None => {
                    let level = (c.pos[1] - q[1]).abs() <= BITE_HIGH || c.ramp || c.rising;
                    if !level {
                        return None;
                    }
                    Some(
                        c.rest.max(0.0)
                            + backed((flat(c.pos, q) - c.reach).max(0.0), c.speed, room(c.pos)),
                    )
                }
            }
        };
        let mut coming: Vec<(f32, &Comer)> = st
            .comers
            .iter()
            .filter(|c| c.hp.is_finite() && c.hp > 0.0 && c.kind != crate::world::KIND_EEL)
            // Judged, a modelled lesser is the way out's ([`Brain::way_out`])
            .filter(|c| !(c.exact))
            .filter_map(|c| {
                if on_top {
                    return None;
                }
                // Never in by the race's end however the ground goes: the game's way is no shorter than the straight line to where it ends,
                // which is within `FACE_NEAR` of the feet, and backing only makes the arrival later, so neither the way nor the room is
                // worked out (a frame to spare for the sums' rounding)
                let soonest = (flat(c.pos, q) - crate::navtable::FACE_NEAR - c.reach).max(0.0)
                    / c.speed.max(0.01);
                if soonest >= RACE_LOOK + 1.0 {
                    return None;
                }
                let key = [
                    c.pos[0],
                    c.pos[1],
                    c.pos[2],
                    q[0],
                    q[1],
                    q[2],
                    c.speed,
                    c.reach,
                    c.rest,
                    f32::from(c.kind),
                    f32::from(u8::from(c.ramp) | u8::from(c.rising) << 1),
                    f32::from(look.w.tide),
                ]
                .map(f32::to_bits);
                let kept = self.races_now.borrow().get(&key).copied();
                let t = match kept {
                    Some(t) => t,
                    None => {
                        let t = arrives(c);
                        self.races_now.borrow_mut().insert(key, t);
                        t
                    }
                }?;
                (t < RACE_LOOK).then_some((t, c))
            })
            .collect();
        coming.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut gun_at = 0.0f32;
        let mut ink = st.ink;
        let (mut bitten, mut frames) = (0.0, 0.0);
        for (arrives, c) in coming {
            let d = flat(c.pos, q);
            // The gun on it once it is in the gun's reach, its share as it comes from there to its own reach
            let reach = gun_reach_to(q, c.pos, c.kind);
            let in_reach = arrives - (reach - c.reach).max(0.0) / c.speed.max(0.01);
            gun_at = gun_at.max(in_reach.max(0.0));
            // Its share as it comes, frame by frame of its way from there to its own reach: the time each band takes at its speed
            let a_frame = gun::shot_damage() / gun::shot_frames();
            let from = d.min(reach);
            let span = (from - c.reach).max(0.0);
            let share = if span < 0.5 {
                share_on(c.kind, c.reach)
            } else {
                let steps = (span / RACE_STEP).ceil() as usize;
                (0..steps)
                    .map(|k| share_on(c.kind, from - (k as f32 + 0.5) * span / steps as f32))
                    .sum::<f32>()
                    / steps as f32
            };
            let shots = c.hp / gun::shot_damage();
            if ink < shots * gun::shot_ink() {
                // No ink for it: it bites until the feet are away, a bite
                bitten += c.bite;
                continue;
            }
            ink -= shots * gun::shot_ink();
            let kill = c.hp / (a_frame * share);
            let done = gun_at + kill;
            // Its bite lands its wind-up after it gets there, and only then: what dies meanwhile
            // bites nothing
            if done <= arrives + c.windup {
                frames += kill;
                gun_at = done;
            } else {
                // There first: the rest at the feet, at the share there, a bite each wind-up meanwhile
                let left = c.hp - a_frame * share * (arrives + c.windup - gun_at).max(0.0);
                let at_feet = left.max(0.0) / (a_frame * share_on(c.kind, c.reach));
                let bites = 1.0 + (at_feet / c.windup.max(RACE_BITE_EVERY)).floor();
                bitten += bites * c.bite;
                frames += (arrives - gun_at).max(0.0);
                gun_at = arrives.max(gun_at) + at_feet;
            }
        }
        (bitten, frames)
    }

    /// What a plan gains by what follows the feet, brought nearer the basket by its end: its kill's
    /// eggs fall where it dies, and the carry from there is what is saved
    fn brought_home(&self, look: &Look, st: &State) -> f32 {
        let Some(basket) = look.w.basket else {
            return 0.0;
        };
        let q = st.q;
        let worth = |off: f32| (1.0 - off.min(WORTH_OFF) / WORTH_OFF).max(0.0);
        look.w
            .foes
            .iter()
            .filter(|s| s.alive())
            .filter_map(|s| crate::schedule::follower(s).map(|f| (s, f)))
            .map(|(s, (comes, stand, eggs))| {
                let gap = (flat(s.pos, q) - stand).max(0.0);
                let to = toward(s.pos, q);
                let went = (comes * st.t as f32).min(gap);
                let end = [s.pos[0] + to[0] * went, s.pos[1], s.pos[2] + to[1] * went];
                EGG_VALUE
                    * eggs
                    * HOME_EGG_SHARE
                    * (worth(flat(end, basket)) - worth(flat(s.pos, basket)))
            })
            .sum()
    }

    /// What the gun did to a boss in a look, in the sum's units: a kill's eggs, and for what is not done yet its share of them, by when they are
    /// banked
    fn boss_worth(&self, look: &Look, st: &State) -> f32 {
        let Some(b) = st.boss else { return 0.0 };
        let q = st.q;
        let done = b.done_by(st);
        let at = st.boss_dead.unwrap_or(st.t) as f32;
        // A stopped Scrapper's front follows the feet until it goes down: its window is of use only if its rear, facing away from where
        // the feet were then, has ground behind it for a stand (the stop's own sum: `tactics`, `SCRAPPER_STOP_BUYS`)
        let usable = match (
            self.nav.as_ref(),
            look.w.foes.iter().find(|s| s.key() == b.key),
        ) {
            (Some(nav), Some(s))
                if s.raw.kind == crate::world::KIND_SCRAPPER
                    && s.raw.behaviour_state == crate::tactics::SCRAPPER_STOPPED
                    && !crate::stands::rear_has_ground(nav, s.pos, st.boss_dead_q.unwrap_or(q)) =>
            {
                crate::tactics::SCRAPPER_STOP_BUYS
            }
            _ => 1.0,
        };
        EGG_VALUE
            * usable
            * b.worth
            * done
            * st.boss_sure
            * banked_by_the_end(look.w, b.at, at + b.frames * (1.0 - done), BOSS_EGGS)
            * fade_home(look.w, b.at, at)
    }

    /// Whether the feet have a way out from where a look ends, past its horizon: of the ways on
    /// from there by the ground (the farthest place of each eighth round it, the
    /// [`ESCAPE_WAYS`] of them farthest from the head, the step stand's top and foot, and staying),
    /// one along which the look's own Eel head, stepped on by the look's own rules
    /// ([`Brain::comers_come`]: its mesh search, its height, its contact boxes), never takes the HP
    /// left for `frames` more, each stretch at its ground's pace
    fn way_out(&self, look: &Look, st: &State, frames: u32) -> Option<u32> {
        let nav = self.nav.as_ref()?;
        let t0 = std::time::Instant::now();
        let r = self.way_out_by(look, st, frames, nav);
        let ns = t0.elapsed().as_nanos() as u64;
        escape_cost(4, ns);
        if ESCAPE_MID.with(|m| m.get()) {
            escape_cost(8, ns);
            escape_cost(9, 1);
        }
        if !st.comers.iter().any(|c| c.kind == crate::world::KIND_EEL) {
            escape_cost(11, ns);
            escape_cost(12, 1);
        }
        r
    }

    /// [`Brain::way_out`] on its ground
    fn way_out_by(
        &self,
        look: &Look,
        st: &State,
        frames: u32,
        nav: &crate::nav::Nav,
    ) -> Option<u32> {
        escape_cost(0, 1);
        // What goes after the feet in it: an Eel's head, and judged the modelled lessers near the end as well
        let mut after: Vec<&Comer> = st.comers.iter().filter(|c| escape_after(c, st.q)).collect();
        after.sort_by(|a, b| flat(a.pos, st.q).total_cmp(&flat(b.pos, st.q)));
        after.truncate(ESCAPE_AFTER_MOST);
        if after.is_empty() {
            return None;
        }
        // Judged, only as far as the look can be trusted: up to the age the envelope of what is in it passes the reach that decides its
        // bite ([`trusted_until`]); past that it says nothing, and nothing it would say counts against the look
        let whole = WAY_OUT_WHOLE.with(|w| w.get());
        let frames = if !whole {
            let until = after
                .iter()
                .map(|c| trusted_until(c.kind))
                .fold(f32::INFINITY, f32::min);
            let left = (until - st.t as f32).floor().max(0.0);
            if left < 1.0 {
                escape_cost(13, 1);
                return None;
            }
            frames.min(left as u32)
        } else {
            frames
        };
        let cells = after.iter().fold(0i32, |k, c| {
            k.wrapping_mul(31).wrapping_add(
                ((c.pos[0] / 2.0).floor() as i32) * 1000 + (c.pos[2] / 2.0).floor() as i32,
            )
        });
        let f = look.w.f;
        let key = [
            (st.q[0] / 2.0).floor() as i32,
            (st.q[2] / 2.0).floor() as i32,
            (st.q[1] * 2.0).round() as i32,
            cells,
            ((f as i64 + i64::from(st.t)) / 30) as i32,
            (st.hp / 250.0) as i32,
        ];
        {
            let mut kept = self.escaped.borrow_mut();
            if f.saturating_sub(kept.0) > ESCAPE_KEPT || f < kept.0 {
                *kept = (f, std::collections::HashMap::new());
            }
            if let Some(&known) = kept
                .1
                .get(&key)
                .filter(|_| !whole && st.paint_run.is_none())
            {
                escape_cost(1, 1);
                return known;
            }
        }
        // The ways: each eighth's farthest place by the flood, its way back to the feet
        let q = st.q;
        let ways = nav.ways_on(q, ESCAPE_FAR);
        let mut far: [Option<usize>; 8] = [None; 8];
        for (i, w) in ways.iter().enumerate() {
            if w.along < ESCAPE_LEAST {
                continue;
            }
            let a = (w.at[1] - q[2]).atan2(w.at[0] - q[0]);
            let k = (((a / core::f32::consts::FRAC_PI_4).round() as i32).rem_euclid(8)) as usize;
            if far[k].is_none_or(|j| ways[j].along < w.along) {
                far[k] = Some(i);
            }
        }
        let off_head = |e: [f32; 2]| {
            after
                .iter()
                .map(|c| (e[0] - c.pos[0]).hyp(e[1] - c.pos[2]))
                .fold(f32::INFINITY, f32::min)
        };
        let mut ends: Vec<usize> = far.into_iter().flatten().collect();
        ends.sort_by(|a, b| off_head(ways[*b].at).total_cmp(&off_head(ways[*a].at)));
        ends.truncate(ESCAPE_WAYS);
        let mut routes: Vec<Vec<[f32; 2]>> = Vec::new();
        for i in ends {
            let mut path = Vec::new();
            let mut at = i as u32;
            while at != u32::MAX {
                let w = &ways[at as usize];
                path.push(w.at);
                at = w.from;
            }
            path.reverse();
            routes.push(path);
        }
        if let Some(c) = self.eel_climb.as_ref() {
            routes.push(alloc::vec![[c.foot[0], c.foot[2]], [c.top[0], c.top[2]]]);
            routes.push(alloc::vec![[c.foot[0], c.foot[2]]]);
        }
        routes.push(Vec::new());
        let mut longest = Some(0);
        // Which of them lived the longest, the first of those that lived as long
        let mut longest_way: Option<(u32, usize)> = None;
        WAY_OUT_SEEN.with(|w| *w.borrow_mut() = (frames, None));
        for (k, r) in routes.iter().enumerate() {
            match self.escapes_by(look, st, r, frames) {
                None => {
                    longest = None;
                    WAY_OUT_SEEN.with(|w| w.borrow_mut().1 = Some(r.clone()));
                    break;
                }
                Some(t) => {
                    longest = longest.map(|l: u32| l.max(t));
                    if longest_way.is_none_or(|(lived, _)| t > lived) {
                        longest_way = Some((t, k));
                    }
                }
            }
        }
        if whole {
            let way = longest
                .and(longest_way)
                .map(|(lived, k)| (lived, routes[k].clone()));
            WAY_OUT_LONGEST.with(|w| *w.borrow_mut() = way);
        } else if st.paint_run.is_none() {
            self.escaped.borrow_mut().1.insert(key, longest);
        }
        longest
    }

    /// Whether the feet live along one way out for so many frames, the look's Eel head alone stepped after them ([`Brain::way_out`]):
    /// None where they do, else the frames they lived
    fn escapes_by(&self, look: &Look, st: &State, route: &[[f32; 2]], frames: u32) -> Option<u32> {
        self.escapes_by_with(look, st, route, frames, false)
    }

    /// [`Brain::escapes_by`], with `lazy` its lessers that cannot reach the feet left asleep
    fn escapes_by_with(
        &self,
        look: &Look,
        st: &State,
        route: &[[f32; 2]],
        frames: u32,
        lazy: bool,
    ) -> Option<u32> {
        self.escape_walk(look, st, route, frames, lazy)
            .and_then(|(lived, _)| lived)
    }

    /// [`Brain::escapes_by_with`] with the state it got to: none where there is no ground; else
    /// whether the feet lived (None) or the frames they did, and the run's state where it stopped
    /// (lived to its last frame, or where what comes could no longer close on them in the frames
    /// left, or dead there)
    fn escape_walk(
        &self,
        look: &Look,
        st: &State,
        route: &[[f32; 2]],
        frames: u32,
        lazy: bool,
    ) -> Option<(Option<u32>, State)> {
        let nav = self.nav.as_ref()?;
        escape_cost(2, 1);
        let mut s = st.clone();
        let from = st.q;
        let first_feet = st.feet_last;
        s.comers.retain(|c| escape_after(c, from));
        s.eel_replan = ESCAPE_REPLAN;
        let lazy = lazy && s.paint_run.is_none();
        let mut next = 0;
        let mut gone = 0;
        // Lazy: the lessers asleep, each with the frame it fell asleep at and the step it is to be
        // woken from, and the feet at each step so far, by which a lesser woken is stepped on to
        // now as it would have been
        let mut asleep: Vec<(Comer, i32, usize)> = Vec::new();
        let mut steps: Vec<([f32; 3], u32, i32)> = Vec::new();
        let water = crate::job::water_line(look.w.tide);
        while gone < frames {
            let dt = ESCAPE_STEP.min(frames - gone);
            // The feet on along the way at their ground's pace, as the drive's own hands go there
            let owner = self.run_owner(look, &s, s.q);
            // On bare ground a walk at the look's own pace: a shot's for its frames after the look's last, a walk's after ([`SHOT_WALK_FRAMES`])
            let walk = if s.shot_ago < SHOT_WALK_FRAMES {
                WALK_FIRING
            } else {
                WALK
            };
            let pace = match owner {
                Owner::Ours => STEER_SQUID_FULL,
                Owner::Enemy => {
                    if s.enemy_run == 0.0 {
                        s.enemy_fast = s.squid && s.speed >= ENEMY_RUN_FROM;
                    }
                    enemy_wade(s.enemy_run, s.enemy_fast)
                }
                // The run's chain, as in a look's move: a walk until the camera is round to the way ([`run_camera`])
                _ if s.ink > crate::brain::THUNDER_RUN_INK => {
                    let to = match route.get(next) {
                        Some(p) => Some([p[0], s.q[1], p[1]]),
                        None => s.comers.first().map(|c| {
                            let a = toward(c.pos, s.q);
                            [s.q[0] + a[0], s.q[1], s.q[2] + a[1]]
                        }),
                    };
                    match to.filter(|to| flat(*to, s.q) > 1e-3) {
                        Some(to) => {
                            let way = toward(s.q, to);
                            let on = run_camera(&mut s, way, dt as f32);
                            on * PAINT_SWIM + (1.0 - on) * walk
                        }
                        None => walk,
                    }
                }
                _ => walk,
            };
            // The feet's state for the pace of the next stretch, as a look's step keeps it ([`Brain::advance`]): no shot in a way out
            s.squid = owner == Owner::Ours;
            s.speed = pace;
            s.shot_ago += dt as f32;
            s.enemy_run = match owner {
                Owner::Enemy => s.enemy_run + dt as f32,
                _ => 0.0,
            };
            let mut left = pace * dt as f32;
            // Carried by a touch's knock, the way waiting; into the water it is the end ([`Brain::knocked_to`])
            if let Some((way, _)) = s.knock
                && s.knock_pace > 0.0
            {
                let len = s.knock_pace * (1.0 - EEL_KNOCK_DECAY.powi(dt as i32))
                    / (1.0 - EEL_KNOCK_DECAY);
                s.knock_pace *= EEL_KNOCK_DECAY.powi(dt as i32);
                let (q, drowned) = self.knocked_to(s.q, way, len);
                if drowned {
                    return Some((Some(gone), s));
                }
                s.q = q;
                if s.knock_pace < EEL_KNOCK_LEAST {
                    s.knock = None;
                }
                left = 0.0;
            }
            // Past the way's end, on straight away from the head, or the nearest of what comes, while the ground goes on (`Nav::dry_ahead`)
            let nearest = s
                .comers
                .iter()
                .min_by(|a, b| flat(a.pos, s.q).total_cmp(&flat(b.pos, s.q)));
            if next >= route.len()
                && !route.is_empty()
                && let Some(c) = nearest
            {
                let away = toward(c.pos, s.q);
                if nav.dry_ahead(s.q, away, left + 0.5) && self.step_free(s.q, away, left, false) {
                    s.q[0] += away[0] * left;
                    s.q[2] += away[1] * left;
                    s.q[1] = self.ground_under(s.q).unwrap_or(s.q[1]);
                }
                left = 0.0;
            }
            while left > 0.0 && next < route.len() {
                let p = route[next];
                let d = (p[0] - s.q[0]).hyp(p[1] - s.q[2]);
                let k = if d <= left {
                    left -= d;
                    next += 1;
                    1.0
                } else {
                    let k = left / d;
                    left = 0.0;
                    k
                };
                let (x, z) = (s.q[0] + (p[0] - s.q[0]) * k, s.q[2] + (p[1] - s.q[2]) * k);
                // This is a walk, with no jump or time spent climbing.
                if !self.stride_free(s.q, [x, s.q[1], z], false) {
                    next = route.len();
                    break;
                }
                let y = self.ground_under([x, s.q[1], z]).unwrap_or(s.q[1]);
                s.q = [x, y, z];
            }
            let start = s.t;
            s.t += dt as i32;
            if let Some(paint) = &mut s.paint_run {
                paint.land(s.t);
            }
            gone += dt;
            if lazy {
                // Who sleeps or wakes, by what it can reach by this step's end ([`escape_bound`]): one that may reach the feet is first
                // stepped on from when it fell asleep, the feet as they were then, and then goes on with the rest
                let mut k = 0;
                while k < asleep.len() {
                    let (c, t0, _) = &asleep[k];
                    if flat(c.pos, s.q) > escape_bound(c, water, s.t - t0) {
                        k += 1;
                        continue;
                    }
                    let (c, _, from_step) = asleep.swap_remove(k);
                    let mut one = s.clone();
                    one.comers = alloc::vec![c];
                    // From where the feet were as it fell asleep, for a lesser that meets them on
                    // each frame
                    one.feet_last = from_step.checked_sub(1).map_or(first_feet, |i| steps[i].0);
                    for &(q, dt, t) in &steps[from_step..] {
                        one.q = q;
                        one.t = t;
                        escape_cost(3, u64::from(dt));
                        self.comers_come(look, &mut one, dt as f32);
                    }
                    s.comers.extend(one.comers);
                }
                let mut k = 0;
                while k < s.comers.len() {
                    let c = &s.comers[k];
                    if escape_sleeps(c) && flat(c.pos, s.q) > escape_bound(c, water, dt as i32) {
                        asleep.push((s.comers.remove(k), start, steps.len()));
                    } else {
                        k += 1;
                    }
                }
                steps.push((s.q, dt, s.t));
            }
            escape_cost(3, u64::from(dt) * s.comers.len() as u64);
            self.comers_come(look, &mut s, dt as f32);
            if s.hp <= 0.0 {
                return Some((Some(gone), s));
            }
            // What its head cannot close at its walk in the frames left it does not close: the way lives (its box's reach and its pace
            // over flat ground, the rows' 1.05 of its walk, in hand)
            let left = (frames - gone) as f32;
            if s.comers.iter().all(|c| {
                if c.kind == crate::world::KIND_EEL {
                    flat(c.pos, s.q) - ESCAPE_HEAD_REACH > EEL_WALK * ESCAPE_HEAD_PACE * left
                } else {
                    flat(c.pos, s.q) - c.reach - REACHED > c.speed * ESCAPE_HEAD_PACE * left
                }
            }) && asleep.iter().all(|(c, t0, _)| {
                flat(c.pos, s.q) > escape_bound(c, water, s.t - t0 + (frames - gone) as i32)
            }) {
                return Some((None, s));
            }
        }
        Some((None, s))
    }

    /// What the place a plan ends at is worth, in the sum's units: further from the basket is further for the eggs yet to come, and the ground
    /// there being ours is speed and a tank
    fn place_worth(&self, look: &Look, st: &State) -> f32 {
        let q = st.q;
        let mut worth = -PLACE_FAR * look.w.basket.map_or(0.0, |b| flat(q, b));
        // A grate: no ink to swim or fill the tank, every way off it at a walk, and what walks
        // after the feet comes from both ends; what the tank has is all there is till the feet are
        // off it
        let grate = self
            .nav
            .as_ref()
            .is_some_and(|n| !n.grid.takes_ink(q[0], q[1], q[2], n.water));
        if grate {
            let after = st
                .comers
                .iter()
                .filter(|c| c.hp.is_finite() && flat(c.pos, q) < PLACE_GRATE_NEAR)
                .count() as f32;
            worth -= PLACE_GRATE
                + PLACE_GRATE_INK * (1.0 - st.ink).clamp(0.0, 1.0)
                + PLACE_GRATE_AFTER * after;
        }
        worth
    }

    /// What a plan has come to
    fn outcome(&self, look: &Look, st: &State, then: [Then; 2]) -> Outcome {
        let q = st.q;
        // HP counts only as the risk of death it brings, a death as the eggs the rest of the job
        // would bank; a knock into the sea or off a top is a death's share already. Every share of
        // a death the look comes to is a chance of its own, and a look dies once: knocks, its
        // death, a dead end, the odds of the HP it ends at
        let mut spared = st.spared;
        let knocks = look.dead * (1.0 - spared);
        let mut danger = knocks;
        let mut terms = Terms { ..Terms::default() };
        if let Some(axis) = look.column
            && (flat(axis, q) >= COLUMN_ON_TOP || q[1] < axis[1] + PILLAR_TOP - COLUMN_UNDER)
        {
            danger += COLUMN_LEFT + COLUMN_EGG_LEFT * look.eggs_up as f32;
            terms.column = COLUMN_LEFT + COLUMN_EGG_LEFT * look.eggs_up as f32;
        }
        terms.banked = EGG_VALUE * st.banked_worth;
        terms.lessers = st.killed;
        terms.place = self.place_worth(look, st);
        terms.home = self.brought_home(look, st);
        let mut worth_of_eggs = terms.banked + terms.lessers + terms.place + terms.home;
        // A ring's kill, if its share is past the game's mark by its dive: what is left of the hold
        // after the look painted at the rate the look ended at, so a move that keeps the gun on it
        // to the end counts it and one that leaves it does not; for as long as the tank the look
        // ends with pays for it, so that a move painting it dry counts no more than its ink
        if let Some(r) = self.ring_kill {
            let left = (r.dive_in - st.t as f32).max(0.0);
            let paid = st.ink.max(0.0) / (gun::shot_ink() / gun::shot_frames()).max(1e-6);
            let still = if st.ring_on && st.ink >= INK_FLOOR {
                crate::tactics::RING_SHARE_A_FRAME
                    * crate::tactics::ring_rate_from(st.q[1], r.centre[1])
                    * left.min(paid)
            } else {
                0.0
            };
            let likely = ring_done_share(st.ring_share + still);
            terms.ring = EGG_VALUE * r.worth * likely * fade_home(look.w, r.centre, r.dive_in);
            worth_of_eggs += terms.ring;
        }
        // A bite lived through whose knock the look does not run is unknown from its frame, and
        // unknown fails survival
        let defer = ESCAPE_DEFER.with(|d| d.get());
        let mut deferred = false;
        // A death in the look past the age it is trusted to for what is in it says nothing either ([`trusted_until`])
        let trusted_place = st
            .comers
            .iter()
            .filter(|c| c.exact || c.kind == crate::world::KIND_EEL)
            .map(|c| trusted_until(c.kind))
            .fold(f32::INFINITY, f32::min);
        // And as far as a death foreseen comes true more often than not ([`TRUST_DEATH_TO`])
        let trusted = trusted_place.max(TRUST_DEATH_TO);
        let dies_at = match (st.dead_at, st.unknown_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
        .filter(|t| (*t as f32) <= trusted)
        .or_else(|| {
            if defer {
                deferred = true;
                return None;
            }
            let eel_killed = st.boss_dead.is_some()
                && st.boss.is_some_and(|b| {
                    look.w
                        .foes
                        .iter()
                        .any(|s| s.key() == b.key && s.raw.kind == crate::world::KIND_EEL)
                });
            let lived = if eel_killed {
                let mut end = st.clone();
                end.comers.retain(|c| c.kind != crate::world::KIND_EEL);
                self.way_out(look, &end, escape_frames(&end))
            } else {
                self.way_out(look, st, escape_frames(st))
            };
            lived.map(|l| st.t + l as i32)
        });
        // Judged, a look that ends with no bite left in its HP, from the modelled threats within
        // [`ESCAPE_LESSERS_NEAR`] of its end, the largest bite of them, dies at its end. Deferred,
        // what dying at the latest the way out allows would come to: its danger, which is the same
        // whenever it dies, and its worth at the most
        let dying = deferred.then(|| {
            let dead = death_part(&mut spared.clone(), look.dead, st.sure);
            (
                terms.banked + JUDGE_LIVED * (st.t + escape_frames(st) as i32) as f32,
                danger + dead,
            )
        });
        match dies_at {
            Some(t) => {
                // The whole of a death, whenever it comes, and nothing else of the look but what it banked first; among looks that die, the
                // one that lives longer
                terms.dead = death_part(&mut spared, look.dead, st.sure);
                danger += terms.dead;
                // Past the age its places are trusted to, its frame is not (it comes true, but not at its own frame): every such death at
                // that age, told apart by what else the look has
                let t = if (t as f32) > trusted_place {
                    trusted_place as i32
                } else {
                    t
                };
                terms.lived = JUDGE_LIVED * t as f32;
                worth_of_eggs = terms.banked + terms.lived;
            }
            None => {
                // A tank short at the end is no egg of its own: what the plan's next task needs of
                // it is counted there (`PlanFirst::ink_by`), and it kept the feet filling up with
                // the eggs of a kill lying there What is left to deal with after the look: its race
                // with the gun from where the feet are, its bites HP still to lose
                let (bitten, frames) = self.race_after(look, st);
                danger += frames * RACE_FRAME;
                // The HP at the end, and what is still to bite, as the measured odds of a death: what it adds to the odds now. Judged, the HP
                // the modelled actors took is no odds: the way out at what they left has had its say
                let hp_now = look.w.me.hp as f32;
                let hp_end = (st.hp + st.lost_modelled - bitten).max(0.0);
                // A race that bites them to nothing is a death after the look, not the odds of HP that low (`death_odds` stops at 200 HP, a
                // seventh of a death)
                let odds = if look.salvo {
                    salvo_death_odds
                } else {
                    death_odds
                };
                let odds_end = if bitten > 0.0 && hp_end <= 0.0 {
                    DEAD_LATER
                } else {
                    odds(hp_end)
                };
                // And at the high hazard levels the lessers' and an Eel's bites lived through in it, as measured of looks that lived
                // ([`BITE_DIES_HIGH`], [`EEL_BITE_DIES_HIGH`])
                let odds_share = (odds_end - odds(hp_now)).max(0.0);
                let share = 1.0 - (1.0 - odds_share) * st.bitten_spared;
                terms.odds = death_part(&mut spared, look.dead, share);
                danger += terms.odds;
                // What the gun did to a boss: a kill's eggs, and for what is not done yet its share of them
                terms.boss = self.boss_worth(look, st);
                worth_of_eggs += terms.boss;
                // And when the plan's first task gets done, as it goes from here
                if let Some(plan) = &look.plan {
                    // From the move's end by the ground's own ways and speeds to the task's place,
                    // the same way for every move; an egg got in the look was got then, and no way
                    // back to where it lay And with the feet at its place since a frame of the look
                    // and still there, from then: a window open meanwhile is had in it, and counted
                    // from the look's end it was past A kill counts so only where the look's gun
                    // was on it: a stand there with the gun on what comes did none of it, and from
                    // the look's end is when it is to begin
                    let gun_on_kill =
                        matches!((plan.kills(), st.boss), (Some(key), Some(b)) if b.key == key);
                    // A kill no look's gun can have, no move's shot on its boss and the boss not in
                    // reach from where the feet are now ([`Brain::bosses_in_reach`]), is had by the
                    // hands once there, as its own tactic fires from its place: from when the feet
                    // got there and stayed, put off by the frames the gun fired at something else
                    // meanwhile, and no longer from the look's end alone, where a look that got
                    // there early and waited was done as late as one that only just came, and one
                    // gone on past it later still
                    let far_kill = !look.plan_kill_shot
                        && plan
                            .kills()
                            .is_some_and(|key| look.boss.is_none_or(|b| b.key != key));
                    let stayed = st
                        .plan_there
                        .filter(|_| plan.kills().is_none() || gun_on_kill || far_kill)
                        .map(|t| t as f32 + if far_kill { st.plan_busy } else { 0.0 });
                    let there = match st.plan_fetched.map(|t| t as f32).or(stayed) {
                        Some(t) => t,
                        None => {
                            st.t as f32
                                + self.to_plan(q).unwrap_or(flat(q, plan.place) / SWIM)
                                + plan.climb_from(q)
                        }
                    };
                    // Short of the ink it takes by when it takes it, it comes to that much less:
                    // what is spent on what comes now is not there then, what fills meanwhile is
                    let short = plan.ink_by().map_or(0.0, |(need, by)| {
                        let fills = (by - st.t as f32).max(0.0) * TANK_FILLS * INK_FILLS_SHARE;
                        ((need - (st.ink + fills).min(1.0)) / need).clamp(0.0, 1.0)
                    });
                    // A kill goes when the gun is on it, from there or from here, and what it has done of it already has been counted
                    let (gun_to, left) = match (plan.kills(), st.boss) {
                        (Some(key), Some(b)) if b.key == key => (0.0, 1.0 - b.done_by(st)),
                        (Some(_), _) => (GUN_TO_TASK, 1.0),
                        _ => (0.0, 1.0),
                    };
                    // The plan's own kill the gun was on: done when it fell, or, with its window
                    // still open as the look leaves it, by the shots it has left from when the feet
                    // are where they tell
                    let kill_done = match (plan.kills(), st.boss) {
                        (Some(key), Some(b)) if b.key == key => match st.boss_dead {
                            Some(t) => Some(t as f32),
                            None if b.kept_by_hits.is_some() => {
                                if b.tells_from(q) && (st.t as f32) < b.until {
                                    Some(st.t as f32 + st.boss_left.max(0.0))
                                } else {
                                    plan.done_kept(
                                        there + gun_to,
                                        b.until,
                                        b.frames - st.boss_left.max(0.0),
                                    )
                                }
                            }
                            // A kill the look's gun has under way, its window still open, goes on
                            // from where the feet end: done when the shots it has left are, from
                            // back in reach, or by the plan's own model from its place if that is
                            // sooner, and not only by that model, which has the feet go to the
                            // plan's place and do the whole of it from there
                            None if st.boss_left < b.frames && (st.t as f32) < b.until => {
                                let back = if b.tells_from(q) {
                                    0.0
                                } else {
                                    (flat(q, b.at) - gun::reach() - b.radius).max(0.0) / SWIM
                                };
                                let by_plan = plan.done(there + gun_to).max(0.0)
                                    - (b.frames - st.boss_left.max(0.0)).max(0.0);
                                Some(
                                    (st.t as f32 + back + st.boss_left.max(0.0))
                                        .min(by_plan.max(st.t as f32)),
                                )
                            }
                            // One launcher of two killed in the look: the other's throw from where
                            // the first went, the feet back there and the tank back to a bomb's
                            // after its lock, a flight on, while the window lasts; past it, the
                            // plan's next cycle
                            None if st.bombs > 0 && b.second.is_some() => {
                                let from = b.bomb_from.map_or(q, |f| f.0);
                                let back = if b.second.is_some_and(|c| bomb_reaches(q, c)) {
                                    0.0
                                } else {
                                    flat(q, from) / SWIM
                                };
                                let tank = (st.ink_locked - st.t as f32).max(0.0)
                                    + (BOMB_INK - st.ink).max(0.0) / TANK_FILLS;
                                let release = st.t as f32 + back.max(tank) + BOMB_HOLD;
                                (release + BOMB_FLIES <= b.until).then_some(release + BOMB_FLIES)
                            }
                            None => None,
                        },
                        _ => None,
                    };
                    // A Maws comes up under the feet wherever they are: its kill is done as it
                    // comes up in the look with a bomb for it, and its eggs come down there, or
                    // where the feet end; one met far off pays the carries home
                    let to_feet = plan.comes_to_feet();
                    let up = st.maws_up.filter(|_| to_feet);
                    let done = match up {
                        Some((t, _, true)) => t as f32 + MAWS_BOMB_KILLS,
                        _ => kill_done.unwrap_or_else(|| plan.done(there + gun_to).max(0.0)),
                    };
                    let drops = match up {
                        Some((_, at, _)) => at,
                        None if to_feet => q,
                        None => plan.drops_at(),
                    };
                    let carried = if to_feet {
                        look.w.basket.map_or(0.0, |b| flat(drops, b) / CARRY)
                    } else {
                        0.0
                    };
                    let eggs = if plan.kills().is_some() {
                        BOSS_EGGS
                    } else {
                        1.0
                    };
                    terms.plan = EGG_VALUE
                        * plan.worth
                        * left
                        * (1.0 - short)
                        * banked_by_the_end(look.w, plan.place, done, eggs)
                        * if plan.kills().is_some() {
                            fade_home(look.w, drops, done)
                        } else {
                            (-done / PLAN_FADES).exp()
                        };
                    worth_of_eggs += terms.plan;
                    // And every frame it is done later puts the whole plan off: the plan's own price of a delay, from a sound done time (the
                    // ground's ways from the move's end, the kill by the plan's own model), with what the gun did of its kill brought forward
                    let done_all = carried
                        + match (plan.kills(), st.boss) {
                            _ if kill_done.is_some() => done,
                            (Some(key), Some(b)) if b.key == key => {
                                done - (b.frames - st.boss_left.max(0.0)).max(0.0)
                            }
                            _ => done,
                        };
                    // Against when it gets done going for it from here now: the delay the move
                    // makes, and not the whole time to it, which a look bitten to death pays none
                    // of, so that every move's best was its death; and never more than a death
                    terms.after = (-EGG_VALUE
                        * plan.delay_price
                        * (done_all.max(st.t as f32) - look.plan_done_now))
                        .max(-look.dead);
                    terms.done = done_all;
                    worth_of_eggs += terms.after;
                }
                // An egg got nearer home is worth something, one got to too
                let worth = |off: f32| (1.0 - off.min(WORTH_OFF) / WORTH_OFF).max(0.0);
                if st.holding {
                    let off = look.w.basket.map_or(WORTH_OFF, |b| flat(q, b));
                    terms.egg = EGG_VALUE
                        * HELD_WORTH
                        * worth(off)
                        * banked_by_the_end(look.w, q, st.t as f32, 1.0);
                    worth_of_eggs += terms.egg;
                } else if let Some((off, e)) = look
                    .eggs
                    .iter()
                    .enumerate()
                    .filter(|(k, e)| st.taken & (1 << k) == 0 && self.egg_for(**e, q))
                    .map(|(_, e)| (flat(*e, q), *e))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                {
                    terms.egg = EGG_VALUE
                        * LYING_WORTH
                        * worth(off)
                        * banked_by_the_end(look.w, e, st.t as f32 + off / SWIM, 1.0);
                    worth_of_eggs += terms.egg;
                }
            }
        }
        let worth_matched = worth_of_eggs;
        // Away from home where the first stage ends while a Maws comes
        if let Some(home) = look.maws_home {
            let at = if st.foresight.stage > 0 {
                let f = st.foresight.feet[0];
                [f[0], q[1], f[1]]
            } else {
                q
            };
            terms.maws = -MAWS_AWAY * (flat(at, home) - MAWS_HOME).max(0.0);
            worth_of_eggs += terms.maws;
        }
        // Out of a firing Flyfish's bomb reach where the first stage ends (or where a look cut short ends)
        if let Some((cup, _, far)) = look.ring {
            let at = if st.foresight.stage > 0 {
                let f = st.foresight.feet[0];
                [f[0], q[1], f[1]]
            } else {
                q
            };
            terms.flyfish = -RING_OFF * (flat(at, cup) - far).max(0.0);
            worth_of_eggs += terms.flyfish;
        }
        let parts = [
            ("bites", st.bites),
            ("zones", st.zones),
            ("zones here", st.zones_here),
            ("zones there", st.zones_there),
            ("front", st.front),
            ("ink", st.ink_lost),
            ("ink there", st.ink_there),
            ("beam", st.beam),
            ("fish", st.fish),
            ("water", if st.water { st.lost } else { 0.0 }),
        ];
        let cause = parts
            .iter()
            .filter(|c| c.1 > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or("nothing", |c| c.0);
        Outcome {
            score: worth_of_eggs - danger,
            terms,
            danger,
            no_way_out: dies_at.is_some(),
            dies: 1.0 - spared,
            lost: st.lost.min(look.w.me.hp.max(1) as f32),
            dead_at: st.dead_at,
            dies_at,
            deferred: dying.map(|(worth, dying_danger)| {
                let after = worth_of_eggs - worth_matched;
                (
                    (worth_of_eggs - danger).max(worth + after - dying_danger),
                    danger.min(dying_danger),
                )
            }),
            cause,
            to_zones: st.zones + st.ink_lost,
            banked: st.banked,
            then,
            foresight: st.foresight,
            gun_first: st.gun_first,
            squid_first: st.squid_first,
            back_from_boss: st.back_from_boss,
        }
    }

    /// The next frame's sums read on their own, with nothing of the frames before
    pub fn forget_sums(&self) {
        self.sums.borrow_mut().clear();
    }

    /// The best plan that starts with a move: its first stage, the best two ways on from there, the best way on from each
    fn plan_from(&self, look: &Look, first: &Move) -> Outcome {
        let mut held = self.plan_held(look, first, Gun::Held);
        held.score -= self.switch_price(look, &held);
        // A move made for a boss's window with the gun held on a lesser is weighed with that hold
        // let go as well, the turn to the boss and any back in the mind's `acquire`, and the better
        // goes, the switch at its price
        let mut best = held;
        if matches!(first.gun, MoveGun::Boss(_)) && look.held.is_some_and(|(_, boss)| !boss) {
            let mut free = self.plan_held(look, first, Gun::Released);
            free.score -= self.switch_price(look, &free);
            let bitten = |o: &Outcome| {
                o.foresight.hits[..o.foresight.n]
                    .iter()
                    .filter(|h| h.kind != FROM_ZONE && h.kind != EEL_BODY_HIT)
                    .map(|h| h.takes)
                    .sum::<f32>()
            };
            // And no swing: the gun let go to the boss and back to a lesser within the first stage is the camera left and right again
            let swings = free.back_from_boss.is_some_and(|t| t <= GUN_SAYS_FOR);
            if free.score > best.score && bitten(&free) <= bitten(&best) && !swings {
                best = free;
            }
        }
        // And a move made for a boss's window whose gun still goes to a lesser first, held on it or
        // with it about to bite, with the gun on the boss whenever its shots tell, the better going
        // by the sum, the switch at its price: the gun's choice weighed by what each target is
        // worth, a kill by its eggs and its window, a lesser by what its bites take in the look
        if let MoveGun::Boss(b) = first.gun
            && b.bomb_from.is_none()
            && best.gun_first.is_some_and(|(key, _)| key != b.key)
        {
            let mut first_on = self.plan_held(look, first, Gun::BossFirst);
            first_on.score -= self.switch_price(look, &first_on);
            let swings = first_on.back_from_boss.is_some_and(|t| t <= GUN_SAYS_FOR);
            // By more than a sum's noise: within it the gun stays where the plan as it ranks put it, and the frames' looks do not take it from
            // one to the other (a downed Scrapper's rear 18 over the Chum 2.3 off first, backing alike, the test of a bite about to land)
            if first_on.score > best.score + SUM_NOISE && !swings {
                best = first_on;
            }
        }
        best
    }

    /// What a look's first target of the gun costs it against what the gun is on now ([`GUN_SWITCH`]): from a boss to a lesser or back, the
    /// one before still there to be hit and the one after not about to bite
    fn switch_price(&self, look: &Look, o: &Outcome) -> f32 {
        let (Some((held, held_boss)), Some((first, _))) = (look.held, o.gun_first) else {
            return 0.0;
        };
        if first == held {
            return 0.0;
        }
        let w = look.w;
        let Some(to) = w.foes.iter().find(|s| s.key() == first && s.alive()) else {
            return 0.0;
        };
        let to_boss = !crate::world::is_lesser(to.raw.kind);
        if to_boss == held_boss {
            return 0.0;
        }
        // What is held is still there to be hit: alive and in the gun's reach, a boss's weak point or a lesser's body
        let p = w.pos();
        let held_hittable = w
            .foes
            .iter()
            .any(|s| s.key() == held && s.alive() && in_gun_reach(p, s.pos, s.raw.kind));
        let about_to_bite = !to_boss
            && look
                .fc
                .chasers
                .iter()
                .any(|c| c.key == first && c.t_bite <= KILL_TAKES);
        if held_hittable && !about_to_bite {
            GUN_SWITCH
        } else {
            0.0
        }
    }

    /// A plan from a first move, the gun's hold on a lesser kept or let go, or on the move's boss
    /// first. An outcome settled: its way out run, if it was left for later
    fn settle(&self, look: &Look, o: &mut Outcome, st: &State, then: [Then; 2]) {
        if o.deferred.is_some() {
            let was = ESCAPE_DEFER.with(|d| d.replace(false));
            *o = self.outcome(look, st, then);
            ESCAPE_DEFER.with(|d| d.set(was));
        }
    }

    /// Of outcomes, the first with the highest `key`, settling them ([`Brain::settle`]) from the
    /// highest `bound` down while one left can tie or beat the best settled (`bound` at least `key`
    /// once settled, and no less than it before): what having settled them all would choose, ties
    /// to the first, as the plans' choice has it
    fn settled(
        &self,
        look: &Look,
        heard: &mut [Heard],
        bound: impl Fn(&Outcome) -> f32,
        key: impl Fn(&Outcome) -> f32,
    ) -> Option<usize> {
        let mut order: Vec<usize> = (0..heard.len()).collect();
        order.sort_by(|a, b| bound(&heard[*b].0).total_cmp(&bound(&heard[*a].0)));
        let mut best: Option<(f32, usize)> = None;
        for k in order {
            if best.is_some_and(|(v, _)| bound(&heard[k].0) < v) {
                break;
            }
            let (o, st, then) = &mut heard[k];
            if let Some(st) = st.take() {
                self.settle(look, o, &st, *then);
            }
            let v = key(o);
            if best.is_none_or(|(b, at)| v > b || (v == b && k < at)) {
                best = Some((v, k));
            }
        }
        best.map(|(_, k)| k)
    }

    fn plan_held(&self, look: &Look, first: &Move, gun: Gun) -> Outcome {
        let mut st = self.state_now(look);
        st.hold_released = gun != Gun::Held;
        st.boss_first = gun == Gun::BossFirst;
        // The gun on what comes goes to the boss in reach when none of that is, and on the boss to what comes when that is dead
        st.boss = match first.gun {
            MoveGun::Boss(b) => Some(b),
            MoveGun::Comers => look.boss,
            MoveGun::Silent
            | MoveGun::Elsewhere
            | MoveGun::Chain
            | MoveGun::Strip
            | MoveGun::Ring(..) => None,
        };
        st.boss_left = st.boss.map_or(0.0, |b| b.frames);
        // A bomb to throw: short of its ink, the swim meanwhile is a refill's, which outruns what walks (between a Flyfish's bombs:
        // `tactics::flyfish`'s swim on our ink in reach). Till it goes the gun is only for what bites before then ([`bites_before`])
        if st.boss.and_then(|b| b.bomb_from).is_some() {
            st.refilling = st.ink < BOMB_INK;
        }
        // A way by the map to where the feet are already is no way: its step would hold the gun
        // back a step, and a look that fires only from its second step says hold to the drive,
        // which then never fires
        if let Way::Over(to, frames) = first.way {
            if flat(st.q, to) > OVER_THERE || (st.q[1] - to[1]).abs() > OVER_THERE_HIGH {
                st.over = Some((st.q, 0.0, to, frames.max(1.0)));
            }
            st.wall_hold = (self.points.iter().any(|d| d.wall.is_some() && d.at == to)
                || self
                    .wall
                    .as_ref()
                    .and_then(|m| m.up.hold.map(|h| [m.up.face[0], h, m.up.face[2]]))
                    == Some(to))
            .then_some(to);
        }
        // A bomb's throw is seen through to its release before anything else goes on from it, and
        // no further: once it has gone the feet are free, and the later stages get out of what
        // lands as the drive does
        let (frames, step) = STAGES[0];
        let frames = st
            .boss
            .and_then(|b| b.bomb_from)
            .filter(|(_, release)| *release <= frames as f32 + BOMB_HELD_PAST)
            .map_or(frames, |(_, release)| {
                (release.ceil() as i32 + step).max(step)
            });
        self.advance(look, &mut st, first, frames, step, false);
        // So is what lands on the feet, for a move that keeps them in it: the next frame chooses it
        // again with its way on put off once more, so its later stages are no way out of it
        let still_in = |st: &State| {
            look.fc.zones.iter().any(|z| {
                z.name == "missile"
                    && z.holds(look.w.pos(), 0.0)
                    && z.holds(st.q, 0.0)
                    && z.frames > st.t as f32
                    && z.frames <= LANDS_ON_FEET_MOST
            })
        };
        if let Some(at) = look.lands_on_feet
            && st.dead_at.is_none()
            && st.bombs == 0
            && still_in(&st)
        {
            let more = (at.ceil() as i32 + step - st.t).max(0);
            self.advance(look, &mut st, first, more, step, false);
        }
        if st.dead_at.is_some() || st.t >= look.horizon {
            return self.outcome(look, &st, [Then::On; 2]);
        }
        let shoot = Move {
            way: Way::Stand,
            swim: false,
            gun: MoveGun::Comers,
            sheer: false,
            does_plan: false,
            ring: Ring::Held,
            then_over: None,
        };
        let eggs = Move {
            way: Way::Eggs,
            swim: true,
            gun: MoveGun::Silent,
            sheer: false,
            does_plan: false,
            ring: Ring::Held,
            then_over: None,
        };
        let any_eggs = st.holding || !look.eggs.is_empty();
        // A bomb's move goes on as a squid: once its throw has gone the feet swim off on our ink,
        // out of what lands on where they threw from and away from what comes, which a squid
        // outruns; till then a squid's stand or swim fills the tank
        let as_squid = st.boss.and_then(|b| b.bomb_from).map(|_| Move {
            swim: true,
            ..first.clone()
        });
        let first_on = as_squid.as_ref().unwrap_or(first);
        let go_on_with = |st: &mut State, then: Then, stage: (i32, i32)| match then {
            Then::On => self.advance(look, st, first_on, stage.0, stage.1, false),
            Then::Away => self.advance(look, st, first_on, stage.0, stage.1, true),
            Then::Shoot => self.advance(look, st, &shoot, stage.0, stage.1, false),
            Then::Eggs => self.advance(look, st, &eggs, stage.0, stage.1, false),
            Then::Plan => {
                let Some(plan) = look.plan.as_ref() else {
                    return;
                };
                // The gun on the plan's own kill where that is the boss in reach, else on what comes
                let gun = match (plan.kills(), look.boss) {
                    (Some(key), Some(b)) if b.key == key => MoveGun::Boss(b),
                    _ => MoveGun::Comers,
                };
                let mv = Move {
                    way: Way::To(plan.place, plan.near),
                    swim: true,
                    gun,
                    sheer: false,
                    does_plan: true,
                    ring: Ring::Held,
                    then_over: None,
                };
                self.advance(look, st, &mv, stage.0, stage.1, false)
            }
            Then::Refill => self.refill_stage(look, st, stage),
            Then::Boss => {
                let Some((at, frames, b)) = look.boss_point else {
                    return;
                };
                // The way there from where the feet are by now, as the flood's from where they were
                let from_start = dist(look.w.pos(), at).max(1.0);
                let frames = frames * dist(st.q, at) / from_start;
                if st.boss.is_none_or(|o| o.key != b.key) {
                    st.boss = Some(b);
                    st.boss_left = b.frames;
                }
                st.over = Some((st.q, 0.0, at, frames.max(1.0)));
                let mv = Move {
                    way: Way::Over(at, frames),
                    swim: true,
                    gun: MoveGun::Boss(b),
                    sheer: false,
                    does_plan: false,
                    ring: Ring::Held,
                    then_over: None,
                };
                self.advance(look, st, &mv, stage.0, stage.1, false)
            }
        };
        let go_on = |st: &mut State, then: Then, stage: (i32, i32)| {
            // A later stage's own way is no guess of the first move's
            st.on_the_way &= then == Then::On;
            st.later = true;
            if let Some(slot) = st.path.iter_mut().find(|p| p.is_none()) {
                *slot = Some((then, stage));
            }
            go_on_with(st, then, stage)
        };
        let to_a_boss = look.boss_point.is_some();
        let mut seconds: Vec<(Outcome, State, Then)> = Vec::with_capacity(4);
        let to_plan = look.plan.is_some();
        // After a bomb's throw, in the look or just before it (its ink still locked), a tank short
        // of a bomb's has our ink to go to, if there is any near
        let thrown = st.ink_locked > 0.0;
        let to_refill = thrown && st.ink < BOMB_INK && self.ours_near(look, &st).is_some();
        for then in [
            Then::On,
            Then::Away,
            Then::Shoot,
            Then::Eggs,
            Then::Boss,
            Then::Plan,
            Then::Refill,
        ] {
            if (then == Then::Eggs && !any_eggs)
                || (then == Then::Boss && !to_a_boss)
                || (then == Then::Plan && !to_plan)
                || (then == Then::Refill && !to_refill)
            {
                continue;
            }
            let mut next = st.clone();
            go_on(&mut next, then, STAGES[1]);
            ESCAPE_MID.with(|m| m.set(true));
            let was = ESCAPE_DEFER.with(|d| d.replace(true));
            let o = self.outcome(look, &next, [then, Then::On]);
            ESCAPE_DEFER.with(|d| d.set(was));
            ESCAPE_MID.with(|m| m.set(false));
            seconds.push((o, next, then));
        }
        // By their scores, settled from the highest bound down as far as the best [`PLANS_KEPT`] need ([`Outcome::deferred`])
        {
            let mut order: Vec<usize> = (0..seconds.len()).collect();
            order.sort_by(|a, b| hi(&seconds[*b].0).total_cmp(&hi(&seconds[*a].0)));
            let mut settled: Vec<f32> = Vec::new();
            for &k in &order {
                if settled.len() >= PLANS_KEPT {
                    let mut top = settled.clone();
                    top.sort_by(|a, b| b.total_cmp(a));
                    if hi(&seconds[k].0) < top[PLANS_KEPT - 1] {
                        break;
                    }
                }
                let (o, next, then) = &mut seconds[k];
                self.settle(look, o, next, [*then, Then::On]);
                settled.push(o.score);
            }
        }
        seconds.sort_by(|a, b| hi(&b.0).total_cmp(&hi(&a.0)));
        // The best so far, and the eggs, whose worth shows only once banked; and a move's own way
        // on from its place, whose worth shows only once it is up there
        let goes_on = first.then_over.is_some();
        let kept = seconds
            .iter()
            .enumerate()
            .filter(|(k, s)| {
                *k < PLANS_KEPT
                    || s.2 == Then::Eggs
                    || s.2 == Then::Boss
                    || s.2 == Then::Plan
                    || s.2 == Then::Refill
                    || (s.2 == Then::On && goes_on)
            })
            .map(|(_, s)| s);
        // What is heard, its state kept while its way out is left for later
        let mut heard: Vec<Heard> = Vec::new();
        for (o, second, then) in kept {
            if second.dead_at.is_some() || second.t >= look.horizon {
                heard.push((*o, o.deferred.map(|_| second.clone()), [*then, Then::On]));
                continue;
            }
            // A move for a boss from a place goes on at it to the end as well: got to its stand by
            // the second stage, its shots there are the move's own, and a stand with the gun on
            // what comes, the boss only with nothing else in reach, never had them
            let on_boss =
                matches!(first.gun, MoveGun::Boss(_)) && !matches!(first.way, Way::Along(_));
            let keeps_on = on_boss || goes_on;
            for last in [
                Then::On,
                Then::Away,
                Then::Shoot,
                Then::Eggs,
                Then::Boss,
                Then::Plan,
            ] {
                if (last == Then::On && !keeps_on)
                    || (last == Then::Eggs && !(second.holding || !look.eggs.is_empty()))
                    || (last == Then::Boss && !to_a_boss)
                    || (last == Then::Plan && !to_plan)
                {
                    continue;
                }
                let mut end = second.clone();
                let rest = (look.horizon - second.t).min(STAGES[2].0);
                go_on(&mut end, last, (rest, STAGES[2].1));
                let was = ESCAPE_DEFER.with(|d| d.replace(true));
                if end.dead_at.is_some() || end.t >= look.horizon {
                    let o = self.outcome(look, &end, [*then, last]);
                    ESCAPE_DEFER.with(|d| d.set(was));
                    heard.push((o, o.deferred.map(|_| end), [*then, last]));
                    continue;
                }
                // The last five seconds the best of standing with the gun on what comes, going on
                // to the plan's first task with it, and keeping away from what chases: what the
                // feet will be deciding then, not a choice made now
                let rest = look.horizon - end.t;
                let mut tails: Vec<Heard> = Vec::with_capacity(3);
                for on in [Then::Shoot, Then::Plan, Then::Away] {
                    if on == Then::Plan && !to_plan {
                        continue;
                    }
                    let mut more = end.clone();
                    go_on(&mut more, on, (rest, STAGES[3].1));
                    let o = self.outcome(look, &more, [*then, last]);
                    tails.push((o, o.deferred.map(|_| more), [*then, last]));
                }
                ESCAPE_DEFER.with(|d| d.set(was));
                let k = self
                    .settled(look, &mut tails, hi, |o| o.score)
                    .expect("standing is always tried");
                let (o, _, then) = tails.swap_remove(k);
                heard.push((o, None, then));
            }
        }
        let guess = matches!(first.way, Way::To(..));
        let weighed = |o: &Outcome| o.danger - if guess { o.to_zones } else { 0.0 };
        let lo = |o: &Outcome| {
            o.deferred
                .map_or(weighed(o), |d| d.1 - if guess { o.to_zones } else { 0.0 })
        };
        let best = self.settled(look, &mut heard, hi, |o| o.score);
        let safest = self.settled(look, &mut heard, |o| -lo(o), |o| -weighed(o));
        let best = best.map(|k| heard[k].0);
        let safest = safest.map(|k| heard[k].0);
        let mut o = best.unwrap_or_else(|| self.outcome(look, &st, [Then::On; 2]));
        if let Some(safe) = safest {
            o.danger = safe.danger;
            o.no_way_out = safe.no_way_out;
            o.dies = safe.dies;
            o.to_zones = safe.to_zones;
        }
        o
    }

    /// The move a proposal's feet are, if it can be looked at
    fn move_of(&self, p: &Proposal, w: &World) -> Option<Move> {
        // The path the feet are on, for the running task's proposal and for one that goes where it
        // goes: else a fetch that lost the run to the egg move, both for the same egg, was looked
        // at in a straight line, stopped under the step north of the basket, and never won again
        let same_goal = match (&p.feet, &self.path_goal) {
            (Feet::To(q, _), Some(Feet::To(g, _))) => dist(*q, *g) <= SAME_GOAL,
            _ => false,
        };
        let running = (p.name == self.task || same_goal) && !self.path.is_empty();
        let path = || Way::Path(self.path.clone());
        let on_a_column = self.column_under(w).is_some();
        let way = match p.feet {
            // An egg's way home, a throw from where it can
            _ if p.name == "carry" => Way::Eggs,
            Feet::Stay => Way::Stand,
            // Over a Fish Stick's top the stick is a step or two, to a rim or an egg, and not a way off it
            Feet::Climb(_) if on_a_column => Way::Stand,
            Feet::Dir(d) | Feet::Climb(d) => Way::Along(d),
            // The map's way, where the proposal has one, before the running path: a path in the
            // mind goes up no wall, and so a way up a ledge won its first frame and lost every one
            // after it, at the step's foot
            Feet::To(q, r) => {
                if let Some(frames) = p.by_map {
                    Way::Over(q, frames)
                } else if running {
                    path()
                } else {
                    Way::To(q, r)
                }
            }
            Feet::Find(_) if !self.path.is_empty() && self.path_goal.as_ref() == Some(&p.feet) => {
                path()
            }
            Feet::Find(_) | Feet::None => return None,
            // Up it, by its foot, its paint and the swim, at their frames: its top is where the move ends, out of what walks' reach (a straight line
            // stopped at its foot, on the level of all that came)
            Feet::Wall(up) if up.hold.is_none() => Way::Over(
                up.top,
                flat(w.pos(), up.base) / SWIM
                    + crate::walls::paint_frames_about(up.top[1] - up.base[1])
                    + (up.top[1] - up.base[1]) / SWIM,
            ),
            Feet::Wall(up) => Way::To(up.base, 1.0),
        };
        // Going anywhere is a swim over our ink and no shot, but for a fight and a shot that is the move's own task
        let gun = self.gun_of(p, w);
        Some(Move {
            swim: p.swim || (gun == MoveGun::Silent && !matches!(way, Way::Stand)),
            gun,
            way,
            sheer: matches!(p.feet, Feet::Dir(_) | Feet::Climb(_)),
            does_plan: self.plans_own(p.name, w),
            ring: if p.ring_off { Ring::Free } else { Ring::Held },
            then_over: p.then_over,
        })
    }

    /// The ways of what the plan does next, near which a lesser is in the way: an egg's place and
    /// its way home, the place a kill is done from, the way home with one on the back; not what
    /// stands by the feet, which a stand that waits for it would kill for nothing
    fn lesser_lanes(&self, w: &World) -> Option<Vec<([f32; 3], [f32; 3])>> {
        let p = w.pos();
        let basket = w.basket.unwrap_or(p);
        if w.held > 0 {
            return Some(vec![(p, basket)]);
        }
        if self.schedule.paint.is_some() {
            return None;
        }
        match self.schedule.tasks.first()? {
            crate::schedule::Task::Lure(_) => None,
            crate::schedule::Task::Bank => Some(vec![(p, basket)]),
            crate::schedule::Task::Fetch(e) => Some(vec![(*e, basket)]),
            crate::schedule::Task::Kill(_) => {
                let at = self.plan_first(w).map_or(p, |t| t.place);
                Some(vec![(at, at)])
            }
        }
    }

    /// The bosses in reach that can be hurt, the most worth having first
    fn bosses_in_reach(&self, w: &World, all: &[Proposal]) -> Vec<BossShots> {
        // Not a shot held: the drive fires none, so no move from here has it, whose look would fire
        // it. Its own move has it, at its place and time
        let mut out: Vec<BossShots> = all
            .iter()
            .filter_map(|p| p.shot)
            .filter(|s| s.class <= GunClass::Task && !s.hold_fire && self.can_fire_at(w, s))
            .filter_map(|s| self.boss_shots(&s, w))
            // From here: a downed Scrapper's front is in reach and takes nothing
            .filter(|b| b.tells_from(w.pos()))
            .collect();
        out.sort_by(|a, b| (b.worth / b.frames.max(1.0)).total_cmp(&(a.worth / a.frames.max(1.0))));
        out.dedup_by_key(|b| b.key);
        out.truncate(2);
        out
    }

    /// A shot at a boss, as the mind has it: none if it is no boss
    fn boss_shots(&self, s: &crate::brain::Shot, w: &World) -> Option<BossShots> {
        let key = s.foe?;
        let f = w.foes.iter().find(|f| f.key() == key)?;
        if crate::world::is_lesser(f.raw.kind) {
            return None;
        }
        // Holds and partial progress use the same HP units as a landed shot.
        // The goal's acquisition and settling time are not damageable HP.
        let frames = if let Some(hp) = parts::health(f) {
            hp as f32 * gun::shot_frames() / gun::shot_damage()
        } else {
            s.kill_frames
        };
        let open = parts::opens(f);
        Some(BossShots {
            key,
            at: s.point,
            radius: s.radius,
            rim: s.rim,
            bomb_from: s.bomb.then(|| {
                (
                    s.throw.map_or(w.pos(), |t| t.from),
                    s.window.map_or(0.0, |w| w.0) - BOMB_FLIES,
                )
            }),
            arrive: s.throw.map_or(0.0, |t| t.arrive),
            second: s.throw.and_then(|t| t.second),
            cups: s.throw.map_or(1, |t| t.cups.max(1)),
            ready: s.throw.map_or(0.0, |t| t.ready),
            due: s.throw.map_or(0.0, |t| t.due),
            frames,
            // What a window's kill saves is its next cycle: all that is put off till then
            worth: (crate::schedule::kill_worth(f, w)
                + if s.class == GunClass::Window {
                    crate::schedule::cycle_of(f) / FRAMES_AN_EGG
                } else {
                    0.0
                })
                * s.worth_share,
            from: s.window.filter(|_| !open).map_or(0.0, |w| w.0),
            until: match s.window {
                _ if open => f32::MAX,
                Some(w) => w.1,
                None if s.class == GunClass::Window => {
                    frames + gun_up() + ACQUIRE_MOST + WINDOW_SPARE
                }
                None => f32::MAX,
            },
            back: s.back,
            kept_by_hits: (f.raw.kind == crate::world::KIND_SCRAPPER
                && f.raw.behaviour_state == crate::tactics::SCRAPPER_DOWNED)
                .then_some(crate::tactics::SCRAPPER_DOWN_FRAMES),
            tail_toward: s.tail_toward,
            receiver: crate::shot::boss_radius(f.raw.kind, s.radius),
            by_trail: false,
            fish: crate::fishlaw::Fish::of(f, s.window.map_or(0.0, |w| w.0)),
        })
    }

    /// Where a jump of a path comes down, with the feet at its takeoff
    fn jump_on_path(&self, points: &[[f32; 3]], q: [f32; 3]) -> Option<[f32; 3]> {
        let nav = self.nav.as_ref()?;
        points
            .windows(2)
            .find(|w| nav.jump_between(w[0], w[1]) && flat(q, w[0]) <= JUMP_AT)
            .map(|w| w[1])
    }

    /// What a proposal's gun is on, as the mind has it
    fn gun_of(&self, p: &Proposal, w: &World) -> MoveGun {
        let moving = !matches!(p.feet, Feet::Stay);
        match p
            .shot
            .filter(|s| s.window.is_some() || self.can_fire_at(w, s))
        {
            Some(s) => match s.foe.and_then(|key| w.foes.iter().find(|f| f.key() == key)) {
                Some(f) if crate::world::is_lesser(f.raw.kind) => MoveGun::Comers,
                Some(_) => self
                    .boss_shots(&s, w)
                    .map_or(MoveGun::Elsewhere, MoveGun::Boss),
                None if p.name == "paint_ground" && moving => MoveGun::Silent,
                None => MoveGun::Elsewhere,
            },
            None if p.fires => MoveGun::Comers,
            None => MoveGun::Silent,
        }
    }

    /// Whether there is anything a look ahead can meet. A Flyfish firing with a launcher alive is,
    /// wherever the feet are: its missiles follow them, and its bomb reach is what every move keeps
    /// or loses
    fn anything_to_meet(&self, w: &World, fc: &Forecast) -> bool {
        let p = w.pos();
        // And a Maws coming after the feet, wherever it is: where the feet meet it is what is
        // weighed
        let maws_coming = finite(self.home)
            && w.foes.iter().any(|s| {
                s.raw.kind == KIND_MAWS && s.alive() && s.raw.behaviour_state < MAWS_UP[0]
            });
        self.flyfish_ring(w).is_some()
            || maws_coming
            || fc
                .chasers
                .iter()
                .chain(fc.out_of_height.iter())
                .any(|c| flat(c.pos, p) < NOTHING_NEAR)
            || fc.eel.is_some()
            || w.foes.iter().any(|s| {
                s.alive()
                    && ((matches!(s.raw.kind, KIND_MAWS | KIND_STEELHEAD)
                        && flat(s.pos, p) < NOTHING_NEAR)
                        || (s.raw.kind == KIND_STINGER
                            && s.raw.behaviour_state == STINGER_SHOT
                            && s.raw.target == w.me.slot as i8))
            })
            || fc.zones.iter().any(|z| {
                z.hard
                    && z.frames <= STAGES.iter().map(|s| s.0).sum::<i32>() as f32
                    && flat(z.centre, p) < z.radius + NOTHING_NEAR
            })
    }

    /// What every plan of this frame has in common, but the point near the feet a boss is best had
    /// from. The frame of a look from `w` a golden egg lies settled from: 0 for one lying already,
    /// the rest of its [`EGG_DROP_FRAMES`] for one falling from where it dropped, as the brain
    /// first saw it falling ([`Brain::egg_drops`]), the whole of them for one not seen falling
    /// before
    fn egg_settles(&self, w: &World, e: &gameplay_data::state::Entity) -> i32 {
        if e.state != EGG_DROPPING {
            return 0;
        }
        let since = self
            .egg_drops
            .iter()
            .find(|(k, _)| *k == (e.record, e.activation))
            .map_or(0, |(_, f)| w.f.saturating_sub(*f) as i32);
        (EGG_DROP_FRAMES - since).max(0)
    }

    fn look_at<'a>(&self, w: &'a World, fc: &'a Forecast, all: &[Proposal]) -> Look<'a> {
        let on_column = self.column_under(w).is_some();
        let (eggs, egg_settle): (Vec<[f32; 3]>, Vec<i32>) = w
            .eggs
            .iter()
            // Up high by where it comes down: one in the air is gone for on the ground under it;
            // one on a Fish Stick's top is had from up there, by a climb's look that gets there
            // ([`Self::egg_for`])
            .filter(|e| finite(e.position) && crate::world::egg_to_get(e))
            .map(|e| (self.egg_at(e), self.egg_settles(w, e)))
            .filter(|(e, _)| on_column || !self.up_high(*e) || self.top_under(*e).is_some())
            .take(32)
            .unzip();
        let left = (2 - i32::from(w.wave)).max(0) * 6000 + w.timer.max(0);
        let plan = self.plan_first(w);
        let (first_lesser, first_boss) = spawn_bases(w);
        Look {
            stationary: bodies::stationary(w),
            w,
            hoop: Default::default(),
            fc: alloc::borrow::Cow::Borrowed(fc),
            play: false,
            first_lesser,
            first_boss,
            eggs,
            egg_settle,
            horizon: w.timer.clamp(STAGES[0].1, STAGES.iter().map(|s| s.0).sum()),
            dead: death_price(
                left.max(0) as f32,
                w.timer.max(0) as f32,
                self.schedule.eggs,
            ),
            column: self.column_under(w),
            plan_kill_shot: plan.as_ref().and_then(|t| t.kills()).is_some_and(|key| {
                all.iter()
                    .any(|p| matches!(self.gun_of(p, w), MoveGun::Boss(b) if b.key == key))
            }),
            plan,
            boss: self.bosses_in_reach(w, all).first().copied(),
            eggs_up: w
                .eggs
                .iter()
                .filter(|e| finite(e.position) && self.up_high(e.position))
                .count(),
            lesser_lanes: self.lesser_lanes(w),
            roll: (w.f < self.roll_until).then(|| (self.roll_dir, (self.roll_until - w.f) as f32)),
            // As the odds were measured: a missile in the air
            salvo: w
                .attacks
                .iter()
                .any(|a| a.kind == gameplay_data::state::ATTACK_MISSILE),
            lands_on_feet: fc
                .zones
                .iter()
                .filter(|z| {
                    z.name == "missile"
                        && z.holds(w.pos(), 0.0)
                        && z.frames > 0.0
                        && z.frames <= LANDS_ON_FEET_MOST
                })
                .map(|z| z.frames)
                .min_by(f32::total_cmp),
            plan_done_now: self.plan_first(w).map_or(0.0, |plan| {
                let q = w.pos();
                let there =
                    self.to_plan(q).unwrap_or(flat(q, plan.place) / SWIM) + plan.climb_from(q);
                let gun_to = if plan.kills().is_some() {
                    GUN_TO_TASK
                } else {
                    0.0
                };
                plan.done(there + gun_to).max(0.0)
            }),
            fish_shots: crate::pillar::Shots::of(w.foes.iter(), LOOK_AHEAD_FISH),
            stick_paint: Default::default(),
            salvos: self.salvos_for(
                w,
                STAGES.iter().map(|s| s.0).sum::<i32>() + STAGES[STAGES.len() - 1].1,
            ),
            boss_point: None,
            ring: self.flyfish_ring(w),
            maws_home: (finite(self.home)
                && w.foes.iter().any(|s| {
                    s.raw.kind == KIND_MAWS && s.alive() && s.raw.behaviour_state < MAWS_UP[0]
                }))
            .then_some(self.home),
            held: self
                .gun_aim
                .filter(|(_, f, _)| w.f <= f + 3)
                .and_then(|(key, _, _)| {
                    let s = w.foes.iter().find(|s| s.key() == key && s.alive())?;
                    Some((key, !crate::world::is_lesser(s.raw.kind)))
                }),
            lesser_ways: match crate::navtable::loaded(w.stage) {
                Some(t) => fc
                    .chasers
                    .iter()
                    .chain(fc.out_of_height.iter())
                    .filter(|c| LesserBite::of(c.kind).is_some())
                    .filter_map(|c| {
                        crate::navtable::Rules::of(c.kind)?;
                        // Its cached route as the rows have it under way, and the way on from its end
                        if let Some(s) = w.foes.iter().find(|s| s.key() == c.key)
                            && s.raw.route_cursor < s.raw.route_count
                            && s.raw.route_count != gameplay_data::state::UNKNOWN_U8
                        {
                            let route = t.route(w.tide, s.raw.route_faces);
                            if let Some(rest) = route.get(usize::from(s.raw.route_cursor)..)
                                && !rest.is_empty()
                            {
                                let n = usize::from(s.raw.route_count - s.raw.route_cursor);
                                return Some((c.key.0, rest[..rest.len().min(n)].to_vec()));
                            }
                        }
                        None
                    })
                    .collect(),
                _ => Vec::new(),
            },
            eel_way: match (crate::navtable::loaded(w.stage), &fc.eel) {
                (Some(t), Some(e)) => {
                    let to = self.eel_asked_for(w);
                    t.way(
                        eel_actor_now(w).unwrap_or(e.head()),
                        to,
                        w.tide,
                        EEL_GAME_RULES,
                    )
                    .map(|way| (way.points, to))
                }
                _ => None,
            },
            eel_corridor: match (crate::navtable::loaded(w.stage), &fc.eel) {
                (Some(t), Some(e)) => eel_corridor_to(
                    t,
                    eel_actor_now(w).unwrap_or(e.head()),
                    self.eel_goes_to(w),
                    w.tide,
                ),
                _ => None,
            },
        }
    }

    /// The place a Steel Eel's search goes to as a look begins: the chasers' point of the feet when it last asked, or the feet then
    fn eel_goes_to(&self, w: &World) -> [f32; 3] {
        let feet = self.eel_asked_for(w);
        let reg = {
            let sim = eel_asked_at(w.f as i32) - EEL_ASKS_FEET_BEFORE;
            self.marked_sim
                .iter()
                .rev()
                .find(|(s, _)| *s <= sim)
                .map(|(_, p)| *p)
        };
        reg.unwrap_or(feet)
    }

    /// Where a Steel Eel goes as a look begins: on the game's clock, where the rows had the feet
    /// when it last asked
    fn eel_asked_for(&self, w: &World) -> [f32; 3] {
        self.feet_at_sim(eel_asked_at(w.f as i32) - EEL_ASKS_FEET_BEFORE)
            .unwrap_or(w.pos())
    }

    /// A proposal's look and its sum as the check weighs it, nothing read from the frames before, for a test
    #[cfg(test)]
    pub(crate) fn weighed_for_test(&self, w: &World, p: &Proposal) -> (f32, Outcome) {
        let fc = Forecast::new(w);
        let look = self.look_at(w, &fc, core::slice::from_ref(p));
        let mv = self.move_of(p, w).expect("a move to look at");
        let o = self.plan_from(&look, &mv);
        (weighed(&look, &o, &mv), o)
    }

    /// The check: from the move arbitration chose, then the others in their order, the first that
    /// stands up to a look ahead beside the best of the plain ones, standing or going off any way;
    /// with none, that best one
    pub(crate) fn forward_check(
        &self,
        w: &World,
        fc: &Forecast,
        all: &mut Vec<Proposal>,
        first: usize,
    ) -> Checked {
        // What is on a wall, or in the air on its way up one, finishes first, and a roll's arc goes where it was begun
        // A squid held at a place on a wall is weighed against the rest like any place
        let held = self.wall.as_ref().is_some_and(|m| m.up.hold.is_some());
        let on_a_wall =
            !held && (crate::walls::on_wall(w) || self.wall.is_some_and(|m| m.in_the_air_up(w)));
        let as_it_is = Checked {
            at: first,
            ..Checked::default()
        };
        if on_a_wall || !self.anything_to_meet(w, fc) {
            // Nothing weighed, nothing held
            self.committed.borrow_mut().take();
            return as_it_is;
        }
        let on_column = self.column_under(w).is_some();
        let mut look = self.look_at(w, fc, all);
        let points = self.best_points(w, fc, &look, all);
        look.boss_point = points.iter().find_map(|(d, gun)| match gun {
            MoveGun::Boss(b) => Some((d.at, d.frames, *b)),
            _ => None,
        });
        // What is begun cannot be weighed: a jump, a throw, a bomb in hand, feet in the water with only that way out, and an
        // egg in a wave's last seconds
        let begun = |p: &Proposal| {
            self.swim_jump.is_some()
                || self.throw_under_way.is_some()
                || p.layer == Layer::Hands
                || p.name == "land"
                || p.name == "knocked"
                || p.name == crate::tactics::PROBE_THUNDER
                || (p.name == "carry" && w.timer < EGGS_ONLY)
                // The mind has no walls in it: on one nothing bites, so what gets there first gets
                // there
                || (matches!(p.feet, Feet::Wall(_))
                    && self.wall.as_ref().is_some_and(|m| {
                        fc.next_bite()
                            .is_none_or(|c| c.t_bite > m.frames_to_wall(w) + WALL_OUT_OF_REACH)
                    }))
        };
        if begun(&all[first]) {
            self.committed.borrow_mut().take();
            let risk = self
                .move_of(&all[first], w)
                .map_or(Risk::default(), |mv| Risk::of(&self.plan_from(&look, &mv)));
            return Checked { risk, ..as_it_is };
        }
        // What has no way to be looked at yet goes, as it did: its way is the search's
        let Some(first_move) = self.move_of(&all[first], w) else {
            return as_it_is;
        };
        // A teammate's ring is above the sum, all but for a way there that certainly kills: two
        // down ends the job. Then it is weighed as anything else
        if all[first].name == crate::rescue::RESCUE && all[first].layer == Layer::Survive {
            let o = self.plan_from(&look, &first_move);
            if !o.no_way_out {
                return Checked {
                    plan: o.says(),
                    risk: Risk::of(&o),
                    ..as_it_is
                };
            }
        }
        let just_started = |name: Name, since: u64| {
            if w.f < since + JUST_STARTED_FOR
                && matches!(
                    name,
                    "clear"
                        | "fight"
                        | "away"
                        | "guard"
                        | "leave"
                        | "eggs"
                        | "leap"
                        | "eel_lead"
                        | "place"
                )
            {
                JUST_STARTED_KEEPS
            } else {
                RUNNING_KEEPS
            }
        };
        let running = |name: Name| {
            if name == self.task {
                just_started(name, self.task_since)
            } else {
                0.0
            }
        };
        // A plain move keeps for going on where it goes, and nothing for its name alone. A leap
        // begun is one to see through: what it is for is on the far side, and given up half way it
        // has been nothing
        let running_way = |name: Name, way: &Way| {
            let going = going_of(way);
            if name != self.task || !self.going.same(&going) {
                0.0
            } else if name == "leap" {
                // For as long as a leap takes once it is begun, the jump pressed or the feet in the
                // air: its far side reached, or never reached, it has nothing more to say. Chosen
                // and not begun it is a move like any other: one frame's edge in the sums' noise
                // held the feet 2 s off a Maws's eggs
                let begun = self.swim_jump.is_some() || w.me.under_feet == crate::walls::AIR;
                if !begun {
                    just_started(name, self.going_since)
                } else if w.f < self.going_since + LEAP_KEEPS_FOR {
                    LEAP_KEEPS
                } else {
                    0.0
                }
            } else {
                just_started(name, self.going_since)
            }
        };
        // All that is proposed
        let weighed = |o: &Outcome, mv: &Move| weighed(&look, o, mv);
        let order: Vec<usize> = core::iter::once(first)
            .chain((0..all.len()).filter(|i| *i != first && all[*i].layer <= Layer::Prepare))
            .filter(|i| all[*i].feet != Feet::None)
            .take(MOST_TRIED)
            .collect();
        self.sums
            .borrow_mut()
            .retain(|_, (_, at)| w.f <= *at + SUM_GAP);
        let mut winner: Option<(f32, usize, Outcome, Move)> = None;
        // The plan held to, while it holds, and its move's look this frame where one weighed is it
        let holding: Option<Committed> = None;
        let mut held_proposal: Option<(f32, usize, Outcome, Move)> = None;
        // Judged, the proposal the fallback would take ([`fallback_key`])
        let mut fallen: Option<Fallen> = None;
        let mut first_says = String::new();
        let mut living = false;
        let mut safest = 1.0f32;
        for i in order {
            let p = &all[i];
            let Some(mv) = self.move_of(p, w) else {
                continue;
            };
            let o = self.plan_from(&look, &mv);
            // Being first says something for what brings eggs, an egg on its way most of all: that
            // is what the job is for, and HP comes back
            let idle = p.layer == Layer::Idle;
            let keeps = if idle
                || i != first
                || matches!(
                    p.name,
                    "fight" | "guard" | "paint_ground" | "refill" | "under_fire"
                ) {
                0.0
            } else if p.name == "carry" {
                FIRST_KEEPS_EGG
            } else {
                FIRST_KEEPS
            };
            // Proposals of one name offered as candidates, each to its own place, keep sums of their own
            let read = weighed(&o, &mv);
            let running_keeps = if idle { 0.0 } else { running(p.name) };
            let score = read + running_keeps + keeps + EGG_VALUE * p.worth;
            if i == first {
                first_says = o.says();
            }
            living |= !o.no_way_out;
            safest = safest.min(o.dies);
            if fallen
                .as_ref()
                .is_none_or(|b: &Fallen| fallback_key(&o) > b.0)
            {
                fallen = Some((fallback_key(&o), i, o, mv.clone()));
            }
            if held_proposal.is_none() && holding.as_ref().is_some_and(|c| c.is(p.name, &mv)) {
                held_proposal = Some((score, i, o, mv.clone()));
            }
            if winner.as_ref().is_none_or(|b| score > b.0) {
                winner = Some((score, i, o, mv));
            }
        }
        // And the plain ways of meeting what comes: holding fire here, backing firing and swimming off, along each way
        let in_reach = fc
            .chasers
            .iter()
            .any(|c| in_gun_reach(w.pos(), c.pos, c.kind));
        let can_fire = w.me.ink >= INK_FLOOR && in_reach;
        let goal = self.plan_place(w).map(|g| toward(w.pos(), g));
        let on_ours = w.me.under_feet == 0 || w.me.under_feet == crate::walls::AIR;
        let in_the_dive = self.ring_held_for > 0.0
            && fc
                .zones
                .iter()
                .any(|z| z.name == "flipper" && z.holds(w.pos(), 1.0));
        let v = [w.me.velocity[0], w.me.velocity[2]];
        // Among them what also keeps the way goes first, and what comes of it is what is weighed against the rest
        let mut heard: Vec<(f32, f32, Move, Outcome, Name, GunSay)> = Vec::with_capacity(32);
        let mut hear = |rank: f32, score: f32, mv: Move, o: Outcome, name: Name| {
            let say = say_of(&mv, &o);
            heard.push((rank, score, mv, o, name, say));
        };
        // What else the gun could be on: a boss in reach that can be hurt
        let bosses = self.bosses_in_reach(w, all);
        // The way from what comes in reach, nearer ones for more
        let from_comers = {
            let p = w.pos();
            let mut v = [0.0f32, 0.0];
            for c in fc.chasers.iter().filter(|c| in_gun_reach(p, c.pos, c.kind)) {
                let (to, d) = (toward(c.pos, p), flat(c.pos, p).max(0.5));
                v[0] += to[0] / d;
                v[1] += to[1] / d;
            }
            v
        };
        let stand = Move {
            way: Way::Stand,
            swim: false,
            gun: if can_fire {
                MoveGun::Comers
            } else {
                MoveGun::Silent
            },
            sheer: false,
            does_plan: false,
            ring: Ring::Held,
            then_over: None,
        };
        let o = self.plan_from(&look, &stand);
        // A stand is a fight or nothing: to stand still with nothing to fire at is no way of
        // meeting what comes, unless there is no other
        let name = if can_fire { "fight" } else { "away" };
        let score = o.score + running(name);
        let rank = if can_fire { score } else { f32::MIN };
        hear(rank, score, stand, o, name);
        for b in &bosses {
            let mv = Move {
                way: Way::Stand,
                swim: false,
                gun: MoveGun::Boss(*b),
                sheer: false,
                does_plan: false,
                ring: Ring::Held,
                then_over: None,
            };
            let o = self.plan_from(&look, &mv);
            let score = o.score + running("fight");
            hear(score, score, mv, o, "fight");
        }
        // A way's first stage at a swim the way the drive goes, which turns from the shore, for a
        // Flyfish's throw range
        let run_of = |d: [f32; 2]| {
            let p = w.pos();
            let goes = self.steer(p, d);
            (
                [p[0] + goes[0] * RING_RUN, p[1], p[2] + goes[1] * RING_RUN],
                goes,
            )
        };
        // What lands on the feet soon, and whether a way gets out of all of it by its landings
        let landing_on: Vec<&crate::danger::Zone> = fc
            .zones
            .iter()
            .filter(|z| {
                z.hard
                    && z.name == "missile"
                    && z.holds(w.pos(), 0.0)
                    && z.frames <= LANDS_ON_FEET_MOST
            })
            .collect();
        let speed = if on_ours { SWIM } else { WALK };
        let leaves = |d: [f32; 2]| {
            let p = w.pos();
            landing_on.iter().all(|z| {
                let k = speed * z.frames;
                flat([p[0] + d[0] * k, p[1], p[2] + d[1] * k], z.centre) >= z.radius
            })
        };
        let way_of = |k: usize| {
            let a = k as f32 * core::f32::consts::TAU / WAYS as f32;
            [a.cos(), a.sin()]
        };
        // With no way within a firing Flyfish's reach out of what lands on the feet, the ways out
        // of it go too, their sum's reach as the feet's now, no more for going out and no less: the
        // feet alive first, and back in after
        let reach_now = look.ring.map_or(0.0, |(cup, _, far)| {
            -RING_OFF * (flat(w.pos(), cup) - far).max(0.0)
        });
        let cornered = look.ring.is_some()
            && !landing_on.is_empty()
            && !(0..WAYS).any(|k| {
                let (run, goes) = run_of(way_of(k));
                look.keeps(run) && leaves(goes) && self.step_free(w.pos(), way_of(k), 1.0, false)
            });
        for k in 0..WAYS {
            let d = way_of(k);
            // Not out of a Flyfish's throw range while a launcher lives, but to get out of what lands with no way within it
            let (run, goes) = run_of(d);
            let out_of_reach = !look.keeps(run);
            if out_of_reach && !(cornered && leaves(goes)) {
                continue;
            }
            let sum_of = |o: &Outcome| {
                if out_of_reach {
                    o.score - o.terms.flyfish + reach_now
                } else {
                    o.score
                }
            };
            // Where the stick would not take them, for the sea: the look ahead is of what the feet will do. Off a Fish Stick's
            // top no way is one the map knows, and the stick goes as it is told
            if !self.step_free(w.pos(), d, 1.0, false)
                || (!on_column
                    && self
                        .nav
                        .as_ref()
                        .is_some_and(|n| !n.dry_ahead(w.pos(), d, WAY_DRY)))
            {
                continue;
            }
            // Of equals, the one going the way the feet are, and toward what the plan goes for: a
            // run from what comes has somewhere to go
            let keeps = (d[0] * v[0] + d[1] * v[1]) * KEEPS_WAY
                + goal.map_or(0.0, |g| (d[0] * g[0] + d[1] * g[1]) * GOAL_PULL)
                + if d[0] * self.guard_dir[0] + d[1] * self.guard_dir[1] > 0.98 {
                    AWAY_KEEPS
                } else {
                    0.0
                };
            let mv = Move {
                way: Way::Along(d),
                swim: on_ours,
                gun: MoveGun::Silent,
                sheer: false,
                does_plan: false,
                ring: Ring::Held,
                then_over: None,
            };
            let o = self.plan_from(&look, &mv);
            let score = sum_of(&o) + running_way("away", &mv.way);
            hear(score + keeps, score, mv, o, "away");
            // In a ring's dive with its paint holding the gun, the same way as a swim with the ring
            // let go: painting on at a walk and getting out swimming are both there to weigh, and
            // one of them, not the two ways in turns, goes
            if in_the_dive {
                let mv = Move {
                    way: Way::Along(d),
                    swim: true,
                    gun: MoveGun::Silent,
                    sheer: false,
                    does_plan: false,
                    ring: Ring::LetGo,
                    then_over: None,
                };
                let o = self.plan_from(&look, &mv);
                let score = sum_of(&o) + running_way("away", &mv.way);
                hear(score + keeps, score, mv, o, "away");
            }
            // On a Fish Stick's top every way is off it, and that goes at a squid's speed. Backing
            // is from what comes: a walk at it firing is the distance given away
            if !on_column && d[0] * from_comers[0] + d[1] * from_comers[1] >= 0.0 {
                let guns = can_fire
                    .then_some(MoveGun::Comers)
                    .into_iter()
                    .chain(bosses.iter().map(|b| MoveGun::Boss(*b)));
                for gun in guns {
                    let mv = Move {
                        way: Way::Along(d),
                        swim: false,
                        gun,
                        sheer: false,
                        does_plan: false,
                        ring: Ring::Held,
                        then_over: None,
                    };
                    let o = self.plan_from(&look, &mv);
                    let score = sum_of(&o) + BACKING_KEEPS + running_way("clear", &mv.way);
                    hear(score + keeps, score, mv, o, "clear");
                }
            }
        }
        // And straight for the nearest egg, whatever the plan has first: one the feet can go for on their level
        let eggs_here = look.eggs.iter().any(|e| self.egg_for(*e, w.pos()));
        if w.held <= 0 && eggs_here {
            let mv = Move {
                way: Way::Eggs,
                swim: true,
                gun: MoveGun::Silent,
                sheer: false,
                does_plan: false,
                ring: Ring::Held,
                then_over: None,
            };
            let o = self.plan_from(&look, &mv);
            let score = o.score + running("eggs");
            hear(score + GOAL_PULL + AWAY_KEEPS, score, mv, o, "eggs");
        }
        // And for eggs with the gun on what comes, at a walk firing: A banks all the same, so the
        // feet stay by the basket banking what lies there and clear what comes near; with nothing
        // in reach the gun has nothing to do
        let by_basket = w.basket.is_some_and(|b| {
            flat(b, w.pos()) <= DEPOSIT_NEAR && crate::brain::bank_level(w.pos()[1], b)
        });
        // And so while what comes is on its way into reach, the gun turned to it as the feet go,
        // not when it bites
        let comes_soon = w.me.ink >= INK_FLOOR
            && fc
                .chasers
                .iter()
                .any(|c| flat(c.pos, w.pos()) <= gun_reach_to(w.pos(), c.pos, c.kind) + COMES_SOON);
        if (can_fire || comes_soon) && ((w.held <= 0 && eggs_here) || (w.held > 0 && by_basket)) {
            let name = if w.held > 0 { "carry" } else { "eggs" };
            let mv = Move {
                way: Way::Eggs,
                swim: false,
                gun: MoveGun::Comers,
                sheer: false,
                does_plan: false,
                ring: Ring::Held,
                then_over: None,
            };
            let o = self.plan_from(&look, &mv);
            let score = o.score + running(name);
            hear(score, score, mv, o, name);
        }
        // And to each of the places there are to be, by the map's way, walls and gaps and all at
        // their cost
        for d in self.places.iter().filter(|d| look.keeps(d.at)) {
            let mv = Move {
                way: if d.up {
                    Way::Over(d.at, d.frames)
                } else {
                    Way::To(d.at, PLACE_ARRIVE)
                },
                swim: true,
                gun: MoveGun::Silent,
                sheer: false,
                does_plan: false,
                ring: Ring::Held,
                then_over: None,
            };
            let o = self.plan_from(&look, &mv);
            let score = o.score + running_way("place", &mv.way);
            hear(score, score, mv, o, "place");
        }
        // And the points near the feet: each ranked by a first score, the best weighed in full,
        // with the gun on a boss whose shots tell from there, a window's included that is out of
        // reach or line from here: no one stand is chosen for it beforehand
        for (d, gun) in points.into_iter().filter(|(d, _)| look.keeps(d.at)) {
            let mv = Move {
                way: Way::Over(d.at, d.frames),
                swim: true,
                gun,
                sheer: false,
                does_plan: false,
                ring: Ring::Held,
                then_over: None,
            };
            let o = self.plan_from(&look, &mv);
            let score = o.score + running_way("point", &mv.way);
            hear(score, score, mv, o, "point");
        }
        // And the climb under way, held: its move to the top weighed from where it has got, the paint left and the swim (`walls::WallMove::climb_left`)
        if let Some(m) = self.wall.as_ref()
            && let Some(left) = m.climb_left(w.pos())
            && look.keeps(m.up.top)
        {
            let mv = Move {
                way: Way::Over(m.up.top, left.max(1.0)),
                swim: true,
                gun: MoveGun::Silent,
                sheer: false,
                does_plan: false,
                ring: Ring::Held,
                then_over: None,
            };
            let o = self.plan_from(&look, &mv);
            let score = o.score + CLIMB_KEEPS;
            hear(score, score, mv, o, CLIMB);
        }
        let proposed = winner.as_ref().map_or(f32::MIN, |b| b.0);
        let mut best_by: Vec<(Name, f32)> = Vec::new();
        for h in heard.iter().filter(|h| h.1 > f32::MIN) {
            match best_by.iter_mut().find(|b| b.0 == h.4) {
                Some(b) => b.1 = b.1.max(h.1),
                None => best_by.push((h.4, h.1)),
            }
        }
        best_by.sort_by(|a, b| b.1.total_cmp(&a.1));
        let sums = format!(
            "{} {:.0}; {}",
            winner.as_ref().map_or("none", |b| all[b.1].name),
            proposed,
            best_by
                .iter()
                .take(SUMS_TOLD)
                .map(|(n, s)| format!("{n} {s:.0}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        // The best of them, and among ways of that same move about as good what keeps the way: a way of no worth is not made one by
        // keeping on
        let most = heard
            .iter()
            .filter(|h| h.0 > f32::MIN)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|h| (h.1, h.4, h.5));
        // Judged with nothing living, the fallback: the latest death, then the eggs, the proposals
        // first in a tie, no sum in it ([`fallback_key`]); a stand with nothing to fire at as the
        // plain moves have it, only where nothing else is. `Some(None)` the proposal,
        // `Some(ome(k))` the plain move `k`
        let fall: Option<Option<usize>> = (!living).then(|| {
            let plain = heard
                .iter()
                .enumerate()
                .filter(|(_, h)| h.0 > f32::MIN)
                .fold(None, |b: Option<(usize, (i32, u32))>, (k, h)| {
                    let key = fallback_key(&h.3);
                    if b.is_none_or(|b| key > b.1) {
                        Some((k, key))
                    } else {
                        b
                    }
                });
            match (&fallen, plain) {
                (Some(f), Some((k, key))) if key > f.0 => Some(k),
                (None, Some((k, _))) => Some(k),
                _ => None,
            }
        });
        let sums = if fall.is_some() {
            escape_cost(10, 1);
            format!("fallback, nothing lives; {sums}")
        } else {
            sums
        };
        // The plan held to goes on while its look lives: a proposal's, or a plain move's taken out of the rest
        let held_plain = match (&holding, &held_proposal, fall) {
            (Some(c), None, None) => heard
                .iter()
                .position(|h| h.0 > f32::MIN && !h.3.no_way_out && c.is(h.4, &h.2))
                .map(|k| heard.swap_remove(k)),
            _ => None,
        };
        let held_proposal = held_proposal.filter(|h| fall.is_none() && !h.2.no_way_out);
        let (winner, proposed) = match fall {
            Some(None) => (fallen.map(|(_, i, o, mv)| (f32::MAX, i, o, mv)), f32::MAX),
            Some(Some(_)) => (None, f32::MIN),
            None if held_proposal.is_some() => (held_proposal, f32::MAX),
            None if held_plain.is_some() => (None, f32::MIN),
            None => (winner, proposed),
        };
        let plain = match fall {
            Some(Some(k)) => Some(heard.swap_remove(k)),
            Some(None) => None,
            None if held_plain.is_some() => held_plain,
            None if proposed == f32::MAX => None,
            None => heard
                .into_iter()
                .filter(|h| {
                    most.is_none_or(|(score, name, say)| {
                        h.4 == name && h.5 == say && h.1 >= score - KEEPS_AMONG
                    })
                })
                .max_by(|a, b| a.0.total_cmp(&b.0)),
        };
        let over = |i: usize, o: Outcome, mv: Move, first_says: String, all: &Vec<Proposal>| {
            let gun = say_of(&mv, &o);
            Checked {
                at: i,
                rejected: if i == first {
                    Vec::new()
                } else {
                    vec![(all[first].name, first_says)]
                },
                plan: o.says(),
                sums: sums.clone(),
                risk: Risk::of(&o),
                gun,
                squid_first: o.squid_first,
            }
        };
        let Some((_, score, mv, o, name, say)) = plain else {
            let Some((_, i, o, mv)) = winner else {
                return as_it_is;
            };
            return over(i, o, mv, first_says, all);
        };
        if proposed >= score {
            let (_, i, o, mv) = winner.expect("a score means a winner");
            return over(i, o, mv, first_says, all);
        }
        let rejected = vec![(all[first].name, first_says)];
        let mut i = Proposal::new(
            Layer::Survive,
            9.0,
            name,
            format!("best of the plain moves, {}", o.says()),
        );
        i.fires = mv.gun != MoveGun::Silent;
        i.ring_off = mv.ring != Ring::Held;
        i.commit = crate::brain::Commit::Going(going_of(&mv.way));
        match mv.way {
            Way::Along(d) => {
                i.feet = Feet::Dir(d);
                i.swim = mv.swim;
            }
            Way::Path(points) => {
                // Over a gap, the way it was weighed by: the map's goes round it as often as not
                i.feet = points.last().map_or(Feet::Stay, |q| Feet::To(*q, EGG_GOT));
                i.over = (points.len() == 2).then(|| (points[0], points[1]));
                i.swim = true;
            }
            Way::To(q, r) => {
                i.feet = Feet::To(q, r);
                i.swim = true;
            }
            Way::Over(q, _) if name == CLIMB => {
                i.feet = self
                    .wall
                    .as_ref()
                    .map_or(Feet::To(q, PLACE_ARRIVE), |m| Feet::Wall(m.up));
                i.swim = true;
            }
            Way::Over(q, _) => {
                // A place on a wall is the wall, held at its height
                let on_wall = self
                    .points
                    .iter()
                    .filter_map(|d| d.wall.filter(|_| d.at == q))
                    .chain(
                        self.wall
                            .as_ref()
                            .map(|m| m.up)
                            .filter(|u| u.hold.is_some_and(|h| [u.face[0], h, u.face[2]] == q)),
                    )
                    .next();
                i.feet = match on_wall {
                    Some(up) => Feet::Wall(up),
                    None => Feet::To(q, PLACE_ARRIVE),
                };
                i.swim = true;
            }
            Way::Eggs => {
                let p = w.pos();
                let nearest = look
                    .eggs
                    .iter()
                    .filter(|e| self.egg_for(**e, p))
                    .min_by(|a, b| flat(**a, p).total_cmp(&flat(**b, p)));
                // One held is banked from where the feet are, by the basket
                i.feet = match nearest {
                    Some(e) if w.held <= 0 => Feet::To(*e, EGG_GOT),
                    _ => Feet::Stay,
                };
                i.swim = mv.swim;
                i.look = self.shuttle_look(w);
            }
            _ => i.feet = Feet::Stay,
        }
        all.push(i);
        Checked {
            at: all.len() - 1,
            rejected,
            plan: o.says(),
            sums,
            risk: Risk::of(&o),
            gun: say,
            squid_first: o.squid_first,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_smallfry_gives_way_to_a_cohock_from_either_side() {
        let q = [4.0, 0.0, 0.0];
        let mut fish = [
            fresh_lesser(crate::world::KIND_SMALLFRY, 2, [1.5, 0.0, 0.0], q),
            fresh_lesser(crate::world::KIND_COHOCK, 3, [0.0; 3], q),
        ];
        for c in &mut fish {
            c.exact = true;
            c.vel = Some([3.0, 0.0]);
        }
        let mut reversed = [fish[1].clone(), fish[0].clone()];
        separate_walkers(&mut fish, q, true, true);
        separate_walkers(&mut reversed, q, true, true);
        assert!((flat(fish[0].pos, fish[1].pos) - 1.6).abs() < 1e-5);
        assert!(fish[0].pos[0] > 1.58);
        assert_eq!(fish[0].pos, reversed[1].pos);
    }

    #[test]
    fn attacking_capsules_clear_a_different_floor_and_split_one_overlap() {
        use crate::world::KIND_SMALLFRY;
        let q = [4.0, 0.0, 0.0];
        let mut fish = [
            fresh_lesser(KIND_SMALLFRY, 1, [0.0; 3], q),
            fresh_lesser(KIND_SMALLFRY, 2, [0.0, 2.0, 0.0], q),
        ];
        for c in &mut fish {
            c.exact = true;
        }
        fish[0].attack = Some(1.0);
        separate_walkers(&mut fish, q, false, true);
        assert_eq!(fish[0].pos, [0.0; 3]);
        assert_eq!(fish[1].pos, [0.0, 2.0, 0.0]);
        // The ends are 0.8 apart vertically, leaving 0.6 along the ground.
        fish[1].pos = [0.4, 1.4, 0.0];
        separate_walkers(&mut fish, q, true, true);
        assert!((fish[0].pos[0] + 0.1).abs() < 1e-5);
        assert!((fish[1].pos[0] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn the_collision_floor_keeps_the_walker_on_its_level() {
        let grid = crate::terrain::Grid::flat(4, 4, 17.0);
        let mut p = grid.centre(1, 1, 17.03);
        p[0] += 0.3 * grid.cell;
        assert_eq!(walker_floor(&grid, p), Some(17.0));
        p[1] = 16.0;
        assert_eq!(walker_floor(&grid, p), None);
        p[1] = 19.0;
        assert_eq!(walker_floor(&grid, p), None);
    }

    /// A lesser on its own support: on the sea floor under the grates it walks on at the floor's
    /// height and stops at the cliff where only the level over it goes on (never the water line,
    /// never the feet's level); off the grates' edge it falls, walking on, to the floor under them;
    /// a step within [`super::STEP_UP`] it goes up; and off the mesh the grid's ground does the
    /// same. Straight on into a body the feet stop at its round, past its side they slide along it,
    /// and off it they go
    #[test]
    fn a_way_into_a_body_ends_at_its_round_and_slides_along_it() {
        let far = |f: [f32; 2], d: [f32; 2]| (f[0] + d[0]).hyp(f[1] + d[1]);
        let r = 1.49;
        let on = slid([2.0, 0.0], [-1.0, 0.0], r, 0.0);
        assert!((far([2.0, 0.0], on) - r).abs() < 1e-3, "{on:?}");
        let side = slid([2.0, 0.8], [-2.0, 0.0], r, 0.0);
        assert!(
            far([2.0, 0.8], side) >= r - 1e-3 && side[0] < -0.7 && side[1] > 0.1,
            "{side:?}"
        );
        assert_eq!(slid([2.0, 0.0], [1.0, 0.3], r, 0.0), [1.0, 0.3]);
        assert_eq!(slid([2.0, 3.0], [-4.0, 0.0], r, 0.0), [-4.0, 0.0]);
        // Within it already they go no deeper, and a light one lets some of the push by
        assert!(slid([1.0, 0.0], [-0.5, 0.0], r, 0.0)[0].abs() < 1e-6);
        assert!((slid([1.0, 0.0], [-0.5, 0.0], r, 0.8)[0] + 0.4).abs() < 1e-3);
    }

    #[test]
    fn a_lesser_walks_on_its_own_support() {
        use super::*;
        let mut cells: Vec<(i32, i32, f32)> = (0..6).map(|x| (x, 0, 10.0)).collect();
        cells.extend((3..8).map(|x| (x, 0, 17.0)));
        let t = crate::navtable::testing::squares_layered(&cells);
        // Walked toward the cliff along the floor, 6 units in a step of 60 frames: under the grates at 10, and stopped before x 6
        let at = lesser_support(Some(&t), None, [1.5, 10.0, 0.5], [7.5, 10.0, 0.5], 60.0);
        assert_eq!(at[1], 10.0, "{at:?}");
        assert!(at[0] > 5.0 && at[0] <= 6.0, "{at:?}");
        // Off the grates' edge at x 3 toward x 1.5 in 10 frames: on over the floor, falling at its rate for the half of the step past
        // the edge, then to the floor
        let at = lesser_support(Some(&t), None, [4.5, 17.0, 0.5], [1.5, 17.0, 0.5], 10.0);
        assert!((at[0] - 1.5).abs() < 1e-4, "{at:?}");
        assert!((at[1] - (17.0 - LESSER_FALL * 5.0)).abs() < 1e-3, "{at:?}");
        let mut at = at;
        for _ in 0..10 {
            at = lesser_support(Some(&t), None, at, at, 10.0);
        }
        assert_eq!(at[1], 10.0, "{at:?}");
        // A step of 0.5 is gone up, along the ground; 1.0 is a wall
        let step = crate::navtable::testing::squares_layered(&[(0, 0, 0.0), (1, 0, 0.5)]);
        let at = lesser_support(Some(&step), None, [0.5, 0.0, 0.5], [1.5, 0.0, 0.5], 10.0);
        assert!(at[1] > 0.4 && at[0] > 1.0, "{at:?}");
        let wall = crate::navtable::testing::squares_layered(&[(0, 0, 0.0), (1, 0, 1.0)]);
        let at = lesser_support(Some(&wall), None, [0.5, 0.0, 0.5], [1.5, 0.0, 0.5], 10.0);
        assert!(at[1] == 0.0 && at[0] <= 1.0, "{at:?}");
        // Off the mesh, the grid's: the cells from z 10 on at 17 with a face at their edge, the rest at 10
        let grid = crate::terrain::Grid::flat(20, 20, 10.0).raised(10, 17.0);
        let at = lesser_support(None, Some(&grid), [2.0, 10.0, 1.0], [2.0, 10.0, 9.0], 60.0);
        assert!(at[1] == 10.0 && at[2] < 5.0, "{at:?}");
    }

    /// A Steelhead's bomb by its table from the player's width at the feet: 8.07 off a bomb on its level takes 800, where the
    /// flat distance had 300; on level ground it reaches 10.6, and from 2 under the feet it is out of reach by 10.6 flat
    #[test]
    fn a_bombs_blast_reaches_the_players_body_by_its_table() {
        let bomb = [-19.9, 15.8, -6.3];
        assert_eq!(super::bomb_blast_takes(bomb, [-21.3, 15.5, -14.2]), 800.0);
        assert_eq!(
            super::bomb_takes(super::flat(bomb, [-21.3, 15.5, -14.2])),
            300.0
        );
        let level = |off: f32| super::bomb_blast_takes([0.0, 10.0, 0.0], [off, 10.0, 0.0]);
        assert_eq!(level(4.0), 1800.0);
        assert_eq!(level(10.5), 300.0);
        assert_eq!(level(10.7), 0.0);
        // Two under the feet: 2.0 more in height, so 10.6 flat is out of it and 10.2 in
        assert_eq!(
            super::bomb_blast_takes([0.0, 8.0, 0.0], [10.6, 10.0, 0.0]),
            0.0
        );
        assert_eq!(
            super::bomb_blast_takes([0.0, 8.0, 0.0], [10.2, 10.0, 0.0]),
            300.0
        );
    }

    use super::*;

    #[test]
    fn blast_bands_include_the_edge_and_do_not_interpolate() {
        for (edge, at, past) in [(1.1_f32, 500., 300.), (2.1, 300., 150.), (5., 150., 0.)] {
            assert_eq!(missile_takes(edge), at);
            assert_eq!(missile_takes(edge.next_up()), past);
        }
        for (edge, at, past) in [(5.0_f32, 1800., 800.), (8., 800., 300.), (10., 300., 0.)] {
            assert_eq!(bomb_takes(edge), at);
            assert_eq!(bomb_takes(edge.next_up()), past);
        }
    }

    #[test]
    fn the_rows_missile_and_the_minds_take_the_same_at_the_capsule() {
        let brain = Brain::new(None);
        let w = Tracker::default()
            .see(&row(1, player([0., 10., 0.]), vec![]))
            .unwrap();
        for (x, y, hp) in [
            (1.6, 10., 500.),
            (2.6, 10., 300.),
            (5.55, 10., 150.),
            (5.55, 8., 0.),
        ] {
            let mut fc = Forecast::new(&w);
            let centre = [x, y, 0.];
            fc.zones.push(Zone {
                centre,
                radius: danger::MISSILE_RADIUS,
                frames: 1.,
                name: "missile",
                hard: true,
            });
            let look = brain.look_at(&w, &fc, &[]);
            let mut st = brain.state_now(&look);
            st.missiles_n = 1;
            st.missiles[0] = Missile {
                place: Some(centre),
                lands_at: 2.,
                ..Missile::default()
            };
            for t in 1..=3 {
                st.t = t;
                brain.what_lands(&look, &mut st, 1);
                assert_eq!(st.lost, hp * t.min(2) as f32);
            }
        }
    }

    /// Up a slope a walker's step is its walk along the ground, its flat part the walk by the
    /// slope's cosine; on the flat and going down it is the step it was
    #[test]
    fn a_step_up_a_slope_is_its_walk_along_the_ground_and_down_one_its_walk_flat() {
        let from = [0.0, 17.0, 0.0];
        let up = uphill(from, [1.0, 17.5, 0.0], 17.5);
        let walk = (up[0] - from[0]).hyp(up[1] - from[1]);
        assert!((walk - 1.0).abs() < 1e-5, "{up:?}");
        assert!((up[0] - 0.5f32.atan().cos()).abs() < 1e-5, "{up:?}");
        let down = uphill(from, [1.0, 16.5, 0.0], 16.5);
        assert_eq!(down, [1.0, 16.5, 0.0]);
        let level = uphill(from, [0.6, 17.0, 0.8], 17.0);
        assert_eq!(level, [0.6, 17.0, 0.8]);
    }
    use crate::brain::{Feet, Layer, Proposal};
    use crate::nav::Nav;
    use crate::terrain::Grid;
    use crate::world::Tracker;
    use crate::world::testing::*;

    #[test]
    fn an_eels_body_rides_where_its_head_went() {
        // Along x, its head first, 1.75 apart; then the head goes 3.5 on and turns 90 degrees for 1.75
        let eel = danger::EelNow {
            points: (0..4).map(|i| [-1.75 * i as f32, 15.5, 0.0]).collect(),
            driver: None,
            hp: 1000,
            still: 0.0,
        };
        let mut trail = eel.points.clone();
        for head in [[1.75, 15.5, 0.0], [3.5, 15.5, 0.0], [3.5, 15.5, 1.75]] {
            trail.insert(0, head);
        }
        let body = trailed_all(&eel, &trail);
        let want = [
            [3.5, 15.5, 1.75],
            [3.5, 15.5, 0.0],
            [1.75, 15.5, 0.0],
            [0.0, 15.5, 0.0],
        ];
        for (b, w) in body.iter().zip(want) {
            assert!(dist(*b, w) < 1e-3, "{body:?}");
        }
    }

    /// A facing speeds up its turn, slows to come onto what is asked without passing it, and stops there
    #[test]
    fn a_velocity_comes_round_to_the_request_by_the_translation_law() {
        let speed = EEL_WALK * 60.0;
        // From rest along the request: 21.6 a second squared, its speed in 15 frames, held there
        let mut v = [0.0, 0.0];
        for _ in 0..14 {
            v = EEL_MOVE.step(v, [1.0, 0.0], speed);
        }
        assert!(
            v[0] < speed && (v[0] - 14.0 * 21.6 / 60.0).abs() < 1e-4,
            "{v:?}"
        );
        v = EEL_MOVE.step(v, [1.0, 0.0], speed);
        assert_eq!(v, [speed, 0.0]);
        // The request turned a quarter: its old velocity is all across, damped by 1.5 a frame; along it starts from rest
        let v = EEL_MOVE.step([speed, 0.0], [0.0, 1.0], speed);
        assert!(
            (v[0] - (speed - 1.5)).abs() < 1e-4 && (v[1] - 0.36).abs() < 1e-4,
            "{v:?}"
        );
        // Going back against it: up by 90 a second squared
        let v = EEL_MOVE.step([-speed, 0.0], [1.0, 0.0], speed);
        assert!((v[0] - (-speed + 1.5)).abs() < 1e-4, "{v:?}");
        // Over its speed: down to it by 1.5 a frame
        let v = EEL_MOVE.step([speed + 1.0, 0.0], [1.0, 0.0], speed);
        assert!((v[0] - speed).abs() < 1e-4, "{v:?}");
    }

    #[test]
    fn a_facing_turns_by_its_law_up_to_its_speed_and_stops_on_what_it_is_asked() {
        let to = [0.0, 1.0];
        let (mut f, mut w) = ([1.0, 0.0], 0.0);
        (f, w) = EEL_TURN.step(f, w, to);
        assert!((w - EEL_TURN.ctrl / 60.0).abs() < 1e-5, "{w}");
        let mut frames = 1;
        let mut most: f32 = 0.0;
        while (f[0] * to[0] + f[1] * to[1]) < 1.0 - 1e-6 && frames < 600 {
            (f, w) = EEL_TURN.step(f, w, to);
            most = most.max(w);
            assert!(
                f[0] * to[1] - f[1] * to[0] >= -1e-4,
                "past it at {frames}: {f:?}"
            );
            frames += 1;
        }
        assert!(
            most <= EEL_TURN.speed + 1e-4 && frames < 600,
            "{most} {frames}"
        );
        // A quarter turn at its 210 degrees a second, which it is at in 4 frames, and braked by 300 a second squared at its end
        assert!((30..=70).contains(&frames), "{frames}");
        for _ in 0..30 {
            (f, w) = EEL_TURN.step(f, w, to);
        }
        assert!(
            w.abs() < 1e-3 && (f[0] * to[0] + f[1] * to[1]) > 1.0 - 1e-5,
            "{w} {f:?}"
        );
        // On the facing, a turn kept from before turns it off the facing first, then is braked back toward it
        let (f, w) = EEL_TURN.step(to, 2.0, to);
        let (sn, cs) = (2.0f32 / 60.0).sin_cos();
        assert!(
            (f[0] - (-sn)).abs() < 1e-5 && (f[1] - cs).abs() < 1e-5,
            "{f:?}"
        );
        assert!(w < 2.0, "{w}");
    }

    /// An Eel's body on its pose ring: its actor going straight along x at 0.0864 a
    /// frame, each point of its body is the middle of the actor's places of its two ages, before
    /// the look as after it
    #[test]
    fn an_eels_body_is_the_middle_of_its_actors_poses_of_so_many_frames_ago() {
        let v = 0.0864;
        let behind = |i: usize| -> f32 {
            let (a, b) = eel_body_ages(i);
            (a + b) as f32 / 2.0
        };
        let eel = danger::EelNow {
            points: core::iter::once([1.5, 15.5, 0.0])
                .chain((0..13).map(|i| [-v * behind(i), 15.5, 0.0]))
                .collect(),
            driver: None,
            hp: 1000,
            still: 0.0,
        };
        let ring: Vec<(i32, [f32; 3])> = (0..=60)
            .step_by(6)
            .map(|t| (t, [v * t as f32, 15.5, 0.0]))
            .collect();
        let body = ringed_all(&eel, &ring, [v * 60.0 + 1.5, 15.5, 0.0], 60);
        assert_eq!(body.len(), 14);
        for i in 0..13 {
            let want = v * (60.0 - behind(i));
            assert!((body[i + 1][0] - want).abs() < 1e-3, "{i} {body:?}");
        }
        assert_eq!(eel_body_ages(0), (0, 30));
        assert_eq!(eel_body_ages(12), (250, 270));
        // Each point's two poses worked out on their own, the older of one the newer of the next where their ages meet: the same body
        // to the bit, before the ring's start and within it
        for t in [0, 7, 30, 60, 75, 300] {
            let shared = ringed_all(&eel, &ring, [1.0, 15.5, 0.0], t);
            let each: Vec<[f32; 3]> = core::iter::once([1.0, 15.5, 0.0])
                .chain((0..13).map(|i| {
                    let (a, b) = eel_body_ages(i);
                    let (p, q) = (
                        eel_actor_at(&eel, &ring, t - a),
                        eel_actor_at(&eel, &ring, t - b),
                    );
                    core::array::from_fn(|j| (p[j] + q[j]) / 2.0)
                }))
                .collect();
            assert_eq!(
                shared
                    .iter()
                    .flatten()
                    .map(|v| v.to_bits())
                    .collect::<Vec<_>>(),
                each.iter()
                    .flatten()
                    .map(|v| v.to_bits())
                    .collect::<Vec<_>>(),
                "{t}"
            );
        }
    }

    /// [`dies_on`]: the head of an Eel killed with the feet off its side comes round to them as it slows, five to six units in all
    #[test]
    fn a_dying_eels_head_comes_round_after_the_feet() {
        let q = [0.0, 0.0, 8.0];
        let (mut at, mut way) = ([0.0; 3], [1.0, 0.0]);
        let mut gone = 0.0;
        for t in (0..72).step_by(6) {
            let was = at;
            (at, way) = dies_on(at, way, q, t as f32, t as f32 + 6.0);
            gone += flat(was, at);
        }
        assert!((5.0..6.0).contains(&gone), "{gone}");
        assert!(way[1] > 0.9 && at[2] > 2.0, "{at:?} {way:?}");
        // Straight ahead of it, straight on
        let (at, way) = dies_on([0.0; 3], [0.0, 1.0], q, 0.0, 24.0);
        assert!(at[0].abs() < 1e-4 && way[1] > 0.999);
    }

    #[test]
    fn in_a_played_job_a_wounded_chum_still_takes_four_hundred() {
        let b = painted();
        let mut chum = salmonid(crate::world::KIND_CHUM, [0., 15.5, 0.], 1000);
        chum.forward = [1., 0., 0.];
        chum.behaviour_state = danger::LESSER_ATTACK;
        chum.state_time = 14.;
        let w = Tracker::default()
            .see(&row(10, player([1., 15.5, 0.]), vec![chum]))
            .unwrap();
        let fc = Forecast::new(&w);
        let mut look = b.look_at(&w, &fc, &[]);
        look.play = true;
        let mut st = b.state_now(&look);
        st.comers[0].exact = true;
        st.comers[0].attack = Some(14.);
        st.comers[0].hp = 100.;
        st.t = 1;
        b.comers_come(&look, &mut st, 1.);
        assert_eq!(st.lost, 400.);
    }

    #[test]
    fn contact_refreshes_recovery_without_a_second_hit_and_exit_allows_another_move() {
        let q = [1.4, 15.5, 0.0];
        let at = [0.0, 15.5, 0.0];
        let kind = crate::world::KIND_CHUM;
        let w = Tracker::default().see(&row(10, player(q), vec![])).unwrap();
        let b = painted();
        let fc = Forecast::new(&w);
        let look = b.look_at(&w, &fc, &[]);
        let mut c = fresh_lesser(kind, 0, at, q);
        let feet = |_: i32| q;
        let step = |c: &mut Comer| {
            b.lesser_frames(
                &look,
                c,
                q,
                (&feet, 0., bite::Form::default(), false),
                None,
                1.,
                false,
                1.,
            )
        };
        c.attack = Some(14.);
        assert!(step(&mut c));
        assert_eq!(c.slow, Some(1.));
        assert!(!step(&mut c));
        assert_eq!(c.slow, Some(1.));
        c.attack = Some(59.);
        assert!(!step(&mut c));
        assert!(c.attack.is_none());
        assert!(!step(&mut c));
        assert_eq!(c.attack, Some(0.));
        assert_eq!(c.slow, Some(3.));
        assert!(!c.attack_hit);
    }

    #[test]
    fn a_cohock_contact_alone_does_not_start_a_roar() {
        let q = [3.0, 15.5, 0.0];
        let w = Tracker::default().see(&row(10, player(q), vec![])).unwrap();
        let b = painted();
        let fc = Forecast::new(&w);
        let look = b.look_at(&w, &fc, &[]);
        let kind = crate::world::KIND_COHOCK;
        let feet = |_: i32| q;
        {
            let mut c = fresh_lesser(kind, 1, [0.0, 15.5, 0.0], q);
            c.attack = Some(LesserBite::of(kind).unwrap().clip(c.attack_left).1 - 1.0);
            c.attack_hit = true;
            c.slow = Some(40.0);
            let step = |c: &mut Comer| {
                b.lesser_frames(
                    &look,
                    c,
                    q,
                    (&feet, 0., bite::Form::default(), false),
                    None,
                    1.,
                    false,
                    1.,
                )
            };
            assert!(!step(&mut c));
            assert!(c.attack.is_none());
            assert!(c.roar <= 0.);
            assert_eq!(c.slow, Some(41.0));
        }
    }

    /// A flat stage about the middle of Spawning Grounds, all of it our ink
    fn painted() -> Brain {
        let mut grid = Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        for x in -60..60 {
            for z in -60..60 {
                b.paint.feet(x as f32, z as f32, 0, 1);
            }
        }
        b
    }

    /// The points near the feet are as far in frames as they are from where the feet are now: 14
    /// frames after the flood, the feet gone 2.4 east meanwhile, none comes nearer than a swim gets
    /// there
    #[test]
    fn a_points_frames_are_from_where_the_feet_are_now() {
        let mut b = painted();
        let chum = || vec![salmonid(crate::world::KIND_CHUM, [6.0, 15.5, 0.0], 1000)];
        let w = Tracker::default()
            .see(&row(100, player([0.0, 15.5, 0.0]), chum()))
            .unwrap();
        b.plan_places(&w, &Forecast::new(&w));
        assert!(b.points.len() > 10, "{}", b.points.len());
        let now = [2.4, 15.5, 0.0];
        let w = Tracker::default()
            .see(&row(114, player(now), chum()))
            .unwrap();
        let fc = Forecast::new(&w);
        let look = b.look_at(&w, &fc, &[]);
        let points = b.best_points(&w, &fc, &look, &[]);
        assert!(!points.is_empty());
        for (d, _) in &points {
            assert!(
                d.frames * crate::brain::SWIM >= dist(now, d.at) - 0.5,
                "{:?}: {} frames for {:.1}",
                d.at,
                d.frames,
                dist(now, d.at)
            );
        }
    }

    /// A missile with its place fixed, landing in 48 frames
    fn landing_at(place: [f32; 3], k: u16) -> gameplay_data::state::Attack {
        let mut m = gameplay_data::state::Attack::unknown(gameplay_data::state::ATTACK_MISSILE, k);
        m.state = 4;
        m.state_time = 24.0;
        m.position = [place[0], place[1] + 20.0, place[2]];
        m.b = place;
        m.r = 0.42;
        m
    }

    /// What lands on the place a move goes to and stays at is no straight line's guess at a way:
    /// the map's way ends there too. A stand 7 off with missiles fixed on it, landing 6 frames
    /// after the feet get there, reads its death, whether or not a zone holds the feet's own spot
    #[test]
    fn a_stand_under_a_fixed_landing_reads_its_death_whether_or_not_the_feet_are_in_a_zone() {
        let stand = [7.0, 15.5, 0.0];
        // Four on the stand, 7 off the feet, no zone of them holding the feet; and eight 2 short of it, 5 off the feet, 300 each at the stand
        for (centre, n) in [(stand, 4), ([5.0, 15.5, 0.0], 8)] {
            let b = painted();
            // Swimming toward it already, so that the feet get there before the landing (from a stand the steering takes its first frames)
            let mut me = player([0.0, 15.5, 0.0]);
            me.velocity = [SWIM, 0.0, 0.0];
            let mut r = row(10, me, vec![]);
            r.attacks = Some((0..n).map(|k| landing_at(centre, k)).collect());
            let w = Tracker::default().see(&r).unwrap();
            let mut p = Proposal::new(Layer::Work, 1.0, "test", "");
            p.feet = Feet::To(stand, 0.6);
            let (sum, o) = b.weighed_for_test(&w, &p);
            let dead = death_price(17_000.0, 5000.0, 0.0);
            assert!(o.dead_at.is_some(), "{centre:?}: {}", o.says());
            assert!(
                sum < -dead * 0.5,
                "{centre:?}: {sum} against a death of {dead}, {}",
                o.says()
            );
        }
    }

    /// A walk on bare ground the frame after a shot keeps the shot's pace for its first 22 frames,
    /// and one long after a shot goes at a walk's own from the first The knock's loss of control by
    /// the game's rule (`knock_weight`): a stick right against a fresh Eel's knock does nothing,
    /// and comes back as the knock and its hold fall by 0.95 a frame; one across it or along it
    /// goes whole
    #[test]
    fn a_stick_against_a_fresh_knock_does_nothing_and_comes_back_as_it_falls() {
        let fresh = [EEL_HEAD_KNOCK, 0.0];
        assert_eq!(knock_weight([-0.15, 0.0], fresh, EEL_KNOCK_HOLD), 0.0);
        assert_eq!(knock_weight([0.0, 0.15], fresh, EEL_KNOCK_HOLD), 1.0);
        assert_eq!(knock_weight([0.15, 0.0], fresh, EEL_KNOCK_HOLD), 1.0);
        let fell = EEL_KNOCK_DECAY.powi(20);
        let later = knock_weight(
            [-0.15, 0.0],
            [EEL_HEAD_KNOCK * fell, 0.0],
            EEL_KNOCK_HOLD * fell,
        );
        assert!(later > 0.6 && later < 0.9, "{later}");
        // Its hold gone, the stick's whole
        assert_eq!(knock_weight([-0.15, 0.0], fresh, 0.005), 1.0);
    }

    /// A bite's knock by the game's law takes the feet into the sea only where its run in the mind,
    /// the stick against the carry, does: an Eel's head's (0.3 a frame falling by 0.95, 6 units in
    /// all) with the sea 4.5 off, not 5.5 off; a Chum's (0.22, 4.4 in all) with the sea 3 off, not
    /// 5 off; a sea past the knock's whole way is not run
    #[test]
    fn a_bites_knock_by_the_law_drowns_the_feet_where_it_carries_them_into_the_sea_against_the_stick()
     {
        let drowns = |sea_from: usize, kind: u8| {
            let mut grid = Grid::flat(240, 240, 15.5);
            grid.ox = -60.0;
            grid.oz = -60.0;
            let b = Brain::new(Some(Nav::new(
                grid.platform((sea_from, 240), (0, 240), 5.0),
                9.0,
            )));
            let mut me = player([0.0, 15.5, 0.0]);
            me.under_feet = 4;
            me.ink = 0.0;
            let w = Tracker::default().see(&row(100, me, vec![])).unwrap();
            let fc = Forecast::new(&w);
            let look = b.look_at(&w, &fc, &[]);
            let st = b.state_now(&look);
            let (pace, hold) = bite_knock(kind).unwrap();
            b.law_drowns(&look, &st, [1.0, 0.0], pace, hold)
        };
        // The grid's cells are half a unit from x -60: the sea from x 4.5 is cell 129, from 5.5 cell 131
        assert!(
            drowns(129, crate::world::KIND_EEL).is_some(),
            "the head's, 4.5 off"
        );
        assert!(
            drowns(131, crate::world::KIND_EEL).is_none(),
            "the head's, 5.5 off"
        );
        assert!(
            drowns(126, crate::world::KIND_CHUM).is_some(),
            "a Chum's, 3 off"
        );
        assert!(
            drowns(130, crate::world::KIND_CHUM).is_none(),
            "a Chum's, 5 off"
        );
        assert!(drowns(150, crate::world::KIND_EEL).is_none(), "15 off");
        assert_eq!(
            bite_knock(crate::world::KIND_COHOCK),
            Some((0.4, LAW_KNOCK_HOLD))
        );
        assert_eq!(bite_knock(crate::world::KIND_STINGER), None);
    }

    #[test]
    fn falling_the_minds_feet_go_as_the_brains_reflexes_take_them() {
        let mut grid = Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        // The sea west of x -2
        let b = Brain::new(Some(Nav::new(grid.platform((0, 116), (0, 240), 5.0), 9.0)));
        let state = |at: [f32; 3], foes: Vec<gameplay_data::state::Entity>| {
            let w = Tracker::default().see(&row(100, player(at), foes)).unwrap();
            let fc = Forecast::new(&w);
            let look = b.look_at(&w, &fc, &[]);
            let mut st = b.state_now(&look);
            st.q = at;
            st.in_air = true;
            st.fall = 0.05;
            st
        };
        // Over the sea: for the nearest land, east
        let land = b.reflex_in_air(&state([-3.0, 17.0, 0.0], vec![]));
        assert!(land.is_some_and(|d| d[0] > 0.9), "for land: {land:?}");
        // High over ground, nothing below: the move's own way
        assert!(b.reflex_in_air(&state([3.0, 18.0, 0.0], vec![])).is_none());
        // A Chum below, west of the feet: off it, east
        let chum = salmonid(crate::world::KIND_CHUM, [1.5, 15.5, 0.0], 1000);
        let st = state([3.0, 18.0, 0.0], vec![chum]);
        assert!(!st.comers.is_empty());
        let off = b.reflex_in_air(&st);
        assert!(
            off.is_some_and(|d| d[0] > 0.9),
            "off what is below: {off:?}"
        );
    }

    /// With the inputs given the feet falling over the sea keep the given form and go the given
    /// way, where the mind's reflex made them a squid going for land ([`Brain::reflex_in_air`]), a
    /// squid's flight holding fire
    #[test]
    fn a_straight_way_to_an_egg_has_the_small_step_on_it() {
        let grid = Grid::flat(40, 40, 15.5).raised(20, 17.0);
        let b = Brain::new(Some(crate::nav::Nav::new(grid, 9.0)));
        let foot = [10.2, 15.5, 9.4];
        let up = b.step_on_the_way(foot, [10.2, 17.0, 14.0]).unwrap();
        assert_eq!((up.base, up.top[1]), ([10.25, 15.5, 9.75], 17.0));
        assert!(up.top[2] > 10.0 && up.top[2] < 11.5);
        // An egg before it, or none on the way
        assert!(
            b.step_on_the_way([10.2, 15.5, 8.2], [10.2, 15.5, 9.0])
                .is_none()
        );
        assert!(b.step_on_the_way(foot, [14.0, 15.5, 9.0]).is_none());
    }

    #[test]
    fn feet_in_a_cell_with_a_face_in_it_get_out_of_it_by_short_steps() {
        // Level ground, a face over the cells from z 10 to 10.5
        let grid = Grid::flat(40, 40, 15.5).face_in_row(20, 15.5, 17.0);
        let b = Brain::new(Some(crate::nav::Nav::new(grid, 9.0)));
        let foot = [10.2, 15.5, 10.2];
        assert!(b.step_free(foot, [1.0, 0.0], 0.1, false));
        assert!(b.step_free(foot, [0.0, -1.0], 0.1, false));
        assert!(b.step_free(foot, [0.0, -1.0], 0.5, false));
        // On along the face or into it, a wall
        assert!(!b.step_free([10.4, 15.5, 10.2], [1.0, 0.0], 0.5, false));
        assert!(!b.step_free([10.2, 15.5, 9.8], [0.0, 1.0], 0.5, false));
    }

    #[test]
    fn feet_past_a_rim_step_back_onto_it_and_nowhere_else() {
        // Ground to z 10, the water after it
        let grid = crate::terrain::Grid::shaped(40, 40, 15.5, 5.0, |_, z| z < 10.0);
        let b = Brain::new(Some(crate::nav::Nav::new(grid, 9.0)));
        let (rim, back) = ([10.2, 15.45, 10.2], [0.0, -1.0]);
        assert!(b.step_free(rim, back, 0.5, false));
        assert!(b.step_free(rim, [-0.707, -0.707], 0.5, false));
        assert!(!b.step_free(rim, [1.0, 0.0], 0.5, false));
        assert!(!b.step_free(rim, [0.0, 1.0], 0.5, false));
        // From the ground on
        assert!(!b.step_free([10.2, 15.5, 9.8], [0.0, 1.0], 0.5, false));
        // The mind has them on the ground that holds the body
        let on = b.rim_of(rim).unwrap();
        assert!(on[2] < 10.0 && on[1] == 15.5 && flat(on, rim) < 0.31);
        assert!(b.rim_of([10.2, 15.5, 9.8]).is_none());
        assert!(b.rim_of([10.2, 15.5, 11.0]).is_none());
    }

    #[test]
    fn a_walk_just_after_a_shot_keeps_the_shots_pace_for_a_while() {
        let walked = |fired: Option<u64>| {
            let mut grid = Grid::flat(240, 240, 15.5);
            grid.ox = -60.0;
            grid.oz = -60.0;
            let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
            b.firing_at = fired;
            let mut me = player([0.0, 15.5, 0.0]);
            me.under_feet = 4;
            // An empty tank, so that the hands walk: with ink, a way over bare ground with the gun free is the run's chain ([`run_camera`])
            me.ink = 0.0;
            // Walking on at the pace it walks at: from a stand the first frames would be the game's steering's ([`STEER`])
            me.velocity = [if fired.is_some() { WALK_FIRING } else { WALK }, 0.0, 0.0];
            let w = Tracker::default().see(&row(100, me, vec![])).unwrap();
            let mut p = Proposal::new(Layer::Work, 1.0, "test", "");
            p.feet = Feet::Dir([1.0, 0.0]);
            let fc = Forecast::new(&w);
            let look = b.look_at(&w, &fc, core::slice::from_ref(&p));
            let mv = b.move_of(&p, &w).unwrap();
            let mut st = b.state_now(&look);
            b.advance(&look, &mut st, &mv, 22, 2, false);
            st.q[0]
        };
        let after = walked(Some(99));
        let long_after = walked(None);
        assert!((after - 22.0 * WALK_FIRING).abs() < 0.2, "{after}");
        assert!((long_after - 22.0 * WALK).abs() < 0.2, "{long_after}");
    }

    /// A way over bare ground with the gun free and ink in the tank is the run's chain, as the
    /// drive's own rule has it: a walk while the camera turns to the way, the chain's pace once it
    /// is within the tap's cone
    #[test]
    fn a_run_over_bare_ground_walks_until_the_camera_is_round_and_then_paints_and_swims() {
        let ran = |aim: [f32; 3]| {
            let mut grid = Grid::flat(240, 240, 15.5);
            grid.ox = -60.0;
            grid.oz = -60.0;
            let b = Brain::new(Some(Nav::new(grid, 15.0)));
            let mut me = player([0.0, 15.5, 0.0]);
            me.under_feet = 4;
            me.velocity = [WALK, 0.0, 0.0];
            me.aim = aim;
            let w = Tracker::default().see(&row(100, me, vec![])).unwrap();
            let mut p = Proposal::new(Layer::Work, 1.0, "test", "");
            p.feet = Feet::Dir([1.0, 0.0]);
            let fc = Forecast::new(&w);
            let look = b.look_at(&w, &fc, core::slice::from_ref(&p));
            let mv = b.move_of(&p, &w).unwrap();
            let mut st = b.state_now(&look);
            b.advance(&look, &mut st, &mv, 60, 6, false);
            st.q[0]
        };
        let on = ran([1.0, 0.0, 0.0]);
        let behind = ran([-1.0, 0.0, 0.0]);
        assert!(on > 60.0 * WALK + 1.0, "{on}");
        // The camera law turns half round in some 12 frames
        assert!(behind < on - 0.2, "{behind} {on}");
    }

    /// A move by the map's way on flat ground from a walk across it is steered as a stick's way is,
    /// on the old way first, and comes to its place: put off the way for good, the feet came to the
    /// end of a climb off its top; a lag along it alone kept nothing of the turn, and such moves
    /// won for it
    #[test]
    fn a_move_by_the_maps_way_from_a_walk_across_it_comes_to_its_place() {
        let mut grid = Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let b = Brain::new(Some(Nav::new(grid, 15.0)));
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 4;
        me.velocity = [WALK, 0.0, 0.0];
        let w = Tracker::default().see(&row(100, me, vec![])).unwrap();
        let fc = Forecast::new(&w);
        let p = Proposal::new(Layer::Work, 1.0, "test", "");
        let look = b.look_at(&w, &fc, core::slice::from_ref(&p));
        let at = [0.0, 15.5, 5.0];
        let mv = Move {
            way: Way::Over(at, 5.0 / WALK),
            swim: false,
            gun: MoveGun::Silent,
            sheer: false,
            does_plan: false,
            ring: Ring::Held,
            then_over: None,
        };
        let mut st = b.state_now(&look);
        st.over = Some((st.q, 0.0, at, 5.0 / WALK));
        b.advance(&look, &mut st, &mv, 30, 6, false);
        // On the old way first, and short of the place
        assert!(st.q[0] > 0.3 && st.q[2] < 30.0 * WALK - 0.2, "{:?}", st.q);
        b.advance(&look, &mut st, &mv, 60, 6, false);
        // There, and on as a kid's stop slides from a walk (a stop from 0.096 in 12 frames and
        // 0.69)
        assert!(flat(st.q, at) < 0.75, "{:?}", st.q);
    }

    /// A move whose look swims its first step with the gun waiting for a boss out of reach goes as
    /// a squid in the hands too: ZL down
    #[test]
    fn a_way_to_a_boss_out_of_reach_that_the_look_swims_is_swum() {
        let mut b = painted();
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 0;
        me.velocity = [SWIM, 0.0, 0.0];
        let stinger = salmonid(KIND_STINGER, [30.0, 15.5, 0.0], 600);
        // And a Chum well behind, for the look to weigh
        let mut chum = salmonid(crate::world::KIND_CHUM, [-12.0, 15.5, 0.0], 1000);
        chum.record = 2;
        let mut swam = 0;
        let mut looked = 0;
        let mut d_last = String::new();
        for f in 10..30u64 {
            let d = b.decide(
                &Tracker::default()
                    .see(&row(f, me, vec![stinger, chum]))
                    .unwrap(),
            );
            if d.risk.looked && d.action.left_stick != Some(crate::control::stick_rest()) {
                looked += 1;
                swam += usize::from(d.action.buttons.contains(&"zl"));
            }
            d_last = format!("{} {} {:?} {}", d.feet, d.gun, d.action.buttons, d.why);
        }
        assert!(
            looked > 10 && swam * 10 >= looked * 8,
            "{swam} of {looked}: {}",
            d_last
        );
    }

    /// A kid walking one way and asked another goes on the old way while the game steers its
    /// velocity round, at most 0.010 a frame (the ground movement's clamp): a right-angle turn from
    /// a walk is where the mind had the feet at full speed on the new way at once, and the chosen
    /// looks kept 2 to 3 off an Eel's head that the real feet did not keep off
    #[test]
    fn a_turn_from_a_walk_goes_on_the_old_way_while_the_game_steers_round() {
        let mut grid = Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let b = Brain::new(Some(Nav::new(grid, 15.0)));
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 4;
        // An empty tank, so that the hands walk: with ink, a way over bare ground with the gun free is the run's chain ([`run_camera`])
        me.ink = 0.0;
        me.velocity = [WALK, 0.0, 0.0];
        let w = Tracker::default().see(&row(100, me, vec![])).unwrap();
        let mut p = Proposal::new(Layer::Work, 1.0, "test", "");
        p.feet = Feet::Dir([0.0, 1.0]);
        let fc = Forecast::new(&w);
        let look = b.look_at(&w, &fc, core::slice::from_ref(&p));
        let mv = b.move_of(&p, &w).unwrap();
        let mut st = b.state_now(&look);
        b.advance(&look, &mut st, &mv, 12, 2, false);
        // The old way: on some 0.6 as it turns; the new: short of 12 frames at a walk
        assert!(st.q[0] > 0.4, "{:?}", st.q);
        assert!(st.q[2] < 12.0 * WALK * 0.75, "{:?}", st.q);
        // And a walk on along the way it goes is as fast as ever
        me.velocity = [0.0, 0.0, WALK];
        let w = Tracker::default().see(&row(100, me, vec![])).unwrap();
        let look = b.look_at(&w, &fc, core::slice::from_ref(&p));
        let mut st = b.state_now(&look);
        b.advance(&look, &mut st, &mv, 12, 2, false);
        assert!((st.q[2] - 12.0 * WALK).abs() < 0.05, "{:?}", st.q);
    }

    /// And in a look that dies after its bites they count nothing more: its death is what they came
    /// to, and counted on top a bite before a death past the sure time made it as dear as one at
    /// once
    #[test]
    fn a_lessers_bite_before_a_looks_death_adds_nothing_to_it_at_hazard_100() {
        let b = Brain::new(Some(Nav::new(Grid::flat(120, 120, 15.5), 15.0)));
        let mut r = row(10, player([30.0, 15.5, 35.4]), vec![]);
        r.quota = 4;
        let w = Tracker::default().see(&r).unwrap();
        let fc = Forecast::new(&w);
        let mut p = Proposal::new(Layer::Work, 1.0, "test", "");
        p.feet = Feet::Stay;
        let look = b.look_at(&w, &fc, core::slice::from_ref(&p));
        let mut st = b.state_now(&look);
        st.dead_at = Some(200);
        let unbitten = b.outcome(&look, &st, [Then::On; 2]).dies;
        st.bitten_spared = 1.0 - BITE_DIES_HIGH;
        assert_eq!(b.outcome(&look, &st, [Then::On; 2]).dies, unbitten);
        // Living, it is its share
        st.dead_at = None;
        let lives = b.outcome(&look, &st, [Then::On; 2]).dies;
        st.bitten_spared = 1.0;
        assert!(lives >= b.outcome(&look, &st, [Then::On; 2]).dies + BITE_DIES_HIGH - 0.01);
    }

    // The east lip has a floor at 19.5 but the wall mask alone did not stop the step that ended
    // inside it.
    #[test]
    fn an_ordinary_step_cannot_land_on_the_east_lip_from_below() {
        for (y, z) in [(15.5, -2.009), (17., -0.009)] {
            let mut grid = Grid::flat(40, 40, y).platform((0, 12), (0, 40), 19.5);
            grid.ox = -30.;
            grid.oz = -10.;
            grid.clear_walls();
            let b = Brain::new(Some(Nav::new(grid, 15.)));
            let q = [-23.6, y, z];
            let mut me = player(q);
            me.under_feet = 4;
            me.velocity = [-WALK, 0., 0.];
            me.ink = 0.;
            let w = Tracker::default().see(&row(100, me, vec![])).unwrap();
            let fc = Forecast::new(&w);
            let look = b.look_at(&w, &fc, &[]);
            let mut mv = stand_move(false);
            mv.way = Way::Along([-1., 0.]);
            let mut st = b.state_now(&look);
            b.advance(&look, &mut st, &mv, 6, 6, false);
            assert_eq!(st.q[1], y, "{:?}", st.q);
            assert!(st.q[0] >= -24. && !st.water && st.over.is_none());
            assert_eq!(b.knocked_to(q, [-1., 0.], 1.), (q, false));
            assert!(!b.air_free(q, [-1., 0.], 0.6));
            assert!(b.step_up_ahead(q, [-1., 0.]).is_none());
        }
    }

    #[test]
    fn a_stride_uses_the_reachable_layer_and_a_jump_needs_a_clear_way() {
        let b = Brain::new(Some(Nav::new(
            Grid::flat(40, 40, 15.5)
                .channel(10, 11, 19.5)
                .channel(11, 20, 17.)
                .with_grate((0, 40), (25, 40), 16.5),
            9.,
        )));
        let q = [5., 15.5, 4.9];
        assert_eq!(b.ground_under([5., 15.5, 13.]), Some(15.5));
        assert!(!b.step_free(q, [0., 1.], 2., false));
        assert!(b.step_up_ahead(q, [0., 1.]).is_none());
        let b = Brain::new(Some(Nav::new(
            Grid::flat(40, 40, 15.5).channel(10, 40, 15.5 + crate::nav::STEP),
            9.,
        )));
        assert!(b.step_free(q, [0., 1.], 0.25, false));
        assert!(b.step_up_ahead(q, [0., 1.]).is_none());
    }

    /// An Eel by its boxes: its head comes on along its way until its box is on the feet standing 6 ahead of its root, and
    /// hurts them once, 500, as it begins to touch them: its root 2.6 off them at its 0.086 a frame, about 39 frames on; not again while
    /// the knock carries them off
    #[test]
    fn an_eels_head_hurts_once_as_its_box_comes_onto_the_feet() {
        // The model's contacts as they are: judged, the envelope widens them ([`envelope`])
        set_envelope_held(true);
        let b = Brain::new(Some(Nav::new(Grid::flat(120, 120, 15.5), 15.0)));
        let mut eel = salmonid(crate::world::KIND_EEL, [30.0, 15.5, 30.0], 5000);
        eel.state_time = 600.0;
        let mut r = row(10, player([30.0, 15.5, 36.0]), vec![eel]);
        r.attacks = Some(
            (0..13)
                .map(|k: u16| gameplay_data::state::Attack {
                    position: [30.0, 19.0, 28.7 - f32::from(k) * 1.7],
                    a: [30.0, 15.5, 28.7 - f32::from(k) * 1.7],
                    ..gameplay_data::state::Attack::unknown(
                        gameplay_data::state::ATTACK_EEL_POINT,
                        k,
                    )
                })
                .collect(),
        );
        let w = Tracker::default().see(&r).unwrap();
        let fc = Forecast::new(&w);
        let mut p = Proposal::new(Layer::Survive, 1.0, "place", "");
        p.feet = Feet::Stay;
        let look = b.look_at(&w, &fc, core::slice::from_ref(&p));
        let mv = b.move_of(&p, &w).unwrap();
        let mut st = b.state_now(&look);
        b.advance(&look, &mut st, &mv, 45, 1, false);
        let hits: Vec<_> = st.foresight.hits[..st.foresight.n]
            .iter()
            .filter(|h| h.kind == crate::world::KIND_EEL)
            .collect();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(
            hits[0].takes == EEL_BITE && (34..=44).contains(&hits[0].at),
            "{hits:?}"
        );
    }

    #[test]
    fn a_crash_spends_one_hit_on_each_receiver_and_spares_the_worker() {
        let b = painted();
        let mut big = salmonid(crate::world::KIND_COHOCK, [4.9, 15.5, 0.], 4000);
        big.record = 34;
        let mut small = salmonid(crate::world::KIND_SMALLFRY, [4.6, 15.5, 0.], 400);
        small.record = 67;
        let mut eel = salmonid(crate::world::KIND_EEL, [1., 15.5, 0.], 5000);
        eel.aim = [20., 17., 0.];
        eel.record = 125;
        let r = row(1, player([4.1, 15.5, 0.]), vec![big, small, eel]);
        let w = Tracker::default().see(&r).unwrap();
        let fc = Forecast::new(&w);
        let look = b.look_at(&w, &fc, &[]);
        let mut st = b.state_now(&look);
        let mut hit = crate::bosslaw::Sweep {
            at: [0., 18., 0.],
            from_y: 20.,
            first: true,
            crash: true,
        };
        let key = (152, 1);
        lid_crush(&b, &look, &mut st, key, hit);
        hit.first = false;
        lid_crush(&b, &look, &mut st, key, hit);
        assert_eq!(st.comers.iter().find(|c| c.record == 34).unwrap().hp, 3000.);
        assert!(!st.comers.iter().any(|c| c.record == 67));
        assert_eq!(st.lost, 0.);
        hit.first = true;
        hit.crash = false;
        lid_crush(&b, &look, &mut st, key, hit);
        assert!(!st.comers.iter().any(|c| c.record == 34));
        assert!(st.boss_of((125, 1)).is_none_or(|b| b.2.is_none()));
        assert_eq!(st.lost, 500.);
        st.q[0] = 3.;
        hit.first = false;
        lid_crush(&b, &look, &mut st, key, hit);
        assert_eq!(st.lost, 500.);
        lid_crush(&b, &look, &mut st, (153, 1), hit);
        assert_eq!(st.lost, 4500.);
    }

    #[test]
    fn an_open_charge_has_one_player_hit_even_with_a_forecast_zone() {
        let b = painted();
        let q = [4.1, 15.5, 0.];
        let mut lid = salmonid(crate::world::KIND_LID, [0., 24.5, 0.], 5000);
        lid.behaviour_state = crate::bosslaw::LID_CHARGE;
        let r = row(10, player(q), vec![lid]);
        let w = Tracker::default().see(&r).unwrap();
        let fc = Forecast::new(&w);
        assert!(fc.zones.iter().any(|z| z.name == "lid"));
        let look = b.look_at(&w, &fc, &[]);
        let mut st = b.state_now(&look);
        for t in 1..=64 {
            st.t = t;
            b.what_lands(&look, &mut st, 1);
        }
        assert_eq!(st.lost, 500.);
    }

    /// A Steelhead's death's blast: a Chum 6 off it and a Cohock 8 off die, a Chum 11 off keeps its
    /// 1000
    #[test]
    fn a_steelheads_death_blasts_the_lessers_within_9() {
        let b = painted();
        let mut chum = salmonid(crate::world::KIND_CHUM, [6.0, 15.5, 0.0], 1000);
        chum.record = 1;
        let mut cohock = salmonid(crate::world::KIND_COHOCK, [0.0, 15.5, 8.0], 4000);
        cohock.record = 2;
        let mut far = salmonid(crate::world::KIND_CHUM, [11.0, 15.5, 0.0], 1000);
        far.record = 3;
        let r = row(10, player([-3.0, 15.5, -3.0]), vec![chum, cohock, far]);
        let w = Tracker::default().see(&r).unwrap();
        let fc = Forecast::new(&w);
        let look = b.look_at(&w, &fc, &[]);
        let mut st = b.state_now(&look);
        let had = st.comers.len();
        death_blast(&look, &mut st, [0.0, 15.5, 0.0]);
        let left: Vec<u16> = st.comers.iter().map(|c| c.record).collect();
        assert!(had >= 3 && left == vec![3], "{had} {left:?}");
    }

    /// A move of standing, its form a squid's or a kid's, its gun silent
    fn stand_move(swim: bool) -> Move {
        Move {
            swim,
            gun: MoveGun::Silent,
            way: Way::Stand,
            sheer: false,
            does_plan: false,
            ring: Ring::Free,
            then_over: None,
        }
    }

    #[test]
    fn a_knock_is_read_off_the_rows_beside_the_feets_own_way() {
        let mut b = Brain::new(None);
        let mut t = Tracker::default();
        let (mut x, mut pace) = (0.0, 0.4);
        for k in 0..6u64 {
            let mut me = player([x, 15.5, 0.0]);
            me.hp = if k == 0 { 1000 } else { 500 };
            me.velocity = [-0.06, 0.0, 0.0];
            let w = t.see(&row(100 + k, me, vec![])).unwrap();
            b.prepare_note(&w);
            if k > 0 {
                let (way, by) = b.blown.expect("a knock");
                assert!(way[0] > 0.99 && (by - pace / EEL_KNOCK_DECAY).abs() < 0.01 || k == 1);
            } else {
                assert_eq!(b.blown, None);
            }
            x += pace - 0.06;
            pace *= EEL_KNOCK_DECAY;
        }
    }

    /// A given shot is spent on a Steel Eel's head as on the stage, no damage done: a Chum 7 ahead
    /// with the Eel's head lying across the line 4 ahead keeps its HP to the trigger held at it,
    /// and loses it with no Eel there (the bot's shots at the Chums beside the Eel's head go into
    /// the head)
    #[test]
    fn a_given_shot_is_spent_on_an_eels_head_in_its_way() {
        let b = painted();
        let chum = salmonid(crate::world::KIND_CHUM, [0.0, 15.5, 7.0], 1000);
        let shoot = |eel: bool| {
            let mut foes = vec![chum];
            if eel {
                let mut e = salmonid(crate::world::KIND_EEL, [0.0, 15.5, 4.0], 5000);
                e.record = 3;
                e.state_time = 600.0;
                foes.push(e);
            }
            let mut r = row(10, player([0.0, 15.5, 0.0]), foes);
            if eel {
                // Its head at x 0 across the line, its body going west
                r.attacks = Some(
                    (0..10)
                        .map(|k: u16| gameplay_data::state::Attack {
                            position: [-1.7 * f32::from(k), 19.0, 4.0],
                            a: [-1.7 * f32::from(k), 15.5, 4.0],
                            ..gameplay_data::state::Attack::unknown(
                                gameplay_data::state::ATTACK_EEL_POINT,
                                k,
                            )
                        })
                        .collect(),
                );
            }
            let w = Tracker::default().see(&r).unwrap();
            let fc = Forecast::new(&w);
            let look = b.look_at(&w, &fc, &[]);
            let mv = Move {
                swim: false,
                gun: MoveGun::Comers,
                way: Way::Stand,
                sheer: false,
                does_plan: false,
                ring: Ring::Free,
                then_over: None,
            };
            let q = w.pos();
            let point = [0.0, 15.5 + crate::tactics::BODY, 7.0];
            let pitch = gun::solve(q, toward(q, point), point)
                .pitch
                .clamp(-1.0, 1.0);
            let mut st = b.state_now(&look);
            st.on = Some(1);
            st.shots_due = 0.0;
            set_given(Some(crate::hands::Inputs {
                zr: true,
                ..Default::default()
            }));
            for _ in 0..16 {
                st.aim_ahead = crate::control::AimAhead::of_aim([0.0, 0.0, 1.0], pitch);
                b.advance(&look, &mut st, &mv, 1, 1, false);
            }
            set_given(None);
            st.comers
                .iter()
                .find(|c| c.record == 1)
                .map_or(0.0, |c| c.hp)
        };
        assert_eq!(shoot(true), 1000.0);
        assert!(shoot(false) < 1000.0);
    }

    /// A death in the last wave costs what it does at the job's start, to its last second: it loses
    /// the clear all the same
    #[test]
    fn a_death_in_the_last_wave_costs_what_it_does_at_the_jobs_start_and_earlier_waves_keep_their_price()
     {
        let start = death_price(18_000.0, 6000.0, 0.0);
        for (left, plan) in [
            (60.0, 0.0),
            (900.0, 0.0),
            (3000.0, 1.0),
            (4000.0, 2.0),
            (6000.0, 0.0),
        ] {
            let late = death_price(left, left, plan);
            assert!(
                late >= start,
                "{left} frames left, a plan of {plan}: {late} against {start} at the start"
            );
        }
        assert!(death_price(60.0, 60.0, 0.0) > 10.0 * EGG_VALUE);
        // Wave 2: the time left
        for (left, wave_left, plan) in [
            (6060.0_f32, 60.0_f32, 0.0_f32),
            (9000.0, 3000.0, 1.0),
            (12_000.0, 6000.0, 0.5),
        ] {
            let looked = wave_left.min(crate::schedule::LOOKS);
            let before = EGG_VALUE
                * (plan + JOB_EGG_RATE * (left - looked) / 60.0).max(JOB_EGG_RATE * left / 60.0);
            assert_eq!(
                death_price(left, wave_left, plan),
                before,
                "{left} {wave_left} {plan}"
            );
        }
    }

    /// Shares of a death add up as chances: a look dies once, whatever it comes to
    #[test]
    fn death_shares_make_one_death_at_most() {
        let dead: f32 = 18_000.0;
        // A knock nearly sure, a dead end, and the look's own death
        let mut spared: f32 = 0.05;
        let all = dead * (1.0 - spared)
            + death_part(&mut spared, dead, 0.6)
            + death_part(&mut spared, dead, 1.0);
        assert!(all <= dead + 1e-2, "{all}");
        let mut spared: f32 = 1.0;
        let two = death_part(&mut spared, dead, 0.5) + death_part(&mut spared, dead, 0.5);
        assert!((two - dead * 0.75).abs() < 1e-2, "{two}");
    }

    /// Feet on a step's top over an Eel's head below are bitten up it as often as kept feet were at
    /// each distance: within 150 frames standing 3.5 off a tenth of the time at most, at 2.5 off
    /// two in three, and from under 2 nearly always
    #[test]
    fn an_eels_head_below_bites_feet_up_a_step_as_often_as_kept_ones_were() {
        let within = |off: f32| 1.0 - (-eel_up_bites(off) * 150.0).exp();
        assert!(within(3.5) <= 0.1, "{}", within(3.5));
        assert!(within(2.5) < 0.7, "{}", within(2.5));
        assert!(within(1.5) > 0.9, "{}", within(1.5));
        assert!(within(6.5) == 0.0, "{}", within(6.5));
    }

    /// Its ground left held it no nearer, and put it as far off as that ground was long while the
    /// feet were still up, 26 off, where it stayed once they came down
    #[test]
    fn an_eels_head_held_off_feet_up_a_step_waits_where_it_is_for_them_to_come_down() {
        let grid = Grid::flat(200, 200, 15.5).raised(140, 17.0);
        let (nx, nz) = (grid.nx, grid.nz);
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        let f = 400;
        let head = [30.0, 15.5, 65.0];
        let mut times = alloc::vec![0.0f32; nx * nz];
        for iz in 0..nz {
            for ix in 0..nx {
                let q = [(ix as f32 + 0.5) * 0.5, 15.5, (iz as f32 + 0.5) * 0.5];
                let walk = flat(q, head) / danger::EEL_SPEED;
                times[iz * nx + ix] = if iz < 140 { walk } else { 300.0 + walk };
            }
        }
        b.eel_ground = Some((alloc::sync::Arc::new(times), f));
        let me = player([30.0, 17.0, 71.0]);
        let mut eel = salmonid(crate::world::KIND_EEL, [30.0, 15.5, 63.5], 5000);
        eel.state_time = 600.0;
        eel.aim = [30.0, 17.0, 63.5 - 12.0 * 1.7];
        let mut r = row(f, me, vec![eel]);
        r.attacks = Some(
            (0..13)
                .map(|k: u16| gameplay_data::state::Attack {
                    position: [30.0, 19.0, 63.5 - f32::from(k) * 1.7],
                    a: [30.0, 15.5, 63.5 - f32::from(k) * 1.7],
                    ..gameplay_data::state::Attack::unknown(
                        gameplay_data::state::ATTACK_EEL_POINT,
                        k,
                    )
                })
                .collect(),
        );
        let w = Tracker::default().see(&r).unwrap();
        let mut p = Proposal::new(Layer::Work, 1.0, "place", "");
        p.feet = Feet::To([33.0, 15.5, 67.0], 0.5);
        let (_, o) = b.weighed_for_test(&w, &p);
        let first = o.foresight.hits[..o.foresight.n]
            .iter()
            .filter(|h| h.kind == crate::world::KIND_EEL)
            .map(|h| h.at)
            .min();
        assert!(
            first.is_some_and(|t| t <= 120),
            "{first:?} {:?}",
            o.foresight.eel
        );
    }

    /// An Eel's head 12 off feet standing on its level, on open ground at 22.5 degrees off the
    /// grid's ways: over the first stage it comes straight at them at its pace
    #[test]
    fn an_eels_head_on_open_ground_comes_straight_at_feet_on_its_level_at_its_pace() {
        let mut b = Brain::new(Some(Nav::new(Grid::flat(200, 200, 15.5), 15.0)));
        let feet = [30.0, 15.5, 30.0];
        let u = [22.5f32.to_radians().cos(), 22.5f32.to_radians().sin()];
        let front = [feet[0] + 12.0 * u[0], feet[2] + 12.0 * u[1]];
        let pos = [front[0] + 1.5 * u[0], 15.5, front[1] + 1.5 * u[1]];
        let mut eel = salmonid(crate::world::KIND_EEL, pos, 5000);
        eel.state_time = 600.0;
        eel.forward = [-u[0], 0.0, -u[1]];
        eel.aim = [pos[0] + 22.0 * u[0], 17.0, pos[2] + 22.0 * u[1]];
        let mut r = row(400, player(feet), vec![eel]);
        r.attacks = Some(
            (0..13)
                .map(|k: u16| {
                    let along = f32::from(k) * 1.7;
                    gameplay_data::state::Attack {
                        position: [pos[0] + along * u[0], 19.0, pos[2] + along * u[1]],
                        a: [pos[0] + along * u[0], 15.5, pos[2] + along * u[1]],
                        ..gameplay_data::state::Attack::unknown(
                            gameplay_data::state::ATTACK_EEL_POINT,
                            k,
                        )
                    }
                })
                .collect(),
        );
        let w = Tracker::default().see(&r).unwrap();
        b.plan_eel(&w, &Forecast::new(&w));
        let mut p = Proposal::new(Layer::Work, 1.0, "stay", "");
        p.feet = Feet::Stay;
        let (_, o) = b.weighed_for_test(&w, &p);
        let ends = o.foresight.ends[0] as f32;
        let off = o.foresight.eel[0].map(|e| e[2]);
        assert!(
            ends >= 40.0 && off.is_some_and(|off| off <= 12.0 - danger::EEL_SPEED * ends + 0.1),
            "{ends} {off:?} {:?}",
            o.foresight.eel
        );
    }

    /// A Stinger killed in a look that then dies counts nothing, and the same kill in a look that lives counts
    #[test]
    fn a_stinger_killed_in_a_look_that_dies_counts_nothing_at_hazard_100() {
        if !crate::world::testing::tables_here() {
            return;
        }
        let b = Brain::new(Some(Nav::new(Grid::flat(200, 200, 15.5), 15.0)));
        let me = player([30.0, 15.5, 30.0]);
        let mut stinger = salmonid(KIND_STINGER, [30.0, 15.5, 45.0], 3000);
        stinger.behaviour_state = STINGER_SHOT;
        let mut r = row(10, me, vec![stinger]);
        r.quota = 4;
        let w = Tracker::default().see(&r).unwrap();
        assert!(crate::schedule::high_hazard(&w));
        let fc = Forecast::new(&w);
        let (look, _, mut st) = standing_on_boss(&b, &w, &fc, [30.0, 20.0, 45.0], true);
        let lives = b.outcome(&look, &st, [Then::On; 2]).terms.boss;
        assert!(lives > 0.0, "{lives}");
        st.dead_at = Some(200);
        assert_eq!(b.outcome(&look, &st, [Then::On; 2]).terms.boss, 0.0);
    }

    /// A boss's shot in its window as a move standing at the feet, its look, the move and the mind's state at the look's start with the gun on
    /// the boss and its kill done there when `killed`
    fn standing_on_boss<'a>(
        b: &Brain,
        w: &'a World,
        fc: &'a Forecast,
        point: [f32; 3],
        killed: bool,
    ) -> (Look<'a>, Move, State) {
        let mut shot =
            crate::brain::Shot::at(crate::brain::GunClass::Window, &w.foes[0], point, 1.0);
        shot.window = Some((0.0, 300.0));
        let mut p = Proposal::new(Layer::Window, 1.5, "fight", "");
        p.feet = Feet::Stay;
        p.shot = Some(shot);
        let look = b.look_at(w, fc, core::slice::from_ref(&p));
        let mv = b.move_of(&p, w).expect("a move");
        let MoveGun::Boss(boss) = mv.gun else {
            panic!("the gun on the boss: {:?}", mv.gun);
        };
        let mut st = b.state_now(&look);
        st.boss = Some(boss);
        st.boss_left = if killed { 0.0 } else { boss.frames };
        st.boss_dead = killed.then_some(0);
        (look, mv, st)
    }

    #[test]
    fn the_lids_edge_is_survivable_and_the_ball_can_only_shove() {
        let hit = |name, d| {
            super::zone_takes(
                &danger::Zone {
                    centre: [0.; 3],
                    radius: 5.,
                    frames: 1.,
                    hard: true,
                    name,
                },
                d,
            )
        };
        assert_eq!(hit("lid", 3.), 4000.);
        assert_eq!(hit("lid", 3.0_f32.next_up()), 500.);
        assert_eq!(hit("maws", 0.), 10000.);
        assert_eq!(hit("flipper", 0.), 1800.);
        assert_eq!(hit("shot", 0.), 0.);
        assert_eq!(hit("drill", 0.), 50.);
        let drill = danger::drill([0.; 3], 1.);
        assert!(drill.holds([2., 0., 0.], 0.));
        assert!(!drill.holds([0., 4., 0.], 0.));
    }

    /// The feet in a downed Scrapper's front with the look's gun having killed it: its front hits no more, where it hit 9 frames in and every 45
    /// after
    #[test]
    fn a_downed_scrappers_front_hits_no_more_once_the_mind_has_killed_it() {
        let b = Brain::new(Some(Nav::new(Grid::flat(200, 200, 15.5), 15.0)));
        let me = player([30.0, 15.5, 31.5]);
        let mut scrapper = salmonid(crate::world::KIND_SCRAPPER, [30.0, 15.5, 30.0], 5000);
        scrapper.behaviour_state = crate::tactics::SCRAPPER_DOWNED;
        let w = Tracker::default()
            .see(&row(10, me, vec![scrapper]))
            .unwrap();
        let fc = Forecast::new(&w);
        assert!(
            fc.zones
                .iter()
                .any(|z| z.name == danger::SCRAPPER_DOWN_FRONT && z.holds(me.position, 0.0))
        );
        let (look, mv, mut st) = standing_on_boss(&b, &w, &fc, [30.0, 16.5, 30.0], true);
        b.advance(&look, &mut st, &mv, 120, 2, false);
        assert_eq!(st.front, 0.0);
    }

    /// A step's top 14 off an Eel's head below it, its body 11.7 behind the head: a shot held for
    /// its tail coming on past the head toward where the head turns has the look's tail go that way
    /// too, in reach of the top 20 along, where along its body alone it stopped where the head is
    /// now, out of reach
    #[test]
    fn the_looks_eel_tail_goes_on_past_its_head_where_the_shot_has_it_go() {
        let grid = Grid::flat(200, 200, 15.5).raised(140, 17.0);
        let b = Brain::new(Some(Nav::new(grid, 15.0)));
        let me = player([30.0, 17.0, 70.5]);
        let mut eel = salmonid(crate::world::KIND_EEL, [30.0, 15.5, 54.5], 5000);
        // Grown: its tail follows its head (`danger::EEL_TAIL_STILL`)
        eel.state_time = 600.0;
        eel.aim = [30.0, 17.0, 54.5 - 6.0 * 1.7];
        let mut r = row(10, me, vec![eel]);
        r.attacks = Some(
            (0..7)
                .map(|k: u16| gameplay_data::state::Attack {
                    position: [30.0, 19.0, 54.5 - f32::from(k) * 1.7],
                    a: [30.0, 15.5, 54.5 - f32::from(k) * 1.7],
                    ..gameplay_data::state::Attack::unknown(
                        gameplay_data::state::ATTACK_EEL_POINT,
                        k,
                    )
                })
                .collect(),
        );
        let w = Tracker::default().see(&r).unwrap();
        let fc = Forecast::new(&w);
        let mut shot = crate::brain::Shot::at(
            crate::brain::GunClass::Window,
            &w.foes[0],
            [30.0, 17.0, 62.0],
            crate::tactics::EEL_DRIVER_WIDE,
        );
        shot.hold_fire = true;
        shot.window = Some((0.0, 400.0));
        shot.tail_toward = Some([30.0, 15.5, 67.0]);
        let mut p = Proposal::new(Layer::Window, 1.5, "eel_climb", "");
        p.feet = Feet::Stay;
        p.shot = Some(shot);
        let look = b.look_at(&w, &fc, core::slice::from_ref(&p));
        let boss = b.boss_shots(&shot, &w).expect("a boss's shots");
        let t = 20.0 / danger::EEL_SPEED;
        assert!(b.boss_tells(&look, &boss, me.position, t, None));
        let along_its_body = BossShots {
            tail_toward: None,
            receiver: 1.0,
            ..boss
        };
        assert!(!b.boss_tells(&look, &along_its_body, me.position, t, None));
    }

    /// An Eel's driver 2 behind its tail's last point, the tail going on away from feet behind it:
    /// the look has the driver in reach where it is, 1 short of the reach 12 frames on, where at
    /// the tail's point it was 1 past it, and as long as the real one With no target the Eel goes
    /// on along its facing at its walk, on its ground, and does not turn
    #[test]
    fn an_eel_with_no_target_goes_on_along_its_facing_at_its_walk() {
        let cells: Vec<(i32, i32)> = (0..40).flat_map(|x| (0..40).map(move |z| (x, z))).collect();
        let t = crate::navtable::testing::squares(&cells);
        let fwd = [0.6, 0.8];
        let (mut c, _) = fresh_eel([5.0, 0.0, 5.0], fwd, 0);
        let before = eel_actor(&c);
        eel_waits(&t, &mut c, 30);
        let after = eel_actor(&c);
        let go = [after[0] - before[0], after[2] - before[2]];
        assert!(
            (go[0].hypot(go[1]) - 30.0 * EEL_WALK).abs() < 1e-3,
            "{go:?}"
        );
        assert!((go[0] * fwd[1] - go[1] * fwd[0]).abs() < 1e-4, "{go:?}");
        assert_eq!(c.fwd, fwd);
        assert!(after[1].abs() < 1e-4, "{after:?}");
    }

    #[test]
    fn the_looks_eel_driver_rides_behind_its_tail_where_it_is() {
        let grid = Grid::flat(200, 200, 15.5);
        let b = Brain::new(Some(Nav::new(grid, 6.5)));
        let tail_z = 54.5 - 6.0 * 1.7;
        let driver_z = tail_z - 2.0;
        // The feet behind its tail at the edge of the reach of a driver where its tail's point is now
        let up = 17.0 - (15.5 + gun::MUZZLE_UP);
        let reach = gun::reach_over(up) + crate::tactics::EEL_DRIVER_WIDE;
        let me = player([30.0, 15.5, tail_z - reach]);
        let mut eel = salmonid(crate::world::KIND_EEL, [30.0, 15.5, 54.5], 5000);
        eel.state_time = 600.0;
        eel.aim = [30.0, 17.0, driver_z];
        let mut r = row(10, me, vec![eel]);
        r.attacks = Some(
            (0..7)
                .map(|k: u16| gameplay_data::state::Attack {
                    position: [30.0, 19.0, 54.5 - f32::from(k) * 1.7],
                    a: [30.0, 15.5, 54.5 - f32::from(k) * 1.7],
                    ..gameplay_data::state::Attack::unknown(
                        gameplay_data::state::ATTACK_EEL_POINT,
                        k,
                    )
                })
                .collect(),
        );
        let w = Tracker::default().see(&r).unwrap();
        let fc = Forecast::new(&w);
        let eel_now = fc.eel.as_ref().expect("an Eel");
        // Where it rides: from its place to the tail's point, then on along the body as much later
        let at = |t: f32| eel_now.under_driver(t, None);
        assert!((at(0.0)[2] - driver_z).abs() < 1e-3);
        assert!((at(1.0 / danger::EEL_SPEED)[2] - (driver_z + 1.0)).abs() < 1e-3);
        assert!((at(3.0 / danger::EEL_SPEED)[2] - (tail_z + 1.0)).abs() < 1e-3);
        let mut shot = crate::brain::Shot::at(
            crate::brain::GunClass::Window,
            &w.foes[0],
            [30.0, 17.0, driver_z],
            crate::tactics::EEL_DRIVER_WIDE,
        );
        shot.window = Some((0.0, 400.0));
        let mut p = Proposal::new(Layer::Window, 1.5, "eel", "");
        p.feet = Feet::Stay;
        p.shot = Some(shot);
        let look = b.look_at(&w, &fc, core::slice::from_ref(&p));
        let boss = b.boss_shots(&shot, &w).expect("a boss's shots");
        let t = 1.0 / danger::EEL_SPEED;
        assert!(!gun::reaches(
            me.position,
            eel_now.driver_over(eel_now.tail_in(t)),
            crate::tactics::EEL_DRIVER_WIDE
        ));
        assert!(b.boss_tells(&look, &boss, me.position, t, None));
        // And it leaves the reach as the real one does, 1 on past the tail's point now
        assert!(!b.boss_tells(&look, &boss, me.position, 3.2 / danger::EEL_SPEED, None));
    }

    /// Every boss in the mind: the gun's boss put by keeps its kill as far as it got and its shots
    /// on their way, the one taken up comes with its own, and the gun on none holds them all
    #[test]
    fn a_boss_put_by_keeps_its_kill_as_far_as_it_got() {
        use crate::world::KIND_STINGER;
        let b = painted();
        let mut far = salmonid(KIND_STINGER, [-8.0, 15.5, 0.0], 600);
        far.record = 2;
        let r = row(
            10,
            player([0.0, 15.5, 0.0]),
            vec![salmonid(KIND_STINGER, [8.0, 15.5, 0.0], 600), far],
        );
        let w = Tracker::default().see(&r).unwrap();
        let fc = Forecast::new(&w);
        let goals = crate::goals::list(&b, &w, &fc);
        let shots: Vec<BossShots> = goals
            .iter()
            .filter_map(|g| g.shot)
            .filter_map(|s| b.boss_as_shot(&s, &w))
            .collect();
        assert_eq!(shots.len(), 2, "both Stingers' shots");
        let (x, y) = (shots[0], shots[1]);
        let look = b.look_at(&w, &fc, &[]);
        let mut st = b.state_now(&look);
        st.held = vec![Held::fresh(x), Held::fresh(y)];
        st.take_up(Some(x.key));
        assert_eq!(
            (st.boss.map(|b| b.key), st.boss_left),
            (Some(x.key), x.frames)
        );
        st.boss_left -= 10.0;
        st.in_flight[0] = (5.0, 30.0);
        st.in_flight_n = 1;
        st.take_up(Some(y.key));
        assert_eq!(
            (st.boss.map(|b| b.key), st.boss_left, st.in_flight_n),
            (Some(y.key), y.frames, 0)
        );
        st.take_up(Some(x.key));
        assert_eq!(
            (st.boss_left, st.in_flight_n, st.in_flight[0]),
            (x.frames - 10.0, 1, (5.0, 30.0))
        );
        st.take_up(None);
        assert!(st.boss.is_none() && st.held.len() == 2);
        assert_eq!(
            st.boss_of(x.key).map(|(_, left, dead)| (left, dead)),
            Some((x.frames - 10.0, None))
        );
    }
}
