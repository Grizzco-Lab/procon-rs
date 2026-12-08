//! The forward check: every decision of the feet goes through it, in one place. Each move there is to make now is taken
//! five seconds on in the mind, as the first of a few: then to the eggs, or standing and shooting, or getting away, or on
//! with what it was, whichever comes out best, in steps that grow coarser further out. What comes on meanwhile comes on:
//! Chums and Cohocks by the chase model and their measured bites, a Maws and an Eel's head after the feet, a Steelhead's
//! bomb by its cycle, zones at their times; the ground as it is, falls included, onto whatever ink or water is under them;
//! eggs that lie there and what can be banked by then, and the gun as it fires.
//!
//! All the moves there are weigh in one sum, and the best goes: what the tactics propose, standing with the trigger held, backing
//! firing and swimming off along each way, which are no rules of their own. The sum is eggs banked and on the way, HP and a
//! death, which ends the job and all it could still bring, what is left near the feet at the end and what is dead, and when
//! the plan's first task gets done, so a window far off costs nothing and a closing one a lot. Half a second on is foreseen,
//! such as a fall off a Fish Stick into the lessers under it, and five seconds on too, and decisions are weighed, not fixed
//! by rules. The layers only say what goes first when the sum has nothing to say, by a small margin; what is
//! not weighed is what cannot be: a sequence begun, as a bomb in hand, a wall, a roll, the sea.
//!
//! Constants are marked as in [`crate::tactics`]: F fitted on rows, R read, G a guess.

use crate::brain::{
    Brain, DEPOSIT_NEAR, EGGS_ONLY, Feet, GunClass, INK_FLOOR, Layer, Name, Proposal, SWIM,
    WADE_TAPPED, WALK, WALK_FIRING,
};
use crate::danger::{self, EEL_HEAD_RADIUS, EEL_SPEED, Forecast, Zone};
use crate::geom::{dist, finite, flat, toward, unit2};
use crate::gun;
use crate::paint::Owner;
use crate::tactics::{PILLAR_TOP, STINGER_SHOT};
use crate::world::{KIND_FLYFISH, KIND_MAWS, KIND_STEELHEAD, KIND_STINGER, World};
use gameplay_data::state::EGG_WAIT;

/// The stages of a plan: frames, and how long a step of the mind is in them. Five seconds in all: the look ahead is a long one
const STAGES: [(i32, i32); 3] = [(45, 6), (90, 12), (165, 24)];
/// Further out the world will have changed: what is lost counts for this much from these frames on (G)
const LATER: [(i32, f32); 2] = [(120, 0.7), (200, 0.5)];
/// Past this a death in the mind is not sure enough to turn a move down for, and counts for this much (G)
const DEAD_SURE: i32 = 180;
const DEAD_LATER: f32 = 0.6;
/// A move's sum is read over the frames: with each frame's look it swings by hundreds from what falls a step this way or that (job 686: over 120 on 11% of the frames, over
/// 450 on 3%), and the best of 8 ways on such sums changes hundreds of times a minute, where going on one way for half a second is what makes any way a good one. The
/// share of a new reading that a frame takes in (F: on job 686's rows the way changed 185 times a minute at a margin of 120 on the bare sums, 59 at a share of 0.25, 39
/// at 0.1; G), how long a move unread is forgotten after, and a plan's death this soon is read as it is
const SUM_SHARE: f32 = 0.15;
const SUM_GAP: u64 = 5;
const SUM_DEAD_SOON: i32 = 60;
/// How many plans go on to the last stage from each first move
const PLANS_KEPT: usize = 2;
/// The feet in the air: gravity a frame on a fall (F: from 0.022, 0.114 at 14 frames, 10 units in 57), and how much they
/// still go along it (F: 1.1 to 4.8 units in those 57)
const FALL_FROM: f32 = 0.02;
const FALL_G: f32 = 0.0068;
const AIR_ALONG: f32 = 0.06;
/// The same as a squid, ZL held through the fall (F: the player's, 0.098 to 0.135 over the whole of it)
const AIR_SQUID: f32 = 0.1;
/// How near its place a jump of a path goes, in the mind's steps
const JUMP_AT: f32 = 1.2;
/// How far from the feet the gaps that are looked at go from
pub(crate) const JUMPS_FROM: f32 = 8.0;
/// Frames on landing that the feet go nowhere: down among what stands under a height, on what is mostly the enemy's ink
/// (G; seen, job 452: at 0.03 to 0.04 for its last two bites)
const LANDING: f32 = 12.0;
/// A step down from this much is in the air, and from this much over the sea no walk into it
const IN_THE_AIR: f32 = 0.1;
const OFF_A_HEIGHT: f32 = 1.0;
/// How far over the feet a step is taken in stride, and what a wall takes up over that (as [`crate::nav`])
const STEP_UP: f32 = 0.6;
/// A Fish Stick's top: how wide, and how far under it the feet still count as on it
const COLUMN_ON_TOP: f32 = 3.0;
const COLUMN_UNDER: f32 = 0.6;
/// How far from its axis its top stops a line, and its stem (F: feet at the top's height p99 at 2.2 and at most 3.4 off it; lessers
/// stand 1.8 and more off it at its foot, feet 1.2 and more)
const COLUMN_TOP_WIDE: f32 = 2.7;
const COLUMN_STEM: f32 = 1.2;
/// How far over its feet a lesser is shot at, and how often a line of the mind is looked along (G)
const AIM_UP: f32 = 0.6;
const LINE_STEP: f32 = 1.0;
/// What leaving a Fish Stick's top costs, in HP: the long way back up to what is there, for the player a thing to avoid
const COLUMN_LEFT: f32 = 250.0;
/// And for each egg left up there
const COLUMN_EGG_LEFT: f32 = 200.0;
const WALL_FROM: f32 = 0.6;
const WALL_TO: f32 = 1.4;
/// A way that meets what stands in it turns, as the feet will, by sine and cosine: on, then the nearer turns
const TURNS: [(f32, f32); 5] = [
    (0.0, 1.0),
    (0.707, 0.707),
    (-0.707, 0.707),
    (1.0, 0.0),
    (-1.0, 0.0),
];
/// A bite: it begins at a Salmonid's reach and it goes on coming at this speed until it lands, this far over or under
/// the feet at most, and how long it is before it comes on again (G)
const BITE_LUNGE: f32 = 0.05;
const BITE_HIGH: f32 = 2.5;
/// What walks under a squid held on a wall reaches it after this long, frames: the longest one was seen under one, 2.5 and more over it,
/// and did not hit (F: 2,499 kept jobs, 31 such spells, none hit; nothing seen past that)
const WALL_REACHES: f32 = 61.0;
/// How near the feet what comes up its ramp is on their level
const RAMP_ARRIVES: f32 = 1.0;
const BITE_REST: f32 = 60.0;
/// What of a job's end a bite on a Fish Stick's top is (F: jobs of b101 to b121, 25 bites up there, 21 off the top within a
/// second, 16 of those dead within 4 s; knocked down among them is a death almost at once)
const KNOCKED_OFF_DIES: f32 = 0.65;
/// A bite's knock: how far on it carries the feet, and how much of a job's end it is when that is over the sea (F: drowned in 12 of
/// 56 jobs from b105 to b113, most of them at more than a bite's HP; seen, job 537: 562 HP, a Chum's knock at the edge, gone in 40
/// frames; job 670: 3.7 units from the top of a Fish Stick's foot at full HP; job 644: 6 from a Cohock's)
const KNOCK_GOES: f32 = 4.0;
const KNOCKED_IN_DIES: f32 = 0.7;
/// How near under feet over it a Salmonid comes
const UNDER_FEET: f32 = 0.8;
/// Within this of its reach it counts as there (for the steps' sums)
const REACHED: f32 = 0.01;
/// This near past its reach the steps of the mind stay fine
const CLOSE: f32 = 3.0;
/// What stands in its straight way has a Salmonid go round: this much of its speed gets on with it (G)
const GOING_ROUND: f32 = 0.5;
/// One coming up what the feet stand on, as a row shows it (`danger::LESSER_LEAP`): how fast, and from how far under it is up
/// (F: jobs of b105 on, 128 rises with the feet on a Fish Stick's top: the state 2 frames before the height moves, then 50
/// frames to the top's height, p10 49; 118 got there, 9 fell back; of 33 bites up there 29 had one seen rising, the earliest a
/// median of 84 frames before; one rising is in the game state, so it is answered at once). A crowd merely
/// standing at the foot does not come up in the mind: its 5 s there were no warning of anything
const LEAP_SPEED: f32 = 0.18;
const LEAP_REACH: f32 = 2.2;
/// Frames up there before it comes on, with its windup its bite's 34 (F: the rise's start to the first bite, median 84)
const LEAP_LANDS: f32 = 18.0;
/// A Maws under the ground: how fast it comes (F: 0.153), from how far it comes up, its windup and what it takes (F, R)
const MAWS_SPEED: f32 = 0.15;
const MAWS_REACH: f32 = 4.0;
const MAWS_WINDUP: f32 = 60.0;
const MAWS_BITE: f32 = 1000.0;
/// A Maws' states coming up, in which it is a zone
const MAWS_UP: [u8; 2] = [5, 6];
/// An Eel's head after the feet: what it takes (F: 500)
const EEL_BITE: f32 = 500.0;
/// A Flyfish's salvo before it shows: its launchers' frames into their state of firing (S: left and right, 8 in all; L: seen at 182 to 322), its
/// states of that and after it and how long they and the one before take, frames from a missile showing to its place being fixed and from
/// there to its landing (F: 420 missiles, the first a median of 95, p10 47, p90 154, by how far it has to come; 73), and what it takes where
/// it lands (F: within 5.5 off 150 at a share of about 0.6, 0.08 to 6, none past that). Each lands where the feet were 73 frames before: the
/// feet get off it only at 0.08 and more, a walk firing just not, the enemy's ink no way (F: the speed of those hit a median of 0.073, of
/// the others 0.095), and the ground there goes to the enemy, so a way out that looks open is not one, and getting away is planned early
const SALVO_LEFT: [f32; 4] = [200.0, 240.0, 280.0, 320.0];
const SALVO_RIGHT: [f32; 4] = [180.0, 220.0, 260.0, 300.0];
const FLYFISH_SHOT: u8 = 5;
const FLYFISH_AFTER: u8 = 6;
const FLYFISH_AFTER_FRAMES: f32 = 129.0;
const FLYFISH_MOVES_FRAMES: f32 = 291.0;
const MISSILE_FIXED_AFTER: f32 = 95.0;
const MISSILE_FIXED_LEAST: f32 = 6.0;
const MISSILE_LANDS_AFTER: f32 = 73.0;
/// How far round a landing the ground goes to the enemy (S: `PaintRadius` 3)
const MISSILE_INKS: f32 = 3.0;

/// A Steelhead's cycle: its states of a throw, frames from their start to the bomb's leaving, and to its going off; states
/// before that, and how long they last at least (F: 78 + 86; state 4 for 181 to 249; 70 thrown and 100 landed)
const STEEL_THROWING: [u8; 2] = [5, 6];
const STEEL_THROWS_AT: f32 = 164.0;
const STEEL_WALKS: u8 = 4;
const STEEL_WALK_FRAMES: f32 = 181.0;
/// How far off the feet have to be for it to walk on and not turn to throw, between its 20 to start and 25 to stop (S: `ShotRangeIn`, `ShotRangeOut`; F:
/// 29 throws: state 5 from 1.8 to 9.6 off, state 6 from 11.7 to 22.6; a lure that stands too near sets off a throw), and how far over it they are out of it
/// too (S: 6 and 8)
const STEEL_TRIGGERED: f32 = 23.0;
const STEEL_HIGH: f32 = 7.0;
const STEEL_FLIES: f32 = 170.0;
const BOMB_KEEP: f32 = 11.0;
/// The gun in the mind: frames a shot, and frames onto a target before it: these, and a frame more for this many degrees it is off,
/// up to the most (F: b130, b138, b141, first damage after a kill with another in reach: a median of 10 at 0 to 10 degrees off, 24
/// at 25 to 45, about 40 past 45, a shot's 6 among them), and more for a gun that is not firing yet (F: the same from the gun's
/// turning to a fight: 28 on target, 33 to 54 at 45 to 90 degrees). The mind had 8 and no more, at any angle, and no turn from a
/// kill to the next: it killed three Smallfry and a Chum in 78 frames where the gun took 130, and the Chum bit at full HP (job 680)
const ACQUIRE: f32 = 6.0;
const ACQUIRE_DEGREES: f32 = 3.0;
const ACQUIRE_MOST: f32 = 40.0;
const GUN_UP: f32 = 12.0;
/// What a lesser takes to kill, on the whole, frames (F: the above, 5 shots)
const KILL_TAKES: f32 = 50.0;

/// The lessers the gun has killed in the mind: out of it, each worth what it costs while it lives over the wave left (`lesser_worth`), sooner
/// counting for more
fn count_kills(w: &World, st: &mut State) {
    let fade = (-(st.t as f32) / PLAN_FADES).exp();
    for c in st.comers.iter().filter(|c| c.hp <= 0.0) {
        st.foresight.kill(st.t, c.record);
        let left = (w.timer as f32 - st.t as f32).max(0.0);
        st.killed += EGG_VALUE * crate::schedule::lesser_worth(c.kind, w.tide, left) * fade;
    }
    st.comers.retain(|c| c.hp > 0.0);
}

/// Whether what comes is met by the gun on the way somewhere: in reach, and at the feet within two of its kills' time
pub(crate) fn met_on_the_way(pos: [f32; 3], reach: f32, speed: f32, feet: [f32; 3]) -> bool {
    flat(pos, feet) <= gun_reach_to(feet, pos)
        && flat(pos, feet) - reach <= speed * KILL_TAKES * 2.0
}

/// How far along the ground the gun from feet here gets to what stands at a place, by its height: the shot's flight, not a line's length
pub(crate) fn gun_reach_to(feet: [f32; 3], pos: [f32; 3]) -> f32 {
    gun::reach_over(pos[1] + AIM_UP - (feet[1] + gun::MUZZLE_UP))
}

