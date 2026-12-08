//! The arbitration: from what every tactic asks at this present to one controller line.
//!
//! What the design makes impossible rather than patches:
//!
//! - **Tactics have no side effects.** Each is a `&self` function in [`crate::tactics`] that returns a
//!   [`Proposal`]; the compiler stops it changing anything. A proposal names its [`Commit`], which only
//!   the winner's gets to make, in [`Brain::commit`].
//! - **The feet, the gun and the hands are chosen apart.** Feet go by [`Layer`], in strict order, so a
//!   thing of a lower layer can never win over a higher one whatever its number says. The gun goes by
//!   [`GunClass`], among all the proposals: a walk to the basket still shoots what stands in the way,
//!   and a kill window's target keeps the gun while the feet step away from a Chum. A Chum takes the
//!   gun from a kill window only if it will bite before the window's shots are done.
//! - **Nothing fires without being able to hit.** A shot is fired only with the aim on by the
//!   measured ballistics ([`crate::gun`]), in reach, with a clear line, and a target whose HP has not
//!   fallen after five shots is out of bounds from that place ([`crate::gun::FireLog`]), which sends the
//!   tactic to another stand.
//! - **There is always something to do.** The lowest layer always proposes (paint and keep moving),
//!   and the log counts the frames that nothing moved or fired.

use crate::control::{self, Action};
use crate::danger::Forecast;
use crate::geom::{dist, finite, flat, toward, unit2};
use crate::gun::{self, FireLog};
use crate::nav::Nav;
use crate::paint::{Owner, PaintMap};
use crate::rescue::RESCUE;
use crate::rollout::GunSay;
use crate::stands::{ColumnPlan, RearPlan, SteelPlan};
use crate::walls::{self, WallMove};
use crate::world::{Foe, KIND_PILLAR, World};
use std::collections::HashMap;

/// A walker's speed, units a frame (F, clean full stick, 1.0x and 2.5x)
pub const WALK: f32 = 0.096;
/// A walker's speed while firing (F)
pub const WALK_FIRING: f32 = 0.072;
/// A squid's speed on our ink, with its start counted (F: top 0.192, 0.138 over short stretches)
pub const SWIM: f32 = 0.17;
/// A squid's speed on bare ground (F)
pub const SQUID_BARE: f32 = 0.074;
/// A walker's speed on the enemy's ink (old job's rows; rough)
pub const WADE: f32 = 0.04;
/// Across it as it is done, a tap and the wade between: what stretches of it made good (F: b101, b113, 193 stretches, 0.04 to
/// 0.059 a frame; 0.09 until now, which had the look ahead go through it, and 6% of the time there took 24% of the hits)
pub(crate) const WADE_TAPPED: f32 = 0.05;
/// Under this no shot is fired: a shot's share of the tank is 0.0098 (F)
pub const INK_FLOOR: f32 = 0.03;
/// A tapped weapon's ZR, frames down (G: held longer a roller rolls, a brella opens)
const TAP_FRAMES: u64 = 2;
/// Frames between a charge let go and the next (G: the shot leaving, and the lock of a shot on the feet)
const CHARGE_AGAIN: u64 = 6;
/// A bite's knock: the HP that takes, how long it goes on (F: jobs 688, 689, 695, 706: at 0.3 a frame, 0.05 still after 35 with the stick at rest, 3.5 to 5 units)
const KNOCK_HP: i32 = 150;
const KNOCK_LASTS: u64 = 70;
/// The gun's name when it finishes what it had nearly killed: within so many shots of dead, its last shot no longer ago than this, for at most so many frames (G)
pub(crate) const FINISH: Name = "finish";
const FINISH_SHOTS: f32 = 2.0;
const FINISH_GAP: u64 = 8;
const FINISH_MOST: u64 = 30;
/// How far along its line past the reach a window's shots still go (F: hits to 12)
const WINDOW_REACH_MORE: f32 = 1.0;
const CARRIED_MOST: f32 = 0.5;
/// A wall's face is read from this far up its foot
const WALL_LOOK_FROM: f32 = 0.5;
/// And a Fish Stick's, read as it is: what is at its foot is what a squid goes up from
const COLUMN_LOOK_FROM: f32 = 0.2;
/// How far ahead a grate is looked for: the frames to stand up, at a squid's speed (G)
const GRATE_LOOK: [f32; 3] = [0.7, 1.4, 2.1];
/// Something really on it means under this HP or this many coming within this far (G), and then these wait: each
/// walks to something big and stands there. What is not about to bite is shot on the way
const PRESSED_HP: i32 = 800;
/// Under [`PRESSED_HP`] it is trouble with a bite this many frames off, and under this always: a bite has
/// landed, for the enemy's ink stops at 600
const PRESSED_BITE: f32 = 60.0;
const PRESSED_BITTEN: i32 = 590;
const PRESSED_CROWD: usize = 3;
const PRESSED_NEAR: f32 = 6.0;
const PRESSED_WAITS: [Name; 14] = [
    "flyfish",
    "flyfish_wait",
    "pillar_coming",
    "lid_lure",
    "paint_ring",
    "steelhead",
    "stinger",
    "big_shot",
    "pillar",
    "pillar_shot",
    "climb",
    "climb_top",
    "hunt",
    "snatcher",
];
/// Frames from the wave's end under which only eggs count: an egg still carried at its end counts for nothing, and
/// nothing killed now brings any home (in the last seconds, banking eggs while fleeing beats a kill)
pub(crate) const EGGS_ONLY: i32 = 600;
/// Under a salvo a place this far off and more has the feet go there, where one nearer has them about to stop
const KEEP_GOING_LEAST: f32 = 3.0;
/// A roll: the least speed for one (F: the player's, 0.147 and up), the most of the turn's cosine (F: it
/// takes a turn of about 90 degrees: at 60 the same B is a plain jump, slower and shorter), frames of its
/// arc, of B, and before another, how far it comes down
const ROLL_SPEED: f32 = 0.14;
const ROLL_COS: f32 = 0.0;
const ROLL_FRAMES: u64 = 46;
const ROLL_B: u64 = 8;
const ROLL_AGAIN: u64 = 60;
const ROLL_REACH: f32 = 8.0;
/// How many places along its way are looked at
const ROLL_LOOKS: u32 = 4;
/// How many places along a line are looked at against a rim
const RIM_LOOKS: u32 = 24;
/// A Chum that bites later than this is no target for feet on their way (G: it is about 6.7 off, and from a shot's reach it
/// takes two seconds that are the boss's), and later than this no shot from the ink kept for the next kill (G: about what
/// a Chum takes to kill and aim at)
const CHUM_WAITS: f32 = 60.0;
/// This many within this far is a crowd (G)
const CHUM_CROWD: usize = 3;
const CHUM_CROWD_NEAR: f32 = 12.0;
/// A shockwave's reach in height (R), and how far off its line the feet jump: ahead of it for the jump's first 8 frames
/// at its 0.078 a frame, and past it (G)
const WAVE_HIGH: f32 = 2.8;
const WAVE_AHEAD: f32 = 0.7;
const WAVE_PAST: f32 = 0.2;
/// A paint shot is judged by the counter this many frames on: at least this much more is new ground; this many in a row
/// without it and paint shots stop for this many frames (F: 28 of a job's 73 patrol shots added nothing, b98)
const PAINT_JUDGED: u64 = 28;
const PAINT_ROSE: u32 = 20;
const PAINT_DRY_SHOTS: u32 = 2;
const PAINT_REST: u64 = 120;
/// Frames more of fire a lob is given before it counts as doing nothing: it is that long in the air (F: the flight law)
const LOB_PATIENCE: u32 = 45;
/// How long our ink is taken to last in a Fish Stick's rain, frames (F: job 214 and on)
const PILLAR_RAIN_LASTS: u64 = 150;
/// Where the aim rests with nothing to look at: level (`gun::pitch_of(0)`), where what comes will be. Down is for
/// painting. The player's own rest a little under that they call a bad habit, nothing to learn from
const REST_PITCH: f32 = -0.07;
/// On the enemy's ink: how far along the way the shots go, and after how many frames still on it the feet are stuck and it
/// is a tap's turn (F, G: the player's stretches are out in about 12 frames, the longest 43)
const WADE_AHEAD: f32 = 3.5;
const WADE_STUCK: u64 = 30;
/// A tap at the feet. The aim goes down at full rate, and turns back as ZR goes down: the shot leaves 2
/// frames after ZR, and the aim goes on down for 4 after the gyro turns. The shot wants to leave at
/// `FLICK_SHOT` or lower, where it landed on the feet (seen on enemy ink: 22 of 26 below -0.75 freed them
/// within 14 frames, 6 of 13 at -0.5 to -0.75, and on bare ground the ink ran 4 units on ahead, F). From
/// level that is about 8 frames to ZR, ink 0.009
const FLICK_PITCH: f32 = -0.95;
const FLICK_SHOT: f32 = -0.85;
const FLICK_LEAD: f32 = 2.0;
/// How far the camera may be off the tap's way at a tap, degrees: it turns as it goes down, up to 14
/// degrees a frame, and what the tap opens lies along the camera (G)
const FLICK_YAW: f32 = 25.0;
/// As low as this a shot lands on the feet whichever way the camera is going: it does not wait for the turn
/// (seen, job 250: 20 frames and more at -0.9 on the enemy's ink, a camera after a wish that kept changing)
const FLICK_ANY_WAY: f32 = -0.92;
/// How far ahead a tap's way has to be ground at the feet's height that takes ink, and how near that height
/// (seen, job 217: at a ledge's edge, aim on what was below, 28 taps down the wall in 640 frames)
const FLICK_GROUND: [f32; 2] = [0.8, 1.6];
const FLICK_LEVEL: f32 = 0.6;
/// Frames ZR is down (F: one shot), the most frames the aim gets to go down, and the frames before another
const FLICK_TAP: u64 = 2;
const FLICK_MOST: u64 = 22;
const FLICK_AGAIN: u64 = 8;
/// Frames after a tap that the feet go on as a squid, whatever their task wanted, and what bites sooner than
/// this comes first (G), and the least ink for one
const FLICK_FREE: u64 = 40;
const FLICK_BITE: f32 = 6.0;
const FLICK_INK: f32 = 0.04;
/// How near what comes the aim has to be, degrees, for the shots to go before a tap
const FLICK_AIM_NEAR: f32 = 15.0;
/// And the HP for the wait, and not so many coming that the feet have to be free (seen, job 324: a Chum, a Cohock and a
/// Smallfry within 3, the feet still on the enemy's ink, firing, 1000 to 0 in 60 frames)
const FLICK_HURT: i32 = 600;
const FLICK_CROWD: usize = 2;
const FLICK_CROWD_NEAR: f32 = 6.0;
/// A step on the path this much up is a wall, and it is begun on from this near its foot
const UP_EDGE: f32 = 0.46;
const UP_SEE: f32 = 2.6;
/// How many steps of the path are looked along for one, and how near another's top is the same wall
const UP_LOOK: usize = 10;
const UP_SAME: f32 = 2.0;
/// And its foot this near: the same side of a Fish Stick
const UP_SIDE_SAME: f32 = 1.2;
/// Frames after a jump's end before another
const WALL_JUMP_AGAIN: u64 = 30;
/// Frames a task whose place has no way to it leaves the feet to the next (G)
const NO_WAY_FOR: u64 = 60;
/// What a single shot paints, measured: a shot is one with no fire for this many frames before it and none after until it is read; so many
/// watched at once and kept, looked at so far round its landing, read once the map's word there is this much newer (F: at 16, 3 of 4 read nothing yet;
/// the one read at 39 had 36 cells), given up after so long
const BLOB_ALONE: u64 = 20;
const BLOB_WATCHED: usize = 4;
const BLOB_KEPT: usize = 200;
const BLOB_LOOK: f32 = 3.0;
const BLOB_READ_AFTER: u64 = 40;
const BLOB_GIVE_UP: u64 = 90;
/// The forward check's time is counted in steps of this, nanoseconds, up to so many: a present is 16.7 ms
const CHECK_STEP: u64 = 100_000;
const CHECK_STEPS: usize = 200;
/// How long a wall that did not go is left out of the ways, frames (G)
const UP_FAILED_FOR: u64 = 1200;
/// A squid going this fast that is told to stop cancels its slide with a shot
const CANCEL_SPEED: f32 = 0.1;
/// The sub-weapon's cancel: frames of R alone before ZL comes back, at the least of both (R let go before 11 frames
/// from the start throws the bomb, whatever else is down: F, 9 did, 11 and 13 did not, at full ink), and of ZL after
/// R lets go. Frames from one to the next, and after a shot, whose lock on the feet keeps the stance off
const R_CANCEL_ZL: u64 = 10;
const R_CANCEL_BOTH: u64 = 3;
const R_CANCEL_AFTER: u64 = 2;
const R_CANCEL_AGAIN: u64 = 45;
const R_CANCEL_AFTER_SHOT: u64 = 20;
/// Frames R is held at the most for the game to take ZL (G)
const R_CANCEL_MOST: u64 = 60;
/// A main strafe's turn and the swim's part of it, frames (F: 12 and 10)
/// A shot's strip: how near the feet's level what it was fired at, and how far along it goes, units
const STRIP_LEVEL: f32 = 3.0;
const STRIP_REACH: f32 = 8.5;
/// How far round the basket the patch of our ink is counted for the log
const PATCH_COUNTED: f32 = 40.0;
/// The left stick's small moves while firing standing: how far off the target the aim is for them to go its way, degrees, frames of
/// each side else, how far ahead the ground is looked at, how far off a dive's ring they keep, and how hard the stick is pushed (G)
const NUDGE_AIM_OFF: f32 = 3.0;
const NUDGE_FRAMES: u64 = 20;
const NUDGE_LOOK: f32 = 1.0;
const NUDGE_KEEP: f32 = 0.5;
const NUDGE_PUSH: f32 = 0.35;
/// How many of a ring's places shot at are kept
const RING_SHOT_KEPT: usize = 128;
/// A jump at a ring: frames of B, and frames before another, its time in the air (F: the player's 35)
const HOP_B: u64 = 8;
const RING_HOP_AGAIN: u64 = 36;
/// A shot passing this near ground that stands this much higher than the feet, a ledge's lip, is taken by it (F: b188, job 92, 0.41
/// over it by the grid and no hit in 160 frames; G for how much less still gets by)
const SHOT_CLEARS: f32 = 0.5;
const LIP_ABOVE: f32 = 0.5;
/// How finely a lob's flight is looked along for what is in its way, units
const LOB_SAMPLE: f32 = 0.25;
/// What the gun is on counts as this many frames of turning nearer than it is
const GUN_STAYS: f32 = 10.0;
/// The way of late: how much of a frame's wish goes into it, and how strong it has to be to mean anything
const WAY_FOLLOW: f32 = 0.1;
const WAY_STEADY: f32 = 0.5;
/// What a step of a way out back against the way of late costs more, frames
const WAY_BACK: f32 = 5.0;
/// Nearer than this a target is aimed at as if it stood this far off, and nearer than the next its bearing
/// is let be
const AIM_CLOSE: f32 = 2.5;
const AIM_UNDER_NOSE: f32 = 0.8;
/// An aim moving less than this a frame, up and down in `aim_pitch` and round in the sine of the turn, is still
const AIM_STILL_PITCH: f32 = 0.02;
const AIM_STILL_TURN: f32 = 0.03;
/// And one not painted for what was coming, frames
const UP_HUNTED_FOR: u64 = 180;
/// Frames a wall's ink is taken to last: the wave, for nothing took it off that was seen, and a swim stopped by what did paints from there (what is painted is not painted again; F: b170, 900 had Fish Sticks painted again after 975 to 2703 frames)
const STRIP_LASTS: u64 = 6000;
/// Frames the log says why a wall was left
const WALL_NOTE_FOR: u64 = 120;
/// With no path to a place this near, the feet go straight at it, the steering keeping them on land
const NO_PATH_NEAR: f32 = 6.0;
/// How often an Eel's trail is marked, frames, and how wide its ink is (G: its body's box is 1 wide, and
/// the ink a bit more)
const EEL_TRAIL_EVERY: u64 = 10;
const EEL_TRAIL_RADIUS: f32 = 2.0;
/// A missile this near the height of its landing place is about to land, and paints this far round it (G)
const MISSILE_DOWN: f32 = 2.0;
const MISSILE_INK: f32 = 3.5;
/// A refill from low goes on to this (G: a Maws' bomb and some)
pub const REFILL_TO: f32 = 0.5;
/// How far ahead the ground is painted on a walk
const PAINT_AHEAD: f32 = 5.0;
/// And on bare ground: time to swim what was painted. The player's thunder step, with a Splattershot: one
/// tap, ZR for 3 frames, and a swim as far as it goes, then again: 0.13 a frame against a walk's 0.096 (F:
/// a tap at -0.6 to -0.2, 3 to 5 taps over 13 to 15 units)
const THUNDER_REST: u64 = 6;
/// What a thunder step makes over bare ground (F)
pub const THUNDER_WALK: f32 = 0.13;
/// A shot this far off counts as running on so many units past where it lands
const THUNDER_RUN_FROM: f32 = 5.0;
const THUNDER_RUNS: u32 = 3;
/// A thunder step: these frames of shots, what the next frames swim, and the tank that still allows a tap, and how far ahead it
/// goes, level enough to run on over the most ground. 3.9 units in 30 frames against 2.9 on foot, by the speeds measured,
/// with shots that cost what the swim gives back
/// (F: a tap at -0.6 swum 5.8 of it, at -0.2 8.8)
pub const THUNDER_RUN_INK: f32 = 0.03;
const THUNDER_RUN_AHEAD: f32 = 6.5;
/// How far ahead the ground not being ours has a run tap for it
const THUNDER_TAP_AHEAD: f32 = 4.0;
/// How many units of the way ahead say whether it is one to swim, and how many of them being ours starts a swim from ground that
/// is not. A swim from a stop has made 1.5 units in 12 frames and 2.7 in 18, against a walk's 1.15 and 1.73, at top speed by
/// frame 10 (F: the player's 16, from a shot, 0.19 at frame 15): the shortest worth starting is about those 1.5 units
const SWIM_LOOK: usize = 5;
const SWIM_STARTS: usize = 3;
const SWIM_LEAST: f32 = 1.5;
/// Through a patch of the enemy's at speed a squid keeps going, with ours again this near: the player's ZL stays down over 8 to 13
/// frames of it at 0.13 to 0.19 (F)
const SWIM_CROSSES: usize = 3;
const SWIM_CROSS_SPEED: f32 = 0.1;
/// As a squid on bare ground for this long is a memory that was wrong: on foot until it reads something else (G)
const SWIM_BARE_MOST: u64 = 10;
/// In a fight the trigger stays down with the aim this near, on its way from one to the next: a shot or two wide against a pause
/// at each (F: bursts of a median 6 to 8 frames at a tolerance of a target's width, 48 to 50 for the player)
const HOLD_AIM: f32 = 30.0;
const THUNDER_PAINT: u64 = 3;
/// And with ZL held through it, on the swim: a tap, the one shot leaving 9 to 10 frames after the press whatever its length, and its blot under the feet some 16 frames
/// from the press, when the next can come (the thunder step: a tap of a frame or two just ahead of the feet and to a side, a swim of one blot's length, and again; the player's 7 to 9 frames of ZR with ZL
/// held were a way painted whole and then swum, not this)
const THUNDER_PAINT_SWIMMING: u64 = 2;
const THUNDER_SHOT_LANDS: u64 = 16;
/// A shot on the swim lands where the feet are by then: at about the aim's -0.6, already there 20 frames before the press and going to -0.75 under it, ink under the feet some 14
/// frames on, the speed back at 0.156 by frame 18 (F: the user's 24; the bot's 6.5 ahead at -0.1 left them on what was not ours, at 0.09). So how far along it lands, the least speed it is for, how near
/// the ink's end it goes, how long the aim gets to come to it and how near that is, degrees (a level aim's shot goes over the feet), and how far its patch is taken to run (F: their feet on it from frame 16 to 30, at 0.17)
const THUNDER_SWIM_REACH: f32 = 0.6;
const SHOT_FROM_SPEED: f32 = 0.08;
const THUNDER_SWIM_AHEAD: f32 = 3.0;
const THUNDER_AIM_WAITS: u64 = 20;
const THUNDER_AIM_ON: f32 = 6.0;
const THUNDER_SWIM_RUNS: f32 = 1.5;
/// Frames the feet are on its patch from then (F: the user's, frames 16 to 30 from the press; at their speed 2.4 units)
const THUNDER_PATCH_LASTS: u64 = 14;
/// The aim nearly at its lowest, before the press and after it, when the shot leaves: 0.6 ahead is the gun's -0.89, and to the side
/// by this much, a side and then the other, so that the blots lie beside the way the feet swim
const THUNDER_SWIM_UNDER: f32 = 0.6;
const THUNDER_SIDE: f32 = 0.25;
/// A swim jump over a gap of the path's: how far before its place the feet count as there, the speed it takes, how long B is down,
/// and when it is over whatever else (F: the player's at 0.14 and more: B 13 to 17 frames, 33 to 35 frames in the air)
const JUMP_TAKES_OFF: f32 = 0.8;
const JUMP_SPEED_LEAST: f32 = 0.07;
const JUMP_B: u64 = 16;
/// How much of the speed it takes has to be along its line: the stick steers it the rest in the air (F: the player's top 0.16 at 30 degrees off)
pub(crate) const JUMP_GOING_ON: f32 = 0.7;
/// A gap's far side this near is the same gap
pub(crate) const LEAP_SAME: f32 = 3.0;
const JUMP_AIR_MOST: u64 = 120;
const JUMP_SEEN: f32 = 3.5;
/// How straight along its line the feet come to it, off its line, units, and how long a way back for a run-up takes, frames
const JUMP_OFF_LINE: f32 = 1.0;
const JUMP_BACK: u64 = 14;
const JUMP_TRIES: u32 = 2;
const JUMP_BLOCK: u64 = 600;
const JUMP_PATH_LOOK: usize = 12;
/// Paths are made again this often, frames
const REPLAN_EVERY: u64 = 12;
/// Frames without getting further than [`STUCK_MOVED`] that count as stuck
const STUCK_AFTER: u64 = 30;
/// See [`STUCK_AFTER`]
const STUCK_MOVED: f32 = 0.4;
/// How far around the basket's middle its base stands, which the terrain does not have (F)
const BASKET_BASE: f32 = 1.5;
/// HP lost at once that counts as a hit
const HIT_IS: i32 = 80;
/// Hits within these frames that mean something is wrong, and frames spent getting out
const HITS_WITHIN: u64 = 90;
const HITS_TO_ESCAPE: usize = 3;
const ESCAPE_FRAMES: u64 = 90;
/// Frames a line takes to show as a shot in the air: aim is led by this on top of the flight
const LINE_TO_SHOT: f32 = 3.0;
/// Nearer the basket than this, flat, on foot, A banks the egg and costs no ink (F: 47 releases, banked
/// from 2.6 to 5.0; from 5.0 on it is a throw of 0.68 of a tank)
pub const DEPOSIT_NEAR: f32 = 4.8;
/// A press of A lasts this, and as long again before the next, frames
const A_PRESS: u64 = 8;
/// How long a throw holds the camera from wanting A at most: a press's turn, then the 8 to 13 frames until the egg
/// leaves (F: 8 in job 521, 10 to 13 in job 247)
const THROW_HOLDS: u64 = A_PRESS + 13;
/// A place this far over the stage's ground is on something the terrain does not have
pub const HIGH_OVER_GROUND: f32 = 3.0;

