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
use crate::geom::Hyp;
use crate::geom::{dist, finite, flat, toward, unit2};
use crate::gun::{self, FireLog};
use crate::nav::Nav;
use crate::paint::{Owner, PaintMap};
use crate::rescue::RESCUE;
use crate::rollout::{GUN_LATER, GUN_NOW, GunSay};
use crate::stands::{ColumnPlan, RearPlan, SteelPlan};
use crate::walls::{self, WallMove};
use crate::world::{Foe, KIND_PILLAR, World};
use std::collections::HashMap;

/// A walker's speed, units a frame
pub const WALK: f32 = 0.096;
/// A walker's speed while firing
pub const WALK_FIRING: f32 = 0.072;
/// A squid's speed on our ink, with its start counted
pub const SWIM: f32 = 0.17;
/// The top of it, the ground's own coefficient: no way on foot goes faster
pub const SWIM_TOP: f32 = 0.192;
/// A walker's speed on the enemy's ink (old job's rows; rough)
pub const WADE: f32 = 0.04;
/// Across it as it is done, a tap and the wade between: what stretches of it made good
pub const WADE_TAPPED: f32 = 0.05;
/// Under this no shot is fired: a shot's share of the tank is 0.0098
pub const INK_FLOOR: f32 = 0.03;
/// A tapped weapon's ZR, frames down
const TAP_FRAMES: u64 = 2;
/// Frames between a charge let go and the next
const CHARGE_AGAIN: u64 = 6;
/// A bite's knock: the HP that takes, how long it goes on
const KNOCK_HP: i32 = 150;
const KNOCK_LASTS: u64 = 70;
/// The gun's name when it finishes what it had nearly killed: within so many shots of dead, its
/// last shot no longer ago than this, for at most so many frames
pub(crate) const FINISH: Name = "finish";
const FINISH_SHOTS: f32 = 2.0;
const FINISH_GAP: u64 = 8;
const FINISH_MOST: u64 = 30;
/// How far along its line past the reach a window's paint still goes
const WINDOW_REACH_MORE: f32 = 1.0;
const CARRIED_MOST: f32 = 0.5;
/// Feet no farther off than this from where they were are at rest
const AT_REST: f32 = 0.12;

/// What of a knock is told from the feet's own way by the rows, a frame: less is the rows' own
/// error
const BLOWN_LEAST: f32 = 0.04;
/// How many rows that moved the feet's carried speed is read over, the newest and those before it
const FEET_TRAIL: usize = 4;
/// How far the aim may be off the point a wall's sweep asks for, degrees up or down, for a frame of fire to count as its paint
const SWEEP_FOLLOWS: f32 = 10.0;
/// How far back the feet are kept by simulation frame, frames: over two of a Steel Eel's turns of asking ([`crate::rollout`]'s
/// `EEL_ASKS_EVERY`)
const FEET_BY_SIM: i32 = 30;
/// A wall's face is read from this far up its foot
const WALL_LOOK_FROM: f32 = 0.5;
/// And a Fish Stick's, read as it is: what is at its foot is what a squid goes up from
const COLUMN_LOOK_FROM: f32 = 0.2;
/// How far ahead a grate is looked for: the frames to stand up, at a squid's speed
const GRATE_LOOK: [f32; 3] = [0.7, 1.4, 2.1];
/// Something really on it means under this HP or this many coming within this far, and then these
/// wait: each walks to something big and stands there. What is not about to bite is shot on the way
const PRESSED_HP: i32 = 800;
/// Under [`PRESSED_HP`] it is trouble with a bite this many frames off, and under this always: a bite has
/// landed, for the enemy's ink stops at 600
const PRESSED_BITE: f32 = 60.0;
const PRESSED_BITTEN: i32 = 590;
const PRESSED_CROWD: usize = 3;
/// A bomb's throw takes its ink from the tank in one row, and an egg's throw changes what is held
const BOMB_TANK_FALL: f32 = 0.5;
const PRESSED_NEAR: f32 = 6.0;
/// Not a Flyfish's throw or its stand any more: its open launchers are three eggs and a salvo
/// saved, which the look weighs against the bites with the missiles its kill cancels, and a stand
/// away from a Chum or two is a throw
const PRESSED_WAITS: [Name; 12] = [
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
/// Something really on it: what walks into more of it waits, for a death ends the job and every egg to come ([`PRESSED_WAITS`]). The
/// enemy's ink is no trouble by itself: it takes HP down to 600 and no further
pub(crate) fn pressed(w: &World, fc: &Forecast, all: &mut [Proposal]) {
    let crowd = fc
        .chasers
        .iter()
        .filter(|c| flat(c.pos, w.pos()) < PRESSED_NEAR)
        .count();
    let bite_near = fc.next_bite().is_some_and(|c| c.t_bite < PRESSED_BITE);
    if (w.me.hp < PRESSED_HP && bite_near) || w.me.hp < PRESSED_BITTEN || crowd >= PRESSED_CROWD {
        for p in all.iter_mut().filter(|p| PRESSED_WAITS.contains(&p.name)) {
            p.layer = Layer::Idle;
            p.value = 0.0;
        }
    }
}

/// Frames from the wave's end under which only eggs count: an egg still carried at its end counts for nothing, and
/// nothing killed now brings any home (in the last seconds, banking eggs while fleeing beats a kill)
pub(crate) const EGGS_ONLY: i32 = 600;
/// Under a salvo a place this far off and more has the feet go there, where one nearer has them about to stop
const KEEP_GOING_LEAST: f32 = 3.0;
/// A roll: the least speed for one and the most of the turn's cosine
const ROLL_SPEED: f32 = 0.15;
const ROLL_COS: f32 = 0.34;
const ROLL_FRAMES: u64 = 46;
const ROLL_B: u64 = 8;
const ROLL_AGAIN: u64 = 60;
const ROLL_REACH: f32 = 8.0;
/// How many places along its way are looked at
const ROLL_LOOKS: u32 = 4;
/// How many places along a line are looked at against a rim
const RIM_LOOKS: u32 = 24;
/// A Chum that bites later than this is no target for feet on their way, and later than this no
/// shot from the ink kept for the next kill
const CHUM_WAITS: f32 = 60.0;
/// This many within this far is a crowd
const CHUM_CROWD: usize = 3;
const CHUM_CROWD_NEAR: f32 = 12.0;
/// A shockwave's reach in height, and how far off its line the feet jump: ahead of it for the
/// jump's first 8 frames at its 0.078 a frame, and past it
const WAVE_HIGH: f32 = 2.8;
const WAVE_AHEAD: f32 = 0.7;
const WAVE_PAST: f32 = 0.2;
/// A paint shot is judged by the counter this many frames on: at least this much more is new
/// ground; this many in a row without it and paint shots stop for this many frames
const PAINT_JUDGED: u64 = 28;
const PAINT_ROSE: u32 = 20;
const PAINT_DRY_SHOTS: u32 = 2;
const PAINT_REST: u64 = 120;
/// Frames more of fire a lob is given before it counts as doing nothing: it is that long in the air
const LOB_PATIENCE: u32 = 45;
/// How long our ink is taken to last in a Fish Stick's rain, frames
const PILLAR_RAIN_LASTS: u64 = 150;
/// Where the aim rests with nothing to look at: level (`gun::pitch_of(0)`), where what comes will be. Down is for
/// painting. The player's own rest a little under that they call a bad habit, nothing to learn from
pub(crate) const REST_PITCH: f32 = -0.07;
/// On the enemy's ink: how far along the way the shots go, and after how many frames still on it
/// the feet are stuck and it is a tap's turn
pub(crate) const WADE_AHEAD: f32 = 3.5;
const WADE_STUCK: u64 = 30;
/// A tap at the feet. The aim goes down at full rate, and turns back as ZR goes down: the shot
/// leaves 2 frames after ZR, and the aim goes on down for 4 after the gyro turns. From level that
/// is about 8 frames to ZR, ink 0.009
const FLICK_PITCH: f32 = -0.95;
const FLICK_SHOT: f32 = -0.85;
const FLICK_LEAD: f32 = 2.0;
/// How far the camera may be off the tap's way at a tap, degrees: it turns as it goes down, up to
/// 14 degrees a frame, and what the tap opens lies along the camera
const FLICK_YAW: f32 = 25.0;
/// As low as this a shot lands on the feet whichever way the camera is going: it does not wait for
/// the turn
const FLICK_ANY_WAY: f32 = -0.92;
/// How far ahead a tap's way has to be ground at the feet's height that takes ink, and how near
/// that height
const FLICK_GROUND: [f32; 2] = [0.8, 1.6];
const FLICK_LEVEL: f32 = 0.6;
/// Frames ZR is down, the most frames the aim gets to go down, and the frames before another
const FLICK_TAP: u64 = 2;
const FLICK_MOST: u64 = 22;
const FLICK_AGAIN: u64 = 8;
/// Frames after a tap that the feet go on as a squid, whatever their task wanted, and what bites
/// sooner than this comes first, and the least ink for one
const FLICK_FREE: u64 = 40;
const FLICK_BITE: f32 = 6.0;
const FLICK_INK: f32 = 0.04;
/// How near what comes the aim has to be, degrees, for the shots to go before a tap
const FLICK_AIM_NEAR: f32 = 15.0;
/// And the HP for the wait, and not so many coming that the feet have to be free
const FLICK_HURT: i32 = 600;
const FLICK_CROWD: usize = 2;
const FLICK_CROWD_NEAR: f32 = 6.0;
/// A step on the path this much up is a wall, and it is begun on from this near its foot
const UP_EDGE: f32 = 0.46;
/// A goal of the feet stands on the ground when that is this near its height, and a place is on its
/// level within this of it
const GOAL_ON_GROUND: f32 = 0.5;
const GOAL_LEVEL: f32 = 1.0;
const UP_SEE: f32 = 2.6;
/// How many steps of the path are looked along for one, and how near another's top is the same wall
const UP_LOOK: usize = 10;
const UP_SAME: f32 = 2.0;
/// And its top this near in height: the same wall's top, not one over or under it
const UP_SAME_LEVEL: f32 = 1.0;
/// And its foot this near: the same side of a Fish Stick
const UP_SIDE_SAME: f32 = 1.2;
/// Frames after a jump's end before another
const WALL_JUMP_AGAIN: u64 = 30;
/// Frames a task whose place has no way to it leaves the feet to the next
const NO_WAY_FOR: u64 = 60;
/// What a single shot paints, measured: a shot is one with no fire for this many frames before it
/// and none after until it is read; so many watched at once and kept, looked at so far round its
/// landing, read once the map's word there is this much newer, given up after so long. The forward
/// check's time is counted in steps of this, nanoseconds, up to so many: a present is 16.7 ms
const CHECK_STEP: u64 = 100_000;
const CHECK_STEPS: usize = 200;
/// How long a wall that did not go is left out of the ways, frames
const UP_FAILED_FOR: u64 = 1200;
/// A squid going this fast that is told to stop cancels its slide with a shot
const CANCEL_SPEED: f32 = 0.1;
/// The sub-weapon's cancel: frames of R alone before ZL comes back, at the least of both, and of ZL
/// after R lets go. Frames from one to the next, and after a shot, whose lock on the feet keeps the
/// stance off
const R_CANCEL_ZL: u64 = 8;
const R_CANCEL_BOTH: u64 = 3;
/// R let go before this many frames from the cancel's start throws the bomb, whatever else is down,
/// so it is held at least this long
const R_THROWS_BEFORE: u64 = 11;
const R_CANCEL_AFTER: u64 = 2;
const R_CANCEL_AGAIN: u64 = 45;
const R_CANCEL_AFTER_SHOT: u64 = 20;
/// Frames R is held at the most for the game to take ZL
const R_CANCEL_MOST: u64 = 60;
/// A pickup's cancel goes within this many frames of the egg flying to the hands
const PICKUP_CANCEL_WITHIN: u64 = 2;
/// The motions of a squid coming up as ZL lets go: at a pickup the cancel goes from them too, its R
/// as ZL lets go
const TO_HUMAN: [u16; 2] = [0xa5, 0xa6];
/// A main strafe's turn and the swim's part of it, frames A shot's strip: how near the feet's level
/// what it was fired at, and how far along it goes, units
const STRIP_LEVEL: f32 = 3.0;
const STRIP_REACH: f32 = 8.5;
/// The left stick's small moves while firing standing: how far off the target the aim is for them
/// to go its way, degrees, frames of each side else, how far ahead the ground is looked at, how far
/// off a dive's ring they keep, and how hard the stick is pushed
const NUDGE_AIM_OFF: f32 = 3.0;
const NUDGE_FRAMES: u64 = 20;
const NUDGE_LOOK: f32 = 1.0;
const NUDGE_KEEP: f32 = 0.5;
const NUDGE_PUSH: f32 = 0.35;
/// A turn back with the camera held: begun with the feet going 0.12 and more and the stick wanting
/// a way against theirs by this much along it, held while the way wanted stays within this cosine
/// of it, until they go that way at 0.12, for this many frames at most, and the point the camera
/// stays on, this far ahead along its way
const TURN_BACK_FROM: f32 = 0.06;
const TURN_BACK_DONE: f32 = 0.12;
const TURN_BACK_SAME: f32 = 0.7;
const TURN_BACK_MOST: u64 = 45;
const TURN_BACK_AHEAD: f32 = 10.0;
/// How many of a ring's places shot at are kept
const RING_SHOT_KEPT: usize = 128;
/// A jump at a ring: frames of B, and frames before another, its time in the air
const HOP_B: u64 = 8;
const RING_HOP_AGAIN: u64 = 36;
/// A shot passing this near ground that stands this much higher than the feet, a ledge's lip, is
/// taken by it
const SHOT_CLEARS: f32 = 0.5;
const LIP_ABOVE: f32 = 0.5;
/// How finely a lob's flight is looked along for what is in its way, units
const LOB_SAMPLE: f32 = 0.25;
/// How many answers of whether a shot gets there are kept before they are all let go
const LOBS_KEPT: usize = 400_000;
/// What the gun is on counts as this many frames of turning nearer than it is
const GUN_STAYS: f32 = 10.0;
/// Frames a look's gun target is kept through frames with no look of their own
const GUN_AIM_KEPT: u64 = 3;

/// How many frames on a look's shots begin, by the frame they begin at ([`Brain::gun_aim`]). Kept
/// through frames with no look, on a wall, what was to be fired at so many frames on is fired at
/// then: it had been held for as long as no look ran
fn fires_in(f: u64, from: Option<u64>) -> i32 {
    from.map_or(GUN_LATER, |from| (from as i64 - f as i64) as i32)
}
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
/// Frames a wall's ink is taken to last: the wave, for nothing took it off that was seen, and a
/// swim stopped by what did paints from there
pub(crate) const STRIP_LASTS: u64 = 6000;
/// Frames the log says why a wall was left
const WALL_NOTE_FOR: u64 = 120;
/// With no path to a place this near, the feet go straight at it, the steering keeping them on land
const NO_PATH_NEAR: f32 = 6.0;
/// A way the steering turned by more than this is told as steered ([`Decision::hands`]): its cosine, 10 degrees
const TURNED_COS: f32 = 0.985;

/// How often an Eel's trail is marked, frames, and how wide its ink is
const EEL_TRAIL_EVERY: u64 = 10;
const EEL_TRAIL_RADIUS: f32 = 2.0;
/// A missile this near the height of its landing place is about to land, and paints this far round
/// it
const MISSILE_DOWN: f32 = 2.0;
const MISSILE_INK: f32 = 3.5;
/// A refill from low goes on to this
pub const REFILL_TO: f32 = 0.5;
/// How far ahead the ground is painted on a walk
const PAINT_AHEAD: f32 = 5.0;
/// And on bare ground: time to swim what was painted. The player's thunder step, with a
/// Splattershot: one tap, ZR for 3 frames, and a swim as far as it goes, then again: 0.13 a frame
/// against a walk's 0.096
pub(crate) const THUNDER_REST: u64 = 6;
/// What a thunder step makes over bare ground
pub const THUNDER_WALK: f32 = 0.13;
/// A shot this far off counts as running on so many units past where it lands
const THUNDER_RUN_FROM: f32 = 5.0;
const THUNDER_RUNS: u32 = 3;
/// A thunder step: these frames of shots, what the next frames swim, and the tank that still allows
/// a tap, and how far ahead it goes, level enough to run on over the most ground. 3.9 units in 30
/// frames against 2.9 on foot, by the speeds measured, with shots that cost what the swim gives
/// back
pub const THUNDER_RUN_INK: f32 = 0.03;
pub(crate) const THUNDER_RUN_AHEAD: f32 = 6.5;
/// How far ahead the ground not being ours has a run tap for it
pub(crate) const THUNDER_TAP_AHEAD: f32 = 4.0;
/// How many units of the way ahead say whether it is one to swim, and how many of them being ours
/// starts a swim from ground that is not. A swim from a stop has made 1.5 units in 12 frames and
/// 2.7 in 18, against a walk's 1.15 and 1.73, at top speed by frame 10: the shortest worth starting
/// is about those 1.5 units
const SWIM_LOOK: usize = 5;
const SWIM_STARTS: usize = 3;
const SWIM_LEAST: f32 = 1.5;
/// Through a patch of the enemy's at speed a squid keeps going, with ours again this near: the
/// player's ZL stays down over 8 to 13 frames of it at 0.13 to 0.19
const SWIM_CROSSES: usize = 3;
pub(crate) const SWIM_CROSS_SPEED: f32 = 0.1;
/// As a squid on bare ground for this long is a memory that was wrong: on foot until it reads
/// something else
const SWIM_BARE_MOST: u64 = 10;
/// Where a shot meets a Steel Eel's driver going on along its way (`at`, the driver after so many
/// frames from now): the intercept of the shot's own flight by its law, `t =
/// flight_time_to(at(LINE_TO_SHOT + t))`, iterated [`INTERCEPT_ROUNDS`] times from the flight to
/// where it is now; the straight shot's pitch for each place, or a lob's given pitch (its own arc's
/// frames)
pub(crate) fn driver_intercept(
    feet: [f32; 3],
    at: impl Fn(f32) -> Option<[f32; 3]>,
    lob: Option<f32>,
) -> Option<[f32; 3]> {
    let mut point = at(LINE_TO_SHOT)?;
    for _ in 0..INTERCEPT_ROUNDS {
        let to = crate::geom::toward(feet, point);
        let pitch = lob.unwrap_or_else(|| gun::solve(feet, to, point).pitch.clamp(-1.0, 1.0));
        let launch = crate::shot::Launch::of(feet, [0.0; 3], [to[0], 0.0, to[1]], pitch);
        let t = crate::shot::flight_time_to(&launch, point)?;
        point = at(LINE_TO_SHOT + t)?;
    }
    Some(point)
}

/// The rounds of [`driver_intercept`]'s solve: the driver goes some 0.09 a frame, so each round's place moves less than the last's by the
/// flight's change
const INTERCEPT_ROUNDS: usize = 3;

/// Frames of a Steel Eel's driver's own way its velocity is taken over, for the hands' trigger on
/// it ([`Brain::driver_shot_rule`]): about a straight shot's flight
const DRIVER_WAY_FRAMES: f32 = 10.0;
/// In a fight the trigger stays down with the aim this near, on its way from one to the next: a
/// shot or two wide against a pause at each
pub(crate) const HOLD_AIM: f32 = 30.0;
pub(crate) const THUNDER_PAINT: u64 = 3;
/// And with ZL held through it, on the swim: a tap, the one shot leaving 9 to 10 frames after the press whatever its length, and its blot under the feet some 16 frames
/// from the press, when the next can come (the thunder step: a tap of a frame or two just ahead of the feet and to a side, a swim of one blot's length, and again; the player's 7 to 9 frames of ZR with ZL
/// held were a way painted whole and then swum, not this)
pub(crate) const THUNDER_PAINT_SWIMMING: u64 = 2;
pub(crate) const THUNDER_SHOT_LANDS: u64 = 16;
/// A shot on the swim lands where the feet are by then: at about the aim's -0.6, already there 20
/// frames before the press and going to -0.75 under it, ink under the feet some 14 frames on, the
/// speed back at 0.156 by frame 18. So how far along it lands, the least speed it is for, how near
/// the ink's end it goes, how long the aim gets to come to it and how near that is, degrees (a
/// level aim's shot goes over the feet), and how far its patch is taken to run
pub(crate) const THUNDER_SWIM_REACH: f32 = 0.6;
pub(crate) const SHOT_FROM_SPEED: f32 = 0.08;
pub(crate) const THUNDER_SWIM_AHEAD: f32 = 3.0;
pub(crate) const THUNDER_AIM_WAITS: u64 = 20;
pub(crate) const THUNDER_AIM_ON: f32 = 6.0;
const THUNDER_SWIM_RUNS: f32 = 1.5;
/// A free shot goes with the camera this near its point, degrees
pub(crate) const FREE_SHOT_ON: f32 = 25.0;
/// The half width of a Splattershot's strip of paint, its splash drops'
const SPLASH_HALF: f32 = 1.472;

/// How far off the way the camera may be for the run's tap, degrees: as far as the tap's strip of
/// paint, along the camera's bearing from the feet, still holds the way the swim goes until the
/// next tap, at the swim's pace over [`THUNDER_SHOT_LANDS`] frames. 32.8 for the Splattershot,
/// where the free shot's 25 held the run's taps back
pub(crate) fn thunder_cone() -> f32 {
    (SPLASH_HALF / (SWIM * THUNDER_SHOT_LANDS as f32))
        .min(1.0)
        .asin()
        .to_degrees()
}

/// Frames the feet are on its patch from then
const THUNDER_PATCH_LASTS: u64 = 14;
/// The aim nearly at its lowest, before the press and after it, when the shot leaves: 0.6 ahead is the gun's -0.89, and to the side
/// by this much, a side and then the other, so that the blots lie beside the way the feet swim
pub(crate) const THUNDER_SWIM_UNDER: f32 = 0.6;
const THUNDER_SIDE: f32 = 0.25;
/// The enemy's ink ahead: where along the way it is looked for (as far as a swim goes before a
/// tap's blot is down, 16 frames at 0.17), how far past its edge the tap is aimed, and how near its
/// edge the feet wait for the blot
const ENEMY_LOOKS: [f32; 6] = [0.5, 1.0, 1.5, 2.0, 2.5, 3.0];
const ENEMY_TAP_PAST: f32 = 0.5;
const ENEMY_WAIT_SHORT: f32 = 1.0;
/// The window of that tap: the aim gets this long to come onto its point, the camera held there at
/// the fastest turn, about the most a half turn takes
pub(crate) const ENEMY_TAP_MOST: u64 = 30;
/// What lands on the feet within this many frames leaves no time to wait at the enemy's ink for a tap: the most a tap's window and its blot
/// take
const EDGE_ZONE_SOON: f32 = (ENEMY_TAP_MOST + THUNDER_SHOT_LANDS) as f32;
/// The feet going along the edge out from under what lands keep this far off the shore ahead, as `Brain::steer`'s ways do: a bite's knock
/// there is the sea
const EDGE_SLIDE_SAFE: f32 = 3.0;
/// A swim jump over a gap of the path's: how far before its place the feet count as there, the
/// speed it takes, how long B is down, and when it is over whatever else. The same least for the
/// map's jumps and the mind's, `nav`
const JUMP_TAKES_OFF: f32 = 0.8;
pub(crate) const JUMP_SPEED_LEAST: f32 = crate::nav::JUMP_SPEED_LEAST;
/// Frames before a swim jump's takeoff a shot takes its speed in
const RUN_UP_SHOT: u64 = 12;
const JUMP_B: u64 = 16;
/// How much of the speed it takes has to be along its line: the stick steers it the rest in the air
pub(crate) const JUMP_GOING_ON: f32 = 0.7;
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
/// How far around the basket's middle its base stands, which the terrain does not have
const BASKET_BASE: f32 = 1.5;
/// HP lost at once that counts as a hit
const HIT_IS: i32 = 80;
/// Hits within these frames that mean something is wrong, and frames spent getting out
const HITS_WITHIN: u64 = 90;
const HITS_TO_ESCAPE: usize = 3;
const ESCAPE_FRAMES: u64 = 90;
/// Frames a line takes to show as a shot in the air: aim is led by this on top of the flight
pub(crate) const LINE_TO_SHOT: f32 = 3.0;

/// A ring shot led by the same flat step in a run and in the hands.
pub(crate) fn ring_feet(q: [f32; 3], v: [f32; 2]) -> [f32; 3] {
    crate::geom::along(q, [v[0], 0.0, v[1]], LINE_TO_SHOT)
}

/// Nearer the basket than this, flat, on foot, A banks the egg and costs no ink: A goes here, as
/// far off as it banks, and not up against the basket
pub const DEPOSIT_NEAR: f32 = 5.2;
/// Where the carry's way to the basket ends, short of [`DEPOSIT_NEAR`] by what a swim goes in the frames A takes to bank
pub const DEPOSIT_GOAL: f32 = 5.0;
/// How far under the basket's ring and over it the feet stand where A banks: the basket's bankable
/// area is a cylinder 3.5 under its origin to 3.25 over it, 4.5 round, the body 0.6 more, so on
/// Spawning Grounds from the ground under its step too, 2.6 under
pub const BANK_BELOW: f32 = 3.5;
pub const BANK_ABOVE: f32 = 3.0;

/// How near home the feet that bring something there stop, and so how far inside [`DEPOSIT_GOAL`]
/// home is: coming from anywhere, they stop where A banks
pub(crate) const HOME_ARRIVE: f32 = 1.0;

/// How far off the basket A banks, flat, by the height of the feet: from its own floor and up as
/// measured, [`DEPOSIT_NEAR`]; from under it, standing at the step's foot, only well inside the
/// area's 4.5 and the body's 0.6
pub fn bank_reach(y: f32, basket: [f32; 3]) -> f32 {
    if y >= basket[1] - BANK_FLOOR {
        DEPOSIT_NEAR
    } else {
        DEPOSIT_GOAL
    }
}
/// The basket's own floor, under its origin
const BANK_FLOOR: f32 = 1.5;

/// Whether the feet are on a height A banks from, by the basket's ring
pub fn bank_level(y: f32, basket: [f32; 3]) -> bool {
    y >= basket[1] - BANK_BELOW && y <= basket[1] + BANK_ABOVE
}
/// A press of A lasts this, and as long again before the next, frames
const A_PRESS: u64 = crate::hands::A_PRESS;

/// A combat move can bank an egg already in hand without giving up its aim or stick.
/// Keep a margin for input delay while running past the basket. A failed bank outside
/// the cylinder could otherwise throw the egg and spend the last of the tank.
pub(crate) fn pass_bank_at(w: &World, q: [f32; 3], f: u64) -> bool {
    w.held > 0 && !w.taking && pass_bank_window(w, q, f)
}

/// Test the press phase and basket after the caller has established possession.
pub(crate) fn pass_bank_window(w: &World, q: [f32; 3], f: u64) -> bool {
    if f % (2 * A_PRESS) >= A_PRESS {
        return false;
    }
    w.basket
        .is_some_and(|b| bank_level(q[1], b) && flat(q, b) <= 4.5)
}

impl Brain {
    /// The water's height, far under everything with no map
    pub(crate) fn sea_level(&self) -> f32 {
        self.nav.as_ref().map_or(f32::NEG_INFINITY, |n| n.water)
    }

    pub(crate) fn pass_bank_now(&self, w: &World) -> bool {
        pass_bank_at(w, w.pos(), w.f)
            && w.me.under_feet != walls::AIR
            && w.me.normal[1] >= 0.75
            && self.top_under(w.pos()).is_none()
    }
}

/// How long a throw holds the camera from wanting A at most: a press's turn, then the 8 to 13
/// frames until the egg leaves
const THROW_HOLDS: u64 = A_PRESS + 13;
/// B's frames in a jump's throw, from the A that starts it
const THROW_JUMP_B: u64 = 10;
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

/// A frame's costs of corners, by what asked and where
type Cornered = (u64, HashMap<(u32, i32, i32, i32), f32>);
/// A frame's answers of [`Brain::way_out`], by the cells asked for
type Escaped = (u64, HashMap<[i32; 6], Option<u32>>);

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
    /// A bomb's throw, which the gun never fires: its kill is the throw's, for the look to weigh (`tactics::flyfish`)
    pub bomb: bool,
    /// Where such a throw goes from and what comes after it, when that is not where the feet are or not the whole of it
    pub throw: Option<Throw>,
    /// An Eel's: where its tail goes on toward past where its head is now ([`crate::danger::EelNow::tail_toward`]), so the look's tail
    /// comes by the stand as the tactic's does; none, its body's points alone
    pub tail_toward: Option<[f32; 3]>,
}