/// Whether the gun from feet here gets to what stands at a place
pub(crate) fn in_gun_reach(feet: [f32; 3], pos: [f32; 3]) -> bool {
    flat(pos, feet) <= gun_reach_to(feet, pos)
}
/// And what a gun that has not fired takes onto a task's target, on the whole (F: as above, at about 45 degrees)
const GUN_TO_TASK: f32 = GUN_UP + ACQUIRE + 15.0;
/// The boss, as what the gun is on
const ON_BOSS: u16 = u16::MAX;
/// How long a lesser stands under feet on a Fish Stick's top before it comes up, from how far under, and how far off flat (F: 58 rises
/// in 52 jobs: a median of 286 frames from when it stood there, p25 246, p75 319, p90 343: a clock and not chance)
const RISE_WAIT: f32 = 286.0;
const RISE_UNDER: f32 = 7.0;
const RISE_FROM: f32 = PILLAR_TOP + 1.5;
const RISE_NEAR: f32 = 8.0;
/// The share that hit of what is big and stands (G)
const BOSS_HIT_SHARE: f32 = 0.8;
/// Frames a job's plan takes to an egg, for what a frame of it is worth (F: the player's 25 to 30 in 300 s; G for the rest)
const FRAMES_AN_EGG: f32 = 600.0;
/// The place a plan ends at: what a unit from the basket costs, about a fifth of a unit's frames to an egg at 600 frames an egg, the next thing not always
/// being home (G)
const PLACE_FAR: f32 = 1.0;
/// A grate to end at: for being one, for the tank it cannot fill, and for each walker near, which has the feet at a walk (G)
const PLACE_GRATE: f32 = 150.0;
const PLACE_GRATE_INK: f32 = 300.0;
const PLACE_GRATE_AFTER: f32 = 100.0;
const PLACE_GRATE_NEAR: f32 = 12.0;
/// How near where the plan's own tactic took the feet counts as there still
const PLAN_SPOT_NEAR: f32 = 2.0;
/// How near a place of those looked at counts as there
const PLACE_ARRIVE: f32 = 1.0;
/// The points near the feet: how many are weighed in full of those the first score ranks best, how far apart they are, and that score's
/// terms: HP a frame of the way, frames the feet stay there that what chases may bite in, what a bite comes to, our ink under them
const POINTS_TRIED: usize = 12;
const POINTS_APART: f32 = 3.0;
const POINT_FRAME: f32 = 1.0;
const POINT_STAY: f32 = 90.0;
const POINT_BITE: f32 = 300.0;
const POINT_OURS: f32 = 50.0;
/// And what an Eel's head there costs, as a death in it would
const POINT_EEL: f32 = 1000.0;
/// How much later than a window's kill can start and still make it, frames (G: most of them leave little)
const WINDOW_SPARE: f32 = 30.0;
/// How much further than a line's reach a boss is hit, by its size (G)
const BOSS_REACH_MORE: f32 = 1.5;
/// A frame of a squid on our ink, in the tank (S: 1/180)
pub(crate) const TANK_FILLS: f32 = 1.0 / 180.0;
/// An egg banked, in the HP it is worth losing for: a bite and a bit (G)
const EGG_VALUE: f32 = 450.0;
/// An egg on the back at the end of a look, and the nearest on the ground, count for this much of an egg, all of it at
/// the basket or on the feet and none from this far off (G)
const HELD_WORTH: f32 = 0.5;
/// Of a follower's eggs, what bringing it to the basket is worth, as an egg got nearer home (G: the kill's own share is counted by its shots)
const HOME_EGG_SHARE: f32 = 0.25;
/// What a boss leaves (the game's: 3 golden eggs), and a carry's speed home, units a frame (F: about 0.13): what is still banked of it by the
/// wave's end, one egg a trip there and back
const BOSS_EGGS: f32 = 3.0;
const CARRY: f32 = 0.13;
const LYING_WORTH: f32 = 0.2;
const WORTH_OFF: f32 = 40.0;
/// What an egg comes to the feet from (F), a throw from how far, its ink and the frames of its aim (F)
const PICKUP: f32 = 1.4;
const PICKUP_HIGH: f32 = 1.2;
const EGG_GOT: f32 = 1.0;
const THROW_FROM: f32 = 10.0;
const THROW_TILL: f32 = 25.0;
const THROW_INK: f32 = 0.7;
const THROW_FRAMES: i32 = 24;
/// The height from the basket that A still banks or a throw from level goes from (F)
const BANK_HIGH: f32 = 3.0;
/// A death ends a solo job: what it costs is the eggs the rest of the job would bank, at the bench's measured rate, eggs a second alive (F: b186's
/// jobs, 0.0377)
const JOB_EGG_RATE: f32 = 0.0377;
/// What the sum needs to take the feet from what the layers put first, and from what is running: a choice that swings from
/// frame to frame is no choice (F: b101, 5 task changes a second), HP (G)
const FIRST_KEEPS: f32 = 150.0;
const FIRST_KEEPS_EGG: f32 = 450.0;
/// Over less than this a straight line to a place is its way, and no guess at one (G)
const GUESS_FROM: f32 = 6.0;
const RUNNING_KEEPS: f32 = 120.0;
/// A way of meeting what comes that has just started keeps more for these frames: given up after 4 frames it has done nothing, its
/// aim not there nor its speed made (F: b138, runs of `clear` a median of 4 frames, and 17% of its frames with the aim 30 degrees and more off), a bite
/// and a bit, HP
const JUST_STARTED_FOR: u64 = 24;
const JUST_STARTED_KEEPS: f32 = 300.0;
const LEAP_KEEPS: f32 = 600.0;
const LEAP_KEEPS_FOR: u64 = 120;
/// Frames up a wall before a bite no longer reaches the feet: what bites at its foot knocks them off it, over the sea or not (F: b168, job 717; 3 units at `SWIM_UP`)
const WALL_OUT_OF_REACH: f32 = 22.0;
/// Over the enemy's ink a swim entered at speed goes at this for these frames (F: the user's, ZL held, 35 stretches, a median of 9 frames long: 0.15 to 5, 0.125 to 11, 0.114 to 17)
const ENEMY_RUN: f32 = 0.12;
const ENEMY_RUN_KEEPS: f32 = 17.0;
/// A gap's far side this near is no leap to make
const LEAP_THERE: f32 = 2.0;
/// How many of the proposals are looked at, and the ways round the feet
const MOST_TRIED: usize = 12;
const WAYS: usize = 8;
/// How far on a way the ground goes on for it to be one: what a stop slides, of a walk's 0.6 and a swim's 2.5 (F; seen, job 645:
/// backing to a ledge's edge at 0.1, a stop there, and over it)
const WAY_DRY: f32 = 2.5;
/// Nothing this near, flat, any height, and no zone or egg to reckon with: nothing a look ahead can meet
const NOTHING_NEAR: f32 = 30.0;
/// A zone that is now holds this long in the mind: it moves with what it is
const ZONE_NOW_FRAMES: i32 = 24;
/// How much going the way the feet are counts between equal moves, HP for a unit a frame
const KEEPS_WAY: f32 = 20.0;
/// How near the best of the plain moves one has to be for keeping the way to count (G)
const KEEPS_AMONG: f32 = 15.0;
/// What sets apart the sum of a move with the ring let go
const RING_LEFT_KEY: i32 = 1000;
/// What going the other way takes from a swim at full speed, frames
const TURNING_BACK: f32 = 20.0;
/// What the way it took last is worth among moves as safe, in HP: a way changed by 30 degrees each 6 frames made good 0.063
/// a frame, slower than the Chums at 0.077 it was running from (F: b113)
const AWAY_KEEPS: f32 = 100.0;
/// What going toward the plan's next place is worth among moves as safe, in HP: less than a bite's chance
const GOAL_PULL: f32 = 60.0;
/// How many plain moves' sums a decision line tells
const SUMS_TOLD: usize = 6;
/// The race after a look: how far on what comes is counted, frames; how far back the ground is looked at, units, and by what steps; what a frame of the gun costs, HP; and
/// a bite each this many frames at the least while one stands at the feet (G)
const RACE_LOOK: f32 = 180.0;
const RACE_BACK_MOST: f32 = 20.0;
const RACE_BACK_STEP: f32 = 1.0;
const RACE_FRAME: f32 = 0.5;
const RACE_BITE_EVERY: f32 = 40.0;
/// The race's share is taken over the way in steps of this, units
const RACE_STEP: f32 = 0.5;
/// Of equals, backing keeps the room and the time that standing spends: what it is worth, HP
const BACKING_KEEPS: f32 = 10.0;
/// Of the frames until the plan's kill, the share a tank fills in: a swim is not always there to be had (G)
const INK_FILLS_SHARE: f32 = 0.6;
/// Frames that take an egg's worth down by a factor of e, sooner being better on the wave's scale: a kill 10 s later keeps 70% of it (it was 5 s,
/// what a look sees, which left every kill past the look worth next to nothing)
const PLAN_FADES: f32 = 1800.0;
/// The enemy's ink: HP a frame, and down to what (F)
const ENEMY_INK: f32 = 2.0;
/// A Stinger's beam at the feet, HP a frame, cover and misses in: standing or going along it, and going across it at this
/// speed and more (F: b113, 4056 frames: 1.36 under 0.03 across, 0.55 from 0.03 to 0.09, 0.3 from 0.12, and 10 a frame on
/// what it hits; no HP for it till now, and a heal in it, job 534: 850 to 12 in 150 frames with full ink, 6 eggs in)
const BEAM_STOOD: f32 = 1.4;
const BEAM_ACROSS: f32 = 0.5;
const BEAM_ACROSS_SPEED: f32 = 0.06;
/// How long a burst of it goes (F: median 358 frames)
const BEAM_LASTS: f32 = 360.0;
const ENEMY_INK_STOPS: f32 = 600.0;

/// What a plan comes to
#[derive(Clone, Copy, Debug)]
pub struct Outcome {
    /// Higher is better: eggs in the HP they are worth, less all it costs
    pub score: f32,
    /// What it costs at the least, whatever comes after the move: what the move is judged by, the eggs being for which
    /// plan to take and not for turning one down (a plan a little slower to the eggs is no danger)
    pub danger: f32,
    /// Its safest plan dies soon enough to go by
    pub no_way_out: bool,
    /// HP gone by the end of the look
    pub lost: f32,
    /// Frames until no HP is left, if that comes
    pub dead_at: Option<i32>,
    /// What took the most
    pub cause: &'static str,
    /// HP of it gone to zones and the enemy's ink, which a path of the map's goes round and a straight guess does not
    pub to_zones: f32,
    /// Eggs banked by the end
    pub banked: u32,
    /// The stages after the first: what they were
    pub then: [Then; 2],
    /// Its hits as they come
    pub foresight: Foresight,
}

impl BossShots {
    /// How much further than the gun's line it can be shot: a shot at it is at what is big
    fn reach_more(&self) -> f32 {
        BOSS_REACH_MORE
    }