/// What a task names, for the log
pub type Name = &'static str;

/// The order of what the feet do, strict: a layer's wish is taken only if no higher layer has one
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// Out of what is about to hit, out of the water
    Survive,
    /// A sequence once started that a release would waste: a bomb in hand
    Hands,
    /// A bite about to land; a tank too low to fight with
    Guard,
    /// An egg on the back goes home
    Deliver,
    /// A boss's short kill window
    Window,
    /// Making a kill window or an egg's way home: rings, lures, stands, eggs on the ground
    Work,
    /// Lesser Salmonids that come
    Fight,
    /// Ink and health when nothing else is on
    Prepare,
    /// Paint and keep moving
    Idle,
}

/// Who gets the gun, strict in this order, but for [`Brain::arbitrate`]'s one rule: a window's target
/// keeps it from a bite that comes later than the kill
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GunClass {
    /// A teammate's lifebuoy
    Rescue,
    /// About to bite
    Throat,
    /// A boss in a kill window
    Window,
    /// What comes, in reach
    Threat,
    /// What a task fires at: a ring, a pillar's side, the way ahead, a boss out of its window
    Task,
    /// Ink on the ground for later
    Paint,
}

/// A place searched for by the winner, nothing being known of its way before
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Search {
    /// The nearest place out of the water
    Land,
    /// The nearest place clear of hard zones
    Clear,
    /// The nearest of our ink
    Ours,
}

/// How the feet should go
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Feet {
    /// No wish
    #[default]
    None,
    /// Stay here
    Stay,
    /// A world direction on the ground, unit length
    Dir([f32; 2]),
    /// A direction straight as it is, up a wall or on something the terrain does not have, which no
    /// check of the ground should turn it from
    Climb([f32; 2]),
    /// To within a distance of a place
    To([f32; 3], f32),
    /// To a place found by searching
    Find(Search),
    /// Up a wall, by the chain that goes up any wall
    Wall(walls::Up),
}

/// A wish to fire
#[derive(Clone, Copy, Debug)]
pub struct Shot {
    /// How much it matters
    pub class: GunClass,
    /// Where a shot should arrive, as of now
    pub point: [f32; 3],
    /// How that place moves, units a frame
    pub vel: [f32; 3],
    /// How wide the target is
    pub radius: f32,
    /// The Salmonid whose HP says whether this works; none for paint
    pub foe: Option<(u16, u16)>,
    /// Frames of fire that would end it, for what may wait
    pub kill_frames: f32,
    /// The ground or a wall: the aim may wander, no check of the line, nothing to fall
    pub free: bool,
    /// What stands round it and stops a shot coming in low
    pub rim: Option<Rim>,
    /// Frames of fire more than a shot's flight before nothing lost says it can't be hit from here
    pub patience: u32,
    /// The aim goes there, and no shot yet
    pub hold_fire: bool,
    /// Frames from now when shots begin to tell and when they stop, for what has a window known to the frame
    pub window: Option<(f32, f32)>,
    /// What only takes shots from behind: its middle and the way its back faces
    pub back: Option<([f32; 3], [f32; 2])>,
    /// Of the boss's kill, what these shots are worth: all of it, or for a shot that only opens a window, the share of that window that gets used
    pub worth_share: f32,
}

/// What stands round a target and stops a shot coming in low, as a landed Lid's rim its head
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rim {
    /// Its middle
    pub centre: [f32; 3],
    /// How far it reaches
    pub radius: f32,
    /// How high its top is
    pub top: f32,
}

impl Rim {
    /// Whether a shot at a place is stopped
    pub fn stops(&self, q: [f32; 3]) -> bool {
        flat(q, self.centre) < self.radius && q[1] < self.top
    }

    /// Whether a straight line to a place inside it clears it
    pub fn clears(&self, from: [f32; 3], to: [f32; 3]) -> bool {
        (1..=RIM_LOOKS).all(|k| {
            let t = k as f32 / RIM_LOOKS as f32;
            !self.stops([
                from[0] + (to[0] - from[0]) * t,
                from[1] + (to[1] - from[1]) * t,
                from[2] + (to[2] - from[2]) * t,
            ])
        })
    }
}

impl Shot {
    /// A shot at a Salmonid's point
    pub fn at(class: GunClass, s: &Foe, point: [f32; 3], radius: f32) -> Self {
        Self {
            class,
            point,
            vel: s.vel,
            radius,
            foe: Some(s.key()),
            kill_frames: s.hp_all() as f32 / gun::shot_damage() * gun::shot_frames(),
            free: false,
            rim: None,
            patience: 0,
            hold_fire: false,
            window: None,
            back: None,
            worth_share: 1.0,
        }
    }

    /// Paint on a place
    pub fn paint(class: GunClass, point: [f32; 3]) -> Self {
        Self {
            class,
            point,
            vel: [0.0; 3],
            radius: 2.0,
            foe: None,
            kill_frames: 0.0,
            free: true,
            rim: None,
            patience: 0,
            hold_fire: false,
            window: None,
            back: None,
            worth_share: 1.0,
        }
    }
}

/// What the hands do
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Hands {
    /// Nothing
    #[default]
    None,
    /// Hold R: a bomb, leaving on the release
    HoldR,
    /// Press A in turns: bank the egg
    A,
}

/// A state change that only a winner makes
#[derive(Clone, Debug, Default)]
pub enum Commit {
    /// None
    #[default]
    None,
    /// R goes down for a bomb
    StartBomb(Bomb),
    /// A bomb's aim has done its time: R up
    ReleaseBomb(u64),
    /// A ring begins
    NewRing(RingWork),
    /// The aim goes on along the ring's rows, and is on a place of it, from a frame; and the stand moves where the rest of it is in reach
    RingOn(f32, Option<([f32; 3], u64)>, Option<[f32; 3]>),
    /// A step of the opening's walk
    OpeningOn,
    /// The way the guard went
    GuardDir([f32; 2]),
    /// A plain move of the look ahead's: where it goes
    Going(Going),
    /// A step of painting: along a strip's way, when it is at one, and with a shot or not
    Painting(Option<[f32; 2]>, bool),
    /// A refill under way: it goes on to enough to work with
    Refilling,
}

/// Where a plain move of the look ahead's goes, which tells going on with it from changing to another of its name: the same name along
/// another way is as much a change of mind as another name (F: job 686 and 688, the way asked for in the world turned over 90 degrees 95 to 103 times a
/// minute, half of them back again within 24 frames, and most inside one name; the player's 17 to 22, and 2)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Going {
    /// None of them
    #[default]
    Nowhere,
    /// Along a way
    Along([f32; 2]),
    /// To a place
    To([f32; 3]),
}

impl Going {
    /// Whether two are the one move: the places are made anew now and then, and move a little
    pub fn same(&self, other: &Going) -> bool {
        match (self, other) {
            (Going::Along(a), Going::Along(b)) => a[0] * b[0] + a[1] * b[1] > GOING_SAME_WAY,
            (Going::To(a), Going::To(b)) => flat(*a, *b) < GOING_SAME_PLACE,
            _ => false,
        }
    }
}

/// How near two ways and two places have to be to be the one move: a way of the 8, a place of the patches, made anew
pub(crate) const GOING_SAME_WAY: f32 = 0.98;
const GOING_SAME_PLACE: f32 = 2.0;

/// What a tactic asks at this present
#[derive(Clone, Debug)]
pub struct Proposal {
    /// Its layer
    pub layer: Layer,
    /// Within its layer, more wins
    pub value: f32,
    /// What it is, for the log and for keeping it running
    pub name: Name,
    /// A jump over a gap that is the way there, where it goes from and comes down: the map's way may go round it
    pub over: Option<([f32; 3], [f32; 3])>,
    /// Frames to where the feet go by the map's way, walls and gaps included, for a place the look ahead's straight line does not take them to
    pub by_map: Option<f32>,
    /// Why, in a few words
    pub why: String,
    /// The feet
    pub feet: Feet,
    /// As a squid while moving: not while firing
    pub swim: bool,
    /// A wish to fire
    pub shot: Option<Shot>,
    /// The feet still or backing with the trigger held on what comes: a fight, where everything else that goes is a swim
    pub fires: bool,
    /// What it brings that the look ahead has no way of seeing, in eggs
    pub worth: f32,
    /// Where to look when not firing
    pub look: Option<[f32; 3]>,
    /// The pitch wanted, where a point does not say it: a throw
    pub pitch: Option<f32>,
    /// The hands
    pub hands: Hands,
    /// The feet need all their speed: no shot that can wait
    pub hurry: bool,
    /// A move of the look ahead's with a ring let go: its paint does not have the gun
    pub ring_off: bool,
    /// A throw being aimed, this many frames from leaving: it holds the camera as a window holds the gun,
    /// while what comes can wait for it
    pub aiming: Option<f32>,
    /// All it asks of the feet is that they keep going: what has somewhere to go takes them instead
    pub keep_going: bool,
    /// A jump now, on the way the feet are going
    pub jump: bool,
    /// What it changes, if it wins
    pub commit: Commit,
}

impl Proposal {
    /// A proposal in a layer
    pub fn new(layer: Layer, value: f32, name: Name, why: impl Into<String>) -> Self {
        Self {
            layer,
            value,
            name,
            why: why.into(),
            feet: Feet::None,
            over: None,
            by_map: None,
            swim: false,
            shot: None,
            fires: false,
            worth: 0.0,
            look: None,
            pitch: None,
            hands: Hands::None,
            hurry: false,
            ring_off: false,
            aiming: None,
            keep_going: false,
            jump: false,
            commit: Commit::None,
        }
    }
}

/// A bomb in hand: R is down until it is released
#[derive(Clone, Copy, Debug)]
pub struct Bomb {
    /// Where the aim stays
    pub aim: [f32; 3],
    /// The aim's pitch
    pub pitch: f32,
    /// When it may leave
    pub release_f: u64,
    /// When it leaves whatever the aim
    pub latest_f: u64,
}

/// A ring being painted, for the look ahead: its share now, its middle, frames to its dive, how far the shots come down from the feet,
/// and the Flipper's kill in eggs, which a share past the game's mark by the dive brings
#[derive(Clone, Copy, Debug)]
pub(crate) struct RingKill {
    pub share: f32,
    pub centre: [f32; 3],
    pub dive_in: f32,
    pub reach: f32,
    pub worth: f32,
}

/// A Flipper-Flopper's ring being painted
#[derive(Clone, Debug, Default)]
pub struct RingWork {
    /// Which ring
    pub id: (u16, u16, i32),
    /// The rows of points the aim goes along
    pub points: Vec<[f32; 3]>,
    /// How far along the rows the aim has come
    pub walked: f32,
    /// Where it is shot from, just outside
    pub stand: [f32; 3],
    /// Reached in time, by height and on foot
    pub reachable: bool,
    /// The place of it the aim is on, and from when
    pub aim: Option<([f32; 3], u64)>,
    /// The places it was shot at before, and when the aim left each
    pub shot_at: Vec<([f32; 3], u64)>,
}

impl RingWork {
    /// The point of the rows the aim has come to; back and over again at the end
    pub fn point(&self) -> [f32; 3] {
        self.point_of(&self.points)
    }

    /// The point the aim has come to along rows of points
    pub fn point_of(&self, points: &[[f32; 3]]) -> [f32; 3] {
        let total: f32 = points.windows(2).map(|w| dist(w[0], w[1])).sum();
        let mut left = self.walked % total.max(0.1);
        for w in points.windows(2) {
            let d = dist(w[0], w[1]);
            if left <= d {
                let t = left / d.max(0.01);
                return core::array::from_fn(|i| w[0][i] + (w[1][i] - w[0][i]) * t);
            }
            left -= d;
        }
        points.first().copied().unwrap_or(self.stand)
    }
}

/// The feet are in the enemy's ink: the aim down, a tap, and back. Fits inside anything but a throw
#[derive(Clone, Copy, Debug)]
struct Flick {
    /// The frame the aim started down
    began_f: u64,
    /// The pitch a frame ago
    last_pitch: f32,
    /// Fire until this frame, once the aim is down
    tap_until: Option<u64>,
}

/// A sub-weapon cancel under way
#[derive(Clone, Copy, Debug)]
struct RCancel {
    /// The frame R went down and ZL let go
    began_f: u64,
    /// The frame R let go, the game having taken ZL
    let_go_f: Option<u64>,
}

/// Where to go with an Eel about: the place the plan found best
#[derive(Clone, Copy, Debug)]
pub struct EelPlan {
    /// The place
    pub goal: [f32; 3],
    /// When it was made
    pub made_f: u64,
    /// Frames the head is behind on getting there, as planned
    pub lead: f32,
    /// Its tail comes in reach of it, the head still away: a stand to shoot from
    pub stand: bool,
    /// The way there goes back past its head and along its body: on with it however near its head looks
    pub passing: bool,
    /// Frames to it by the map's way, when it was made
    pub frames: f32,
}

/// One present's decision, what the log keeps and the line that goes out
#[derive(Clone, Debug)]
pub struct Decision {
    /// On a swim jump
    pub swim_jump: bool,
    /// A shot on the swim has its trigger down
    pub thunder: bool,
    /// A gap being gone to, in words
    pub leap: Option<String>,
    /// What won the feet
    pub feet: Name,
    /// Why
    pub why: String,
    /// What won the gun, whether it fired or not
    pub gun: Name,
    /// Its class
    pub class: Option<GunClass>,
    /// Firing now
    pub fired: bool,
    /// Its target's kind and how far along the line, when a Salmonid
    pub target: Option<(u8, f32)>,
    /// Bearing error, degrees, and pitch error as degrees of elevation
    pub err: (f32, f32),
    /// As a squid
    pub swim: bool,
    /// The aim is a lob's, the straight line being stopped
    pub lob: bool,
    /// A tap at the feet: 1 the aim going down, 2 ZR down
    pub flick: u8,
    /// What a wall move on the way is at
    pub wall: Option<walls::Stage>,
    /// What is sent
    pub action: Action,
    /// Zones in force
    pub zones: usize,
    /// Points left on the path
    pub path_left: usize,
    /// Nothing moved and nothing fired: what the bench counts
    pub idle: bool,
    /// What the forward check turned down for the feet, and why
    pub rejected: Vec<String>,
    /// What it took the feet's move to come to
    pub plan: String,
    /// The sums the feet's move was chosen by
    pub sums: String,
    /// With an Eel about: the points its driver is won from and the best margin, frames
    pub eel_race: Option<(u32, f32)>,
    /// The plan of the next half minute, in a few words
    pub schedule: String,
    /// What the look ahead made of the move taken
    pub risk: crate::rollout::Risk,
    /// What the job is likely to come to
    pub odds: crate::odds::Odds,
}