/// A bomb's throw from a stand the feet go to, and the launchers it is one of (`tactics::flyfish`): the look has the feet go there, throw, and
/// throw at the other once the tank is back to a bomb's
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Throw {
    /// Where it is thrown from, and the frames the feet take to get there by the map's way: none for where they are
    pub from: [f32; 3],
    pub arrive: f32,
    /// The other launcher, thrown at from the same place after this one: none when it is not to come in this window
    pub second: Option<[f32; 3]>,
    /// The launchers still alive, of which a throw is a share of the kill
    pub cups: u8,
    /// Frames from now until a throw from wherever the feet are in a bomb's reach can go, but for
    /// the tank: the launchers low, the aim settled and R's hold. The mind throws from any such
    /// place once the tank allows, not only from `from`
    pub ready: f32,
    /// Frames from now until the release but for the aim: the launchers low, the tank, the way to
    /// where it is thrown from and R's hold
    pub due: f32,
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
            bomb: false,
            throw: None,
            tail_toward: None,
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
            bomb: false,
            throw: None,
            tail_toward: None,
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
    /// A and B together, then A in turns: an egg thrown from a swim's jump, which flies further
    AB,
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
    /// The bomb in the hands let go of by the sub-weapon's cancel, no throw: its aim too far off what it was for when its time ran out
    DropBomb,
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

/// Where a plain move of the look ahead's goes, which tells going on with it from changing to
/// another of its name: the same name along another way is as much a change of mind as another name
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
    /// Once at their place, on by the map's way to another, in the look ahead: from so many frames from now, in so many. The feet wait at a
    /// step's foot for an Eel's head and go up as it nears, which a move to the foot alone has the head bite there
    pub then_over: Option<([f32; 3], f32, f32)>,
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
    /// Its feet are a planner part's (`executor`'s), whose runs in the mind turn a squid at speed by the steering alone, with no roll: the
    /// drive's turns are the swim's and the cancel's, and never its roll
    pub turns_as_the_mind: bool,
    /// Its feet and hands are a planner part's, not a climb's (`executor`'s), and the inputs are
    /// what the mind's run of the part has: none of the drive's own chains that the mind has none
    /// of goes
    pub hands_as_the_mind: bool,
    /// Its feet cross the enemy's ink painting ahead as the part's mind does ([`crate::sequences::Gun::PaintAhead`]): the drive's way paint
    /// on the enemy's ink goes under the mind's hands, however long the feet are on it, and the way is not turned off it
    pub paints_ahead: bool,
    /// The way such a part itself goes, whatever the feet's steering makes of it at this present:
    /// the camera and the shots stay on it
    pub paint_way: Option<[f32; 2]>,
    /// The inputs the hands of [`crate::hands`] have for it, a planner part's: the drive sends
    /// these, its stick's way and ZL and ZR, and no button of its own
    pub exact: Option<crate::hands::Inputs>,
    /// The squid or the kid and the way of the plan's own run at this frame, over the drive's ZL
    /// and stick; the trigger stays the drive's, but not as a squid
    pub track: Option<crate::hands::Inputs>,
    /// The player's thunder step under a part, as the hands have it this present: its ZL and ZR,
    /// which the drive sends, and the point the camera is held down on
    pub thunder: Option<(crate::hands::Inputs, [f32; 3])>,
    /// Those inputs are the tap at the feet on the enemy's ink, not the thunder step
    pub feet_tap: bool,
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
            then_over: None,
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
            turns_as_the_mind: false,
            hands_as_the_mind: false,
            paints_ahead: false,
            paint_way: None,
            exact: None,
            track: None,
            thunder: None,
            feet_tap: false,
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
    /// The way the feet go on along through R's hold and the release, for a throw on the move; none for one standing
    pub way: Option<[f32; 2]>,
    /// How far off its aim the bomb's way may pass for the throw to do anything, a Maws's swallow: at `latest_f` an aim further off lets it
    /// go by a cancel, not a throw; none, it goes at `latest_f` whatever the aim
    pub within: Option<f32>,
    /// The mouth it is for, where that is not where the aim stays: a throw on the move
    pub cup: Option<[f32; 3]>,
}

/// A ring being painted, for the look ahead: its share now, its middle, frames to its dive, how far the shots come down from the feet,
/// and the Flipper's kill in eggs, which a share past the game's mark by the dive brings
#[derive(Clone, Copy, Debug)]
pub(crate) struct RingKill {
    pub share: f32,
    pub centre: [f32; 3],
    pub dive_in: f32,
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
    /// The frame it was first seen: ink laid before is none of it
    pub from: u64,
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
    /// Frames to it by the map's way, when it was made, and where the feet were then
    pub frames: f32,
    pub from: [f32; 3],
}

/// A planned way's ground shorter than this gives no pace of its own: it is taken at a walk
const WAY_SHORT: f32 = 1.0;

/// The frames a planned way still takes from where the feet are now, `gone` frames after it was
/// found to take `frames` from `from` to `to`: what the plan has left of them, and never fewer than
/// the ground left takes at the way's own pace (its ground over its frames, a walk's for a short
/// one, no faster than a squid's top)
pub(crate) fn way_left(frames: f32, gone: f32, from: [f32; 3], to: [f32; 3], now: [f32; 3]) -> f32 {
    let ground = flat(from, to);
    let pace = if ground < WAY_SHORT {
        WALK
    } else {
        (ground / frames.max(1.0)).min(SWIM_TOP)
    };
    (frames - gone).max(flat(now, to) / pace).max(1.0)
}

/// A stand up a step its head does not come up: the feet wait at its foot for the head, go up as it nears, and shoot the driver from the
/// top while the head goes round (`tactics::step_stand`)
#[derive(Clone, Debug)]
pub struct EelClimb {
    /// Where the driver is shot from
    pub top: [f32; 3],
    /// Where the feet wait for the head, where the head is when they go up, and where it turns to go round from there, which its tail
    /// goes on toward after it
    pub foot: [f32; 3],
    pub turn: [f32; 3],
    /// When it was made
    pub made_f: u64,
    /// Frames from then to when the head is near enough for the feet to go up, and the frames up
    pub climb_from: f32,
    pub climb: f32,
    /// Frames from then to when the driver comes in reach of the top, the kill begun: the feet up, or later, its tail waited for there
    pub shoot_at: f32,
    /// Frames of the kill and those the pass gives to it, the head's frames behind once up, and when the shots are done, from then
    pub kill: f32,
    pub shoots: f32,
    pub done: f32,
    /// The head's ground from the foot, by cell, frames from when the feet go up: where it goes once they are up
    pub round: Option<alloc::sync::Arc<Vec<f32>>>,
}

impl EelClimb {
    /// Whether its climb has begun at a frame, with the head so far off the feet, and has its kill still to come: its time to go up come, or
    /// the head as near as they go up at ([`crate::tactics::EEL_CLIMB_AT`])
    pub fn begun(&self, f: u64, head_off: f32) -> bool {
        let since = f.saturating_sub(self.made_f) as f32;
        (since >= self.climb_from || head_off <= crate::tactics::EEL_CLIMB_AT) && since < self.done
    }

    /// Frames its head has yet to go round to a cell `t` frames into a look begun at frame `f`: from when the climb began once it has (the
    /// head has been on its way round since), else from `at_foot`, the look's frame its head came to the foot; none where its way does not go
    pub fn round_left(&self, cell: usize, f: u64, t: f32, at_foot: Option<f32>) -> Option<f32> {
        let g = *self.round.as_ref()?.get(cell).filter(|g| g.is_finite())?;
        let begun = f.saturating_sub(self.made_f) as f32 - self.climb_from;
        if begun >= 0.0 {
            Some(g - begun - t)
        } else {
            at_foot.map(|t1| t1 + g - t)
        }
    }
}

/// One present's decision, what the log keeps and the line that goes out
#[derive(Clone, Debug, Default)]
pub struct Decision {
    /// The special's acknowledgment, retry, refusal or marker release on this present.
    pub(crate) special: Option<Box<serde_json::Value>>,
    /// On a swim jump
    pub swim_jump: bool,
    /// A shot on the swim has its trigger down
    pub thunder: bool,
    /// How far ahead on the way the ink map has the enemy's ink, while a tap at it is due
    pub enemy_edge: Option<f32>,
    /// A gap being gone to, in words
    pub leap: Option<String>,
    /// Backing along a swim jump's line for its run-up
    pub run_up: bool,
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
    /// With the trigger down, what the shot's arc meets first ([`BLOCKS`]), as the aim is now; nothing when it is not down
    pub blocked: &'static str,
    /// A tap at the feet: 1 the aim going down, 2 ZR down
    pub flick: u8,
    /// What a wall move on the way is at
    pub wall: Option<walls::Stage>,
    /// And how high its wall is, from its foot to its top, for a move to the top: none for a place
    /// held on the wall, which stops short of it
    pub wall_rise: Option<f32>,
    /// What is sent
    pub action: Action,
    /// The way the feet were asked to go, in the world, x and z; none to stand
    pub asked: Option<[f32; 2]>,
    /// What the winning look's gun went on, by its key, and whether it fires now ([`crate::rollout::GunSay::Foe`])
    pub gun_on: Option<((u16, u16), bool)>,
    /// Zones in force
    pub zones: usize,
    /// Points left on the path
    pub path_left: usize,
    /// Nothing moved and nothing fired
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
    /// Which of the drive's own chains set this present's inputs, beside the proposal's feet and the gun's shot as given: the enemy's ink's
    /// paint, tap and edge, the run's thunder step, a jump's run-up, a wall's chain, the inertia cancel, the stand's nudge, the camera held
    /// through a turn back, a shot held back that the mind's gun would have fired, and the like, in words (output only; `decisions.jsonl`'s
    /// `hands` while the planner is on, the measure of where the hands go off the mind's run of a part)
    pub hands: Vec<&'static str>,
}