    /// Whether shots from a place tell: in reach, and behind it for what takes them only there
    fn tells_from(&self, q: [f32; 3]) -> bool {
        gun::reaches(q, self.at, self.reach_more())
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

    fn stage_ends(&mut self, q: [f32; 3]) {
        if self.stage < STAGES.len() {
            self.feet[self.stage] = [q[0], q[2]];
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
    /// To the point near the feet a boss's kill is best had from, the gun on it: what comes met first, then the kill (F: b214, job 170,
    /// a downed Scrapper's rear with two Chums by it, no plan of clearing them and then going round)
    Boss,
    /// To the plan's first task by the short way, the gun on what comes: what a stand and its kill leave open (with the kill made, the eggs by the shortest way;
    /// F: b238, this machine's job 172, `fetch` straight on bitten in the mind and `fight` with no next stage, so the feet went 20 round a grate)
    Plan,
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
}

/// Which move a sum is the sum of: what it is called, the way or the place, and what the gun is on
pub(crate) type SumKey = (Name, i32, i32, i32);

/// A plain move's: ways and places as they are made anew, close enough to be the one
fn sum_key(name: Name, mv: &Move) -> SumKey {
    let gun = match mv.gun {
        MoveGun::Silent => 0,
        MoveGun::Comers => 1,
        MoveGun::Elsewhere => 2,
        MoveGun::Boss(b) => 3 + i32::from(b.key.0),
    } + if mv.ring { 0 } else { RING_LEFT_KEY };
    let place = |q: &[f32; 3]| ((q[0] * 0.5).round() as i32, (q[2] * 0.5).round() as i32);
    let (a, b) = match &mv.way {
        Way::Stand | Way::Eggs => (0, 0),
        Way::Along(d) => ((d[0] * 8.0).round() as i32, (d[1] * 8.0).round() as i32),
        Way::To(q, _) | Way::Over(q, _) => place(q),
        Way::Path(points) => points.last().map_or((0, 0), place),
    };
    (name, a, b, gun)
}

/// Where a way goes, to tell it from another
fn going_of(way: &Way) -> crate::brain::Going {
    use crate::brain::Going;
    match way {
        Way::Along(d) => Going::Along(*d),
        Way::To(q, _) | Way::Over(q, _) => Going::To(*q),
        Way::Path(points) => points.last().map_or(Going::Nowhere, |q| Going::To(*q)),
        Way::Stand | Way::Eggs => Going::Nowhere,
    }
}

/// What the gun is on in a move, in the mind
#[derive(Clone, Copy, Debug, PartialEq)]
enum MoveGun {
    /// Nothing: going somewhere is a swim
    Silent,
    /// What comes
    Comers,
    /// A boss, then what comes after that
    Boss(BossShots),
    /// What the mind does not have: a ring's paint, the ground, a side of a Fish Stick
    Elsewhere,
}

/// The odds the feet die within 10 s at an HP, as measured: 0.044 at full HP, 0.087 from 600 to 900, 0.30 under that (F: b215 to b235's jobs,
/// every 10th in-job row, 33,500 of them, by 100 HP; the bins under 600 merged to keep the odds rising as HP falls)
fn death_odds(hp: f32) -> f32 {
    const AT: [(f32, f32); 4] = [(0.0, 0.30), (550.0, 0.30), (800.0, 0.087), (1000.0, 0.044)];
    let hp = hp.clamp(0.0, 1000.0);
    for w in AT.windows(2) {
        if hp <= w[1].0 {
            let t = (hp - w[0].0) / (w[1].0 - w[0].0);
            return w[0].1 + (w[1].1 - w[0].1) * t;
        }
    }
    AT[3].1
}

/// The share of so many eggs lying at a place at a frame from now that can still be banked before the wave ends, one a trip there and back:
/// what makes eggs win a wave's last seconds, an egg there and back counting as long as it gets home and a kill as long as its eggs do (in
/// the last seconds, banking eggs while fleeing beats a kill)
fn banked_by_the_end(w: &World, at: [f32; 3], from_now: f32, eggs: f32) -> f32 {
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

/// A boss the gun can be on, in the mind
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BossShots {
    key: (u16, u16),
    /// Where it stands: shots reach it from so far
    at: [f32; 3],
    /// Frames of shots its kill takes
    frames: f32,
    /// What its kill is worth, in eggs
    worth: f32,
    /// How long from now shots do it any good: a window opens and closes
    from: f32,
    until: f32,
    /// What takes shots only from behind: its middle and the way its back faces
    back: Option<([f32; 3], [f32; 2])>,
}

/// What the look ahead says of the gun, along with the feet
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum GunSay {
    /// Nothing: as the shots rank
    #[default]
    NoSay,
    /// On what comes
    Comers,
    /// On this boss
    Boss((u16, u16)),
    /// On the shot of the move's own
    Own,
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
    /// Its shots are for a Steelhead's bomb, which then goes nowhere
    stops_bomb: bool,
    /// It is the plan's first task's own
    does_plan: bool,
    /// While a ring is painted, the gun stays on it as the move goes; else the move is free of it, a swim as any other
    ring: bool,
}

/// A missile on its way in the mind: when its place is fixed, where the feet then are, and when it lands
#[derive(Clone, Copy, Default)]
struct Missile {
    fixes_at: f32,
    lands_at: f32,
    place: Option<[f32; 3]>,
}

/// How many missiles the mind keeps count of, and places their ink went on
const MISSILES_KEPT: usize = 8;

/// A Salmonid in the mind
#[derive(Clone)]
struct Comer {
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
    /// It is on its way up what the feet stand on, and no shot gets to it there
    rising: bool,
    /// Frames it has stood under the feet on a top
    under: f32,
    /// Frames it has stood under the feet held on a wall
    under_wall: f32,
    /// The way round a gap has been counted for it, as a wait
    round_gone: bool,
    /// Off the feet's level, it has a way to them on the ground, its length over a straight line counted as a wait: it comes on at its
    /// speed and is on their level when it gets to them
    ramp: bool,
}

/// Where a plan has got to
#[derive(Clone)]
struct State {
    t: i32,
    /// The share of a ring being painted, as the gun paints it in the mind, and whether the move had the gun on it at its last step
    ring_share: f32,
    ring_on: bool,
    q: [f32; 3],
    fall: f32,
    in_air: bool,
    hp: f32,
    lost: f32,
    /// What it costs, later losses counting for less
    cost: f32,
    /// Of that, what is a death's share and no HP: a knock into the sea or off a Fish Stick's top
    knocks: f32,
    bites: f32,
    zones: f32,
    ink_lost: f32,
    beam: f32,
    water: bool,
    comers: Vec<Comer>,
    hit: u64,
    eel_hit: bool,
    last_way: Option<[f32; 2]>,
    /// Frames of the gun toward its next shot, starting behind by its aim
    shots_due: f32,
    /// What the gun is on, by its record, and which way it points
    on: Option<u16>,
    aim: [f32; 2],
    /// A squid when it last had ground under it
    squid: bool,
    /// On a swim jump, where to
    jump_to: Option<[f32; 3]>,
    /// How fast it goes, along
    jump_along: f32,
    /// The feet's speed of late, along the ground
    speed: f32,
    /// What the lessers the gun has killed are worth, HP, each by how soon: what can be killed now counts for less put off (a kill of a
    /// few seconds left to drag on only gets worse)
    killed: f32,
    /// Frames of shots still to go into the boss the gun is on, what they were at first, and when it died
    boss_left: f32,
    boss_dead: Option<i32>,
    boss: Option<BossShots>,
    /// When the feet got to where the plan's first task is done from, and where its own tactic took them for it
    plan_there: Option<i32>,
    plan_spot: Option<[f32; 3]>,
    ink: f32,
    holding: bool,
    taken: u32,
    banked: u32,
    /// The eggs banked, each faded by when: one banked now is worth more than one banked at the look's end
    banked_worth: f32,
    /// Frames left of a throw being aimed
    throwing: i32,
    /// Frames left of coming down
    landing: f32,
    /// Frames of a swim's speed spent on the enemy's ink; `ENEMY_RUN_KEEPS` with no speed to spend
    enemy_run: f32,
    /// A Steelhead's bomb on its way in the mind: when it was to leave, where the feet were then
    bomb_at: Option<f32>,
    bomb: Option<([f32; 3], f32)>,
    dead_at: Option<i32>,
    foresight: Foresight,
    /// On the map's way to a place: from where and how much of it is gone, to where, how many frames in all
    over: Option<([f32; 3], f32, [f32; 3], f32)>,
    /// A place on a wall the feet are held at, once there
    wall_hold: Option<[f32; 3]>,
    /// What is still to land, and the places it has landed
    missiles: [Missile; MISSILES_KEPT],
    missiles_n: usize,
    inked: [[f32; 3]; MISSILES_KEPT],
    inked_n: usize,
}

/// What every plan of a frame has in common
struct Look<'a> {
    w: &'a World,
    fc: &'a Forecast,
    /// Eggs on the ground, on the feet's level of things
    eggs: Vec<[f32; 3]>,
    /// As far as it looks: the wave's end stops everything
    horizon: i32,
    dead: f32,
    /// The Fish Stick whose top the feet are on, if any: its top is worth something
    column: Option<[f32; 3]>,
    /// What the plan has first
    plan: Option<crate::schedule::PlanFirst>,
    /// The boss in reach that can be hurt, the most worth having first
    boss: Option<BossShots>,
    /// Eggs on it
    eggs_up: usize,
    /// A Stinger firing at the feet, and for how long more
    beam: Option<([f32; 3], f32)>,
    /// The point near the feet best for a boss's kill, its frames from here and the boss: a plan's later stage may go there
    boss_point: Option<([f32; 3], f32, BossShots)>,
}

/// What a landing takes from a place this far from its middle
fn zone_takes(z: &Zone, off: f32) -> f32 {
    match z.name {
        "bomb" => bomb_takes(off),
        "missile" => missile_takes(off),
        "maws" | "flipper" => 1000.0,
        "lid" | "shot" => 600.0,
        "eel" => EEL_BITE,
        "scrapper" => 300.0,
        _ => 0.0,
    }
}

/// What a Steelhead's bomb takes this far off (R)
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

/// The share of bites that land on feet this far past where the bite began, as it lands (F: 59 Chums', from a reach of 2:
/// all with the feet within 1.5, 93% to 2, 33% to 2.5, none of two past 3)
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

/// The share of a shot's damage that reaches one of a kind this far off, by the physics of it: the share of the shot's spread its body takes
/// at the distance (a cone of `SPREAD_TAN`, the body a disc of its kind's width), and past full damage's reach the far damage's share. No
/// average of the bot's own play: that counts the aim still turning, shots in flight at a window's end and what stood in front (a
/// Cohock walking in is too big a target to miss; F: b215 to b235, 40 jobs, a shot with the gun on a Cohock hit 0.84 within 2, 0.90 to
/// 4, 0.80 to 6, 0.74 to 10, 0.58 to 12, its misses mostly the aim off its body, 8 to 23%, which is the aim's to mend and no reason to back off)
fn share_on(kind: u8, off: f32) -> f32 {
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
/// The shot's spread as a cone, its tangent (G: some 6 degrees, which gives the Chums' measured shares of a whole, 0.6 within 6 and 0.4 to 10);
/// each kind's body as a disc, half its width, units (G); the far damage against the near is the weapon's, [`gun::far_damage_share`]
const SPREAD_TAN: f32 = 0.105;
const COHOCK_BODY: f32 = 1.5;
const CHUM_BODY: f32 = 0.7;
const SMALLFRY_BODY: f32 = 0.45;
const OTHER_BODY: f32 = 1.0;

/// What a Flyfish has to send that shows in no zone yet: what has left and has no place, and what is yet to leave
fn salvo_to_come(w: &World) -> ([Missile; MISSILES_KEPT], usize) {
    let mut out = [Missile::default(); MISSILES_KEPT];
    let mut n = 0;
    let mut push = |fixes_at: f32| {
        if n < MISSILES_KEPT && fixes_at <= (STAGES[0].0 + STAGES[1].0 + STAGES[2].0) as f32 {
            out[n] = Missile {
                fixes_at,
                lands_at: fixes_at + MISSILE_LANDS_AFTER,
                place: None,
            };
            n += 1;
        }
    };
    for a in w.attacks.iter().filter(|a| {
        a.kind == gameplay_data::state::ATTACK_MISSILE && !finite(a.b) && a.state_time.is_finite()
    }) {
        push((MISSILE_FIXED_AFTER - a.state_time).max(MISSILE_FIXED_LEAST));
    }
    for s in w
        .foes
        .iter()
        .filter(|s| s.alive() && s.raw.kind == KIND_FLYFISH)
    {
        let t = if s.raw.state_time.is_finite() {
            s.raw.state_time.max(0.0)
        } else {
            0.0
        };
        // Frames until its state of firing is at its start, or by how much it is past that
        let to_start = match s.raw.behaviour_state {
            FLYFISH_SHOT => -t,
            FLYFISH_AFTER => (FLYFISH_AFTER_FRAMES - t).max(0.0) + FLYFISH_MOVES_FRAMES,
            _ => (FLYFISH_MOVES_FRAMES - t).max(0.0),
        };
        // Its launchers' HP after its body's: a dead one sends none (S: receivers in the game's order)
        let ticks = SALVO_LEFT
            .iter()
            .filter(|_| s.raw.hp[1] > 0)
            .chain(SALVO_RIGHT.iter().filter(|_| s.raw.hp[2] > 0));
        for tick in ticks {
            let leaves = to_start + tick;
            if leaves > 0.0 {
                push(leaves + MISSILE_FIXED_AFTER);
            }
        }
    }
    (out, n)
}

/// What a missile takes, on the whole, at a landing this far from where it comes down (F: 240 blasts of the jobs kept: within 1.5 400 to 500, and two of them 770 and 850 at once;
/// to 2.5 300; to 5 150 at 0.9; to 5.5 at 0.6; to 6 at 0.1; none past that)
fn missile_takes(off: f32) -> f32 {
    if off <= 1.5 {
        500.0
    } else if off <= 2.5 {
        300.0
    } else if off <= 5.0 {
        135.0
    } else if off <= 5.5 {
        90.0
    } else if off <= 6.0 {
        15.0
    } else {
        0.0
    }
}

/// Frames onto a target this many degrees off the gun
fn acquire(off: f32) -> f32 {
    ACQUIRE + (off / ACQUIRE_DEGREES).min(ACQUIRE_MOST - ACQUIRE)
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
    /// Whether a step along a direction is free of what stands in the way, at the height of the feet: they do not walk
    /// into the sea either, though a move may have them come off a height over it (`sheer`)
    pub(crate) fn step_free(&self, q: [f32; 3], d: [f32; 2], len: f32, sheer: bool) -> bool {
        let Some(nav) = self.nav.as_ref() else {
            return true;
        };
        [0.5, 1.0].iter().all(|k| {
            let (x, z) = (q[0] + d[0] * len * k, q[2] + d[1] * len * k);
            nav.grid.cell_of(x, z).is_some_and(|(ix, iz)| {
                !nav.grid.wall(ix, iz, q[1] + WALL_FROM, q[1] + WALL_TO)
                    && nav.grid.ground(x, q[1] + STEP_UP, z).is_some_and(|g| {
                        g >= nav.water + IN_THE_AIR || (sheer && q[1] - g > OFF_A_HEIGHT)
                    })
            })
        })
    }

    /// What the gun in the mind fires at from a place, by its place in the comers: what it is on while that is there, else the nearest
    /// it has a line to. What it stands on is no line: from a Fish Stick's top what is under the rim cannot be hit (F: job 680, a Chum
    /// under the top "killed" from it in the mind, 400 HP at the landing, 7 of 13 bites of two jobs came so)
    /// The points near the feet the first score ranks best, apart from each other, each with the gun on the boss it would be shot from there
    fn best_points(
        &self,
        w: &World,
        fc: &Forecast,
        look: &Look,
        all: &[Proposal],
    ) -> Vec<(crate::stands::Place, MoveGun, GunSay)> {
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
            .filter(|s| s.class <= GunClass::Task)
            .filter_map(|s| self.boss_shots(&s, w))
            .collect();
        bosses.dedup_by_key(|b| b.key);
        let nav = self.nav.as_ref();
        let mut ranked: Vec<(f32, crate::stands::Place, Option<BossShots>)> = self
            .points
            .iter()
            .chain(held.iter())
            .map(|d| {
                let arrive = (d.frames - gone).max(1.0);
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
                // What gets there before the feet have stood a while: on a wall, what walks reaches them only after `WALL_REACHES` under them
                let stay = if d.wall.is_some() {
                    POINT_STAY - WALL_REACHES
                } else {
                    POINT_STAY
                };
                for c in &fc.chasers {
                    if (flat(c.pos, q) - c.reach).max(0.0) / c.speed.max(0.01) < arrive + stay {
                        score -= POINT_BITE;
                    }
                }
                // An Eel's head there before the feet have stood a while: a bite of 500 that never stops coming (F: b222, 7 deaths in 9 chases, the
                // points ranked best those near the feet, the head closing in on all of them)
                if let Some(eel) = fc.eel.as_ref()
                    && (flat(eel.head(), q) - EEL_HEAD_RADIUS).max(0.0) / EEL_SPEED < arrive + stay
                {
                    score -= POINT_EEL;
                }
                if self.paint.ours(q[0], q[2], w.f) {
                    score += POINT_OURS;
                }
                // Where the feet go always serves what they do next: the way from there to the plan's first task (F: b233, this machine,
                // 463 frames a job with an egg to fetch or bank and a lesser within 10 the feet going away from it, `point` most of
                // them, against b186's 89)
                if let Some(plan) = look.plan.as_ref() {
                    score -= (flat(q, plan.place) - flat(w.pos(), plan.place)).max(0.0) / SWIM
                        * POINT_FRAME;
                }
                // A boss's kill from there, in its window
                let muzzle = [q[0], q[1] + gun::MUZZLE_UP, q[2]];
                let boss = bosses
                    .iter()
                    .filter(|b| {
                        b.tells_from(q)
                            && arrive + GUN_UP + b.frames <= b.until
                            && nav.is_none_or(|n| n.grid.clear_line(muzzle, b.at))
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
        let mut out: Vec<(crate::stands::Place, MoveGun, GunSay)> =
            Vec::with_capacity(POINTS_TRIED);
        for (_, d, boss) in ranked {
            if out.len() >= POINTS_TRIED {
                break;
            }
            if out.iter().any(|(o, _, _)| dist(o.at, d.at) < POINTS_APART) {
                continue;
            }
            let (gun, say) = match boss {
                Some(b) => (MoveGun::Boss(b), GunSay::Boss(b.key)),
                None => (MoveGun::Silent, GunSay::NoSay),
            };
            out.push((d, gun, say));
        }
        out
    }

    /// Shots at what comes in reach, for some frames: whether the gun fired
    fn shoot_comers(&self, look: &Look, st: &mut State, dt: f32) -> bool {
        let q = st.q;
        if self.gun_target(st, q).is_none() {
            st.on = None;
            st.shots_due = st.shots_due.min(0.0);
            return false;
        }
        st.shots_due += dt;
        while st.shots_due >= gun::shot_frames() {
            st.shots_due -= gun::shot_frames();
            let Some(k) = self.gun_target(st, q) else {
                break;
            };
            if st.on != Some(st.comers[k].record) {
                let to = toward(q, st.comers[k].pos);
                let (cos, sin) = (
                    st.aim[0] * to[0] + st.aim[1] * to[1],
                    st.aim[0] * to[1] - st.aim[1] * to[0],
                );
                st.on = Some(st.comers[k].record);
                st.aim = to;
                st.shots_due -= acquire(sin.atan2(cos).abs().to_degrees());
                continue;
            }
            st.ink -= gun::shot_ink();
            st.comers[k].hp -=
                gun::shot_damage() * share_on(st.comers[k].kind, dist(st.comers[k].pos, q));
            if st.comers[k].hp <= 0.0 {
                break;
            }
        }
        count_kills(look.w, st);
        true
    }

    fn gun_target(&self, st: &State, q: [f32; 3]) -> Option<usize> {
        let can_hit = |c: &Comer| c.hp.is_finite() && c.hp > 0.0 && in_gun_reach(q, c.pos);
        if let Some(on) = st.on
            && let Some(k) = st.comers.iter().position(|c| c.record == on && can_hit(c))
        {
            return Some(k);
        }
        let muzzle = [q[0], q[1] + gun::MUZZLE_UP, q[2]];
        let mut best: Option<(usize, f32)> = None;
        for (k, c) in st.comers.iter().enumerate() {
            if !can_hit(c) {
                continue;
            }
            let d = dist(c.pos, q);
            if best.is_some_and(|b| b.1 <= d) {
                continue;
            }
            // One on its way up is met where it comes over the rim: the gun turns to it now
            if c.rising || self.line_free(muzzle, [c.pos[0], c.pos[1] + AIM_UP, c.pos[2]]) {
                best = Some((k, d));
            }
        }
        best.map(|b| b.0)
    }

    /// Whether a line goes through neither the stage nor a Fish Stick, coarsely: for the mind
    pub(crate) fn line_free(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        !self.pillars.iter().any(|axis| column_blocks(*axis, a, b))
            && self.nav.as_ref().is_none_or(|n| {
                n.grid.clear_line_every(a, b, LINE_STEP) && {
                    // And the arc the gun fires on, which a ledge's lip can take where the straight line goes by
                    let feet = [a[0], a[1] - gun::MUZZLE_UP, a[2]];
                    let s = gun::solve(feet, toward(a, b), b);
                    crate::brain::arc_clear(n, s.muzzle, b, s.pitch)
                }
            })
    }

    /// Everything as it stands, in the mind
    fn state_now(&self, look: &Look) -> State {
        let (w, fc) = (look.w, look.fc);
        let q = w.pos();
        let mut comers: Vec<Comer> = fc
            .chasers
            .iter()
            .chain(fc.out_of_height.iter())
            .map(|c| {
                let (windup, bite) = danger::bite_of(c.kind);
                let at_it = flat(c.pos, q) <= c.reach
                    && c.t_bite <= windup
                    && (c.pos[1] - q[1]).abs() <= BITE_HIGH;
                Comer {
                    kind: c.kind,
                    record: c.key.0,
                    pos: c.pos,
                    speed: c.speed,
                    reach: c.reach,
                    windup,
                    bite,
                    lunge: BITE_LUNGE,
                    hp: w
                        .foes
                        .iter()
                        .find(|s| s.key() == c.key)
                        .map_or(1000.0, |s| s.hp as f32),
                    hp_at_first: w
                        .foes
                        .iter()
                        .find(|s| s.key() == c.key)
                        .map_or(1000.0, |s| s.hp as f32)
                        .max(1.0),
                    biting: at_it.then_some(c.t_bite),
                    // Off the feet's level, the time its ground way to them takes over a straight line: the ramp's wait
                    rest: self
                        .walk_rounds
                        .iter()
                        .find(|r| r.0 == c.key.0)
                        .map_or(0.0, |r| r.1),
                    round_gone: false,
                    ramp: self.walk_rounds.iter().any(|r| r.0 == c.key.0),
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
                }
            })
            .collect();
        // What goes after the feet and takes no shots to stop
        if let Some(eel) = &fc.eel {
            comers.push(Comer {
                kind: crate::world::KIND_EEL,
                record: 0,
                pos: eel.head(),
                speed: EEL_SPEED,
                reach: EEL_HEAD_RADIUS,
                windup: 0.0,
                bite: EEL_BITE,
                lunge: 0.0,
                hp: f32::INFINITY,
                hp_at_first: 1.0,
                biting: None,
                rest: 0.0,
                round_gone: false,
                ramp: false,
                rising: false,
                under: 0.0,
                under_wall: 0.0,
            });
        }
        for s in w.foes.iter().filter(|s| {
            s.alive() && s.raw.kind == KIND_MAWS && !MAWS_UP.contains(&s.raw.behaviour_state)
        }) {
            comers.push(Comer {
                kind: KIND_MAWS,
                record: s.raw.record,
                pos: s.pos,
                speed: MAWS_SPEED,
                reach: MAWS_REACH,
                windup: MAWS_WINDUP,
                bite: MAWS_BITE,
                lunge: 0.0,
                hp: f32::INFINITY,
                hp_at_first: 1.0,
                biting: None,
                rest: 0.0,
                round_gone: false,
                ramp: false,
                rising: false,
                under: 0.0,
                under_wall: 0.0,
            });
        }
        let bomb_at = w.nearest(|s| s.raw.kind == KIND_STEELHEAD).and_then(|s| {
            let t = if s.raw.state_time.is_finite() {
                s.raw.state_time
            } else {
                0.0
            };
            if STEEL_THROWING.contains(&s.raw.behaviour_state) {
                (t < STEEL_THROWS_AT).then_some(STEEL_THROWS_AT - t)
            } else if s.raw.behaviour_state == STEEL_WALKS
                && flat(s.pos, q) <= STEEL_TRIGGERED
                && q[1] <= s.pos[1] + STEEL_HIGH
            {
                Some((STEEL_WALK_FRAMES - t).max(0.0) + STEEL_THROWS_AT)
            } else {
                None
            }
        });
        let (missiles, missiles_n) = salvo_to_come(w);
        State {
            t: 0,
            ring_share: self.ring_kill.map_or(0.0, |r| r.share),
            ring_on: false,
            q,
            fall: 0.0,
            in_air: false,
            hp: w.me.hp.max(1) as f32,
            lost: 0.0,
            cost: 0.0,
            knocks: 0.0,
            bites: 0.0,
            zones: 0.0,
            ink_lost: 0.0,
            beam: 0.0,
            water: false,
            comers,
            hit: 0,
            eel_hit: false,
            last_way: None,
            shots_due: if self.firing_at.is_some_and(|f| w.f <= f + 3) {
                0.0
            } else {
                -GUN_UP
            },
            on: None,
            aim: w.view.map_or([1.0, 0.0], |view| view.forward_flat()),
            squid: false,
            jump_to: None,
            jump_along: 0.0,
            speed: w.me.velocity[0].hypot(w.me.velocity[2]),
            killed: 0.0,
            boss_left: 0.0,
            boss_dead: None,
            boss: None,
            plan_there: None,
            plan_spot: None,
            ink: w.me.ink,
            holding: w.held > 0,
            taken: 0,
            banked: 0,
            banked_worth: 0.0,
            throwing: 0,
            landing: 0.0,
            enemy_run: if w.squid() && w.me.velocity[0].hypot(w.me.velocity[2]) >= ENEMY_RUN {
                0.0
            } else {
                ENEMY_RUN_KEEPS
            },
            bomb_at,
            bomb: None,
            dead_at: None,
            foresight: Foresight::default(),
            over: None,
            wall_hold: None,
            missiles,
            missiles_n,
            inked: [[0.0; 3]; MISSILES_KEPT],
            inked_n: 0,
        }
    }

    /// A move carried on for some frames
    fn advance(&self, look: &Look, st: &mut State, mv: &Move, frames: i32, step: i32, away: bool) {
        let w = look.w;
        let ends_there = !away && matches!(mv.way, Way::To(..) | Way::Path(_)) && st.t == 0;
        let until = (st.t + frames).min(look.horizon);
        let sheer = mv.sheer && !away;
        // Getting away goes one way for all its stretch
        let off = away.then(|| self.away_from_near(look, st));
        while st.t < until && st.dead_at.is_none() {
            // Fine steps with something at the feet: a bite's 16 frames are what getting away is measured against
            let q = st.q;
            let close = st
                .comers
                .iter()
                .any(|c| c.biting.is_some() || flat(c.pos, q) < c.reach + CLOSE);
            let step = if close { STAGES[0].1 } else { step };
            let dt = step as f32;
            st.t += step;
            // On the map's way it goes where that goes, whatever the later stages would have it do, and nothing it does there is the gun's
            if let Some((from, gone, to, frames)) = st.over {
                // A ring being painted has the gun on the way too, at a walk firing, and its share rises as anywhere: a way there that left it out
                // weighed every point and place in a ring with nothing painted (F: b223, jobs 226, 228, 232, the feet on `point` most of the
                // first ring, walked off it from 2.5 to 10 from its middle, 0.0011 a frame against 0.0040 standing at its edge)
                let ring_held =
                    mv.ring && (st.t as f32) < self.ring_held_for && st.ink >= INK_FLOOR;
                st.ring_on = ring_held;
                if ring_held
                    && !st.in_air
                    && let Some(r) = self.ring_kill
                {
                    let off = flat(st.q, r.centre);
                    let reached = ((r.reach + danger::FLIPPER_RING - off)
                        / (2.0 * danger::FLIPPER_RING))
                        .clamp(0.0, 1.0);
                    st.ring_share += crate::tactics::RING_SHARE_A_FRAME * reached * dt;
                }
                // Else what would bite on the way is met with the gun, at a walk firing, which puts off getting there: what bites is a constraint
                // on the way and no reason to give it up, and the rest no target (F: b214, job 170, the way up to a
                // downed Scrapper's rear in the mind with the gun silent, 760 HP lost to the Chums on it)
                let biting = st
                    .comers
                    .iter()
                    .any(|c| c.hp.is_finite() && met_on_the_way(c.pos, c.reach, c.speed, st.q));
                let fired = !ring_held
                    && biting
                    && !st.in_air
                    && st.ink >= INK_FLOOR
                    && self.shoot_comers(look, st, dt);
                let gone = gone
                    + if fired || ring_held {
                        dt * WALK_FIRING / SWIM
                    } else {
                        dt
                    };
                let done = (gone / frames).min(1.0);
                for k in 0..3 {
                    st.q[k] = from[k] + (to[k] - from[k]) * done;
                }
                st.over = (done < 1.0).then_some((from, gone, to, frames));
                self.comers_come(look, st, dt);
                self.what_lands(look, st, step);
                if st.hp <= 0.0 {
                    st.dead_at = Some(st.t);
                }
                continue;
            }
            // A gap of the path is jumped, from a swim, in the arc that was measured: with the speed it takes, as the hands have it, or the feet stand at its edge (F: b178, jobs 33
            // and 34, leaps taken in the mind at a walk's speed, the feet at the edge with what chased them, bitten, and once off it into the sea)
            if !st.in_air
                && st.jump_to.is_none()
                && let Way::Path(points) = &mv.way
                && let Some(to) = self.jump_on_path(points, st.q)
                && st.speed
                    >= crate::nav::jump_speed_for(flat(st.q, to), st.q[1] - to[1])
                        * crate::brain::JUMP_GOING_ON
            {
                st.jump_to = Some(to);
                st.in_air = true;
                st.fall = -crate::nav::JUMP_RISE;
                st.squid = true;
                // At what a jump the map takes goes, or as much as its gap asks: what the map says clears is not to come down in it in the mind
                st.jump_along = crate::nav::JUMP_ALONG
                    .max(flat(st.q, to) / crate::nav::jump_frames(st.q[1] - to[1]).max(1.0));
                // What chases stays on this side for as long as its way round takes: the chase is what a jump over water is for
                if let Some(gap) = self
                    .gaps
                    .iter()
                    .find(|g| flat(g.to, to) < crate::brain::LEAP_SAME)
                {
                    for c in st.comers.iter_mut() {
                        if let Some((_, frames)) = gap.rounds.iter().find(|r| r.0 == c.record) {
                            c.rest = c.rest.max(*frames);
                            c.round_gone = true;
                        }
                    }
                }
            }
            let dir = if let Some(to) = st.jump_to {
                Some(toward(st.q, to))
            } else if away {
                off.filter(|d| d[0] != 0.0 || d[1] != 0.0)
            } else {
                self.way_at(look, st, mv)
            };
            // A move with a place to go to is over when it is there: what comes next starts from then, and no plan stands about
            // for its stage's end (seen, situation 278/261981: an egg 2.8 off got in 16 frames and 29 stood, against any way past it)
            if ends_there && dir.is_none() && !st.in_air {
                st.t -= step;
                break;
            }
            let inked = (0..st.inked_n).any(|k| flat(st.inked[k], st.q) < MISSILE_INKS);
            let owner = if inked {
                Owner::Enemy
            } else {
                self.paint.owner(st.q[0], st.q[2], w.f).0
            };
            let boss_far = matches!(mv.gun, MoveGun::Boss(b) if !b.tells_from(st.q));
            // Where no squid goes the feet walk, whatever is wished; a gap of the way is gone to for the speed
            let for_a_gap = !away
                && matches!(&mv.way, Way::Path(points)
                    if self.nav.as_ref().is_some_and(|n| points.windows(2).any(|p| n.jump_between(p[0], p[1]))));
            // While a ring is painted the gun is on it whatever the move: the feet walk firing and what comes is not shot
            let ring_held = mv.ring && (st.t as f32) < self.ring_held_for && st.ink >= INK_FLOOR;
            st.ring_on = ring_held;
            // Its share rises at the measured rate, for the part of it the shots come down on from where the feet are
            if ring_held
                && !st.in_air
                && let Some(r) = self.ring_kill
            {
                let off = flat(st.q, r.centre);
                let reached = ((r.reach + danger::FLIPPER_RING - off)
                    / (2.0 * danger::FLIPPER_RING))
                    .clamp(0.0, 1.0);
                st.ring_share += crate::tactics::RING_SHARE_A_FRAME * reached * dt;
            }
            // A boss's window ahead with the feet not in reach of it yet: they go, and the gun waits, but for what would bite on the way, which
            // the gun meets as it goes, walking: what bites is a constraint on the kill and no reason to give it up (lessers and ink are
            // constraints, not goals; F: b203, job 40 on this machine's console, the way round a downed Scrapper's rear "dead in 282 by bites" in the
            // mind with Chums 7 to 12 off, HP 866 to 916 and ink 0.96, and it was let go)
            let boss_ahead = matches!(mv.gun, MoveGun::Boss(b) if !b.tells_from(st.q));
            // So with any move going somewhere with no shot of its own, the boss's way round included, but a run along a way and a jump
            let met_on_the_way = (boss_ahead || mv.gun == MoveGun::Silent)
                && !away
                && !for_a_gap
                && !matches!(mv.way, Way::Along(_) | Way::Stand)
                && st.ink >= INK_FLOOR
                && st
                    .comers
                    .iter()
                    .any(|c| c.hp.is_finite() && met_on_the_way(c.pos, c.reach, c.speed, st.q));
            let swims = !ring_held
                && !met_on_the_way
                && (away || mv.swim || boss_far)
                && (for_a_gap || !self.grate_near(st.q, dir));
            let stands = dir.is_none();
            // The gun, as long as the move leaves it free
            let firing = (ring_held && !st.in_air)
                || (met_on_the_way && !st.in_air)
                || (!away
                    && !st.in_air
                    && st.throwing <= 0
                    && st.ink >= INK_FLOOR
                    && !boss_ahead
                    && (mv.gun != MoveGun::Silent || (stands && !swims)));
            if !st.in_air {
                st.squid = swims && owner == Owner::Ours;
            }
            let speed = if st.in_air {
                if st.squid || away {
                    AIR_SQUID
                } else {
                    AIR_ALONG
                }
            } else {
                match owner {
                    Owner::Ours if swims => SWIM,
                    Owner::Enemy if swims && st.enemy_run < ENEMY_RUN_KEEPS => ENEMY_RUN,
                    Owner::Enemy => WADE_TAPPED,
                    _ if firing => WALK_FIRING,
                    _ => WALK,
                }
            };
            // A swim keeps what it had over a little of the enemy's, and only that
            st.enemy_run = match owner {
                Owner::Ours => 0.0,
                Owner::Enemy if st.enemy_run < ENEMY_RUN_KEEPS => st.enemy_run + dt,
                Owner::Enemy => st.enemy_run,
                _ => ENEMY_RUN_KEEPS,
            };
            st.landing = (st.landing - dt).max(0.0);
            st.speed = if st.landing > 0.0 || dir.is_none() {
                0.0
            } else {
                speed
            };
            if let Some(to) = st.jump_to {
                // At what it was measured: at a knock's 0.1 the mind's jump came down in the gap it was to clear (F: b170, job 28 read again, 276 of 3480 looks at a leap over water
                // "dead by water", from frame 80458 on a gap of 6.5 from -30.25 -11.25)
                let len = (st.jump_along * dt).min(flat(st.q, to));
                let d = toward(st.q, to);
                st.q[0] += d[0] * len;
                st.q[2] += d[1] * len;
            } else if let Some(d) = dir.filter(|_| st.landing <= 0.0) {
                let len = speed * dt;
                if let Some(way) = TURNS
                    .iter()
                    .map(|(s, c)| [d[0] * c - d[1] * s, d[0] * s + d[1] * c])
                    .find(|way| self.step_free(st.q, *way, len, sheer))
                {
                    st.q[0] += way[0] * len;
                    st.q[2] += way[1] * len;
                    st.last_way = Some(way);
                }
            }
            // The tank as a squid on our ink: a stand on a Fish Stick's top for its next throw is one
            if owner == Owner::Ours && (swims || matches!(mv.way, Way::Eggs)) && !firing {
                st.ink = (st.ink + TANK_FILLS * dt).min(1.0);
            }
            self.fall_and_water(st, dt);
            if !st.in_air {
                st.jump_to = None;
            }
            self.eggs_in_the_mind(look, st, mv, step);
            if firing {
                // As it stands or backs, shots while there is something in reach, the trigger held
                let q = st.q;
                st.shots_due += dt;
                while st.shots_due >= gun::shot_frames() {
                    st.shots_due -= gun::shot_frames();
                    if ring_held || mv.gun == MoveGun::Elsewhere {
                        st.ink -= gun::shot_ink();
                        continue;
                    }
                    // What it is on first, then the other: on what comes, a boss only with nothing of that in reach
                    let target = self.gun_target(st, q);
                    let boss_open = st.boss_left > 0.0
                        && st.boss.is_some_and(|b| {
                            (b.from..=b.until).contains(&(st.t as f32)) && b.tells_from(q)
                        });
                    // On a boss it stays but for what is about to bite, it taking this long to kill at the speed it comes; and
                    // what takes less than that, the boss's last shots, goes first whatever comes
                    let bites_soon = st.boss_left > KILL_TAKES
                        && target.is_some_and(|k| {
                            let c = &st.comers[k];
                            flat(c.pos, q) <= c.reach + c.speed * KILL_TAKES
                        });
                    let on_boss = boss_open
                        && ((matches!(mv.gun, MoveGun::Boss(..)) && !bites_soon)
                            || target.is_none());
                    let turned_to = match target {
                        _ if on_boss => {
                            (st.on != Some(ON_BOSS)).then(|| (ON_BOSS, st.boss.map_or(q, |b| b.at)))
                        }
                        Some(k) if st.on != Some(st.comers[k].record) => {
                            Some((st.comers[k].record, st.comers[k].pos))
                        }
                        _ => None,
                    };
                    // Turning onto it comes first, and it takes as long as it is off
                    if let Some((record, at)) = turned_to {
                        let to = toward(q, at);
                        let (cos, sin) = (
                            st.aim[0] * to[0] + st.aim[1] * to[1],
                            st.aim[0] * to[1] - st.aim[1] * to[0],
                        );
                        let off = sin.atan2(cos).abs().to_degrees();
                        st.on = Some(record);
                        st.aim = to;
                        st.shots_due -= acquire(off);
                        continue;
                    }
                    if on_boss {
                        st.ink -= gun::shot_ink();
                        st.boss_left -= gun::shot_frames();
                        if st.boss_left <= 0.0 {
                            st.boss_dead = Some(st.t);
                        }
                        continue;
                    }
                    let Some(k) = target else {
                        st.shots_due = st.shots_due.min(0.0);
                        break;
                    };
                    if st.comers[k].rising {
                        st.shots_due = st.shots_due.min(0.0);
                        break;
                    }
                    st.ink -= gun::shot_ink();
                    st.comers[k].hp -=
                        gun::shot_damage() * share_on(st.comers[k].kind, dist(st.comers[k].pos, q));
                    if st.comers[k].hp <= 0.0 {
                        break;
                    }
                }
                count_kills(look.w, st);
            } else {
                st.on = None;
                st.shots_due = -GUN_UP;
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
                if flat(st.q, t.place) > t.near && !at_spot {
                    st.plan_there = None;
                } else if st.plan_there.is_none() {
                    st.plan_there = Some(st.t);
                }
            }
            self.comers_come(look, st, dt);
            self.what_lands(look, st, step);
            if let Some((at, _)) = look.beam.filter(|b| (st.t as f32) < b.1 + dt) {
                let to = toward(at, st.q);
                let across = dir.map_or(0.0, |d| (d[0] * -to[1] + d[1] * to[0]).abs() * speed);
                let a_frame = if across >= BEAM_ACROSS_SPEED {
                    BEAM_ACROSS
                } else {
                    BEAM_STOOD
                };
                let takes = a_frame * dt;
                st.hp -= takes;
                st.lost += takes;
                st.cost += takes * later(st.t);
                st.beam += takes;
            }
            if owner == Owner::Enemy && st.hp > ENEMY_INK_STOPS && !st.in_air {
                let takes = ENEMY_INK * dt;
                st.hp -= takes;
                st.lost += takes;
                st.cost += takes * later(st.t);
                st.ink_lost += takes;
            }
            if st.hp <= 0.0 {
                st.dead_at = Some(st.t);
            }
        }
        st.foresight.stage_ends(st.q);
    }

    /// Where a move has the feet going from where they have got to, if anywhere
    fn way_at(&self, look: &Look, st: &State, mv: &Move) -> Option<[f32; 2]> {
        let q = st.q;
        match &mv.way {
            Way::Stand => None,
            Way::Along(d) => Some(*d),
            Way::To(goal, r) => (flat(q, *goal) > *r).then(|| toward(q, *goal)),
            Way::Over(..) => None,
            Way::Path(points) => {
                // The next that is not behind: the look is too coarse to mind which of two near ones
                let next = points.iter().find(|n| flat(q, **n) > 1.0)?;
                Some(toward(q, *next))
            }
            Way::Eggs => {
                let on_it = look.column.is_some_and(|axis| {
                    flat(axis, q) < COLUMN_ON_TOP && q[1] >= axis[1] + PILLAR_TOP - COLUMN_UNDER
                });
                if st.throwing > 0 {
                    None
                } else if st.holding && on_it {
                    // On a Fish Stick's top it stays: the tank fills there, and the egg goes from there
                    None
                } else if st.holding {
                    let b = look.w.basket?;
                    (flat(q, b) > DEPOSIT_NEAR - 0.6).then(|| toward(q, b))
                } else {
                    look.eggs
                        .iter()
                        .enumerate()
                        .filter(|(k, _)| st.taken & (1 << k) == 0)
                        .min_by(|a, b| flat(*a.1, q).total_cmp(&flat(*b.1, q)))
                        .map(|(_, e)| toward(q, *e))
                }
            }
        }
    }

    /// Away from what comes and what is due to land, along what it was going with nothing to say which
    fn away_from_near(&self, look: &Look, st: &State) -> [f32; 2] {
        let q = st.q;
        let mut v = [0.0f32, 0.0];
        for c in &st.comers {
            let d = flat(c.pos, q).max(0.5);
            if d < NOTHING_NEAR && (c.pos[1] - q[1]).abs() <= BITE_HIGH * 2.0 {
                let to = toward(c.pos, q);
                v[0] += to[0] / (d * d);
                v[1] += to[1] / (d * d);
            }
        }
        for z in look.fc.zones.iter().filter(|z| z.hard && z.holds(q, 1.0)) {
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
        if let Some((place, _)) = st.bomb
            && flat(place, q) < BOMB_KEEP
        {
            let on = if flat(place, q) > 0.1 {
                toward(place, q)
            } else {
                st.last_way
                    .unwrap_or_else(|| look.w.view.map_or([1.0, 0.0], |view| view.forward_flat()))
            };
            v[0] += on[0];
            v[1] += on[1];
        }
        if v[0].hypot(v[1]) > 1e-4 {
            unit2(v)
        } else {
            st.last_way.unwrap_or([0.0, 0.0])
        }
    }

    /// The ground under a place at a height: the stage's, or the top of a Fish Stick, which the stage knows nothing of
    fn ground_under(&self, q: [f32; 3]) -> Option<f32> {
        let nav = self.nav.as_ref()?;
        let top = self
            .pillars
            .iter()
            .map(|a| a[1] + PILLAR_TOP)
            .zip(self.pillars.iter())
            .find(|(y, a)| flat(**a, q) < COLUMN_ON_TOP && q[1] >= *y - COLUMN_UNDER)
            .map(|(y, _)| y);
        top.or_else(|| nav.grid.ground(q[0], q[1] + STEP_UP, q[2]))
    }

    /// The feet come down, and the sea is the end of them
    fn fall_and_water(&self, st: &mut State, dt: f32) {
        let Some(nav) = self.nav.as_ref() else { return };
        let q = st.q;
        let under = self.ground_under(q);
        match under {
            Some(ground) if q[1] > ground + IN_THE_AIR => {
                st.fall = if st.in_air {
                    st.fall + FALL_G * dt
                } else {
                    FALL_FROM
                };
                let was_falling = st.in_air;
                st.q[1] = (q[1] - st.fall * dt).max(ground);
                st.in_air = st.q[1] > ground + IN_THE_AIR;
                if was_falling && !st.in_air {
                    st.landing = LANDING;
                }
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
        if !st.in_air && under.is_none_or(|g| g < nav.water + IN_THE_AIR) {
            st.lost += st.hp;
            st.water = true;
            st.hp = 0.0;
        }
    }

    /// Eggs come to the feet, and a move for them takes one home
    fn eggs_in_the_mind(&self, look: &Look, st: &mut State, mv: &Move, step: i32) {
        let q = st.q;
        if !st.holding && !st.in_air {
            for (k, e) in look.eggs.iter().enumerate() {
                if st.taken & (1 << k) == 0
                    && flat(*e, q) <= PICKUP
                    && (e[1] - q[1]).abs() <= PICKUP_HIGH
                {
                    st.taken |= 1 << k;
                    st.holding = true;
                    break;
                }
            }
        }
        if !matches!(mv.way, Way::Eggs) || !st.holding {
            return;
        }
        let Some(b) = look.w.basket else { return };
        let off = flat(q, b);
        if st.throwing > 0 {
            st.throwing -= step;
            if st.throwing <= 0 {
                st.holding = false;
                st.banked += 1;
                st.banked_worth += (-(st.t as f32) / PLAN_FADES).exp();
                st.ink -= THROW_INK;
            }
        } else if st.in_air {
            // Nothing is banked or thrown from the air
        } else if off <= DEPOSIT_NEAR && (b[1] - q[1]).abs() <= BANK_HIGH {
            st.holding = false;
            st.banked += 1;
            st.banked_worth += (-(st.t as f32) / PLAN_FADES).exp();
        } else if (look.column.is_some() || off >= THROW_FROM)
            && off <= THROW_TILL
            && st.ink >= THROW_INK
        {
            st.throwing = THROW_FRAMES;
        }
    }

    /// What goes after the feet goes after them
    fn comers_come(&self, look: &Look, st: &mut State, dt: f32) {
        let q = st.q;
        // A bite on a Fish Stick's top is mostly a knock off it, down into what stands under it
        let knock = if look.column.is_some_and(|axis| {
            flat(axis, q) < COLUMN_ON_TOP && q[1] >= axis[1] + PILLAR_TOP - COLUMN_UNDER
        }) {
            look.dead * KNOCKED_OFF_DIES
        } else {
            0.0
        };
        let (mut hp, mut lost, mut cost, mut bites) = (st.hp, st.lost, st.cost, st.bites);
        let mut knocks = st.knocks;
        let st_wall_hold = st.wall_hold;
        let weight = later(st.t);
        let at = st.t;
        let foresight = &mut st.foresight;
        for c in st.comers.iter_mut() {
            if c.rising {
                c.pos[1] += LEAP_SPEED * dt;
                if q[1] - c.pos[1] <= LEAP_REACH {
                    c.pos[1] = q[1];
                    c.rising = false;
                    c.rest = LEAP_LANDS;
                }
                continue;
            }
            if c.rest > 0.0 {
                c.rest -= dt;
                continue;
            }
            let off = flat(c.pos, q);
            // Up its ramp, it is on the feet's level when it gets to them
            if c.ramp && off <= c.reach + RAMP_ARRIVES && (c.pos[1] - q[1]).abs() > BITE_HIGH {
                c.pos[1] = q[1];
            }
            // Under a squid held on a wall it gets there in the end: it is let reach the feet past the longest it was seen under one unhit
            if st_wall_hold.is_some_and(|h| flat(h, q) < 0.5 && q[1] - h[1] > -0.5)
                && off <= c.reach
            {
                c.under_wall += dt;
                if c.under_wall >= WALL_REACHES {
                    c.pos[1] = q[1];
                }
            }
            let level = (c.pos[1] - q[1]).abs() <= BITE_HIGH;
            // Under feet on a top it waits, and comes up
            if knock > 0.0 && c.lunge > 0.0 && stands_under(c.pos, q) {
                c.under += dt;
                if c.under >= RISE_WAIT {
                    c.rising = true;
                    continue;
                }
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
                    if level {
                        // The gun's time to a kill is no exact thing: the further along it is by now, the likelier it is there first
                        // (F: a kill's p75 at twice its median, a third of those that came up on a top bit)
                        let share = bite_share(off - c.reach) * (c.hp / c.hp_at_first).min(1.0);
                        let takes = c.bite * share;
                        hp -= takes;
                        lost += takes;
                        cost += takes * weight;
                        bites += takes;
                        if takes > 0.0 {
                            foresight.hit(at, takes, c.kind, c.record);
                        }
                        // Its knock goes on the way it came, and over the sea that is most of a job's end
                        let to = toward(c.pos, q);
                        let knocked_in = self.nav.as_ref().is_some_and(|n| {
                            n.grid
                                .ground(q[0] + to[0] * KNOCK_GOES, q[1], q[2] + to[1] * KNOCK_GOES)
                                .is_none_or(|g| g < n.water + IN_THE_AIR)
                        });
                        if knocked_in {
                            let sea = look.dead * KNOCKED_IN_DIES * share;
                            cost += sea * weight;
                            knocks += sea * weight;
                            bites += sea;
                        }
                        cost += knock * share * weight;
                        knocks += knock * share * weight;
                        bites += knock * share;
                    }
                    c.biting = None;
                    c.rest = BITE_REST;
                }
                continue;
            }
            // Off the feet's level there is nothing to stop for: it goes on until it stands right under them, and so feet coming down
            // land on it (F: 89 frames of job 452, seven at 0.7 to 2.2 under a fall, dead at the landing)
            let stops = if level { c.reach } else { UNDER_FEET };
            if off > stops {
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
                let speed = if free || c.round_gone || c.ramp {
                    c.speed
                } else {
                    c.speed * GOING_ROUND
                };
                let go = (speed * dt).min(off - stops);
                c.pos[0] += to[0] * go;
                c.pos[2] += to[1] * go;
                // Off the feet's level it is on the ground as it goes: what comes down a ramp or off a ledge is level with them when it gets there (seen, job 700: a Chum at 1.5 over
                // the feet no danger in the mind, one at 1.39 a bite, a way's sum 1700 apart from one frame to the next). A Fish Stick is no part of the map: what stands level
                // with feet on its top stays there
                if free
                    && !level
                    && let Some(nav) = self.nav.as_ref()
                {
                    if let Some(g) = nav
                        .grid
                        .ground(c.pos[0], c.pos[1] + STEP_UP, c.pos[2])
                        .filter(|g| *g >= nav.water)
                    {
                        c.pos[1] = g;
                    }
                }
            }
            if flat(c.pos, q) <= c.reach + REACHED && level {
                c.biting = Some(c.windup);
                continue;
            }
            // Up at feet standing over it, not at feet in the air, one at a time
        }
        st.hp = hp;
        st.lost = lost;
        st.cost = cost;
        st.knocks = knocks;
        st.bites = bites;
    }

    /// What is due to land, lands
    fn what_lands(&self, look: &Look, st: &mut State, step: i32) {
        let q = st.q;
        let weight = later(st.t);
        for (i, z) in look.fc.zones.iter().enumerate() {
            let bit = 1u64 << (i % 64);
            if !z.hard || st.hit & bit != 0 {
                continue;
            }
            // An Eel's head is after the feet in the mind, and its body counts once
            if z.name == "eel" && (st.eel_hit || z.radius >= EEL_HEAD_RADIUS) {
                continue;
            }
            let due = if z.frames <= 0.0 {
                st.t <= ZONE_NOW_FRAMES
            } else {
                z.frames <= st.t as f32 && z.frames > (st.t - step) as f32
            };
            if due && z.name == "missile" && st.inked_n < MISSILES_KEPT {
                st.inked[st.inked_n] = z.centre;
                st.inked_n += 1;
            }
            if due && z.holds(q, 0.0) {
                st.hit |= bit;
                st.eel_hit |= z.name == "eel";
                let takes = zone_takes(z, flat(z.centre, q));
                st.hp -= takes;
                st.lost += takes;
                st.cost += takes * weight;
                st.zones += takes;
                st.foresight.hit(st.t, takes, FROM_ZONE, 0);
            }
        }
        // What a Flyfish has yet to send: its place where the feet are as it is fixed
        let now = st.t as f32;
        let mut k = 0;
        while k < st.missiles_n {
            if st.missiles[k].place.is_none() && now >= st.missiles[k].fixes_at {
                st.missiles[k].place = Some(q);
            }
            if now >= st.missiles[k].lands_at {
                let place = st.missiles[k].place.unwrap_or(q);
                let takes = missile_takes(flat(place, q));
                if takes > 0.0 {
                    st.hp -= takes;
                    st.lost += takes;
                    st.cost += takes * weight;
                    st.zones += takes;
                    st.foresight.hit(st.t, takes, FROM_ZONE, 0);
                }
                if st.inked_n < MISSILES_KEPT {
                    st.inked[st.inked_n] = place;
                    st.inked_n += 1;
                }
                st.missiles_n -= 1;
                st.missiles[k] = st.missiles[st.missiles_n];
            } else {
                k += 1;
            }
        }
        // A Steelhead's bomb by its cycle, thrown where the feet are when it leaves
        if let Some(at) = st.bomb_at
            && st.t as f32 >= at
        {
            st.bomb_at = None;
            st.bomb = Some((q, at + STEEL_FLIES));
        }
        if let Some((place, at)) = st.bomb
            && st.t as f32 >= at
        {
            st.bomb = None;
            let takes = bomb_takes(flat(place, q));
            st.hp -= takes;
            st.lost += takes;
            st.cost += takes * weight;
            st.zones += takes;
            st.foresight.hit(st.t, takes, FROM_ZONE, 0);
        }
    }

    /// What is left alive at a look's end costs in its race with the gun, HP: each lesser in the order it gets to the feet, by its way there (none
    /// up a wall, on a Fish Stick's top or past what it cannot cross), against the gun from where they stand at the measured shares with the
    /// tank they have, a few units of backing firing where the ground behind is ours and no grate; what the gun kills before it arrives costs
    /// the frames, what arrives first its bites until it dies
    fn race_after(&self, look: &Look, st: &State) -> (f32, f32) {
        let q = st.q;
        let on_top = look.column.is_some_and(|axis| {
            flat(axis, q) < COLUMN_ON_TOP && q[1] >= axis[1] + PILLAR_TOP - COLUMN_UNDER
        });
        // Backing firing, facing it at the held weapon's walk, as far as the ground behind goes: walkable, no wall, no edge, no sea. Against
        // what walks no faster than that it never arrives while there is ground (a Splattershot firing at a walk is no slower than a
        // Cohock walks, so one out of reach at the start stays out of reach)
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
        let mut coming: Vec<(f32, &Comer)> = st
            .comers
            .iter()
            .filter(|c| c.hp.is_finite() && c.hp > 0.0 && c.kind != crate::world::KIND_EEL)
            .filter_map(|c| {
                if on_top {
                    return None;
                }
                // By the game's own way to the feet where its tables are loaded, whatever the level: a long way is a late arrival, not none
                let w = look.w;
                let table = crate::navtable::loaded(w.stage).and_then(|t| {
                    let rules = crate::navtable::Rules::of(c.kind)?;
                    t.way(c.pos, q, w.tide, rules)
                });
                let t = match table {
                    Some(way) => backed((way.length - c.reach).max(0.0), c.speed, room(c.pos)),
                    None => {
                        let level = (c.pos[1] - q[1]).abs() <= BITE_HIGH || c.ramp || c.rising;
                        if !level {
                            return None;
                        }
                        c.rest.max(0.0)
                            + backed((flat(c.pos, q) - c.reach).max(0.0), c.speed, room(c.pos))
                    }
                };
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
            let reach = gun_reach_to(q, c.pos);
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
            // Its bite lands its wind-up after it gets there, and only then: what dies meanwhile bites nothing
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

    /// What a plan gains by what follows the feet, brought nearer the basket by its end: its kill's eggs fall where it dies, and the carry from
    /// there is what is saved, a boss lured home sooner being worth more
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

    /// What the place a plan ends at is worth, in the sum's units: further from the basket is further for the eggs yet to come, the ground there
    /// being ours is speed and a tank, and with few ways out of there it is where what comes ends things (no drifting ever further from the
    /// basket, and no standing wherever what comes has pushed the feet: the place is planned)
    fn place_worth(&self, look: &Look, st: &State) -> f32 {
        let q = st.q;
        let w = look.w;
        let off = w.basket.map_or(0.0, |b| flat(q, b));
        let mut worth = -PLACE_FAR * off;
        // With an Eel after the feet, a place with no way on away from its head for some way yet is the end of a corridor its head comes down:
        // a death after the look, as one with no way out (no path is planned into a dead end)
        if let Some(nav) = self.nav.as_ref()
            && let Some(head) = st.comers.iter().find(|c| c.kind == crate::world::KIND_EEL)
        {
            let from_head = toward(head.pos, q);
            let goes_on = (0..16).any(|j| {
                let b = j as f32 * core::f32::consts::FRAC_PI_8;
                let d = [b.cos(), b.sin()];
                d[0] * from_head[0] + d[1] * from_head[1] > 0.0
                    && nav.dry_ahead(q, d, crate::tactics::EEL_ONWARD_FAR)
            });
            if !goes_on {
                worth -= look.dead * DEAD_LATER;
            }
        }
        // A grate: no ink to swim or fill the tank, every way off it at a walk, and what walks after the feet comes from both ends; what the
        // tank has is all there is till the feet are off it: a bad place to be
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
        // HP counts only as the risk of death it brings, a death as the eggs the rest of the job would bank (living longer is no reward
        // of itself, the kills and the eggs banked soonest are); a knock into the sea or off a top is a death's share already
        let mut danger = st.knocks;
        if let Some(axis) = look.column
            && (flat(axis, q) >= COLUMN_ON_TOP || q[1] < axis[1] + PILLAR_TOP - COLUMN_UNDER)
        {
            danger += COLUMN_LEFT + COLUMN_EGG_LEFT * look.eggs_up as f32;
        }
        let mut worth_of_eggs = EGG_VALUE * st.banked_worth
            + st.killed
            + self.place_worth(look, st)
            + self.brought_home(look, st);
        // A ring's kill, if its share is past the game's mark by its dive: what is left of the hold after the look painted at the rate the
        // look ended at, so a move that keeps the gun on it to the end counts it and one that leaves it does not
        if let Some(r) = self.ring_kill {
            let left = (r.dive_in - st.t as f32).max(0.0);
            let still = if st.ring_on && st.ink >= INK_FLOOR {
                crate::tactics::RING_SHARE_A_FRAME * left
            } else {
                0.0
            };
            let likely = ((st.ring_share + still - crate::tactics::RING_DONE)
                / crate::tactics::RING_SPREAD
                + 1.0)
                .clamp(0.0, 1.0);
            worth_of_eggs += EGG_VALUE * r.worth * likely * (-r.dive_in / PLAN_FADES).exp();
        }
        match st.dead_at {
            Some(t) if t <= DEAD_SURE => danger += look.dead,
            Some(_) => danger += look.dead * DEAD_LATER,
            None => {
                // A tank short at the end is no egg of its own: what the plan's next task needs of it is counted there (`PlanFirst::ink_by`), and it
                // kept the feet filling up with the eggs of a kill lying there (F: b240, this machine's job 182, `refill` 100 frames over `fetch`)
                // What is left to deal with after the look: its race with the gun from where the feet are, its bites HP still to lose (a Cohock and
                // two lessers can be killed standing still; nearness of its own is worth nothing, and so is distance)
                let (bitten, frames) = self.race_after(look, st);
                danger += frames * RACE_FRAME;
                // The HP at the end, and what is still to bite, as the measured odds of a death: what it adds to the odds now
                let hp_now = look.w.me.hp as f32;
                let hp_end = (st.hp - bitten).max(0.0);
                danger += look.dead * (death_odds(hp_end) - death_odds(hp_now)).max(0.0);
                // What the gun did to a boss: a kill's eggs, and for what is not done yet its share of them
                if let Some(b) = st.boss {
                    let done = 1.0 - st.boss_left.max(0.0) / b.frames.max(1.0);
                    let at = st.boss_dead.unwrap_or(st.t) as f32;
                    worth_of_eggs += EGG_VALUE
                        * b.worth
                        * done
                        * banked_by_the_end(look.w, b.at, at + b.frames * (1.0 - done), BOSS_EGGS)
                        * (-at / PLAN_FADES).exp();
                }
                // And when the plan's first task gets done, as it goes from here
                if let Some(plan) = &look.plan {
                    let there = st
                        .plan_there
                        .map_or(st.t as f32 + flat(q, plan.place) / SWIM, |at| at as f32);
                    // Short of the ink it takes by when it takes it, it comes to that much less: what is spent on what comes now
                    // is not there then, what fills meanwhile is (ink is kept back when the plan sees a Maws coming, ready ahead of time)
                    let short = plan.ink_by().map_or(0.0, |(need, by)| {
                        let fills = (by - st.t as f32).max(0.0) * TANK_FILLS * INK_FILLS_SHARE;
                        ((need - (st.ink + fills).min(1.0)) / need).clamp(0.0, 1.0)
                    });
                    // A kill goes when the gun is on it, from there or from here, and what it has done of it already has been counted
                    let (gun_to, left) = match (plan.kills(), st.boss) {
                        (Some(key), Some(b)) if b.key == key => {
                            (0.0, st.boss_left.max(0.0) / b.frames.max(1.0))
                        }
                        (Some(_), _) => (GUN_TO_TASK, 1.0),
                        _ => (0.0, 1.0),
                    };
                    let done = plan.done(there + gun_to).max(0.0);
                    let eggs = if plan.kills().is_some() {
                        BOSS_EGGS
                    } else {
                        1.0
                    };
                    worth_of_eggs += EGG_VALUE
                        * plan.worth
                        * left
                        * (1.0 - short)
                        * banked_by_the_end(look.w, plan.place, done, eggs)
                        * (-done / PLAN_FADES).exp();
                }
                // An egg got nearer home is worth something, one got to too
                let worth = |off: f32| (1.0 - off.min(WORTH_OFF) / WORTH_OFF).max(0.0);
                if st.holding {
                    let off = look.w.basket.map_or(WORTH_OFF, |b| flat(q, b));
                    worth_of_eggs += EGG_VALUE
                        * HELD_WORTH
                        * worth(off)
                        * banked_by_the_end(look.w, q, st.t as f32, 1.0);
                } else if let Some((off, e)) = look
                    .eggs
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| st.taken & (1 << k) == 0)
                    .map(|(_, e)| (flat(*e, q), *e))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                {
                    worth_of_eggs += EGG_VALUE
                        * LYING_WORTH
                        * worth(off)
                        * banked_by_the_end(look.w, e, st.t as f32 + off / SWIM, 1.0);
                }
            }
        }
        let parts = [
            ("bites", st.bites),
            ("zones", st.zones),
            ("ink", st.ink_lost),
            ("beam", st.beam),
            ("water", if st.water { st.lost } else { 0.0 }),
        ];
        let cause = parts
            .iter()
            .filter(|c| c.1 > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or("nothing", |c| c.0);
        Outcome {
            score: worth_of_eggs - danger,
            danger,
            no_way_out: st.dead_at.is_some_and(|t| t <= DEAD_SURE),
            lost: st.lost.min(look.w.me.hp.max(1) as f32),
            dead_at: st.dead_at,
            cause,
            to_zones: st.zones + st.ink_lost,
            banked: st.banked,
            then,
            foresight: st.foresight,
        }
    }

    /// The next frame's sums read on their own, with nothing of the frames before
    pub fn forget_sums(&self) {
        self.sums.borrow_mut().clear();
    }

    /// A move's sum as read over the last frames: see [`SUM_SHARE`]
    fn read_sum(&self, w: &World, key: SumKey, sum: f32, o: &Outcome) -> f32 {
        let mut sums = self.sums.borrow_mut();
        let (was, at) = *sums.entry(key).or_insert((sum, w.f));
        let read = if w.f > at + SUM_GAP || o.dead_at.is_some_and(|t| t <= SUM_DEAD_SOON) {
            sum
        } else {
            let frames = w.f.saturating_sub(at).max(1) as i32;
            was + (sum - was) * (1.0 - (1.0 - SUM_SHARE).powi(frames))
        };
        sums.insert(key, (read, w.f));
        read
    }

    /// The best plan that starts with a move: its first stage, the best two ways on from there, the best way on from each
    fn plan_from(&self, look: &Look, first: &Move) -> Outcome {
        let mut st = self.state_now(look);
        if first.stops_bomb {
            st.bomb_at = None;
        }
        // The gun on what comes goes to the boss in reach when none of that is, and on the boss to what comes when that is dead
        st.boss = match first.gun {
            MoveGun::Boss(b) => Some(b),
            MoveGun::Comers => look.boss,
            MoveGun::Silent | MoveGun::Elsewhere => None,
        };
        st.boss_left = st.boss.map_or(0.0, |b| b.frames);
        if let Way::Over(to, frames) = first.way {
            st.over = Some((st.q, 0.0, to, frames.max(1.0)));
            st.wall_hold = (self.points.iter().any(|d| d.wall.is_some() && d.at == to)
                || self
                    .wall
                    .as_ref()
                    .and_then(|m| m.up.hold.map(|h| [m.up.face[0], h, m.up.face[2]]))
                    == Some(to))
            .then_some(to);
        }
        // Turning back goes through a stop: the feet have that to lose before they go (F: a squid at 0.19, 16 to 32 frames;
        // seen, job 539: under a Maws, a way out and its opposite in turns for 60 frames, the feet going nowhere)
        if let Some(d) = self.way_at(look, &st, first) {
            let v = look.w.me.velocity;
            let back = -(d[0] * v[0] + d[1] * v[2]);
            if back > 0.0 {
                st.landing = back / SWIM * TURNING_BACK;
            }
        }
        // An Eel's head goes to where the feet go by its own ground, which a climb takes from it: the way round is a wait (its head has to
        // turn round to catch them)
        if let (Way::Over(to, _) | Way::To(to, _), Some(nav), Some((times, made_f))) =
            (&first.way, self.nav.as_ref(), self.eel_ground.as_ref())
            && let Some(c) = st
                .comers
                .iter_mut()
                .find(|c| c.kind == crate::world::KIND_EEL)
        {
            let gone = look.w.f.saturating_sub(*made_f) as f32;
            let ground = nav
                .grid
                .cell_of(to[0], to[2])
                .and_then(|(ix, iz)| times.get(iz * nav.grid.nx + ix).copied())
                .unwrap_or(f32::INFINITY)
                - gone;
            let straight = (flat(c.pos, *to) - c.reach).max(0.0) / c.speed;
            if ground > straight {
                c.rest = (ground - straight).min(look.horizon as f32);
            }
        }
        let (frames, step) = STAGES[0];
        self.advance(look, &mut st, first, frames, step, false);
        if st.dead_at.is_some() || st.t >= look.horizon {
            return self.outcome(look, &st, [Then::On; 2]);
        }
        let shoot = Move {
            way: Way::Stand,
            swim: false,
            gun: MoveGun::Comers,
            sheer: false,
            stops_bomb: false,
            does_plan: false,
            ring: true,
        };
        let eggs = Move {
            way: Way::Eggs,
            swim: true,
            gun: MoveGun::Silent,
            sheer: false,
            stops_bomb: false,
            does_plan: false,
            ring: true,
        };
        let any_eggs = st.holding || !look.eggs.is_empty();
        let go_on = |st: &mut State, then: Then, stage: (i32, i32)| match then {
            Then::On => self.advance(look, st, first, stage.0, stage.1, false),
            Then::Away => self.advance(look, st, first, stage.0, stage.1, true),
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
                    stops_bomb: false,
                    does_plan: true,
                    ring: true,
                };
                self.advance(look, st, &mv, stage.0, stage.1, false)
            }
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
                    stops_bomb: false,
                    does_plan: false,
                    ring: true,
                };
                self.advance(look, st, &mv, stage.0, stage.1, false)
            }
        };
        let to_a_boss = look.boss_point.is_some();
        let mut seconds: Vec<(Outcome, State, Then)> = Vec::with_capacity(4);
        let to_plan = look.plan.is_some();
        for then in [
            Then::On,
            Then::Away,
            Then::Shoot,
            Then::Eggs,
            Then::Boss,
            Then::Plan,
        ] {
            if (then == Then::Eggs && !any_eggs)
                || (then == Then::Boss && !to_a_boss)
                || (then == Then::Plan && !to_plan)
            {
                continue;
            }
            let mut next = st.clone();
            go_on(&mut next, then, STAGES[1]);
            seconds.push((self.outcome(look, &next, [then, Then::On]), next, then));
        }
        seconds.sort_by(|a, b| b.0.score.total_cmp(&a.0.score));
        // The best so far, and the eggs, whose worth shows only once banked
        let kept = seconds
            .iter()
            .enumerate()
            .filter(|(k, s)| {
                *k < PLANS_KEPT || s.2 == Then::Eggs || s.2 == Then::Boss || s.2 == Then::Plan
            })
            .map(|(_, s)| s);
        let mut best: Option<Outcome> = None;
        let mut safest: Option<Outcome> = None;
        let mut heard = |o: Outcome| {
            if best.is_none_or(|b: Outcome| o.score > b.score) {
                best = Some(o);
            }
            let guess = matches!(first.way, Way::To(..));
            let weighed = |o: &Outcome| o.danger - if guess { o.to_zones } else { 0.0 };
            if safest.is_none_or(|b: Outcome| weighed(&o) < weighed(&b)) {
                safest = Some(o);
            }
        };
        for (o, second, then) in kept {
            if second.dead_at.is_some() || second.t >= look.horizon {
                heard(*o);
                continue;
            }
            for last in [Then::Away, Then::Shoot, Then::Eggs, Then::Boss, Then::Plan] {
                if (last == Then::Eggs && !(second.holding || !look.eggs.is_empty()))
                    || (last == Then::Boss && !to_a_boss)
                    || (last == Then::Plan && !to_plan)
                {
                    continue;
                }
                let mut end = second.clone();
                let rest = look.horizon - second.t;
                go_on(&mut end, last, (rest, STAGES[2].1));
                heard(self.outcome(look, &end, [*then, last]));
            }
        }
        let mut o = best.unwrap_or_else(|| self.outcome(look, &st, [Then::On; 2]));
        if let Some(safe) = safest {
            o.danger = safe.danger;
            o.no_way_out = safe.no_way_out;
            o.to_zones = safe.to_zones;
        }
        o
    }

    /// The move a proposal's feet are, if it can be looked at
    fn move_of(&self, p: &Proposal, w: &World) -> Option<Move> {
        let running = p.name == self.task && !self.path.is_empty();
        let path = || Way::Path(self.path.clone());
        let on_a_column = self.column_under(w).is_some();
        let way = match p.feet {
            // An egg's way home, a throw from where it can
            _ if p.name == "carry" => Way::Eggs,
            Feet::Stay => Way::Stand,
            // Over a Fish Stick's top the stick is a step or two, to a rim or an egg, and not a way off it
            Feet::Climb(_) if on_a_column => Way::Stand,
            Feet::Dir(d) | Feet::Climb(d) => Way::Along(d),
            Feet::To(q, r) => {
                if running {
                    path()
                } else if let Some(frames) = p.by_map {
                    Way::Over(q, frames)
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
            stops_bomb: p.name == "steelhead_bomb",
            does_plan: self.plans_own(p.name, w),
            ring: !p.ring_off,
        })
    }

    /// The bosses in reach that can be hurt, the most worth having first
    fn bosses_in_reach(&self, w: &World, all: &[Proposal]) -> Vec<BossShots> {
        let mut out: Vec<BossShots> = all
            .iter()
            .filter_map(|p| p.shot)
            .filter(|s| s.class <= GunClass::Task && self.can_fire_at(w, s))
            .filter_map(|s| self.boss_shots(&s, w))
            // From here: a downed Scrapper's front is in reach and takes nothing (F: b222, 574 frames of a wave's last 10 s stood at one,
            // the gun on its rear held)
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
        let frames = s.kill_frames / BOSS_HIT_SHARE;
        Some(BossShots {
            key,
            at: s.point,
            frames,
            // What a window's kill saves is its next cycle: all that is put off till then (a boss not killed in one window is serious trouble at higher hazard levels)
            worth: (crate::schedule::kill_worth(f, w)
                + if s.class == GunClass::Window {
                    crate::schedule::cycle_of(f) / FRAMES_AN_EGG
                } else {
                    0.0
                })
                * s.worth_share,
            from: s.window.map_or(0.0, |w| w.0),
            until: match s.window {
                Some(w) => w.1,
                None if s.class == GunClass::Window => {
                    frames + GUN_UP + ACQUIRE_MOST + WINDOW_SPARE
                }
                None => f32::MAX,
            },
            back: s.back,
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

    /// Whether there is anything a look ahead can meet
    fn anything_to_meet(&self, w: &World, fc: &Forecast) -> bool {
        let p = w.pos();
        fc.chasers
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
                    && z.frames <= (STAGES[0].0 + STAGES[1].0 + STAGES[2].0) as f32
                    && flat(z.centre, p) < z.radius + NOTHING_NEAR
            })
    }

    /// The check: from the move arbitration chose, then the others in their order, the first that stands up to a look
    /// ahead beside the best of the plain ones, standing or going off any way; with none, that best one. Gives the place
    /// in the proposals of the one to take, what was turned down and why, and what the look came to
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
        let on_a_wall = !held
            && (crate::walls::on_wall(w)
                || (self.wall.is_some() && w.me.under_feet == crate::walls::AIR));
        let as_it_is = Checked {
            at: first,
            ..Checked::default()
        };
        if on_a_wall || !self.anything_to_meet(w, fc) {
            return as_it_is;
        }
        let wait = EGG_WAIT;
        let on_column = self.column_under(w).is_some();
        let eggs: Vec<[f32; 3]> = w
            .eggs
            .iter()
            .filter(|e| {
                finite(e.position) && e.state == wait && (on_column || !self.up_high(e.position))
            })
            .map(|e| e.position)
            .take(32)
            .collect();
        let left = (2 - i32::from(w.wave)).max(0) * 6000 + w.timer.max(0);
        let mut look = Look {
            w,
            fc,
            eggs,
            horizon: w.timer.clamp(STAGES[0].1, STAGES.iter().map(|s| s.0).sum()),
            dead: EGG_VALUE * JOB_EGG_RATE * left.max(0) as f32 / 60.0,
            column: self.column_under(w),
            plan: self.plan_first(w),
            boss: self.bosses_in_reach(w, all).first().copied(),
            eggs_up: w
                .eggs
                .iter()
                .filter(|e| finite(e.position) && self.up_high(e.position))
                .count(),
            beam: w
                .foes
                .iter()
                .find(|s| {
                    s.raw.kind == KIND_STINGER
                        && s.raw.behaviour_state == STINGER_SHOT
                        && s.raw.target == w.me.slot as i8
                })
                .map(|s| {
                    (
                        s.pos,
                        (BEAM_LASTS - s.raw.state_time).max(STAGES[0].1 as f32),
                    )
                }),
            boss_point: None,
        };
        let points = self.best_points(w, fc, &look, all);
        if points.iter().any(|(d, _, _)| d.wall.is_some()) {
            let mut n = self.wall_points.get();
            n[0] += 1;
            self.wall_points.set(n);
        }
        look.boss_point = points.iter().find_map(|(d, gun, _)| match gun {
            MoveGun::Boss(b) => Some((d.at, d.frames, *b)),
            _ => None,
        });
        // What is begun cannot be weighed: a roll's arc, a jump, a throw, a bomb in hand, feet in the water with only that way out, and an
        // egg in a wave's last seconds
        let begun = |p: &Proposal| {
            w.f < self.roll_until
                || self.swim_jump.is_some()
                || self.throw_under_way.is_some()
                || p.layer == Layer::Hands
                || p.name == "land"
                || p.name == "knocked"
                || (p.name == "carry" && w.timer < EGGS_ONLY)
                // The mind has no walls in it: on one nothing bites (F: no hit in 167 on one), so what gets there first gets there
                || (matches!(p.feet, Feet::Wall(_))
                    && self.wall.as_ref().is_some_and(|m| {
                        fc.next_bite()
                            .is_none_or(|c| c.t_bite > m.frames_to_wall(w) + WALL_OUT_OF_REACH)
                    }))
        };
        if begun(&all[first]) {
            let risk = self
                .move_of(&all[first], w)
                .map_or(Risk::default(), |mv| Risk::of(&self.plan_from(&look, &mv)));
            return Checked { risk, ..as_it_is };
        }
        // What has no way to be looked at yet goes, as it did: its way is the search's
        let Some(first_move) = self.move_of(&all[first], w) else {
            return as_it_is;
        };
        // A teammate's ring is above the sum, before everything else, all but for a way there that certainly kills:
        // two down ends the job. Then it is weighed as anything else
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
        // A plain move keeps for going on where it goes, and nothing for its name alone. A leap begun is one to see through: what it is for is on the far side, and given up half way it
        // has been nothing (F: 167 of them in 40 jobs, a median of 13 frames and 0.9 units, none of them jumped; a squid's swim up to top speed, then the jump over the water)
        let running_way = |name: Name, way: &Way| {
            let going = going_of(way);
            if name != self.task || !self.going.same(&going) {
                0.0
            } else if name == "leap" {
                // For as long as a leap takes: its far side reached, or never reached, it has nothing more to say (F: b165, job 13, 1291 frames of `leap`
                // standing still at its far side, kept by this over a Fish Stick)
                if w.f < self.going_since + LEAP_KEEPS_FOR {
                    LEAP_KEEPS
                } else {
                    0.0
                }
            } else {
                just_started(name, self.going_since)
            }
        };
        // All that is proposed
        let weighed = |o: &Outcome, mv: &Move| {
            // A straight line is only a guess at a way the map will find, which goes round what is due to land: what the line
            // runs into there does not count against it
            let guess = matches!(mv.way, Way::To(q, _) if flat(w.pos(), q) > GUESS_FROM);
            let by_zones = guess && matches!(o.cause, "zones" | "ink");
            o.score
                + if guess { o.to_zones } else { 0.0 }
                + if by_zones && o.no_way_out {
                    look.dead
                } else {
                    0.0
                }
        };
        let order: Vec<usize> = core::iter::once(first)
            .chain((0..all.len()).filter(|i| *i != first && all[*i].layer <= Layer::Prepare))
            .filter(|i| all[*i].feet != Feet::None)
            .take(MOST_TRIED)
            .collect();
        self.sums
            .borrow_mut()
            .retain(|_, (_, at)| w.f <= *at + SUM_GAP);
        let mut winner: Option<(f32, usize, Outcome)> = None;
        let mut first_says = String::new();
        for i in order {
            let p = &all[i];
            let Some(mv) = self.move_of(p, w) else {
                continue;
            };
            let o = self.plan_from(&look, &mv);
            // Being first says something for what brings eggs, an egg on its way most of all: that is what the job is for, and HP
            // comes back. A way of meeting what comes, or ground to paint, has no say over the others by being first, and what the feet
            // do with nothing else to do has none by being first or by running: it was walking home past a Cohock it could kill (F: b183,
            // job 93, `patrol` 150 to 220 against `fight` -50 to -230, 150 and 120 of it for being first and running, a Cohock of 3280 at 4.6
            // to 6.6 shot at for 10.7 s, ZR down on 30% of them; it circled and dodged what it had reckoned it could kill)
            // Nor a refill: ink is no egg, and what the plan needs of it its task counts (F: b240, this machine's job 182, `refill` first by its
            // layer kept 150 over going for the three eggs of a Flipper's kill lying by the basket for 100 frames)
            let idle = p.layer == Layer::Idle;
            let keeps = if idle
                || i != first
                || matches!(p.name, "fight" | "guard" | "paint_ground" | "refill")
            {
                0.0
            } else if p.name == "carry" {
                FIRST_KEEPS_EGG
            } else {
                FIRST_KEEPS
            };
            // Proposals of one name offered as candidates, each to its own place, keep sums of their own
            let shared = all.iter().filter(|q| q.name == p.name).count() > 1;
            let key = if shared {
                sum_key(p.name, &mv)
            } else {
                (p.name, 0, 0, 0)
            };
            let read = self.read_sum(w, key, weighed(&o, &mv), &o);
            let running_keeps = if idle { 0.0 } else { running(p.name) };
            let score = read + running_keeps + keeps + EGG_VALUE * p.worth;
            if i == first {
                first_says = o.says();
            }
            if winner.as_ref().is_none_or(|b| score > b.0) {
                winner = Some((score, i, o));
            }
        }
        // And the plain ways of meeting what comes: holding fire here, backing firing and swimming off, along each way
        let in_reach = fc.chasers.iter().any(|c| in_gun_reach(w.pos(), c.pos));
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
        let mut hear = |rank: f32, score: f32, mv: Move, o: Outcome, name: Name, say: GunSay| {
            heard.push((rank, score, mv, o, name, say));
        };
        // What else the gun could be on: a boss in reach that can be hurt
        let bosses = self.bosses_in_reach(w, all);
        // The way from what comes in reach, nearer ones for more
        let from_comers = {
            let p = w.pos();
            let mut v = [0.0f32, 0.0];
            for c in fc.chasers.iter().filter(|c| in_gun_reach(p, c.pos)) {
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
            stops_bomb: false,
            does_plan: false,
            ring: true,
        };
        let o = self.plan_from(&look, &stand);
        // A stand is a fight or nothing: to stand still with nothing to fire at is no way of meeting what comes, unless there is
        // no other (F: b138, `away` standing still on 61% of its frames at the lowest level)
        let name = if can_fire { "fight" } else { "away" };
        let score = self.read_sum(w, sum_key(name, &stand), o.score, &o) + running(name);
        let say = if can_fire {
            GunSay::Comers
        } else {
            GunSay::NoSay
        };
        let rank = if can_fire { score } else { f32::MIN };
        hear(rank, score, stand, o, name, say);
        for b in &bosses {
            let mv = Move {
                way: Way::Stand,
                swim: false,
                gun: MoveGun::Boss(*b),
                sheer: false,
                stops_bomb: false,
                does_plan: false,
                ring: true,
            };
            let o = self.plan_from(&look, &mv);
            let score = self.read_sum(w, sum_key("fight", &mv), o.score, &o) + running("fight");
            hear(score, score, mv, o, "fight", GunSay::Boss(b.key));
        }
        for k in 0..WAYS {
            let a = k as f32 * core::f32::consts::TAU / WAYS as f32;
            let d = [a.cos(), a.sin()];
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
            // Of equals, the one going the way the feet are, and toward what the plan goes for: a run from what comes
            // has somewhere to go (fleeing and banking at once; F: b113, `away` 24% of a job's frames, going nowhere)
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
                stops_bomb: false,
                does_plan: false,
                ring: true,
            };
            let o = self.plan_from(&look, &mv);
            let score =
                self.read_sum(w, sum_key("away", &mv), o.score, &o) + running_way("away", &mv.way);
            hear(score + keeps, score, mv, o, "away", GunSay::NoSay);
            // In a ring's dive with its paint holding the gun, the same way as a swim with the ring let go: painting on at a walk and getting
            // out swimming are both there to weigh, and one of them, not the two ways in turns, goes (F: b209, job 148, two ways of `away`
            // at the ring's walk taken by turns for 100 frames, the dive on the feet)
            if in_the_dive {
                let mv = Move {
                    way: Way::Along(d),
                    swim: true,
                    gun: MoveGun::Silent,
                    sheer: false,
                    stops_bomb: false,
                    does_plan: false,
                    ring: false,
                };
                let o = self.plan_from(&look, &mv);
                let score = self.read_sum(w, sum_key("away", &mv), o.score, &o)
                    + running_way("away", &mv.way);
                hear(score + keeps, score, mv, o, "away", GunSay::NoSay);
            }
            // On a Fish Stick's top every way is off it, and that goes at a squid's speed. Backing is from what comes: a walk at it
            // firing is the distance given away
            if !on_column && d[0] * from_comers[0] + d[1] * from_comers[1] >= 0.0 {
                let guns = can_fire
                    .then_some((MoveGun::Comers, GunSay::Comers))
                    .into_iter()
                    .chain(
                        bosses
                            .iter()
                            .map(|b| (MoveGun::Boss(*b), GunSay::Boss(b.key))),
                    );
                for (gun, say) in guns {
                    let mv = Move {
                        way: Way::Along(d),
                        swim: false,
                        gun,
                        sheer: false,
                        stops_bomb: false,
                        does_plan: false,
                        ring: true,
                    };
                    let o = self.plan_from(&look, &mv);
                    let score = self.read_sum(w, sum_key("clear", &mv), o.score, &o)
                        + BACKING_KEEPS
                        + running_way("clear", &mv.way);
                    hear(score + keeps, score, mv, o, "clear", say);
                }
            }
        }
        // And straight for the nearest egg, whatever the plan has first
        if w.held <= 0 && !look.eggs.is_empty() {
            let mv = Move {
                way: Way::Eggs,
                swim: true,
                gun: MoveGun::Silent,
                sheer: false,
                stops_bomb: false,
                does_plan: false,
                ring: true,
            };
            let o = self.plan_from(&look, &mv);
            let score = self.read_sum(w, sum_key("eggs", &mv), o.score, &o) + running("eggs");
            hear(
                score + GOAL_PULL + AWAY_KEEPS,
                score,
                mv,
                o,
                "eggs",
                GunSay::NoSay,
            );
        }
        // And for eggs with the gun on what comes, at a walk firing: A banks all the same, so the feet stay by the basket banking what lies
        // there and clear what comes near; with nothing in reach the gun has nothing to do
        let by_basket = w.basket.is_some_and(|b| {
            flat(b, w.pos()) <= DEPOSIT_NEAR && (b[1] - w.pos()[1]).abs() <= BANK_HIGH
        });
        if can_fire && ((w.held <= 0 && !look.eggs.is_empty()) || (w.held > 0 && by_basket)) {
            let name = if w.held > 0 { "carry" } else { "eggs" };
            let mv = Move {
                way: Way::Eggs,
                swim: false,
                gun: MoveGun::Comers,
                sheer: false,
                stops_bomb: false,
                does_plan: false,
                ring: true,
            };
            let o = self.plan_from(&look, &mv);
            let score = self.read_sum(w, sum_key(name, &mv), o.score, &o) + running(name);
            hear(score, score, mv, o, name, GunSay::Comers);
        }
        // And over a gap near the feet, as a squid, which is where what chases has the long way round
        if let Some(nav) = self.nav.as_ref() {
            // The gap a leap under way goes over stays what it is weighed for, whichever edge is nearest by now
            let kept = self.leap_over;
            let others = nav.jumps_near(w.pos(), JUMPS_FROM);
            let near = kept.into_iter().chain(others.into_iter().filter(|(_, to)| {
                kept.is_none_or(|(_, k)| flat(k, *to) > crate::brain::LEAP_SAME)
            }));
            for (from, to) in near {
                // Down at the sea's edge a bite's knock is the sea
                if flat(w.pos(), to) < LEAP_THERE || nav.is_shore(to[0], to[2]) {
                    continue;
                }
                // Its speed comes from a swim, and that from ink behind the takeoff, unless the gap is one a walk gets over
                let back = toward(to, from);
                let swum = [0.5, 1.0, 1.5].iter().all(|r| {
                    self.paint
                        .ours(from[0] + back[0] * r, from[2] + back[1] * r, w.f)
                });
                if !swum && crate::nav::jump_speed_for(flat(from, to), from[1] - to[1]) > WALK {
                    continue;
                }
                let mv = Move {
                    way: Way::Path(vec![from, to]),
                    swim: true,
                    gun: MoveGun::Silent,
                    sheer: false,
                    stops_bomb: false,
                    does_plan: false,
                    ring: true,
                };
                let o = self.plan_from(&look, &mv);
                let score = self.read_sum(w, sum_key("leap", &mv), o.score, &o)
                    + running_way("leap", &mv.way);
                hear(score, score, mv, o, "leap", GunSay::NoSay);
            }
        }
        // And to each of the places there are to be, by the map's way, walls and gaps and all at their cost (with nowhere left to go, a
        // wall painted and climbed opens up room, and the search finds it)
        for d in &self.places {
            let mv = Move {
                way: if d.up {
                    Way::Over(d.at, d.frames)
                } else {
                    Way::To(d.at, PLACE_ARRIVE)
                },
                swim: true,
                gun: MoveGun::Silent,
                sheer: false,
                stops_bomb: false,
                does_plan: false,
                ring: true,
            };
            let o = self.plan_from(&look, &mv);
            let score = self.read_sum(w, sum_key("place", &mv), o.score, &o)
                + running_way("place", &mv.way);
            hear(score, score, mv, o, "place", GunSay::NoSay);
        }
        // And the points near the feet: each ranked by a first score, the best weighed in full, with the gun on a boss whose shots tell from
        // there, a window's included that is out of reach or line from here: no one stand is chosen for it beforehand, all are enumerated
        for (d, gun, say) in points {
            let mv = Move {
                way: Way::Over(d.at, d.frames),
                swim: true,
                gun,
                sheer: false,
                stops_bomb: false,
                does_plan: false,
                ring: true,
            };
            let o = self.plan_from(&look, &mv);
            let score = self.read_sum(w, sum_key("point", &mv), o.score, &o)
                + running_way("point", &mv.way);
            hear(score, score, mv, o, "point", say);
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
        let plain = heard
            .into_iter()
            .filter(|h| {
                most.is_none_or(|(score, name, say)| {
                    h.4 == name && h.5 == say && h.1 >= score - KEEPS_AMONG
                })
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let over = |i: usize, o: Outcome, first_says: String, all: &Vec<Proposal>| {
            let gun = match self.gun_of(&all[i], w) {
                MoveGun::Silent => GunSay::NoSay,
                MoveGun::Comers => GunSay::Comers,
                MoveGun::Boss(..) | MoveGun::Elsewhere => GunSay::Own,
            };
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
            }
        };
        let Some((_, score, mv, o, name, say)) = plain else {
            let Some((_, i, o)) = winner else {
                return as_it_is;
            };
            return over(i, o, first_says, all);
        };
        if proposed >= score {
            let (_, i, o) = winner.expect("a score means a winner");
            return over(i, o, first_says, all);
        }
        let rejected = vec![(all[first].name, first_says)];
        let mut i = Proposal::new(
            Layer::Survive,
            9.0,
            name,
            format!("best of the plain moves, {}", o.says()),
        );
        i.fires = mv.gun != MoveGun::Silent;
        i.ring_off = !mv.ring;
        i.commit = crate::brain::Commit::Going(going_of(&mv.way));
        match mv.way {
            Way::Along(d) => {
                i.feet = Feet::Dir(d);
                i.swim = mv.swim;
            }
            Way::Path(points) => {
                // Over a gap, the way it was weighed by: the map's goes round it as often as not (F: b170, 31 of them in 5 jobs, 2 jumped)
                i.feet = points.last().map_or(Feet::Stay, |q| Feet::To(*q, EGG_GOT));
                i.over = (points.len() == 2).then(|| (points[0], points[1]));
                i.swim = true;
            }
            Way::To(q, r) => {
                i.feet = Feet::To(q, r);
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
                    Some(up) => {
                        let mut n = self.wall_points.get();
                        n[1] += 1;
                        self.wall_points.set(n);
                        Feet::Wall(up)
                    }
                    None => Feet::To(q, PLACE_ARRIVE),
                };
                i.swim = true;
            }
            Way::Eggs => {
                let p = w.pos();
                let nearest = look
                    .eggs
                    .iter()
                    .min_by(|a, b| flat(**a, p).total_cmp(&flat(**b, p)));
                // One held is banked from where the feet are, by the basket
                i.feet = match nearest {
                    Some(e) if w.held <= 0 => Feet::To(*e, EGG_GOT),
                    _ => Feet::Stay,
                };
                i.swim = mv.swim;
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
        }
    }
}