/// The bot's mind between presents. Everything [`crate::tactics`] reads and only [`Brain::note`],
/// [`Brain::commit`] and the drive write.
pub struct Brain {
    /// The stage's ground
    pub nav: Option<Nav>,
    /// A ring's Help! signal: the button is down until this frame, and pressed again from this one
    pub(crate) help_until: u64,
    pub(crate) help_next: u64,
    /// A test's way to ask for a climb: no stand off a Fish Stick is looked for
    #[cfg(test)]
    pub(crate) fish_stands_off: bool,
    /// A tapped weapon's ZR: down until this frame, and tapped again from this one
    tap_until: u64,
    tap_next: u64,
    /// A charge going up, from this frame
    charge_from: Option<u64>,
    /// A charge let go: its shots go on until this frame
    burst_until: u64,
    /// Where our ink is
    pub paint: PaintMap,
    /// A paint shot being judged: the frame it is judged at, the counter when it was fired
    paint_watch: Option<(u64, u32)>,
    /// Paint shots in a row that added nothing
    paint_dry: u32,
    /// Until when paint shots wait
    paint_rest_until: u64,
    /// The wave it knows of
    wave_now: i16,
    /// The plan of the next half minute
    pub(crate) schedule: crate::schedule::Schedule,
    /// What the look ahead made of the move taken
    pub risk: crate::rollout::Risk,
    /// What the forward check has cost: nanoseconds in all, the most in a frame, frames
    pub check_ns: (u64, u64, u64),
    /// How many frames it took so long, by `CHECK_STEP` (the last for all past that), for its 99th percentile
    pub check_hist: [u32; CHECK_STEPS],
    /// What won the feet last, and since when
    pub task: Name,
    pub(crate) task_since: u64,
    /// Where the plain move taken last goes, and since when
    pub(crate) going: Going,
    pub(crate) going_since: u64,
    /// A strip of paint under way: its way and the last step of it
    pub(crate) strip: Option<([f32; 2], u64)>,
    /// Until when a burst of paint goes on
    pub(crate) paint_burst_until: u64,
    /// The HP and the feet of the row before and its frame, the way the feet went since, and until when a bite's knock goes on
    feet_was: Option<(i32, [f32; 3], u64)>,
    pub(crate) moved: [f32; 2],
    /// The shot fired last at something, and where that was then
    last_shot: Option<(Shot, [f32; 3])>,
    /// What is being finished, and since when
    finishing: Option<((u16, u16), u64)>,
    /// The way the stick asked for last
    pub(crate) asked: Option<[f32; 2]>,
    /// The frames a sweep's start asked the map of a wall: it had no word, it had one
    pub wall_map: [u32; 3],
    pub(crate) knocked_until: u64,
    /// The direction [`crate::tactics`]'s guard last chose
    pub guard_dir: [f32; 2],
    pub(crate) path: Vec<[f32; 3]>,
    pub(crate) path_goal: Option<Feet>,
    path_f: u64,
    moved_from: ([f32; 3], u64),
    stuck_count: u32,
    jump_until: u64,
    /// A Flipper-Flopper's ring
    pub ring: RingWork,
    /// A place near the basket to hold when nothing is on
    pub home: [f32; 3],
    /// How far the idle walk has come
    pub sweep: u32,
    camera: control::CameraLaw,
    /// What firing has done, by target
    pub fire_logs: HashMap<(u16, u16), FireLog>,
    /// The first frame played
    pub first_f: Option<u64>,
    /// Each Flyfish's behaviour state and the frame that began
    pub flyfish_states: HashMap<(u16, u16), (u8, u64)>,
    last_hp: i32,
    hits: Vec<u64>,
    /// Getting out of something that keeps hitting until this frame
    pub escape_until: u64,
    /// Where Fish Sticks came down
    pub pillars: Vec<[f32; 3]>,
    /// Places there are to be, as the map has them, for the look ahead to weigh, and when they were looked for
    pub(crate) places: Vec<crate::stands::Place>,
    pub(crate) places_f: u64,
    /// Every place near the feet on a lattice, by the same flood, for the look ahead to rank cheaply and weigh the best of
    pub(crate) points: Vec<crate::stands::Place>,
    /// Each move's sum as read over the last frames, and the frame of its last reading
    pub(crate) sums: std::cell::RefCell<HashMap<crate::rollout::SumKey, (f32, u64)>>,
    /// The frame the gun last fired on
    pub(crate) firing_at: Option<u64>,
    /// With the feet on a Fish Stick's top, the lessers under them and the frame each came to stand there: they come up by a clock
    pub(crate) under_since: Vec<((u16, u16), u64)>,
    /// A roll's arc lasts until this frame, its B until this one, and there is none before this one
    pub(crate) roll_until: u64,
    roll_b_until: u64,
    roll_next: u64,
    /// Rolls so far, for the log
    pub rolls: u32,
    /// Walls whose ink is on them, for going up them again without painting
    pub strips: Vec<WallMove>,
    /// Walls that would not go, by their top, until a frame
    pub walls_left: Vec<([f32; 3], u64)>,
    /// What the last wall given up said, and when
    wall_note: Option<(u64, String)>,
    /// When the last bomb went
    pub bomb_f: u64,
    /// Where it was aimed
    pub(crate) bomb_aim: [f32; 3],
    /// A bomb in hand
    pub bomb: Option<Bomb>,
    /// A bomb just released, until the frame its aim no longer counts
    pub bomb_going: Option<(Bomb, u64)>,
    /// The tank ran low, and a refill is on until it has enough to work with
    pub refilling: bool,
    pub(crate) way_paint_until: u64,
    /// A shot on the swim has its trigger down, or has had
    pub(crate) way_pressed: bool,
    pub(crate) way_rest_until: u64,
    pub(crate) way_reach: f32,
    /// To which side of the way a shot on the swim goes, units
    way_side: f32,
    /// Where each tactic stands while it works, so that it does not dither
    pub stands: HashMap<Name, [f32; 3]>,
    /// When [`Self::stands`] was last looked at
    pub(crate) stands_made: u64,
    /// Where an Eel is being led, as last planned, and when
    pub eel_plan: Option<EelPlan>,
    /// The best stand for an Eel's tail there is, whatever the plan above goes for: a candidate of its own for the sum
    pub eel_stand: Option<EelPlan>,
    /// The last flood's points an Eel's driver is won from, and the best margin of its kill over its head, frames
    pub eel_race: Option<(u32, f32)>,
    /// An Eel's head's frames to each cell of the grid by its own ground, when that was made: what the look ahead's head goes by
    pub eel_ground: Option<(alloc::sync::Arc<Vec<f32>>, u64)>,
    /// Where a column's side is to be painted from, as last planned
    pub column_plan: Option<ColumnPlan>,
    /// Tasks whose place has no way to it, until a frame
    no_way: Vec<(Name, u64)>,
    /// Where a downed Scrapper's driver is to be shot from
    pub rear_plan: Option<RearPlan>,
    /// Where a Steelhead's bomb is to be shot from
    pub steel_stand: Option<SteelPlan>,
    /// Where a Fish Stick's fish are shot from, off it
    pub fish_stand: Option<crate::stands::FishStand>,
    /// Where to stand at a stopped Scrapper, when behind it from here is no ground
    pub front_stand: Option<[f32; 3]>,
    /// Places for that which did not go, until a frame
    pub stands_failed: Vec<([f32; 3], u64)>,
    /// A look at the feet and a tap under way
    flick: Option<Flick>,
    /// No new one before this frame
    flick_next: u64,
    /// After a tap at the feet, swim what it freed until this frame
    freed_until: u64,
    /// A wall being gone up
    pub wall: Option<WallMove>,
    /// A Flipper-Flopper's ring seen landing, for the ink it leaves
    ring_landed: Option<(u16, u16)>,
    last_ink: f32,
    /// The way the feet have wished of late, its length how steadily
    pub(crate) way_of_late: [f32; 2],
    /// What the gun was on at the last present
    gun_foe: Option<(u16, u16)>,
    /// Whether the feet were on the enemy's ink at the last present, no hop before this frame, and hops so far
    was_on_enemy: bool,
    /// Between the stop of a sweep's burst and its next: the tank filling (see [`crate::tactics`]'s `paint_ground`)
    pub(crate) paint_filling: bool,
    /// A swim jump in the air, where to
    pub(crate) swim_jump: Option<SwimJump>,
    /// Since when no place for a column's paint has been found, and when it was last looked for
    pub(crate) no_plan_since: Option<u64>,
    pub(crate) no_plan_tried: u64,
    /// No jump at a ring before this frame
    pub(crate) ring_hop_next: u64,
    /// For how many frames from now a ring's paint has the gun, whatever the feet do: the look ahead's moves go firing
    pub(crate) ring_held_for: f32,
    /// A ring being painted, as the look ahead counts its kill: see [`RingKill`]
    pub(crate) ring_kill: Option<RingKill>,
    /// The gaps of water near the feet, and what going round takes what chases them
    pub(crate) gaps: Vec<crate::stands::Gap>,
    /// What walks after the feet from off their level, by record, and the frames its ground way to them takes over a straight line
    pub(crate) walk_rounds: Vec<(u16, f32)>,
    /// The gap a leap goes over: where it goes from and comes down
    pub(crate) leap_over: Option<([f32; 3], [f32; 3])>,
    /// Since when the feet have been on bare ground, 0 when they are not
    bare_from: u64,
    /// Going back along a jump's line for its run-up, until when, and how many times for this one
    jump_back_until: u64,
    jump_tries: u32,
    /// Swim jumps so far, for the log
    pub swim_jumps: u32,
    /// When the feet came onto the enemy's ink
    enemy_since: u64,
    /// Jumps at a ring so far, for the log
    pub hops: u32,
    /// Single shots being watched for what they paint: when, from where, where they land, and the cells ours round there then
    blob_watch: Vec<(u64, [f32; 3], [f32; 3], Vec<[f32; 2]>)>,
    /// What single shots painted, for the log: the landing's distance, the cells it made ours, how far the furthest is, frames to the reading
    pub shot_blobs: Vec<(f32, u32, f32, u64)>,
    /// Places on a wall, for the log: frames one was among the points weighed, frames one won the feet, frames the feet were held at one
    pub wall_points: core::cell::Cell<[u64; 3]>,
    /// The way a roll under way was begun
    roll_dir: [f32; 2],
    /// A sub-weapon cancel under way, and none before this frame
    r_cancel: Option<RCancel>,
    r_cancel_next: u64,
    /// The last frame ZR was down
    zr_f: u64,
    /// Whether the feet were a squid's at the last present, or still sliding from it
    pub(crate) was_swimming: bool,
    /// A throw under way: till when it holds the camera, what on and at what pitch
    pub(crate) throw_under_way: Option<(u64, [f32; 3], Option<f32>)>,
    /// When bosses are due
    pub spawns: crate::schedule::Spawns,
    /// How many presents the aim has held still, and where it was at the last
    pub(crate) aim_still: u32,
    last_aim: f32,
    last_forward: [f32; 2],
    /// Steps onto a new cell by what the ink map said of it (ours, neither, the enemy's) and what the feet read
    /// there, in that order
    pub map_vs_feet: [[u32; 3]; 3],
    /// When the first boss showed: the largest patch of our ink round the basket in cells, the game's paint by then, and the frames since
    /// the first
    pub patch_at_boss: Option<(u32, u32, u64)>,
    /// The same for this memory alone, whatever the planners go by
    pub memory_vs_feet: [[u32; 3]; 3],
    /// The same for the game's map alone, by its age (under 0.5 s, 1 s, 2 s, more) and with its unknown as a fourth word
    pub ink_vs_feet: [[[u32; 3]; 4]; 4],
    /// The cell the feet were on
    last_cell: (i32, i32),
    /// Presents the gun's aim was a lob's, for the log
    pub lob_frames: u32,
    /// Ink spent over the job, in tanks: what the feet can't refill reads as use
    pub ink_spent: f32,
}

impl Brain {
    /// A mind with this stage's ground, if known
    pub fn new(nav: Option<Nav>) -> Self {
        Self {
            nav,
            help_until: 0,
            help_next: 0,
            #[cfg(test)]
            fish_stands_off: false,
            tap_until: 0,
            tap_next: 0,
            charge_from: None,
            burst_until: 0,
            paint: PaintMap::default(),
            paint_watch: None,
            paint_dry: 0,
            paint_rest_until: 0,
            wave_now: 0,
            schedule: crate::schedule::Schedule::default(),
            risk: crate::rollout::Risk::default(),
            check_ns: (0, 0, 0),
            check_hist: [0; CHECK_STEPS],
            task: "start",
            task_since: 0,
            going: Going::Nowhere,
            going_since: 0,
            strip: None,
            paint_burst_until: 0,
            feet_was: None,
            moved: [0.0, 0.0],
            last_shot: None,
            finishing: None,
            asked: None,
            wall_map: [0; 3],
            knocked_until: 0,
            guard_dir: [0.0, 0.0],
            path: Vec::new(),
            path_goal: None,
            path_f: 0,
            moved_from: ([0.0; 3], 0),
            stuck_count: 0,
            jump_until: 0,
            ring: RingWork::default(),
            home: [f32::NAN; 3],
            sweep: 0,
            camera: control::CameraLaw::default(),
            fire_logs: HashMap::new(),
            first_f: None,
            flyfish_states: HashMap::new(),
            last_hp: 1000,
            hits: Vec::new(),
            escape_until: 0,
            pillars: Vec::new(),
            places: Vec::new(),
            places_f: 0,
            points: Vec::new(),
            sums: Default::default(),
            firing_at: None,
            under_since: Vec::new(),
            roll_until: 0,
            roll_b_until: 0,
            roll_next: 0,
            rolls: 0,
            strips: Vec::new(),
            walls_left: Vec::new(),
            wall_note: None,
            bomb_f: 0,
            bomb_aim: [f32::NAN; 3],
            bomb: None,
            bomb_going: None,
            refilling: false,
            way_paint_until: 0,
            way_pressed: false,
            way_rest_until: 0,
            way_reach: PAINT_AHEAD,
            way_side: THUNDER_SIDE,
            stands: HashMap::new(),
            stands_made: 0,
            eel_plan: None,
            eel_stand: None,
            eel_race: None,
            eel_ground: None,
            column_plan: None,
            no_way: Vec::new(),
            rear_plan: None,
            front_stand: None,
            steel_stand: None,
            fish_stand: None,
            stands_failed: Vec::new(),
            flick: None,
            flick_next: 0,
            freed_until: 0,
            wall: None,
            ring_landed: None,
            last_ink: f32::NAN,
            way_of_late: [0.0, 0.0],
            gun_foe: None,
            was_on_enemy: false,
            paint_filling: false,
            swim_jump: None,
            no_plan_since: None,
            no_plan_tried: 0,
            ring_hop_next: 0,
            ring_held_for: 0.0,
            ring_kill: None,
            gaps: Vec::new(),
            walk_rounds: Vec::new(),
            leap_over: None,
            bare_from: 0,
            jump_back_until: 0,
            jump_tries: 0,
            swim_jumps: 0,
            enemy_since: 0,
            hops: 0,
            blob_watch: Vec::new(),
            shot_blobs: Vec::new(),
            wall_points: Default::default(),
            roll_dir: [0.0, 0.0],
            map_vs_feet: [[0; 3]; 3],
            patch_at_boss: None,
            memory_vs_feet: [[0; 3]; 3],
            ink_vs_feet: [[[0; 3]; 4]; 4],
            last_cell: (i32::MAX, i32::MAX),
            lob_frames: 0,
            r_cancel: None,
            r_cancel_next: 0,
            zr_f: 0,
            was_swimming: false,
            throw_under_way: None,
            spawns: Default::default(),
            aim_still: 0,
            last_aim: 0.0,
            last_forward: [1.0, 0.0],
            ink_spent: 0.0,
        }
    }

    /// Decide this present
    pub fn decide(&mut self, w: &World) -> Decision {
        self.watch_blobs(w);
        gun::hold_weapon(w.me.main);
        self.note(w);
        if self.patch_at_boss.is_none()
            && let Some(b) = w.basket
            && w.foes
                .iter()
                .any(|s| s.alive() && !crate::world::is_lesser(s.raw.kind))
        {
            let cells = self.largest_patch(w, b, PATCH_COUNTED);
            self.patch_at_boss = Some((
                cells,
                w.me.paint,
                w.f.saturating_sub(self.first_f.unwrap_or(w.f)),
            ));
        }
        let p = w.pos();
        if let Some((hp, q, f)) = self.feet_was {
            let frames = w.f.saturating_sub(f).max(1) as f32;
            self.moved = [(p[0] - q[0]) / frames, (p[2] - q[2]) / frames];
            // Faster than anything carries the feet: another place altogether
            if self.moved[0].hypot(self.moved[1]) > CARRIED_MOST {
                self.moved = [0.0, 0.0];
            }
            if hp - w.me.hp >= KNOCK_HP {
                self.knocked_until = w.f + KNOCK_LASTS;
            }
        }
        self.feet_was = Some((w.me.hp, p, w.f));
        let fc = Forecast::new(w);
        self.plan_eel(w, &fc);
        self.plan_column(w, &fc);
        self.plan_fish_stand(w, &fc);
        self.plan_rear(w, &fc);
        self.plan_steel(w, &fc);
        self.plan_stands(w, &fc);
        self.plan_places(w, &fc);
        self.plan_schedule(w);
        self.paint_filling = self.paint_filling_now(w);
        let proposals = self.proposals(w, &fc);
        let choice = self.arbitrate(w, &fc, proposals);
        self.drive(w, &fc, choice)
    }

    /// A new wave: the tide may have moved the water and the basket, what was there is gone, and with it what was planned
    /// about it; the ink too, in what is remembered of it (the feet will say)
    fn new_wave(&mut self, w: &World) {
        if let Some(nav) = self.nav.as_mut() {
            nav.set_water(crate::job::water_line(w.tide));
        }
        self.paint = PaintMap::default();
        self.home = [f32::NAN; 3];
        self.first_f = None;
        self.sweep = 0;
        self.path.clear();
        self.path_goal = None;
        self.wall = None;
        self.strips.clear();
        self.walls_left.clear();
        self.stands.clear();
        self.eel_plan = None;
        self.column_plan = None;
        self.rear_plan = None;
        self.no_way.clear();
        self.ring = RingWork::default();
        self.fire_logs.clear();
        self.refilling = false;
        self.schedule = crate::schedule::Schedule::default();
        self.pillars.clear();
        self.under_since.clear();
        self.places.clear();
    }

    /// What this present says of the world around: paint, ink used, hits, a home to hold, each
    /// target's HP
    fn note(&mut self, w: &World) {
        if w.wave != self.wave_now {
            self.wave_now = w.wave;
            self.new_wave(w);
        }
        let p = w.pos();
        // How the map's word for a place compares with what the feet read on stepping onto it: what a route by ink
        // stands on
        let cell = (p[0].floor() as i32, p[2].floor() as i32);
        let feet_read = match w.me.under_feet {
            0 => Some(0),
            1 | 3 | 4 => Some(1),
            2 => Some(2),
            _ => None,
        };
        if cell != self.last_cell
            && let Some(read) = feet_read
        {
            let said = match self.paint.owner(p[0], p[2], w.f).0 {
                Owner::Ours => 0,
                Owner::Neither => 1,
                Owner::Enemy => 2,
            };
            self.map_vs_feet[said][read] += 1;
            let memory = match self.paint.remembered(p[0], p[2], w.f).0 {
                Owner::Ours => 0,
                Owner::Neither => 1,
                Owner::Enemy => 2,
            };
            self.memory_vs_feet[memory][read] += 1;
            if let Some((word, age)) = self.paint.ink_word(p[0], p[2]) {
                let word = match word {
                    ink_map::Owner::Ours => 0,
                    ink_map::Owner::Bare => 1,
                    ink_map::Owner::Enemy => 2,
                    ink_map::Owner::Unknown => 3,
                };
                let bucket = match age {
                    0..30 => 0,
                    30..60 => 1,
                    60..120 => 2,
                    _ => 3,
                };
                self.ink_vs_feet[bucket][word][read] += 1;
            }
        }
        self.last_cell = cell;
        self.paint.feet(p[0], p[2], w.me.under_feet, w.f);
        // How long the aim has held still
        let forward = w.view.map_or([1.0, 0.0], |v| v.forward_flat());
        let per = w.df.max(1) as f32;
        let turned = (forward[0] * self.last_forward[1] - forward[1] * self.last_forward[0]).abs();
        self.aim_still = if (w.me.aim_pitch - self.last_aim).abs() <= AIM_STILL_PITCH * per
            && turned <= AIM_STILL_TURN * per
        {
            self.aim_still.saturating_add(1)
        } else {
            0
        };
        self.last_aim = w.me.aim_pitch;
        self.last_forward = forward;
        if self.last_ink.is_finite() && w.me.ink < self.last_ink {
            self.ink_spent += self.last_ink - w.me.ink;
        }
        self.last_ink = w.me.ink;
        if w.me.ink >= REFILL_TO {
            self.refilling = false;
        }
        // Hit again and again over a second, doing the same thing: whatever it is, get out of it.
        // Enemy ink's slow drain is not a hit
        if w.me.hp >= 0 && self.last_hp - w.me.hp >= HIT_IS {
            self.hits.push(w.f);
        }
        self.last_hp = w.me.hp;
        self.hits.retain(|f| w.f < f + HITS_WITHIN);
        if self.hits.len() >= HITS_TO_ESCAPE {
            self.hits.clear();
            self.escape_until = w.f + ESCAPE_FRAMES;
        }
        // An Eel's body leaves the enemy's ink where it goes (F: job 109, its first lap bare ground, its second
        // the enemy's, and the feet at a crawl), and so does a missile where it lands (F: job 118, half of the
        // last seconds on it), which the next one then finds the feet slow on
        if w.f.is_multiple_of(EEL_TRAIL_EVERY) {
            for a in &w.attacks {
                if a.kind == gameplay_data::state::ATTACK_EEL_POINT && finite(a.position) {
                    self.paint
                        .enemy_round(a.position[0], a.position[2], EEL_TRAIL_RADIUS);
                } else if a.kind == gameplay_data::state::ATTACK_MISSILE
                    && finite(a.b)
                    && (a.position[1] - a.b[1]).abs() < MISSILE_DOWN
                {
                    self.paint.enemy_round(a.b[0], a.b[2], MISSILE_INK);
                }
            }
        }
        let on_top = self.column_under(w).is_some();
        let feet = w.pos();
        let under = |s: &crate::world::Foe| {
            on_top
                && s.alive()
                && crate::world::is_lesser(s.raw.kind)
                && crate::rollout::stands_under(s.pos, feet)
        };
        self.under_since
            .retain(|(key, _)| w.foes.iter().any(|s| s.key() == *key && under(s)));
        for s in w.foes.iter().filter(|s| under(s)) {
            if !self.under_since.iter().any(|u| u.0 == s.key()) {
                self.under_since.push((s.key(), w.f));
            }
        }
        for s in &w.foes {
            if s.alive() {
                self.fire_logs
                    .entry(s.key())
                    .or_default()
                    .see(s.hp_all(), w.f);
            }
            if s.raw.kind == KIND_PILLAR
                && matches!(s.raw.behaviour_state, 8 | 9)
                && !self.pillars.iter().any(|a| flat(*a, s.pos) < 1.0)
            {
                self.pillars.push(s.pos);
            }
            // A Fish Stick standing rains the enemy's ink round it: what is ours there does not last
            if s.raw.kind == KIND_PILLAR
                && matches!(s.raw.behaviour_state, 8 | 9)
                && w.f.is_multiple_of(30)
            {
                self.paint.doubt_round(
                    s.pos[0],
                    s.pos[2],
                    crate::danger::PILLAR_RAIN,
                    w.f.saturating_sub(PILLAR_RAIN_LASTS),
                );
            }
            // A Flyfish's Shot's clock, each its own: there can be two
            if s.raw.kind == crate::world::KIND_FLYFISH
                && self
                    .flyfish_states
                    .get(&s.key())
                    .is_none_or(|(beh, _)| *beh != s.raw.behaviour_state)
            {
                self.flyfish_states
                    .insert(s.key(), (s.raw.behaviour_state, w.f));
            }
            // A ring that lands unpainted leaves the enemy's ink over its reach
            if s.raw.kind == crate::world::KIND_FLIPPER
                && s.raw.behaviour_state == crate::danger::FLIPPER_ATTACK
                && self.ring_landed != Some(s.key())
                && finite(s.raw.aim)
            {
                self.ring_landed = Some(s.key());
                self.paint.enemy_round(s.raw.aim[0], s.raw.aim[2], 9.0);
            }
        }
        if !finite(self.home)
            && let Some(b) = w.basket
        {
            // Beside the basket, on the side of the spawn: the first eggs' way is short from here
            let to = unit2([p[0] - b[0], p[2] - b[2]]);
            self.home = [b[0] + to[0] * 7.0, p[1], b[2] + to[1] * 7.0];
            if let Some(nav) = self.nav.as_mut() {
                nav.block_round(b, BASKET_BASE, u64::MAX);
                nav.flood_from(p);
                nav.find_rounds();
            }
        }
        self.camera_keep(w);
    }