std::thread_local! {
    /// While a decision's ranking is made again from new verdicts: the looks' kept answers dropped at
    /// each of the judge's steps ([`Brain::fresh_looks`])
    pub(crate) static FRESH_LOOKS: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// What the looks keep by places to a cell, each the answer worked out first there, and the lines and races of a decision with them, which
/// may have come from those: a way out ([`Brain::way_out`]), a cornering, a lob, a throw ([`Brain::apart`])
#[derive(Default)]
pub(crate) struct Looks {
    escaped: (u64, HashMap<[i32; 6], Option<u32>>),
    cornered: Cornered,
    lobs: HashMap<[i16; 7], bool>,
    throws: ThrowCells,
    lines_now: crate::navtable::FxMap<[u32; 7], bool>,
    stage_now: HashMap<[i32; 7], bool>,
    lobs_now: crate::navtable::FxMap<[i32; 6], Option<f32>>,
    races_now: HashMap<[u32; 12], Option<f32>>,
}

/// The place first asked for in each cell of half a unit, whose throws are the cell's, and the
/// basket it was asked for; and what they were asked for by, the basket and the Fish Sticks
type ThrowCells = (Vec<i16>, crate::navtable::FxMap<[i16; 3], [[f32; 3]; 2]>);

/// Whether an egg gets in, standing and going, by the bits of the place it is thrown from and the basket's
type ThrowsWorked = crate::navtable::FxMap<[[u32; 3]; 2], [Option<bool>; 2]>;

/// All inputs to a lob on this row's stage, including the gun's flight and any rim.
#[derive(PartialEq, Eq, Hash)]
struct LobKey {
    muzzle: [u32; 3],
    point: [u32; 3],
    radius: u32,
    flight: [u32; 3],
    rim: Option<[u32; 5]>,
}

/// The most lobs over a Fish Stick kept ([`Brain::column_lobs`]) before they are all forgotten
const COLUMN_LOBS_MOST: usize = 1 << 16;

/// The bot's mind between presents. Everything [`crate::tactics`] reads and only [`Brain::note`],
/// [`Brain::commit`] and the drive write.
pub struct Brain {
    /// The job's pouches and the actual releases for the next horizon.
    pub(crate) special: crate::special::hands::Live,
    /// The stage's ground
    pub nav: Option<Nav>,
    /// A ring's Help! signal: the button is down until this frame, and pressed again from this one
    pub(crate) help_until: u64,
    pub(crate) help_next: u64,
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
    /// The planner's sequence under way ([`crate::executor`]), how many it has made, what it has to say of them, and what its gun was on last
    pub(crate) plan_running: Option<crate::executor::Committed>,
    pub(crate) plan_n: u32,
    pub(crate) plan_json: Vec<serde_json::Value>,
    pub(crate) plan_gun_on: Option<u16>,
    /// What of the hands' own the present's inputs came of, in words, as the executor and the drive took them ([`Decision::hands`])
    pub(crate) hands_said: Vec<&'static str>,
    /// How many paths the drive has searched for itself ([`Brain::make_path`])
    paths_searched: u64,
    /// The threads that look ahead, in play
    pub(crate) ahead: Option<crate::executor::Ahead>,
    /// Places the executor found the feet stuck at and keeps out of ways, till a frame: the thread's map is its own, so they go with each ask
    pub(crate) plan_blocks: Vec<([f32; 3], u64)>,
    /// The action the drive sent last ([`Brain::sent`])
    pub(crate) last_sent: Option<crate::control::Sent>,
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
    /// The last few rows whose place moved, oldest first, for the speed the feet are carried at
    feet_trail: Vec<([f32; 3], u64)>,
    /// The feet by the game's simulation frame over the last [`FEET_BY_SIM`] of them, for what a Salmonid asked for where they were then
    /// ([`Brain::feet_at_sim`])
    pub(crate) feet_sim: Vec<(i32, [f32; 3])>,
    /// The point of the feet ([`crate::navtable::NavTable::chase_point`]), now and by the simulation frame as `feet_sim`
    pub(crate) chase_point: Option<[f32; 3]>,
    /// The feet on a Fish Stick's top or come off it through the air, as the chasers' point has them, and
    /// marked by it, the Eel then having no target ([`crate::navtable::NavTable::chase_point_law`])
    pub(crate) body_marked: bool,
    pub(crate) feet_marked: bool,
    pub(crate) marked_sim: Vec<(i32, [f32; 3])>,
    /// Route: the chasers' point as the lessers go for it, by its branches with the airborne hold
    /// ([`crate::navtable::NavTable::chase_point_held`]), whether it marks the feet, and the feet on a
    /// moving body as it has them
    pub(crate) les_reg: Option<[f32; 3]>,
    /// Estimate of the last serviced dynamic request, by record and activation.
    pub(crate) les_asks: Vec<((u16, u16), i32, [f32; 3])>,
    pub(crate) les_marked: bool,
    pub(crate) les_body: bool,
    /// The Stingers' towers' sway and the player's locator, for their salvos ([`crate::beam`])
    pub(crate) towers: crate::beam::Towers,
    pub(crate) moved: [f32; 2],
    /// The shot fired last at something, and where that was then
    pub(crate) last_shot: Option<(Shot, [f32; 3])>,
    /// The frame of that shot
    pub(crate) last_shot_f: u64,
    /// Eggs lying to be got when last looked
    lying_seen: usize,
    /// Where the basket the stage's grid has as a solid is
    basket_solid: Option<[f32; 3]>,
    /// And the Fish Sticks' columns the grid has as solids now
    pub(crate) posts_solid: Vec<[f32; 3]>,
    /// Exact axes for the feet. Shot-grid solids are quantized separately.
    pub(crate) posts_feet: Vec<crate::rollout::bodies::Post>,
    /// What is being finished, and since when
    finishing: Option<((u16, u16), u64)>,
    /// The way the stick asked for last
    pub(crate) asked: Option<[f32; 2]>,
    pub(crate) knocked_until: u64,
    /// The first frame the feet can have been in the air since they last stood or swam on something
    pub(crate) air_from: u64,
    /// When the last such bite was, and what its knock carries the feet by at the newest row beside their own velocity: its way and its pace
    /// a frame ([`Brain::blown_now`])
    pub(crate) knocked_from: u64,
    pub(crate) blown: Option<([f32; 2], f32)>,
    /// The direction [`crate::tactics`]'s guard last chose
    pub guard_dir: [f32; 2],
    pub(crate) path: Vec<[f32; 3]>,
    pub(crate) path_goal: Option<Feet>,
    path_f: u64,
    moved_from: ([f32; 3], u64),
    stuck_count: u32,
    pub(crate) jump_until: u64,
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
    /// Where Fish Sticks on their way come down ([`crate::tactics::landing_of`]) alone: the mind's
    /// ground has their tops too, for a plan made before one is down that goes up it once it is
    /// ([`crate::sequences::Enumerator`])
    pub(crate) pillars_coming: Vec<[f32; 3]>,
    /// Places there are to be, as the map has them, for the look ahead to weigh, and when they were looked for
    pub(crate) places: Vec<crate::stands::Place>,
    pub(crate) places_f: u64,
    /// Where the feet were when they were looked for: their frames are the flood's from there ([`Brain::frames_from_here`])
    pub(crate) places_from: [f32; 3],
    /// Every place near the feet on a lattice, by the same flood, for the look ahead to rank cheaply and weigh the best of
    pub(crate) points: Vec<crate::stands::Place>,
    /// Each move's sum as read over the last frames, and the frame of its last reading
    pub(crate) sums: std::cell::RefCell<HashMap<crate::rollout::SumKey, (f32, u64)>>,
    /// The plan the feet hold to till its first stage ends, news comes or the world is off it, and
    /// why the last one ended, with the counts of each reason
    pub(crate) committed: std::cell::RefCell<Option<crate::rollout::Committed>>,
    /// This frame's answers of [`Brain::eel_cornered`], by the place's node, where its head is to a quarter unit and the look's frame: the
    /// plans of a frame end at the same places over and over
    pub(crate) cornered: std::cell::RefCell<Cornered>,
    /// This frame's answers of [`Brain::way_out`], by the end place's and its head's cells, the look's frame and the HP left
    pub(crate) escaped: std::cell::RefCell<Escaped>,
    /// And the feet's pace on each cell of the ground its ways on cross, this frame, by the cell (NaN not asked yet)
    pub(crate) paces: std::cell::RefCell<(u64, Vec<f32>)>,
    /// The frame the gun last fired on
    pub(crate) firing_at: Option<u64>,
    /// With the feet on a Fish Stick's top, the lessers under them and the frame each came to stand there: they come up by a clock
    pub(crate) under_since: Vec<((u16, u16), u64)>,
    /// Each lesser in its attack and the side the feet were on as the rows first had it there, its
    /// clip's: true on its left
    pub(crate) attack_sides: Vec<((u16, u16), bool)>,
    /// A roll's arc lasts until this frame, its B until this one, and there is none before this one
    pub(crate) roll_until: u64,
    roll_b_until: u64,
    roll_next: u64,
    /// Rolls so far, for the log
    pub rolls: u32,
    /// Walls whose ink is on them, for going up them again without painting
    pub strips: Vec<WallMove>,
    /// The walls whose strips the hands painted and keep, as the mind's runs begin with them: the
    /// drive's own ([`Brain::tell_strips`]), the planner thread's as told
    /// ([`crate::planner::Planner::strips`])
    pub kept_strips: Vec<walls::Up>,
    /// A wall whose strip alone the hands ask painted from its foot, and the frame they asked
    pub walls_left: Vec<([f32; 3], u64)>,
    /// What the last wall given up said, and when
    wall_note: Option<(u64, String)>,
    /// Where the feet have been at rest, and since when ([`Brain::rested`])
    rest: Option<([f32; 3], u64)>,
    /// When the last bomb went
    pub bomb_f: u64,
    /// Where it was aimed
    pub(crate) bomb_aim: [f32; 3],
    /// A bomb in hand
    pub bomb: Option<Bomb>,
    /// A part's throw as its mind has it this present: the camera's point and pitch, the mouth, and whether R may go down now
    pub(crate) lob: Option<([f32; 3], f32, [f32; 3], bool)>,
    /// A bomb just released, until the frame its aim no longer counts
    pub bomb_going: Option<(Bomb, u64)>,
    /// The tank ran low, and a refill is on until it has enough to work with
    pub refilling: bool,
    pub(crate) way_paint_until: u64,
    /// A shot on the swim has its trigger down, or has had
    pub(crate) way_pressed: bool,
    pub(crate) way_rest_until: u64,
    /// The player's thunder step under a part ([`crate::hands::Kept`]'s `step_until`, `step_next`, `step_side`), as the hands left it
    pub(crate) step_until: u64,
    pub(crate) step_next: u64,
    pub(crate) step_side: f32,
    /// The tap at the feet on the enemy's ink under a part ([`crate::hands::Kept`]'s `feet_wanted`, `feet_until`, `feet_next`), as the
    /// hands left it ([`crate::hands::feet_tap`])
    pub(crate) feet_wanted: Option<u64>,
    pub(crate) feet_until: u64,
    pub(crate) feet_next: u64,
    pub(crate) way_reach: f32,
    /// To which side of the way a shot on the swim goes, units
    way_side: f32,
    /// The tap on the way goes straight ahead, onto the enemy's ink there, and not to the thunder's side
    tap_straight: bool,
    /// A tap at the enemy's ink ahead, its edge this far on: the feet wait short of it until this frame, when its blot is down
    enemy_tap_until: u64,
    enemy_edge: Option<f32>,
    /// That tap's trigger has gone down: from then the wait is only for its blot
    edge_pressed: bool,
    /// Where each tactic stands while it works, so that it does not dither
    pub stands: HashMap<Name, [f32; 3]>,
    /// The Flyfish's stand as the map gets the feet there: the place, its frames from where they were, and when (`stands::plan_stands`)
    pub(crate) flyfish_way: Option<([f32; 3], f32, u64, [f32; 3])>,
    /// When [`Self::stands`] was last looked at
    pub(crate) stands_made: u64,
    /// Where an Eel is being led, as last planned, and when
    pub eel_plan: Option<EelPlan>,
    /// The best stand for an Eel's tail there is, whatever the plan above goes for: a candidate of its own for the sum
    pub eel_stand: Option<EelPlan>,
    /// The last flood's points an Eel's driver is won from, and the best margin of its kill over its head, frames
    pub eel_race: Option<(u32, f32)>,
    /// What the winning look's gun went on, the frame it was last on it, and the frame its shots begin, where the look says: the target the
    /// camera turns to, which the next frame's looks keep while it can be hit ([`crate::rollout`]'s `gun_pick`)
    pub(crate) gun_aim: Option<((u16, u16), u64, Option<u64>)>,
    /// An Eel's head's frames to each cell of the grid by its own ground, when that was made: what the look ahead's head goes by
    pub eel_ground: Option<(alloc::sync::Arc<Vec<f32>>, u64)>,
    /// The cell its ground was spread from, where the head was then: what the grid's eight ways add to a straight way is reckoned from it
    pub eel_ground_from: Option<usize>,
    /// A stand up a step from its foot, the head going round
    pub eel_climb: Option<EelClimb>,
    /// The Steel Eel's head and body boxes as this present's forecast has them, and its key, for
    /// the hands' line and trigger: empty without an Eel
    eel_solids: Vec<crate::shot::Solid>,
    eel_key: Option<(u16, u16)>,
    /// Frames to the plan's first task's place from each cell of the grid, by the ways the feet go and the ground's speeds, the place, and when
    /// made: how soon a move's end gets there, the same way for every move
    pub plan_ground: Option<(alloc::sync::Arc<Vec<f32>>, [f32; 3], u64)>,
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
    /// What [`crate::stands::fish_in_reach`] said of each place, to the bit, for the Fish Stick's
    /// axis and the weapon it was said for: the search for the stand asks it of every place the
    /// flood gets to, the same places frame after frame, and with no stand found it searches again
    /// each frame
    pub(crate) fish_reach: HashMap<[u32; 3], Option<f32>>,
    /// The Fish Stick's axis and the weapon `fish_reach` was said for
    pub(crate) fish_reach_for: Option<([f32; 3], gun::Weapon)>,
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
    /// When the tank last fell by a bomb's ink in one row with the eggs in hand the same: a bomb thrown, whose lock holds the refill
    /// ([`crate::rollout::BOMB_INK_LOCK`])
    pub(crate) bomb_ink_f: Option<u64>,
    /// Eggs held as [`Brain::note`] last saw them
    held_noted: i16,
    /// The way the feet have wished of late, its length how steadily
    pub(crate) way_of_late: [f32; 2],
    /// A turn back being made with the camera held: the way turned to, and the frame it began
    turn_back: Option<([f32; 2], u64)>,
    /// What the gun was on at the last present
    gun_foe: Option<(u16, u16)>,
    /// Whether the feet were on the enemy's ink at the last present, no hop before this frame, and hops so far
    was_on_enemy: bool,
    /// Between the stop of a sweep's burst and its next: the tank filling (see [`crate::tactics`]'s `paint_ground`)
    pub(crate) paint_filling: bool,
    /// A swim jump in the air, where to
    pub(crate) swim_jump: Option<SwimJump>,
    /// When the last jump of a part's own ([`crate::sequences::Act::Leap`]) began
    pub(crate) leap_f: Option<u64>,
    /// Since when no place for a column's paint has been found, and when it was last looked for
    pub(crate) no_plan_since: Option<u64>,
    pub(crate) no_plan_tried: u64,
    /// No jump at a ring before this frame
    pub(crate) ring_hop_next: u64,
    /// For how many frames from now a ring's paint has the gun, whatever the feet do: the look ahead's moves go firing
    pub(crate) ring_held_for: f32,
    /// A ring being painted, as the look ahead counts its kill: see [`RingKill`]
    pub(crate) ring_kill: Option<RingKill>,
    /// What walks after the feet from off their level, by record, and the frames its ground way to them takes over a straight line
    pub(crate) walk_rounds: Vec<(u16, f32)>,
    /// Since when the feet have been on bare ground, 0 when they are not
    bare_from: u64,
    /// Going back along a jump's line for its run-up, until when, and how many times for this one
    jump_back_until: u64,
    jump_tries: u32,
    /// When the feet came onto the enemy's ink, and whether as a squid at speed
    pub(crate) enemy_since: u64,
    pub(crate) enemy_fast: bool,
    pub(crate) enemy_seen: Option<(u64, bool)>,
    /// How many missiles' zones held the feet at the row before
    pub(crate) missiles_on_feet: usize,
    /// Whether a shot gets over the stage from feet to a point, by their places to a half unit ([`Brain::shot_line`])
    lobs: std::cell::RefCell<HashMap<[i16; 7], bool>>,
    /// What [`Brain::shot_line`] said this decision with no rim, by its feet, point and width to
    /// the bit: the looks of the moves ask the same lines over and over (of a hazard-100 job's 3.2
    /// million, 21% were new to the decision), and a Fish Stick's lob is searched each time
    pub(crate) lines_now: std::cell::RefCell<crate::navtable::FxMap<[u32; 7], bool>>,
    /// Fresh looks still make their own rounded line decisions, but often ask for identical flights
    /// through the same stage.
    flights: core::cell::RefCell<crate::navtable::FxMap<LobKey, Option<f32>>>,
    /// The lob over a Fish Stick in a line ([`Brain::shot_line`]'s `lob_over` where a column stands
    /// in it, no rim), by its feet, point, width and the weapon held to the bit: a pure answer of
    /// the stage's, kept across the looks' forgetting ([`Brain::fresh_looks`]), since no answer of
    /// another ask goes into it
    pub(crate) column_lobs: std::cell::RefCell<crate::navtable::FxMap<[u32; 11], bool>>,
    /// The modelled shots' stage this decision: whether the stage stops a shot from feet at a place (to a quarter unit) before where it
    /// meets its body (likewise), for the look's shots, of which most go from a few places at a few ([`crate::rollout`]'s `fired_shot`)
    pub(crate) stage_now: std::cell::RefCell<HashMap<[i32; 7], bool>>,
    /// The lob the drive would take over what the straight arc does not clear, from feet to a point by their quarter units, none where the
    /// arc is clear or no lob is found: this decision's, as `stage_now`
    pub(crate) lobs_now: std::cell::RefCell<crate::navtable::FxMap<[i32; 6], Option<f32>>>,
    /// When each lesser gets to the feet at a place in the race after a look ([`crate::rollout`]'s `race_after`), by all it is worked out
    /// from, to the bit, this decision: the game's way to the feet is a search over the mesh, and the looks end with the same lessers at the
    /// same places (of a hazard-100 job's 1.3 million, 53% new to the decision)
    pub(crate) races_now: std::cell::RefCell<HashMap<[u32; 12], Option<f32>>>,
    /// The Stingers' salvos this row's looks asked for, by their horizon ([`Brain::salvos_for`]): a decision's judges each ask for them.
    /// Forgotten with each row, as `lines_now`
    pub(crate) salvos_now: std::cell::RefCell<Vec<crate::rollout::KeptSalvos>>,
    /// Whether a throw from a place gets an egg into the basket, standing and going at a swim's
    /// speed, by the place to a half unit, for the basket and Fish Sticks of the key it was found
    /// for
    pub(crate) throws: std::cell::RefCell<ThrowCells>,
    /// What the throws of those places come to, standing and going where asked for, with the Fish Sticks they were worked out round: the same
    /// at each push from a place, on this row's stage
    pub(crate) throws_worked: std::cell::RefCell<(Vec<[f32; 3]>, ThrowsWorked)>,
    /// Who holds a place at a frame of a run by the paint landed in it, and the step paint's
    /// targets of our own there, within a push
    pub(crate) grounds_now: std::cell::RefCell<
        crate::recent::Recent<6, (crate::paint::Owner, Option<crate::paint::Owner>)>,
    >,
    pub(crate) squares_now: std::cell::RefCell<crate::recent::Recent<4, Option<(f32, f32)>>>,
    /// The way a roll under way was begun
    pub(crate) roll_dir: [f32; 2],
    /// A sub-weapon cancel under way, and none before this frame
    r_cancel: Option<RCancel>,
    /// Eggs held the frame before, and the frame one was last taken
    held_was: i16,
    picked_f: u64,
    r_cancel_next: u64,
    /// The last frame ZR was down
    zr_f: u64,
    /// Whether the feet were a squid's at the last present, or still sliding from it
    pub(crate) was_swimming: bool,
    /// A throw under way: till when it holds the camera, what on and at what pitch
    pub(crate) throw_under_way: Option<(u64, [f32; 3], Option<f32>)>,
    /// When bosses are due
    pub spawns: crate::schedule::Spawns,
    /// When each boss of this wave was first seen alive, frames from GO
    bosses_came: Vec<((u16, u16), i32)>,
    /// How many presents the aim has held still, and where it was at the last
    pub(crate) aim_still: u32,
    last_aim: f32,
    last_forward: [f32; 2],
    /// Steps onto a new cell by what the ink map said of it (ours, neither, the enemy's) and what the feet read
    /// there, in that order
    pub map_vs_feet: [[u32; 3]; 3],
    /// The cell the feet were on
    last_cell: (i32, i32),
    /// Frames with the trigger down by what their arc met first ([`BLOCKS`]), all of them and a ring's paint
    pub shots_blocked: [[u32; BLOCKS.len()]; 2],
    /// Ink spent over the job, in tanks: what the feet can't refill reads as use
    pub ink_spent: f32,
    /// The golden eggs falling from where they dropped, by their key, and the row each was first
    /// seen falling at
    pub(crate) egg_drops: Vec<((u16, u16), u64)>,
}

impl Brain {
    /// A mind with this stage's ground, if known
    pub fn new(nav: Option<Nav>) -> Self {
        Self {
            nav,
            special: Default::default(),
            help_until: 0,
            help_next: 0,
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
            plan_running: None,
            plan_n: 0,
            plan_json: Vec::new(),
            plan_gun_on: None,
            hands_said: Vec::new(),
            paths_searched: 0,
            ahead: None,
            plan_blocks: Vec::new(),
            last_sent: None,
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
            feet_trail: Vec::new(),
            feet_sim: Vec::new(),
            chase_point: None,
            body_marked: false,
            feet_marked: false,
            les_reg: None,
            les_asks: Vec::new(),
            les_marked: false,
            les_body: false,
            marked_sim: Vec::new(),
            towers: Default::default(),
            moved: [0.0, 0.0],
            last_shot: None,
            last_shot_f: 0,
            lying_seen: 0,
            posts_solid: Vec::new(),
            posts_feet: Vec::new(),
            basket_solid: None,
            finishing: None,
            asked: None,
            knocked_until: 0,
            air_from: 0,
            knocked_from: 0,
            blown: None,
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
            camera: control::CameraLaw::hearing(true),
            fire_logs: HashMap::new(),
            first_f: None,
            flyfish_states: HashMap::new(),
            last_hp: 1000,
            hits: Vec::new(),
            escape_until: 0,
            pillars: Vec::new(),
            pillars_coming: Vec::new(),
            places: Vec::new(),
            places_f: 0,
            places_from: [0.0; 3],
            points: Vec::new(),
            sums: Default::default(),
            committed: Default::default(),
            cornered: Default::default(),
            escaped: Default::default(),
            paces: Default::default(),
            firing_at: None,
            under_since: Vec::new(),
            attack_sides: Vec::new(),
            roll_until: 0,
            roll_b_until: 0,
            roll_next: 0,
            rolls: 0,
            strips: Vec::new(),
            kept_strips: Vec::new(),
            walls_left: Vec::new(),
            wall_note: None,
            rest: None,
            bomb_f: 0,
            bomb_aim: [f32::NAN; 3],
            bomb: None,
            lob: None,
            bomb_going: None,
            refilling: false,
            way_paint_until: 0,
            way_pressed: false,
            way_rest_until: 0,
            step_until: 0,
            step_next: 0,
            step_side: 0.0,
            feet_wanted: None,
            feet_until: 0,
            feet_next: 0,
            way_reach: PAINT_AHEAD,
            way_side: THUNDER_SIDE,
            tap_straight: false,
            enemy_tap_until: 0,
            enemy_edge: None,
            edge_pressed: false,
            stands: HashMap::new(),
            flyfish_way: None,
            stands_made: 0,
            eel_plan: None,
            eel_stand: None,
            eel_race: None,
            gun_aim: None,
            eel_ground: None,
            eel_ground_from: None,
            eel_climb: None,
            eel_solids: Vec::new(),
            eel_key: None,
            plan_ground: None,
            column_plan: None,
            no_way: Vec::new(),
            rear_plan: None,
            front_stand: None,
            steel_stand: None,
            fish_stand: None,
            fish_reach: HashMap::new(),
            fish_reach_for: None,
            stands_failed: Vec::new(),
            flick: None,
            flick_next: 0,
            freed_until: 0,
            wall: None,
            ring_landed: None,
            last_ink: f32::NAN,
            bomb_ink_f: None,
            held_noted: 0,
            way_of_late: [0.0, 0.0],
            turn_back: None,
            gun_foe: None,
            was_on_enemy: false,
            paint_filling: false,
            swim_jump: None,
            leap_f: None,
            no_plan_since: None,
            no_plan_tried: 0,
            ring_hop_next: 0,
            ring_held_for: 0.0,
            ring_kill: None,
            walk_rounds: Vec::new(),
            bare_from: 0,
            jump_back_until: 0,
            jump_tries: 0,
            enemy_since: 0,
            enemy_fast: false,
            enemy_seen: None,
            missiles_on_feet: 0,
            lobs: Default::default(),
            lines_now: Default::default(),
            flights: Default::default(),
            column_lobs: Default::default(),
            stage_now: Default::default(),
            lobs_now: Default::default(),
            races_now: Default::default(),
            salvos_now: Default::default(),
            throws: Default::default(),
            throws_worked: Default::default(),
            grounds_now: Default::default(),
            squares_now: Default::default(),
            roll_dir: [0.0, 0.0],
            map_vs_feet: [[0; 3]; 3],
            last_cell: (i32::MAX, i32::MAX),
            shots_blocked: [[0; BLOCKS.len()]; 2],
            r_cancel: None,
            held_was: 0,
            picked_f: 0,
            r_cancel_next: 0,
            zr_f: 0,
            was_swimming: false,
            throw_under_way: None,
            spawns: Default::default(),
            bosses_came: Vec::new(),
            aim_still: 0,
            last_aim: 0.0,
            last_forward: [1.0, 0.0],
            ink_spent: 0.0,
            egg_drops: Vec::new(),
        }
    }

    /// The basket, which the height map does not have, as a solid to shots and nothing else, where
    /// it is at this tide
    ///
    /// And each Fish Stick's column that stands, for as long as it does: its fish dead, the game
    /// keeps it with the eggs on it
    pub fn see_basket(&mut self, w: &World) {
        let posts = self.posts_standing(w);
        if (self.basket_solid != w.basket || self.posts_solid != posts)
            && let Some(nav) = self.nav.as_mut()
        {
            self.flights.get_mut().clear();
            self.throws_worked.get_mut().1.clear();
            nav.grid.clear_solids();
            if let Some(b) = w.basket {
                let foot = nav.grid.ground(b[0], b[1], b[2]).unwrap_or(b[1] - 1.0);
                nav.grid.add_solid(b, BASKET_WIDE, foot, b[1] + BASKET_HIGH);
            }
            for p in &posts {
                nav.grid.add_solid(
                    *p,
                    crate::fishlaw::POST_ROUND,
                    p[1],
                    p[1] + crate::fishlaw::POST_TALL,
                );
            }
            self.basket_solid = w.basket;
            self.posts_solid = posts;
        }
    }

    /// Where a row's Fish Sticks stand, down on the ground ([`Brain::see_basket`]); none without its switch
    fn posts_standing(&mut self, w: &World) -> Vec<[f32; 3]> {
        // Keep the shot grid independent of the foot model. Only the
        // latter has to distinguish Land and planted Die from approach.
        self.posts_feet.clear();
        self.posts_feet.extend(w.foes.iter().filter_map(|s| {
            crate::rollout::bodies::Post::standing(s, |p| {
                self.nav.as_ref()?.grid.ground(p[0], p[1] + 0.6, p[2])
            })
        }));
        let Some(nav) = self.nav.as_ref() else {
            return Vec::new();
        };
        w.foes
            .iter()
            .filter(|s| s.raw.kind == crate::world::KIND_PILLAR)
            .map(|s| s.raw.position)
            .filter(|p| {
                nav.grid
                    .ground(p[0], p[1] + 0.6, p[2])
                    .is_some_and(|g| (g - p[1]).abs() < 0.6)
            })
            .map(|p| p.map(|x| (x * 8.0).round() / 8.0))
            .collect()
    }

    /// Decide this present. Where the feet were at a simulation frame, as the rows had them: the
    /// last row at or before it within [`FEET_BY_SIM`]
    pub(crate) fn feet_at_sim(&self, sim: i32) -> Option<[f32; 3]> {
        self.feet_sim
            .iter()
            .rev()
            .find(|(s, _)| *s <= sim)
            .map(|(_, p)| *p)
    }

    /// The action the drive sent at a present (a replay gives the one the job sent): the next present's decision has it as the last
    /// ([`Brain::last_sent`])
    pub fn sent(&mut self, sent: crate::control::Sent) {
        self.last_sent = Some(sent);
    }

    /// A present's decision, which goes out: the camera law hears its line
    pub fn decide(&mut self, w: &World) -> Decision {
        // The lines on their way at this row, for the looks made from it
        self.camera.at_tick(w.me.tick);
        let turning = self.camera.came(w.df, w.now_s, w.me.aim_pitch);
        if turning.is_some() && w.turning.is_none() {
            return self.decide(&World {
                turning,
                ..w.clone()
            });
        }
        // With devices still to throw the feet are the program's and the camera is not
        let camera = self.special.current.is_some().then(|| self.camera.clone());
        let mut d = self.decide_present(w);
        if let Some(camera) = camera.filter(|_| self.special.aiming(w.f)) {
            self.camera = camera;
            d = self.throw_special(w, d);
        }
        d.action.gyro = self.camera.upright(d.action.gyro);
        if self.camera.hears {
            self.camera
                .heard(d.action.gyro, w.me.aim_pitch, w.df, w.now_s);
        }
        d
    }

    fn decide_present(&mut self, w: &World) -> Decision {
        self.hands_said.clear();
        // The planner's: off, none of it is looked at
        let noted = if self.plannable(w) {
            let decision = self.decide_by_plan(w);
            // A part may have ended, or another plan begun, on any of the ways out of the drive.
            match decision {
                Ok(d) => {
                    return d;
                }
                // It leaves the present to the brain, which has noted it
                Err(fc) => Some(*fc),
            }
        } else {
            None
        };
        // Where no plan holds, the brain's own present
        self.decide_own(w, noted)
    }

    /// A present of the special's click. Its camera uses the drive's history, its presses and stick are
    /// independent of the gun, the ink taps and the inertia cancel.
    pub(crate) fn press_special(&mut self, w: &World) -> Decision {
        let d = self.special.press(w, &mut self.camera);
        self.special_went(d)
    }

    /// A present's decision with the special's devices thrown beside it ([`crate::special::hands::Live::throw`])
    pub(crate) fn throw_special(&mut self, w: &World, d: Decision) -> Decision {
        let d = self.special.throw(w, &mut self.camera, d);
        self.special_went(d)
    }

    fn special_went(&mut self, d: Decision) -> Decision {
        self.r_cancel = None;
        self.was_swimming = false;
        self.throw_under_way = None;
        self.asked = d.asked;
        if let Some(line) = d.special.as_deref() {
            self.plan_json.push(line.clone());
            if self.special.current.is_none() {
                // The continuation assumed a refill and three strikes. Ask again from the row.
                self.plan_running = None;
            }
        }
        d
    }

    /// The brain's own decision of a present, `noted` the forecast where the planner's executor has noted it already
    fn decide_own(&mut self, w: &World, noted: Option<Forecast>) -> Decision {
        let fc = match noted {
            Some(fc) => {
                self.prepare_plans(w, &fc);
                fc
            }
            None => self.prepare(w),
        };
        let proposals = self.proposals(w, &fc);
        let choice = self.arbitrate(w, &fc, proposals);
        self.drive(w, &fc, choice)
    }

    /// Everything a decision has before the proposals: what the world says of this present, the
    /// forecast, the plans of where things are done from. The planner's decision begins here too
    pub(crate) fn prepare(&mut self, w: &World) -> Forecast {
        let fc = self.prepare_note(w);
        self.prepare_plans(w, &fc);
        fc
    }

    /// What the decisions' plans of places are made of, as [`Brain::prepare`] has them: where an Eel's driver is won from, columns and stands,
    /// the map's places and the schedule
    pub(crate) fn prepare_plans(&mut self, w: &World, fc: &Forecast) {
        self.plan_eel(w, fc);
        self.plan_column(w, fc);
        self.plan_fish_stand(w, fc);
        self.plan_rear(w, fc);
        self.plan_steel(w, fc);
        self.plan_stands(w, fc);
        self.plan_places(w, fc);
        self.plan_schedule(w);
        self.paint_filling = self.paint_filling_now(w);
    }

    /// The first half of [`Brain::prepare`]: what the world says of this present noted and what comes forecast
    pub(crate) fn prepare_note(&mut self, w: &World) -> Forecast {
        // An egg more lying is a thing new, not noise: the sums of the frames before knew nothing
        // of it
        let lying = w
            .eggs
            .iter()
            .filter(|e| crate::world::egg_to_get(e))
            .count();
        if lying > self.lying_seen {
            self.forget_sums();
        }
        self.lying_seen = lying;
        self.see_basket(w);
        gun::hold_weapon(w.me.main);
        // The golden eggs falling, from the row each was first seen falling at
        {
            let falling =
                |e: &gameplay_data::state::Entity| e.state == crate::rollout::EGG_DROPPING;
            self.egg_drops.retain(|(k, _)| {
                w.eggs
                    .iter()
                    .any(|e| falling(e) && (e.record, e.activation) == *k)
            });
            for e in w.eggs.iter().filter(|e| falling(e)) {
                if !self
                    .egg_drops
                    .iter()
                    .any(|(k, _)| *k == (e.record, e.activation))
                {
                    self.egg_drops.push(((e.record, e.activation), w.f));
                }
            }
        }
        self.note(w);
        self.hands_seen(w);
        // What was worked out for the decision before is of another state of the stage, its Fish Sticks and the gun held
        self.flights.get_mut().clear();
        self.throws_worked.get_mut().1.clear();
        self.forget_ground();
        self.lines_now.borrow_mut().clear();
        self.stage_now.borrow_mut().clear();
        self.lobs_now.borrow_mut().clear();
        self.races_now.borrow_mut().clear();
        self.salvos_now.borrow_mut().clear();
        let p = w.pos();
        self.towers.see(w);
        let sim = w.f as i32;
        self.feet_sim
            .retain(|(s, _)| *s < sim && sim - *s <= FEET_BY_SIM);
        self.feet_sim.push((sim, p));
        if let Some(t) = crate::navtable::loaded(w.stage) {
            let air = w.me.under_feet & 1 == 1;
            let out = crate::walls::swims_up(w);
            let wall = out.is_some()
                || !air && w.squid() && t.faces_over(p).first().is_none_or(|f| f.1[1] < p[1] - 0.5);
            let on_top = !air && self.top_under(p).is_some();
            self.body_marked =
                crate::navtable::Support::on_body(self.body_marked, air, wall, on_top);
            let (reg, marked) = t.chase_point_law(
                self.chase_point,
                p,
                crate::navtable::Support {
                    air,
                    wall,
                    out: out.unwrap_or_default(),
                    dynamic: self.body_marked,
                },
            );
            self.chase_point = reg.or(self.chase_point);
            self.feet_marked = marked;
        }
        if sim != gameplay_data::state::UNKNOWN_I32 {
            self.marked_sim
                .retain(|(s, _)| *s < sim && sim - *s <= FEET_BY_SIM);
            self.marked_sim.extend(self.chase_point.map(|r| (sim, r)));
        }
        // The lessers' point, by the same branches as the row's feet stand, the air's with its
        // hold
        if let Some(t) = crate::navtable::loaded(w.stage) {
            let on = self.feet_support_of(w, t);
            self.les_body = on.dynamic;
            let (reg, marked) = t.chase_point_held(self.les_reg, p, on);
            self.les_reg = reg.or(self.les_reg);
            self.les_marked = marked;
            if sim != gameplay_data::state::UNKNOWN_I32 {
                // A table exit normally services the first dynamic request at once.
                // Keep the old stamp through missing rows, but never across a reuse.
                self.les_asks.retain(|(key, tick, _)| {
                    *tick <= sim && w.foes.iter().any(|s| s.key() == *key && s.alive())
                });
                for s in w
                    .foes
                    .iter()
                    .filter(|s| s.alive() && crate::navtable::uses_table(s.raw.kind))
                {
                    let r = &s.raw;
                    let table = r.route_count != gameplay_data::state::UNKNOWN_U8
                        && r.route_cursor < r.route_count;
                    let now = self.les_reg.unwrap_or(p);
                    let stamp = if table || r.behaviour_state == crate::danger::LESSER_ATTACK {
                        None
                    } else {
                        Some(sim - crate::rollout::lesser_ask_age(r.state_time))
                    };
                    if let Some((_, last, dest)) = self.les_asks.iter_mut().find(|a| a.0 == s.key())
                    {
                        if stamp.is_none() {
                            *last = i32::MIN;
                        } else if *last == i32::MIN || sim - *last >= crate::rollout::EEL_ASKS_EVERY
                        {
                            *last = sim;
                            *dest = now;
                        }
                    } else {
                        self.les_asks
                            .push((s.key(), stamp.unwrap_or(i32::MIN), now));
                    }
                }
            }
        }
        // The speed over the last rows that moved: a row that repeats the one before it is a stale
        // read, no stop, and a speed from one row read 0 there, so `knocked` and `land` took turns
        // through a knock
        if w.me.under_feet & 1 == 0 || crate::walls::on_wall(w) {
            self.air_from = w.f + 1;
        }
        if self.feet_trail.last().is_none_or(|(q, _)| *q != p) {
            self.feet_trail.push((p, w.f));
            if self.feet_trail.len() > FEET_TRAIL {
                self.feet_trail.remove(0);
            }
        }
        if let Some((hp, _, _)) = self.feet_was {
            let (q, f) = self.feet_trail[0];
            let frames = w.f.saturating_sub(f).max(1) as f32;
            self.moved = [(p[0] - q[0]) / frames, (p[2] - q[2]) / frames];
            // Faster than anything carries the feet: another place altogether
            if self.moved[0].hyp(self.moved[1]) > CARRIED_MOST {
                self.moved = [0.0, 0.0];
            }
            if hp - w.me.hp >= KNOCK_HP {
                self.knocked_until = w.f + KNOCK_LASTS;
                self.knocked_from = w.f;
            }
            self.blown = self.blown_now(w);
        }
        self.feet_was = Some((w.me.hp, p, w.f));
        let fc = Forecast::new(w);
        // The Eel's boxes for the hands' line and trigger, as the rows have its points and head
        self.eel_solids.clear();
        self.eel_key = None;
        if let Some(e) = fc.eel.as_ref()
            && e.points.len() >= 2
        {
            self.eel_solids = crate::shot::eel_solids(&e.points);
            self.eel_key = w
                .foes
                .iter()
                .find(|s| s.raw.kind == crate::world::KIND_EEL)
                .map(|s| s.key());
        }
        // A missile's place fixed on the feet is news: the sums of the frames before knew nothing
        // of it, and the places were planned without it, so a stand they kept is where it lands
        let on_feet = fc
            .zones
            .iter()
            .filter(|z| z.name == "missile" && z.holds(p, 0.0))
            .count();
        if on_feet > self.missiles_on_feet {
            self.forget_sums();
            self.places_f = 0;
        }
        self.missiles_on_feet = on_feet;
        fc
    }

    /// The looks' kept answers ([`Looks`]) dropped at each of the judge's steps
    /// ([`crate::judge::Judge`]) while a decision's ranking is made again from new verdicts, and
    /// every decision: what a step comes to is then its own alone, whatever was looked at before
    /// it, as the answers kept by places to a half unit or a unit otherwise make it the first
    /// asker's (the lobs, the ways out), so that the planner's procedure judged again in another
    /// order comes to what it came to
    pub(crate) fn fresh_looks(&self) {
        self.forget_ground();
        let mut escaped = self.escaped.borrow_mut();
        escaped.0 = 0;
        escaped.1.clear();
        let mut cornered = self.cornered.borrow_mut();
        cornered.0 = 0;
        cornered.1.clear();
        let mut throws = self.throws.borrow_mut();
        throws.0.clear();
        throws.1.clear();
        self.lobs.borrow_mut().clear();
        self.lines_now.borrow_mut().clear();
        self.stage_now.borrow_mut().clear();
        self.lobs_now.borrow_mut().clear();
        self.races_now.borrow_mut().clear();
    }

    fn forget_ground(&self) {
        self.grounds_now.borrow_mut().forget();
        self.squares_now.borrow_mut().forget();
    }

    /// Swap the looks' kept answers for these ([`Looks`]), giving back the ones it held
    fn swap_looks(&self, mut with: Looks) -> Looks {
        self.forget_ground();
        core::mem::swap(&mut *self.escaped.borrow_mut(), &mut with.escaped);
        core::mem::swap(&mut *self.cornered.borrow_mut(), &mut with.cornered);
        core::mem::swap(&mut *self.lobs.borrow_mut(), &mut with.lobs);
        core::mem::swap(&mut *self.throws.borrow_mut(), &mut with.throws);
        core::mem::swap(&mut *self.lines_now.borrow_mut(), &mut with.lines_now);
        core::mem::swap(&mut *self.stage_now.borrow_mut(), &mut with.stage_now);
        core::mem::swap(&mut *self.lobs_now.borrow_mut(), &mut with.lobs_now);
        core::mem::swap(&mut *self.races_now.borrow_mut(), &mut with.races_now);
        with
    }

    /// `f` with the looks' kept answers set aside, and put back after ([`Looks`]): the planner's proposals and decision go apart from what was
    /// looked at before them (on its thread, its plans before; in plan-batch, the warm-up's plans of places), so that what it decides is a
    /// function of its row, and leave nothing of theirs for what comes after
    pub(crate) fn apart<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let held = self.swap_looks(Looks::default());
        let out = f(self);
        self.swap_looks(held);
        out
    }

    /// A new wave: the tide may have moved the water and the basket, what was there is gone, and with it what was planned
    /// about it; the ink too, in what is remembered of it (the feet will say)
    fn new_wave(&mut self, w: &World) {
        self.special.wave(w.wave);
        if let Some(nav) = self.nav.as_mut() {
            nav.set_water(crate::job::water_line(w.tide));
        }
        if self.paint.run.is_none() {
            self.paint = PaintMap::default();
        }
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
        self.pillars_coming.clear();
        self.under_since.clear();
        self.attack_sides.clear();
        self.places.clear();
        self.bosses_came.clear();
    }

    /// The frame after GO a boss was first seen at
    pub(crate) fn came_at(&self, key: (u16, u16)) -> Option<i32> {
        self.bosses_came.iter().find(|b| b.0 == key).map(|b| b.1)
    }

    /// What this present says of the world around: paint, ink used, hits, a home to hold, each
    /// target's HP
    fn note(&mut self, w: &World) {
        if w.wave != self.wave_now {
            self.wave_now = w.wave;
            self.new_wave(w);
        }
        self.special.observe(w);
        let since_go = (crate::rhythm::WAVE_FRAMES - w.timer).max(0);
        for s in w
            .foes
            .iter()
            .filter(|s| s.alive() && !crate::world::is_lesser(s.raw.kind))
        {
            if self.came_at(s.key()).is_none() {
                self.bosses_came.push((s.key(), since_go));
            }
        }
        let p = w.pos();
        if self
            .rest
            .is_none_or(|(at, _)| crate::geom::dist(at, p) > AT_REST)
        {
            self.rest = Some((p, w.f));
        }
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
        if self.last_ink.is_finite()
            && self.last_ink - w.me.ink >= BOMB_TANK_FALL
            && w.held == self.held_noted
        {
            self.bomb_ink_f = Some(w.f);
        }
        self.held_noted = w.held;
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
        // An Eel's body leaves the enemy's ink where it goes, and so does a missile where it lands,
        // which the next one then finds the feet slow on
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
        let attacking = |s: &crate::world::Foe| {
            s.alive()
                && crate::world::is_lesser(s.raw.kind)
                && s.raw.behaviour_state == crate::danger::LESSER_ATTACK
        };
        self.attack_sides
            .retain(|(key, _)| w.foes.iter().any(|s| s.key() == *key && attacking(s)));
        for s in w.foes.iter().filter(|s| attacking(s)) {
            if !self.attack_sides.iter().any(|a| a.0 == s.key()) {
                let f = crate::geom::unit2([s.raw.forward[0], s.raw.forward[2]]);
                self.attack_sides
                    .push((s.key(), crate::rollout::on_its_left(f, s.pos, feet)));
            }
        }
        self.pillars_coming = w
            .foes
            .iter()
            .filter_map(crate::tactics::landing_of)
            .filter(|q| !self.pillars.iter().any(|a| flat(*a, *q) < 1.0))
            .collect();
        for s in &w.foes {
            if s.alive() {
                self.fire_logs
                    .entry(s.key())
                    .or_default()
                    .see(s.hp_all(), w.f);
            }
            if s.raw.kind == KIND_PILLAR
                && !self.pillars.iter().any(|a| flat(*a, s.pos) < 1.0)
                // A late handover can miss the standing states entirely. An idle record
                // alone proves nothing. Require a settled egg at the column's top height.
                && (matches!(s.raw.behaviour_state, 8 | 9))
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
            // Beside the basket, on the side of the spawn, where A banks: on its banking level and
            // at the range A banks from, so what is brought home and killed there has its eggs
            // banked where they come down
            self.home = self.home_by(b, p);
            if let Some(nav) = self.nav.as_mut() {
                nav.block_round(b, BASKET_BASE, u64::MAX);
                nav.flood_from(p);
                nav.find_rounds();
            }
        }
    }

    /// Where things are brought home to: [`HOME_ARRIVE`] inside [`DEPOSIT_GOAL`] from the basket on
    /// its banking level, the side nearest the feet that has dry ground there; with no ground
    /// found, 7 off toward the feet
    pub(crate) fn home_by(&self, b: [f32; 3], p: [f32; 3]) -> [f32; 3] {
        let to = unit2([p[0] - b[0], p[2] - b[2]]);
        let first = to[1].atan2(to[0]);
        let fallback = [b[0] + to[0] * 7.0, p[1], b[2] + to[1] * 7.0];
        let Some(nav) = self.nav.as_ref() else {
            return fallback;
        };
        // The ways round, nearest the feet's first, by sixteenths of a turn either side
        (0..=8)
            .flat_map(|k| [k as f32, -(k as f32)])
            .map(|k| first + k * core::f32::consts::FRAC_PI_8)
            .find_map(|a| {
                let off = DEPOSIT_GOAL - HOME_ARRIVE;
                let (x, z) = (b[0] + a.cos() * off, b[2] + a.sin() * off);
                let y = nav.grid.ground(x, b[1], z)?;
                let q = [x, y, z];
                (bank_level(y, b) && nav.dry_at(q) && !nav.is_shore(x, z)).then_some(q)
            })
            .unwrap_or(fallback)
    }

    /// What each channel goes to: feet by layer, the gun by class, hands with the feet's winner or the
    /// layer that holds them
    fn arbitrate(&mut self, w: &World, fc: &Forecast, mut all: Vec<Proposal>) -> Choice {
        pressed(w, fc, &mut all);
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
        // Missiles land where the feet were 71 frames ago, so that any way at speed leaves them
        // behind: running from them is for feet with nowhere to go. What stands stops being a way
        // at speed, and only a throw stops them for that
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
        // A ring being painted has the gun, whatever has the feet, until its dive comes down: a
        // walk, a jump and a turn of the camera all go with ZR down, and the look ahead weighs its
        // moves so. Not a ring that cannot be brought down by its dive, at the rate a ring is
        // painted for as long as the tank pays: its paint is ink for nothing, which the next one
        // and all else then lack
        let ring_lost = w
            .nearest(|s| s.raw.kind == crate::world::KIND_FLIPPER)
            .zip(fc.zones.iter().find(|z| z.name == "flipper"))
            .is_some_and(|(s, z)| {
                // Not read yet is not known: what is painted before the game reads a ring counts in
                // it, and its landing is painted early
                if !s.raw.progress.is_finite() {
                    return false;
                }
                let share = s.raw.progress;
                let paid = w.me.ink.max(0.0) / (gun::shot_ink() / gun::shot_frames()).max(1e-6);
                share + crate::tactics::RING_SHARE_A_FRAME * z.frames.min(paid)
                    < crate::tactics::RING_DONE - crate::tactics::RING_SPREAD
            });
        // A ring given up still has the gun when nothing else does, as the look has it
        // ([`Brain::ring_held_for`]): only its kill's worth and its say over a shot at what comes
        // are gone
        let ring_free = all
            .iter()
            .enumerate()
            .find(|(_, p)| p.name == crate::tactics::PAINT_RING)
            .and_then(|(i, p)| p.shot.map(|s| (i, s)))
            .filter(|(_, s)| self.can_fire_at(w, s));
        let ring_shot = ring_free.filter(|_| !ring_lost);
        self.ring_held_for = if ring_free.is_some() {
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
        let mut feet = all[feet_at].clone();
        // The hands go as the look went: where its first step was a squid with no shot, a swim, the gun's shots waiting for what is met on the
        // way, as in the look ([`crate::rollout::Outcome::squid_first`]); its first step a walk or a shot, the move's own
        if checked.squid_first == Some(true) {
            feet.swim = true;
            feet.fires = false;
        }
        // Hands: the first that wants any of what the look weighed, a held bomb coming first by its
        // layer: the winner's own, a sequence begun (a bomb in hand), and of an egg A only as a
        // bank by the basket or the throw it aims, which every carry's look has (`rollout`'s
        // `Way::Eggs`)
        let at_basket = w.basket.is_some_and(|b| flat(b, w.pos()) <= DEPOSIT_NEAR);
        let winner = feet.name;
        let weighed = |p: &Proposal| p.layer == Layer::Hands || p.name == winner;
        let mut hands = all
            .iter()
            .filter(|p| weighed(p))
            .find(|p| p.hands != Hands::None)
            .map_or(Hands::None, |p| {
                if p.layer != Layer::Hands
                    && matches!(p.hands, Hands::A | Hands::AB)
                    && (w.taking || (p.aiming.is_none() && !at_basket))
                {
                    Hands::None
                } else {
                    p.hands
                }
            });
        // On the way to a ring an egg stays on the back: a throw takes the camera from it
        if feet.name == RESCUE && matches!(hands, Hands::A | Hands::AB) {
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
        // The ring's paint is classed with a window's shots, and a refill lets it go all the same:
        // with the refill's ZL and the ring's ZR by turns the tank never filled
        let mut shots: Vec<(usize, Shot)> = all
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.shot.map(|s| (i, s)))
            // A bomb's throw is the hands', the gun's shot only to the look
            .filter(|(_, s)| !s.bomb)
            .filter(|(i, _)| !refilling || all[*i].name != crate::tactics::PAINT_RING)
            .filter(|(i, s)| !refilling || s.class < GunClass::Task || *i == feet_at)
            .filter(|(_, s)| self.can_fire_at(w, s))
            .collect();
        // By class; among what threatens, the one the aim gets to first, and what it is on stays: a
        // person's camera goes to the next near it, not back and forth
        let forward = w.view.map_or([1.0, 0.0], |v| v.forward_flat());
        let aim_on_it = self.gun_foe;
        let turn_to = |s: &Shot| {
            if s.class != GunClass::Threat {
                return 0.0;
            }
            let frames = gun::solve(w.pos(), forward, s.point).bearing.abs() / control::yaw_aim();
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
        // With no look this frame the gun stays on what the last look had it on while that can be
        // hit: the drive's own ranking of the shots swung the camera to another and back as the
        // look ran again
        let no_look = gun_say == GunSay::NoSay;
        let gun_say = match gun_say {
            GunSay::NoSay => self
                .gun_aim
                .filter(|(key, f, _)| {
                    w.f <= f + GUN_AIM_KEPT
                        && (shots.iter().any(|(_, s)| s.foe == Some(*key))
                            || w.foes.iter().any(|s| {
                                s.key() == *key && s.alive() && crate::world::is_lesser(s.raw.kind)
                            }))
                })
                .map_or(GunSay::NoSay, |(key, _, from)| {
                    GunSay::Foe(key, fires_in(w.f, from))
                }),
            say => say,
        };
        self.gun_aim = match gun_say {
            GunSay::Foe(key, t) => Some((
                key,
                w.f,
                (t < GUN_LATER).then(|| w.f.saturating_add_signed(t as i64)),
            )),
            _ => None,
        };
        let rescue_shot = shots
            .iter()
            .find(|(_, s)| s.class == GunClass::Rescue)
            .copied();
        // A tap due on a downed Scrapper, the feet not behind it: one shot keeps it down (`tactics::scrapper`'s `hold_fire`)
        let tap = shots
            .iter()
            .find(|(_, s)| {
                !s.hold_fire
                    && s.back.is_some_and(|(middle, back)| {
                        let to = toward(middle, w.pos());
                        to[0] * back[0] + to[1] * back[1] < crate::tactics::SCRAPPER_REAR_HITS
                    })
                    && s.foe.is_some_and(|key| {
                        w.foes.iter().any(|f| {
                            f.key() == key
                                && f.raw.kind == crate::world::KIND_SCRAPPER
                                && f.raw.behaviour_state == crate::tactics::SCRAPPER_DOWNED
                        })
                    })
            })
            .copied();
        let mut meets_on_the_way = false;
        let lesser = |s: &Shot| {
            s.foe.is_some_and(|key| {
                w.foes
                    .iter()
                    .any(|f| f.key() == key && crate::world::is_lesser(f.raw.kind))
            })
        };
        // What the gun is on goes with the move the look ahead chose: a boss in reach against what is still far off, what is about
        // to bite against a window's kill, all come out of that sum
        match gun_say {
            // Going somewhere with no shot of its own and something to bite on the way: the gun
            // meets it as the look ahead has it, when it has a shot at it; else the shots rank as
            // ever
            GunSay::NoSay
                if feet.shot.is_none()
                    && !feet.fires
                    && matches!(feet.feet, Feet::To(..) | Feet::Find(_))
                    && fc.chasers.iter().any(|c| {
                        crate::rollout::met_on_the_way(c.pos, c.kind, c.reach, c.speed, w.pos())
                    }) =>
            {
                if shots.iter().any(|(_, s)| lesser(s)) {
                    shots.retain(|(_, s)| lesser(s));
                    meets_on_the_way = true;
                }
            }
            GunSay::NoSay => {}
            // No shot: the look fired at nothing
            GunSay::Hold => shots.clear(),
            // On what the look fired at first: the feet's own shot at it, else any, else one made
            // for it; fired now, or the aim on it for the shots it has to come
            GunSay::Foe(key, t) => {
                let now = t <= GUN_NOW;
                let pick = shots
                    .iter()
                    .find(|(i, s)| *i == feet_at && s.foe == Some(key))
                    .or_else(|| shots.iter().find(|(_, s)| s.foe == Some(key)))
                    .copied()
                    .or_else(|| {
                        let foe = w.foes.iter().find(|f| {
                            f.key() == key && f.alive() && crate::world::is_lesser(f.raw.kind)
                        })?;
                        let shot = Shot::at(
                            GunClass::Threat,
                            foe,
                            [foe.pos[0], foe.pos[1] + crate::tactics::BODY, foe.pos[2]],
                            crate::tactics::width_of(foe.raw.kind),
                        );
                        self.can_fire_at(w, &shot).then(|| {
                            let mut made =
                                Proposal::new(Layer::Fight, 0.0, "fight", "the look's target");
                            made.shot = Some(shot);
                            all.push(made);
                            (all.len() - 1, shot)
                        })
                    });
                shots = pick
                    .map(|(i, mut s)| {
                        // Where the last look had the gun on a boss with its shots to come at no frame it said, and none has run since, the
                        // task's own word says whether its window is open (the same lines: a driver in reach and clear on the jump's way up,
                        // which the look had from under the step, where no shot of it went)
                        s.hold_fire = if no_look && t == GUN_LATER {
                            s.hold_fire
                        } else {
                            !now
                        } || s.bomb;
                        (i, s)
                    })
                    .into_iter()
                    .collect();
                meets_on_the_way = now && shots.iter().any(|(_, s)| !s.hold_fire);
            }
            GunSay::Own => {
                // On the way to the move's own shot, not to be had yet, the gun meets what comes:
                // the lesser of them, as the look ahead has it
                let held = shots.iter().any(|(i, s)| *i == feet_at && s.hold_fire)
                    && fc.chasers.iter().any(|c| {
                        crate::rollout::met_on_the_way(c.pos, c.kind, c.reach, c.speed, w.pos())
                    });
                if held && shots.iter().any(|(_, s)| lesser(s)) {
                    shots.retain(|(_, s)| lesser(s));
                    meets_on_the_way = true;
                } else if shots.iter().any(|(i, _)| *i == feet_at) {
                    shots.retain(|(i, _)| *i == feet_at);
                } else {
                    shots.retain(|(_, s)| lesser(s));
                    meets_on_the_way = !shots.is_empty();
                }
            }
        }
        // A downed Scrapper's tap, which keeps it down from wherever the feet are, goes when it is due with the look's gun on nothing: every
        // look has it kept down so (`rollout`'s `keep_down`)
        if gun_say == GunSay::Hold
            && let Some(tap) = tap
        {
            shots.push(tap);
        }
        // A teammate's ring is first whatever the look ahead's move has the gun on
        let mut gun = rescue_shot.or(shots.first().copied());
        // Going for its own shot and meeting what comes meanwhile, the move fires as it goes
        if meets_on_the_way && gun.is_some() {
            feet.fires = true;
        }
        // Paint is the business of what has the feet: from anything else it takes the camera and
        // the feet's speed for nothing, and on the way to somewhere empties the tank
        if let Some((i, s)) = gun
            && (s.class == GunClass::Paint || all[i].name == "refill")
            && i != feet_at
        {
            gun = None;
        }
        // Getting out of a blast or from an Eel's head: a shot slows the feet, and only what is at
        // the throat is worth that. Not so from a Scrapper, which is faster than the feet and stops
        // only to shots. The look's own fire goes as it was weighed: its slower feet are in its sum
        let contract = matches!(gun_say, GunSay::Foe(_, t) if t <= GUN_NOW) && gun.is_some();
        if feet.hurry && !contract && gun.is_some_and(|(_, s)| s.class > GunClass::Throat) {
            gun = None;
        }
        // A throw being aimed: the camera stays on it while what comes can wait, for what the throw
        // still takes. A Maws's bomb has it whatever the gun meets on the way
        let sibling = |i: usize| i != feet_at && all[i].name == winner && all[i].feet != feet.feet;
        let can_throw = |p: &Proposal| {
            (!feet.fires || p.name == "maws_bomb") && feet.name != RESCUE && ring_shot.is_none()
        };
        let own_on_its_way = Some(&all[feet_at]).filter(|p| {
            can_throw(p)
                && p.aiming.is_some()
                && matches!(p.feet, Feet::Dir(_))
                && p.shot.is_some_and(|s| s.bomb)
        });
        let throw = own_on_its_way.or_else(|| {
            all.iter()
                .enumerate()
                .filter(|(i, p)| weighed(p) && !sibling(*i) && can_throw(p))
                .map(|(_, p)| p)
                .find(|p| {
                    let aimed = matches!(p.hands, Hands::A | Hands::AB);
                    p.aiming.is_some_and(|f| {
                        let takes = if aimed { 0.0 } else { f };
                        fc.next_bite().is_none_or(|c| c.t_bite > takes + 15.0)
                    })
                })
        });
        // And once A goes it is seen through: the egg goes the way the camera is when it leaves
        if w.held <= 0 || self.throw_under_way.is_some_and(|t| w.f >= t.0) {
            self.throw_under_way = None;
        }
        if self.throw_under_way.is_none()
            && let Some(p) = throw.filter(|p| matches!(p.hands, Hands::A | Hands::AB))
            && let Some(look) = p.look
        {
            self.throw_under_way = Some((w.f + THROW_HOLDS, look, p.pitch));
            // B held with A, as the player does, is the higher jump the throw is reckoned on (`gun::Going::jump`)
            if p.hands == Hands::AB {
                self.jump_until = w.f + THROW_JUMP_B;
            }
        }
        // A jump's throw has its B with the A that starts it, and A after
        if let Some((_, look, pitch)) = self.throw_under_way {
            holding = Some((look, pitch));
            if hands != Hands::AB {
                hands = Hands::A;
            }
        }
        if (throw.is_some() && feet.layer > Layer::Survive) || holding.is_some() {
            gun = None;
        }
        // The ring's paint before all but a teammate's ring and a bite about to land; an egg's
        // throw not yet begun waits for it. An aim on the look's next target with its shots to come
        // holds nothing up; a ring given up takes only a gun that is free
        let ring_gun = ring_shot
            .filter(|_| gun.is_none_or(|(_, s)| s.hold_fire || s.class > GunClass::Throat))
            .or(ring_free.filter(|_| gun.is_none_or(|(_, s)| s.hold_fire)))
            .filter(|_| !feet.ring_off && self.throw_under_way.is_none() && holding.is_none());
        if ring_gun.is_some() {
            gun = ring_gun;
            // A goes only into the basket: anywhere else it throws the egg where the camera is, which is at the ring
            let at_basket = w.basket.is_some_and(|b| flat(b, w.pos()) <= DEPOSIT_NEAR);
            if matches!(hands, Hands::A | Hands::AB) && !at_basket {
                hands = Hands::None;
            }
        }
        // What the gun has all but killed it finishes, unless what bites or a window comes first:
        // its last shots are a few frames, and left with one more to go it is a re-aim and a wait
        let finish = (gun_say == GunSay::NoSay
            && !feet.hurry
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
            .enumerate()
            .position(|(i, p)| {
                matches!(
                    p.commit,
                    Commit::StartBomb(_) | Commit::ReleaseBomb(_) | Commit::NewRing(_)
                ) && !(sibling(i) && matches!(p.commit, Commit::StartBomb(_)))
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
            contract: contract && gun_shot.is_some(),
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
        // Not behind the Steel Eel's head or body: a shot at what stands there is spent on them
        if self.eel_in_the_way(w, s) {
            return false;
        }
        let Some(view) = w.view else { return false };
        // Paint with no Salmonid to it, a ring's: by the aim's solution as it is, a window's past
        // the reach by a unit along its line, for a ring whose far side is lobbed
        if s.foe.is_none() {
            let solution = gun::solve(w.pos(), view.forward_flat(), s.point);
            let reach = solution.in_reach
                || solution.short <= s.radius
                || (s.window.is_some()
                    && solution.along <= gun::reach() + WINDOW_REACH_MORE
                    && (-1.0..=1.0).contains(&solution.pitch));
            return reach
                && self.nav.as_ref().is_none_or(|n| {
                    line_gets_there(n, &solution, s)
                        || lob_over(n, &solution, s.point, s.radius, s.rim.as_ref()).is_some()
                });
        }
        // The one reach and line of a shot at a Salmonid, the mind's as well ([`crate::rollout`]'s
        // gun): to its point by the flight, past it by its width, and over the stage by the arc
        // that gets there or a lob
        gun::reaches(w.pos(), s.point, s.radius)
            && self.shot_line(w.pos(), s.point, s.radius, s.rim.as_ref())
    }

    /// Whether the gun's shot from feet at a place gets to a point over the stage: its own arc at
    /// the pitch that gets there (to a point on the ground too, which a straight line's samples
    /// meet), clear of a Fish Stick's top and stem and of a rim, else a lob over what is in the way
    pub fn shot_line(
        &self,
        feet: [f32; 3],
        point: [f32; 3],
        radius: f32,
        rim: Option<&Rim>,
    ) -> bool {
        if rim.is_some() {
            return self.line_worked(feet, point, radius, rim);
        }
        let key = [
            feet[0], feet[1], feet[2], point[0], point[1], point[2], radius,
        ]
        .map(f32::to_bits);
        if let Some(gets) = self.lines_now.borrow().get(&key) {
            return *gets;
        }
        let gets = self.line_worked(feet, point, radius, None);
        self.lines_now.borrow_mut().insert(key, gets);
        gets
    }

    /// Keep only the pure search inside the line test. Its callers still consult and
    /// fill their own tables in the same order, even when the search was already made.
    pub(crate) fn lob_on_stage(
        &self,
        solution: &gun::Solution,
        point: [f32; 3],
        radius: f32,
        rim: Option<&Rim>,
    ) -> Option<f32> {
        let nav = self.nav.as_ref()?;
        let w = gun::weapon();
        let key = LobKey {
            muzzle: solution.muzzle.map(f32::to_bits),
            point: point.map(f32::to_bits),
            radius: radius.to_bits(),
            flight: [w.speed.to_bits(), w.end_speed.to_bits(), w.straight_frames],
            rim: rim.map(|r| {
                let [x, y, z] = r.centre;
                [x, y, z, r.radius, r.top].map(f32::to_bits)
            }),
        };
        let mut flights = self.flights.borrow_mut();
        if let Some(found) = flights.get(&key) {
            return *found;
        }
        let found = lob_over(nav, solution, point, radius, rim);
        if flights.len() >= COLUMN_LOBS_MOST {
            flights.clear();
        }
        flights.insert(key, found);
        found
    }

    /// [`Brain::shot_line`] worked out
    fn line_worked(&self, feet: [f32; 3], point: [f32; 3], radius: f32, rim: Option<&Rim>) -> bool {
        let Some(nav) = self.nav.as_ref() else {
            return true;
        };
        let solution = || gun::solve(feet, toward(feet, point), point);
        let muzzle = [feet[0], feet[1] + gun::MUZZLE_UP, feet[2]];
        // And a Fish Stick on its way whose top the feet are on, as a run of the mind has them up
        // one once it is down: its top stands in a line down from there as a standing one's does
        if self
            .pillars
            .iter()
            .chain(
                self.pillars_coming
                    .iter()
                    .filter(|a| crate::sequences::on_top_of(**a, feet)),
            )
            .any(|axis| crate::rollout::column_blocks(*axis, muzzle, point))
        {
            if rim.is_some() {
                return self.lob_on_stage(&solution(), point, radius, rim).is_some();
            }
            let held = gun::weapon();
            let key = [
                feet[0].to_bits(),
                feet[1].to_bits(),
                feet[2].to_bits(),
                point[0].to_bits(),
                point[1].to_bits(),
                point[2].to_bits(),
                radius.to_bits(),
                held.reach.to_bits(),
                held.speed.to_bits(),
                held.end_speed.to_bits(),
                held.straight_frames,
            ];
            if let Some(gets) = self.column_lobs.borrow().get(&key) {
                return *gets;
            }
            let gets = self
                .lob_on_stage(&solution(), point, radius, None)
                .is_some();
            let mut kept = self.column_lobs.borrow_mut();
            // A memo of a pure answer: emptied when large, which changes no answer
            if kept.len() >= COLUMN_LOBS_MOST {
                kept.clear();
            }
            kept.insert(key, gets);
            return gets;
        }
        let worked = || {
            let solution = solution();
            (arc_clear(nav, solution.muzzle, point, solution.pitch)
                && rim.is_none_or(|r| r.clears(solution.muzzle, point)))
                || {
                    // A lob's search by places to a unit: it is the costly part, and comes down within the target's width
                    let key = [
                        (feet[0]).round() as i16,
                        (feet[1] * 2.0).round() as i16,
                        (feet[2]).round() as i16,
                        (point[0]).round() as i16,
                        (point[1] * 2.0).round() as i16,
                        (point[2]).round() as i16,
                        i16::MIN + (radius * 10.0).round() as i16,
                    ];
                    if rim.is_none()
                        && let Some(gets) = self.lobs.borrow().get(&key)
                    {
                        return *gets;
                    }
                    let gets = self.lob_on_stage(&solution, point, radius, rim).is_some();
                    if rim.is_none() {
                        self.lobs.borrow_mut().insert(key, gets);
                    }
                    gets
                }
        };
        if rim.is_some() {
            return worked();
        }
        let at = |v: f32, k: f32| (v * k).round() as i16;
        let key = [
            at(feet[0], 2.0),
            at(feet[1], 4.0),
            at(feet[2], 2.0),
            at(point[0], 2.0),
            at(point[1], 4.0),
            at(point[2], 2.0),
            at(radius, 10.0),
        ];
        if let Some(gets) = self.lobs.borrow().get(&key) {
            return *gets;
        }
        let gets = worked();
        let mut kept = self.lobs.borrow_mut();
        if kept.len() >= LOBS_KEPT {
            kept.clear();
            self.lines_now.borrow_mut().clear();
            self.stage_now.borrow_mut().clear();
            self.lobs_now.borrow_mut().clear();
        }
        kept.insert(key, gets);
        gets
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
                self.bomb_aim = bomb.cup.unwrap_or(bomb.aim);
            }
            Commit::ReleaseBomb(aim_until) => {
                self.bomb_going = self.bomb.take().map(|b| (b, *aim_until));
            }
            // R stays down and ZL comes at once, R let go once the game has taken it: a squid
            // again, nothing thrown and no ink spent
            Commit::DropBomb => {
                self.bomb = None;
                self.r_cancel = Some(RCancel {
                    began_f: w.f.saturating_sub(R_CANCEL_ZL),
                    let_go_f: None,
                });
                self.r_cancel_next = w.f + R_CANCEL_AGAIN;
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
    pub(crate) fn drive(&mut self, w: &World, fc: &Forecast, choice: Choice) -> Decision {
        let p = w.pos();
        let Choice {
            feet,
            hands,
            gun_name,
            gun,
            look,
            pitch,
            throw_aimed,
            contract,
            extra_commit,
            ring_commit,
            rejected,
            plan,
            sums,
        } = choice;
        // What of the hands' own goes into this present's inputs, the executor's words first
        let mut said: Vec<&'static str> = core::mem::take(&mut self.hands_said);
        // A planner part's hands are what its mind's run has ([`Proposal::hands_as_the_mind`])
        let minds = feet.hands_as_the_mind;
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
        let mut want_dir = self.feet_dir(w, fc, &feet);
        // A wall on the way has the feet and, for its paint, the gun
        let wall_do = self.wall_act(w, &feet);
        // Give an inked face the complete controller line. In particular a
        // pending tap, a gun of the approach or a track from the next part
        // must not turn the camera or put ZR back down after the jump.
        if let Some(walls::Do::Swim {
            dir: Some(dir), b, ..
        }) = wall_do
            && let Some(m) = self.wall.filter(|m| m.ink_swim())
        {
            let stick = w
                .view
                .map(|v| control::stick_for(&self.camera.view_then(&v), dir, 1.0));
            self.camera.hold(w.df, w.now_s, w.me.aim_pitch);
            self.swim_jump = None;
            self.flick = None;
            self.r_cancel = None;
            self.roll_until = 0;
            self.jump_until = 0;
            self.charge_from = None;
            self.was_swimming = true;
            self.moved_from = (p, w.f);
            self.asked = Some(dir);
            if self.task != feet.name {
                self.task_since = w.f;
            }
            self.task = feet.name;
            said.push("inked wall");
            return Decision {
                feet: feet.name,
                why: format!("{} | {}", feet.why, m.say(w)),
                err: (f32::NAN, f32::NAN),
                swim: true,
                wall: Some(m.stage),
                wall_rise: Some(m.up.top[1] - m.up.base[1]),
                asked: Some(dir),
                action: Action {
                    buttons: if b { vec!["zl", "b"] } else { vec!["zl"] },
                    left_stick: stick,
                    gyro: Some(control::gyro_raw(0.0, 0.0)),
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
                hands: said,
                ..Decision::default()
            };
        }
        let mut wall_shot = None;
        let mut wall_look = None;
        let mut wall_squid = false;
        let mut wall_b = false;
        said.extend(match wall_do {
            Some(walls::Do::Walk(_)) => Some("wall walk"),
            Some(walls::Do::Jump(_)) => Some("wall jump"),
            Some(walls::Do::Paint(_)) => Some("wall paint"),
            Some(walls::Do::Swim { .. }) => Some("wall swim"),
            _ => None,
        });
        match wall_do {
            Some(walls::Do::Walk(d)) => want_dir = Some(d),
            Some(walls::Do::Jump(d)) => {
                let over = self
                    .wall
                    .is_some_and(|m| m.up.passed(p) && self.flies_out(w, m.up.top[1]));
                want_dir = Some(if over {
                    said.push("jump turned back");
                    self.land_way(p, w.me.velocity[1]).unwrap_or([-d[0], -d[1]])
                } else {
                    d
                });
            }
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
        // A roll goes where it was begun: the stick swung meanwhile and its arc is spent on the
        // spot and what goes meanwhile without a way of its own does not drop it where it is
        if minds && w.f < self.roll_until {
            self.roll_until = 0;
            self.roll_b_until = 0;
            said.push("roll cut");
        }
        if w.f < self.roll_until {
            want_dir = Some(self.roll_dir);
            said.push("roll");
        }
        // A swim jump over a gap of the path: to its line behind the place it goes from, along it as a squid, and B at its speed
        let speed_here = w.me.velocity[0].hyp(w.me.velocity[2]);
        let mut jump_near = false;
        let mut leap_word = None;
        if let Some(j) = self.swim_jump {
            let landed = w.me.under_feet != walls::AIR && w.f >= j.took_f + JUMP_B;
            if landed || w.f >= j.took_f + JUMP_AIR_MOST {
                self.swim_jump = None;
            } else {
                want_dir = Some(toward(p, j.to));
                jump_near = true;
                said.push("swim jump");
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
            if minds && !on_line && w.f >= self.jump_back_until {
            } else if w.f < self.jump_back_until {
                want_dir = Some([-line[0], -line[1]]);
                said.push("run-up");
            } else if !on_line {
                said.push("jump line");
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
                if going >= needs * JUMP_GOING_ON
                    && speed_here >= needs
                    && w.squid()
                    && self.was_swimming
                    && w.f >= self.zr_f + RUN_UP_SHOT
                {
                    self.swim_jump = Some(SwimJump { to: l, took_f: w.f });
                    self.jump_until = w.f + JUMP_B;
                    self.jump_tries = 0;
                    want_dir = Some(line);
                    said.push("swim jump");
                } else {
                    said.push("run-up");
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
                said.push("jump line");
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
        let ring_paint = gun_name == crate::executor::RING_PAINT && top.is_some();
        // A walk over ground not yet ours: a shot ahead, then swim it, the player's thunder step. On the
        // enemy's ink it comes before all that can wait: it slows the feet to a crawl and eats HP. Each
        // goes for some frames at a time, or the aim would never settle on either
        let enemy_here = w.me.under_feet == 2;
        let speed_now = w.me.velocity[0].hyp(w.me.velocity[2]);
        if matches!(w.me.under_feet, 0 | 2 | walls::AIR) {
            self.bare_from = 0;
        } else if self.bare_from == 0 {
            self.bare_from = w.f;
        }
        // A fight is held fire with the feet still or backing, as the look ahead chose it; a shot of the feet's own task goes as they
        // go; everything else is going somewhere, and that is a swim and no shot: a few shots and a short swim neither
        // kills nor gets anywhere (a tap or two and a retreat do no damage while retreating, and going somewhere is a long swim, not a walk)
        let clearing = feet.fires;
        // Where no squid goes, a grate or the sea ahead, the feet walk, and a walk loses little to
        // a shot: what stands by is shot A gap to be jumped is another thing: it is what the speed
        // is for (top speed first, then the jump over the water)
        let walks_anyway =
            (want_dir.is_some() && wall_do.is_none() && !jump_near && self.grate_near(p, want_dir))
                || gun_name == FINISH;
        // The hands are the feet's apart: what comes after the feet and is met on the way, in the
        // gun's reach, is shot whatever the feet do, as the look ahead has every move do
        let meets = contract
            || top.is_some_and(|s| {
                s.class <= GunClass::Threat
                    && fc.chasers.iter().any(|c| {
                        Some(c.key) == s.foe
                            && crate::rollout::met_on_the_way(c.pos, c.kind, c.reach, c.speed, p)
                    })
            });
        let going = want_dir.is_some()
            && !clearing
            && !meets
            && gun_name != feet.name
            && gun_name != "scrapper_front"
            && wall_do.is_none()
            && !walks_anyway;
        let window_now = top.is_some_and(|s| s.class == GunClass::Window && s.kill_frames < 40.0);
        let cannot_wait =
            window_now || clearing || (!going && top.is_some_and(|s| s.class == GunClass::Throat));
        // The way the feet wish to go, which a step paints and its rest looks along: none without a
        // wish
        let way = feet.paint_way.filter(|_| want_dir.is_some()).or(want_dir);
        // Up a wall the stick goes by the camera: it stays on the wall, whatever comes
        let climb_wish = matches!(feet.feet, Feet::Climb(_))
            && feet.swim
            && !(feet.name == "land" && w.me.under_feet == walls::AIR);
        let climbing = climb_wish || wall_swim;
        let up_it = climb_wish || (wall_swim && walls::on_wall(w));
        // Feet in the enemy's ink: the aim down, a tap, and back to what it was at; the feet are
        // free of it and swim. Ahead of all but a bite about to land, a kill about to be had and a
        // throw (look down, tap a shot, and bring the view back to where it was), a Chum at the
        // throat too: on the enemy's ink there is no getting away from it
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
        // A stand at its work is not moved by it: the aim would go up and down for nothing
        let at_work = matches!(wall_do, Some(walls::Do::Paint(_)))
            || (want_dir.is_none() && top.is_some_and(|s| s.class == GunClass::Task));
        // In the water a jump is what carries the feet, the enemy's ink or no
        if (feet.name == "land" || feet.jump) && w.f >= self.jump_until + WALL_JUMP_AGAIN {
            self.jump_until = w.f + walls::JUMP_HOLD;
            said.push("land jump");
        }
        // A Big Shot's shockwave spreads along the ground at 0.078 a frame, 400 to what stands on
        // its line: over it as it comes. Each shot makes two, 120 frames apart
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
            said.push("wave jump");
        }
        // Onto the enemy's ink: when, for the tap. No hop over it: that was the player's habit, not a way
        let entered = enemy_here && !self.was_on_enemy;
        self.was_on_enemy = enemy_here;
        if entered {
            self.enemy_since = w.f;
            self.enemy_fast = self.was_swimming && speed_now >= crate::rollout::ENEMY_RUN_FROM;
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
            said.push("ring hop");
        }
        let hopping = w.f < self.jump_until && enemy_here;
        // On the enemy's ink with somewhere to go, shots along the way at once and low, as the
        // player's: a shot paints all its way. The tap is for feet with nowhere to go, or stuck on
        // it
        let stuck_on_enemy = w.f >= self.enemy_since + WADE_STUCK;
        // A way painted ahead goes so from any ground, by the one rule with the mind's step ([`crate::hands::lane_wants_paint`])
        let lane = feet.paints_ahead
            && !enemy_here
            && w.me.under_feet != walls::AIR
            && way.is_some_and(|d| {
                crate::hands::lane_wants_paint(p, d, w.squid(), |q| {
                    self.lane_takes(q)
                        .then(|| self.paint.owner(q[0], q[2], w.f).0 == Owner::Ours)
                })
            });
        let wades = enemy_here
            && (!stuck_on_enemy || feet.paints_ahead)
            && !(self.was_swimming && speed_now >= SWIM_CROSS_SPEED);
        if (wades || lane)
            && want_dir.is_some()
            && self.flick.is_none()
            && !at_work
            && !hopping
            && hands == Hands::None
            && !throw_aimed
            && !up_it
            && wall_do.is_none()
            && w.me.ink >= FLICK_INK
            && (!minds || feet.paints_ahead)
        {
            self.way_paint_until = w.f + 1;
            self.way_rest_until = w.f + 1;
            self.way_reach = WADE_AHEAD;
            said.push("wade paint");
        }
        // At a climb's foot in the enemy's ink a squid swims nowhere, up the wall or on: the foot
        // is tapped first and then the swim goes up, as the thunder step has it
        let at_foot = wall_swim && !walls::on_wall(w);
        if self.flick.is_none()
            && (want_dir.is_none() || stuck_on_enemy || at_foot)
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
            && !minds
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
            || minds
            || self
                .flick
                .is_some_and(|f| !enemy_here && f.tap_until.is_none())
        {
            self.flick = None;
        }
        let flicking = self.flick.is_some();
        if flicking {
            said.push("flick");
        }
        let flick_down = self.flick.is_some_and(|f| f.tap_until.is_none());
        // The tap goes where the camera is, ground allowing: it lands on the feet, and the feet go by the stick
        // whichever way that is
        let tap_way = flicking.then(|| {
            let along = w.view.map_or([1.0, 0.0], |v| v.forward_flat());
            self.tap_way(p, along)
        });
        // The way as it has been of late, for the camera: a wish that swings from frame to frame
        // has no business turning it
        let k = (WAY_FOLLOW * w.df as f32).min(1.0);
        let wish = want_dir.unwrap_or([0.0, 0.0]);
        self.way_of_late = [
            self.way_of_late[0] + k * (wish[0] - self.way_of_late[0]),
            self.way_of_late[1] + k * (wish[1] - self.way_of_late[1]),
        ];
        let steady_way = (self.way_of_late[0].hyp(self.way_of_late[1]) >= WAY_STEADY)
            .then(|| unit2(self.way_of_late));
        // The counter says whether the shots of late painted anything: the memory of ink has gaps (54% of what it knows
        // nothing of is ours), and shots with nothing new to paint are for nothing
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
        // The way's ground for a tap, and what else the tap reads: one rule with the hands' ([`crate::hands::Thunder`])
        let (ours_far, ahead_takes) = match want_dir {
            Some(d) => crate::hands::thunder_ground(self, p, d, self.was_swimming, &|x, z| {
                self.paint.ours(x, z, w.f)
            }),
            None => (false, false),
        };
        let sees = crate::hands::Thunder {
            way: want_dir.is_some(),
            swimming: self.was_swimming,
            speed: speed_now,
            ink: w.me.ink,
            enemy_here,
            ours_far,
            ahead_takes,
            getting_away,
            gun_on: top.is_some(),
            free: hands == Hands::None && !flicking && wall_do.is_none(),
            cannot_wait,
            rested: w.f >= self.paint_rest_until,
            long: self.path.len() > 4 || matches!(feet.feet, Feet::Dir(_)) || minds,
        };
        // The stick against a knock toward the sea, as the mind has it (`rollout`'s
        // `knock_frames`): a squid on our ink and in the air however near the shore, and nothing
        // fired
        let saving = feet.name == "knocked";
        // The enemy's ink on the way ahead: the tap goes onto it first, and the feet go on into
        // what it painted, never onto the enemy's before it
        let enemy_edge = want_dir
            .filter(|_| !enemy_here && w.me.under_feet != walls::AIR && !jump_near && !minds)
            .and_then(|d| {
                ENEMY_LOOKS.iter().copied().find(|k| {
                    self.paint.owner(p[0] + d[0] * k, p[2] + d[1] * k, w.f).0 == Owner::Enemy
                })
            });
        let bite_now = fc.next_bite().is_some_and(|c| c.t_bite < FLICK_BITE);
        // What lands on the feet before a tap's window and its blot could be over leaves no wait at
        // the edge: the feet keep off the enemy's ink along it instead, out from under what lands.
        // Only what is yet to land: a body that is there now (an Eel's, a downed Scrapper's front)
        // is gone round
        let landing_soon = fc
            .zones
            .iter()
            .filter(|z| {
                z.hard
                    && z.holds(p, 0.0)
                    && ((z.frames > 0.0 && z.frames <= EDGE_ZONE_SOON)
                        || z.name == crate::danger::MAWS_ZONE)
            })
            .min_by(|a, b| a.frames.total_cmp(&b.frames));
        if let Some(k) = enemy_edge
            && w.f >= self.way_rest_until
            && w.f >= self.enemy_tap_until
            && landing_soon.is_none()
            && hands == Hands::None
            && !flicking
            && wall_do.is_none()
            && !throw_aimed
            && !up_it
            && !window_now
            && w.me.ink > THUNDER_RUN_INK
            && let Some(d) = want_dir
            && self.nav.as_ref().is_none_or(|n| {
                let q = [p[0] + d[0] * k, p[1], p[2] + d[1] * k];
                n.grid.takes_ink(q[0], p[1], q[2], n.water)
                    && n.grid.clear_line([p[0], p[1] + gun::MUZZLE_UP, p[2]], q)
            })
        {
            self.way_paint_until = w.f + ENEMY_TAP_MOST;
            self.way_rest_until = self.way_paint_until + THUNDER_REST;
            self.way_pressed = false;
            self.edge_pressed = false;
            self.way_reach = k + ENEMY_TAP_PAST;
            // Straight onto it, the thunder's side kept for its next blot
            self.tap_straight = true;
            self.enemy_tap_until = self.way_rest_until + THUNDER_SHOT_LANDS;
            said.push("edge tap");
        }
        self.enemy_edge = enemy_edge.filter(|_| w.f < self.enemy_tap_until);
        // Under what lands soon, at the edge: along it, the first of the mind's turns of the way that keeps off the enemy's ink, off the shore
        // and no nearer what lands, as the look ahead's feet go round it (`rollout::TURNS`); with none, on as wished
        if let Some(z) = landing_soon
            && let Some(d) = want_dir
            && enemy_edge.is_some_and(|k| k <= ENEMY_WAIT_SHORT)
        {
            let out = toward(z.centre, p);
            let keeps_off = |t: [f32; 2]| {
                ENEMY_LOOKS[..2].iter().all(|k| {
                    self.paint.owner(p[0] + t[0] * k, p[2] + t[1] * k, w.f).0 != Owner::Enemy
                }) && self
                    .nav
                    .as_ref()
                    .is_none_or(|n| n.safe_ahead(p, t, EDGE_SLIDE_SAFE))
                    && (flat(z.centre, p) < 0.5 || t[0] * out[0] + t[1] * out[1] >= 0.0)
            };
            if let Some(t) = crate::rollout::TURNS
                .iter()
                .map(|(s, c)| [d[0] * c - d[1] * s, d[0] * s + d[1] * c])
                .find(|t| keeps_off(*t))
            {
                want_dir = Some(t);
                said.push("edge slide");
            }
        }
        // Under a planner part no tap with a swim jump of the way near: the tap turns the squid
        // into a kid and the jump has no speed to go at, which the mind's run of the part never
        // lacks
        let keep_jump_speed = jump_keeps_speed(minds, jump_near);
        if sees.begins(w.f as i64, self.way_rest_until as i64) && !keep_jump_speed {
            self.way_paint_until = w.f + crate::hands::tap_window(self.was_swimming);
            self.way_rest_until = self.way_paint_until + THUNDER_REST;
            self.way_pressed = false;
            self.tap_straight = false;
            let takeoff = self
                .jump_ahead(p)
                .filter(|_| jump_near)
                .map(|(a, _)| flat(p, a));
            self.way_reach = crate::hands::tap_reach(self.was_swimming, takeoff);
            said.push("thunder");
        }
        let painting_way = w.f < self.way_paint_until
            && !cannot_wait
            && way.is_some()
            && !keep_jump_speed
            && !saving;
        // Short of its edge the feet wait for the blot, and a wait is a stop: the squid let go, or
        // it slides on onto the ink. What bites now goes first, and what lands soon
        let edge_wait = self.enemy_edge.is_some_and(|k| k <= ENEMY_WAIT_SHORT)
            && landing_soon.is_none()
            && !bite_now
            && !feet.hurry;
        if edge_wait {
            want_dir = None;
            said.push("edge wait");
        }
        // That tap's window: the camera on its point at the fastest turn, as for what is about to bite
        let edge_tapping = painting_way && self.tap_straight && self.enemy_edge.is_some();
        // A squid going somewhere with an aim it does not need yet goes on: firing would stop the swim
        // for less than it gives
        let urgent_swim = (feet.swim && want_dir.is_some() && !walks_anyway) || wall_swim;
        // Going over ground that is a swim: from the stretch of it ahead, not a cell
        let swim_on = want_dir.is_some_and(|d| self.swim_way(w, d, &feet.feet));
        let leaving_top = feet.name == "away" && self.column_under(w).is_some();
        let cancelling = self.r_cancel.is_some();
        let running_from_it = feet.name == "eel_lead"
            && !contract
            && !top.is_some_and(|s| s.class == GunClass::Window)
            && !fc.next_bite().is_some_and(|c| c.t_bite < FLICK_BITE);
        // The run over bare ground wants the camera on the way, for the aim to be there when the
        // tap goes: on what it runs from a tap never got off
        let thunder_way = crate::hands::Thunder {
            way: want_dir.is_some(),
            ..sees
        }
        .runs();
        // A jump keeps its flight: a swim jump over a gap and a small step's jump as a squid, ZL
        // down from the run-up to the landing whatever else is wished, and no shot, which turns the
        // squid into a kid. A kid's jump up a step lets ZL go
        let wall_jump = self
            .wall
            .as_ref()
            .filter(|_| matches!(wall_do, Some(walls::Do::Walk(_) | walls::Do::Jump(_))))
            .and_then(|m| m.jump_squid(w));
        // And a fall over the sea, as a squid: its air steers it back over land better than a
        // kid's, which a shot would make it
        let keeps_flight = self.swim_jump.is_some()
            || wall_jump == Some(true)
            || ((feet.name == "land" || saving) && w.me.under_feet == walls::AIR);
        let step_holds = matches!(wall_do, Some(walls::Do::Walk(_) | walls::Do::Jump(_)))
            && self.wall.as_ref().is_some_and(|m| m.step_near(w));
        // And which of its rules had the trigger, in words, where it is not the gun's own shot ([`Decision::hands`]); and whether a wall's strip had it
        let mut strip_trigger = false;
        let (fire_shot, gun_word) = if up_it || flicking || cancelling || keeps_flight {
            (None, top.map(|_| "gun off for the form"))
        } else if ring_held || ring_paint {
            (top, None)
        } else if step_holds {
            (None, top.map(|_| "gun off for the step"))
        } else if let Some(shot) = wall_shot.filter(|_| !cannot_wait) {
            strip_trigger = true;
            (Some(shot), None)
        } else if thunder_way && !painting_way && !meets {
            (None, top.map(|_| "gun off for the run"))
        } else if painting_way {
            (
                way.map(|d| Shot::paint(GunClass::Paint, self.way_point(p, d))),
                Some("paint shot"),
            )
        } else if running_from_it && want_dir.is_some() {
            // Getting away from what no shot hurts, a shot only takes speed from the feet
            (None, top.map(|_| "gun off for the run"))
        } else if going && !window_now {
            // On its way somewhere it goes: a stop for a shot loses the speed, top speed takes 10 frames to come back
            (None, top.map(|_| "gun off going"))
        } else if urgent_swim
            && !meets
            && top.is_some_and(|s| s.class > GunClass::Throat || feet.hurry || leaving_top)
        {
            // Getting out of something with the feet free, the swim is the answer to what stands by
            // too: it outruns a Chum, and a shot would stop it
            (None, Some("gun off for the swim"))
        } else {
            (top, None)
        };
        said.extend(gun_word);
        // A strip's shots go at the pitch the game's shot law has them meet the side at, its ramp led by the camera's lag
        // ([`walls::WallMove::strip_aim`]); the gun's fit of the pitch is off by up to 2 degrees up there, and a steep shot falls under its line
        let strip = self
            .wall
            .as_ref()
            .filter(|m| strip_trigger && m.is_strip())
            .copied();
        let pitch = strip
            .and_then(|m| m.strip_aim(w))
            .map(|(aim, _)| aim)
            .or(pitch);
        // Whether the strip's trigger was asked of at this present ([`walls::WallMove::strip_trigger`]): else its ramp begins again
        let mut strip_asked = false;
        let lead_of = |s: &Shot| {
            let lead = if s.free {
                0.0
            } else {
                gun::flight_frames(dist(p, s.point)) + LINE_TO_SHOT
            };
            // A Steel Eel's driver led by its own way, the mind's ([`Brain::driver_led`]), not its actor's velocity, by the intercept of the
            // shot's own flight ([`driver_intercept`])
            driver_intercept(p, |t| self.driver_led(w, fc, s, t), None)
                .unwrap_or_else(|| crate::geom::along(s.point, s.vel, lead))
        };
        // Between a step's shots the aim stays down where they go: it can't get there and back in a
        // step's frames
        let stepping = (w.f < self.way_rest_until)
            .then_some(())
            .and(way)
            .map(|d| self.way_point(p, d));
        // The aim stays on what the gun would have next, firing or not, so that it is there when wanted
        let looking = if let Some((_, point)) = feet.thunder {
            // The player's thunder step under a part: the camera held down on its tap's point
            Some(point)
        } else if up_it {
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
                    crate::hands::tap_point(p, d, crate::hands::run_reach(self.was_swimming), 0.0)
                }))
        } else if climbing && fire_shot.is_none() {
            wall_look.or(feet.look)
        } else {
            fire_shot
                .as_ref()
                .map(lead_of)
                .or(top.as_ref().map(lead_of))
                .or(stepping)
                .or(feet
                    .paint_way
                    .map(|d| crate::hands::tap_point(p, d, WADE_AHEAD, 0.0)))
                .or(look)
        };
        if let Some(view) = w.view {
            let forward = view.forward_flat();
            if let Some(dir) = want_dir {
                stick = control::stick_for(&self.camera.view_then(&view), dir, 1.0);
            }
            // A turn back is the stick's, the camera held: the squid turns at once, and a camera
            // swung round as it does slows it. Not while the gun has a shot or a throw is under way
            let v = [w.me.velocity[0], w.me.velocity[2]];
            let free = fire_shot.is_none() && self.throw_under_way.is_none() && !up_it && !climbing;
            self.turn_back = match (self.turn_back, want_dir) {
                (Some((d, from)), Some(dir))
                    if free
                        && d[0] * dir[0] + d[1] * dir[1] >= TURN_BACK_SAME
                        && v[0] * d[0] + v[1] * d[1] < TURN_BACK_DONE
                        && w.f < from + TURN_BACK_MOST =>
                {
                    Some((d, from))
                }
                (_, Some(dir))
                    if free
                        && v[0].hyp(v[1]) >= TURN_BACK_DONE
                        && v[0] * dir[0] + v[1] * dir[1] < -TURN_BACK_FROM =>
                {
                    Some((dir, w.f))
                }
                _ => None,
            };
            if self.turn_back.is_some() {
                said.push("turn back");
            }
            let looking = if self.turn_back.is_some() {
                Some([
                    p[0] + forward[0] * TURN_BACK_AHEAD,
                    p[1] + gun::MUZZLE_UP,
                    p[2] + forward[1] * TURN_BACK_AHEAD,
                ])
            } else {
                looking
            };
            let now = if w.me.aim_pitch.is_finite() {
                w.me.aim_pitch
            } else {
                0.0
            };
            // Where the aim rests with nothing to look at: down in a tap, and after one it stays there
            // for the next, which then takes a frame or two
            let rest = if flick_down || (w.f < self.freed_until && w.me.under_feet != 0 && !minds) {
                FLICK_PITCH
            } else {
                REST_PITCH
            };
            let mut off_way = 0.0;
            // Through a swim jump's flight the camera stays where it was at B, and so does the
            // stick's way with it: turned at its fastest in the air, the stick swung round to keep
            // the way and the flight lost along it
            if self.swim_jump.is_some() {
                said.push("jump camera");
                let (gp, gy) = self
                    .camera
                    .turn(0.0, control::YAW_REST, now, now, w.df, w.now_s);
                gyro = control::gyro_raw(gp, gy);
            } else if let Some(mut point) = looking {
                // Right by the feet the sums swing with every step and a level shot hits all the
                // same: as if it stood a little off, and no turning after what is under the nose
                let close = fire_shot.or(top).is_some_and(|s| !s.free)
                    && pitch.is_none()
                    && flat(point, p) < AIM_CLOSE;
                // The feet go on while the line made now is on its way
                let from = if ring_paint {
                    ring_feet(p, [w.me.velocity[0], w.me.velocity[2]])
                } else if !fire_shot.or(top).is_some_and(|s| s.free) {
                    crate::geom::along(p, w.me.velocity, LINE_TO_SHOT)
                } else {
                    p
                };
                let mut solution = gun::solve(
                    from,
                    forward,
                    if close {
                        let t = toward(p, point);
                        [p[0] + t[0] * AIM_CLOSE, point[1], p[2] + t[1] * AIM_CLOSE]
                    } else {
                        point
                    },
                );
                if ring_paint && pitch.is_some_and(|v| v > solution.pitch + 1e-4) {
                    lobbed = true;
                }
                if close && flat(point, p) < AIM_UNDER_NOSE {
                    solution.bearing = 0.0;
                }
                off_way = solution.bearing;
                // A straight line stopped by an edge or a step: over it, coming down on the far
                // side
                if let Some(s) = fire_shot.or(top).filter(|s| !s.free || ring_held)
                    && let Some(nav) = self.nav.as_ref()
                    && (!line_gets_there(nav, &solution, &s) || (ring_held && !solution.in_reach))
                    && let Some(pitch) = lob_over(nav, &solution, point, s.radius, s.rim.as_ref())
                {
                    solution.pitch = pitch;
                    lobbed = true;
                    // A lob comes down later than a straight shot over the same way: what moves is
                    // led by the lob's own flight, out to where it comes down
                    if !s.free
                        && let Some(frames) =
                            gun::lob_frames(gun::elevation_of(pitch), point[1] - solution.muzzle[1])
                        && frames > gun::flight_frames(dist(p, s.point))
                    {
                        let led =
                            driver_intercept(p, |t| self.driver_led(w, fc, &s, t), Some(pitch))
                                .unwrap_or_else(|| {
                                    crate::geom::along(s.point, s.vel, frames + LINE_TO_SHOT)
                                });
                        let again = gun::solve(p, forward, led);
                        if let Some(pitch) = lob_over(nav, &again, led, s.radius, s.rim.as_ref()) {
                            solution = again;
                            solution.pitch = pitch;
                            point = led;
                        }
                    }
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
                    || feet.thunder.is_some()
                    || clearing
                    || edge_tapping
                {
                    control::YAW_CAP
                } else {
                    control::YAW_AIM
                };
                // A shot at the pitch the aim has now passing what it is for by more than its width: the pitch closed at once
                self.camera.fast = fire_shot.is_some_and(|s| {
                    !s.free && !lobbed && gun::passes_off(solution.muzzle, point, now) > s.radius
                });
                if let Some(s) = fire_shot {
                    // A shot on the swim goes with the aim down there, and once pressed goes its frames, the aim moving as it may: it is out by then, wherever
                    let swim_shot = painting_way && self.was_swimming && !lane;
                    // The run's tap goes with the camera as far off the way as its strip of paint still holds the swim to the next one
                    // ([`thunder_cone`])
                    let cone = thunder_way && painting_way && s.foe.is_none();
                    let pitch_off = ((wanted - now) * gun::ELEVATION_PER_PITCH).abs();
                    // Its pitch on by the angle, or the flight at the pitch the aim has now passing within the target's width of it; a free
                    // shot's by the one rule with the hands' tap ([`crate::hands::free_shot_on`])
                    let on = if strip.is_some() {
                        strip_asked = true;
                        self.wall
                            .as_mut()
                            .is_some_and(|m| m.strip_trigger(w, true, solution.bearing, pitch_off))
                    } else if s.free {
                        crate::hands::free_shot_on(solution.bearing, pitch_off, cone, swim_shot)
                    } else {
                        let tolerance = s.radius.atan2(solution.along).to_degrees().max(1.5);
                        let bearing_on = if cone {
                            tolerance.max(thunder_cone())
                        } else {
                            tolerance
                        };
                        solution.bearing.abs() <= bearing_on
                            && (pitch_off <= tolerance * 1.3
                                || (!lobbed
                                    && gun::passes_off(solution.muzzle, point, now) <= s.radius))
                            && (!swim_shot || pitch_off <= THUNDER_AIM_ON)
                    };
                    // A charge goes up while the aim comes round: it is the letting go that wants the aim on
                    let charging = !s.free
                        && gun::weapon().fire == gun::Fire::Charge
                        && solution.bearing.abs() <= HOLD_AIM
                        && pitch_off <= HOLD_AIM;
                    // Standing or backing with what comes in reach, the trigger stays down as the
                    // aim goes from one to the next
                    let coming_round = solution.bearing.abs() > HOLD_AIM || pitch_off > HOLD_AIM;
                    let holds = !s.free
                        && s.foe.is_some()
                        && !coming_round
                        && (minds
                            || ((clearing || want_dir.is_none())
                                && solution.bearing.abs() <= HOLD_AIM
                                && pitch_off <= HOLD_AIM));
                    // Not into the basket: a shot at what is behind it does nothing, the arc as the
                    // aim is now meeting it first
                    let meets_basket =
                        s.foe.is_some() && !s.free && self.shot_meets_basket(w, s.point, s.foe);
                    // Nor into the Steel Eel's head or body: the shot the aim as it is would fire
                    // meeting them before its point is spent on them, whatever it is for, paint too
                    let into_eel = self.shot_into_eel(w, &s);
                    // At a Steel Eel's driver the trigger is the shot the aim as it is would fire,
                    // its only rule: down while that meets the driver before the stage and the
                    // Eel's own boxes, else up, the mind's own rule
                    let eel_rule = if s.free {
                        None
                    } else {
                        self.driver_shot_rule(w, fc, s.foe)
                    };
                    let eel_held = eel_rule == Some(false);
                    // The mind's gun fires within the drive's hold of the trigger whatever the target's width and the feet (`rollout::look_fires`)
                    let minds = solution.bearing.abs() <= HOLD_AIM && pitch_off <= HOLD_AIM;
                    let fires = eel_rule.unwrap_or(
                        on || holds
                            || charging
                            || ring_held
                            || ring_paint
                            || (swim_shot && self.way_pressed),
                    ) && !s.hold_fire
                        && !meets_basket
                        && !into_eel;
                    if s.foe.is_some() && !fires && minds {
                        said.push(if s.hold_fire {
                            "shot held for its window"
                        } else if meets_basket {
                            "shot held off the basket"
                        } else if into_eel {
                            "shot held off the Eel's head"
                        } else if eel_held {
                            "shot held off the Eel's body"
                        } else {
                            "shot held for the aim"
                        });
                    }
                    if fires {
                        if swim_shot && !self.way_pressed {
                            self.way_pressed = true;
                            let (until, rest) = crate::hands::swim_pressed(w.f as i64);
                            self.way_paint_until = until as u64;
                            self.way_rest_until = rest as u64;
                            if self.enemy_edge.is_some() {
                                self.enemy_tap_until = self.way_rest_until;
                            } else {
                                self.way_reach = THUNDER_SWIM_UNDER;
                                self.way_side = -self.way_side;
                            }
                        }
                        // The edge's tap from feet not on the swim: once its trigger is down the wait is for its blot alone, as on the swim
                        if edge_tapping && s.class == GunClass::Paint && !self.edge_pressed {
                            self.edge_pressed = true;
                            if !swim_shot {
                                self.way_paint_until = w.f + THUNDER_PAINT;
                                self.way_rest_until = w.f + THUNDER_SHOT_LANDS;
                                self.enemy_tap_until = self.way_rest_until;
                            }
                        }
                        thunder |= swim_shot;
                        fired = true;
                        self.firing_at = Some(w.f);
                        pulled = true;
                        if self.pull(w, on, s.free) {
                            buttons.push("zr");
                        }
                        if let Some(foe) = s.foe {
                            self.last_shot =
                                w.foes.iter().find(|f| f.key() == foe).map(|f| (s, f.pos));
                            self.last_shot_f = w.f;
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
                        // The ring reads the map. Holding ZR through a turn says nothing about where the shot landed.
                        if !ring_paint && s.free && (on || !ring_held) {
                            self.mark_shot(w, solution.along, s.point);
                            if s.class == GunClass::Paint {
                                self.mark_strip(w, solution.along, s.point);
                                if self.paint_watch.is_none() {
                                    self.paint_watch = Some((w.f + PAINT_JUDGED, w.me.paint));
                                }
                            }
                        } else if !ring_paint {
                            self.mark_strip(w, solution.along, s.point);
                        }
                    }
                }
                // Decide whether to fire against the current target first. Only the
                // pitch command can arrive late enough to serve the following shot.
                let camera_pitch = wanted;
                let (gp, gy) =
                    self.camera
                        .turn(solution.bearing, cap, now, camera_pitch, w.df, w.now_s);
                gyro = control::gyro_raw(gp, gy);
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
        // Its paint is counted by what actually went:ly the frames the strip's own shot had the
        // trigger
        let sweep_counts = strip_trigger && err.1.abs() <= SWEEP_FOLLOWS;
        if let Some(wall) = self.wall.as_mut().filter(|m| m.is_strip()) {
            if !strip_asked {
                wall.strip_trigger(w, false, 0.0, 0.0);
            }
        } else if fired
            && wall_shot.is_some()
            && sweep_counts
            && let Some(wall) = self.wall.as_mut()
        {
            wall.fired(w.df, err.1);
        }
        // What each shot meets, as the aim is now: the basket, the stage, a Fish Stick, a Salmonid in front of its target, or nothing
        let blocked = if fired {
            let at = fire_shot.or(top);
            let met = self.shot_meets(w, at.map(|s| s.point), at.and_then(|s| s.foe));
            let k = BLOCKS.iter().position(|b| *b == met).unwrap_or(0);
            self.shots_blocked[0][k] += 1;
            if ring_held || ring_paint {
                self.shots_blocked[1][k] += 1;
            }
            met
        } else {
            ""
        };
        // Being stuck: a jump, then the place is marked as blocked. Not on a column: the terrain has none
        let moving = want_dir.is_some();
        // Under a planner part a stop short of the part's place is the executor's news, and the plan is made again ([`crate::executor`])
        if moving && !matches!(feet.feet, Feet::Climb(_)) && wall_do.is_none() && !minds {
            if flat(self.moved_from.0, p) > STUCK_MOVED {
                self.moved_from = (p, w.f);
                self.stuck_count = 0;
            } else if w.f > self.moved_from.1 + STUCK_AFTER {
                self.moved_from = (p, w.f);
                self.stuck_count += 1;
                // A jump does nothing against the enemy's ink, and in the air the feet can't steer
                if feet.layer != Layer::Survive && !enemy_here {
                    self.jump_until = w.f + walls::JUMP_HOLD;
                    said.push("stuck jump");
                }
                if self.stuck_count >= 2
                    && let (Some(nav), Some(dir)) = (self.nav.as_mut(), want_dir)
                {
                    nav.block([p[0] + dir[0], p[1], p[2] + dir[1]], w.f + 600);
                    self.path.clear();
                    self.path_f = 0;
                    said.push("stuck block");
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
        // A press, then a release, so that each is a press
        if matches!(hands, Hands::A | Hands::AB) && w.f % (A_PRESS * 2) < A_PRESS && !(w.taking) {
            buttons.push("a");
            if hands == Hands::AB && !buttons.contains(&"b") {
                buttons.push("b");
            }
        }
        // A squid goes through a grate, and at high tide what lies under one is the sea (seen: full HP,
        // on a grate, drowned); so no squid on one, or a step from one
        let grate = self.grate_near(
            p,
            if climbing || feet.name == "land" || jump_near || saving {
                None
            } else {
                want_dir
            },
        );
        // Never a squid on the enemy's ink: it hardly moves there, the tap's the way out. Going
        // anywhere over our ink it swims until a shot is there to be had: the aim goes on all the
        // same, and the ink comes back . Standing on our ink with nothing to fire at, a
        // squid fills the tank, and the feet stay as they were
        let fills = !moving
            && feet.feet == Feet::Stay
            && w.me.under_feet == 0
            && w.me.ink < 1.0
            && fire_shot.is_none()
            && hands == Hands::None
            && !throw_aimed
            // Not with speed left: a squid stopped by nothing slides on, and off a Fish Stick's top
            && speed_now < CANCEL_SPEED
            // Under a planner part only where its feet swim: the mind's stay with a gun of its own has the kid stand, and the tank as it is
            && (!minds || feet.swim);
        // Never a squid on bare ground but for a hop or a tap's follow-through: it is slower than a
        // walk
        let bare = !matches!(w.me.under_feet, 0 | 2 | walls::AIR) && !walls::on_wall(w);
        // A shot on the swim goes with ZL still down: it overrides the squid for a moment, and as
        // ZR lets go the swim is there at once
        let on_the_swim = painting_way && self.was_swimming && fired && !flicking && !lane;
        // And it goes on after it, the shot still to land under the feet
        let shot_landing =
            self.was_swimming && self.way_pressed && w.f < self.way_rest_until && !flicking;
        let swim_on = swim_on || shot_landing;
        // Under a planner part a squid only where the mind's is, on our ink, in the air and on the enemy's at speed: on bare ground its feet
        // walk, or go the run's chain
        let swim_on = swim_on && !(minds && bare);
        // A wall's jump from a swim, on our ink, and a squid through the air: from a squid it gets
        // onto a step's top far more often
        let jump_swims = matches!(wall_do, Some(walls::Do::Walk(_) | walls::Do::Jump(_)))
            && wall_jump.is_none()
            && (w.me.under_feet == 0 || (w.me.under_feet == walls::AIR && self.was_swimming));
        let swim = keeps_flight
            || (wall_jump != Some(false)
                && !grate
                && !edge_wait
                && (!enemy_here || swim_on)
                && (!fired || on_the_swim)
                && hands != Hands::HoldR
                && !clearing
                && !(wall_swim && !wall_squid)
                && ((feet.swim && (!bare || swim_on))
                    || fills
                    || self.swim_jump.is_some()
                    || jump_swims
                    || (swim_on && !matches!(feet.feet, Feet::Climb(_)))
                    || (w.f < self.freed_until && w.me.under_feet == 0 && !minds))
                && (moving || feet.feet == Feet::Stay || feet.swim));
        if swim {
            buttons.push("zl");
        }
        // The squid and the kid against what the part asked of the feet ([`Decision::hands`])
        let own_swim = feet.swim && (!bare || swim_on) && moving;
        if swim && !keeps_flight {
            if fills && !own_swim {
                said.push("fills");
            } else if w.f < self.freed_until && w.me.under_feet == 0 && !own_swim {
                said.push("freed squid");
            } else if bare && !jump_swims {
                said.push("squid on bare");
            }
        }
        if !swim && feet.swim && moving && w.me.under_feet == 0 && !fired {
            said.push(if grate {
                "kid by a grate"
            } else if edge_wait {
                "kid at the edge"
            } else {
                "kid on our ink"
            });
        }
        // Stopping from a swim with a shot to fire, a shot as ZL lets go takes half the frames and
        // two thirds of the slide
        let speed = w.me.velocity[0].hyp(w.me.velocity[2]);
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
            said.push("slide shot");
        }
        self.was_swimming = swim || sliding;
        // A squid at speed that wants another way: a roll, ZL and the stick flicked over, then B.
        // What the player does a dozen times a wave
        let rolling = w.f < self.roll_until;
        // A roll earns its place: a turn on a way somewhere long enough to take its arc, or from
        // what is on the feet's heels, and never on a wait Nor under a planner part
        // ([`Proposal::turns_as_the_mind`]): its runs in the mind have no roll, their squid turning
        // at speed by the steering's fast branch (`rollout`'s `STEER_FAST`, which the cancel below
        // takes), and a roll's arc, which nothing steers, goes off the mind's way
        let rolls_worth = !feet.turns_as_the_mind
            && (feet.hurry
                || feet.name == "guard"
                || feet.name == "away"
                || feet.name == "under_fire"
                || (feet.layer != Layer::Idle && self.way_left(p, &feet.feet) >= ROLL_REACH));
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
            said.push("roll");
        }
        // What fires nothing and spends nothing: R as ZL lets go, the throw's stance taking the
        // speed, and ZL again with R still down taking the stance back, R let go under it
        if w.held > self.held_was {
            self.picked_f = w.f;
        }
        self.held_was = w.held;
        let v = [w.me.velocity[0], w.me.velocity[2]];
        let basket_behind = w.basket.is_some_and(|b| {
            let to = toward(p, b);
            v[0] * to[0] + v[1] * to[1] < 0.0
        });
        // Not under a planner part: its mind has none, and with R down the gun of its next part was
        // silent for 20 frames
        let pickup_cancel = !minds
            && self.r_cancel.is_none()
            && w.held > 0
            && w.f <= self.picked_f + PICKUP_CANCEL_WITHIN
            && speed >= CANCEL_SPEED
            && basket_behind
            && (w.squid() || TO_HUMAN.contains(&w.me.motion))
            && hands == Hands::None
            && !throw_aimed
            && !climbing
            && w.me.under_feet != walls::AIR;
        if pickup_cancel {
            self.roll_until = 0;
            self.roll_b_until = 0;
            buttons.retain(|b| *b != "b");
            said.push("pickup cancel");
        }
        if pickup_cancel
            || (self.r_cancel.is_none()
                && fire_shot.is_none()
                && !(w.f < self.roll_until)
                && w.f >= self.r_cancel_next
                && w.f >= self.zr_f + R_CANCEL_AFTER_SHOT
                && w.squid()
                && w.me.under_feet != walls::AIR
                // A turn's cancel not under a planner part: its mind turns the squid by the steering, the stop's by the fast branch the cancel takes
                && ((stopping && !sliding) || (at_speed && turning.is_some() && !minds)))
        {
            self.r_cancel = Some(RCancel {
                began_f: w.f,
                let_go_f: None,
            });
            self.r_cancel_next = w.f + R_CANCEL_AGAIN;
        }
        // A cancel begun is finished: R let go on the way is a bomb, whatever came up meanwhile.
        // Only a real bomb takes it over
        if hands == Hands::HoldR {
            self.r_cancel = None;
        }
        if let Some(cancel) = self.r_cancel.as_mut() {
            said.push("r cancel");
            let n = w.f - cancel.began_f;
            buttons.retain(|b| *b != "zl" && *b != "zr" && *b != "a");
            // In the air there is no ground speed to take: the squid again at once, which keeps the
            // flight, the throw's stance a kid's
            if n >= R_CANCEL_ZL || w.me.under_feet == walls::AIR {
                buttons.push("zl");
            }
            // R goes once the game has taken ZL: a squid again. Till then letting it go is a throw,
            // whatever else is down
            if cancel.let_go_f.is_none()
                && n >= (R_CANCEL_ZL + R_CANCEL_BOTH).max(R_THROWS_BEFORE)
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
        if rolling && self.roll_until > 0 {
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
            && !minds
            && let Some(view) = w.view
        {
            let right = view.right_flat();
            let side = if err.0.is_finite() && err.0.abs() > NUDGE_AIM_OFF {
                err.0.signum()
            } else if (w.f / NUDGE_FRAMES).is_multiple_of(2) {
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
                stick = control::stick_for(&self.camera.view_then(&view), d, NUDGE_PUSH);
                said.push("nudge");
            }
        }
        let wall_zl = !wall_swim || (wall_squid && fire_shot.is_none());
        if climbing && wall_zl && !grate && !enemy_here && !flicking {
            buttons.retain(|b| *b != "zr");
            if !buttons.contains(&"zl") {
                buttons.push("zl");
            }
        }
        // The player's thunder step under a part has ZL and ZR, one rule with the hands'
        if let Some((x, _)) = feet.thunder {
            buttons.retain(|b| *b != "zl" && *b != "zr");
            if x.zl {
                buttons.push("zl");
            }
            if x.zr {
                buttons.push("zr");
                self.zr_f = w.f;
                fired = true;
                thunder = !feet.feet_tap;
            }
            self.was_swimming = x.zl;
            said.push(if feet.feet_tap {
                "feet tap"
            } else {
                "thunder step"
            });
        }
        // The hands the mind ran the part by have the stick and the buttons; the camera stays the
        // drive's, on what they fire at. The drive's own as they were, for the check
        if let Some(x) = feet.exact {
            buttons.clear();
            if x.zl {
                buttons.push("zl");
            }
            if x.zr {
                buttons.push("zr");
            }
            if x.b {
                buttons.push("b");
            }
            want_dir = x.way;
            if let Some(view) = w.view {
                stick = x.way.map_or(control::stick_rest(), |d| {
                    control::stick_for(&self.camera.view_then(&view), d, 1.0)
                });
            }
            self.was_swimming = x.zl;
        } else if let Some(x) = feet.track {
            // The tracked thunder tap has both triggers down. An ordinary swim still releases the gun.
            buttons.retain(|b| *b != "zl" && !(x.zl && !x.zr && *b == "zr"));
            if x.zl {
                buttons.push("zl");
            }
            want_dir = x.way;
            if let Some(view) = w.view {
                stick = x.way.map_or(control::stick_rest(), |d| {
                    control::stick_for(&self.camera.view_then(&view), d, 1.0)
                });
            }
            self.was_swimming = x.zl;
            said.push("on the track");
        }
        // Compose A after the movement and gun overrides. A dedicated throw or
        // jump owns its buttons, and carrying alone must never turn off ZR.
        if feet.name == "plan"
            && hands == Hands::None
            && !throw_aimed
            && !climbing
            && buttons.iter().all(|b| matches!(*b, "zl" | "zr"))
            && self.pass_bank_now(w)
        {
            buttons.push("a");
            said.push("bank on the way");
        }
        if self.task != feet.name {
            self.task_since = w.f;
        }
        self.task = feet.name;
        self.asked = want_dir;
        said.extend(core::mem::take(&mut self.hands_said));
        let idle = !moving && !fired && hands == Hands::None && !swim && !cancelling;
        let swim = buttons.contains(&"zl");
        Decision {
            special: None,
            swim_jump: self.swim_jump.is_some(),
            leap: leap_word,
            run_up: w.f < self.jump_back_until,
            thunder,
            enemy_edge: self.enemy_edge,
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
            blocked,
            flick: self
                .flick
                .map_or(0, |f| if f.tap_until.is_some() { 2 } else { 1 }),
            wall: wall_do.and(self.wall.map(|m| m.stage)),
            wall_rise: wall_do.and(
                self.wall
                    .filter(|m| m.up.hold.is_none())
                    .map(|m| m.up.top[1] - m.up.base[1]),
            ),
            action: Action {
                buttons,
                left_stick: Some(stick),
                gyro: Some(gyro),
            },
            asked: want_dir,
            gun_on: self
                .gun_aim
                .filter(|(_, f, _)| *f == w.f)
                .map(|(key, _, from)| (key, fires_in(w.f, from) <= GUN_NOW)),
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
            hands: said,
        }
    }

    /// Where a shot along the way goes: so far ahead, and on the swim to the side the taps are on
    fn way_point(&self, p: [f32; 3], d: [f32; 2]) -> [f32; 3] {
        let side = if self.was_swimming && !self.tap_straight {
            self.way_side
        } else {
            0.0
        };
        crate::hands::tap_point(p, d, self.way_reach, side)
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

    /// Whether the way ahead is one to swim: by the stretch of it and with a hold on what is a swim
    /// already, so that a cell's doubt neither ends a swim nor starts a walk, and it lets go only
    /// for what really stops a squid. A squid at speed goes on over a patch of the enemy's with
    /// ours beyond it; on bare ground it starts only with a stretch of ours at its feet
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
                let seg = dx.hyp(dz);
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
        let speed = w.me.velocity[0].hyp(w.me.velocity[2]);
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
            // A little of the enemy's under a swim at speed takes little from it, and a shot along
            // the way is the next patch
            2 => at_speed && (soon || w.f < self.way_rest_until),
            walls::AIR => swimming,
            _ => {
                !crawling
                    && ((swimming && (own[0] || own[1]))
                        || (own[0] && own.iter().filter(|o| **o).count() >= SWIM_STARTS))
            }
        }
    }

    /// What a bite's knock carries the feet by at a row, beside their own velocity: what they went
    /// a frame over the last rows since the bite less that (`c+124`, which the row has and the
    /// knock is no part of), its way and its pace the last frame, by the law's fall of it
    fn blown_now(&self, w: &World) -> Option<([f32; 2], f32)> {
        if w.f >= self.knocked_until {
            return None;
        }
        let since = self.knocked_from.saturating_sub(1);
        let (q, from) = self.feet_trail.iter().find(|(_, f)| *f >= since)?;
        let (p, to) = self.feet_trail.last()?;
        let frames = to.saturating_sub(*from) as f32;
        if frames < 1.0 {
            return None;
        }
        let own = w.me.velocity;
        let by = [
            (p[0] - q[0]) / frames - own[0],
            (p[2] - q[2]) / frames - own[2],
        ];
        let fall = crate::rollout::EEL_KNOCK_DECAY;
        let last = fall.powf(frames - 1.0) * frames * (1.0 - fall) / (1.0 - fall.powf(frames));
        let pace = by[0].hyp(by[1]) * last;
        (BLOWN_LEAST..CARRIED_MOST)
            .contains(&pace)
            .then(|| (unit2(by), pace))
    }

    /// Whether the feet are on a grate or are about to be
    pub(crate) fn grate_near(&self, p: [f32; 3], dir: Option<[f32; 2]>) -> bool {
        let Some(nav) = &self.nav else { return false };
        let grid = &nav.grid;
        if grid.grate(p[0], p[1], p[2]) {
            return true;
        }
        // Nor toward the sea: a squid carries on a good way once it is let go, and a way along it
        // has its corners: within a unit of the sea the player's on ZL 70% of the frames, but with
        // a swim allowed there the bot's speed took it past them
        dir.is_some_and(|d| {
            GRATE_LOOK.iter().any(|r| {
                let (x, z) = (p[0] + d[0] * r, p[2] + d[1] * r);
                grid.grate(x, p[1], z) || nav.is_shore(x, z)
            })
        })
    }

    /// What a row's feet stand on as the chasers' point has it, for the lessers'
    /// point: in the air by the paint's class, held on a wall a squid with no face of the mesh
    /// within half a unit under them, on a Fish Stick's top, and on a moving body as they were
    /// through the air ([`crate::navtable::Support::on_body`])
    fn feet_support_of(
        &self,
        w: &World,
        t: &crate::navtable::NavTable,
    ) -> crate::navtable::Support {
        let p = w.pos();
        let air = w.me.under_feet & 1 == 1;
        let out = crate::walls::swims_up(w);
        let wall = out.is_some()
            || !air && w.squid() && t.faces_over(p).first().is_none_or(|f| f.1[1] < p[1] - 0.5);
        let on_top = !air && self.top_under(p).is_some();
        crate::navtable::Support {
            air,
            wall,
            out: out.unwrap_or_default(),
            dynamic: crate::navtable::Support::on_body(self.les_body, air, wall, on_top),
        }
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
            // A shot near the feet paints what it flies over and runs on: 4 units and more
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

    /// A shot at something at about the feet's level paints what it flies over too: the map's word
    /// "nobody's" hid our ink on 47% of the steps it was asked about. A guess: the feet's reading
    /// wipes it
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
            Feet::Dir(d) if feet.hands_as_the_mind => {
                self.turn_as_the_mind(w, *d, feet.paints_ahead)
            }
            Feet::Dir(d) => {
                let steered = self.steer(p, *d);
                if steered[0] * d[0] + steered[1] * d[1] < TURNED_COS {
                    self.hands_said.push("steered");
                }
                Some(steered)
            }
            Feet::Climb(d) => Some(*d),
            Feet::To(goal, radius) => {
                if flat(p, *goal) <= *radius {
                    self.path.clear();
                    return None;
                }
                // The way it was weighed by: to the takeoff, the look ahead seeing to the rest
                if let Some((from, to)) = feet.over {
                    self.path = vec![from, to];
                    self.path_goal = Some(feet.feet.clone());
                    self.path_f = w.f;
                    return Some(toward(p, from));
                }
                let searched = self.paths_searched;
                self.make_path(w, fc, &feet.feet);
                if self.paths_searched > searched {
                    self.hands_said.push("own path");
                }
                match self.next_on_path(p) {
                    // A planner part's way along its path as the mind's run goes it: to the next of its points more than a unit off, turned
                    // as the mind's step turns
                    Some(d) if feet.hands_as_the_mind => {
                        let d = crate::rollout::path_next(&self.path, p)
                            .map(|q| toward(p, q))
                            .filter(|t| *t != [0.0, 0.0])
                            .unwrap_or(d);
                        self.turn_as_the_mind(w, d, feet.paints_ahead)
                    }
                    Some(d) => {
                        let dry = self.stay_dry(p, d);
                        if dry[0] * d[0] + dry[1] * d[1] < TURNED_COS {
                            self.hands_said.push("steered");
                        }
                        Some(dry)
                    }
                    // No path to it, as for what lies on something the terrain lacks: straight at
                    // it, the steering keeping to dry land, unless it is over the water. Near, even
                    // by a shore
                    None if flat(p, *goal) < NO_PATH_NEAR
                        || self
                            .nav
                            .as_ref()
                            .is_some_and(|n| !n.is_shore(goal[0], goal[2])) =>
                    {
                        self.hands_said.push("no path, straight");
                        let d = toward(p, *goal);
                        if feet.hands_as_the_mind {
                            self.turn_as_the_mind(w, d, feet.paints_ahead)
                        } else {
                            Some(self.steer(p, d))
                        }
                    }
                    // Nothing stands waiting for a way that is not there: the next wish has the
                    // feet for a while
                    None => {
                        self.no_way.retain(|(_, until)| *until > w.f);
                        self.no_way.push((feet.name, w.f + NO_WAY_FOR));
                        self.hands_said.push("no way");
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

    /// The path under way is as good as made now: the plan's is not looked for again
    pub(crate) fn keep_path(&mut self, f: u64) {
        self.path_f = f;
    }

    /// The tap at the feet on the enemy's ink waits, and the squid it frees them into ends: a tap not pressed yet is let go and none begins
    /// at this present (`crate::executor`: the plan's gun on a lesser, which the planner's mind has neither take from it)
    pub(crate) fn tap_waits(&mut self, f: u64) {
        if self.flick.is_some_and(|k| k.tap_until.is_none()) {
            self.flick = None;
        }
        self.flick_next = self.flick_next.max(f + 1);
        self.freed_until = self.freed_until.min(f);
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
        self.paths_searched += 1;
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
        // A lesser on the way costs the frames its kill takes, as the look's carry has it (`Forecast::way_risk`)
        let cell = nav.grid.cell;
        let risk = |q: [f32; 3], t: f32| fc.way_risk(q, t, cell);
        let from = w.pos();
        // A way out once taken is kept: going back costs more, so only a much shorter one turns the feet.
        // Missiles land where the feet were 49 frames ago: a straight run leaves each behind
        let late = self.way_of_late;
        let out_risk = |q: [f32; 3], t: f32| {
            let back = (q[0] - from[0]) * late[0] + (q[2] - from[2]) * late[1] < 0.0;
            fc.risk(q, t)
                + if back {
                    WAY_BACK * late[0].hyp(late[1])
                } else {
                    0.0
                }
        };
        let search = |nav: &mut Nav| match wish {
            Feet::To(goal, radius) => {
                let (goal, radius) = (*goal, *radius);
                // A place on the ground is got to on its level: the foot of a step is as near it
                // flat as its top
                let on_ground = nav
                    .grid
                    .ground(goal[0], goal[1] + 0.5, goal[2])
                    .is_some_and(|g| (g - goal[1]).abs() < GOAL_ON_GROUND);
                let done = move |q: [f32; 3], _: f32| {
                    flat(q, goal) < radius && (!on_ground || q[1] > goal[1] - GOAL_LEVEL)
                };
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
                // A way out up a step goes as often as the jump does: a miss is the zone at its
                // foot
                let missed = |q: [f32; 3], t: f32| fc.zone_risk(q, t);
                nav.route_out(from, f, 600.0, &speed, &out_risk, &missed, &done, &|_| 0.0)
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
            // A rise the feet are past already is behind them, what is left of a path made before
            // they got up it
            .filter(|up| !up.passed(p))
    }

    /// A wall that did not go is left out of the ways for a while
    pub(crate) fn leave_wall(&mut self, top: [f32; 3], f: u64) {
        self.walls_left.retain(|(_, until)| *until > f);
        self.walls_left.push((top, f + UP_FAILED_FOR));
        if let Some(nav) = self.nav.as_mut() {
            nav.fail_up(top, f + UP_FAILED_FOR);
        }
    }

    /// Whether a wall of this top was given up on and stays left: a top near it on its level, as the wall's moves are matched (a small step's
    /// top 1.8 off a Fish Stick's axis is no part of its column 8 above it)
    pub fn wall_left(&self, top: [f32; 3], f: u64) -> bool {
        self.walls_left.iter().any(|(t, until)| {
            f < *until && flat(*t, top) < UP_SAME && (t[1] - top[1]).abs() < UP_SAME_LEVEL
        })
    }

    /// The Fish Stick whose column a wall's top is, down, with a reading of its paint
    fn column_read<'w>(&self, w: &'w World, top: [f32; 3]) -> Option<&'w Foe> {
        // Down, its fish gone or not: its eggs lie up there after them, and so do most climbs
        w.foes.iter().find(|s| {
            s.raw.kind == KIND_PILLAR
                && crate::tactics::landing_of(s).is_none()
                && flat(s.pos, top) < 1.0
                && self.paint.column_side(s.raw.record, 0, 0.0, 0.0).is_some()
        })
    }

    /// The post of a Fish Stick whose top is at `top`, for its strip: its foot on its axis and its
    /// forward standing; while it drops, where it will land (its aim, [`walls::POST_OVER_AIM`] over
    /// it), its forward and the frame it will be down at by its foot's height over there
    /// ([`walls::drop_frames`])
    pub(crate) fn strip_post(
        w: &World,
        top: [f32; 3],
    ) -> Option<([f32; 3], [f32; 2], Option<u64>)> {
        let s = w.foes.iter().find(|s| {
            s.raw.kind == KIND_PILLAR
                && s.alive()
                && match crate::tactics::landing_of(s) {
                    None => flat(s.pos, top) < 1.0,
                    Some(q) => s.raw.behaviour_state == walls::POST_DROPPING && flat(q, top) < 1.0,
                }
        })?;
        let forward = [s.raw.forward[0], s.raw.forward[2]];
        Some(match crate::tactics::landing_of(s) {
            None => (s.pos, forward, None),
            Some(q) => {
                let axis = [q[0], q[1] + walls::POST_OVER_AIM, q[2]];
                let frames = walls::drop_frames(s.pos[1] - axis[1]).round() as u64;
                (axis, forward, Some(w.f + frames))
            }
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
        let moving = self.wall.as_ref().filter(|m| {
            flat(m.up.top, top) < UP_SAME && (m.up.top[1] - top[1]).abs() < UP_SAME_LEVEL
        });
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
        let same = |m: &WallMove| {
            flat(m.up.top, top) < UP_SAME && (m.up.top[1] - top[1]).abs() < UP_SAME_LEVEL
        };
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

    /// Recent shots beat an older atlas, but not an updated reading on that lane.
    fn strip_current(&self, m: &WallMove, f: u64) -> bool {
        m.painted_f.is_some_and(|at| {
            f < at + STRIP_LASTS
                && (!m.up.ink_wall()
                    || self.paint.ink().is_none_or(|map| at > map.f)
                    || crate::wall_ink::held(&self.paint, &m.up).is_none_or(|y| y >= m.up.top[1]))
        })
    }

    pub(crate) fn stage_ink(&self, up: &walls::Up, f: u64) -> Option<f32> {
        if !up.ink_wall() {
            return None;
        }
        if self.strips.iter().any(|m| {
            m.up.ink_wall() && crate::wall_ink::same_lane(&m.up, up) && self.strip_current(m, f)
        }) {
            return Some(up.top[1]);
        }
        crate::wall_ink::held(&self.paint, up)
    }

    /// How long the feet have been at rest
    pub(crate) fn rested(&self, f: u64) -> u64 {
        self.rest.map_or(0, |(_, since)| f.saturating_sub(since))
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
        // A jump that has come down is over, acted on this frame or not
        if let Some(m) = self.wall.as_mut() {
            m.see(w);
        }
        if self
            .wall
            .is_some_and(|m| m.ink_swim() && m.up.supported_at_top(w))
        {
            self.shelve();
            self.path_f = 0;
            return None;
        }
        // What is about to hit comes first, on a wall too: down, or along it. But a jump goes on to
        // its landing
        let committed = self
            .wall
            .is_some_and(|m| m.jumping(w) || m.finishing_ink_swim(w))
            || (feet.layer != Layer::Survive && self.wall.is_some_and(|m| m.committed(w)));
        if !committed {
            let up = asked?;
            let ink_wall = up.ink_wall();
            // Another side of a Fish Stick is another wall, its texture telling them apart
            let same_wall = |m: WallMove| {
                if ink_wall {
                    return m.up == up;
                }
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
                    .position(|m| !ink_wall && m.up.same(&up, UP_SAME))
                    .filter(|_| self.column_word(w, up).is_none());
                self.wall = Some(match strip {
                    Some(at) => self.strips.swap_remove(at).painted_again(w.f),
                    None => WallMove::new(up, w.f),
                });
                // A Fish Stick's side is painted by its strip's shots ([`walls::strip_climb`]),
                // standing or with `=2` dropping
                if walls::strip_climb()
                    && let Some((axis, forward, land_f)) = Self::strip_post(w, up.top)
                    && let Some(m) = self.wall.as_mut()
                {
                    m.strip_on(axis, forward, land_f);
                }
            }
            // Its post where the rows have it now: a dropping one comes down
            if let Some(m) = self.wall.as_mut().filter(|m| m.is_strip())
                && let Some((axis, forward, land_f)) = Self::strip_post(w, m.up.top)
            {
                m.strip_lands(axis, forward, land_f);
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
            let ink_wall = wall.up.ink_wall();
            let held = if ink_wall {
                self.stage_ink(&wall.up, w.f)
            } else {
                self.paint.wall_held(face, out, foot + WALL_LOOK_FROM, top)
            };
            if let (Some(held), Some(wall)) = (held, self.wall.as_mut()) {
                if ink_wall {
                    wall.ink_says(held, w);
                } else {
                    wall.map_says(held, w);
                }
            }
        }
        // Its lane painted: what the map's ways reckon it at from now, a swim and no more, so that
        // the place it goes up to is not left for one that is no nearer once the paint is done
        if let Some(m) = self.wall.as_ref()
            && !m.ink_from_map_only()
            && let Some(at) = m.painted_f
            && let Some(nav) = self.nav.as_mut()
        {
            nav.painted_up(m.up.base, m.up.top, w.f, at + STRIP_LASTS);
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
                let ink_swim = wall.ink_swim();
                self.wall_note = Some((
                    w.f,
                    format!("left a wall at y {:.1} of {:.1}: {reason}", p[1], up.top[1]),
                ));
                // Its ink is still on it: kept, for what it is worth to the next try
                if ink_swim {
                    self.wall = None;
                    self.ink_wall_failed(w, up, reason);
                } else {
                    self.shelve();
                }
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
            // Hunted, the feet don't stop to paint a wall: another way, and this one for a while
            // not
            walls::Do::Paint(_)
                if feet.hurry
                    || (feet.layer == Layer::Survive
                        && !matches!(feet.feet, Feet::Wall(up) if up.same(&wall.up, UP_SAME))) =>
            {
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

    /// The walls whose strips the hands painted and keep ([`Brain::strips`], within
    /// [`STRIP_LASTS`]) as the mind's runs begin with them ([`Brain::kept_strips`]), and the
    /// planner's thread told before an ask
    pub(crate) fn tell_strips(&mut self, f: u64) {
        self.kept_strips = self
            .strips
            .iter()
            .filter(|m| self.strip_current(m, f))
            .map(|m| m.up)
            .collect();
        for p in self
            .ahead
            .iter_mut()
            .flat_map(crate::executor::Ahead::threads)
        {
            p.strips(self.kept_strips.clone());
        }
    }

    /// The move on a wall ends: its ink stays on, for the next time
    pub(crate) fn shelve(&mut self) {
        if let Some(m) = self.wall.take()
            && m.painted_f.is_some()
            && !m.ink_from_map_only()
        {
            self.strips.retain(|s| {
                if m.up.ink_wall() {
                    !crate::wall_ink::same_lane(&m.up, &s.up)
                } else {
                    !s.up.same(&m.up, UP_SAME)
                }
            });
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
            // All its way, for it cannot be steered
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

    /// The frame the feet came onto the enemy's ink, for the runs of a planner's thread
    fn hands_seen(&mut self, w: &World) {
        self.enemy_seen = if w.me.under_feet == 2 {
            let v = w.me.velocity;
            let fast = w.squid() && v[0].hypot(v[2]) >= crate::rollout::ENEMY_RUN_FROM;
            self.enemy_seen.or(Some((w.f, fast)))
        } else {
            None
        };
    }

    /// What the hands keep of the drive's presents before ([`crate::hands::Kept`]), its frames counted from `now` (0): the swim jump under
    /// way, the last frame the trigger was down and whether the last present swam, and the thunder step's tap and rest as the drive has
    /// them
    pub(crate) fn hands_kept(&self, now: u64) -> crate::hands::Kept {
        let ago = |f: u64| f as i64 - now as i64;
        crate::hands::Kept {
            f: 0,
            leap: self.swim_jump.map(|j| (j.to, ago(j.took_f))),
            zr_f: (self.zr_f > 0).then(|| ago(self.zr_f)),
            swam: self.was_swimming,
            tap_until: ago(self.way_paint_until),
            reach: self.way_reach,
            step_until: ago(self.step_until),
            step_next: ago(self.step_next),
            step_side: self.step_side,
            feet_wanted: self.feet_wanted.map(ago),
            feet_until: ago(self.feet_until),
            feet_next: ago(self.feet_next),
            feet_tapping: false,
        }
    }

    /// The player's thunder step as the hands leave it at the present `now` ([`crate::hands::Kept`], relative to it), kept for the next
    pub(crate) fn keep_step(&mut self, now: u64, kept: &crate::hands::Kept) {
        let at = |rel: i64| (now as i64 + rel).max(0) as u64;
        self.step_until = at(kept.step_until);
        self.step_next = at(kept.step_next);
        self.step_side = kept.step_side;
        self.feet_wanted = kept.feet_wanted.map(at);
        self.feet_until = at(kept.feet_until);
        self.feet_next = at(kept.feet_next);
    }

    /// The direction along the path, dropping what is behind
    fn next_on_path(&mut self, p: [f32; 3]) -> Option<[f32; 2]> {
        let (nearest, look) = Self::path_look(self.nav.as_ref(), &self.path, p)?;
        self.path.drain(..nearest);
        let d = toward(p, look);
        (d != [0.0, 0.0]).then_some(d)
    }

    /// Preview the drive's next waypoint without consuming any of the route.
    pub(crate) fn path_look(
        nav: Option<&Nav>,
        path: &[[f32; 3]],
        p: [f32; 3],
    ) -> Option<(usize, [f32; 3])> {
        if path.is_empty() {
            return None;
        }
        // Nearest counting height: at a wall's foot its top is not where the feet are
        let off = |q: &[f32; 3]| flat(*q, p) + (q[1] - p[1]).abs();
        let nearest = path
            .iter()
            .enumerate()
            .min_by(|a, b| off(a.1).total_cmp(&off(b.1)))
            .map_or(0, |(i, _)| i);
        let path = &path[nearest..];
        // The furthest point in reach that a straight walk gets to: never across a kerb or a shore
        let mut look = path[(path.len() - 1).min(1)];
        if let Some(nav) = nav {
            for q in path.iter().skip(1).take(8) {
                if flat(*q, p) > 2.5 || !nav.walk_clear(p, *q) {
                    break;
                }
                look = *q;
            }
        }
        Some((nearest, look))
    }

    /// A direction that a short step along stays on land, else the nearest that does
    fn stay_dry(&self, p: [f32; 3], d: [f32; 2]) -> [f32; 2] {
        match &self.nav {
            Some(nav) if !nav.dry_ahead(p, d, 1.0) => self.steer(p, d),
            _ => d,
        }
    }

    /// A way turned as the mind's step turns its own ([`crate::hands::turn_as_the_mind`], the one
    /// code of it): the first of the mind's turns of it ([`crate::rollout::TURNS`], straight on,
    /// then 45 and 90 degrees either side) free of what stands in the way and of the sea for a step
    /// ([`crate::hands::MIND_STEP`]), the first of those not onto the enemy's ink unless the feet
    /// are on it or paint their way across it; none where none is free, and the feet stand, as the
    /// mind's do
    pub(crate) fn turn_as_the_mind(
        &mut self,
        w: &World,
        want: [f32; 2],
        paints: bool,
    ) -> Option<[f32; 2]> {
        let p = w.pos();
        let f = w.f;
        // In the air the mind's feet go the way asked, whatever is under them ([`crate::rollout::flies`])
        if w.me.under_feet & 1 == 1 && !crate::walls::on_wall(w) {
            return Some(want);
        }
        let enemy = |q: [f32; 3]| self.paint.owner(q[0], q[2], f).0 == Owner::Enemy;
        let on_enemy = paints || enemy(p);
        let chosen = crate::hands::turn_as_the_mind(self, p, want, on_enemy, &enemy);
        let Some(way) = chosen else {
            self.hands_said.push("no step free");
            return None;
        };
        if way[0] * want[0] + way[1] * want[1] < TURNED_COS {
            self.hands_said.push("turned as the mind");
        }
        Some(way)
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
    pub(crate) to: [f32; 3],
    pub(crate) took_f: u64,
}

/// What [`Brain::arbitrate`] gave each channel
pub(crate) struct Choice {
    pub(crate) feet: Proposal,
    pub(crate) hands: Hands,
    pub(crate) gun_name: Name,
    pub(crate) gun: Option<Shot>,
    pub(crate) look: Option<[f32; 3]>,
    pub(crate) pitch: Option<f32>,
    pub(crate) extra_commit: Option<Commit>,
    /// The ring's, when it has the gun and not the feet
    pub(crate) ring_commit: Option<Commit>,
    /// A throw is being aimed, or leaves on this aim
    pub(crate) throw_aimed: bool,
    /// The gun fires as the winning look fired, whatever the drive's own gates would have of the feet
    pub(crate) contract: bool,
    /// What the forward check turned down, and why
    pub(crate) rejected: Vec<String>,
    /// What it took the feet's move to come to
    pub(crate) plan: String,
    /// The sums it was chosen by
    pub(crate) sums: String,
}

impl Choice {
    /// A proposal and nothing else: its feet and hands, where it looks
    pub(crate) fn alone(feet: Proposal, plan: &str) -> Self {
        Self {
            hands: feet.hands,
            gun_name: "",
            gun: None,
            look: feet.look,
            pitch: feet.pitch,
            extra_commit: None,
            ring_commit: None,
            throw_aimed: false,
            contract: false,
            rejected: Vec::new(),
            plan: plan.into(),
            sums: String::new(),
            feet,
        }
    }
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
    let feet_y = m[1] - gun::MUZZLE_UP;
    let (dx, dz) = (point[0] - m[0], point[2] - m[2]);
    let along = dx.hyp(dz);
    let dir = [dx / along.max(0.01), dz / along.max(0.01)];
    let at = |q: (f32, f32)| [m[0] + dir[0] * q.0, m[1] + q.1, m[2] + dir[1] * q.0];
    // Clear of a lip above the feet by as much as a shot fired takes (`shot_meets`): a lob grazing
    // a step's edge from under it was a shot to be had here and a shot into the stage there
    let clear = |a: (f32, f32), b: (f32, f32)| {
        let n = ((b.0 - a.0).hyp(b.1 - a.1) / LOB_SAMPLE).ceil().max(1.0) as usize;
        (1..=n).all(|k| {
            let t = k as f32 / n as f32;
            let q = at((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            let lip = nav
                .grid
                .ground(q[0], q[1], q[2])
                .is_some_and(|g| g > feet_y + LIP_ABOVE && q[1] - g < SHOT_CLEARS);
            nav.grid.shot_free(q) && !lip && rim.is_none_or(|r| !r.stops(q))
        })
    };
    gun::lob(along, point[1] - m[1], radius, &clear).map(gun::pitch_of)
}

/// Whether a wall move is what the feet are at: a jump now would take them off it
fn at_work_on_wall(wall: Option<&walls::Do>) -> bool {
    wall.is_some()
}

/// Whether the way's tap waits for a swim jump of the way near the feet (`jump_near`) under a
/// planner part (`minds`): the tap turns the squid into a kid, and the jump, which takes off only
/// at the speed its gap needs as the mind's run of the part has it, then has none (`Brain::drive`'s
/// "no speed for the jump"); off, never
fn jump_keeps_speed(minds: bool, jump_near: bool) -> bool {
    minds && jump_near
}

/// Whether a solution's shot gets to a shot's point, past the stage and what stands round it
fn line_gets_there(nav: &Nav, solution: &gun::Solution, s: &Shot) -> bool {
    arc_clear(nav, solution.muzzle, s.point, solution.pitch)
        && s.rim
            .as_ref()
            .is_none_or(|r| r.clears(solution.muzzle, s.point))
}

/// Whether the shot fired at a pitch from a muzzle toward a point flies there over the stage: along
/// its own arc, as it flies, a quarter of a unit at a time, to within half a unit of the point,
/// which may touch what it is aimed at
pub const BLOCKS: [&str; 6] = [
    "clear",
    "basket",
    "stage",
    "fish_stick",
    "salmonid",
    "short",
];
/// The basket as a solid to shots, from the ground under it: how far round its place, and how far
/// over that place, the placement's origin at its pedestal's top, a shot's centre clears it
const BASKET_WIDE: f32 = 2.0;
const BASKET_HIGH: f32 = 4.34;
/// A Salmonid's body as a shot meets it, units across and up
pub(crate) const BODY_WIDE: f32 = 0.7;
pub(crate) const BODY_HIGH: f32 = 1.5;

/// Whether a place along a shot's arc is in a Salmonid's body as the world has them, but the one the shot is for ([`Brain::arc_meets`])
fn world_body(w: &World, foe: Option<(u16, u16)>) -> impl Fn([f32; 3]) -> bool + '_ {
    move |here: [f32; 3]| {
        w.foes.iter().any(|s| {
            s.alive()
                && Some(s.key()) != foe
                && flat(s.pos, here) < BODY_WIDE
                && (0.0..=BODY_HIGH).contains(&(here[1] - s.pos[1]))
        })
    }
}

impl Brain {
    /// Whether the Steel Eel's head or body stands in the straight line from the muzzle to a shot's
    /// point, short of what it is fired at: a target there is none the gun can take, as the mind's
    /// ([`crate::rollout`]'s `eel_in_line`)
    pub(crate) fn eel_in_the_way(&self, w: &World, s: &Shot) -> bool {
        if self.eel_solids.is_empty() || (s.foe.is_some() && s.foe == self.eel_key) {
            return false;
        }
        let p = w.pos();
        crate::shot::solids_in_line(
            [p[0], p[1] + gun::MUZZLE_UP, p[2]],
            s.point,
            s.radius,
            &self.eel_solids,
        )
    }

    /// Whether the shot the aim as it is would fire ([`crate::shot::Launch::of`] the row's feet,
    /// velocity, aim and `aim_pitch`, no spread) meets the Steel Eel's head or body boxes before it
    /// has come as far as a shot's point: the hands' trigger stays up meanwhile, whatever the shot
    /// is for but the Eel's driver, as it does for a shot into the basket
    pub(crate) fn shot_into_eel(&self, w: &World, s: &Shot) -> bool {
        if self.eel_solids.is_empty() || (s.foe.is_some() && s.foe == self.eel_key) {
            return false;
        }
        let launch = crate::shot::Launch::of(w.pos(), w.me.velocity, w.me.aim, w.me.aim_pitch);
        let mut f = launch.flight(0.0);
        crate::shot::flight_meets_solids(&mut f, s.point, s.radius, &self.eel_solids)
    }

    /// The trigger on a Steel Eel's driver as the hands are now, its only rule: down while the shot
    /// the aim as it is would fire ([`crate::shot::Launch::of`] the row's feet, velocity, aim and
    /// `aim_pitch`) meets the driver's sphere (its centre the rows' `aim`,
    /// [`crate::shot::boss_radius`]) before the stage and the Eel's own boxes, its points as the
    /// forecast has them and its head's box where the rows read it ([`crate::shot::eel_solids`]):
    /// [`crate::shot::driver_shot_on`], the mind's own rule
    pub(crate) fn driver_shot_rule(
        &self,
        w: &World,
        fc: &Forecast,
        foe: Option<(u16, u16)>,
    ) -> Option<bool> {
        let eel = foe.and_then(|k| {
            w.foes
                .iter()
                .find(|f| f.key() == k && f.raw.kind == crate::world::KIND_EEL)
        })?;
        let c = eel.raw.aim;
        if !crate::geom::finite(c) {
            return None;
        }
        let points = fc.eel.as_ref().map(|e| e.points.as_slice()).unwrap_or(&[]);
        let solids = crate::shot::eel_solids(points);
        // The driver goes on along its own way through the flight, the one timed path the lead
        // takes too, a frame's of it over [`DRIVER_WAY_FRAMES`]
        let v = fc
            .eel
            .as_ref()
            .filter(|e| e.driver.is_some())
            .map_or([0.0; 3], |e| {
                let at = |t: f32| e.driver_over(e.under_driver(t, None));
                let (a, b) = (at(0.0), at(DRIVER_WAY_FRAMES));
                core::array::from_fn(|i| (b[i] - a[i]) / DRIVER_WAY_FRAMES)
            });
        let body = crate::shot::Body {
            a: c,
            b: c,
            r: crate::shot::boss_radius(crate::world::KIND_EEL, 0.0),
            v,
        };
        let grid = self.nav.as_ref().map(|n| &n.grid);
        let launch = crate::shot::Launch::of(w.pos(), w.me.velocity, w.me.aim, w.me.aim_pitch);
        Some(crate::shot::driver_shot_on(&launch, &body, &solids, grid))
    }

    /// Where a shot at a Steel Eel's driver aims after `frames` of its flight: the driver on its
    /// own way as the mind has it ([`crate::danger::EelNow::under_driver`] and `driver_over`, the
    /// way the mind's own shot leads it, `rollout`'s `boss_target`), not along its actor's velocity
    fn driver_led(&self, w: &World, fc: &Forecast, s: &Shot, frames: f32) -> Option<[f32; 3]> {
        if s.free {
            return None;
        }
        let eel = s.foe.and_then(|k| {
            w.foes
                .iter()
                .find(|f| f.key() == k && f.raw.kind == crate::world::KIND_EEL)
        })?;
        let now = fc.eel.as_ref()?;
        let c = eel.raw.aim;
        if !crate::geom::finite(c) || now.driver.is_none() {
            return None;
        }
        let at = |t: f32| now.driver_over(now.under_driver(t, s.tail_toward));
        let (a, b) = (at(0.0), at(frames.max(0.0)));
        // The driver's own way over the flight, from where the rows have it
        Some(core::array::from_fn(|i| c[i] + (b[i] - a[i])))
    }

    /// What a shot fired now meets first along its arc, the aim as it is: up to the place it is for, else as far as it flies
    fn shot_meets(
        &self,
        w: &World,
        point: Option<[f32; 3]>,
        foe: Option<(u16, u16)>,
    ) -> &'static str {
        let Some(view) = w.view else {
            return BLOCKS[0];
        };
        let pitch = if w.me.aim_pitch.is_finite() {
            w.me.aim_pitch
        } else {
            0.0
        };
        let body = world_body(w, foe);
        self.arc_meets(w.pos(), view.forward_flat(), pitch, point, &body, w.basket)
    }

    /// Whether a shot fired now at a point meets the basket first, the aim as it is ([`Brain::meets_basket`] on the world): the drive's
    /// trigger held for it, and the hands' view of the world's
    pub(crate) fn shot_meets_basket(
        &self,
        w: &World,
        point: [f32; 3],
        foe: Option<(u16, u16)>,
    ) -> bool {
        let Some(view) = w.view else {
            return false;
        };
        let pitch = if w.me.aim_pitch.is_finite() {
            w.me.aim_pitch
        } else {
            0.0
        };
        let body = world_body(w, foe);
        self.meets_basket(w.pos(), view.forward_flat(), pitch, point, &body, w.basket)
    }

    /// Whether a shot fired now at `point` meets the basket first along its arc, the aim as it is
    /// ([`Brain::arc_meets`]): the drive's trigger held for it, and the hands' where they play
    /// (`crate::hands::View::meets_basket`, live and in a run's view in the mind)
    pub(crate) fn meets_basket(
        &self,
        p: [f32; 3],
        dir: [f32; 2],
        pitch: f32,
        point: [f32; 3],
        body: &dyn Fn([f32; 3]) -> bool,
        basket: Option<[f32; 3]>,
    ) -> bool {
        let (Some(nav), Some(b)) = (self.nav.as_ref(), basket) else {
            return false;
        };
        flat(b, p) < flat(point, p) + BASKET_WIDE + nav.grid.cell
            && self.arc_meets(p, dir, pitch, Some(point), body, basket) == BLOCKS[1]
    }

    /// What a shot fired from feet at `p` with the aim's flat way `dir` and pitch meets first along its arc ([`Brain::shot_meets`]'s, one
    /// code for the drive, the hands' view of the world and a run's view in the mind, `crate::hands::View::meets_basket`): a Fish Stick's
    /// top or stem, a Salmonid's body where `body` has one (but the one it is for), the stage, the basket where the stage it meets is the
    /// basket's (`basket`, the place of it), up to the place it is for, else as far as it flies
    pub(crate) fn arc_meets(
        &self,
        p: [f32; 3],
        dir: [f32; 2],
        pitch: f32,
        point: Option<[f32; 3]>,
        body: &dyn Fn([f32; 3]) -> bool,
        basket: Option<[f32; 3]>,
    ) -> &'static str {
        let Some(nav) = self.nav.as_ref() else {
            return BLOCKS[0];
        };
        let muzzle = [p[0], p[1] + gun::MUZZLE_UP, p[2]];
        let end = point.map_or(f32::MAX, |q| flat(q, p) - 0.5);
        let at = |q: (f32, f32)| {
            [
                muzzle[0] + dir[0] * q.0,
                muzzle[1] + q.1,
                muzzle[2] + dir[1] * q.0,
            ]
        };
        let mut last = (0.0f32, 0.0f32);
        let mut was = muzzle;
        for (x, y) in gun::flight(gun::elevation_of(pitch)) {
            let n = ((x - last.0).hyp(y - last.1) / LOB_SAMPLE).ceil().max(1.0) as usize;
            for k in 1..=n {
                let t = k as f32 / n as f32;
                let q = (last.0 + (x - last.0) * t, last.1 + (y - last.1) * t);
                if q.0 >= end {
                    return BLOCKS[0];
                }
                let here = at(q);
                if self
                    .pillars
                    .iter()
                    .any(|axis| crate::rollout::column_blocks(*axis, was, here))
                {
                    return BLOCKS[3];
                }
                if body(here) {
                    return BLOCKS[4];
                }
                let lip = nav
                    .grid
                    .ground(here[0], here[1], here[2])
                    .is_some_and(|g| g > p[1] + LIP_ABOVE && here[1] - g < SHOT_CLEARS);
                if !nav.grid.shot_free(here) || lip {
                    // Its own landing on the ground, with no place to go to, is where it was going
                    if point.is_none() && !lip {
                        return BLOCKS[0];
                    }
                    let by_basket = basket.is_some_and(|b| {
                        flat(b, here) < BASKET_WIDE + nav.grid.cell
                            && here[1] - b[1] <= BASKET_HIGH + LIP_ABOVE
                    });
                    let over_feet = lip
                        || nav
                            .grid
                            .ground(here[0], here[1] + SHOT_CLEARS, here[2])
                            .is_some_and(|g| g > p[1] + LIP_ABOVE);
                    return if by_basket {
                        BLOCKS[1]
                    } else if over_feet {
                        BLOCKS[2]
                    } else {
                        BLOCKS[5]
                    };
                }
                was = here;
            }
            last = (x, y);
        }
        BLOCKS[0]
    }
}

pub(crate) fn arc_clear(nav: &Nav, muzzle: [f32; 3], point: [f32; 3], pitch: f32) -> bool {
    let feet_y = muzzle[1] - gun::MUZZLE_UP;
    let (dx, dz) = (point[0] - muzzle[0], point[2] - muzzle[2]);
    let along = dx.hyp(dz);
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
        let n = ((x - last.0).hyp(y - last.1) / LOB_SAMPLE).ceil().max(1.0) as usize;
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let q = (last.0 + (x - last.0) * t, last.1 + (y - last.1) * t);
            if q.0 >= end {
                return true;
            }
            let here = at(q);
            if !nav.grid.shot_free(here) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::Grid;
    use crate::world::Tracker;
    use crate::world::testing::*;

    fn close_pair() -> World {
        let mut me = player([0.; 3]);
        me.aim_pitch = -0.22;
        let first = salmonid(crate::world::KIND_CHUM, [0., 0., 1.5], 280);
        let mut next = salmonid(crate::world::KIND_CHUM, [-0.6, 1.5, 3.], 1000);
        next.record = 2;
        Tracker::default()
            .see(&row(50, me, vec![first, next]))
            .unwrap()
    }

    #[test]
    fn a_fish_sticks_column_stops_shots_its_fish_dead_or_not_and_none_in_the_air_does() {
        let mut grid = Grid::flat(80, 80, 15.5);
        (grid.ox, grid.oz) = (-20.0, -20.0);
        let mut b = Brain::new(Some(Nav::new(grid, 9.0)));
        let stick = |at: [f32; 3], hp: i32| {
            let mut s = salmonid(crate::world::KIND_PILLAR, at, hp);
            (s.hp, s.hp_past) = (s.hp.map(|_| hp), s.hp_past.map(|_| -1));
            s
        };
        let mut see = |foes: Vec<_>| {
            let w = Tracker::default()
                .see(&row(100, player([0.0, 15.5, 0.0]), foes))
                .unwrap();
            b.see_basket(&w);
            let free = |x: f32| b.nav.as_ref().unwrap().grid.shot_free([x, 17.0, 5.0]);
            (free(0.0), free(2.0))
        };
        assert_eq!(see(vec![]), (true, true));
        assert_eq!(see(vec![stick([0.0, 15.5, 5.0], 320)]), (false, true));
        assert_eq!(see(vec![stick([0.0, 15.5, 5.0], 0)]), (false, true));
        assert_eq!(see(vec![stick([0.0, 24.0, 5.0], 320)]), (true, true));
    }

    #[test]
    fn pitch_lead_does_not_turn_or_release_the_finishing_shot() {
        let mut w = close_pair();
        let drive = |w: &World| {
            let mut b = Brain::new(None);
            b.sent(crate::control::Sent {
                zr: true,
                ..Default::default()
            });
            let mut c = Choice::alone(Proposal::new(Layer::Fight, 1., "plan", "hold"), "");
            c.feet.feet = Feet::Stay;
            c.feet.hands_as_the_mind = true;
            let first = &w.foes[0];
            c.gun = Some(Shot::at(
                GunClass::Throat,
                first,
                crate::tactics::body_of(first),
                0.9,
            ));
            b.drive(w, &Forecast::new(w), c)
        };
        let led = drive(&w);
        w.foes.truncate(1);
        let single = drive(&w);
        assert!(single.action.buttons.contains(&"zr"));
        assert_eq!(led.action.buttons, single.action.buttons);
        assert_eq!(led.action.left_stick, single.action.left_stick);
        assert_eq!(led.err, single.err);
        let (a, b) = (led.action.gyro.unwrap(), single.action.gyro.unwrap());
        assert_eq!(a[2], b[2]);
        assert!(!led.hands.contains(&"pitch ahead"));
        assert_eq!(a, b);
    }

    /// The way's tap waits for a swim jump of the way near the feet under a planner part
    /// ([`jump_keeps_speed`]): the tap would make the squid a kid with no speed for the jump; with
    /// no jump near, or the drive's own wish, it does not
    #[test]
    fn under_a_planner_part_the_ways_tap_waits_for_a_swim_jump() {
        assert!(jump_keeps_speed(true, true));
        assert!(!jump_keeps_speed(true, false));
        assert!(!jump_keeps_speed(false, true));
    }

    /// A driver going on across the line of fire is met where the shot's own flight gets to it ([`driver_intercept`])
    #[test]
    fn a_moving_driver_is_led_by_the_shots_own_flight_time() {
        let v = 0.0864;
        let feet = [0.0, 10.0, 0.0];
        let lead = |down: f32, away: f32| {
            // The muzzle about 1.1 over the feet: the point `down` under it
            let c = [0.0, feet[1] + 1.1 - down, away];
            driver_intercept(feet, |t| Some([c[0] + v * t, c[1], c[2]]), None).unwrap()[0]
        };
        let (level, deep) = (lead(0.0, 9.0), lead(12.0, 12.0));
        assert!((level - v * (3.0 + 3.97)).abs() < 0.15, "{level}");
        assert!((deep - v * (3.0 + 21.2)).abs() < 0.3, "{deep}");
    }

    /// The middle of Spawning Grounds, flat, as the tactics' tests have it
    fn flat_brain() -> Brain {
        let mut grid = Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        Brain::new(Some(Nav::new(grid, 15.0)))
    }

    /// From the top of a Fish Stick on its way, where a run of the mind has the feet once it is
    /// down, a line down to what stands under it goes through its top, as from a standing one's;
    /// from beside it, or with none coming, it does not
    #[test]
    fn a_line_down_from_a_coming_fish_sticks_top_meets_its_top() {
        let axis = [0.0, 15.5, 0.0];
        let top = [0.3, 15.5 + crate::tactics::PILLAR_TOP, 0.0];
        let under = [1.5, 15.5 + crate::tactics::BODY, 0.5];
        let mut b = flat_brain();
        assert!(b.shot_line(top, under, 0.5, None), "nothing in its way");
        b.pillars_coming.push(axis);
        b.lines_now.borrow_mut().clear();
        assert!(!b.shot_line(top, under, 0.5, None), "its top in the way");
        let beside = [6.0, 15.5, 0.0];
        assert!(b.shot_line(beside, under, 0.5, None), "from beside it");
        let mut standing = flat_brain();
        standing.pillars.push(axis);
        assert!(
            !standing.shot_line(top, under, 0.5, None),
            "as a standing one's"
        );
    }

    #[test]
    fn kept_lobs_distinguish_the_rim_and_the_guns_flight() {
        let b = flat_brain();
        let feet = [0.0, 15.5, 0.0];
        let point = [3.0, 16.5, 2.0];
        let rim = Rim {
            centre: point,
            radius: 2.0,
            top: 30.0,
        };
        let held = gun::weapon();
        for speed in [held.speed, held.speed.next_up()] {
            gun::hold_for_test(gun::Weapon { speed, ..held });
            let solution = gun::solve(feet, toward(feet, point), point);
            for r in [None, Some(&rim)] {
                let want = lob_over(b.nav.as_ref().unwrap(), &solution, point, 0.5, r);
                for _ in 0..2 {
                    assert_eq!(
                        b.lob_on_stage(&solution, point, 0.5, r).map(f32::to_bits),
                        want.map(f32::to_bits)
                    );
                }
            }
        }
        gun::hold_for_test(held);
        assert_eq!(b.flights.borrow().len(), 4);
    }

    /// A lob over a Fish Stick in a line is kept by its whole ask ([`Brain::column_lobs`]): asked again, the line's answer is the one kept,
    /// and each is the lob's search's own answer; the looks' forgetting leaves it
    #[test]
    fn a_lob_over_a_fish_stick_is_kept_by_its_whole_ask_and_is_the_searchs_answer() {
        let axis = [0.0, 15.5, 0.0];
        let mut b = flat_brain();
        b.pillars.push(axis);
        let feet = [0.3, 15.5 + crate::tactics::PILLAR_TOP, 0.0];
        let points = [
            [1.5, 16.5, 0.5],
            [4.0, 16.5, 0.0],
            [-6.0, 16.5, 2.0],
            [0.5, 30.0, 6.0],
        ];
        let mut asked = 0;
        for point in points {
            b.lines_now.borrow_mut().clear();
            let first = b.shot_line(feet, point, 0.5, None);
            let blocked = crate::rollout::column_blocks(
                axis,
                [feet[0], feet[1] + gun::MUZZLE_UP, feet[2]],
                point,
            );
            if blocked {
                asked += 1;
                let nav = b.nav.as_ref().unwrap();
                let solution = gun::solve(feet, toward(feet, point), point);
                assert_eq!(first, lob_over(nav, &solution, point, 0.5, None).is_some());
            }
            assert_eq!(b.column_lobs.borrow().len(), asked, "{point:?}");
            b.swap_looks(Looks::default());
            assert_eq!(b.shot_line(feet, point, 0.5, None), first, "{point:?}");
            assert_eq!(b.column_lobs.borrow().len(), asked);
        }
        assert!(asked >= 2, "{asked}");
    }

    /// The planner decides apart from what the looks kept before it, each answer the one worked out first in its cell, and puts it back
    /// after with nothing of its own ([`Brain::apart`]): on the planner's thread a plan had the plans' before
    #[test]
    fn the_planner_decides_apart_from_what_the_looks_kept_before() {
        let mut b = flat_brain();
        b.lobs.borrow_mut().insert([1; 7], true);
        b.escaped.borrow_mut().0 = 7;
        b.escaped.borrow_mut().1.insert([1; 6], Some(30));
        b.throws.borrow_mut().0 = vec![3];
        let seen = b.apart(|b| {
            let seen = (
                b.lobs.borrow().len(),
                b.escaped.borrow().1.len(),
                b.throws.borrow().0.len(),
            );
            b.lobs.borrow_mut().insert([2; 7], false);
            b.escaped.borrow_mut().1.insert([2; 6], None);
            seen
        });
        assert_eq!(seen, (0, 0, 0));
        assert_eq!(*b.lobs.borrow(), HashMap::from([([1; 7], true)]));
        assert_eq!(b.escaped.borrow().0, 7);
        assert_eq!(b.escaped.borrow().1, HashMap::from([([1; 6], Some(30))]));
        assert_eq!(b.throws.borrow().0, vec![3]);
    }

    /// A line asked again in a decision is what it was worked out to be, kept, not worked out
    /// again, and forgotten with the decision: the moves' looks ask the same lines over and over
    #[test]
    fn a_line_asked_again_in_a_decision_is_kept_as_worked_out_and_forgotten_with_the_decision() {
        let mut b = flat_brain();
        // A post 2 high half way between, which a straight shot meets and a lob may clear
        b.nav
            .as_mut()
            .unwrap()
            .grid
            .add_solid([0.0, 15.5, 5.0], 0.4, 15.5, 17.5);
        let me = player([0.0, 15.5, -10.0]);
        b.decide(&Tracker::default().see(&row(10, me, Vec::new())).unwrap());
        let (feet, point) = ([0.0, 15.5, 0.0], [0.0, 16.0, 9.5]);
        let before = b.lines_now.borrow().len();
        let gets = b.shot_line(feet, point, 0.6, None);
        assert_eq!(gets, b.line_worked(feet, point, 0.6, None));
        assert_eq!(b.lines_now.borrow().len(), before + 1);
        assert_eq!(b.shot_line(feet, point, 0.6, None), gets);
        assert_eq!(b.lines_now.borrow().len(), before + 1);
        let key = [feet[0], feet[1], feet[2], point[0], point[1], point[2], 0.6].map(f32::to_bits);
        assert!(b.lines_now.borrow().contains_key(&key));
        b.decide(&Tracker::default().see(&row(11, me, Vec::new())).unwrap());
        assert!(!b.lines_now.borrow().contains_key(&key));
    }

    /// A Fish Stick coming down far off, no place within the look's reach of its fish: the search
    /// for a stand finds none and goes again the next frame, and each place the flood gets to is
    /// asked once, not each frame
    #[test]
    fn a_fish_stick_coming_down_far_off_has_each_place_asked_once_for_a_stand() {
        let mut b = flat_brain();
        let mut s = salmonid(crate::world::KIND_PILLAR, [50.0, 22.0, 50.0], 320);
        s.behaviour_state = 7;
        s.aim = [50.0, 15.5, 50.0];
        let me = player([-50.0, 15.5, -50.0]);
        // All of it ours, so that what the feet paint meanwhile changes no speed of the flood
        for x in -60..60 {
            for z in -60..60 {
                b.paint.feet(x as f32, z as f32, 0, 1);
            }
        }
        b.decide(&Tracker::default().see(&row(10, me, vec![s])).unwrap());
        assert!(b.fish_stand.is_none());
        let asked = b.fish_reach.len();
        assert!(asked > 1000, "{asked}");
        assert!(b.fish_reach.values().all(Option::is_none));
        // The next frame searches again, the same places, none of them asked anew
        b.decide(&Tracker::default().see(&row(11, me, vec![s])).unwrap());
        assert!(b.fish_stand.is_none());
        assert_eq!(b.fish_reach.len(), asked);
    }

    /// A way found to take 70 frames over 12 units: on its own pace with the feet half way, 35 left as its clock says; with the feet where they
    /// were, all 70 still, not the clock's 10; gone aside to 15 off, more than it ever had; ahead of it, the clock's; and one found at the place
    /// itself, a walk's from wherever the feet went
    #[test]
    fn a_planned_ways_frames_left_go_by_the_ground_left_at_its_own_pace() {
        let (from, to) = ([0.0, 15.5, 0.0], [12.0, 15.5, 0.0]);
        let left = |gone: f32, x: f32| way_left(70.0, gone, from, to, [x, 15.5, 0.0]);
        assert!((left(35.0, 6.0) - 35.0).abs() < 0.5, "{}", left(35.0, 6.0));
        assert!((left(60.0, 0.0) - 70.0).abs() < 0.5, "{}", left(60.0, 0.0));
        assert!(left(60.0, -3.0) > 85.0, "{}", left(60.0, -3.0));
        assert!(
            (left(20.0, 10.0) - 50.0).abs() < 0.5,
            "{}",
            left(20.0, 10.0)
        );
        assert_eq!(left(80.0, 12.0), 1.0);
        let here = way_left(10.0, 30.0, to, to, [7.2, 15.5, 0.0]);
        assert!((here - 4.8 / WALK).abs() < 0.5, "{here}");
        // No faster than a squid's top, whatever a plan said
        assert!(way_left(10.0, 0.0, from, to, from) >= 12.0 / SWIM_TOP - 0.01);
    }
}