    /// Bookkeeping the camera law wants: nothing yet beyond the row's time
    fn camera_keep(&mut self, _w: &World) {}

    /// What each channel goes to: feet by layer, the gun by class, hands with the feet's winner or the
    /// layer that holds them
    fn arbitrate(&mut self, w: &World, fc: &Forecast, mut all: Vec<Proposal>) -> Choice {
        // Something really on it: what walks into more of it waits, for a death ends the job and every egg to come. The
        // enemy's ink is no trouble by itself: it takes HP down to 600 and no further
        let crowd = fc
            .chasers
            .iter()
            .filter(|c| flat(c.pos, w.pos()) < PRESSED_NEAR)
            .count();
        let bite_near = fc.next_bite().is_some_and(|c| c.t_bite < PRESSED_BITE);
        if (w.me.hp < PRESSED_HP && bite_near) || w.me.hp < PRESSED_BITTEN || crowd >= PRESSED_CROWD
        {
            for p in all.iter_mut().filter(|p| PRESSED_WAITS.contains(&p.name)) {
                p.layer = Layer::Idle;
                p.value = 0.0;
            }
        }
        // What the plan has next goes first among the work
        self.apply_schedule(w, &mut all);
        // Strict by layer; within one, by value, the running task keeping a small margin
        let was = self.task;
        all.sort_by(|a, b| {
            a.layer.cmp(&b.layer).then_with(|| {
                let score = |p: &Proposal| p.value + if p.name == was { 0.05 } else { 0.0 };
                score(b).total_cmp(&score(a))
            })
        });
        let no_way = |p: &Proposal| {
            matches!(p.feet, Feet::To(..))
                && self
                    .no_way
                    .iter()
                    .any(|(name, until)| *name == p.name && *until > w.f)
        };
        let mut feet_at = all
            .iter()
            .position(|p| p.feet != Feet::None && !no_way(p))
            .or_else(|| all.iter().position(|p| p.feet != Feet::None))
            .unwrap_or_default();
        // Missiles land where the feet were 71 frames ago, so that any way at speed leaves them behind: running from
        // them is for feet with nowhere to go (seen, job 369: 1335 frames of a job's 4000 given to that, an egg
        // 13 off and a basket waiting). What stands stops being a way at speed, and only a throw stops them for that
        if all[feet_at].keep_going
            && let Some(next) = (feet_at + 1..all.len()).find(|i| all[*i].feet != Feet::None)
            && (all[next].aiming.is_some()
                || all[next].layer == Layer::Hands
                || (self.feet_go(&all[next].feet)
                    && (all[next].layer <= Layer::Deliver
                        || !matches!(all[next].feet, Feet::To(..))
                        || self.way_left(w.pos(), &all[next].feet) >= KEEP_GOING_LEAST)))
        {
            feet_at = next;
        }
        // Where it would all lead: see `rollout`. A search has its way found first, to be weighed like any
        let took = std::time::Instant::now();
        if matches!(all[feet_at].feet, Feet::Find(_)) {
            let wish = all[feet_at].feet.clone();
            self.make_path(w, fc, &wish);
        }
        // A ring being painted has the gun, whatever has the feet, until its dive comes down: a walk, a jump and a turn of the camera all go
        // with ZR down, for none of them needs it let go, and the look ahead weighs its moves so
        let ring_shot = all
            .iter()
            .enumerate()
            .find(|(_, p)| p.name == crate::tactics::PAINT_RING)
            .and_then(|(i, p)| p.shot.map(|s| (i, s)))
            .filter(|(_, s)| self.can_fire_at(w, s));
        self.ring_held_for = if ring_shot.is_some() {
            fc.zones
                .iter()
                .find(|z| z.name == "flipper")
                .map_or(0.0, |z| z.frames)
        } else {
            0.0
        };
        // What the ring's kill is worth to the look ahead, its share and its dive: the objective, every boss killed as early as it can be,
        // which the ring's own rules stood in for
        self.ring_kill = ring_shot.and_then(|_| {
            let s = w.nearest(|s| s.raw.kind == crate::world::KIND_FLIPPER)?;
            let z = fc.zones.iter().find(|z| z.name == "flipper")?;
            Some(RingKill {
                share: if s.raw.progress.is_finite() {
                    s.raw.progress
                } else {
                    0.0
                },
                centre: z.centre,
                dive_in: z.frames,
                reach: gun::ground_reach(gun::MUZZLE_UP),
                worth: crate::schedule::kill_worth(s, w),
            })
        });
        let checked = self.forward_check(w, fc, &mut all, feet_at);
        let (feet_at, turned_down, plan, gun_say) =
            (checked.at, checked.rejected, checked.plan, checked.gun);
        let sums = checked.sums;
        self.risk = checked.risk;
        let ns = took.elapsed().as_nanos() as u64;
        self.check_ns.0 += ns;
        self.check_ns.1 = self.check_ns.1.max(ns);
        self.check_ns.2 += 1;
        self.check_hist[((ns / CHECK_STEP) as usize).min(CHECK_STEPS - 1)] += 1;
        let rejected: Vec<String> = turned_down
            .into_iter()
            .map(|(name, why)| format!("{name}: {why}"))
            .collect();
        let feet = all[feet_at].clone();
        // Hands: the first that wants any, a held bomb coming first by its layer
        let mut hands = all
            .iter()
            .find(|p| p.hands != Hands::None)
            .map_or(Hands::None, |p| p.hands);
        // On the way to a ring an egg stays on the back: a throw takes the camera from it
        if feet.name == RESCUE && hands == Hands::A {
            hands = Hands::None;
        }
        let mut holding = all
            .iter()
            .find(|p| p.layer == Layer::Hands)
            .and_then(|p| p.look.map(|l| (l, p.pitch)));
        // The gun: the best shot that can be taken
        // A refill or a heal is not stopped for what can wait: firing stops the squid, and that is what fills
        // the tank and heals
        let refilling = self.refilling || feet.name == "refill" || feet.name == "heal";
        let mut shots: Vec<(usize, Shot)> = all
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.shot.map(|s| (i, s)))
            .filter(|(i, s)| !refilling || s.class < GunClass::Task || *i == feet_at)
            .filter(|(_, s)| self.can_fire_at(w, s))
            .collect();
        // By class; among what threatens, the one the aim gets to first, and what it is on stays: a person's
        // camera goes to the next near it, not back and forth (F: a third of the bot's turning)
        let forward = w.view.map_or([1.0, 0.0], |v| v.forward_flat());
        let aim_on_it = self.gun_foe;
        let turn_to = |s: &Shot| {
            if s.class != GunClass::Threat {
                return 0.0;
            }
            let frames = gun::solve(w.pos(), forward, s.point).bearing.abs() / control::YAW_AIM;
            frames
                - if s.foe.is_some() && s.foe == aim_on_it {
                    GUN_STAYS
                } else {
                    0.0
                }
        };
        shots.sort_by(|a, b| {
            a.1.class
                .cmp(&b.1.class)
                .then_with(|| turn_to(&a.1).total_cmp(&turn_to(&b.1)))
        });
        // Going somewhere, what will not get here for a while has no say over the camera either (what cannot reach the feet is no threat,
        // and hurrying to shoot it loses the window): each of a crowd may be far, but together they are what bites next
        let on_the_way = feet.layer <= Layer::Work
            && !feet.fires
            && !matches!(feet.name, "fight" | "paint_ground")
            && self.feet_go(&feet.feet);
        if on_the_way {
            let crowd_near = fc
                .chasers
                .iter()
                .filter(|c| flat(c.pos, w.pos()) < CHUM_CROWD_NEAR)
                .count();
            shots.retain(|(_, s)| {
                s.class != GunClass::Threat
                    || crowd_near >= CHUM_CROWD
                    || s.foe
                        .and_then(|key| fc.chasers.iter().find(|c| c.key == key))
                        .is_none_or(|c| c.t_bite <= CHUM_WAITS)
            });
        }
        let rescue_shot = shots
            .iter()
            .find(|(_, s)| s.class == GunClass::Rescue)
            .copied();
        let mut meets_on_the_way = false;
        // What the gun is on goes with the move the look ahead chose: a boss in reach against what is still far off, what is about
        // to bite against a window's kill, all come out of that sum
        match gun_say {
            // Going somewhere with no shot of its own and something to bite on the way: the gun meets it as the look ahead has it
            GunSay::NoSay
                if feet.shot.is_none()
                    && !feet.fires
                    && matches!(feet.feet, Feet::To(..) | Feet::Find(_))
                    && fc.chasers.iter().any(|c| {
                        crate::rollout::met_on_the_way(c.pos, c.reach, c.speed, w.pos())
                    }) =>
            {
                shots.retain(|(_, s)| {
                    s.foe.is_some_and(|key| {
                        w.foes
                            .iter()
                            .any(|f| f.key() == key && crate::world::is_lesser(f.raw.kind))
                    })
                });
                meets_on_the_way = !shots.is_empty();
            }
            GunSay::NoSay => {}
            GunSay::Comers => {
                // What comes, a Snatcher among it and first of it: it takes an egg to the water, so it goes before any lesser (left unshot, it
                // took one; it was left out of what the gun was on here, a lesser being all that counted)
                let kind_of = |s: &Shot| {
                    s.foe
                        .and_then(|key| w.foes.iter().find(|f| f.key() == key).map(|f| f.raw.kind))
                };
                let comes = |s: &Shot| {
                    kind_of(s).is_some_and(|k| {
                        crate::world::is_lesser(k) || k == crate::world::KIND_SNATCHER
                    })
                };
                if shots.iter().any(|(_, s)| comes(s)) {
                    shots.retain(|(_, s)| comes(s));
                    shots.sort_by_key(|(_, s)| kind_of(s) != Some(crate::world::KIND_SNATCHER));
                }
            }
            GunSay::Boss(key) => shots.retain(|(_, s)| s.foe == Some(key)),
            GunSay::Own => {
                // On the way to the move's own shot, not to be had yet, the gun meets what comes: the lesser of them, as the look ahead has it
                // (lessers and ink are constraints, not goals)
                if shots.iter().any(|(i, _)| *i == feet_at) {
                    shots.retain(|(i, _)| *i == feet_at);
                } else {
                    shots.retain(|(_, s)| {
                        s.foe.is_some_and(|key| {
                            w.foes
                                .iter()
                                .any(|f| f.key() == key && crate::world::is_lesser(f.raw.kind))
                        })
                    });
                    meets_on_the_way = !shots.is_empty();
                }
            }
        }
        // A teammate's ring is first whatever the look ahead's move has the gun on
        let mut gun = rescue_shot.or(shots.first().copied());
        // Going for its own shot and meeting what comes meanwhile, the move fires as it goes
        let mut feet = feet;
        if meets_on_the_way && gun.is_some() {
            feet.fires = true;
        }
        // Paint is the business of what has the feet: from anything else it takes the camera and the feet's
        // speed for nothing, and on the way to somewhere empties the tank (seen, job 124: 0.56 to 0.03)
        if let Some((i, s)) = gun
            && (s.class == GunClass::Paint || all[i].name == "refill")
            && i != feet_at
        {
            gun = None;
        }
        // Getting out of a blast or from an Eel's head: a shot slows the feet, and only what is at the throat
        // is worth that. Not so from a Scrapper, which is faster than the feet and stops only to shots
        if feet.hurry && gun.is_some_and(|(_, s)| s.class > GunClass::Throat) {
            gun = None;
        }
        // A throw being aimed: the camera stays on it while what comes can wait, for what the throw still takes
        let throw = all
            .iter()
            .filter(|_| !feet.fires && feet.name != RESCUE && ring_shot.is_none())
            .find(|p| {
                let aimed = p.hands == Hands::A;
                p.aiming.is_some_and(|f| {
                    let takes = if aimed { 0.0 } else { f };
                    fc.next_bite().is_none_or(|c| c.t_bite > takes + 15.0)
                })
            });
        // And once A goes it is seen through: the egg goes the way the camera is when it leaves (seen, job 521:
        // A with the aim on it, then a Chum's bite 23 frames off took the camera, and the egg went 64 degrees off)
        if w.held <= 0 || self.throw_under_way.is_some_and(|t| w.f >= t.0) {
            self.throw_under_way = None;
        }
        if self.throw_under_way.is_none()
            && let Some(p) = throw.filter(|p| p.hands == Hands::A)
            && let Some(look) = p.look
        {
            self.throw_under_way = Some((w.f + THROW_HOLDS, look, p.pitch));
        }
        if let Some((_, look, pitch)) = self.throw_under_way {
            holding = Some((look, pitch));
            hands = Hands::A;
        }
        if (throw.is_some() && feet.layer > Layer::Survive) || holding.is_some() {
            gun = None;
        }
        // The ring's paint before all but a teammate's ring and a bite about to land; an egg's throw not yet begun waits for it
        let ring_gun = ring_shot.filter(|_| {
            !feet.ring_off
                && self.throw_under_way.is_none()
                && holding.is_none()
                && gun.is_none_or(|(_, s)| s.class > GunClass::Throat)
        });
        if ring_gun.is_some() {
            gun = ring_gun;
            // A goes only into the basket: anywhere else it throws the egg where the camera is, which is at the ring
            let at_basket = w.basket.is_some_and(|b| flat(b, w.pos()) <= DEPOSIT_NEAR);
            if hands == Hands::A && !at_basket {
                hands = Hands::None;
            }
        }
        // What the gun has all but killed it finishes, unless what bites or a window comes first: its last shots are a few frames, and left with one more to go it is a re-aim
        // and a wait (F: of 197 times ZR let go on a hurt Chum 108 left it alive within 2 shots, back on it a median of 18 frames later; the trigger let go a shot too soon)
        let finish = (!feet.hurry
            && holding.is_none()
            && throw.is_none()
            && hands == Hands::None
            && gun.is_none_or(|(_, s)| s.class > GunClass::Window))
        .then(|| self.finish_shot(w))
        .flatten();
        let (gun_name, gun_shot) = match (finish, gun) {
            (Some(s), g) if g.is_none_or(|(_, o)| o.foe != s.foe) => (FINISH, Some(s)),
            (_, Some((i, s))) => (all[i].name, Some(s)),
            _ => ("", None),
        };
        self.gun_foe = gun_shot.and_then(|s| s.foe);
        // A shot of the winner's own that could not be taken (out of reach, blocked): it still looks there
        let look = holding
            .map(|h| h.0)
            .or(throw.and_then(|p| p.look))
            .or(feet.look)
            .or(feet.shot.map(|s| s.point))
            .or_else(|| {
                // Others' looks are for feet with nowhere to be. Feet on their way would have the camera
                // swing from one to the next, and the stick goes by the camera: seen on the enemy's ink,
                // the camera a half turn a time, the feet at 0.016 a frame and a Steelhead's blast waiting
                let free = !feet.hurry
                    && (matches!(feet.feet, Feet::Stay | Feet::None) || feet.layer == Layer::Idle);
                free.then(|| all.iter().find_map(|p| p.look)).flatten()
            })
            .or_else(|| (!feet.hurry).then(|| self.plan_in_view(w)).flatten());
        let pitch = holding
            .and_then(|h| h.1)
            .or(throw.and_then(|p| p.pitch))
            .or(feet.pitch);
        // These go whoever has the feet: a release, and a ring's numbers, which are only a memo
        let commit = all
            .iter()
            .position(|p| {
                matches!(
                    p.commit,
                    Commit::StartBomb(_) | Commit::ReleaseBomb(_) | Commit::NewRing(_)
                )
            })
            .map(|i| all[i].commit.clone());
        Choice {
            feet: feet.clone(),
            hands,
            gun_name,
            gun: gun_shot,
            look,
            pitch,
            throw_aimed: throw.is_some() || holding.is_some(),
            extra_commit: commit,
            ring_commit: ring_gun.map(|(i, _)| all[i].commit.clone()),
            rejected,
            plan,
            sums,
        }
    }

    /// Whether a shot can be taken from here: a target known to take nothing from here cannot, and one
    /// out of reach or behind the ground cannot
    pub(crate) fn can_fire_at(&self, w: &World, s: &Shot) -> bool {
        if w.me.ink < INK_FLOOR.max(gun::shot_ink()) {
            return false;
        }
        // Paint for its own sake goes where the line is free: firing at a wall is for the opening and a climb. A
        // wall's paint has a class of its own. And it stops while it paints nothing
        if s.free {
            return s.class != GunClass::Paint
                || w.before_go()
                || self.task == "paint_ground"
                || (w.f >= self.paint_rest_until
                    && self.nav.as_ref().is_none_or(|n| {
                        let p = w.pos();
                        n.grid
                            .clear_line([p[0], p[1] + gun::MUZZLE_UP, p[2]], s.point)
                    }));
        }
        if let Some(foe) = s.foe
            && self
                .fire_logs
                .get(&foe)
                .is_some_and(|log| log.blocked(w.pos(), w.f))
        {
            return false;
        }
        let Some(view) = w.view else { return false };
        let solution = gun::solve(w.pos(), view.forward_flat(), s.point);
        // A window's shots go on past where they mostly tell: a hit in 6 frames at 0.2 is a kill to be had, and nothing is lost but ink (seen, job 704: its bomb at 130 HP, 36 frames
        // of it left, the aim on it and no shot, for it had drifted 0.2 past the reach; a Steelhead missed ties the feet down for another cycle of over 5 s)
        let reach = solution.in_reach
            || solution.short <= s.radius
            || (s.window.is_some()
                && solution.along <= gun::reach() + WINDOW_REACH_MORE
                && (-1.0..=1.0).contains(&solution.pitch));
        let ok = reach
            && self.nav.as_ref().is_none_or(|n| {
                line_gets_there(n, &solution, s)
                    || lob_over(n, &solution, s.point, s.radius, s.rim.as_ref()).is_some()
            });
        ok
    }

    /// Whether ZR is down this frame, for a shot wanted, by how the weapon held is fired: the aim being on says when a charge is let go.
    /// Paint is any shot at all: ZR for as long as it is asked, and a charge let go at whatever it came to
    pub(crate) fn pull(&mut self, w: &World, on: bool, free: bool) -> bool {
        let held = gun::weapon();
        match held.fire {
            gun::Fire::Hold => true,
            gun::Fire::Charge if free => true,
            gun::Fire::Tap => {
                if w.f >= self.tap_next {
                    self.tap_until = w.f + TAP_FRAMES;
                    self.tap_next = w.f + (held.shot_frames as u64).max(TAP_FRAMES + 1);
                }
                w.f < self.tap_until
            }
            gun::Fire::Charge => {
                if w.f < self.burst_until {
                    return false;
                }
                match self.charge_from {
                    None => {
                        self.charge_from = Some(w.f);
                        true
                    }
                    Some(from) if w.f >= from + held.charge_frames && on => {
                        self.charge_from = None;
                        self.burst_until = w.f + held.burst_frames + CHARGE_AGAIN;
                        false
                    }
                    Some(_) => true,
                }
            }
        }
    }

    /// The shot that finishes what the gun was just firing at, if that is within two shots of dead and can still be hit
    fn finish_shot(&mut self, w: &World) -> Option<Shot> {
        let (last, was_at) = self.last_shot?;
        let key = last.foe?;
        // A window's shots are there for as long as it is
        if last.window.is_some() || self.firing_at.is_none_or(|f| w.f > f + FINISH_GAP) {
            return None;
        }
        let foe = w.foes.iter().find(|f| f.key() == key && f.alive())?;
        if foe.hp_all() as f32 > FINISH_SHOTS * gun::shot_damage() {
            return None;
        }
        let since = match self.finishing {
            Some((k, f)) if k == key => f,
            _ => {
                self.finishing = Some((key, w.f));
                w.f
            }
        };
        if w.f > since + FINISH_MOST {
            return None;
        }
        let mut shot = last;
        shot.point = [
            last.point[0] + foe.pos[0] - was_at[0],
            last.point[1] + foe.pos[1] - was_at[1],
            last.point[2] + foe.pos[2] - was_at[2],
        ];
        shot.vel = foe.vel;
        shot.hold_fire = false;
        self.can_fire_at(w, &shot).then_some(shot)
    }

    /// The winner's state change
    fn commit(&mut self, w: &World, commit: &Commit) {
        match commit {
            Commit::None => {}
            Commit::StartBomb(bomb) => {
                self.bomb = Some(*bomb);
                self.bomb_f = w.f;
                self.bomb_aim = bomb.aim;
            }
            Commit::ReleaseBomb(aim_until) => {
                self.bomb_going = self.bomb.take().map(|b| (b, *aim_until));
            }
            Commit::NewRing(ring) => self.ring = ring.clone(),
            Commit::RingOn(by, aim, stand) => {
                self.ring.walked += by;
                if let Some(stand) = stand {
                    self.ring.stand = *stand;
                }
                if let Some((old, _)) = self.ring.aim
                    && aim.is_none_or(|(new, _)| flat(old, new) >= 0.1)
                {
                    self.ring.shot_at.push((old, w.f));
                    if self.ring.shot_at.len() > RING_SHOT_KEPT {
                        self.ring.shot_at.remove(0);
                    }
                }
                self.ring.aim = *aim;
            }
            Commit::OpeningOn => {
                self.first_f.get_or_insert(w.f);
                self.sweep = self.sweep.wrapping_add(w.df as u32);
            }
            Commit::GuardDir(dir) => self.guard_dir = *dir,
            Commit::Going(going) => {
                if let Going::Along(d) = going {
                    self.guard_dir = *d;
                }
                if !self.going.same(going) {
                    self.going_since = w.f;
                }
                self.going = *going;
            }
            Commit::Painting(way, firing) => {
                self.first_f.get_or_insert(w.f);
                self.sweep = self.sweep.wrapping_add(w.df as u32);
                if let Some(way) = way {
                    self.strip = Some((*way, w.f));
                }
                if *firing && w.f >= self.paint_burst_until {
                    self.paint_burst_until = w.f + crate::tactics::PAINT_BURST;
                }
            }
            Commit::Refilling => self.refilling = true,
        }
    }

    /// The choice into a line: path, aim, buttons
    fn drive(&mut self, w: &World, fc: &Forecast, choice: Choice) -> Decision {
        let p = w.pos();
        let Choice {
            feet,
            hands,
            gun_name,
            gun,
            look,
            pitch,
            throw_aimed,
            extra_commit,
            ring_commit,
            rejected,
            plan,
            sums,
        } = choice;
        self.commit(w, &feet.commit);
        if let Some(c) = &extra_commit
            && !matches!(
                feet.commit,
                Commit::StartBomb(_) | Commit::ReleaseBomb(_) | Commit::NewRing(_)
            )
        {
            self.commit(w, c);
        }
        if let Some(c) = &ring_commit
            && feet.name != crate::tactics::PAINT_RING
        {
            self.commit(w, c);
        }
        let mut stick = control::stick_rest();
        let mut buttons: Vec<&'static str> = Vec::new();
        if feet.over.is_none() {
            self.leap_over = None;
        }
        let mut want_dir = self.feet_dir(w, fc, &feet);
        // A wall on the way has the feet and, for its paint, the gun
        let wall_do = self.wall_act(w, &feet);
        let mut wall_shot = None;
        let mut wall_look = None;
        let mut wall_squid = false;
        let mut wall_b = false;
        match wall_do {
            Some(walls::Do::Walk(d) | walls::Do::Jump(d)) => want_dir = Some(d),
            Some(walls::Do::Paint(point)) => {
                want_dir = None;
                // Loose about the aim: it follows the sweep some frames behind, and the sweep's rest at the
                // top lets it get there
                wall_shot = Some(Shot::paint(GunClass::Task, point));
            }
            Some(walls::Do::Swim {
                dir,
                look,
                squid,
                b,
            }) => {
                want_dir = dir;
                wall_look = Some(look);
                wall_squid = squid;
                wall_b = b;
            }
            _ => {}
        }
        if matches!(wall_do, Some(walls::Do::Jump(_))) && w.f >= self.jump_until + WALL_JUMP_AGAIN {
            self.jump_until = w.f + walls::JUMP_HOLD;
        }
        let wall_swim = matches!(wall_do, Some(walls::Do::Swim { .. }));
        if matches!(wall_do, Some(walls::Do::Swim { dir: None, .. }))
            && self.wall.is_some_and(|m| m.up.hold.is_some())
        {
            let mut n = self.wall_points.get();
            n[2] += 1;
            self.wall_points.set(n);
        }
        // A roll goes where it was begun: the stick swung meanwhile and its arc is spent on the spot (seen, job 309:
        // 40 frames in the air over one place, a way out changing, and two missiles' 500)
        if w.f < self.roll_until && want_dir.is_some() {
            want_dir = Some(self.roll_dir);
        }
        // A swim jump over a gap of the path: to its line behind the place it goes from, along it as a squid, and B at its speed
        let speed_here = w.me.velocity[0].hypot(w.me.velocity[2]);
        let mut jump_near = false;
        let mut leap_word = None;
        if let Some(j) = self.swim_jump {
            let landed = w.me.under_feet != walls::AIR && w.f >= j.took_f + JUMP_B;
            if landed || w.f >= j.took_f + JUMP_AIR_MOST {
                self.swim_jump = None;
            } else {
                want_dir = Some(toward(p, j.to));
                jump_near = true;
            }
        } else if matches!(feet.feet, Feet::To(..) | Feet::Find(_))
            && hands == Hands::None
            && wall_do.is_none()
            && let Some((a, l)) = self.jump_ahead(p)
        {
            jump_near = true;
            let line = toward(a, l);
            let along = (p[0] - a[0]) * line[0] + (p[2] - a[2]) * line[1];
            let off = ((p[0] - a[0]) * line[1] - (p[2] - a[2]) * line[0]).abs();
            let on_line = off <= JUMP_OFF_LINE && along <= JUMP_TAKES_OFF;
            let going = w.me.velocity[0] * line[0] + w.me.velocity[2] * line[1];
            leap_word = Some(format!(
                "{:.1} {:.1} {:.1} to {:.1} {:.1} {:.1}, along {along:.1} off {off:.1} going {going:.2}",
                a[0], a[1], a[2], l[0], l[1], l[2]
            ));
            if w.f < self.jump_back_until {
                want_dir = Some([-line[0], -line[1]]);
            } else if !on_line {
                let behind = [
                    a[0] - line[0] * crate::nav::JUMP_RUN_UP,
                    a[1],
                    a[2] - line[1] * crate::nav::JUMP_RUN_UP,
                ];
                want_dir = Some(toward(p, behind));
            } else if along >= -JUMP_TAKES_OFF {
                // What it goes along at is what it leaves with: a short gap takes less than a swim's top speed, a long one all of it
                let needs =
                    crate::nav::jump_speed_for(flat(a, l), a[1] - l[1]).max(JUMP_SPEED_LEAST);
                if going >= needs * JUMP_GOING_ON && speed_here >= needs {
                    self.swim_jump = Some(SwimJump { to: l, took_f: w.f });
                    self.jump_until = w.f + JUMP_B;
                    self.swim_jumps += 1;
                    self.jump_tries = 0;
                    want_dir = Some(line);
                } else {
                    // No speed to go with: back for a run-up, and not for ever
                    self.jump_tries += 1;
                    if self.jump_tries > JUMP_TRIES {
                        self.jump_tries = 0;
                        if let Some(nav) = self.nav.as_mut() {
                            nav.block(l, w.f + JUMP_BLOCK);
                        }
                        self.path.clear();
                        self.path_f = 0;
                    }
                    self.jump_back_until = w.f + JUMP_BACK;
                    want_dir = Some([-line[0], -line[1]]);
                }
            } else {
                want_dir = Some(line);
            }
        }
        let mut err = (f32::NAN, f32::NAN);
        let mut thunder = false;
        let mut lobbed = false;
        let mut fired = false;
        let mut pulled = false;
        let mut target = None;
        let mut gyro = control::gyro_raw(0.0, 0.0);
        // What the gun does: hands on R leave it silent
        let top = gun.filter(|_| hands != Hands::HoldR);
        let ring_held = gun_name == crate::tactics::PAINT_RING && top.is_some();
        // A walk over ground not yet ours: a shot ahead, then swim it, the player's thunder step. On the
        // enemy's ink it comes before all that can wait: it slows the feet to a crawl and eats HP. Each
        // goes for some frames at a time, or the aim would never settle on either
        let ahead = want_dir.map(|d| [p[0] + d[0] * 1.5, p[1], p[2] + d[1] * 1.5]);
        let enemy_here = w.me.under_feet == 2;
        let speed_now = w.me.velocity[0].hypot(w.me.velocity[2]);
        if matches!(w.me.under_feet, 0 | 2 | walls::AIR) {
            self.bare_from = 0;
        } else if self.bare_from == 0 {
            self.bare_from = w.f;
        }
        // A fight is held fire with the feet still or backing, as the look ahead chose it; a shot of the feet's own task goes as they
        // go; everything else is going somewhere, and that is a swim and no shot: a few shots and a short swim neither
        // kills nor gets anywhere (a tap or two and a retreat do no damage while retreating, and going somewhere is a long swim, not a walk)
        let clearing = feet.fires;
        // Where no squid goes, a grate or the sea ahead, the feet walk, and a walk loses little to a shot: what stands by is shot (seen, job 695: 40 frames along an
        // edge, a Chum at 1.6, the aim on it, no shot and no swim, and the bite took the feet off it; F: a walk 0.096, firing 0.072)
        // A gap to be jumped is another thing: it is what the speed is for (top speed first, then the jump over the water)
        let walks_anyway =
            (want_dir.is_some() && wall_do.is_none() && !jump_near && self.grate_near(p, want_dir))
                || gun_name == FINISH;
        let going = want_dir.is_some()
            && !clearing
            && gun_name != feet.name
            && gun_name != "scrapper_front"
            && wall_do.is_none()
            && !walks_anyway;
        let window_now = top.is_some_and(|s| s.class == GunClass::Window && s.kill_frames < 40.0);
        let cannot_wait =
            window_now || clearing || (!going && top.is_some_and(|s| s.class == GunClass::Throat));
        let way = want_dir.or(w.view.map(|v| v.forward_flat()));
        // Up a wall the stick goes by the camera: it stays on the wall, whatever comes
        let climb_wish = matches!(feet.feet, Feet::Climb(_))
            && feet.swim
            && !(feet.name == "land" && w.me.under_feet == walls::AIR);
        let climbing = climb_wish || wall_swim;
        let up_it = climb_wish || (wall_swim && walls::on_wall(w));
        // Feet in the enemy's ink: the aim down, a tap, and back to what it was at; the feet are free of it
        // and swim. Ahead of all but a bite about to land, a kill about to be had and a throw (look down, tap
        // a shot, and bring the view back to where it was), a Chum at the throat too:
        // on the enemy's ink there is no getting away from it (seen, job 237: 908 to 60 in 77 frames, 64 of
        // them on it, no tap)
        let biting = fc.next_bite().is_some_and(|c| c.t_bite < FLICK_BITE);
        // With the aim about on what comes the shots go first: 18 frames kill a Chum, 18 are what a tap takes, and
        // the ink under the feet takes 2 HP a frame where a bite takes 400. With the aim elsewhere the tap goes
        // first, the turn back costing little more
        let aim_near = top.is_some_and(|s| {
            let now = if w.me.aim_pitch.is_finite() {
                w.me.aim_pitch
            } else {
                0.0
            };
            s.class <= GunClass::Threat
                && w.me.hp > FLICK_HURT
                && fc
                    .chasers
                    .iter()
                    .filter(|c| flat(c.pos, p) < FLICK_CROWD_NEAR)
                    .count()
                    < FLICK_CROWD
                && w.view.is_some_and(|v| {
                    let at = gun::solve(p, v.forward_flat(), s.point);
                    at.in_reach
                        && at.bearing.abs() <= FLICK_AIM_NEAR
                        && ((at.pitch - now) * gun::ELEVATION_PER_PITCH).abs() <= FLICK_AIM_NEAR
                })
        });
        // A stand at its work is not moved by it: the aim would go up and down for nothing (seen, job 216:
        // 200 frames on a Fish Stick's rain, a tap every 26, no paint on its side)
        let at_work = matches!(wall_do, Some(walls::Do::Paint(_)))
            || (want_dir.is_none() && top.is_some_and(|s| s.class == GunClass::Task));
        // In the water a jump is what carries the feet, the enemy's ink or no
        if (feet.name == "land" || feet.jump) && w.f >= self.jump_until + WALL_JUMP_AGAIN {
            self.jump_until = w.f + walls::JUMP_HOLD;
        }
        // A Big Shot's shockwave spreads along the ground at 0.078 a frame, 400 to what stands on its line: over it as it
        // comes (R: `DamageYMax` 2.8; the player's jump; unmeasured). Each shot makes two, 120 frames apart
        let wave_here = w.attacks.iter().any(|a| {
            a.kind == gameplay_data::state::ATTACK_SHOCKWAVE
                && finite(a.position)
                && a.r.is_finite()
                && (a.position[1] - p[1]).abs() <= WAVE_HIGH
                && (-WAVE_PAST..=WAVE_AHEAD).contains(&(flat(a.position, p) - a.r))
        });
        if wave_here
            && !at_work_on_wall(wall_do.as_ref())
            && w.f >= self.jump_until + WALL_JUMP_AGAIN
        {
            self.jump_until = w.f + walls::JUMP_HOLD;
        }
        // Onto the enemy's ink: when, for the tap. No hop over it: that was the player's habit, not a way
        let entered = enemy_here && !self.was_on_enemy;
        self.was_on_enemy = enemy_here;
        if entered {
            self.enemy_since = w.f;
        }

        // At a ring, a jump only for what of it the shots come down on from its top and not from the feet: higher, they carry further (a jump
        // that paints more is a good one; a jump of habit is not)
        if ring_held
            && w.me.under_feet != walls::AIR
            && w.f >= self.ring_hop_next
            && let Some(s) = top
            && {
                let (lobbed, jumped) = crate::tactics::ring_reaches(p, self.ring.stand);
                (lobbed..=jumped).contains(&flat(s.point, p))
            }
        {
            self.jump_until = w.f + HOP_B;
            self.ring_hop_next = w.f + RING_HOP_AGAIN;
            self.hops += 1;
        }
        let hopping = w.f < self.jump_until && enemy_here;
        // On the enemy's ink with somewhere to go, shots along the way at once and low, as the player's: a shot paints all
        // its way (F: their first 6 frames on it ZR on 61 to 68% at -0.18 to -0.3, off it in about 12; the tap's ZR on 6% and
        // the aim going down to -0.9, off it in 18 to 30). The tap is for feet with nowhere to go, or stuck on it
        let stuck_on_enemy = w.f >= self.enemy_since + WADE_STUCK;
        if enemy_here
            && want_dir.is_some()
            && !stuck_on_enemy
            && self.flick.is_none()
            && !(self.was_swimming && speed_now >= SWIM_CROSS_SPEED)
            && !at_work
            && !hopping
            && hands == Hands::None
            && !throw_aimed
            && !up_it
            && wall_do.is_none()
            && w.me.ink >= FLICK_INK
        {
            self.way_paint_until = w.f + 1;
            self.way_rest_until = w.f + 1;
            self.way_reach = WADE_AHEAD;
        }
        if self.flick.is_none()
            && (want_dir.is_none() || stuck_on_enemy)
            && !at_work
            && !hopping
            && feet.name != "land"
            && enemy_here
            && w.me.ink >= FLICK_INK
            && hands == Hands::None
            && !throw_aimed
            && !up_it
            && !biting
            && !window_now
            && !aim_near
            && w.f >= self.flick_next
        {
            self.flick = Some(Flick {
                began_f: w.f,
                last_pitch: w.me.aim_pitch,
                tap_until: None,
            });
        }
        if throw_aimed
            || hands != Hands::None
            || up_it
            || self
                .flick
                .is_some_and(|f| !enemy_here && f.tap_until.is_none())
        {
            self.flick = None;
        }
        let flicking = self.flick.is_some();
        let flick_down = self.flick.is_some_and(|f| f.tap_until.is_none());
        // The tap goes where the camera is, ground allowing: it lands on the feet, and the feet go by the stick
        // whichever way that is
        let tap_way = flicking.then(|| {
            let along = w.view.map_or([1.0, 0.0], |v| v.forward_flat());
            self.tap_way(p, along)
        });
        // The way as it has been of late, for the camera: a wish that swings from frame to frame has no
        // business turning it (seen, job 261: on the enemy's ink, turning 100 degrees and back each few frames
        // after a way out that changed with each missile, the aim never on what stood beside it)
        let k = (WAY_FOLLOW * w.df as f32).min(1.0);
        let wish = want_dir.unwrap_or([0.0, 0.0]);
        self.way_of_late = [
            self.way_of_late[0] + k * (wish[0] - self.way_of_late[0]),
            self.way_of_late[1] + k * (wish[1] - self.way_of_late[1]),
        ];
        let steady_way = (self.way_of_late[0].hypot(self.way_of_late[1]) >= WAY_STEADY)
            .then(|| unit2(self.way_of_late));
        // The counter says whether the shots of late painted anything: the memory of ink has gaps (54% of what it knows
        // nothing of is ours, F), and shots with nothing new to paint are for nothing
        if let Some((at, was)) = self.paint_watch
            && w.f >= at
        {
            self.paint_watch = None;
            if w.me.paint.saturating_sub(was) < PAINT_ROSE {
                self.paint_dry += 1;
                if self.paint_dry >= PAINT_DRY_SHOTS {
                    self.paint_dry = 0;
                    self.paint_rest_until = w.f + PAINT_REST;
                }
            } else {
                self.paint_dry = 0;
            }
        }
        // Getting away over ground that is not ours, the way is painted and swum, whatever the gun would have otherwise: a walk
        // at 0.096 hardly gains on an Eel's head at 0.086, and a tap takes a percent of the tank (ink put down under and ahead of the feet
        // and swum is far quicker); shooting back at what it runs from is another thing, and stays forbidden
        let getting_away = going
            || feet.hurry
            || matches!(feet.name, "eel_lead" | "away" | "under_fire" | "guard");
        // On the run the next patch goes down before this one ends, for the swim to go on over it: tapped at its end, 15
        // frames of a walk came between every two (F: b119, from an Eel, 52% of the frames on bare ground, 0.094 all told,
        // where a swim makes 0.17)
        let tap_ahead = if self.was_swimming {
            THUNDER_SWIM_AHEAD
        } else {
            THUNDER_TAP_AHEAD
        };
        let ours_far = want_dir.is_some_and(|d| {
            self.paint
                .ours(p[0] + d[0] * tap_ahead, p[2] + d[1] * tap_ahead, w.f)
        });
        if hands == Hands::None
            && w.f >= self.way_rest_until
            && (w.f >= self.paint_rest_until || getting_away)
            && !flicking
            && wall_do.is_none()
            && (top.is_none() || getting_away)
            && want_dir.is_some()
            && !ours_far
            && (!enemy_here || self.was_swimming)
            // On the swim it is a shot for feet going somewhere: a squid hardly moving is in a refill, or at the end of its way
            && (!self.was_swimming || speed_now >= SHOT_FROM_SPEED)
            && w.me.ink > THUNDER_RUN_INK
            && (self.path.len() > 4 || matches!(feet.feet, Feet::Dir(_)))
            && ahead.is_some_and(|q| {
                self.nav.as_ref().is_none_or(|n| {
                    n.grid.takes_ink(q[0], p[1], q[2], n.water)
                        && n.grid.clear_line([p[0], p[1] + gun::MUZZLE_UP, p[2]], q)
                })
            })
        {
            self.way_paint_until = w.f
                + if self.was_swimming {
                    THUNDER_AIM_WAITS
                } else {
                    THUNDER_PAINT
                };
            self.way_rest_until = self.way_paint_until + THUNDER_REST;
            self.way_pressed = false;
            self.way_reach = match self.jump_ahead(p) {
                Some((a, _)) if jump_near => flat(p, a).clamp(1.0, THUNDER_RUN_AHEAD),
                _ if self.was_swimming => THUNDER_SWIM_REACH,
                _ => THUNDER_RUN_AHEAD,
            };
        }
        let painting_way = w.f < self.way_paint_until && !cannot_wait && way.is_some();
        // A squid going somewhere with an aim it does not need yet goes on: firing would stop the swim
        // for less than it gives
        let urgent_swim = (feet.swim && want_dir.is_some() && !walks_anyway) || wall_swim;
        // Going over ground that is a swim: from the stretch of it ahead, not a cell
        let swim_on = want_dir.is_some_and(|d| self.swim_way(w, d, &feet.feet));
        let leaving_top = feet.name == "away" && self.column_under(w).is_some();
        let cancelling = self.r_cancel.is_some();
        let running_from_it = feet.name == "eel_lead"
            && !top.is_some_and(|s| s.class == GunClass::Window)
            && !fc.next_bite().is_some_and(|c| c.t_bite < FLICK_BITE);
        // The run over bare ground wants the camera on the way, for the aim to be there when the tap goes: on what it runs
        // from a tap never got off (F: b108, b109, 0.084 on bare ground from an Eel, 90% of the frames neither ZL nor ZR)
        let thunder_way = getting_away
            && !ours_far
            && (!enemy_here || self.was_swimming)
            && !cannot_wait
            && want_dir.is_some()
            && wall_do.is_none()
            && hands == Hands::None
            && !flicking
            && w.me.ink > THUNDER_RUN_INK;
        let fire_shot = if up_it || flicking || cancelling || self.swim_jump.is_some() {
            None
        } else if ring_held {
            top
        } else if let Some(shot) = wall_shot.filter(|_| !cannot_wait) {
            Some(shot)
        } else if thunder_way && !painting_way {
            None
        } else if painting_way {
            way.map(|d| Shot::paint(GunClass::Paint, self.way_point(p, d)))
        } else if running_from_it && want_dir.is_some() {
            // Getting away from what no shot hurts, a shot only takes speed from the feet (F: a walk 0.096, firing 0.072;
            // a shot for nothing, and time lost)
            None
        } else if going && !window_now {
            // On its way somewhere it goes: a stop for a shot loses the speed, top speed takes 10 frames to come back
            None
        } else if urgent_swim
            && top.is_some_and(|s| s.class > GunClass::Throat || feet.hurry || leaving_top)
        {
            // Getting out of something with the feet free, the swim is the answer to what stands by too: it
            // outruns a Chum, and a shot would stop it (seen, job 261: a Chum at 2 and missiles falling, no ZL)
            None
        } else {
            top
        };
        let lead_of = |s: &Shot| {
            let lead = if s.free {
                0.0
            } else {
                gun::flight_frames(dist(p, s.point)) + LINE_TO_SHOT
            };
            crate::geom::along(s.point, s.vel, lead)
        };
        // Between a step's shots the aim stays down where they go: it can't get there and back in a
        // step's frames (seen, job 187: 80 degrees off, not a shot fired, the feet at a crawl)
        let stepping = (w.f < self.way_rest_until)
            .then_some(())
            .and(way)
            .map(|d| self.way_point(p, d));
        // The aim stays on what the gun would have next, firing or not, so that it is there when wanted
        let looking = if up_it {
            wall_look.or(feet.look)
        } else if flicking && !window_now {
            // The tap goes where the feet are going, ground allowing: that is what it opens
            None
        } else if thunder_way {
            fire_shot
                .as_ref()
                .map(lead_of)
                .or(stepping)
                .or(way.map(|d| {
                    let ahead = if self.was_swimming {
                        THUNDER_SWIM_REACH
                    } else {
                        THUNDER_RUN_AHEAD
                    };
                    [p[0] + d[0] * ahead, p[1], p[2] + d[1] * ahead]
                }))
        } else if climbing && fire_shot.is_none() {
            wall_look.or(feet.look)
        } else {
            fire_shot
                .as_ref()
                .map(lead_of)
                .or(top.as_ref().map(lead_of))
                .or(stepping)
                .or(look)
        };
        if let Some(view) = w.view {
            let forward = view.forward_flat();
            if let Some(dir) = want_dir {
                stick = control::stick_for(&view, dir, 1.0);
            }
            let now = if w.me.aim_pitch.is_finite() {
                w.me.aim_pitch
            } else {
                0.0
            };
            // Where the aim rests with nothing to look at: down in a tap, and after one it stays there
            // for the next, which then takes a frame or two
            let rest = if flick_down || (w.f < self.freed_until && w.me.under_feet != 0) {
                FLICK_PITCH
            } else {
                REST_PITCH
            };
            let mut off_way = 0.0;
            if let Some(point) = looking {
                // Right by the feet the sums swing with every step and a level shot hits all the same: as
                // if it stood a little off, and no turning after what is under the nose (seen, job 243: the
                // aim from -0.88 to 0.26 and back at Chums within 1.5, no shots)
                let close = fire_shot.or(top).is_some_and(|s| !s.free)
                    && pitch.is_none()
                    && flat(point, p) < AIM_CLOSE;
                let mut solution = gun::solve(
                    p,
                    forward,
                    if close {
                        let t = toward(p, point);
                        [p[0] + t[0] * AIM_CLOSE, point[1], p[2] + t[1] * AIM_CLOSE]
                    } else {
                        point
                    },
                );
                if close && flat(point, p) < AIM_UNDER_NOSE {
                    solution.bearing = 0.0;
                }
                off_way = solution.bearing;
                // A straight line stopped by an edge or a step: over it, coming down on the far side. And a ring's paint past where the straight
                // line reaches: a lob, the gun raised high, which comes down further
                if let Some(s) = fire_shot
                    .or(top)
                    .filter(|s| !s.free || (ring_held && !solution.in_reach))
                    && let Some(nav) = self.nav.as_ref()
                    && (!line_gets_there(nav, &solution, &s) || (ring_held && !solution.in_reach))
                    && let Some(pitch) = lob_over(nav, &solution, point, s.radius, s.rim.as_ref())
                {
                    solution.pitch = pitch;
                    self.lob_frames += 1;
                    lobbed = true;
                }
                let wanted = if flick_down {
                    FLICK_PITCH
                } else {
                    pitch.unwrap_or(solution.pitch).clamp(-1.0, 1.0)
                };
                err = (solution.bearing, (wanted - now) * gun::ELEVATION_PER_PITCH);
                // What is about to bite, or a way up a wall, takes the fastest turn there is; what the gun is
                // to meet, one a player's hand would make
                let cap = if top.is_some_and(|s| s.class == GunClass::Throat)
                    || feet.hurry
                    || thunder_way
                    || clearing
                {
                    control::YAW_CAP
                } else {
                    control::YAW_AIM
                };
                let (gp, gy) = self
                    .camera
                    .turn(solution.bearing, cap, now, wanted, w.df, w.now_s);
                gyro = control::gyro_raw(gp, gy);
                if let Some(s) = fire_shot {
                    let tolerance = if s.free {
                        25.0
                    } else {
                        s.radius.atan2(solution.along).to_degrees().max(1.5)
                    };
                    let pitch_off = ((wanted - now) * gun::ELEVATION_PER_PITCH).abs();
                    // Its pitch on by the angle, or the flight at the pitch the aim has now passing within the target's width of it
                    let on = solution.bearing.abs() <= tolerance
                        && (pitch_off <= tolerance * 1.3
                            || (!s.free
                                && !lobbed
                                && gun::passes_off(solution.muzzle, point, now) <= s.radius));
                    // A charge goes up while the aim comes round: it is the letting go that wants the aim on
                    let charging = !s.free
                        && gun::weapon().fire == gun::Fire::Charge
                        && solution.bearing.abs() <= HOLD_AIM
                        && pitch_off <= HOLD_AIM;
                    // Standing or backing with what comes in reach, the trigger stays down as the aim goes from one to the next
                    let holds = !s.free
                        && s.foe.is_some()
                        && (clearing || want_dir.is_none())
                        && solution.bearing.abs() <= HOLD_AIM
                        && pitch_off <= HOLD_AIM;
                    // A shot on the swim goes with the aim down there, and once pressed goes its frames, the aim moving as it may: it is out by then, wherever
                    let swim_shot = painting_way && self.was_swimming;
                    let on = on && (!swim_shot || pitch_off <= THUNDER_AIM_ON);
                    if (on || holds || charging || ring_held || (swim_shot && self.way_pressed))
                        && !s.hold_fire
                    {
                        if swim_shot && !self.way_pressed {
                            self.way_pressed = true;
                            self.way_reach = THUNDER_SWIM_UNDER;
                            self.way_paint_until = w.f + THUNDER_PAINT_SWIMMING;
                            self.way_rest_until = w.f + THUNDER_SHOT_LANDS;
                            self.way_side = -self.way_side;
                        }
                        thunder |= swim_shot;
                        fired = true;
                        // A shot with nothing fired for a while before it: what it paints is read from the map once it is read after it
                        if self.firing_at.is_none_or(|f| w.f > f + BLOB_ALONE)
                            && self.blob_watch.len() < BLOB_WATCHED
                            && self.shot_blobs.len() < BLOB_KEPT
                        {
                            let ours: Vec<[f32; 2]> = self
                                .paint
                                .ours_round(s.point, BLOB_LOOK)
                                .into_iter()
                                .map(|(c, _)| c)
                                .collect();
                            self.blob_watch.push((w.f, p, s.point, ours));
                        }
                        self.firing_at = Some(w.f);
                        pulled = true;
                        if self.pull(w, on, s.free) {
                            buttons.push("zr");
                        }
                        if let Some(foe) = s.foe {
                            self.last_shot =
                                w.foes.iter().find(|f| f.key() == foe).map(|f| (s, f.pos));
                            // Only a shot with the aim on it says whether it can be hit from here
                            if on {
                                let flight = s.patience + if lobbed { LOB_PATIENCE } else { 0 };
                                self.fire_logs
                                    .entry(foe)
                                    .or_default()
                                    .fired(w.df, p, w.f, flight);
                            }
                            target = w
                                .foes
                                .iter()
                                .find(|f| f.key() == foe)
                                .map(|f| (f.raw.kind, solution.along));
                        }
                        if s.free && (on || !ring_held) {
                            self.mark_shot(w, solution.along, s.point);
                            if s.class == GunClass::Paint {
                                self.mark_strip(w, solution.along, s.point);
                                if self.paint_watch.is_none() {
                                    self.paint_watch = Some((w.f + PAINT_JUDGED, w.me.paint));
                                }
                            }
                        } else {
                            self.mark_strip(w, solution.along, s.point);
                        }
                    }
                }
            } else if let Some(dir) = tap_way.or(steady_way) {
                // Nothing to look at: along the way, level
                let cross = forward[1] * dir[0] - forward[0] * dir[1];
                let dot = forward[0] * dir[0] + forward[1] * dir[1];
                let bearing = -cross.atan2(dot).to_degrees();
                off_way = bearing;
                err = (bearing, (rest - now) * gun::ELEVATION_PER_PITCH);
                let (gp, gy) =
                    self.camera
                        .turn(bearing, control::YAW_REST, now, rest, w.df, w.now_s);
                gyro = control::gyro_raw(gp, gy);
            } else {
                let (gp, gy) = self
                    .camera
                    .turn(0.0, control::YAW_REST, now, rest, w.df, w.now_s);
                gyro = control::gyro_raw(gp, gy);
            }
            // The tap, once the aim is down. A shot from here splats round the feet
            if let Some(mut flick) = self.flick {
                // Where the aim will be when the shot leaves, by how fast it is going
                let rate = (now - flick.last_pitch) / w.df.max(1) as f32;
                flick.last_pitch = now;
                let then = now + FLICK_LEAD * rate;
                let ready = w.f > flick.began_f
                    && then <= FLICK_SHOT
                    && (off_way.abs() <= FLICK_YAW || then <= FLICK_ANY_WAY);
                if flick.tap_until.is_none() && (ready || w.f >= flick.began_f + FLICK_MOST) {
                    flick.tap_until = Some(w.f + FLICK_TAP);
                }
                self.flick = Some(flick);
                if let Some(until) = flick.tap_until {
                    if w.f < until {
                        // No mark for it: the feet will say, and what lies ahead is the next shot's
                        buttons.push("zr");
                        fired = true;
                    } else {
                        self.flick = None;
                        self.flick_next = w.f + FLICK_AGAIN;
                        self.freed_until = w.f + FLICK_FREE;
                    }
                }
            }
        }
        if !pulled {
            self.charge_from = None;
        }
        // Its paint is counted by what actually went
        if fired
            && wall_shot.is_some()
            && let Some(wall) = self.wall.as_mut()
        {
            wall.fired(w.df, err.1);
        }
        // Being stuck: a jump, then the place is marked as blocked. Not on a column: the terrain has none
        let moving = want_dir.is_some();
        if moving && !matches!(feet.feet, Feet::Climb(_)) && wall_do.is_none() {
            if flat(self.moved_from.0, p) > STUCK_MOVED {
                self.moved_from = (p, w.f);
                self.stuck_count = 0;
            } else if w.f > self.moved_from.1 + STUCK_AFTER {
                self.moved_from = (p, w.f);
                self.stuck_count += 1;
                // A jump does nothing against the enemy's ink, and in the air the feet can't steer
                if feet.layer != Layer::Survive && !enemy_here {
                    self.jump_until = w.f + walls::JUMP_HOLD;
                }
                if self.stuck_count >= 2
                    && let (Some(nav), Some(dir)) = (self.nav.as_mut(), want_dir)
                {
                    nav.block([p[0] + dir[0], p[1], p[2] + dir[1]], w.f + 600);
                    self.path.clear();
                    self.path_f = 0;
                }
            }
        } else {
            self.moved_from = (p, w.f);
        }
        if w.f < self.jump_until {
            buttons.push("b");
        }
        if hands == Hands::HoldR {
            buttons.push("r");
        }
        // A press, then a release, so that each is a press. A squid's A banks too: the player's ZL is down at 24 of 48 banks (F),
        // so the swim goes all the way in and the tank fills on the way
        if hands == Hands::A && w.f % (A_PRESS * 2) < A_PRESS {
            buttons.push("a");
        }
        // A squid goes through a grate, and at high tide what lies under one is the sea (seen: full HP,
        // on a grate, drowned); so no squid on one, or a step from one
        let grate = self.grate_near(
            p,
            if climbing || feet.name == "land" || jump_near {
                None
            } else {
                want_dir
            },
        );
        // Never a squid on the enemy's ink: it hardly moves there (F: 0.02, feet 0.05), the tap's the way
        // out
        // Going anywhere over our ink it swims until a shot is there to be had: the aim goes on all the same, and
        // the ink comes back (the player: ZL on 40 to 55% of the frames at any distance from what comes, the
        // bot's 3 to 20%)
        // Standing on our ink with nothing to fire at, a squid fills the tank, and the feet stay as they were (F: job 540,
        // 557 of 861 frames on a Fish Stick's top with no button down and the tank at 0.1 to 0.4, an egg's throw waiting)
        let fills = !moving
            && feet.feet == Feet::Stay
            && w.me.under_feet == 0
            && w.me.ink < 1.0
            && fire_shot.is_none()
            && hands == Hands::None
            && !throw_aimed
            // Not with speed left: a squid stopped by nothing slides on, and off a Fish Stick's top (F: b169, job 10, 0.1 a frame off its rim, into what stood under it)
            && speed_now < CANCEL_SPEED;
        // Never a squid on bare ground but for a hop or a tap's follow-through: it is slower than a walk (F: 0.074 for 0.096; b138,
        // ZL on a quarter of the frames there, some 220 a job, down and let go over and over)
        let bare = !matches!(w.me.under_feet, 0 | 2 | walls::AIR) && !walls::on_wall(w);
        // A shot on the swim goes with ZL still down: it overrides the squid for a moment, and as ZR lets go the swim is there at once (F: the user's 26 such, ZR 7 to 9
        // frames, 0.152 before, 0.141 during, 0.09 for the next 12, 0.144 from then on; the bot's, ZL let go for its 3 frames, 0.081 by then; ZL held all along)
        let on_the_swim = painting_way && self.was_swimming && fired && !flicking;
        // And it goes on after it, the shot still to land under the feet (F: the user's, ZL down through 8 frames of 0.08 on what is not ours, then ink, 0.156)
        let shot_landing =
            self.was_swimming && self.way_pressed && w.f < self.way_rest_until && !flicking;
        let swim_on = swim_on || shot_landing;
        let swim = !grate
            && (!enemy_here || swim_on)
            && (!fired || on_the_swim)
            && hands != Hands::HoldR
            && !clearing
            && !(wall_swim && !wall_squid)
            && ((feet.swim && (!bare || swim_on))
                || fills
                || self.swim_jump.is_some()
                || (swim_on && !matches!(feet.feet, Feet::Climb(_)))
                || (w.f < self.freed_until && w.me.under_feet == 0))
            && (moving || feet.feet == Feet::Stay || feet.swim);
        if swim {
            buttons.push("zl");
        }
        // Stopping from a swim with a shot to fire, a shot as ZL lets go takes half the frames and two thirds of the
        // slide (F: 13 and 1.64 for 23 and 2.49, the inertia cancel, ink 0.03)
        let speed = w.me.velocity[0].hypot(w.me.velocity[2]);
        let at_speed = self.was_swimming
            && speed >= CANCEL_SPEED
            && hands == Hands::None
            && w.me.under_feet == 0
            && !climbing
            && !cancelling;
        let stopping = at_speed && !swim && !fired && !moving;
        let sliding = stopping && fire_shot.is_some() && w.me.ink > INK_FLOOR * 3.0;
        if sliding {
            buttons.push("zr");
        }
        self.was_swimming = swim || sliding;
        // A squid at speed that wants another way: a roll, ZL and the stick flicked over, then B (F, 3 frames
        // to be going back at 0.18 where a turn in the ink takes 26, then 7.8 units in a 44-frame arc 1.7 high
        // over whatever ink there is). What the player does a dozen times a wave
        let rolling = w.f < self.roll_until;
        // A roll earns its place: a turn on a way somewhere long enough to take its arc, or from what is on the
        // feet's heels, and never on a wait (F: the player's 77, nearest Salmonid at a median 16, 0 hits: a turn)
        let rolls_worth = feet.hurry
            || feet.name == "guard"
            || feet.name == "away"
            || feet.name == "under_fire"
            || (feet.layer != Layer::Idle && self.way_left(p, &feet.feet) >= ROLL_REACH);
        let turning = want_dir
            .filter(|d| {
                speed >= CANCEL_SPEED
                    && (w.me.velocity[0] * d[0] + w.me.velocity[2] * d[1]) / speed < ROLL_COS
            })
            .filter(|_| swim && !rolling && !climbing && w.me.under_feet == 0);
        if speed >= ROLL_SPEED
            && rolls_worth
            && self.column_under(w).is_none()
            && w.f >= self.roll_next
            && let Some(dir) = turning
            && self.roll_lands(p, dir, fc)
        {
            self.roll_until = w.f + ROLL_FRAMES;
            self.roll_dir = dir;
            self.roll_b_until = w.f + 1 + ROLL_B;
            self.roll_next = w.f + ROLL_AGAIN;
            self.rolls += 1;
        }
        // What fires nothing and spends nothing: R as ZL lets go, the throw's stance taking the speed, and ZL again
        // with R still down taking the stance back, R let go under it (the player's sub strafe, F: stops in 10
        // frames and 1.25 where a stop with nothing takes 22 and 2.5, going back in 16 where a turn in the ink takes
        // 32). For a stop with nothing to fire at, and for a turn too short for a roll
        if self.r_cancel.is_none()
            && !(w.f < self.roll_until)
            && w.f >= self.r_cancel_next
            && w.f >= self.zr_f + R_CANCEL_AFTER_SHOT
            && w.held <= 0
            && w.squid()
            && ((stopping && !sliding) || (at_speed && turning.is_some()))
        {
            self.r_cancel = Some(RCancel {
                began_f: w.f,
                let_go_f: None,
            });
            self.r_cancel_next = w.f + R_CANCEL_AGAIN;
        }
        // A cancel begun is finished: R let go on the way is a bomb, whatever came up meanwhile (seen, job 410: an egg
        // come to the feet, A wanted, R up, 0.7 of ink gone). Only a real bomb takes it over
        if hands == Hands::HoldR {
            self.r_cancel = None;
        }
        if let Some(cancel) = self.r_cancel.as_mut() {
            let n = w.f - cancel.began_f;
            buttons.retain(|b| *b != "zl" && *b != "zr" && *b != "a");
            if n >= R_CANCEL_ZL {
                buttons.push("zl");
            }
            // R goes once the game has taken ZL: a squid again. Till then letting it go is a throw, whatever else
            // is down (seen, jobs 361, 365: a shot's lock on the feet ate the stance, R let go on time, a bomb)
            if cancel.let_go_f.is_none()
                && n >= R_CANCEL_ZL + R_CANCEL_BOTH
                && (w.squid() || n >= R_CANCEL_MOST)
            {
                cancel.let_go_f = Some(w.f);
            }
            match cancel.let_go_f {
                None => buttons.push("r"),
                Some(at) if w.f >= at + R_CANCEL_AFTER => {
                    self.r_cancel = None;
                    self.was_swimming = swim;
                }
                Some(_) => {}
            }
        }
        if buttons.contains(&"zr") {
            self.zr_f = w.f;
        }
        if rolling {
            if !buttons.contains(&"zl") && fire_shot.is_none() {
                buttons.push("zl");
            }
            if w.f < self.roll_b_until {
                buttons.push("b");
            }
        }
        if wall_b {
            buttons.push("b");
        }
        // Firing where the feet stand, the left stick moves them a little: toward where the aim is going, as a person helps the aim with it, and
        // else side to side, so that they are no still target; never toward a ring's dive, the sea or off the ground (feet that keep moving
        // are not hit by chance, and small moves are how a person helps the aim with the left stick)
        if fired
            && want_dir.is_none()
            && !climbing
            && hands == Hands::None
            && w.me.under_feet != walls::AIR
            && let Some(view) = w.view
        {
            let right = view.right_flat();
            let side = if err.0.is_finite() && err.0.abs() > NUDGE_AIM_OFF {
                err.0.signum()
            } else if (w.f / NUDGE_FRAMES) % 2 == 0 {
                1.0
            } else {
                -1.0
            };
            let d = [right[0] * side, right[1] * side];
            let next = [p[0] + d[0] * NUDGE_LOOK, p[1], p[2] + d[1] * NUDGE_LOOK];
            let into_dive = fc
                .zones
                .iter()
                .any(|z| z.name == "flipper" && flat(z.centre, next) < z.radius + NUDGE_KEEP);
            let ground_on = self.step_free(p, d, NUDGE_LOOK, false)
                && self
                    .nav
                    .as_ref()
                    .is_none_or(|n| n.dry_ahead(p, d, NUDGE_LOOK) && !n.is_shore(next[0], next[2]));
            if !into_dive && ground_on {
                stick = control::stick_for(&view, d, NUDGE_PUSH);
            }
        }
        let wall_zl = !wall_swim || (wall_squid && fire_shot.is_none());
        if climbing && wall_zl && !grate && !enemy_here && !flicking {
            buttons.retain(|b| *b != "zr");
            if !buttons.contains(&"zl") {
                buttons.push("zl");
            }
        }
        if self.task != feet.name {
            self.task_since = w.f;
        }
        self.task = feet.name;
        self.asked = want_dir;
        let idle = !moving && !fired && hands == Hands::None && !swim && !cancelling;
        let swim = buttons.contains(&"zl");
        Decision {
            swim_jump: self.swim_jump.is_some(),
            leap: leap_word,
            thunder,
            feet: feet.name,
            why: match (&wall_do, &self.wall, &self.wall_note) {
                (Some(_), Some(m), _) => format!("{} | {}", feet.why, m.say(w)),
                (_, _, Some((f, note))) if w.f < f + WALL_NOTE_FOR => {
                    format!("{} | {note}", feet.why)
                }
                _ => feet.why.clone(),
            },
            gun: if gun.is_some() { gun_name } else { "" },
            class: gun.map(|s| s.class),
            fired,
            target,
            err,
            swim,
            lob: lobbed,
            flick: self
                .flick
                .map_or(0, |f| if f.tap_until.is_some() { 2 } else { 1 }),
            wall: wall_do.and(self.wall.map(|m| m.stage)),
            action: Action {
                buttons,
                left_stick: Some(stick),
                gyro: Some(gyro),
            },
            zones: fc.zones.len(),
            path_left: self.path.len(),
            rejected,
            plan,
            sums,
            eel_race: self.eel_race,
            schedule: self.schedule_says(w),
            risk: self.risk,
            odds: crate::odds::Odds::of(w, self.risk, self.schedule.eggs),
            idle,
        }
    }

    /// Where a shot along the way goes: so far ahead, and on the swim to the side the taps are on
    fn way_point(&self, p: [f32; 3], d: [f32; 2]) -> [f32; 3] {
        let side = if self.was_swimming {
            self.way_side
        } else {
            0.0
        };
        [
            p[0] + d[0] * self.way_reach - d[1] * side,
            p[1],
            p[2] + d[1] * self.way_reach + d[0] * side,
        ]
    }

    /// The next gap of the path that takes a swim jump, near enough to be seeing to: where it goes from and comes down
    pub(crate) fn jump_ahead(&self, p: [f32; 3]) -> Option<([f32; 3], [f32; 3])> {
        let nav = self.nav.as_ref()?;
        self.path
            .windows(2)
            .take(JUMP_PATH_LOOK)
            .find(|w| nav.jump_between(w[0], w[1]))
            .filter(|w| flat(p, w[0]) <= JUMP_SEEN)
            .map(|w| (w[0], w[1]))
    }

    /// Whether the way ahead is one to swim: by the stretch of it and with a hold on what is a swim already, so that a cell's doubt
    /// neither ends a swim nor starts a walk, and it lets go only for what really stops a squid. A squid at speed goes on over a
    /// patch of the enemy's with ours beyond it; on bare ground it starts only with a stretch of ours at its feet
    /// (F: ZL runs of a second and more 30 to 42% of the player's, 1.4% of the bot's, which asked one cell 1.5 ahead)
    fn swim_way(&self, w: &World, dir: [f32; 2], feet: &Feet) -> bool {
        let p = w.pos();
        let on_path = matches!(feet, Feet::To(..) | Feet::Find(_));
        if !self.was_swimming && on_path && self.way_left(p, feet) < SWIM_LEAST {
            return false;
        }
        // Each unit of the way ahead: along the path where there is one, on along the last way past its end
        let path: &[[f32; 3]] = if on_path { &self.path } else { &[] };
        let (mut from, mut way, mut next) = ([p[0], p[2]], dir, 0);
        let mut own = [false; SWIM_LOOK];
        for ours in own.iter_mut() {
            let mut left = 1.0f32;
            while left > 0.0 {
                let Some(q) = path.get(next) else {
                    from = [from[0] + way[0] * left, from[1] + way[1] * left];
                    break;
                };
                let (dx, dz) = (q[0] - from[0], q[2] - from[1]);
                let seg = dx.hypot(dz);
                if seg <= left {
                    from = [q[0], q[2]];
                    left -= seg;
                    next += 1;
                    if seg > 0.0 {
                        way = [dx / seg, dz / seg];
                    }
                } else {
                    way = [dx / seg, dz / seg];
                    from = [from[0] + way[0] * left, from[1] + way[1] * left];
                    break;
                }
            }
            *ours = self.paint.ours(from[0], from[1], w.f);
        }
        let swimming = self.was_swimming;
        // Crawling on what the memory took for ours: that is enough of it
        let crawling = self.bare_from > 0 && w.f >= self.bare_from + SWIM_BARE_MOST;
        let speed = w.me.velocity[0].hypot(w.me.velocity[2]);
        let at_speed = swimming && speed >= SWIM_CROSS_SPEED;
        let soon = own[..SWIM_CROSSES].iter().any(|o| *o);
        match w.me.under_feet {
            // And on the patch a shot on the swim just put down, which the memory knows little of: the feet are on it, and go on
            0 => {
                own[0]
                    || own[1]
                    || (at_speed && soon)
                    || (self.way_pressed && w.f < self.way_rest_until + THUNDER_PATCH_LASTS)
            }
            // A little of the enemy's under a swim at speed takes little from it, and a shot along the way is the next patch (F: the user's, ZL held, 0.15 over up to 5 frames of it, 0.125 to 11, 0.114 to 17, HP 4)
            2 => at_speed && (soon || w.f < self.way_rest_until),
            walls::AIR => swimming,
            _ => {
                !crawling
                    && ((swimming && (own[0] || own[1]))
                        || (own[0] && own.iter().filter(|o| **o).count() >= SWIM_STARTS))
            }
        }
    }

    /// Whether the feet are on a grate or are about to be
    pub(crate) fn grate_near(&self, p: [f32; 3], dir: Option<[f32; 2]>) -> bool {
        let Some(nav) = &self.nav else { return false };
        let grid = &nav.grid;
        if grid.grate(p[0], p[1], p[2]) {
            return true;
        }
        // Nor toward the sea: a squid carries on a good way once it is let go (seen, job 149), and a way along it has its corners: within a unit of the sea the player's on ZL 70%
        // of the frames, but with a swim allowed there the bot's speed took it past them (b154 to b157: on the user's seed 6, 9, 5, 6 eggs for 15, 16, 19, 14 before, jobs 705,
        // 706, 709 in the sea, the last at full HP)
        dir.is_some_and(|d| {
            GRATE_LOOK.iter().any(|r| {
                let (x, z) = (p[0] + d[0] * r, p[2] + d[1] * r);
                grid.grate(x, p[1], z) || nav.is_shore(x, z)
            })
        })
    }

    /// A shot probably landed along its line: where it flew to, not past the reach
    fn mark_shot(&mut self, w: &World, along: f32, aim: [f32; 3]) {
        let p = w.pos();
        let d = flat(aim, p).min(along).min(gun::reach());
        let t = toward(p, aim);
        let (x, z) = (p[0] + t[0] * d, p[2] + t[1] * d);
        let takes = self
            .nav
            .as_ref()
            .is_none_or(|n| n.grid.takes_ink(x, p[1], z, n.water));
        if takes {
            self.paint.shot(x, z, w.f);
            // A shot near the feet paints what it flies over and runs on: 4 units and more (F: a tap at -0.6
            // swum 5.8 of it, at -0.2 8.8)
            if d < THUNDER_RUN_FROM {
                let runs = if self.was_swimming {
                    THUNDER_SWIM_RUNS
                } else {
                    THUNDER_RUNS as f32
                };
                let mut r = 1.0;
                while r < d + runs {
                    self.paint.shot(p[0] + t[0] * r, p[2] + t[1] * r, w.f);
                    r += 1.0;
                }
            }
        }
    }

    /// A shot at something at about the feet's level paints what it flies over too (F: the same 8.8 units at -0.2): the
    /// map's word "nobody's" hid our ink on 47% of the steps it was asked about. A guess: the feet's reading wipes it
    fn mark_strip(&mut self, w: &World, along: f32, aim: [f32; 3]) {
        let p = w.pos();
        if (aim[1] - p[1]).abs() > STRIP_LEVEL {
            return;
        }
        let d = flat(aim, p)
            .min(along)
            .min(STRIP_REACH * gun::reach() / 11.8);
        let t = toward(p, aim);
        let mut r = 1.0;
        while r < d {
            let (x, z) = (p[0] + t[0] * r, p[2] + t[1] * r);
            if self
                .nav
                .as_ref()
                .is_none_or(|n| n.grid.takes_ink(x, p[1], z, n.water))
            {
                self.paint.shot(x, z, w.f);
            }
            r += 1.0;
        }
    }

    /// The direction for the feet's wish, making or keeping a path
    fn feet_dir(&mut self, w: &World, fc: &Forecast, feet: &Proposal) -> Option<[f32; 2]> {
        let p = w.pos();
        match &feet.feet {
            Feet::None | Feet::Stay | Feet::Wall(_) => None,
            Feet::Dir(d) => Some(self.steer(p, *d)),
            Feet::Climb(d) => Some(*d),
            Feet::To(goal, radius) => {
                if flat(p, *goal) <= *radius {
                    self.path.clear();
                    return None;
                }
                // The way it was weighed by: to the takeoff, the look ahead seeing to the rest
                if let Some((from, to)) = feet.over {
                    // The same gap, whichever edge the look ahead names this frame: what is under way goes on
                    let (from, to) = self
                        .leap_over
                        .filter(|(_, kept)| flat(*kept, to) < LEAP_SAME)
                        .unwrap_or((from, to));
                    self.leap_over = Some((from, to));
                    self.path = vec![from, to];
                    self.path_goal = Some(feet.feet.clone());
                    self.path_f = w.f;
                    return Some(toward(p, from));
                }
                self.make_path(w, fc, &feet.feet);
                match self.next_on_path(p) {
                    Some(d) => Some(self.stay_dry(p, d)),
                    // No path to it, as for what lies on something the terrain lacks: straight at
                    // it, the steering keeping to dry land, unless it is over the water
                    // Near, even by a shore: seen, job 164, 1100 frames at a column's painted lane, its
                    // foot within a shore's margin
                    None if flat(p, *goal) < NO_PATH_NEAR
                        || self
                            .nav
                            .as_ref()
                            .is_some_and(|n| !n.is_shore(goal[0], goal[2])) =>
                    {
                        Some(self.steer(p, toward(p, *goal)))
                    }
                    // Nothing stands waiting for a way that is not there: the next wish has the feet for a while
                    // (seen, job 345: 240 frames at a time looking at a place off a platform's edge)
                    None => {
                        self.no_way.retain(|(_, until)| *until > w.f);
                        self.no_way.push((feet.name, w.f + NO_WAY_FOR));
                        None
                    }
                }
            }
            Feet::Find(_) => {
                self.make_path(w, fc, &feet.feet);
                self.next_on_path(p).map(|d| self.stay_dry(p, d))
            }
        }
    }

    /// A path for a wish, made again when old or when the wish moved
    fn make_path(&mut self, w: &World, fc: &Forecast, wish: &Feet) {
        let same = match (&self.path_goal, wish) {
            (Some(Feet::To(a, _)), Feet::To(b, _)) => flat(*a, *b) < 1.0,
            (Some(a), b) => a == b,
            _ => false,
        };
        if same && w.f < self.path_f + REPLAN_EVERY && !self.path.is_empty() {
            return;
        }
        self.path_goal = Some(wish.clone());
        self.path_f = w.f;
        let Some(nav) = self.nav.as_mut() else {
            if let Feet::To(goal, _) = wish {
                self.path = vec![*goal];
            }
            return;
        };
        let f = w.f;
        let paint = &self.paint;
        let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => WADE_TAPPED,
            Owner::Neither => WALK,
        };
        let risk = |q: [f32; 3], t: f32| fc.risk(q, t);
        let from = w.pos();
        // A way out once taken is kept: going back costs more, so only a much shorter one turns the feet.
        // Missiles land where the feet were 49 frames ago: a straight run leaves each behind
        let late = self.way_of_late;
        let out_risk = |q: [f32; 3], t: f32| {
            let back = (q[0] - from[0]) * late[0] + (q[2] - from[2]) * late[1] < 0.0;
            fc.risk(q, t)
                + if back {
                    WAY_BACK * late[0].hypot(late[1])
                } else {
                    0.0
                }
        };
        let search = |nav: &mut Nav| match wish {
            Feet::To(goal, radius) => {
                let (goal, radius) = (*goal, *radius);
                let done = |q: [f32; 3], _: f32| flat(q, goal) < radius;
                let h = |q: [f32; 3]| (flat(q, goal) - radius).max(0.0) / SWIM;
                nav.route(from, f, 1500.0, &speed, &risk, &done, &h)
            }
            Feet::Find(Search::Land) => {
                let line = nav.water;
                let done = |q: [f32; 3], _: f32| q[1] >= line + 0.5;
                nav.route(from, f, 600.0, &speed, &|_, _| 0.0, &done, &|_| 0.0)
            }
            Feet::Find(Search::Clear) => {
                let shore = nav.shore_mask();
                let (ox, oz, cell, nx, nz) = (
                    nav.grid.ox,
                    nav.grid.oz,
                    nav.grid.cell,
                    nav.grid.nx,
                    nav.grid.nz,
                );
                let dry = move |q: [f32; 3]| {
                    let (ix, iz) = (((q[0] - ox) / cell) as usize, ((q[2] - oz) / cell) as usize);
                    ix < nx && iz < nz && !shore[iz * nx + ix]
                };
                let done = |q: [f32; 3], _: f32| dry(q) && fc.clear(q, 1.6);
                nav.route(from, f, 600.0, &speed, &out_risk, &done, &|_| 0.0)
            }
            Feet::Find(Search::Ours) => {
                let done = |q: [f32; 3], _: f32| paint.ours(q[0], q[2], f);
                nav.route(from, f, 300.0, &speed, &out_risk, &done, &|_| 0.0)
            }
            _ => None,
        };
        let mut found = search(nav);
        if found.is_none() {
            nav.forget_marks();
            found = search(nav);
        }
        self.path = found.map(|(points, _)| points).unwrap_or_default();
    }

    /// The next step of the path if it is up a wall, and near
    fn up_next(&self, p: [f32; 3]) -> Option<walls::Up> {
        self.path
            .windows(2)
            .take(UP_LOOK)
            .find(|s| s[1][1] - s[0][1] > UP_EDGE)
            .filter(|s| flat(s[0], p) <= UP_SEE)
            .map(|s| walls::Up::step(s[0], s[1]))
    }

    /// A wall that did not go is left out of the ways for a while
    pub(crate) fn leave_wall(&mut self, top: [f32; 3], f: u64) {
        self.walls_left.retain(|(_, until)| *until > f);
        self.walls_left.push((top, f + UP_FAILED_FOR));
        if let Some(nav) = self.nav.as_mut() {
            nav.fail_up(top, f + UP_FAILED_FOR);
        }
    }

    /// Whether a wall of this top was given up on and stays left
    pub fn wall_left(&self, top: [f32; 3], f: u64) -> bool {
        self.walls_left
            .iter()
            .any(|(t, until)| f < *until && flat(*t, top) < UP_SAME)
    }

    /// The Fish Stick whose column a wall's top is, down, with a reading of its paint
    fn column_read<'w>(&self, w: &'w World, top: [f32; 3]) -> Option<&'w Foe> {
        // Down, its fish gone or not: its eggs lie up there after them, and so do most climbs (F: b180, job 43, frame 10384, a side whose texture held all but its foot painted
        // again from the ground up, the Fish Stick's fish dead)
        w.foes.iter().find(|s| {
            s.raw.kind == KIND_PILLAR
                && crate::tactics::landing_of(s).is_none()
                && flat(s.pos, top) < 1.0
                && self.paint.column_side(s.raw.record, 0, 0.0, 0.0).is_some()
        })
    }

    /// What its texture says of the side of a Fish Stick a move goes up, in world heights: where its ink stops, going up from the foot, and where it goes on. None when it is no
    /// Fish Stick or the map does not speak
    pub(crate) fn column_word(&self, w: &World, up: walls::Up) -> Option<(f32, f32)> {
        let s = self.column_read(w, up.top)?;
        let foot = s.pos[1];
        let forward = unit2([s.raw.forward[0], s.raw.forward[2]]);
        let side = ink_map::column_side(forward, toward(s.pos, up.base));
        let ink = self.paint.column_side(
            s.raw.record,
            side,
            up.base[1] + COLUMN_LOOK_FROM - foot,
            up.top[1] - foot,
        )?;
        Some((ink.from + foot, ink.to + foot))
    }

    /// A side of a Fish Stick that its texture says is ready to swim, the one nearest the feet: where a task goes up it without a shot. The map's word on a column; none when
    /// no side holds or it does not speak
    pub(crate) fn column_side_held(&self, w: &World, top: [f32; 3]) -> Option<walls::Up> {
        let s = self.column_read(w, top)?;
        let forward = unit2([s.raw.forward[0], s.raw.forward[2]]);
        let here = toward(s.pos, w.pos());
        let foot = s.pos[1];
        (0..4)
            .map(|side| (side, ink_map::side_way(forward, side)))
            .filter(|(side, _)| {
                self.paint
                    .column_side(s.raw.record, *side, COLUMN_LOOK_FROM, top[1] - foot)
                    .is_some_and(|ink| ink.from >= top[1] - foot - walls::COLUMN_CARRIES)
            })
            .max_by(|a, b| {
                let along = |w: [f32; 2]| w[0] * here[0] + w[1] * here[1];
                along(a.1).total_cmp(&along(b.1))
            })
            .map(|(_, way)| {
                let base = self.on_ground(
                    [
                        s.pos[0] + way[0] * crate::tactics::PILLAR_WIDTH,
                        foot,
                        s.pos[2] + way[1] * crate::tactics::PILLAR_WIDTH,
                    ],
                    foot,
                );
                walls::Up {
                    base,
                    top,
                    face: base,
                    hold: None,
                }
            })
    }

    /// The side of a Fish Stick the feet go up: the move on it once it is under way, else what the game's texture says is ready, else the move for what it has yet to paint; when the
    /// texture does not speak, what this memory has
    pub(crate) fn column_going(&self, w: &World, top: [f32; 3]) -> Option<walls::Up> {
        let moving = self
            .wall
            .as_ref()
            .filter(|m| flat(m.up.top, top) < UP_SAME && (m.up.top[1] - top[1]).abs() < 1.0);
        if self.column_read(w, top).is_some() {
            let under_way = moving.filter(|m| m.committed(w) || m.is_painting());
            under_way
                .map(|m| m.up)
                .or_else(|| self.column_side_held(w, top))
                .or_else(|| moving.map(|m| m.up))
        } else {
            self.going_up(top, w.f)
        }
    }

    /// The way out of a Fish Stick's side that a way out of its axis lies on, as the game's paint has its sides; the way itself for what is not standing yet
    pub(crate) fn column_face(&self, w: &World, axis: [f32; 3], way: [f32; 2]) -> [f32; 2] {
        w.foes
            .iter()
            .find(|s| {
                s.raw.kind == KIND_PILLAR
                    && crate::tactics::landing_of(s).is_none()
                    && flat(s.pos, axis) < 1.0
            })
            .map_or(way, |s| {
                let forward = unit2([s.raw.forward[0], s.raw.forward[2]]);
                ink_map::side_way(forward, ink_map::column_side(forward, way))
            })
    }

    /// The move on this wall, or a strip of it, if there is one: where a task goes on from
    pub fn going_up(&self, top: [f32; 3], f: u64) -> Option<walls::Up> {
        let same =
            |m: &WallMove| flat(m.up.top, top) < UP_SAME && (m.up.top[1] - top[1]).abs() < 1.0;
        self.wall
            .as_ref()
            .filter(|m| same(m))
            .or_else(|| {
                self.strips
                    .iter()
                    .find(|m| same(m) && m.painted_f.is_some_and(|at| f < at + STRIP_LASTS))
            })
            .map(|m| m.up)
    }

    /// What a wall has the feet do now. One starts when a task asks for it or the path has it next. Another
    /// wish takes over, but what is on a wall or in the air at one finishes first, and one left half way
    /// is kept, its paint with it, for when it is asked for again
    fn wall_act(&mut self, w: &World, feet: &Proposal) -> Option<walls::Do> {
        let p = w.pos();
        let asked = match feet.feet {
            Feet::Wall(up) => Some(up),
            Feet::To(..) | Feet::Find(_) => self.up_next(p),
            _ => None,
        };
        // What is about to hit comes first, on a wall too: down, or along it (the player)
        let committed = feet.layer != Layer::Survive && self.wall.is_some_and(|m| m.committed(w));
        if !committed {
            let up = asked?;
            // Another side of a Fish Stick is another wall, its texture telling them apart
            let same_wall = |m: WallMove| {
                m.up.same(&up, UP_SAME)
                    && (self.column_read(w, up.top).is_none()
                        || flat(m.up.base, up.base) < UP_SIDE_SAME)
            };
            if !self.wall.is_some_and(same_wall) {
                self.shelve();
                self.strips
                    .retain(|m| m.painted_f.is_some_and(|at| w.f < at + STRIP_LASTS));
                // The memory of a Fish Stick's ink where the game's own texture does not speak: when it does, that is what counts, on the side at hand
                let strip = self
                    .strips
                    .iter()
                    .position(|m| m.up.same(&up, UP_SAME))
                    .filter(|_| self.column_word(w, up).is_none());
                self.wall = Some(match strip {
                    Some(at) => self.strips.swap_remove(at).painted_again(w.f),
                    None => WallMove::new(up, w.f),
                });
            }
            // A place on it is held at its height, whatever the move kept for the wall was going up it for
            if let (Some(h), Some(wall)) = (up.hold, self.wall.as_mut())
                && wall.up.hold != Some(h)
            {
                wall.hold_at(h);
            }
        }
        // What the game's own map says of it, if it says anything. A Fish Stick has a texture of its own, read as it is
        let column = self
            .wall
            .filter(|m| m.wants_the_column())
            .and_then(|m| Some((m, self.column_word(w, m.up)?)));
        if let Some((_, (from, to))) = column {
            self.wall_map[1] += 1;
            if let Some(wall) = self.wall.as_mut() {
                wall.column_says(from, to, w);
            }
        } else if let Some(wall) = self
            .wall
            .as_ref()
            .filter(|m| m.wants_the_map() && self.column_read(w, m.up.top).is_none())
        {
            let (face, out) = wall.face_out();
            let (foot, top) = (wall.up.base[1], wall.up.top[1]);
            let held = self.paint.wall_held(face, out, foot + WALL_LOOK_FROM, top);
            // Answers none (no reading, or an old one), one, or none for a face no chart holds
            self.wall_map[match (held.is_some(), self.paint.reading_fresh()) {
                (true, _) => 1,
                (false, true) => 2,
                (false, false) => 0,
            }] += 1;
            if let (Some(held), Some(wall)) = (held, self.wall.as_mut()) {
                wall.map_says(held, w);
            }
        }
        let wall = self.wall.as_mut()?;
        match wall.step(w) {
            walls::Do::Over => {
                self.shelve();
                self.path_f = 0;
                None
            }
            walls::Do::Failed(reason) => {
                let up = wall.up;
                self.wall_note = Some((
                    w.f,
                    format!("left a wall at y {:.1} of {:.1}: {reason}", p[1], up.top[1]),
                ));
                // Its ink is still on it: kept, for what it is worth to the next try (F: b170, jobs 28, 29, a Fish Stick swum to 26.5 of 27.1 and all of it painted again)
                self.shelve();
                self.path.clear();
                self.path_f = 0;
                // A column's side: another place for it, not another task
                if self.column_plan.is_some_and(|c| flat(c.axis, up.top) < 1.0) {
                    self.stand_failed(p, w.f);
                } else {
                    self.leave_wall(up.top, w.f);
                }
                None
            }
            // Hunted, the feet don't stop to paint a wall: another way, and this one for a while not
            // (seen, jobs 251, 252: an Eel's head at 3, the feet standing, the aim going up the wall)
            walls::Do::Paint(_) if feet.hurry || feet.layer == Layer::Survive => {
                let top = wall.up.top;
                self.shelve();
                self.path.clear();
                self.path_f = 0;
                if let Some(nav) = self.nav.as_mut() {
                    nav.fail_up(top, w.f + UP_HUNTED_FOR);
                }
                None
            }
            act => Some(act),
        }
    }

    /// The move on a wall ends: its ink stays on, for the next time
    fn shelve(&mut self) {
        if let Some(m) = self.wall.take()
            && m.painted_f.is_some()
        {
            self.strips.retain(|s| !s.up.same(&m.up, UP_SAME));
            self.strips.push(m);
        }
    }

    /// A test's way to drive one proposal
    #[cfg(test)]
    pub fn drive_for_test(&mut self, w: &World, feet: Proposal) -> Decision {
        self.arbitrate_for_test(w, vec![feet])
    }

    /// A Fish Stick having come down here, for a test
    #[cfg(test)]
    pub fn note_column_for_test(&mut self, axis: [f32; 3]) {
        self.pillars.push(axis);
    }

    /// Arbitrate these proposals and drive the winner, for a test
    #[cfg(test)]
    pub fn arbitrate_for_test(&mut self, w: &World, all: Vec<Proposal>) -> Decision {
        let fc = Forecast::new(w);
        self.note(w);
        let choice = self.arbitrate(w, &fc, all);
        self.drive(w, &fc, choice)
    }

    /// Whether these feet are on their way somewhere, at a speed
    fn feet_go(&self, feet: &Feet) -> bool {
        match feet {
            Feet::To(..) | Feet::Find(_) | Feet::Dir(_) | Feet::Climb(_) => true,
            Feet::Wall(_) => self.wall.is_some_and(|m| m.stage != walls::Stage::Paint),
            Feet::None | Feet::Stay => false,
        }
    }

    /// The single shots watched: once the map round where one landed is read after it, with no other shot meanwhile, the cells it made ours
    fn watch_blobs(&mut self, w: &World) {
        let watched = core::mem::take(&mut self.blob_watch);
        for (f, from, at, before) in watched {
            // Another shot since spoils it
            if self.firing_at.is_some_and(|last| last > f) && w.f > f + 1 {
                continue;
            }
            if w.f > f + BLOB_GIVE_UP {
                continue;
            }
            let read_at = self.paint.word_f(at[0], at[2]).unwrap_or(0);
            if read_at < f + BLOB_READ_AFTER {
                self.blob_watch.push((f, from, at, before));
                continue;
            }
            let new: Vec<[f32; 2]> = self
                .paint
                .ours_round(at, BLOB_LOOK)
                .into_iter()
                .filter(|(c, cf)| *cf > f && !before.iter().any(|b| b == c))
                .map(|(c, _)| c)
                .collect();
            let furthest = new
                .iter()
                .map(|c| (c[0] - at[0]).hypot(c[1] - at[2]))
                .fold(0.0, f32::max);
            self.shot_blobs
                .push((flat(from, at), new.len() as u32, furthest, read_at - f));
        }
    }

    /// The forward check's 99th percentile over the job, microseconds: the step it is under
    pub fn check_p99_us(&self) -> u64 {
        let all: u32 = self.check_hist.iter().sum();
        let mut under = 0;
        for (k, n) in self.check_hist.iter().enumerate() {
            under += n;
            if under as f32 >= all as f32 * 0.99 {
                return (k as u64 + 1) * CHECK_STEP / 1000;
            }
        }
        CHECK_STEPS as u64 * CHECK_STEP / 1000
    }

    /// Whether a task's place was found to have no way to it, for a test
    #[cfg(test)]
    pub fn has_no_way(&self, name: Name, f: u64) -> bool {
        self.no_way
            .iter()
            .any(|(n, until)| *n == name && *until > f)
    }

    /// The path as it stands, for a test
    #[cfg(test)]
    pub fn path_of_test(&self) -> &[[f32; 3]] {
        &self.path
    }

    /// About how far the feet's way still goes
    fn way_left(&self, p: [f32; 3], feet: &Feet) -> f32 {
        match feet {
            Feet::To(goal, radius) => flat(p, *goal) - radius,
            Feet::Find(_) => {
                let mut from = p;
                let mut left = 0.0;
                for q in &self.path {
                    left += flat(from, *q);
                    from = *q;
                }
                left
            }
            _ => 0.0,
        }
    }

    /// Whether a roll this way comes down on dry ground, clear of what is about to hit
    fn roll_lands(&self, p: [f32; 3], dir: [f32; 2], fc: &Forecast) -> bool {
        self.nav
            .as_ref()
            .is_none_or(|n| n.safe_ahead(p, dir, ROLL_REACH))
            // All its way, for it cannot be steered (seen, job 354: over a Maws about to bite, to its far side)
            && (1..=ROLL_LOOKS).all(|k| {
                let r = ROLL_REACH * k as f32 / ROLL_LOOKS as f32;
                fc.clear([p[0] + dir[0] * r, p[1], p[2] + dir[1] * r], 0.5)
            })
    }

    /// The way a tap at the feet goes: this one, or the nearest round from it whose ground takes the shot
    fn tap_way(&self, p: [f32; 3], way: [f32; 2]) -> [f32; 2] {
        let Some(nav) = &self.nav else { return way };
        let lands = |d: [f32; 2]| {
            FLICK_GROUND.iter().all(|r| {
                let (x, z) = (p[0] + d[0] * r, p[2] + d[1] * r);
                nav.grid
                    .ground(x, p[1] + 0.5, z)
                    .is_some_and(|y| (y - p[1]).abs() < FLICK_LEVEL)
                    && !nav.grid.grate(x, p[1], z)
                    && nav.grid.takes_ink(x, p[1], z, nav.water)
            })
        };
        let at = way[1].atan2(way[0]);
        (0..=4)
            .flat_map(|k| [1.0f32, -1.0].map(|sign| sign * k as f32 * core::f32::consts::FRAC_PI_4))
            .map(|turn| [(at + turn).cos(), (at + turn).sin()])
            .find(|d| lands(*d))
            .unwrap_or(way)
    }

    /// The direction along the path, dropping what is behind
    fn next_on_path(&mut self, p: [f32; 3]) -> Option<[f32; 2]> {
        if self.path.is_empty() {
            return None;
        }
        // Nearest counting height: at a wall's foot its top is not where the feet are
        let off = |q: &[f32; 3]| flat(*q, p) + (q[1] - p[1]).abs();
        let nearest = self
            .path
            .iter()
            .enumerate()
            .min_by(|a, b| off(a.1).total_cmp(&off(b.1)))
            .map_or(0, |(i, _)| i);
        self.path.drain(..nearest);
        // The furthest point in reach that a straight walk gets to: never across a kerb or a shore
        let mut look = self.path[(self.path.len() - 1).min(1)];
        if let Some(nav) = &self.nav {
            for q in self.path.iter().skip(1).take(8) {
                if flat(*q, p) > 2.5 || !nav.walk_clear(p, *q) {
                    break;
                }
                look = *q;
            }
        }
        let d = toward(p, look);
        (d != [0.0, 0.0]).then_some(d)
    }

    /// A direction that a short step along stays on land, else the nearest that does
    fn stay_dry(&self, p: [f32; 3], d: [f32; 2]) -> [f32; 2] {
        match &self.nav {
            Some(nav) if !nav.dry_ahead(p, d, 1.0) => self.steer(p, d),
            _ => d,
        }
    }

    /// The direction nearest to a wanted one that stays on land for a few units
    pub fn steer(&self, p: [f32; 3], want: [f32; 2]) -> [f32; 2] {
        let Some(nav) = &self.nav else { return want };
        let turned = |k: i32, side: f32| {
            let (s, c) = (side * k as f32 * core::f32::consts::FRAC_PI_8).sin_cos();
            [want[0] * c - want[1] * s, want[0] * s + want[1] * c]
        };
        // Away from the shore first, then anywhere dry: a bite's knockback on the shore is the sea
        for safe in [true, false] {
            for k in 0..=8 {
                for side in [1.0f32, -1.0] {
                    let d = turned(k, side);
                    let good = if safe {
                        nav.safe_ahead(p, d, 3.0)
                    } else {
                        nav.dry_ahead(p, d, 3.0)
                    };
                    if good {
                        return d;
                    }
                }
            }
        }
        // Nothing dry within reach of any direction: not forward into the sea, but back to the middle
        if finite(self.home) {
            toward(p, self.home)
        } else {
            want
        }
    }
}

/// A swim jump in the air
#[derive(Clone, Copy, Debug)]
pub(crate) struct SwimJump {
    to: [f32; 3],
    took_f: u64,
}

/// What [`Brain::arbitrate`] gave each channel
struct Choice {
    feet: Proposal,
    hands: Hands,
    gun_name: Name,
    gun: Option<Shot>,
    look: Option<[f32; 3]>,
    pitch: Option<f32>,
    extra_commit: Option<Commit>,
    /// The ring's, when it has the gun and not the feet
    ring_commit: Option<Commit>,
    /// A throw is being aimed, or leaves on this aim
    throw_aimed: bool,
    /// What the forward check turned down, and why
    rejected: Vec<String>,
    /// What it took the feet's move to come to
    plan: String,
    /// The sums it was chosen by
    sums: String,
}

/// The `aim_pitch` of a shot from a solution's muzzle that comes down on a point over what the terrain has in the
/// way, if one does
pub(crate) fn lob_over(
    nav: &Nav,
    solution: &gun::Solution,
    point: [f32; 3],
    radius: f32,
    rim: Option<&Rim>,
) -> Option<f32> {
    let m = solution.muzzle;
    let (dx, dz) = (point[0] - m[0], point[2] - m[2]);
    let along = dx.hypot(dz);
    let dir = [dx / along.max(0.01), dz / along.max(0.01)];
    let at = |q: (f32, f32)| [m[0] + dir[0] * q.0, m[1] + q.1, m[2] + dir[1] * q.0];
    let clear = |a: (f32, f32), b: (f32, f32)| {
        let n = ((b.0 - a.0).hypot(b.1 - a.1) / LOB_SAMPLE).ceil().max(1.0) as usize;
        (1..=n).all(|k| {
            let t = k as f32 / n as f32;
            let q = at((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            nav.grid.free_at(q) && rim.is_none_or(|r| !r.stops(q))
        })
    };
    gun::lob(along, point[1] - m[1], radius, &clear).map(gun::pitch_of)
}

/// Whether a wall move is what the feet are at: a jump now would take them off it
fn at_work_on_wall(wall: Option<&walls::Do>) -> bool {
    wall.is_some()
}

/// Whether a solution's shot gets to a shot's point, past the stage and what stands round it
fn line_gets_there(nav: &Nav, solution: &gun::Solution, s: &Shot) -> bool {
    arc_clear(nav, solution.muzzle, s.point, solution.pitch)
        && s.rim
            .as_ref()
            .is_none_or(|r| r.clears(solution.muzzle, s.point))
}

/// Whether the shot fired at a pitch from a muzzle toward a point flies there over the stage: along its own arc, as it flies, a
/// quarter of a unit at a time, to within half a unit of the point, which may touch what it is aimed at. A straight line to it
/// clears a ledge's lip that the arc, raised for the drop and coming down onto the point, does not (what stops a shot in the game
/// must stop it here too; F: b188, job 92, Chums 1.4 to 1.6 up on a ledge 8.6 to 8.9 off, the aim on
/// them for 160 frames and their HP never moving, the line 0.41 over the lip by the grid). Over ground higher than the feet's, a lip, it
/// keeps [`SHOT_CLEARS`] off it
pub(crate) fn arc_clear(nav: &Nav, muzzle: [f32; 3], point: [f32; 3], pitch: f32) -> bool {
    let feet_y = muzzle[1] - gun::MUZZLE_UP;
    let (dx, dz) = (point[0] - muzzle[0], point[2] - muzzle[2]);
    let along = dx.hypot(dz);
    if along < 0.5 {
        return true;
    }
    let dir = [dx / along, dz / along];
    let end = along - 0.5;
    let at = |q: (f32, f32)| {
        [
            muzzle[0] + dir[0] * q.0,
            muzzle[1] + q.1,
            muzzle[2] + dir[1] * q.0,
        ]
    };
    let mut last = (0.0f32, 0.0f32);
    for (x, y) in gun::flight(gun::elevation_of(pitch)) {
        let n = ((x - last.0).hypot(y - last.1) / LOB_SAMPLE)
            .ceil()
            .max(1.0) as usize;
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let q = (last.0 + (x - last.0) * t, last.1 + (y - last.1) * t);
            if q.0 >= end {
                return true;
            }
            let here = at(q);
            if !nav.grid.free_at(here) {
                return false;
            }
            if let Some(g) = nav.grid.ground(here[0], here[1], here[2])
                && g > feet_y + LIP_ABOVE
                && here[1] - g < SHOT_CLEARS
            {
                return false;
            }
        }
        last = (x, y);
    }
    true
}
