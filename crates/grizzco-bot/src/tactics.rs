//! What each thing on the stage asks for. Every function here takes `&self`: it reads the world, the
//! forecast and the mind, and returns [`Proposal`]s; the arbitration in [`crate::brain`] picks. A
//! proposal's state change is a [`Commit`], made only if it wins.
//!
//! Constants are marked by where they come from: F fitted on rows, R read from the game's assets, P one picture,
//! G a guess. Each boss's way is the player's, an expert's way of playing it.

use crate::brain::{
    Bomb, Brain, Commit, DEPOSIT_GOAL, DEPOSIT_NEAR, EGGS_ONLY, Feet, GunClass, HIGH_OVER_GROUND,
    Hands, INK_FLOOR, Layer, Proposal, REFILL_TO, Rim, RingWork, SWIM, Search, Shot, WALK,
    WALK_FIRING,
};
use crate::danger::{self, Chaser, EEL_SPEED, EelNow, Forecast, LID_FALL_RADIUS};
use crate::geom::Hyp;
use crate::geom::{dist, finite, flat, toward, unit2};
use crate::gun;
use crate::nav::Nav;
use crate::paint::Owner;
use crate::stands::{STAND_ARRIVE, STAND_NEAR};
use crate::walls;
use crate::world::{
    Foe, KIND_BIG_SHOT, KIND_CHUM, KIND_COHOCK, KIND_DRIZZLER, KIND_EEL, KIND_FLIPPER,
    KIND_FLYFISH, KIND_LID, KIND_MAWS, KIND_PILLAR, KIND_SCRAPPER, KIND_SMALLFRY, KIND_SNATCHER,
    KIND_STEELHEAD, KIND_STINGER, World, is_lesser,
};
use gameplay_data::state::{ATTACK_RAIN_BOMB, EGG_WAIT, HP_RECEIVERS};

/// Under a salvo: how many ways are looked at, frames ahead and in steps; what a landing costs in
/// units of ground covered, a bite, and how much the way the feet are going counts: to turn back
/// takes 26 to 32 frames of swim
const SALVO_WAYS: usize = 24;
const SALVO_FRAMES: i32 = 85;
const SALVO_STEP: i32 = 5;
const SALVO_LANDING: f32 = 6.0;
const SALVO_LANDING_NEAR: f32 = 12.0;
const SALVO_BITE: f32 = 16.0;
const SALVO_KEEP: f32 = 3.0;
const SALVO_OURS: f32 = 1.0;
const SALVO_ENEMY: f32 = 3.0;
const SALVO_SEA: f32 = 4.0;
/// What a unit out of a Flyfish's throw range at the run's end costs it, in its units of way gone
const SALVO_OUT_OF_RANGE: f32 = 20.0;
/// Units a frame from which the feet count as going the way they are going
const SALVO_MOVING: f32 = 0.05;
/// A way that meets what stands in it turns, as the feet will, by sine and cosine: on, then the nearer turns
const SALVO_TURNS: [(f32, f32); 7] = [
    (0.0, 1.0),
    (0.5, 0.866),
    (-0.5, 0.866),
    (0.866, 0.5),
    (-0.866, 0.5),
    (1.0, 0.0),
    (-1.0, 0.0),
];
/// Lesser Salmonids further than this are not gone after
const ENGAGE: f32 = 16.0;
/// A lesser Salmonid is met at about this, with full damage and time to spare
const FIGHT_AT: f32 = 9.0;
/// One on its way up what the feet stand on: over this far under it is still on its way, and from
/// this far the gun waits for it at the edge
const LEAP_LEVEL: f32 = 1.5;
const LEAP_SHOT_FROM: f32 = 4.5;
/// A Salmonid closing faster than this, units a frame, is on its way
const FIGHT_COMING: f32 = 0.03;
/// How far ahead the way to what is still out of reach is painted
const FIGHT_PAINT: f32 = 7.0;
/// Frames before a bite at which the feet step away
const GUARD_FRAMES: f32 = 45.0;
/// How far ahead of a retreat the sea is looked for, beyond the shore's own margin
const SEA_KEEP: f32 = 2.0;
/// Frames before a bite at which it has the gun over all else
pub(crate) const THROAT_FRAMES: f32 = 28.0;
/// What backing off is among the ways of meeting what comes, where the shots are first
const GUARD_VALUE: f32 = 0.1;
/// What a way toward the plan's place is worth in a retreat, in units from what comes
const RETREAT_GOAL: f32 = 1.0;
/// Frames before a bite that an egg is thrown for its blast, and the ink a throw takes
const EGG_BLAST_FRAMES: f32 = 12.0;
/// How far over or under the feet the blast is any use
const EGG_BLAST_HIGH: f32 = 2.0;
pub const EGG_THROW_INK: f32 = 0.7;
/// A throw at the basket: from this far and more, this far over its base, the aim settling in these
/// frames
const EGG_THROW_FAR: f32 = 10.0;
/// A thrown egg's half height, for what it may touch on its way
const EGG_RADIUS: f32 = 0.5;
const EGG_THROW_OVER: f32 = 2.0;
pub(crate) const EGG_THROW_SETTLE: f32 = 20.0;
/// What a throw takes from the start of its aim to its landing, and how fast an egg is carried
const EGG_THROW_TAKES: f32 = 60.0;
const CARRY_SPEED: f32 = 0.13;
/// The shuttle between the basket and the eggs lying by it: how far off the basket and its level
/// the feet and an egg are for it, and how far ahead the point the camera stays on is
const SHUTTLE_FAR: f32 = 12.0;
const SHUTTLE_LEVEL: f32 = 3.0;
const SHUTTLE_AHEAD: f32 = 10.0;
/// How far from a Fish Stick's axis an egg touches its stem and its top, and how deep that top is
const EGG_COLUMN_STEM: f32 = 1.8;
const EGG_COLUMN_TOP: f32 = 2.4;
const EGG_COLUMN_TOP_DEEP: f32 = 1.5;
/// A place for a throw with none from here: how far round the feet it is looked for, how many ways,
/// how near it counts, how far over or under their level, and how far from a Fish Stick
const THROW_PLACE_FROM: [f32; 3] = [2.0, 3.5, 5.0];
const THROW_PLACE_WAYS: usize = 8;
const THROW_PLACE_NEAR: f32 = 0.6;
const THROW_PLACE_LEVEL: f32 = 0.6;
const THROW_PLACE_OFF: f32 = 2.5;
/// Presents the aim has to have been still before a throw: the egg goes the way it is aimed when it
/// leaves, 10 to 13 frames after A
pub(crate) const EGG_AIM_STILL: u32 = 4;
/// A fall onto what stands below: from how high it is worth steering, and how near what stands there counts
const FALL_CLEAR_HIGH: f32 = 1.5;
const FALL_CLEAR_NEAR: f32 = 7.0;

/// The way off what stands below feet falling at a place, as the brain's `fall_clear` goes it: from each within [`FALL_CLEAR_NEAR`] and
/// lower, by its nearness; none with nothing so (the drive's reflex, and the mind's fall, [`crate::rollout`]'s)
pub(crate) fn fall_clear_way(
    p: [f32; 3],
    below: impl Iterator<Item = [f32; 3]>,
) -> Option<[f32; 2]> {
    let mut way = [0.0f32, 0.0];
    for c in below {
        let d = flat(c, p);
        if d < FALL_CLEAR_NEAR && c[1] < p[1] {
            let from = toward(c, p);
            way[0] += from[0] / d.max(0.5);
            way[1] += from[1] / d.max(0.5);
        }
    }
    (way[0] != 0.0 || way[1] != 0.0).then(|| unit2(way))
}
/// Feet in the water look this far round for ground this far over the line, up to this much over them
const LAND_LOOK: [f32; 5] = [1.0, 2.0, 3.0, 4.0, 6.0];
const LAND_OVER: f32 = 0.5;
/// Feet carried: the speed that is a knock's and what takes it down a frame, the speed that is more
/// than a walk's and what takes a swim let go down, the sea this far past where it ends and how it
/// is looked for
pub(crate) const KNOCK_SPEED_LAST: f32 = 0.012;
const KNOCK_SLOWS: f32 = 0.015;
const SLIDE_SPEED: f32 = 0.12;
const SLIDE_SLOWS: f32 = 0.0072;
const CARRIED_SPARE: f32 = 0.3;
const CARRIED_STEP: f32 = 0.5;
const CARRIED_SEA: f32 = 0.3;
const CARRIED_AS_ASKED: f32 = 0.5;
const LAND_UP: f32 = 3.0;
/// How near its aim, degrees, the feet stop for a throw from far, and how slow they have to be going
const EGG_AIM_STOPS: f32 = 15.0;
const EGG_THROW_SPEED: f32 = 0.03;
/// An egg comes to the feet from this far, a margin kept; the frames of the feet's speed toward it
/// they still go as the stick turns them back, and how near its level it has to be
const FETCH_TAKES: f32 = 1.5;
const FETCH_DRIFT: f32 = 5.0;
const FETCH_TURN_LEVEL: f32 = 0.8;
/// A throw on the move goes only where what the feet go across the throw carries the egg aside less than this before it is in: the basket
/// takes it within some 2 of its middle (`gun::EGG_CATCH_ALONG`, a margin kept; G)
const EGG_THROW_ASIDE: f32 = 1.0;
/// The swim's speed along the throw that its jump with A and B is thrown from (`brain::JUMP_SPEED_LEAST`, a jump's least)
const JUMP_THROW_SPEED: f32 = 0.07;
/// The throws' names
const EGG_THROW_SWIM: &str = "swim";
const EGG_THROW_JUMP: &str = "jump";
const EGG_THROW_STAND: &str = "stand";
/// Under this, ink comes before everything but a bite
pub(crate) const INK_LOW: f32 = 0.2;
/// A refill runs until this when nothing else is on: at 0.72 the feet wander onto the enemy's ink
/// instead of staying on what is ours
const INK_ENOUGH: f32 = 0.85;
/// Painting for its own sake stops under this: experts keep about 0.75 in hand (the player)
const INK_PAINT: f32 = 0.70;
/// Under this HP, our ink comes first: a bite takes 400 to 500, and a squid in it heals 17 a frame
/// after a second. Just under the 600 the enemy's ink drains to by itself, or that alone would stop
/// all work
const HP_LOW: i32 = 590;
/// How many frames before a zone's hit it is left, on top of the walk out
const LEAVE_SLACK: f32 = 45.0;
/// Height of a lesser Salmonid's middle over its feet: the aim is on it, not under it (the player: a habit of theirs
/// that aims low is nothing to learn from)
pub(crate) const BODY: f32 = 0.7;
/// Each one's width, for the aim's tolerance
const CHUM_WIDTH: f32 = 0.9;
const COHOCK_WIDTH: f32 = 1.4;
const SMALLFRY_WIDTH: f32 = 0.6;
/// A place being reached by feet this far off is gone to from here: flat distance is a poor measure
/// of a walk, so the estimate gets this much on top
const WALK_DETOUR: f32 = 1.25;

/// A refill's swim toward the plan's next place: the ways it looks along, its step along each, how
/// far it goes at the most, and how near the place it stands
const REFILL_WAYS: usize = 16;
const REFILL_STEP: f32 = 0.5;
const REFILL_FAR: f32 = 12.0;
const REFILL_THERE: f32 = 1.0;

/// A bomb's share of the tank, and a little
const BOMB_INK: f32 = 0.72;
/// A Maws is bombed from this far at the most (kept from the build the player called very accurate)
pub(crate) const BOMB_REACH: f32 = 8.0;
/// Nearer than this the aim can't get down to it: out of its bite first, then the bomb
const BOMB_NEAREST: f32 = 2.5;
/// Frames R is down at the least
pub(crate) const BOMB_HOLD: f32 = 6.0;
/// Shots at a Maws with bomb's ink and this to spare, unless its HP is down to where shots end it:
/// the bomb does more than a tank of shots
const MAWS_SHOT_SPARE: f32 = 0.1;
/// Frames from R's release to the bomb flying; kept
const BOMB_LEAVES: f32 = 3.0;
/// A bomb's speed early in its flight, units a frame; kept
const BOMB_SPEED: f32 = 1.0;
/// Degrees off the aim a bomb goes at; kept
const BOMB_AIMED: f32 = 6.0;
/// Frames past its time a release waits for the aim; kept
pub(crate) const BOMB_WAIT: u64 = 10;
/// A Maws rises for this long, and a bomb should reach it this far into its bite
const MAWS_PRE_FRAMES: f32 = 60.0;
const MAWS_ARRIVE: f32 = 5.0;
/// Its swallow's reach from its middle
const MAWS_SWALLOW: f32 = 2.5;
/// How far past its rise's zone the feet stand for the throw, and how near that place counts as
/// there
const MAWS_STAND_OUT: f32 = 0.5;
const MAWS_STAND_NEAR: f32 = 0.3;
/// Height aimed over the target per unit of distance, for the bomb's arc; kept
const BOMB_LIFT: f32 = 0.2;
/// What the old law's steady offset added to the wanted pitch when those throws were seen to work:
/// the throw is kept as it was seen, not as it was meant
const BOMB_PITCH_KEPT: f32 = 0.07;
/// Frames before another bomb
pub(crate) const BOMB_AGAIN: u64 = 100;
/// Frames past the turn's own the camera takes to settle on a Maws's bomb: the law's three frames'
/// lag and its gain's tail
const MAWS_TURN_SETTLE: f32 = 8.0;
/// Of a Maws's swallow, what a bomb's way passing off its middle keeps clear of its edge to count
/// as going in
const MAWS_PASS_MARGIN: f32 = 0.5;
/// A Maws' behaviour states: about to come up, biting, after
const MAWS_PRE_ATTACK: u8 = 5;
const MAWS_ATTACK: u8 = 6;
const MAWS_POST: u8 = 8;
/// A Maws this near dead is shot, not bombed
const MAWS_SHOT_HP: i32 = 2000;

/// A Flipper-Flopper under this has had its fall, and is shot wherever it is
const FLIPPER_BROKEN: i32 = 4000;
/// The game counts a ring as painted at this share, where the rows' shares stop. It was 0.70, a
/// little over, which a ring standing 328 frames from its throw to its strike never reaches at the
/// measured 0.0020 a frame (0.66 with ZR down all of it)
pub(crate) const RING_DONE: f32 = 0.64;
/// How far short of that the look ahead still counts some of its kill, for the rate's spread from ring to ring: the share of it there
/// rising to all at the mark
pub(crate) const RING_SPREAD: f32 = 0.1;
/// What a ring's paint is called, for the look ahead too
pub(crate) const PAINT_RING: crate::brain::Name = "paint_ring";

/// How many of a ring's points a unit of walking to its stand is worth
const RING_WALK_COST: f32 = 4.0;
/// How many of its points a unit of height off its level is worth
const RING_LEVEL_COST: f32 = 20.0;
/// How far above or below a ring's middle its ground still counts as the ring's
const RING_LEVEL: f32 = 1.5;
/// How fast the aim goes over a ring, units a frame
const RING_SWEEP: f32 = 0.3;
/// Frames the aim stays on a place of a ring before the next: a shot's flight to its far rows, and
/// two cells of the map at the sweep's pace
const RING_AIM_HOLDS: u64 = 7;
/// Ways out of a ring weighed: places this far past its edge, and how many of the nearest
const LEAVE_EDGE_OUT: f32 = 1.0;
const LEAVE_EDGES_TRIED: usize = 4;
/// What of a ring is known, for the log: its cells, ours, just shot at, and not ours in reach
#[derive(Clone, Copy, Debug, Default)]
struct RingCells {
    all: u32,
    ours: u32,
    lately: u32,
    bare_in_reach: u32,
}

/// A place of a ring just shot at counts as painted for this many frames, a reading of the map and
/// its lag, over this far
const RING_AIM_FORGETS: u64 = 90;
/// What a shot paints of a ring on the ground round where it lands, units: the radius of a disc as
/// large as the cells a single shot made ours, and the degrees of turn that are worth a cell of it
const RING_SHOT_BLOB: f32 = 1.2;
/// What a cell of a ring that held our ink before the ring showed is worth to a shot, against one
/// that holds none: the ring counts both, and only the other adds to the ground ours
const RING_OLD_INK: f32 = 0.5;
const RING_TURN_A_CELL: f32 = 15.0;
/// Feet going faster than this have a way that a ring's aim keeps to, units a frame
const RING_AIM_GOING: f32 = 0.03;
const RING_AIM_COVERS: f32 = 1.0;
/// A ring's share a frame with the trigger down, in reach of it
pub(crate) const RING_SHARE_A_FRAME: f32 = 0.0031;
/// The feet are off a ring's level by more than this: on another floor than its middle's
pub const RING_OFF_LEVEL: f32 = 1.0;
/// What of [`RING_SHARE_A_FRAME`] the feet get off a ring's level: from under it its far side takes
/// a lob over the lip, from over it the shots come down short
pub(crate) fn ring_rate_from(feet_y: f32, centre_y: f32) -> f32 {
    let dy = feet_y - centre_y;
    if dy.abs() <= RING_OFF_LEVEL {
        1.0
    } else if dy < 0.0 {
        0.62
    } else {
        0.83
    }
}
/// Frames of paint a stand moved to is worth going for at the least, before the strike
const RING_STAND_PAINTS: f32 = 60.0;
/// How high a jump takes the feet
const RING_HOP_TOP: f32 = 1.2;
/// How near a ring's cell a lob at it has to come down to paint it, units
const RING_LOB_LANDS: f32 = 0.6;
/// A line of fire to the ground is checked to this far over it
const OVER_GROUND: f32 = 1.0;

/// A Scrapper's behaviour state stunned with its rear open
pub(crate) const SCRAPPER_DOWNED: u8 = 7;
/// Stopped by a shot
pub(crate) const SCRAPPER_STOPPED: u8 = 6;
/// Where its driver is, behind its middle and over it
pub(crate) const SCRAPPER_REAR: f32 = 0.4;
pub(crate) const SCRAPPER_DRIVER: f32 = 0.7;
/// Height shot at on its armour
const SCRAPPER_ARMOUR: f32 = 1.0;
/// How far behind its middle it is shot from
const SCRAPPER_BEHIND: f32 = 6.0;
/// Shots at its driver land from within 60 degrees of its back, the cosine
pub(crate) const SCRAPPER_REAR_HITS: f32 = 0.5;
/// Frames it lies down with its rear open: of 140 spells that were not ended by a kill, 7 in 10
/// ended at 240 to 246 and the rest later; past that the window is taken to be open as long again
/// as this
pub(crate) const SCRAPPER_DOWN_FRAMES: f32 = 240.0;
/// When a downed Scrapper not shot from behind gets its tap: this many frames after its last hit,
/// the aim's turn and a shot's way before the 240
pub(crate) const SCRAPPER_TAP_AT: f32 = 200.0;
pub(crate) const SCRAPPER_DOWN_MORE: f32 = 30.0;
/// The way round to its rear once down: 120 degrees of a circle as wide as the feet are off it, 4.6
/// at the least (`REAR_NEAREST`); the share of the driver's shots that land, the gun's coming up,
/// and what a stop that cannot be used for the kill is worth of it, the time it buys
const REAR_ROUND_LEAST: f32 = 4.6;
pub(crate) const REAR_ROUND_ARC: f32 = 2.09;
const SCRAPPER_HITS: f32 = 0.8;
const SCRAPPER_GUN_UP: f32 = 12.0;
pub(crate) const SCRAPPER_STOP_BUYS: f32 = 0.1;

/// A Slammin' Lid's behaviour states (the game's names)
const LID_PATH: u8 = 4;
const LID_LINEAR: u8 = 5;
const LID_STANDBY_START: u8 = 6;
const LID_STANDBY: u8 = 7;
const LID_CHARGE: u8 = 8;
const LID_FALL: u8 = 9;
const LID_LANDED: u8 = 10;
/// Feet higher than a Lid and this near it are on it
const LID_RIDE: f32 = 4.5;
/// How far off a Lid is gone after: it stops 14 from the feet and waits there for them for as long
/// as they do not come, so this is all of it
const LID_SEEK: f32 = 40.0;
/// Its head over its middle, its middle over the ground it lands on
pub(crate) const LID_HEAD_UP: f32 = 1.3;
/// Its fall by frames: the charge, the fall, down; and the shots that may not tell before the log
/// says it cannot be hit
const LID_CHARGE_FRAMES: f32 = 40.0;
const LID_FALL_FRAMES: f32 = 14.0;
const LID_DOWN_FRAMES: f32 = 100.0;
const LID_PATIENCE: u32 = 30;
const LID_LANDED_UP: f32 = 0.86;
/// Its rim, about its middle
pub(crate) const LID_RIM: f32 = 3.0;
pub(crate) const LID_RIM_UP: f32 = 0.75;
/// Where a straight shot goes from: as near as the rim lets it and within what stays straight
const LID_SHOOT_FROM: f32 = 6.9;
/// A jump onto it, up to here under its rim and from this far off its middle, taking these frames
const LID_JUMP_UNDER: f32 = 1.7;
const LID_JUMP_FROM: f32 = 3.8;
const LID_JUMP_FRAMES: f32 = 25.0;
/// Feet this far over its middle, within its rim, are on it
const LID_ON_TOP: f32 = 0.25;
/// How wide its head is to a shot coming down on it
const LID_HEAD_HIT: f32 = 0.7;

/// A Steelhead moving is kept at about this, to be in reach when its bomb comes out
const STEELHEAD_NEAR: f32 = 10.0;
/// Its state time when the bomb comes out on its head, when the shots start for it, what they take
/// to get there and the line to go out being about 10 frames, and when the feet and the aim are
/// kept for it
const STEEL_BOMB_AT: f32 = 78.0;
const STEEL_FIRE_FROM: f32 = 74.0;
const STEEL_READY_FROM: f32 = 30.0;
/// The bomb is at its side when it shows, 3.2 off to the left, and in front of it from this frame
/// on: the aim goes there, not after that
pub(crate) const STEEL_WEAK_SETTLED: f32 = 88.0;
/// Frames of fire with nothing lost before it counts as out of reach: the shots before the bomb is in front are none (see above)
const STEEL_PATIENCE: u32 = 60;
/// When the bomb leaves it, and how far along a shot's line it can be hit from
const STEEL_THROWN_AT: f32 = 164.0;
const STEEL_HITS_FROM: f32 = 8.0;
const STEEL_HITS_TO: f32 = 10.6;
/// Where its bomb comes up: over its feet, and toward the player
pub(crate) const STEEL_WEAK_UP: f32 = 7.5;
pub(crate) const STEEL_WEAK_OFF: f32 = 2.8;

/// A Drizzler's behaviour states: on the ground, about to shoot, shooting
const DRIZZLER_LANDED: u8 = 5;
const DRIZZLER_WAIT: u8 = 6;
const DRIZZLER_SHOT: u8 = 7;
/// How far from a Drizzler a rain bomb is best met (it flies 18, so 20 at least, even 30). It waits
/// 150 frames, flies 63 at 0.242, 15.2 units, then at 0.03 up to about 3 more, and takes 3 shots,
/// 20 frames with the first's flight. In a shot's 11.8 from `D` off at `x = D - 11.8` along, so
/// dead by about `x + 4.8` up to 15.2, then 0.6 further: from 25 it comes in reach at 13.2 and dies
/// at 15.6, 9.4 off the feet; 22, at 15 and 7 off; 28, not until 16.2. So 25: on its line, a shot's
/// reach and the bomb's way apart
const DRIZZLER_STAND: f32 = 25.0;
/// A rain bomb: its frames out at speed, how far along it hangs, what its slow part goes at and how
/// far, the frames from its first hit to its last on top of their flight, 3 hits at 360 or 4 at
/// 300, what is left over, and the least the feet stand off where it hangs, off the cloud it makes
const RAIN_FAST: f32 = 0.242;
const RAIN_FAST_FRAMES: f32 = 63.0;
const RAIN_HANGS_AT: f32 = 16.5;
const RAIN_SLOW: f32 = 0.03;
const RAIN_SLOW_FOR: f32 = 3.0;
const RAIN_SHOTS: f32 = 26.0;
const RAIN_SHOTS_SPARE: f32 = 12.0;
const RAIN_OFF_LEAST: f32 = 7.0;
/// How far off a rain bomb on its way has the feet's attention: all of its flight from the longest stand
const RAIN_WATCHED: f32 = 30.0;
/// How far past the gun's reach a rain bomb is fired at: it comes on into reach as the shots fly
pub(crate) const RAIN_FIRES_PAST: f32 = 3.0;
/// How far off a rain bomb's line still counts as on it, for the distance to it: the game allows
/// 0.17
const RAIN_LINE: f32 = 0.1;

/// A Big Shot's body over its feet
const BIG_SHOT_BODY: f32 = 1.5;

/// A Flyfish's behaviour state with its launchers open
pub const FLYFISH_SHOT: u8 = 5;
/// How far a Flyfish is gone after
const FLYFISH_SEEK: f32 = 100.0;
/// And between its shots, with no missile about: to where it is thrown at from
const FLYFISH_WAIT_SEEK: f32 = 100.0;
/// Frames into its Shot its launchers are down, and how far they came down by then
const FLYFISH_LOW_FROM: u64 = 60;
const FLYFISH_DROP: f32 = 3.4;
/// A bomb is known to have told by its launcher's HP this long after its hold began, and a launcher
/// is the one aimed at within this far
const BOMB_TELLS: u64 = 150;
/// Frames from a bomb's release to its launcher's HP gone
const BOMB_FLIES: f32 = 112.0;
const LAUNCHER_SAME: f32 = 2.0;
/// Until this far into its Shot a throw gets there before they go up
const FLYFISH_LOW_TO: u64 = 370;
/// A lob comes down through this height over a launcher's point, into its cup from above: one
/// coming in level has to clear the rim, to within tenths, and the launcher's height moves by more
/// than that
const FLYFISH_RIM_OVER: f32 = 0.4;
/// How far off the exact sum a throw at its launcher may be, and how near no bomb comes down on one
pub(crate) const FLYFISH_THROW_SLACK: f32 = 0.4;
pub(crate) const FLYFISH_TOO_NEAR: f32 = 9.5;
/// Between a Flyfish's bombs, the places swum to while the tank fills: how far inside a bomb's
/// reach they are kept, the distance from the launcher the throw is surest from and what a unit off
/// it costs, frames, what a frame of the way there costs against a frame more before what chases
/// gets there, how near a place counts as reached, how much longer than the tank's wait a margin
/// from what chases is worth having, and how soon after the feet get there a landing on it still
/// counts
const SWIM_REACH_IN: f32 = 0.5;
const SWIM_BEST_OFF: f32 = 12.5;
const SWIM_OFF_COSTS: f32 = 4.0;
const SWIM_WAY_COSTS: f32 = 0.5;
const SWIM_THERE: f32 = 0.8;
const SWIM_CHASED_MORE: f32 = 60.0;
const SWIM_LANDS_SLACK: f32 = 15.0;
/// A throw on the move: from this speed of the feet, at most this speed as the bomb leaves, and
/// frames from R's first frame to its launch
const MOVING_THROW_FROM: f32 = 0.05;
const MOVING_LAUNCH_SPEED: f32 = 0.11;
const MOVING_LAUNCH_AFTER: f32 = 9.0;

/// Frames for the hands to bring the aim onto a throw from so many degrees off it (the larger of
/// yaw and pitch), to within [`THROW_AIMED`]: the 75th percentile of each band
const AIM_SETTLES: [(f32, f32); 7] = [
    (4.0, 9.0),
    (8.0, 16.0),
    (15.0, 25.0),
    (30.0, 29.0),
    (60.0, 35.0),
    (90.0, 40.0),
    (180.0, 48.0),
];

/// [`AIM_SETTLES`] at so many degrees off: none on it
fn aim_settles(off: f32) -> f32 {
    if off <= THROW_AIMED {
        return 0.0;
    }
    AIM_SETTLES
        .iter()
        .find(|(upto, _)| off < *upto)
        .map_or(AIM_SETTLES[AIM_SETTLES.len() - 1].1, |(_, f)| *f)
}

/// A throw swum off what bites ([`Brain::flyfish_swim_off`]): how many ways round are looked at,
/// the step their ground is looked at by, and how near the feet's way a swim already going must be
/// for the throw to go from it
const SWIM_OFF_WAYS: usize = 16;
const SWIM_OFF_STEP: f32 = 0.5;
const SWIM_OFF_SAME: f32 = 0.9;

/// A throw on the move ([`Brain::moving_throw`]): where the feet are as it leaves, its pitch, the point its flat aim is on and the feet's way
#[derive(Clone, Copy, Debug)]
struct MovingThrow {
    launch: [f32; 3],
    pitch: f32,
    aim: [f32; 3],
    way: [f32; 2],
}
/// How far off a launcher a stand is: a lob's reach is about 11 to 14 at the pitches it takes
const FLYFISH_STAND_AT: [f32; 5] = [12.5, 13.3, 11.7, 14.0, 10.9];
/// What the place in hand counts over another, frames: one a step better is no reason to walk
const PLACE_KEPT: f32 = 60.0;
/// A stand's ground is at least this far under a launcher: over that it needs no lob
const FLYFISH_OVER_GROUND: f32 = 3.0;
/// Degrees off a throw at a launcher goes at: half a unit at 13
pub(crate) const THROW_AIMED: f32 = 2.0;
/// Frames after R's release that the aim still counts: a throw goes along the aim of 3 frames on
const BOMB_AIM_AFTER: u64 = 5;
/// Frames for the aim to settle on a throw
const THROW_SETTLE: f32 = 45.0;

/// A Fish Stick's states once down: on the ground, shooting, and at the wave's end
const PILLAR_LAND: u8 = 8;
/// What it reads as it shows, before it has a state
const PILLAR_STATE_UNKNOWN: u8 = 255;
const PILLAR_ATTACK: u8 = 9;
const PILLAR_ESCAPE: u8 = 10;
/// A Fish Stick further than this on the ground is left alone
const PILLAR_SEEK: f32 = 45.0;
/// On top of a pillar, nearer its axis than this is well on it
pub(crate) const PILLAR_MIDDLE: f32 = 0.7;
/// Feet this far under a Fish Stick's top and higher are at its lip or over it: the column part's
/// and a part held up there's
const LIP_UNDER: f32 = 0.6;

/// Whether the feet stand on a Fish Stick's top: out of the air and off its side, at its top's
/// height, within [`PILLAR_MIDDLE`] of its axis. Its top is 1.06 each way of the axis (the post),
/// and a kid's body holds it beside it with its feet off the top
pub(crate) fn on_the_top(w: &World, axis: [f32; 3], top: f32) -> bool {
    let p = w.pos();
    w.me.under_feet != walls::AIR
        && !walls::on_wall(w)
        && p[1] >= top - LIP_UNDER
        && flat(p, axis) <= PILLAR_MIDDLE
}
/// How far from its axis a stand on its top is good for its fish
const PILLAR_STAND: f32 = 1.6;
/// From how far on the ground a pillar's side is painted at the most: past most of the enemy's ink
/// round it, the paint still getting to the top
const CLIMB_FROM: f32 = 6.5;
/// How far short of an egg on a column's top the feet aim
const EGG_TOP_SHORT: f32 = 0.5;
/// How high over what it lies on an egg's middle is
pub(crate) const EGG_OVER_TOP: f32 = 0.9;
/// What an egg up there counts for among what guards the feet: over them all (a guard's is 0 to 1)
const EGG_TOP_OVER_GUARD: f32 = 1.2;
/// How near its aim a throw from a column's top goes, degrees
pub(crate) const TOP_THROW_AIM: f32 = 3.0;
/// Where on a Fish Stick's top a throw is made from: this far from its axis on the basket's side,
/// and how near that will do
const TOP_THROW_RIM: f32 = 1.2;
const TOP_THROW_NEAR: f32 = 0.4;
/// Under this on the timer no ink is waited for up there
const TOP_REFILL_LATE: i32 = 300;
/// An egg this far over the water is worth fetching, however near the edge
const EGG_OVER_SEA: f32 = 2.0;
/// An egg comes to the feet from this far off, a margin kept, within this much height of them, and
/// with a bite this many frames off a place at the water's edge is left for later
const PICKUP_REACH: f32 = 1.4;
const PICKUP_HEIGHT: f32 = 1.2;
const FETCH_SHORE_CLEAR: f32 = 120.0;
/// Under this on the timer the quota's egg comes before a kill window
const FETCH_LATE: i32 = 900;
/// The ink a climb's paint takes: 30 shots
pub(crate) const CLIMB_INK: f32 = 0.35;
/// Frames before a Fish Stick is down that the feet waiting at its stand for its strip stand as a
/// kid, not a squid: a trigger from a squid's form fires 10 frames on, from a kid's 2, and ZL takes
/// some frames to let the squid go
const STRIP_KID_BEFORE: f32 = 20.0;
/// Paint round about: the ink kept for a throw, how far out it looks, how near the feet's level, and units
/// a radian of turning counts as
const PAINT_KEEPS: f32 = 0.75;
/// A sweep's next burst waits for this much more than where the last stopped, or nearly a full tank
const PAINT_FILLS_BY: f32 = 0.5;
const PAINT_FILLS_MOST: f32 = 0.95;
/// How low the tank goes painting with time to fill it again
const PAINT_INK_LEAST: f32 = 0.25;
/// A paint sweep: how far to each side of the way, radians, and how fast it goes
const PAINT_SWEEP: f32 = 0.25;
const PAINT_SWEEP_RATE: f32 = 0.05;
/// A strip: frames of held fire walking, then of a swim of what is painted, by the player's before
/// GO, which takes this many units ahead being ours; how many ways are looked at, how far, and what
/// the way it looks counts for
const PAINT_FIRE_FRAMES: u32 = 90;
const PAINT_SWIM_FRAMES: u32 = 40;
const PAINT_SWIM_NEEDS: u32 = 3;
const PAINT_WAYS: usize = 16;
const PAINT_WAY_LOOK: u32 = 10;
const PAINT_WAY_KEEPS: f32 = 3.0;
/// What the eggs up on a Fish Stick's top are worth to its climb, in eggs, since the look ahead has
/// no way up there: each as it is banked by the hands' own way (`carry`), each worth what an egg
/// banked then is ([`crate::rollout::PLAN_FADES`]) and nothing past the wave's end
pub(crate) fn top_eggs_worth(
    eggs: usize,
    to_top: f32,
    ink_on_top: f32,
    timer: f32,
    carry_down: f32,
    up_again: f32,
) -> f32 {
    let (mut t, mut ink, mut worth) = (to_top, ink_on_top, 0.0);
    for _ in 0..eggs {
        if ink >= EGG_THROW_INK || timer - t > TOP_REFILL_LATE as f32 {
            t += (EGG_THROW_INK - ink).max(0.0) / crate::rollout::TANK_FILLS + EGG_THROW_TAKES;
            ink = (ink - EGG_THROW_INK).max(0.0);
        } else {
            t += carry_down;
            if t <= timer {
                worth += (-t / crate::rollout::PLAN_FADES).exp();
            }
            t += up_again;
            continue;
        }
        if t > timer {
            break;
        }
        worth += (-t / crate::rollout::PLAN_FADES).exp();
    }
    worth
}
/// A strip of paint goes on: for how many frames without a step it still is one, how far past its
/// place, and what its way is worth over one with more bare ground ahead, in units of it
const STRIP_GAP: u64 = 6;
const STRIP_GOES: f32 = 5.0;
const STRIP_KEEPS: f32 = 4.0;
/// The least frames of a burst of paint
pub(crate) const PAINT_BURST: u64 = 24;
/// What comes within this far counts against a way at it, each for this many of its bare units
const PAINT_WAY_FROM: f32 = 25.0;
const PAINT_WAY_AT: f32 = 6.0;
/// What was ours longer ago than this, frames, is painted again: nothing says what has come over it since
const PAINT_FRESH: u64 = 600;
const PAINT_NEAREST: f32 = 2.0;
const PAINT_FARTHEST: f32 = 10.5;
const PAINT_NEW_LEAST: f32 = 3.0;
const PAINT_LEVEL: f32 = 1.2;
const PAINT_TURN: f32 = 2.0;
/// Units the enemy's ink counts as nearer than bare ground
const PAINT_ENEMY: f32 = 2.0;
/// What a retreat's end on our ink and on the enemy's counts for, units of distance kept
const RETREAT_OURS: f32 = 0.5;
const RETREAT_ENEMY: f32 = 1.5;
/// What a unit out of a firing Flyfish's bomb reach at a retreat's end costs it, units of distance
/// kept: a bite's way out goes round the launcher, not off from it
const RETREAT_OUT_OF_RANGE: f32 = 3.0;
/// With this many coming within this far, a guard on our ink swims
const GUARD_CROWD: usize = 2;
const GUARD_CROWD_NEAR: f32 = 6.0;
/// HP at or under which a guard swims rather than stands
const GUARD_HURT: i32 = 600;
/// Getting away up a wall: this many coming within this far, or one with HP low; how near a wall, at least
/// how high (what is 3 under the feet no longer bites, `danger`), and frames in hand at its foot
const UP_AWAY_CROWD: usize = 3;
const UP_AWAY_NEAR: f32 = 10.0;
const UP_AWAY_REACH: f32 = 6.0;
const UP_AWAY_HEIGHT: f32 = 3.0;
const UP_AWAY_MARGIN: f32 = 15.0;
/// Over a guard's value, which is at most 1; and what going on with the same wall is worth, frames
const UP_AWAY_VALUE: f32 = 1.1;
const UP_AWAY_KEEP: f32 = 40.0;
/// How near another top is the same wall
const UP_AWAY_SAME: f32 = 2.0;
/// Further than this past its stand from a side it has started on, it walks back there first
const CLIMB_BACK_FAR: f32 = 3.0;
/// The cosine round a column's axis within which the feet are on the side of its strip
const CLIMB_SAME_SIDE: f32 = 0.3;
/// How far from its axis its side is
pub(crate) const PILLAR_WIDTH: f32 = 1.0;
/// How far from its axis the feet may be on top of it
pub(crate) const PILLAR_ON_TOP: f32 = 3.0;
/// Its top over its base: where the feet stand on it; an egg's middle rests a little higher
pub(crate) const PILLAR_TOP: f32 = 10.0;
/// A lane to a column's wall stays this near its foot's height
pub(crate) const CLIMB_LEVEL: f32 = 1.2;
/// Its fish over its base and how far from its axis they go round, degrees a frame
pub(crate) const FISH_UP: f32 = 11.5;
pub(crate) const FISH_RADIUS: f32 = 4.6;
const FISH_TURN: f32 = 3.0;
/// A fish is hit by a shot leaving with it this many degrees from the spot, along its turn, and
/// what a line takes to be a shot on its way, less the frames that width has in it for its flight,
/// 2
const FISH_HIT_FROM: f32 = -24.0;
const FISH_HIT_TO: f32 = 12.0;
const FISH_SHOT_LAG: f32 = 1.0;
/// Frames of fire with no fish hit before the log says none can be: a lap of them, the last one having all of it to come round
const FISH_LAP_PATIENCE: u32 = 130;
/// The steepest a shot goes, degrees
const STEEPEST: f32 = 77.0;
/// A stand must put the spot on the circle this far along the line of fire at the most
pub(crate) const FISH_REACH_SHORT: f32 = 0.8;

/// A Stinger's behaviour state with its beam on (the game's names; F for the rest), and frames
/// between turns across it
pub(crate) const STINGER_SHOT: u8 = 7;
const BEAM_STEP: u64 = 100;
/// How far a Stinger is gone after
const STINGER_SEEK: f32 = 100.0;
/// How far a Snatcher is gone after
const SNATCHER_SEEK: f32 = 22.0;
/// How near its stand by the basket the feet count as there for a Snatcher's cut
const SNATCHER_STAND_NEAR: f32 = 1.0;
/// How near the feet go to shoot what is high up: a shot's reach less a margin
const SHOOT_FROM: f32 = 10.0;

/// Frames of painting before GO, which comes about 840 frames after the hand-over: the rest
/// refills, and the player goes into the wave with 0.58 in the tank
const OPENING_PAINT: u64 = 720;
/// GO's frame after the first row, and the frame the last fill begins at
const OPENING_GO: u64 = 816;
const OPENING_FILL: u64 = 676;
/// How far off the opening's shots are aimed, about
const OPENING_REACH: f32 = 10.0;
/// The walls up to the basket's platform: within so far of it, its level so near the basket's, a
/// wall at least a step high, ones this near the same wall, and what of a top may stay bare
const PLATFORM_WALLS_WITHIN: f32 = 18.0;
const PLATFORM_LEVEL: f32 = 0.8;
const PLATFORM_STEP: f32 = 1.5;
const PLATFORM_WALL_APART: f32 = 4.0;
const PLATFORM_TOP_LEFT: f32 = 0.3;
/// How far from home the opening's patch grows, and how far up or down a step of it may go
const OPENING_PATCH: f32 = 20.0;
/// Frames a place takes once there, the aim and the shots, over the walk to it, in weighing what is worth painting first in the opening
const OPENING_AIM: f32 = 30.0;
const PATCH_STEP: f32 = 1.0;
/// The patch's rings painted together, steps of it from home, and the walk that is worth a cell of
/// a shot's cover, units
const PATCH_RING: u32 = 1;
const PATCH_WALK_A_CELL: f32 = 4.0;
/// How far off a boss is near enough for its own tactic to take over
const HUNT_NEAR: f32 = 18.0;
/// Nothing is painted for its own sake with a bite coming within this many frames
const PAINT_CLEAR: f32 = 200.0;
/// How far past the gun's reach an Eel's driver is in it, the shot's width: the one test of its
/// tactic's shot, the drive's and the mind's
pub const EEL_DRIVER_WIDE: f32 = 1.0;
/// How much of an Eel's body must be out before its tail moves and a stand means anything
const EEL_STRETCHED: f32 = 16.0;
/// What a place not on a way round costs, in frames of the head's way: enough for any other place
/// to come first, while one is left
const EEL_OFF_ROUND: f32 = 1000.0;
/// A way back past its head to its tail: its head at least this far off when it is taken, how far it looks, frames,
/// what a place by its body and one in a bite's reach cost it, how near its head it may pass, and the frames its head
/// must be from the end of it: some of its 14 shots' 84, and its HP stays down for the next time
const EEL_PASS_HEAD_AT: f32 = 6.0;
const EEL_PASS_FRAMES: f32 = 450.0;
const EEL_PASS_BODY: f32 = 60.0;
const EEL_PASS_BITTEN: f32 = 30.0;
const EEL_PASS_KEEP: f32 = 4.5;
/// A pass's driver in reach for this much of fire, frames, and the head this far behind at the end,
/// at the least: its HP stays down for the next
const EEL_PASS_FIRE: f32 = 45.0;
const EEL_PASS_LEAD: f32 = 15.0;
/// How wide of where its head is the way is drawn: it comes toward the feet meanwhile (a sum: a swim round it this wide
/// passes it at 5.5, 8 wide at 4.4; a walk at 2.9)
const EEL_PASS_WIDE: f32 = 10.0;
/// And how far from where its head is now it ends: it will have come after the feet
const EEL_PASS_ENDS_OFF: f32 = 8.0;
/// Frames of its head's way kept in hand when shooting at its driver: from our ink, and from anywhere else
const EEL_LEAVE_SWIM: f32 = 20.0;
const EEL_LEAVE_WALK: f32 = 35.0;
/// Frames the head has to be behind on a place for it to be gone through at all
const EEL_PLAN_MARGIN: f32 = 12.0;
/// How far a plan looks, frames, and how far ahead its head's ways are reckoned, about half a ring
const EEL_PLAN_FRAMES: f32 = 400.0;
const EEL_HEAD_LOOK: f32 = 700.0;
/// The most an Eel's head goes down from one cell of the grid to the next away from the feet
/// ([`EEL_FOLLOWS_DOWN`]): it goes by ramps and not off a step's face, so feet under the basket's
/// step (1.5) are a way round from a head on top of it farther off
const EEL_DROP: f32 = 0.6;
/// Within this of the feet an Eel's head follows them off a step's face: into a place that near
/// them it goes down from one cell to the next as a player does, wherever it is now, and by ramps
/// alone elsewhere
const EEL_FOLLOWS_DOWN: f32 = 7.0;
/// How far over its head a place is out of its bite
pub(crate) const EEL_OVER_HEAD: f32 = 3.5;
/// How far ahead a plan reckons with what bites: further on it will have gone elsewhere
const EEL_PLAN_CHASER_FRAMES: f32 = 45.0;
/// A plan is made again at the latest this many frames on, or this near its place
const EEL_PLAN_KEPT: u64 = 90;
const EEL_PLAN_LEAST: u64 = 12;
/// Frames of a plan's first steps that may be near an Eel's body, when it starts there
const EEL_BODY_LEAVE: f32 = 40.0;
/// A place is no corner with this many ways of eight going on this far; how many of the best are
/// tried, one in so many
const EEL_OPEN_WAYS: usize = 4;
const EEL_OPEN_FOR: f32 = 5.0;
const EEL_PLACES_TRIED: usize = 1500;
/// A place stays a way out when from it the feet go on this far within so many frames, ahead of the
/// head; so many of the open ones are tried
pub(crate) const EEL_ONWARD_GOES: f32 = 8.0;
const EEL_ONWARD_FRAMES: f32 = 180.0;
const EEL_ONWARD_TRIED: usize = 12;
const EEL_PLACES_STEP: usize = 10;
/// Ground speed a plan reckons with over the enemy's ink
pub(crate) const EEL_OVER_INK: f32 = 0.065;
const EEL_PLAN_NEAR: f32 = 2.5;
/// With its head nearer than this it comes before all else: its bite's reach and the frames a jump
/// up a step or a swim off takes
const EEL_SURVIVE_AT: f32 = danger::EEL_HEAD_RADIUS + danger::EEL_SPEED * 20.0;
/// Further than a shot's reach by this, the camera has no business with its tail: it goes along the way,
/// the feet's way being by the camera and the way's shots along it
const EEL_LOOK_OVER: f32 = 4.0;
/// Frames in hand over its last shots, and how near its driver the aim has to be, degrees, for the feet to stay
/// for them with its head coming
const EEL_FINISH_SLACK: f32 = 12.0;
/// A run round its head: how far off the head counts, and how much a unit of that is worth against a unit nearer
/// its tail; how near its body a way may go in its first frames, and what that costs; what the shore costs, and
/// how much what the feet are doing is worth
const EEL_HEAD_SAFE: f32 = 8.0;
/// How far a way on from the end of a run has to go, away from the head, for the run not to end in
/// a corridor
pub(crate) const EEL_ONWARD_FAR: f32 = 16.0;
/// How many frames of a lead over its head make a race to a place a sure one: its head chases where
/// the feet are, not as the crow flies to where they go, and turns as they do; and to how many
/// frames of the look its ground is read for the same answer
const EEL_RACE_LEAD: f32 = 12.0;
const EEL_CORNER_FRAMES: f32 = 6.0;
const EEL_HEAD_WORTH: f32 = 40.0;
const EEL_BODY_LOOK: i32 = 40;
const EEL_BODY_MARGIN: f32 = 0.5;
const EEL_BODY_COST: f32 = 40.0;
const EEL_SHORE_COST: f32 = 8.0;
const EEL_GRATE_COST: f32 = 100.0;
const EEL_OFF_ROUND_COST: f32 = 30.0;
const EEL_WAY_KEPT: f32 = 5.0;
const EEL_FINISH_AIM: f32 = 12.0;
/// What our ink under a place is worth in frames of lead: it is twice as fast from there
const EEL_OWN_INK: f32 = 25.0;
/// A place the tail comes by, with time to shoot it, against frames of the head's way
const EEL_STAND_WORTH: f32 = 800.0;
const EEL_STAND_NEAR_END: f32 = 400.0;
const EEL_FULL_HP: f32 = 5000.0;
/// A burst's worth of fire, from a place with the tail near and the head not yet: a kill is 14
/// shots, 84 frames, at 360 a shot, more than the head leaves in one go
const EEL_KILL_FRAMES: f32 = 36.0;
/// How far from home the walk that paints goes round
const PATROL_RADIUS: f32 = 6.0;

/// The race for its driver: the share of shots that land, frames for the gun to come up, and by how much the kill is to come first
const EEL_HITS: f32 = 0.8;
const EEL_GUN_UP: f32 = 12.0;
const EEL_RACE_MARGIN: f32 = 30.0;
/// How far its head is kept from a place at the end
const EEL_HEAD_KEEP: f32 = 3.0;
/// How far a stand is kept from what its body will pass over: its touch and a margin, the body by its segments, which it follows (it was 3.5
/// from its points, the tail's too, which kept every stand off the tail the player shoots from point-blank)
const EEL_BODY_KEEP: f32 = danger::EEL_BODY_RADIUS + EEL_BODY_MARGIN;
/// A step up from its head's level its head does not come up but goes round by a ramp, and the
/// frames that takes, are the nav's own: the head's ground has no climbs. So feet waiting at a
/// step's foot on its coming way go up as it nears, with the whole way round to shoot from
const EEL_STEP_LEAST: f32 = 1.0;
/// Its head does not turn as the feet go up a step: it goes on toward them on its level, then turns
/// and goes round from there. The frames and how far
const EEL_TURN_FRAMES: f32 = 56.0;
const EEL_TURN_GOES: f32 = 4.4;
/// How long its driver is to stay in reach of a step's top for the top to be one: some shots past
/// the gun's coming up
const EEL_STEP_SHOOTS: f32 = 48.0;
/// How long feet up a step's top wait there for its driver to come in reach, in steps of so many
/// frames
const EEL_STEP_WAITS: usize = 30;
const EEL_STEP_WAIT_EVERY: f32 = 10.0;
/// How near the step's top its foot is, and the most foot places tried
const EEL_FOOT_REACH: f32 = 2.5;
const EEL_FEET_TRIED: usize = 3;
/// The feet go up when its front is this near: its bite's reach and what it comes on in a jump's
/// frames, a unit to spare
pub(crate) const EEL_CLIMB_AT: f32 = danger::EEL_HEAD_RADIUS + EEL_SPEED * 40.0 + 1.0;

/// A lesser Salmonid's aim point
pub(crate) fn body_of(s: &Foe) -> [f32; 3] {
    [s.pos[0], s.pos[1] + BODY, s.pos[2]]
}

/// The place on a Fish Stick's circle at an angle. Where on a Fish Stick's circle the gun is on
/// now, from its top: where the line from the muzzle crosses it. So the aim asked for is the aim
/// there is, and it holds one spot and the fish come to it, each shot down as its lap brings it
/// round
pub(crate) fn fish_angle_held(s: &Foe, p: [f32; 3], forward: [f32; 2]) -> f32 {
    let m = gun::muzzle(p, forward);
    let (x, z) = (m[0] - s.pos[0], m[2] - s.pos[2]);
    let b = x * forward[0] + z * forward[1];
    let disc = b * b - (x * x + z * z - FISH_RADIUS * FISH_RADIUS);
    let t = -b + disc.max(0.0).sqrt();
    (z + forward[1] * t).atan2(x + forward[0] * t)
}

fn fish_spot(s: &Foe, angle: f32) -> [f32; 3] {
    fish_place(s.pos, angle)
}

/// The place on a Fish Stick's circle round an axis at an angle: the game's circle
/// ([`crate::fishlaw::circle_point`]), else [`FISH_RADIUS`] and [`FISH_UP`]
pub(crate) fn fish_place(axis: [f32; 3], angle: f32) -> [f32; 3] {
    crate::fishlaw::circle_point(axis, angle)
}

/// A lesser Salmonid's width
pub(crate) fn width_of(kind: u8) -> f32 {
    match kind {
        KIND_CHUM => CHUM_WIDTH,
        KIND_COHOCK => COHOCK_WIDTH,
        KIND_SMALLFRY => SMALLFRY_WIDTH,
        _ => 1.0,
    }
}

/// Where a Fish Stick not yet down will come down, if it says
pub(crate) fn landing_of(s: &Foe) -> Option<[f32; 3]> {
    let flying = matches!(s.raw.behaviour_state, 4..=7 | PILLAR_STATE_UNKNOWN);
    (s.raw.kind == KIND_PILLAR && s.alive() && flying && finite(s.raw.aim)).then_some(s.raw.aim)
}

/// Whether a Fish Stick is down, and so is there to go up
pub(crate) fn column_states(s: &Foe) -> bool {
    s.raw.kind == KIND_PILLAR
        && matches!(
            s.raw.behaviour_state,
            PILLAR_LAND | PILLAR_ATTACK | PILLAR_ESCAPE
        )
}

/// Whether a Salmonid stands in the light of a raised Lid, which stops ink
fn under_lid(w: &World, s: &Foe) -> bool {
    w.foes.iter().any(|l| {
        l.alive()
            && l.raw.kind == KIND_LID
            && matches!(
                l.raw.behaviour_state,
                LID_PATH | LID_LINEAR | LID_STANDBY_START | LID_STANDBY
            )
            && flat(l.pos, s.pos) < LID_FALL_RADIUS
    })
}

/// How far on the ground a point can be from the feet and a shot still reach it
fn flat_reach(feet_y: f32, point_y: f32, along: f32) -> f32 {
    // By the shot's flight for the height, short of it by what `along` is short of the reach
    gun::reach_over(point_y - (feet_y + gun::MUZZLE_UP)) - (gun::reach() - along).max(0.0)
}

/// How soon a Steel Eel's head at a place can be at each cell of the grid by the ground, frames,
/// with feet at a place: it goes by ramps at its pace and down no more than [`EEL_DROP`] from one
/// cell to the next but within [`EEL_FOLLOWS_DOWN`] of the feet, so far as [`EEL_HEAD_LOOK`], and
/// does not cross what the feet do not; each cell its soonest over the levels it holds, infinite
/// where it gets to none; and whether it got anywhere
pub fn eel_head_ground(nav: &mut Nav, head: [f32; 3], feet: [f32; 3]) -> (Vec<f32>, bool) {
    let (ox, oz, cell, nx, nz) = (
        nav.grid.ox,
        nav.grid.oz,
        nav.grid.cell,
        nav.grid.nx,
        nav.grid.nz,
    );
    let cell_of = move |q: [f32; 3]| {
        let (ix, iz) = (((q[0] - ox) / cell) as usize, ((q[2] - oz) / cell) as usize);
        (ix < nx && iz < nz).then_some(iz * nx + ix)
    };
    let mut head_times = vec![f32::INFINITY; nx * nz];
    let mut heard = false;
    nav.spread_on_ramps(
        head,
        EEL_HEAD_LOOK,
        &|q| {
            if flat(q, feet) <= EEL_FOLLOWS_DOWN {
                crate::nav::DROP
            } else {
                EEL_DROP
            }
        },
        &|_| EEL_SPEED,
        &mut |q, t| {
            if let Some(i) = cell_of(q) {
                head_times[i] = head_times[i].min(t);
                heard = true;
            }
        },
    );
    (head_times, heard)
}

/// Whether an egg at a point would touch a Fish Stick: its stem, or its top from under
fn egg_on_column(axis: [f32; 3], q: [f32; 3]) -> bool {
    let top = axis[1] + PILLAR_TOP;
    let off = flat(axis, q);
    q[1] >= axis[1]
        && q[1] <= top + EGG_RADIUS
        && (off < EGG_COLUMN_STEM || (q[1] >= top - EGG_COLUMN_TOP_DEEP && off < EGG_COLUMN_TOP))
}

pub const PROBE_THUNDER: &str = "probe_thunder";

impl Brain {
    /// What everything asks for at this present
    pub fn proposals(&self, w: &World, fc: &Forecast) -> Vec<Proposal> {
        let mut out = Vec::with_capacity(24);
        self.water(w, &mut out);
        self.fall_clear(w, fc, &mut out);
        self.evade(w, fc, &mut out);
        self.under_fire(w, fc, &mut out);
        self.escape(w, fc, &mut out);
        self.bomb_in_hand(w, &mut out);
        self.paint_ground(w, fc, &mut out);
        if !w.before_go() {
            self.rescue(w, &mut out);
        }
        if w.before_go() {
            self.opening(w, &mut out);
            return out;
        }
        self.guard(w, fc, &mut out);
        self.up_away(w, fc, &mut out);
        self.ink(w, fc, &mut out);
        self.carry(w, fc, &mut out);
        self.maws(w, fc, &mut out);
        self.flipper(w, fc, &mut out);
        self.eel(w, fc, &mut out);
        self.scrapper(w, &mut out);
        self.lid(w, fc, &mut out);
        self.steelhead(w, &mut out);
        self.drizzler(w, &mut out);
        self.flyfish(w, fc, &mut out);
        self.pillar(w, fc, &mut out);
        self.stinger(w, fc, &mut out);
        self.snatcher(w, &mut out);
        self.big_shot(w, &mut out);
        self.climb_for_egg(w, &mut out);
        self.fetch(w, fc, &mut out);
        self.fight(w, fc, &mut out);
        self.heal(w, fc, &mut out);
        self.hunt(w, &mut out);
        self.patrol(w, fc, &mut out);
        out
    }

    /// Feet at the water's edge: the nearest high ground, before anything else
    pub(crate) fn water(&self, w: &World, out: &mut Vec<Proposal>) {
        let Some(nav) = self.nav.as_ref() else { return };
        // Over water on a jump is what it is for
        if self.swim_jump.is_some() {
            return;
        }
        let p = w.pos();
        // Feet carried toward the sea, by a bite's knock or a swim let go: against it at once,
        // while the speed can still be met
        let speed = self.moved[0].hyp(self.moved[1]);
        let way = unit2(self.moved);
        // Going where the stick asks is not being carried: that way has its own look at what is ahead
        let as_asked = self
            .asked
            .is_some_and(|d| d[0] * way[0] + d[1] * way[1] > CARRIED_AS_ASKED);
        // A knock's end is still a drift, 0.02 a frame with the stick let go, and with the sea this
        // near that is the job; but feet going where the stick asks, no faster than their own walk
        // or swim, are the look's and no knock's: the stick put back against them held the feet on
        // the sea's edge while what had bitten came on
        let own = if w.squid() { SWIM } else { WALK };
        let knocked =
            w.f < self.knocked_until && speed >= KNOCK_SPEED_LAST && !(as_asked && speed <= own);
        // And going for the gap the path jumps is what the speed is for: at it this turned the feet
        // back
        let for_a_gap = self.jump_ahead(p).is_some_and(|(a, l)| {
            let line = toward(a, l);
            way[0] * line[0] + way[1] * line[1] > CARRIED_AS_ASKED
        });
        let sliding =
            speed >= SLIDE_SPEED && w.me.under_feet != walls::AIR && !as_asked && !for_a_gap;
        if (knocked || sliding) && self.carried_to_sea(p, way, speed, knocked) {
            let mut i = Proposal::new(Layer::Survive, 3.0, "knocked", format!("at {speed:.2}"));
            i.feet = Feet::Dir([-way[0], -way[1]]);
            i.swim = knocked && matches!(w.me.under_feet, 0 | walls::AIR);
            i.hurry = true;
            out.push(i);
            return;
        }
        // In the air with the sea under it: a fall off a ledge or a Fish Stick has the air's 0.06 a
        // frame to get back over land, and nothing else matters
        let falling_in = w.me.under_feet == 5
            && self.column_under(w).is_none()
            && nav
                .grid
                .ground(p[0], p[1], p[2])
                .is_none_or(|g| g < nav.water + LAND_OVER);
        if !falling_in && (p[1] >= nav.water + 0.1 || w.me.under_feet == 5) {
            return;
        }
        let mut i = Proposal::new(Layer::Survive, 3.0, "land", format!("feet at {:.1}", p[1]));
        i.feet = self
            .land_way(p, w.me.velocity[1])
            .map_or(Feet::Find(Search::Land), Feet::Climb);
        // A squid in the air goes twice as far as a person (`fall_clear`)
        i.swim = w.me.under_feet == 0 || falling_in;
        out.push(i);
    }

    /// Falling onto what stands below, as off a Fish Stick when knocked: the air's little is all
    /// there is, and it goes away from them, not back to the wall they stand at. As a squid, with
    /// no shot: ZL held in the air keeps a swim's speed, 0.155 falling to 0.086, and lands 4.8 to
    /// 9.3 on the level, where a person's air is 0.05 to 0.06
    pub(crate) fn fall_clear(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let Some(nav) = self.nav.as_ref() else { return };
        if self.swim_jump.is_some() {
            return;
        }
        let p = w.pos();
        if w.me.under_feet != 5 || w.me.velocity[1] >= 0.0 || walls::on_wall(w) {
            return;
        }
        let Some(ground) = nav.grid.ground(p[0], p[1], p[2]) else {
            return;
        };
        if p[1] - ground < FALL_CLEAR_HIGH || self.column_under(w).is_some() {
            return;
        }
        let Some(way) = fall_clear_way(
            p,
            fc.chasers
                .iter()
                .chain(fc.out_of_height.iter())
                .map(|c| c.pos),
        ) else {
            return;
        };
        let mut i = Proposal::new(
            Layer::Survive,
            2.5,
            "fall_clear",
            format!("{:.1} up", p[1] - ground),
        );
        i.feet = Feet::Dir(way);
        i.swim = true;
        i.hurry = true;
        out.push(i);
    }

    /// Whether feet carried along a way at a speed, by a bite's knock (`knocked`) or a slide, come to the sea before they stop: the ground
    /// along it to as far as the carry goes at its slowing, and a little more, under the water line or none (the brain's `knocked`, and
    /// the mind's knock, [`crate::rollout`]'s)
    pub(crate) fn carried_to_sea(
        &self,
        p: [f32; 3],
        way: [f32; 2],
        speed: f32,
        knocked: bool,
    ) -> bool {
        let Some(nav) = self.nav.as_ref() else {
            return false;
        };
        let slows = if knocked { KNOCK_SLOWS } else { SLIDE_SLOWS };
        let goes = speed * speed / (2.0 * slows) + CARRIED_SPARE;
        (1..=(goes / CARRIED_STEP).ceil() as usize).any(|k| {
            let d = k as f32 * CARRIED_STEP;
            nav.grid
                .ground(p[0] + way[0] * d, p[1], p[2] + way[1] * d)
                .is_none_or(|g| g < nav.water + CARRIED_SEA)
        })
    }

    /// The way to land for feet over the sea or in it, as the brain's `land` goes it: straight at
    /// the nearest ground over the line, by the stick, what the feet can walk up to before anything
    /// a jump has to reach; none with no such ground near
    pub(crate) fn land_way(&self, p: [f32; 3], up: f32) -> Option<[f32; 2]> {
        let nav = self.nav.as_ref()?;
        let rises = up.max(0.0).powi(2) / (2.0 * crate::nav::JUMP_FALL) + 0.1;
        let nearest_up = |over: f32| {
            (0..16)
                .map(|k| k as f32 * core::f32::consts::FRAC_PI_8)
                .filter_map(|a| {
                    LAND_LOOK.iter().find_map(|r| {
                        let (x, z) = (p[0] + a.cos() * r, p[2] + a.sin() * r);
                        nav.grid
                            .ground(x, p[1] + over, z)
                            .filter(|y| *y >= nav.water + LAND_OVER)
                            .map(|_| (*r, [a.cos(), a.sin()]))
                    })
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
        };
        nearest_up(rises)
            .or_else(|| nearest_up(LAND_UP))
            .map(|(_, d)| d)
    }

    /// Whether feet in the air over a step's top come down past it in the sea, going on as they go.
    /// A step's jump held its stick inward to the end: from a kerb of 0.6 at the west edge of the
    /// 19.5 platform the feet flew over it and on into the water, HP 1000, an egg on the back
    pub(crate) fn flies_out(&self, w: &World, top: f32) -> bool {
        let (p, v) = (w.pos(), w.me.velocity);
        if w.me.under_feet != crate::walls::AIR || p[1] < top {
            return false;
        }
        let g = crate::nav::JUMP_FALL;
        let t = (v[1] + (v[1] * v[1] + 2.0 * g * (p[1] - top)).sqrt()) / g;
        self.falls_in([p[0] + v[0] * t, p[1], p[2] + v[2] * t], false)
    }

    /// Whether feet in the air at a place come down in the sea: no ground under them over the water line, and no Fish Stick's top (the
    /// brain's `land`'s `falling_in`)
    pub(crate) fn falls_in(&self, p: [f32; 3], on_a_column: bool) -> bool {
        self.nav.as_ref().is_some_and(|nav| {
            !on_a_column
                && nav
                    .grid
                    .ground(p[0], p[1], p[2])
                    .is_none_or(|g| g < nav.water + LAND_OVER)
        })
    }

    /// Whether a fall from a place over its ground is one that `fall_clear` steers: high enough over it, not onto a Fish Stick's top
    pub(crate) fn falls_clear_from(&self, p: [f32; 3], on_a_column: bool) -> bool {
        !on_a_column
            && self
                .nav
                .as_ref()
                .and_then(|nav| nav.grid.ground(p[0], p[1], p[2]))
                .is_some_and(|ground| p[1] - ground >= FALL_CLEAR_HIGH)
    }

    /// Out of a zone whose hit comes before the walk out plus a slack. Missiles have a way of their own, `under_fire`
    fn evade(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let p = w.pos();
        // An Eel's body and head have their own plan, which looks further than the nearest clear place
        let planned = self.eel_plan.is_some();
        let urgent = |z: &&danger::Zone| {
            // On the enemy's ink the way out takes far longer
            let feet = if w.me.under_feet == 2 {
                crate::brain::WADE
            } else {
                WALK
            };
            // A ring's ink comes long before its fall, so inside one is no place to wait A stopped
            // or downed Scrapper's body is a thing to go round, not one that hurts
            // (`danger::SCRAPPER_BODY`): left, it sent the feet off its rear in a squid's roll with
            // its window open
            z.hard
                && z.name != "missile"
                && z.name != danger::SCRAPPER_STANDING
                && !(planned && z.name == "eel")
                && z.holds(p, 1.0)
                && (z.name == "bomb"
                    || z.name == "flipper"
                    || z.frames
                        < ((z.radius + 1.0 - flat(z.centre, p)).max(0.0)) / feet + LEAVE_SLACK)
        };
        let Some(z) = fc.zones.iter().find(urgent) else {
            return;
        };
        let mut i = Proposal::new(
            Layer::Survive,
            2.0,
            "leave",
            format!("{} in {:.0}", z.name, z.frames),
        );
        i.feet = Feet::Find(Search::Clear);
        i.swim = w.me.under_feet == 0;
        // Only a Scrapper is faster than the feet, and stops to shots: one, with the aim about on
        // it, does it and takes its running front with it. And the gun goes only while the feet are
        // in the hit: outside it, within the margin, the shots go on as the feet do
        i.hurry = z.name != "scrapper" && z.holds(p, 0.0);
        if z.name == "scrapper"
            && w.nearest(|s| s.raw.kind == KIND_SCRAPPER).is_some_and(|s| {
                matches!(s.raw.behaviour_state, 4 | 5)
                    && aim_on(
                        w,
                        [s.pos[0], s.pos[1] + SCRAPPER_ARMOUR, s.pos[2]],
                        None,
                        15.0,
                    )
            })
        {
            i.swim = false;
        }
        // Out of a ring, ways out to weigh, not one picked: the nearest clear place, the ring's
        // stand, and its edge along each of 16 ways, the nearest few of them, each for the look
        // ahead's sum
        if z.name == "flipper" {
            let mut ways: Vec<[f32; 3]> = Vec::new();
            if self.ring.reachable && flat(self.ring.stand, z.centre) > z.radius {
                ways.push(self.ring.stand);
            }
            if let Some(nav) = self.nav.as_ref() {
                let mut edges: Vec<[f32; 3]> = (0..16)
                    .filter_map(|k| {
                        let a = k as f32 * core::f32::consts::FRAC_PI_8;
                        let out = z.radius + LEAVE_EDGE_OUT;
                        let (x, zz) = (z.centre[0] + a.cos() * out, z.centre[2] + a.sin() * out);
                        let y = nav.grid.ground(x, p[1] + 1.0, zz)?;
                        let q = [x, y, zz];
                        (nav.node_at(q).is_some() && !nav.is_shore(x, zz) && y >= nav.water)
                            .then_some(q)
                    })
                    .collect();
                edges.sort_by(|a, b| flat(*a, p).total_cmp(&flat(*b, p)));
                ways.extend(edges.into_iter().take(LEAVE_EDGES_TRIED));
            }
            for q in ways {
                let mut j = i.clone();
                j.feet = Feet::To(q, 1.0);
                out.push(j);
            }
        }
        out.push(i);
    }

    /// A salvo: eight missiles 20 frames apart, each landing where the feet were 71 frames before,
    /// so what counts is that they do not stop or come back for as long as it lasts. A way going
    /// somewhere at speed does as well, and shots go on from it: a strafe makes 0.135 a frame, a
    /// walk 0.096, 6.8 units in the time, against 5.8 that are enough
    fn under_fire(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        if !fc.salvo {
            return;
        }
        let dir = self.salvo_way(w, fc);
        let mut i = Proposal::new(
            Layer::Survive,
            1.5,
            "under_fire",
            format!(
                "{} landing",
                fc.zones.iter().filter(|z| z.name == "missile").count()
            ),
        );
        i.feet = Feet::Dir(dir);
        i.swim = w.me.under_feet == 0;
        // On the enemy's ink the feet go nowhere at a speed, whatever they wish
        i.keep_going = w.me.under_feet != 2;
        i.commit = Commit::GuardDir(dir);
        out.push(i);
    }

    /// The way on under a salvo: each direction gone along in the mind at what its ground gives and turning along what
    /// stands in the way, for as long as what is in the air takes to land. The most ground covered, less what lands
    /// near it at its time and what catches it, with the way the feet are going counted for
    fn salvo_way(&self, w: &World, fc: &Forecast) -> [f32; 2] {
        let p = w.pos();
        let v = [w.me.velocity[0], w.me.velocity[2]];
        let along = if v[0].hyp(v[1]) >= SALVO_MOVING {
            unit2(v)
        } else {
            self.guard_dir
        };
        let speed_at = |q: [f32; 3]| match self.paint.owner(q[0], q[2], w.f).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => crate::brain::WADE_TAPPED,
            Owner::Neither => WALK,
        };
        let free = |q: [f32; 3], d: [f32; 2], step: f32| {
            self.nav.as_ref().is_none_or(|n| n.dry_ahead(q, d, step))
        };
        let landings: Vec<&danger::Zone> =
            fc.zones.iter().filter(|z| z.name == "missile").collect();
        // A Flyfish's live launcher keeps the run within a bomb's range of it, round it and not away from it
        let ring = self.flyfish_ring(w);
        let mut best = (f32::MIN, along);
        for k in 0..SALVO_WAYS {
            let a = k as f32 * core::f32::consts::TAU / SALVO_WAYS as f32;
            let dir = [a.cos(), a.sin()];
            if !free(p, dir, 1.0) {
                continue;
            }
            let (mut q, mut way, mut gone, mut cost) = (p, dir, 0.0, 0.0);
            let mut first: Option<[f32; 2]> = None;
            let mut chasers: Vec<Chaser> = fc.chasers.clone();
            for t in (SALVO_STEP..=SALVO_FRAMES).step_by(SALVO_STEP as usize) {
                let step = speed_at(q) * SALVO_STEP as f32;
                if let Some(d) = SALVO_TURNS
                    .iter()
                    .map(|(s, c)| [way[0] * c - way[1] * s, way[0] * s + way[1] * c])
                    .find(|d| free(q, *d, step))
                {
                    let mut next = [q[0] + d[0] * step, q[1], q[2] + d[1] * step];
                    if let Some(ring) = ring {
                        next = into_ring(next, ring).0;
                    }
                    let moved = flat(next, q);
                    if moved > 1e-3 {
                        way = unit2([next[0] - q[0], next[2] - q[2]]);
                        first.get_or_insert(way);
                    }
                    q = next;
                    gone += moved;
                }
                let (from, to) = ((t - SALVO_STEP) as f32, t as f32);
                for z in &landings {
                    let at = z.frames.min(SALVO_FRAMES as f32);
                    if at > from && at <= to || (from == 0.0 && at <= 0.0) {
                        let off = flat(q, z.centre);
                        if off < danger::MISSILE_NEAR {
                            cost += SALVO_LANDING_NEAR;
                        } else if off < danger::MISSILE_SAFE {
                            cost += SALVO_LANDING;
                        }
                    }
                }
                chasers.retain_mut(|c| {
                    let to = toward(c.pos, q);
                    c.pos[0] += to[0] * c.speed * SALVO_STEP as f32;
                    c.pos[2] += to[1] * c.speed * SALVO_STEP as f32;
                    let caught = flat(c.pos, q) < c.reach;
                    if caught {
                        cost += SALVO_BITE;
                    }
                    !caught
                });
            }
            let mut score = gone - cost + SALVO_KEEP * (dir[0] * along[0] + dir[1] * along[1]);
            score += match self.paint.owner(q[0], q[2], w.f).0 {
                Owner::Ours => SALVO_OURS,
                Owner::Enemy => -SALVO_ENEMY,
                Owner::Neither => 0.0,
            };
            if self.nav.as_ref().is_some_and(|nav| {
                [0.0, SEA_KEEP]
                    .iter()
                    .any(|r| nav.is_shore(q[0] + way[0] * r, q[2] + way[1] * r))
            }) {
                score -= SALVO_SEA;
            }
            // Out of the ring at the end of it, all the same: what is outside it is lost to the next throw
            if let Some(ring) = ring {
                score -= SALVO_OUT_OF_RANGE * into_ring(q, ring).1;
            }
            if score > best.0 {
                best = (score, first.unwrap_or(dir));
            }
        }
        best.1
    }

    /// Hit again and again: whatever it is, get out of it
    fn escape(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        // Under a salvo it is the way on, not this one, that gets out of it
        if w.f >= self.escape_until || fc.salvo {
            return;
        }
        let mut i = Proposal::new(Layer::Survive, 1.0, "escape", "hit again and again");
        // Away from what lands, and from what is near; with neither on the way it was going. Never
        // nowhere
        let p = w.pos();
        let mut way = self.away_from_all(w);
        for z in fc.zones.iter().filter(|z| z.hard && z.holds(p, 2.0)) {
            let t = toward(z.centre, p);
            way = [way[0] + t[0], way[1] + t[1]];
        }
        let way = unit2(way);
        i.feet = Feet::Dir(if way == [0.0, 0.0] {
            w.view.map_or([1.0, 0.0], |v| v.forward_flat())
        } else {
            way
        });
        i.swim = w.me.under_feet == 0;
        out.push(i);
    }

    /// The ground direction away from everything near
    fn away_from_all(&self, w: &World) -> [f32; 2] {
        let p = w.pos();
        let mut v = [0.0, 0.0];
        for s in w.foes.iter().filter(|s| s.alive() && flat(s.pos, p) < 15.0) {
            let d = flat(s.pos, p).max(0.5);
            let t = toward(s.pos, p);
            v[0] += t[0] / (d * d);
            v[1] += t[1] / (d * d);
        }
        unit2(v)
    }

    /// R is down: the bomb owns the aim until it leaves, along the aim of that moment. Only what is
    /// about to hit moves the feet (their layer says so)
    pub(crate) fn bomb_in_hand(&self, w: &World, out: &mut Vec<Proposal>) {
        let Some(b) = self.bomb.or(self
            .bomb_going
            .filter(|(_, until)| w.f < *until)
            .map(|g| g.0))
        else {
            return;
        };
        let on = aim_on(w, b.aim, Some(b.pitch), BOMB_AIMED);
        let mut i = Proposal::new(
            Layer::Hands,
            1.0,
            "bomb",
            format!("release in {}", b.release_f.saturating_sub(w.f)),
        );
        // The camera stays with it past the release: it goes along the aim of a few frames on. On
        // the move the feet go on along their way all the while, so that what lands where they were
        // misses
        i.feet = b.way.map_or(Feet::Stay, Feet::Dir);
        i.look = Some(b.aim);
        i.pitch = Some(b.pitch);
        if self.bomb.is_some() {
            // Its time run out with the aim further off what it is for than does anything there:
            // let go by a cancel, the ink kept for the next rise
            let off = w.view.map_or(f32::INFINITY, |v| {
                let s = gun::solve(w.pos(), v.forward_flat(), b.aim);
                flat(w.pos(), b.aim) * s.bearing.abs().min(90.0).to_radians().sin()
            });
            if w.f >= b.release_f && on {
                i.commit = Commit::ReleaseBomb(w.f + BOMB_AIM_AFTER);
            } else if w.f >= b.latest_f && b.within.is_some_and(|r| off > r) {
                i.commit = Commit::DropBomb;
                i.why = format!("let go uncast, {off:.1} off its aim");
            } else if w.f >= b.latest_f {
                i.commit = Commit::ReleaseBomb(w.f + BOMB_AIM_AFTER);
            } else {
                i.hands = Hands::HoldR;
            }
        }
        out.push(i);
    }

    /// Whether these are the last frames before the first GO, which fill the tank: no shot in them,
    /// and a squid at rest on our ink. On a walk round home the feet were on our ink in half of the
    /// last two seconds and went in with 0.55
    pub(crate) fn last_fill(&self, w: &World) -> bool {
        w.wave == 0
            && self
                .first_f
                .is_some_and(|f0| (OPENING_FILL..OPENING_GO + 30).contains(&w.f.saturating_sub(f0)))
    }

    /// The free seconds before GO: paint the ground around home and the walls on the way, the tank full
    /// again by GO
    fn opening(&self, w: &World, out: &mut Vec<Proposal>) {
        let p = w.pos();
        let spent = self.first_f.map_or(0, |f0| w.f - f0);
        let mut i = Proposal::new(Layer::Idle, 1.0, "opening", format!("{spent} frames in"));
        i.commit = Commit::OpeningOn;
        let last = self.last_fill(w);
        if last || spent > OPENING_PAINT || w.me.ink < INK_LOW {
            i.why = format!("refill, {spent} frames in");
            if last && w.me.under_feet == 0 {
                i.feet = Feet::Stay;
                i.swim = true;
            } else if w.me.under_feet == 0 {
                // A round of our ink: it refills moving as well as still
                i.feet = self.round_home(p);
                i.swim = true;
            } else {
                i.feet = Feet::Find(Search::Ours);
            }
            out.push(i);
            return;
        }
        let Some(view) = w.view else {
            out.push(i);
            return;
        };
        i.feet = if finite(self.home) && flat(p, self.home) > PATROL_RADIUS + 2.0 {
            Feet::To(self.home, PATROL_RADIUS)
        } else {
            self.round_home(p)
        };
        // Ahead of the walk, sweeping side to side, and at head height where a wall stands in reach
        let dir = match &i.feet {
            Feet::To(q, _) => toward(p, *q),
            _ => view.forward_flat(),
        };
        let swing = ((self.sweep as f32) * 0.1).sin() * 0.6;
        let (sn, cs) = swing.sin_cos();
        let aim = [dir[0] * cs - dir[1] * sn, dir[0] * sn + dir[1] * cs];
        // Far and level, as the player's: a shot at full reach paints all its way and its end, new
        // ground at 100 points a frame where one at 6 off makes 47
        let reach = OPENING_REACH + 1.5 * ((self.sweep as f32) * 0.05).cos();
        let mut point = [
            p[0] + aim[0] * reach,
            p[1] + gun::MUZZLE_UP,
            p[2] + aim[1] * reach,
        ];
        if self.sweep / 60 % 3 == 2 && self.wall_ahead(p, aim) {
            point[1] = p[1] + 2.5;
        }
        // First the walls up to the basket's platform, each to its top by the map's word, and up them: a strip with a bare top is no
        // way, and up there is where walkers come from one side only (its top edge painted too, so that the climb from the ground below
        // onto the platform by the basket gets made at all)
        if spent < OPENING_PAINT / 2
            && let Some(up) = self.platform_wall_bare(w)
        {
            i.why = format!("the wall up to the basket's platform, {spent} frames in");
            i.feet = Feet::Wall(up);
            i.shot = None;
            out.push(i);
            return;
        }
        // One patch grown from home, not strips here and there: the aim on the bare cell at the edge of our ink nearest the feet, the feet
        // keeping it in reach (scattered paint is no painted ground: one whole piece, what is still bare found and filled)
        if finite(self.home)
            && let Some(edge) = self.patch_edge(w, self.home, OPENING_PATCH)
        {
            point = edge;
            i.feet = if flat(edge, p) > OPENING_REACH - 2.0 {
                Feet::To(edge, OPENING_REACH - 3.0)
            } else {
                Feet::Stay
            };
        }
        i.shot = Some(Shot::paint(GunClass::Paint, point));
        out.push(i);
    }

    /// Of the walls up to the basket's platform, found in the grid, the one most worth painting for the walk to it (`ground_worth` at its foot) whose top the map does not say is ours: from
    /// ground lower by more than a step to ground on the basket's level, within so far of it. None without a map's word on them
    pub(crate) fn platform_wall_bare(&self, w: &World) -> Option<walls::Up> {
        let nav = self.nav.as_ref()?;
        let b = w.basket?;
        let p = w.pos();
        let r = PLATFORM_WALLS_WITHIN as i32;
        let mut found: Vec<walls::Up> = Vec::new();
        for dz in -r..=r {
            for dx in -r..=r {
                let (x, z) = (b[0] + dx as f32, b[2] + dz as f32);
                let Some(top) = nav.grid.ground(x, b[1] + 1.0, z) else {
                    continue;
                };
                if (top - b[1]).abs() > PLATFORM_LEVEL {
                    continue;
                }
                for (ex, ez) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                    let (bx, bz) = (x + ex, z + ez);
                    let Some(low) = nav.grid.ground(bx, top - PLATFORM_STEP, bz) else {
                        continue;
                    };
                    if top - low < PLATFORM_STEP
                        || low < nav.water
                        || !nav.grid.takes_ink(bx, low, bz, nav.water)
                    {
                        continue;
                    }
                    let up = walls::Up::step([bx, low, bz], [x, top, z]);
                    if found.iter().any(|u| u.same(&up, PLATFORM_WALL_APART)) {
                        continue;
                    }
                    found.push(up);
                }
            }
        }
        found
            .into_iter()
            .filter(|up| {
                let normal = toward(up.top, up.base);
                self.paint
                    .wall_held(up.face, normal, up.base[1], up.top[1])
                    .is_some_and(|held| held < up.top[1] - PLATFORM_TOP_LEFT)
            })
            .max_by(|a, c| {
                let worth = |up: &walls::Up| {
                    crate::schedule::ground_worth(nav, up.base, b, Owner::Neither)
                        / (flat(up.base, p) / WALK + OPENING_AIM)
                };
                worth(a).total_cmp(&worth(c))
            })
    }

    /// Where one patch of our ink grows next: of the cells at its edge, grown out from a place across ground on a level with it, the bare one
    /// nearest the feet; the place itself while it is not ours. Within so far of the place, where the ground takes ink
    pub(crate) fn patch_edge(&self, w: &World, from: [f32; 3], radius: f32) -> Option<[f32; 3]> {
        let nav = self.nav.as_ref()?;
        let p = w.pos();
        let r = radius.ceil() as i32;
        let side = (2 * r + 1) as usize;
        let mut seen = vec![false; side * side];
        let index = |dx: i32, dz: i32| ((dz + r) as usize) * side + (dx + r) as usize;
        let ground = |dx: i32, dz: i32, near: f32| {
            let (x, z) = (from[0] + dx as f32, from[2] + dz as f32);
            nav.grid
                .ground(x, near + 1.0, z)
                .filter(|y| {
                    (y - near).abs() <= PATCH_STEP
                        && nav.grid.takes_ink(x, *y, z, nav.water)
                        && !nav.is_shore(x, z)
                })
                .map(|y| [x, y, z])
        };
        let start = ground(0, 0, from[1])?;
        if self.paint.owner(start[0], start[2], w.f).0 != Owner::Ours {
            return Some(start);
        }
        let mut queue = std::collections::VecDeque::from([(0i32, 0i32, start, 0u32)]);
        seen[index(0, 0)] = true;
        // The bare cells at its edge, each with how many steps of the patch it is from home
        let mut edge: Vec<([f32; 3], u32)> = Vec::new();
        while let Some((dx, dz, q, depth)) = queue.pop_front() {
            for (ex, ez) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, nz) = (dx + ex, dz + ez);
                if nx.abs() > r
                    || nz.abs() > r
                    || (nx * nx + nz * nz) as f32 > radius * radius
                    || seen[index(nx, nz)]
                {
                    continue;
                }
                seen[index(nx, nz)] = true;
                let Some(c) = ground(nx, nz, q[1]) else {
                    continue;
                };
                if self.paint.owner(c[0], c[2], w.f).0 == Owner::Ours {
                    queue.push_back((nx, nz, c, depth + 1));
                    continue;
                }
                edge.push((c, depth));
            }
        }
        // Grown from home outward, a ring at a time and whole, the way a ring is painted: of the
        // bare cells nearest home by the patch, the one where a shot covers the most of them, less
        // the walk there; the next ring only once this one is painted
        let inner = edge.iter().map(|(_, d)| *d).min()?;
        let best = edge
            .iter()
            .filter(|(_, d)| *d <= inner + PATCH_RING)
            .map(|(c, _)| {
                let covers = edge
                    .iter()
                    .filter(|(o, _)| flat(*o, *c) <= crate::tactics::RING_SHOT_BLOB)
                    .count() as f32;
                (covers - flat(*c, p) / PATCH_WALK_A_CELL, *c)
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        best.map(|(_, c)| c)
    }

    /// Whether a wall stands within a shot's reach along a direction
    fn wall_ahead(&self, p: [f32; 3], d: [f32; 2]) -> bool {
        let Some(nav) = &self.nav else { return false };
        (2..18).any(|k| {
            let r = k as f32 * 0.5;
            nav.grid
                .cell_of(p[0] + d[0] * r, p[2] + d[1] * r)
                .is_some_and(|(ix, iz)| nav.grid.wall(ix, iz, p[1] + 0.8, p[1] + 2.0))
        })
    }

    /// The plan has time for the ground: toward where it most wants paint, walking and firing as
    /// the player does, level and at full reach, swept from side to side, for a shot paints all its
    /// way and its end, and it is the shots a frame that count. The tank goes as low as there is
    /// time to fill it again before it is wanted, then as a squid
    pub(crate) fn paint_ground(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let Some(task) = self.schedule.paint else {
            return;
        };
        let p = w.pos();
        // No paint while what is to land holds the feet: that is where it lands, and a strip there
        // keeps them in it
        if fc.zones.iter().any(|z| {
            matches!(z.name, "missile" | "bomb" | "flipper") && z.frames > 0.0 && z.holds(p, 0.0)
        }) {
            return;
        }
        let off = flat(p, task.at);
        let mut i = Proposal::new(
            Layer::Work,
            crate::schedule::PLAN_VALUE,
            "paint_ground",
            format!("{:.0} worth at {off:.0}", task.worth),
        );
        // A strip under way goes on past where it was begun: turning back to the place at its edge is a change of way for nothing
        let strip_on = self.strip.is_some_and(|(_, f)| w.f <= f + STRIP_GAP);
        let reach = if strip_on {
            crate::schedule::PAINT_ARRIVE + STRIP_GOES
        } else {
            crate::schedule::PAINT_ARRIVE
        };
        let there = off <= reach && (task.at[1] - p[1]).abs() <= PAINT_LEVEL;
        // A strip, not spots: walking on with the trigger held, level and far, which paints all the
        // way of each shot, then a swim of what was painted, long enough to reach speed, and on
        // (paint in loose bits is nothing to swim on; the player's ZR runs of a median of 83 to 124
        // frames and ZL of 28 to 54 before GO, 0.127 a frame; the bot's sweep from a stand 0.03, ZR
        // 49%)
        let way = if there {
            self.bare_way(w, fc)
        } else {
            toward(p, task.at)
        };
        let strip_way = there.then_some(way);
        i.commit = Commit::Painting(strip_way, false);
        i.feet = if there {
            Feet::Dir(way)
        } else {
            Feet::To(task.at, crate::schedule::PAINT_ARRIVE - 0.5)
        };
        let phase = self.sweep % (PAINT_FIRE_FRAMES + PAINT_SWIM_FRAMES);
        let painted_ahead = (1..=PAINT_SWIM_NEEDS).all(|r| {
            self.paint
                .ours(p[0] + way[0] * r as f32, p[2] + way[1] * r as f32, w.f)
        });
        let coming = fc.next_bite().is_some_and(|c| c.t_bite < PAINT_CLEAR);
        // A burst goes on for its frames: a shot's guess at what it painted is ahead of what it
        // did, and one frame of ZR between swims paints little and stops the swim
        let bursting = w.f < self.paint_burst_until;
        if self.paint_filling
            || coming
            || (!bursting && phase >= PAINT_FIRE_FRAMES && painted_ahead)
        {
            // The tank fills on the way, over what is ours
            if w.me.under_feet == 0 {
                i.swim = true;
            } else if self.paint_filling {
                i.feet = Feet::Find(Search::Ours);
            }
        } else {
            let swing = ((self.sweep as f32) * PAINT_SWEEP_RATE).sin() * PAINT_SWEEP;
            let (sin, cos) = swing.sin_cos();
            let aim = [way[0] * cos - way[1] * sin, way[0] * sin + way[1] * cos];
            let mut point = [
                p[0] + aim[0] * PAINT_FARTHEST,
                p[1] + gun::MUZZLE_UP,
                p[2] + aim[1] * PAINT_FARTHEST,
            ];
            // Now and then what stands in the way, at head height
            if self.sweep / 60 % 3 == 2 && self.wall_ahead(p, aim) {
                point[1] = p[1] + 2.5;
            }
            i.shot = Some(Shot::paint(GunClass::Paint, point));
            i.look = Some(point);
            i.commit = Commit::Painting(strip_way, true);
        }
        out.push(i);
    }

    /// Where a strip goes on from here: the way with the most ground ahead that is not ours yet and takes ink, of equals the way the
    /// camera looks, so that it goes on as it was
    fn bare_way(&self, w: &World, fc: &Forecast) -> [f32; 2] {
        let p = w.pos();
        let forward = w.view.map_or([1.0, 0.0], |v| v.forward_flat());
        let mut best = (f32::MIN, forward);
        for k in 0..PAINT_WAYS {
            let a = k as f32 * core::f32::consts::TAU / PAINT_WAYS as f32;
            let d = [a.cos(), a.sin()];
            if self.nav.as_ref().is_some_and(|n| !n.dry_ahead(p, d, 3.0)) {
                continue;
            }
            let bare = (2..=PAINT_WAY_LOOK)
                .filter(|r| {
                    let (x, z) = (p[0] + d[0] * *r as f32, p[2] + d[1] * *r as f32);
                    !self.paint.ours(x, z, w.f)
                        && self
                            .nav
                            .as_ref()
                            .is_none_or(|n| n.grid.takes_ink(x, p[1], z, n.water))
                })
                .count() as f32;
            // Not at what comes: the distance is what it has of time, and walking up to far lessers gives it away
            let at_them: f32 = fc
                .chasers
                .iter()
                .filter(|c| flat(c.pos, p) < PAINT_WAY_FROM)
                .map(|c| {
                    let to = toward(p, c.pos);
                    (d[0] * to[0] + d[1] * to[1]).max(0.0)
                })
                .sum();
            // A way begun goes on while there is ground ahead on it
            let kept = self
                .strip
                .filter(|(way, f)| {
                    bare > 0.0
                        && w.f <= f + STRIP_GAP
                        && d[0] * way[0] + d[1] * way[1] > crate::brain::GOING_SAME_WAY
                })
                .map_or(0.0, |_| STRIP_KEEPS);
            let score = bare + kept + PAINT_WAY_KEEPS * (d[0] * forward[0] + d[1] * forward[1])
                - PAINT_WAY_AT * at_them;
            if score > best.0 {
                best = (score, d);
            }
        }
        best.1
    }

    /// Held fire on a sweep, no stop at a level of the tank with a tap after it (taps are no way to
    /// paint wide ground; ZR runs of a median of 83 to 124 frames before GO, against 7): down to
    /// what the next boss needs less what can fill by then, and then as a squid until a good part
    /// of the tank is back
    pub(crate) fn paint_filling_now(&self, w: &World) -> bool {
        let Some(task) = self.schedule.paint else {
            return false;
        };
        let left = task.until.saturating_sub(w.f) as f32;
        let floor =
            (PAINT_KEEPS - left * crate::rollout::TANK_FILLS).clamp(PAINT_INK_LEAST, PAINT_KEEPS);
        if self.paint_filling {
            w.me.ink < (floor + PAINT_FILLS_BY).min(PAINT_FILLS_MOST)
        } else {
            w.me.ink <= floor
        }
    }

    /// A walk round home, on from where the feet are
    fn round_home(&self, p: [f32; 3]) -> Feet {
        if !finite(self.home) {
            return Feet::Stay;
        }
        let from = toward(self.home, p);
        let a = from[1].atan2(from[0]) + 0.5;
        let q = [
            self.home[0] + a.cos() * PATROL_RADIUS,
            p[1],
            self.home[2] + a.sin() * PATROL_RADIUS,
        ];
        let y = self
            .nav
            .as_ref()
            .and_then(|n| n.grid.ground(q[0], p[1] + 1.0, q[2]))
            .unwrap_or(p[1]);
        Feet::To([q[0], y, q[2]], 1.0)
    }

    /// A bite coming: the feet step where the forecast says the distance holds. With our ink underfoot
    /// and an egg, the walk home outruns it
    fn guard(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let Some(c) = fc.next_bite() else { return };
        if c.t_bite > GUARD_FRAMES {
            return;
        }
        if w.held > 0 && w.me.under_feet == 0 {
            return;
        }
        // A column's paint or the lane after it, done before this bites, comes first: on the wall
        // nothing bites
        let at_column = self.wall.as_ref().filter(|m| {
            self.column_plan
                .is_some_and(|c| flat(c.axis, m.up.top) < 1.0)
        });
        if at_column.is_some_and(|m| c.t_bite > m.frames_to_wall(w)) {
            return;
        }
        let firing = w.me.ink >= INK_FLOOR * 2.0;
        // One way of meeting it among the rest: the look ahead weighs them all, and with what can be shot this stays where it is
        let mut i = Proposal::new(
            Layer::Fight,
            GUARD_VALUE,
            "guard",
            format!("{} bites in {:.0}", c.kind, c.t_bite),
        );
        // On top of a column there is nowhere to step that is not off it, and it is a long way back
        // up: to its middle, and the gun deals with what came up
        let p = w.pos();
        if let Some(axis) = self.column_under(w) {
            i.feet = if flat(axis, p) > PILLAR_MIDDLE {
                Feet::Climb(toward(p, axis))
            } else {
                Feet::Stay
            };
            out.push(i);
            return;
        }
        // Away, as a squid on our ink at twice their speed, and a roll turns it. No shots: a few
        // shots and a short swim is what neither gets away nor kills
        let crowd = fc
            .chasers
            .iter()
            .filter(|c| flat(c.pos, p) < GUARD_CROWD_NEAR)
            .count();
        // One at a column's paint: its stand stays, the shots go, and the paint goes on from where it was
        if at_column.is_some_and(|m| m.stage == walls::Stage::Paint)
            && firing
            && crowd < GUARD_CROWD
            && w.me.hp > GUARD_HURT
        {
            i.feet = Feet::Stay;
            out.push(i);
            return;
        }
        // On the enemy's ink a step back gains nothing on what comes, and the shots land steadier from a stand:
        // the feet are the tap's, after the shots
        if firing && w.me.under_feet == 2 && w.me.hp > GUARD_HURT && crowd < GUARD_CROWD {
            i.feet = Feet::Stay;
            out.push(i);
            return;
        }
        let dir = self.retreat(w, fc, false);
        i.feet = Feet::Dir(dir);
        i.swim = w.me.under_feet == 0;
        i.commit = Commit::GuardDir(dir);
        out.push(i);
    }

    /// Too many coming, or hurt with something coming, and a wall near: up it, as a player gets
    /// away. A Cohock or a boss has the long way round to take, and shots go down from up there; a
    /// Chum follows, leaping 6 units and more up what stands over it, so this buys time from them
    /// and no more. Only a wall the feet can be on before anything is at its foot: its paint
    /// counted, if its ink is not on
    fn up_away(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let p = w.pos();
        let coming = fc
            .chasers
            .iter()
            .filter(|c| flat(c.pos, p) < UP_AWAY_NEAR)
            .count();
        let hurt = w.me.hp < HP_LOW && coming >= 1;
        if !(hurt || coming >= UP_AWAY_CROWD) {
            return;
        }
        let Some(nav) = self.nav.as_ref() else { return };
        let mut best: Option<(f32, walls::Up)> = None;
        for (base, top) in nav.walls_near(p, UP_AWAY_REACH, UP_AWAY_HEIGHT) {
            if !nav.walk_clear(p, base) || self.wall_left(top, w.f) {
                continue;
            }
            let up = walls::Up::step(base, top);
            let height = top[1] - base[1];
            let walk = flat(p, up.face) / WALK;
            let paint = if self.going_up(top, w.f).is_some() {
                0.0
            } else {
                walls::paint_frames_about(height)
            };
            let there = walk + paint + UP_AWAY_MARGIN;
            let first_foe = fc
                .chasers
                .iter()
                .map(|c| (flat(c.pos, up.face) - c.reach).max(0.0) / c.speed)
                .fold(f32::MAX, f32::min);
            if first_foe < there {
                continue;
            }
            let mut cost = there + height / walls::SWIM_UP;
            // On with the one it is at
            if self.wall.is_some_and(|m| m.up.same(&up, UP_AWAY_SAME)) {
                cost -= UP_AWAY_KEEP;
            }
            if best.is_none_or(|(c, _)| cost < c) {
                best = Some((cost, up));
            }
        }
        let Some((_, up)) = best else { return };
        let mut i = Proposal::new(
            Layer::Guard,
            UP_AWAY_VALUE,
            "up_away",
            format!("{coming} coming, up {:.1}", up.top[1] - up.base[1]),
        );
        i.feet = Feet::Wall(up);
        out.push(i);
    }

    /// The best way out of what comes: each direction walked ahead in the mind, the chasers after it,
    /// and the one that keeps the most room at the worst moment
    fn retreat(&self, w: &World, fc: &Forecast, firing: bool) -> [f32; 2] {
        const FRAMES: i32 = 45;
        const STEP: i32 = 5;
        let p = w.pos();
        // Each step at what its ground gives: a way that stays on our ink outruns what a way off it
        // does not, and one onto the enemy's stops the feet
        let speed_at = |q: [f32; 3]| match self.paint.owner(q[0], q[2], w.f).0 {
            Owner::Enemy => crate::brain::WADE,
            _ if firing => WALK_FIRING,
            Owner::Ours => SWIM,
            Owner::Neither => WALK,
        };
        let mut best = (f32::MIN, self.away_from_all(w));
        let goal = self.plan_place(w).map(|g| toward(p, g));
        let ring = self.flyfish_ring(w);
        for k in 0..16 {
            let a = k as f32 * core::f32::consts::FRAC_PI_8;
            let dir = [a.cos(), a.sin()];
            let mut q = p;
            let mut worst = f32::MAX;
            let mut chasers: Vec<Chaser> = fc.chasers.clone();
            for t in (STEP..=FRAMES).step_by(STEP as usize) {
                let step = speed_at(q) * STEP as f32;
                let free = self.nav.as_ref().is_none_or(|n| n.dry_ahead(q, dir, step));
                if free {
                    q = [q[0] + dir[0] * step, q[1], q[2] + dir[1] * step];
                }
                for c in &mut chasers {
                    let to = toward(c.pos, q);
                    c.pos[0] += to[0] * c.speed * STEP as f32;
                    c.pos[2] += to[1] * c.speed * STEP as f32;
                    worst = worst.min(flat(c.pos, q) - c.reach);
                }
                if !fc.clear(q, 0.5) {
                    worst -= 3.0;
                }
                // Not toward the sea: a bite's knock carries about 3 units from there, and the sea
                // is the end of a job at any HP
                if let Some(nav) = &self.nav
                    && t == FRAMES
                    && [0.0, SEA_KEEP]
                        .iter()
                        .any(|r| nav.is_shore(q[0] + dir[0] * r, q[2] + dir[1] * r))
                {
                    worst -= 4.0;
                }
            }
            let mut score = worst;
            // Where it ends: our ink heals and refills, the enemy's holds the feet there
            score += match self.paint.owner(q[0], q[2], w.f).0 {
                Owner::Ours => RETREAT_OURS,
                Owner::Enemy => -RETREAT_ENEMY,
                Owner::Neither => 0.0,
            };
            // Keep going the way it went: a dither loses more than a slightly worse way
            score += 0.3 * (dir[0] * self.guard_dir[0] + dir[1] * self.guard_dir[1]);
            // Within a firing Flyfish's bomb reach, or back into it
            if let Some(ring) = ring {
                score -= RETREAT_OUT_OF_RANGE * into_ring(q, ring).1;
            }
            // Of equals, toward what the plan goes for: a retreat buys time for that, and it has somewhere to go
            score += goal.map_or(0.0, |g| RETREAT_GOAL * (dir[0] * g[0] + dir[1] * g[1]));
            if score > best.0 {
                best = (score, dir);
            }
        }
        best.1
    }

    /// The ink: to the nearest of ours, as a squid; with none near, paint the ground ahead. Not
    /// with an egg on the back: the swim home fills the tank as fast as a squid standing in our ink
    /// does, so the carry is the refill
    fn ink(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let ink = w.me.ink;
        if w.held > 0 && w.basket.is_some() {
            return;
        }
        // On a column with eggs to throw the ink comes back up there, which `carry` sees to
        if self.column_under(w).is_some()
            && (w.held > 0
                || w.eggs
                    .iter()
                    .any(|e| finite(e.position) && self.up_high(e.position)))
        {
            return;
        }
        let maws_near = w
            .nearest(|m| {
                (m.raw.kind == KIND_MAWS && m.dist < 25.0 && m.hp > MAWS_SHOT_HP)
                    || (m.raw.kind == KIND_FLYFISH && m.dist < FLYFISH_SEEK)
            })
            .is_some();
        let low = ink < INK_LOW || (self.refilling && ink < REFILL_TO);
        let (layer, value) = if low {
            (Layer::Guard, 0.3)
        } else if ink < BOMB_INK && maws_near && w.held <= 0 {
            // With a Maws about, a bomb's ink is what to have
            (Layer::Work, 0.95)
        } else if ink < INK_ENOUGH {
            (Layer::Prepare, 0.5)
        } else {
            return;
        };
        let mut i = Proposal::new(layer, value, "refill", format!("ink {ink:.2}"));
        // A refill lets a ring go: the squid fills, and fires nothing
        i.ring_off = true;
        if low {
            i.commit = Commit::Refilling;
        }
        let p = w.pos();
        if w.me.under_feet == 0 {
            i.swim = true;
            // As fast on the move: away from what bites, else on to where the plan's next task
            // wants the feet, along our ink, so that they get there with the tank full
            let away = fc.next_bite().filter(|c| c.t_bite < 90.0);
            i.feet = match away {
                // Not against a wall for it: it pushes and goes nowhere
                Some(c) => {
                    let d = toward(c.pos, p);
                    if self.paint.ours(p[0] + d[0] * 1.5, p[2] + d[1] * 1.5, w.f)
                        && self.nav.as_ref().is_none_or(|n| {
                            n.walk_clear(p, [p[0] + d[0] * 1.5, p[1], p[2] + d[1] * 1.5])
                        })
                    {
                        Feet::Dir(d)
                    } else {
                        Feet::Stay
                    }
                }
                None => self.refill_way(w),
            };
            out.push(i);
            return;
        }
        i.feet = Feet::Find(Search::Ours);
        if ink >= INK_FLOOR * 2.0 && !self.ours_within(p, w.f, 6.0) {
            // None near: paint a way to it
            let dir = w.view.map_or([1.0, 0.0], |v| v.forward_flat());
            i.shot = Some(Shot::paint(
                GunClass::Task,
                [p[0] + dir[0] * 2.5, p[1] - 0.2, p[2] + dir[1] * 2.5],
            ));
            i.feet = Feet::Dir(dir);
            i.why = format!("ink {ink:.2}, painting to swim");
        }
        out.push(i);
    }

    /// Where a refill on our ink swims to: toward where the plan's first task wants the feet, else
    /// the next place ([`Self::next_place`]), as far as our ink goes that way by the paint map's
    /// word, within 60 degrees of the straight way and
    /// [`REFILL_FAR`] of the feet; standing where no way along our ink gets a unit nearer
    fn refill_way(&self, w: &World) -> Feet {
        let p = w.pos();
        // What comes up under the feet wherever they are, a Maws, is brought home, never gone to
        let Some(target) = self
            .plan_first(w)
            .map(|t| {
                if t.comes_to_feet() {
                    self.home
                } else {
                    t.place
                }
            })
            .filter(|q| finite(*q))
            .or_else(|| self.next_place(w))
        else {
            return Feet::Stay;
        };
        let off = flat(p, target);
        if off < REFILL_THERE {
            return Feet::Stay;
        }
        let to = toward(p, target);
        let mut best: Option<([f32; 3], f32)> = None;
        for k in 0..REFILL_WAYS {
            let a = k as f32 * core::f32::consts::TAU / REFILL_WAYS as f32;
            let d = [a.cos(), a.sin()];
            if d[0] * to[0] + d[1] * to[1] < 0.5 {
                continue;
            }
            let mut end = p;
            let mut s = REFILL_STEP;
            while s <= off.min(REFILL_FAR) + 1e-3 {
                let q = self.on_ground([p[0] + d[0] * s, p[1], p[2] + d[1] * s], end[1]);
                if !self.paint.ours(q[0], q[2], w.f)
                    || self.nav.as_ref().is_some_and(|n| !n.walk_clear(end, q))
                {
                    break;
                }
                end = q;
                s += REFILL_STEP;
            }
            let left = flat(end, target);
            if flat(end, p) >= 2.0 * REFILL_STEP && best.is_none_or(|b| left < b.1) {
                best = Some((end, left));
            }
        }
        match best {
            Some((end, left)) if left < off - 1.0 => Feet::To(end, REFILL_THERE / 2.0),
            _ => Feet::Stay,
        }
    }

    /// Whether our ink is known within a distance
    fn ours_within(&self, p: [f32; 3], f: u64, r: f32) -> bool {
        (0..8).any(|k| {
            let a = k as f32 * core::f32::consts::FRAC_PI_4;
            let (s, c) = a.sin_cos();
            (1..=r as i32).any(|d| self.paint.ours(p[0] + c * d as f32, p[2] + s * d as f32, f))
        })
    }

    /// Where it will want to be next: the basket with an egg, the nearest egg, else home
    fn next_place(&self, w: &World) -> Option<[f32; 3]> {
        let p = w.pos();
        if w.held > 0 {
            return w.basket;
        }
        let egg = w
            .eggs
            .iter()
            .filter(|e| finite(e.position))
            .min_by(|a, b| dist(a.position, p).total_cmp(&dist(b.position, p)))
            .map(|e| e.position);
        egg.or(finite(self.home).then_some(self.home))
    }

    /// The column under the feet, its axis, if they stand on one
    pub fn column_under(&self, w: &World) -> Option<[f32; 3]> {
        let p = w.pos();
        if walls::on_wall(w) {
            return None;
        }
        self.pillars
            .iter()
            .find(|a| flat(**a, p) < PILLAR_ON_TOP && p[1] >= a[1] + PILLAR_TOP - 0.6)
            .copied()
    }

    /// With the feet on a Fish Stick's top, the frames before what stands under them comes up by its clock ([`crate::rollout::RISE_WAIT`],
    /// from when each came to stand there, [`Brain::under_since`]), none where nothing stands there; 0 with one coming up already (its leap
    /// under the feet): what ends a part held up there ([`crate::sequences::End::rise`]) in the drive as the mind's run of it ends it
    pub(crate) fn rise_in(&self, w: &World) -> Option<f32> {
        self.column_under(w)?;
        let p = w.pos();
        let leaping = w.foes.iter().any(|s| {
            s.alive()
                && crate::world::is_lesser(s.raw.kind)
                && s.raw.behaviour_state == danger::LESSER_LEAP
                && s.pos[1] < p[1] - crate::rollout::BITE_HIGH
                && flat(s.pos, p) <= crate::rollout::RISE_NEAR
        });
        if leaping {
            return Some(0.0);
        }
        self.under_since
            .iter()
            .map(|(_, since)| {
                (crate::rollout::RISE_WAIT - w.f.saturating_sub(*since) as f32).max(0.0)
            })
            .min_by(|a, b| a.total_cmp(b))
    }

    /// An egg on the back goes home: it swims what it can, and banks it with A on foot beside the basket.
    /// On top of a column it stays: each egg thrown from there, the ink got back there, the next taken: the
    /// way down and up again is what wastes the time (the player)
    pub(crate) fn carry(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        if w.held <= 0 {
            return;
        }
        let Some(b) = w.basket else { return };
        let d = flat(b, w.pos());
        // In the last seconds it goes before getting away from what comes: there is nothing left to be alive for but this
        // (banking while fleeing). The swim is both
        let (layer, value) = if w.timer < EGGS_ONLY {
            (Layer::Guard, 1.1)
        } else {
            (Layer::Deliver, 1.0)
        };
        let mut i = Proposal::new(
            layer,
            value,
            "carry",
            format!("{} held, {d:.1} from the basket", w.held),
        );
        if let Some(axis) = self.column_under(w) {
            let p = w.pos();
            let top = [b[0], b[1] + EGG_THROW_OVER, b[2]];
            // From its rim on the basket's side: from further back an egg thrown as steeply as this
            // distance takes lands on the top
            let to = toward(axis, b);
            let rim = [
                axis[0] + to[0] * TOP_THROW_RIM,
                p[1],
                axis[2] + to[1] * TOP_THROW_RIM,
            ];
            let solve = |q: [f32; 3]| {
                gun::egg_solve(flat(q, b), b[1] - q[1], &self.egg_clear(q, b)).map(|s| s.0)
            };
            // A step past the rim may leave no throw from there: back to it, and not on to the
            // basket over the edge
            let here = solve(p);
            if let Some(pitch) = here.or_else(|| solve(rim))
                && (w.me.ink >= EGG_THROW_INK || w.timer > TOP_REFILL_LATE)
            {
                let at_rim = flat(rim, p) <= TOP_THROW_NEAR;
                i.feet = if at_rim {
                    Feet::Stay
                } else {
                    Feet::Climb(toward(p, rim))
                };
                if w.me.ink >= EGG_THROW_INK {
                    i.look = Some(top);
                    i.pitch = Some(pitch);
                    i.aiming = Some(EGG_THROW_SETTLE);
                    // With the feet on it: a throw from the air, just off the rim, is no throw that
                    // was measured
                    if at_rim
                        && here.is_some()
                        && w.me.under_feet != walls::AIR
                        && self.aim_still >= EGG_AIM_STILL
                        && aim_on(w, top, Some(pitch), TOP_THROW_AIM)
                    {
                        i.hands = Hands::A;
                    }
                } else if w.me.under_feet == 0 {
                    // The camera ready for the throw, and the tank filling, once there: a squid
                    // going to the rim slides past it
                    i.look = Some(top);
                    i.pitch = Some(pitch);
                    i.swim = at_rim;
                } else {
                    // Its top is not ours: a shot at the feet to refill on
                    let forward = w.view.map_or([1.0, 0.0], |v| v.forward_flat());
                    i.shot = Some(Shot::paint(
                        GunClass::Task,
                        [p[0] + forward[0], p[1], p[2] + forward[1]],
                    ));
                }
                out.push(i);
                return;
            }
        }
        if d > DEPOSIT_GOAL {
            // To where A banks on the level the feet are on, where that is one it banks from: no
            // step up to the basket's own floor
            let goal = if crate::brain::bank_level(w.pos()[1], b) {
                [b[0], w.pos()[1], b[2]]
            } else {
                b
            };
            i.feet = Feet::To(goal, DEPOSIT_GOAL);
        } else {
            i.feet = Feet::Stay;
        }
        // As a squid all the way in, the tank filling: its A banks as well as a person's
        i.swim = w.me.under_feet == 0;
        // The camera on the eggs as the feet go back to the basket: a throw's aim takes it to the basket below
        i.look = Some(self.shuttle_look(w).unwrap_or([b[0], b[1] + 1.0, b[2]]));
        // By the basket, A banks it. Further off it throws it, with a blast that kills Chums and Smallfry
        // right beside the player (the player's word, unmeasured): for what is about to bite, ink allowing
        let throat = w.me.under_feet != walls::AIR
            && fc.next_bite().is_some_and(|c| {
                c.t_bite < EGG_BLAST_FRAMES
                    && c.kind != KIND_COHOCK
                    && (c.pos[1] - w.pos()[1]).abs() <= EGG_BLAST_HIGH
            });
        // Far off, with the ink, a throw banks it from here and leaves the feet free for what comes next
        // (the player: from 10 to 25 off, 13 of their 28; from nearer they swim up to the basket and bank it,
        // which costs no ink, where a throw takes 0.69). The aim goes there, and the feet wait for it
        let p = w.pos();
        let top = [b[0], b[1] + EGG_THROW_OVER, b[2]];
        let mut thrown = false;
        // The throw that goes: on the move, the swim and ZL kept, where it gets in so; the swim's
        // jump with A and B, which flies further, where only it gets there; standing, the feet
        // stopped, only where neither does
        let going = [w.me.velocity[0], w.me.velocity[2]];
        let speed = going[0].hyp(going[1]);
        let dir = toward(p, b);
        let along = going[0] * dir[0] + going[1] * dir[1];
        let across = (going[0] * dir[1] - going[1] * dir[0]).abs();
        let in_air = w.me.under_feet == walls::AIR;
        let clear = self.egg_clear(p, b);
        let up = b[1] - p[1];
        let aside = |s: (f32, u32)| across * (s.1 as f32 + gun::EGG_LEAVES) <= EGG_THROW_ASIDE;
        let throws = || {
            let on_the_move = (speed > EGG_THROW_SPEED && !in_air)
                .then(|| gun::egg_solve_going(d, up, &clear, gun::Going::on(along)))
                .flatten()
                .filter(|s| aside(*s));
            let standing = gun::egg_solve(d, up, &clear);
            let jumped = (on_the_move.is_none()
                && standing.is_none()
                && w.me.under_feet == 0
                && along >= JUMP_THROW_SPEED)
                .then(|| gun::egg_solve_going(d, up, &clear, gun::Going::jump(along)))
                .flatten()
                .filter(|s| aside(*s));
            on_the_move
                .map(|s| (s.0, EGG_THROW_SWIM))
                .or(jumped.map(|s| (s.0, EGG_THROW_JUMP)))
                .or(standing.map(|s| (s.0, EGG_THROW_STAND)))
        };
        if d >= EGG_THROW_FAR
            && w.me.ink >= EGG_THROW_INK
            && !throat
            && let Some((pitch, kind)) = throws()
        {
            i.look = Some(top);
            i.pitch = Some(pitch);
            i.aiming = Some(EGG_THROW_SETTLE);
            i.why = format!("{}, throw {kind} at {pitch:.2} along {along:.2}", i.why);
            // Standing, the feet go on while the aim turns and stop for the last of it: that throw is as it was measured
            if kind == EGG_THROW_STAND && aim_on(w, top, Some(pitch), EGG_AIM_STOPS) {
                i.feet = Feet::Stay;
                i.swim = false;
            }
            thrown = !in_air
                && self.aim_still >= EGG_AIM_STILL
                && (kind != EGG_THROW_STAND || speed <= EGG_THROW_SPEED)
                && aim_on(w, top, Some(pitch), TOP_THROW_AIM);
            if thrown && kind == EGG_THROW_JUMP {
                i.hands = Hands::AB;
            }
        } else if d >= EGG_THROW_FAR
            && w.me.ink >= EGG_THROW_INK
            && !throat
            && let Some(q) = self.throw_place(w, b)
        {
            i.feet = Feet::To(q, THROW_PLACE_NEAR);
        }
        // Near it on the ground only: over it on a column A throws, wherever the aim is
        let by_it = d < crate::brain::bank_reach(p[1], b) && crate::brain::bank_level(p[1], b);
        if i.hands == Hands::None && (by_it || thrown || (throat && w.me.ink >= EGG_THROW_INK)) {
            i.hands = Hands::A;
        }
        out.push(i);
    }

    /// Where the camera stays while the feet go between the basket and the eggs lying by it: out
    /// along the line from the basket to the egg nearest the feet, so that the stick goes forward
    /// to the egg and back to the basket and the camera hardly turns either way; with an egg held
    /// and none left, where it looks now
    pub(crate) fn shuttle_look(&self, w: &World) -> Option<[f32; 3]> {
        let b = w.basket?;
        let p = w.pos();
        let by_it = |q: [f32; 3]| flat(q, b) <= SHUTTLE_FAR && (q[1] - b[1]).abs() <= SHUTTLE_LEVEL;
        if !by_it(p) {
            return None;
        }
        let egg = w
            .eggs
            .iter()
            .filter(|e| finite(e.position) && crate::world::egg_to_get(e))
            .map(|e| self.egg_at(e))
            .filter(|e| by_it(*e) && !self.up_high(*e))
            .min_by(|a, c| flat(*a, p).total_cmp(&flat(*c, p)));
        let dir = match egg {
            Some(e) if flat(e, b) > 1.0 => toward(b, e),
            _ if w.held > 0 => w.view?.forward_flat(),
            _ => return None,
        };
        Some([
            p[0] + dir[0] * SHUTTLE_AHEAD,
            p[1] + gun::MUZZLE_UP,
            p[2] + dir[1] * SHUTTLE_AHEAD,
        ])
    }

    /// Whether a thrown egg's way toward a basket is free of the stage at a point of it, in the
    /// terms of [`gun::egg_solve`]: a throw against a wall or a ledge between is no throw
    pub(crate) fn egg_clear<'a>(
        &'a self,
        p: [f32; 3],
        b: [f32; 3],
    ) -> impl Fn(f32, f32) -> bool + 'a {
        let dir = toward(p, b);
        move |x: f32, y: f32| {
            let q = [p[0] + dir[0] * x, p[1] + y, p[2] + dir[1] * x];
            // A Fish Stick is no part of the stage's grid
            !self.pillars.iter().any(|axis| egg_on_column(*axis, q))
                && self
                    .nav
                    .as_ref()
                    .is_none_or(|n| n.grid.free_over([q[0], q[2]], [q[1], q[1] - EGG_RADIUS]))
        }
    }

    /// Where near the feet a throw has a clear way, when it has none from here and going there and throwing beats carrying it home:
    /// the nearest of a few round the feet on their level, which the feet can walk to (out from behind a Fish Stick, say, then the throw)
    fn throw_place(&self, w: &World, b: [f32; 3]) -> Option<[f32; 3]> {
        let nav = self.nav.as_ref()?;
        let p = w.pos();
        let home = (flat(p, b) - DEPOSIT_NEAR).max(0.0) / CARRY_SPEED;
        let mut best: Option<([f32; 3], f32)> = None;
        for radius in THROW_PLACE_FROM {
            for k in 0..THROW_PLACE_WAYS {
                let a = k as f32 * core::f32::consts::TAU / THROW_PLACE_WAYS as f32;
                let d = [a.cos(), a.sin()];
                let q = [p[0] + d[0] * radius, p[1], p[2] + d[1] * radius];
                let frames = radius / CARRY_SPEED + EGG_THROW_TAKES;
                if frames >= home
                    || best.is_some_and(|c| c.1 <= frames)
                    || flat(q, b) < EGG_THROW_FAR
                    || !nav.dry_ahead(p, d, radius)
                {
                    continue;
                }
                let Some(y) = nav.grid.ground(q[0], p[1] + THROW_PLACE_LEVEL, q[2]) else {
                    continue;
                };
                let q = [q[0], y, q[2]];
                if (y - p[1]).abs() <= THROW_PLACE_LEVEL
                    && !self
                        .pillars
                        .iter()
                        .any(|axis| flat(*axis, q) < THROW_PLACE_OFF)
                    && gun::egg_solve(flat(q, b), b[1] - q[1], &self.egg_clear(q, b)).is_some()
                {
                    best = Some((q, frames));
                }
            }
        }
        best.map(|c| c.0)
    }

    /// A Maws about to bite: a bomb into its mouth. Its swallow lasts the first 15 frames of `Attack`
    /// only, so the throw is timed to get there about 5 frames in, counted from R's release, when the
    /// bomb leaves. Only with the ink for it, no egg on the back (R would throw that), and while it has
    /// HP left worth a bomb; else shots. The timing and numbers are the old build's, which the player
    /// called very accurate.
    fn maws(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let Some(s) = w.nearest(|s| s.raw.kind == KIND_MAWS) else {
            return;
        };
        let p = w.pos();
        let beh = s.raw.behaviour_state;
        // Shots while it is up, when no bomb is the answer
        if matches!(beh, MAWS_ATTACK | MAWS_POST | 7)
            && crate::rollout::in_gun_reach(w.pos(), s.pos, s.raw.kind)
            && (s.hp <= MAWS_SHOT_HP || w.me.ink >= BOMB_INK + MAWS_SHOT_SPARE)
        {
            let class = if s.hp <= MAWS_SHOT_HP {
                GunClass::Window
            } else {
                GunClass::Task
            };
            let mut i = Proposal::new(Layer::Fight, 0.7, "maws_shot", format!("hp {}", s.hp));
            let point = [s.pos[0], s.pos[1] + 1.1, s.pos[2]];
            i.shot = Some(Shot::at(class, s, point, 2.0));
            out.push(i);
        }
        if self.bomb.is_some()
            || w.held > 0
            || w.f < self.bomb_f + BOMB_AGAIN
            || beh != MAWS_PRE_ATTACK
            || s.hp <= MAWS_SHOT_HP
            || s.dist > BOMB_REACH
        {
            return;
        }
        let t = if s.raw.state_time.is_finite() {
            s.raw.state_time
        } else {
            0.0
        };
        // The swallow's volume starts about 2.5 from its middle, and a bomb flies about a unit a frame
        let flight = (s.dist - MAWS_SWALLOW).max(0.0) / BOMB_SPEED;
        let release_in = (MAWS_PRE_FRAMES - t) + MAWS_ARRIVE - BOMB_LEAVES - flight;
        // Short of a bomb's ink, or too near for the aim to get down to it, the throw is still to
        // come: the feet step out of its rise and fill as a squid on our ink, the camera on it all
        // the while, so that the turn is made by the release
        let fills = if w.me.under_feet == 0 {
            release_in.max(0.0) * crate::rollout::TANK_FILLS
        } else {
            0.0
        };
        if w.me.ink + fills < BOMB_INK {
            return;
        }
        let ready = w.me.ink >= BOMB_INK && s.dist >= BOMB_NEAREST;
        let mut point = s.pos;
        point[1] += BOMB_LIFT * s.dist;
        let pitch = old_pitch(w, point) + BOMB_PITCH_KEPT;
        let mut i = Proposal::new(
            Layer::Window,
            2.0,
            "maws_bomb",
            format!("hp {} at {:.1}", s.hp, s.dist),
        );
        i.look = Some(point);
        i.pitch = Some(pitch);
        // Its camera from as long before the release as the turn onto it takes, whatever has the
        // feet: a throw being aimed holds it while what comes can wait
        let turn = w.view.map_or(0.0, |v| {
            gun::solve(p, v.forward_flat(), point).bearing.abs() / crate::control::yaw_aim()
        }) + MAWS_TURN_SETTLE;
        if release_in <= turn + BOMB_HOLD {
            i.aiming = Some(release_in.max(0.0));
        }
        // The throw goes from out of what its rise takes: the feet step out of its zone first,
        // backing with the aim on it, then stand for the throw, which flies the few frames more
        // that the timing counts
        i.feet = fc
            .zones
            .iter()
            .find(|z| z.name == danger::MAWS_ZONE && flat(z.centre, s.pos) < 0.5)
            .filter(|z| z.holds(p, MAWS_STAND_OUT))
            .map_or(Feet::Stay, |z| {
                let out = if flat(z.centre, p) > 0.1 {
                    toward(z.centre, p)
                } else {
                    w.view.map_or([1.0, 0.0], |v| {
                        let f = v.forward_flat();
                        [-f[0], -f[1]]
                    })
                };
                let off = z.radius + MAWS_STAND_OUT + MAWS_STAND_NEAR;
                let at = self.on_ground(
                    [z.centre[0] + out[0] * off, p[1], z.centre[2] + out[1] * off],
                    p[1],
                );
                if self
                    .nav
                    .as_ref()
                    .is_none_or(|n| n.dry_ahead(p, out, flat(p, at)))
                {
                    i.swim = w.me.under_feet == 0;
                    Feet::To(at, MAWS_STAND_NEAR)
                } else {
                    Feet::Stay
                }
            });
        // A bomb is no shot of the look ahead's: what it comes to is said here
        i.worth = crate::schedule::kill_worth(s, w);
        if !ready {
            i.swim |= w.me.under_feet == 0 && w.me.ink < BOMB_INK;
            i.why = format!("{}, the throw to come: ink {:.2}", i.why, w.me.ink);
            out.push(i);
            return;
        }
        // A throw a little off beats none: at its time it goes, aim or no aim
        if release_in <= BOMB_HOLD
            && (aim_on(w, point, Some(pitch), BOMB_AIMED * 2.0) || release_in <= 2.0)
        {
            let release = release_in.max(1.0) as u64;
            i.commit = Commit::StartBomb(Bomb {
                aim: point,
                pitch,
                release_f: w.f + release,
                latest_f: w.f + release + BOMB_WAIT,
                way: None,
                within: Some(MAWS_SWALLOW - MAWS_PASS_MARGIN),
                cup: None,
            });
        }
        out.push(i);
    }

    /// A Flipper-Flopper: paint its ring from outside until the game counts it, then shoot it down
    fn flipper(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let Some(s) = w.nearest(|s| s.raw.kind == KIND_FLIPPER) else {
            return;
        };
        let beh = s.raw.behaviour_state;
        let p = w.pos();
        // Down, or up again with its HP gone from the fall: a second of fire ends it
        if beh == danger::FLIPPER_DOWN || s.hp < FLIPPER_BROKEN {
            let mut i = Proposal::new(
                Layer::Window,
                3.0,
                "flipper_down",
                format!("hp {} at {:.1}", s.hp, s.dist),
            );
            let point = [s.pos[0], s.pos[1] + 1.1, s.pos[2]];
            i.shot = Some(Shot::at(GunClass::Window, s, point, 2.0));
            // Only on its side is it waiting: up again it goes where it goes
            if beh == danger::FLIPPER_DOWN && s.dist > gun::full_damage() - 1.0 {
                i.feet = Feet::To(s.pos, gun::full_damage() - 1.0);
            }
            out.push(i);
            if beh == danger::FLIPPER_DOWN {
                return;
            }
        }
        if !matches!(
            beh,
            danger::FLIPPER_THROW
                | danger::FLIPPER_JUMP
                | danger::FLIPPER_DIVE_START
                | danger::FLIPPER_DIVE
        ) || !finite(s.raw.aim)
            || w.me.ink < INK_FLOOR * 2.0
        {
            return;
        }
        if s.raw.progress.is_finite() && s.raw.progress > RING_DONE {
            // Painted: stand clear, and wait for its fall with the aim on where it will land
            let mut i = Proposal::new(
                Layer::Work,
                0.5,
                "ring_done",
                format!("{:.2}", s.raw.progress),
            );
            i.look = Some([s.raw.aim[0], s.raw.aim[1] + 1.1, s.raw.aim[2]]);
            out.push(i);
            return;
        }
        let centre = s.raw.aim;
        let frames_left = fc
            .zones
            .iter()
            .find(|z| z.name == "flipper")
            .map_or(0.0, |z| z.frames);
        // Whether to paint it at all, refill first, or leave it, is the look ahead's sum: its kill against what its ink and the time leave for the
        // rest, which a rule of the tank's level stood in for before
        let id = (s.raw.record, s.raw.activation, (centre[0] * 2.0) as i32);
        let mut i = Proposal::new(
            Layer::Work,
            1.2,
            PAINT_RING,
            format!("{:.2} of it", s.raw.progress),
        );
        if self.ring.id != id {
            let stand = ring_stand(self.nav.as_ref(), centre, p).unwrap_or(centre);
            // A ring out of reach, in time or by height, is no business of ours
            let frames = flat(stand, p) * WALK_DETOUR / WALK;
            let reachable = frames + 120.0 <= frames_left
                && self.nav.as_ref().is_none_or(|n| n.reachable(stand));
            i.commit = Commit::NewRing(RingWork {
                id,
                points: ring_points(self.nav.as_ref(), centre, stand),
                walked: 0.0,
                stand,
                reachable,
                aim: None,
                shot_at: Vec::new(),
                from: w.f,
            });
            i.feet = Feet::Stay;
            out.push(i);
            return;
        }
        if !self.ring.reachable || self.ring.points.is_empty() {
            return;
        }
        // The aim on what of it is not ours yet, from wherever the feet are: the trigger stays down
        // whatever they do, and they help the aim
        let (aim, in_reach, cells) = self.ring_aim(w, centre);
        i.why = format!(
            "{:.2} of it; of its {} cells {} ours by {}, {} just shot at, {} not ours in reach",
            s.raw.progress,
            cells.all,
            cells.ours,
            if self.paint.reading_fresh() {
                "the map"
            } else {
                "the memory"
            },
            cells.lately,
            cells.bare_in_reach
        );
        let point = aim.unwrap_or_else(|| self.ring.point());
        // Nothing left in reach from here but more of it out there: the stand goes where the most
        // of what is left is in reach, on its edge, the walk there and the strike's time counted,
        // ZR down on the way
        let moved = (!in_reach && aim.is_some())
            .then(|| self.ring_stand_for(w, centre, frames_left))
            .flatten();
        i.feet = if let Some(stand) = moved {
            Feet::To(stand, 1.0)
        } else if !in_reach && aim.is_some() {
            // Nowhere on its edge reaches it: nearer, firing, as long as the dive leaves time to get out, which the look ahead weighs (into
            // the ring itself where the paint surely gets there and the time allows)
            Feet::To(point, gun::reach() - 1.0)
        } else if flat(self.ring.stand, p) > 1.0 && aim.is_none() {
            Feet::To(self.ring.stand, 1.0)
        } else {
            Feet::Stay
        };
        // Off its level, the stand on it beside staying, for the look to weigh: from there the shots come at its rate on its level
        // ([`ring_rate_from`])
        let to_level = (moved.is_none()
            && (p[1] - centre[1]).abs() > RING_OFF_LEVEL
            && (self.ring.stand[1] - centre[1]).abs() <= RING_OFF_LEVEL
            && flat(self.ring.stand, p) > 1.0)
            .then_some(self.ring.stand);
        let held = match (aim, self.ring.aim) {
            (Some(a), Some((b, from))) if flat(a, b) < 0.1 => Some((a, from)),
            (Some(a), _) => Some((a, w.f)),
            (None, _) => None,
        };
        // With nothing of it known to be left, the rows from the stand once more: what the map took
        // for ours may not be. Out of reach the shots still go, painting along their way to it, the
        // tank holding what the rest takes: without a map the shots' own guesses take the near
        // cells for ours, and nothing is in reach
        i.shot = Some(Shot::paint(GunClass::Window, point));
        i.commit = Commit::RingOn(w.df as f32 * RING_SWEEP, held, moved);
        // With a stand to move to, staying where the feet are is weighed beside it
        if moved.is_some() {
            let mut stay = i.clone();
            stay.feet = Feet::Stay;
            stay.commit = Commit::RingOn(w.df as f32 * RING_SWEEP, held, None);
            out.push(stay);
        } else if let Some(stand) = to_level {
            out.push(i.clone());
            i.feet = Feet::To(stand, 1.0);
        }
        // Going round it while it is painted is not offered: the ring fills at 0.088 a second with
        // the feet going and 0.155 still. What comes is still met by the plain moves the sum weighs
        out.push(i);
    }

    /// Whether a cell of the ring being painted holds our ink as the game counts it: the map's
    /// reading where it is fresh and has a word, the memory where not, and only ink laid since the
    /// ring showed, for the game's share counts none of what was there before: a cell is ours where
    /// a shot of ours landed since and the ink says so
    fn ring_cell_ours(&self, w: &World, x: f32, z: f32) -> bool {
        self.paint.shot_since(x, z, self.ring.from) && self.inked(w, x, z)
    }

    /// Whether a place holds our ink: the map's reading where it is fresh and has a word, the memory where not
    fn inked(&self, w: &World, x: f32, z: f32) -> bool {
        match self
            .paint
            .ink_word(x, z)
            .filter(|_| self.paint.reading_fresh())
        {
            Some((ink_map::Owner::Ours, _)) => true,
            Some((ink_map::Owner::Enemy | ink_map::Owner::Bare, _)) => false,
            _ => self.paint.owner(x, z, w.f).0 == Owner::Ours,
        }
    }

    /// Where on a ring's edge the most of what is left of it is in reach, less a little for the walk, among the places got to with time to
    /// paint before the strike; none if none reaches any of it
    fn ring_stand_for(&self, w: &World, centre: [f32; 3], frames_left: f32) -> Option<[f32; 3]> {
        let nav = self.nav.as_ref()?;
        let p = w.pos();
        let ours = |x: f32, z: f32| self.ring_cell_ours(w, x, z);
        let cells = danger::FLIPPER_RING.ceil() as i32;
        let mut bare = Vec::new();
        for dz in -cells..=cells {
            for dx in -cells..=cells {
                let (x, z) = (centre[0] + dx as f32, centre[2] + dz as f32);
                if flat([x, centre[1], z], centre) > danger::FLIPPER_RING || ours(x, z) {
                    continue;
                }
                if let Some(y) = nav.grid.ground(x, centre[1], z)
                    && (y - centre[1]).abs() <= RING_LEVEL
                    && nav.grid.takes_ink(x, y, z, nav.water)
                {
                    bare.push([x, y, z]);
                }
            }
        }
        let out = danger::FLIPPER_RING + 1.5;
        let mut best: Option<(f32, [f32; 3])> = None;
        for k in 0..16 {
            let a = k as f32 * core::f32::consts::FRAC_PI_8;
            let (x, z) = (centre[0] + a.cos() * out, centre[2] + a.sin() * out);
            let Some(y) = nav.grid.ground(x, centre[1], z) else {
                continue;
            };
            let stand = [x, y, z];
            if (y - centre[1]).abs() > RING_LEVEL
                || nav.node_at(stand).is_none()
                || nav.is_shore(x, z)
            {
                continue;
            }
            if flat(stand, p) * WALK_DETOUR / WALK_FIRING + RING_STAND_PAINTS > frames_left {
                continue;
            }
            // By reach alone, a lob's: the cells are on the ring's level, and a line checked to each from each place is too much for a frame
            let lobbed = gun::ground_reach(gun::MUZZLE_UP);
            let reach = bare.iter().filter(|q| flat(**q, stand) <= lobbed).count() as f32;
            let score = reach - flat(stand, p) * RING_WALK_COST;
            if reach > 0.0 && best.is_none_or(|(b, _)| score > b) {
                best = Some((score, stand));
            }
        }
        best.map(|(_, stand)| stand)
    }

    /// What of a ring the aim goes for: the place of it not ours yet that the aim turns to soonest, in reach of the feet with a line
    /// to it, held while its shots fly; then such a place in reach from a jump's top; failing that the nearest such place out of reach.
    /// With whether it is in reach, from a jump or not
    fn ring_aim(&self, w: &World, centre: [f32; 3]) -> (Option<[f32; 3]>, bool, RingCells) {
        let p = w.pos();
        let muzzle = [p[0], p[1] + gun::MUZZLE_UP, p[2]];
        let line = |q: [f32; 3]| {
            self.nav
                .as_ref()
                .is_none_or(|n| n.grid.clear_line(muzzle, [q[0], q[1] + OVER_GROUND, q[2]]))
        };
        let (lobbed, jumped) = ring_reaches(p, centre);
        let mut counts = RingCells::default();
        if let Some((a, from)) = self.ring.aim
            && w.f < from + RING_AIM_HOLDS
            && flat(a, p) <= jumped
            && line(a)
        {
            return (Some(a), true, counts);
        }
        // Who holds a cell: the map's reading where it is fresh and has a word, the memory where
        // not; and a place just shot at is taken as painted until a reading after the shots can
        // say, or the aim stays on the one place the reading is behind on
        let ours = |x: f32, z: f32| self.ring_cell_ours(w, x, z);
        // The place the aim was held on is one of them once its time is up: picked again as the
        // nearest turn, it would be the one place for good
        let held_out = self
            .ring
            .aim
            .filter(|(_, from)| w.f >= from + RING_AIM_HOLDS)
            .map(|(a, _)| (a, w.f));
        let lately = |q: [f32; 3]| {
            self.ring
                .shot_at
                .iter()
                .chain(held_out.iter())
                .any(|(a, f)| w.f < f + RING_AIM_FORGETS && flat(*a, q) < RING_AIM_COVERS)
        };
        // The turn to a place, degrees of bearing and of elevation, from where the aim is now: a
        // person's crosshair goes to the next bare patch beside it, and a camera sent from one end
        // of the ring to the other paints the ground between
        let view = w.view.map(|v| v.forward_flat());
        let pitch_now = if w.me.aim_pitch.is_finite() {
            w.me.aim_pitch
        } else {
            0.0
        };
        // And with the feet going, how far off their way: the stick goes by the camera, and a
        // camera turned round as they walk takes them round with it
        let v = [w.me.velocity[0], w.me.velocity[2]];
        let going = (v[0].hyp(v[1]) > RING_AIM_GOING).then(|| unit2(v));
        let turn = |q: [f32; 3]| {
            let off_way = going.map_or(0.0, |g| {
                let to = toward(p, q);
                (to[0] * g[0] + to[1] * g[1])
                    .clamp(-1.0, 1.0)
                    .acos()
                    .to_degrees()
            });
            off_way
                + match view {
                    Some(f) => {
                        let s = gun::solve(p, f, q);
                        s.bearing.abs() + ((s.pitch - pitch_now) * gun::ELEVATION_PER_PITCH).abs()
                    }
                    None => flat(q, self.ring.point()),
                }
        };
        let cells = danger::FLIPPER_RING.ceil() as i32;
        let mut bare: Vec<([f32; 3], f32)> = Vec::new();
        let mut near: Option<(f32, [f32; 3])> = None;
        let mut from_top: Option<(f32, [f32; 3])> = None;
        let mut far: Option<(f32, [f32; 3])> = None;
        for dz in -cells..=cells {
            for dx in -cells..=cells {
                let (x, z) = (centre[0] + dx as f32, centre[2] + dz as f32);
                if flat([x, centre[1], z], centre) > danger::FLIPPER_RING {
                    continue;
                }
                let y = match self.nav.as_ref() {
                    Some(n) => match n.grid.ground(x, centre[1], z) {
                        Some(y)
                            if (y - centre[1]).abs() <= RING_LEVEL
                                && n.grid.takes_ink(x, y, z, n.water) =>
                        {
                            y
                        }
                        _ => continue,
                    },
                    None => centre[1],
                };
                counts.all += 1;
                let q = [x, y, z];
                if ours(x, z) {
                    counts.ours += 1;
                    continue;
                }
                if lately(q) {
                    counts.lately += 1;
                    continue;
                }
                bare.push((
                    q,
                    if self.inked(w, x, z) {
                        RING_OLD_INK
                    } else {
                        1.0
                    },
                ));
            }
        }
        // Of them, where a shot covers the most still bare, less the camera's turn there: a blob
        // apart on one sweep, the gaps on the next, and not the one cell a shot's spread keeps
        // missing
        let covers = |q: [f32; 3]| {
            bare.iter()
                .filter(|(c, _)| flat(*c, q) <= RING_SHOT_BLOB)
                .map(|(_, worth)| worth)
                .sum::<f32>()
        };
        for q in bare.iter().map(|(q, _)| *q) {
            let worth = covers(q) - turn(q) / RING_TURN_A_CELL;
            if flat(q, p) <= jumped && line(q) {
                counts.bare_in_reach += 1;
            }
            // In reach straight, or by a lob over what is in the way, whose arc the drive follows: one that clears it, from under a lip too
            let lob_clears = || {
                self.nav.as_ref().is_some_and(|n| {
                    crate::brain::lob_over(
                        n,
                        &gun::solve(p, toward(p, q), q),
                        q,
                        RING_LOB_LANDS,
                        None,
                    )
                    .is_some()
                })
            };
            if (flat(q, p) <= gun::reach() && line(q))
                || (flat(q, p) <= lobbed && (line(q) || lob_clears()))
            {
                if near.is_none_or(|(b, _)| worth > b) {
                    near = Some((worth, q));
                }
            } else if flat(q, p) <= jumped && line(q) {
                if from_top.is_none_or(|(b, _)| worth > b) {
                    from_top = Some((worth, q));
                }
            } else if far.is_none_or(|(b, _)| -flat(q, p) > b) {
                far = Some((-flat(q, p), q));
            }
        }
        match near.or(from_top) {
            Some((_, q)) => (Some(q), true, counts),
            None => (far.map(|f| f.1), false, counts),
        }
    }

    /// A Steel Eel: its head comes after the player, its body follows the track its head went, and only
    /// its driver at the tail takes damage. So the tail's next four seconds are known: they are the
    /// body's present places. A stand is a place reached in time, off the track, with the driver in full
    /// reach for long enough and the head still far when that is done. The way there is the forecast's,
    /// which goes round the body. Nothing of the kind on offer: run from the head, keeping the room.
    fn eel(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let (Some(s), Some(eel)) = (w.nearest(|s| s.raw.kind == KIND_EEL), fc.eel.as_ref()) else {
            return;
        };
        let p = w.pos();
        let head_at = flat(eel.head(), p);
        let driver = eel
            .driver
            .filter(|_| eel.stretched() > 8.0)
            .unwrap_or(eel.tail());
        let along = dist(p, driver);
        let tail_vel = {
            let q = eel.tail_in(10.0);
            let t = eel.tail();
            [(q[0] - t[0]) / 10.0, 0.0, (q[2] - t[2]) / 10.0]
        };
        let log_blocked = self
            .fire_logs
            .get(&s.key())
            .is_some_and(|l| l.blocked(p, w.f));
        let clear_shot = !eel.blocks(p, driver) && !log_blocked;
        let mut i = Proposal::new(
            Layer::Window,
            1.5,
            "eel",
            format!("hp {} driver at {along:.1} head at {head_at:.1}", s.hp),
        );
        // Its HP stays down between passes: if what is left falls before its head gets here, that
        // ends it
        let head_frames = (head_at - danger::EEL_HEAD_RADIUS).max(0.0) / EEL_SPEED;
        // And short of that every shot counts, for as long as the feet can still get away: a turn
        // and a swim from our ink, twice its speed, a walk with hardly any to spare elsewhere
        let leave_frames = if w.me.under_feet == 0 {
            EEL_LEAVE_SWIM
        } else {
            EEL_LEAVE_WALK
        };
        let in_time = head_frames > leave_frames;
        let finish_frames =
            s.hp as f32 / gun::shot_damage() * gun::shot_frames() + EEL_FINISH_SLACK;
        let finishes = gun::reaches(p, driver, 0.0)
            && clear_shot
            && eel.stretched() > 8.0
            && aim_on(w, driver, None, EEL_FINISH_AIM)
            && head_frames > finish_frames;
        // The driver's shot whenever it reaches with a clear line: whether the head gets there
        // first is the sum's, with its chase, its bites and its bite from below a step
        let shooting = gun::reaches(p, driver, EEL_DRIVER_WIDE)
            && clear_shot
            && self.shot_line(p, driver, EEL_DRIVER_WIDE, None)
            && eel.stretched() > 8.0;
        // Near its head, nothing else: a bite of it takes 500, and it never stops coming
        if head_at < EEL_SURVIVE_AT {
            i.layer = Layer::Survive;
        }
        i.hurry = !shooting && !in_time && !finishes;
        // Its tail's stand and the run round its head, each for the look ahead's sum to weigh, not
        // one picked by how near the head is
        let mut ways: Vec<Proposal> = Vec::new();
        if let Some(plan) = self.eel_plan.filter(|plan| plan.stand).or(self.eel_stand)
            && !log_blocked
        {
            let mut j = i.clone();
            j.name = "eel";
            let there = flat(plan.goal, p) <= 1.0;
            j.feet = if there && shooting {
                Feet::Stay
            } else {
                Feet::To(plan.goal, 0.6)
            };
            j.swim = w.me.under_feet == 0 && !(there && shooting);
            j.why = format!("{}, {:.0} to go", j.why, flat(plan.goal, p));
            // Its tail in reach there once the feet are, for so long: the look ahead's kill at the end of the way there, by the map's
            // way at its frames
            if !there {
                let arrive = crate::brain::way_left(
                    plan.frames,
                    w.f.saturating_sub(plan.made_f) as f32,
                    plan.from,
                    plan.goal,
                    p,
                );
                j.by_map = Some(arrive);
                if !shooting {
                    let mut shot =
                        Shot::at(GunClass::Window, s, eel.tail_in(arrive), EEL_DRIVER_WIDE);
                    shot.hold_fire = true;
                    shot.window = Some((arrive, arrive + EEL_KILL_FRAMES + finish_frames));
                    j.shot = Some(shot);
                }
            }
            ways.push(j);
        }
        {
            let mut j = i.clone();
            j.name = "eel_lead";
            // In reach of its tail with its head still off, the shots go; else round its head
            if shooting && in_time {
                j.feet = Feet::Stay;
            } else {
                let dir = self.away_from_eel(w, eel);
                j.feet = Feet::Dir(dir);
                j.swim = w.me.under_feet == 0;
                j.commit = Commit::GuardDir(dir);
            }
            ways.push(j);
        }
        // A stand up a step its head does not come up: to its foot and wait there, walking, the gun
        // free; up when its front is near, and the driver shot from the top while the head goes
        // round
        if let Some(c) = self.eel_climb.as_ref() {
            let mut j = i.clone();
            j.name = "eel_climb";
            let since = w.f.saturating_sub(c.made_f) as f32;
            let up = flat(c.top, p) <= 1.0 && p[1] >= c.top[1] - 0.3;
            let at_foot = flat(c.foot, p) <= 0.8 && (p[1] - c.foot[1]).abs() < 0.5;
            // The climb goes from the foot: feet not at it yet get there first, at the speed their
            // ground gives, whatever the plan's clock says
            let to_foot = if up || at_foot {
                0.0
            } else {
                flat(c.foot, p)
                    / if w.me.under_feet == 0 {
                        crate::brain::SWIM
                    } else {
                        WALK
                    }
            };
            let climb_in = if up || head_at <= EEL_CLIMB_AT {
                0.0
            } else {
                (c.climb_from - since).max(0.0)
            };
            let up_in = climb_in.max(to_foot);
            let (goal, near) = if climb_in <= 0.0 {
                (c.top, 0.6)
            } else {
                (c.foot, 0.6)
            };
            // Up there they stay, the shot held while its tail comes by
            j.feet = if up || (at_foot && climb_in > 0.0) {
                Feet::Stay
            } else {
                Feet::To(goal, near)
            };
            j.swim = w.me.under_feet == 0 && climb_in > 0.0 && !at_foot;
            let arrive = if up { 0.0 } else { up_in + c.climb };
            // Its kill begins once its driver is in reach of the top: as the feet get up there, or later, its tail coming by after its head
            // toward where that turns while they wait there (`step_stand`), where the look's tail comes by too
            let begins = (c.shoot_at - since).max(arrive);
            let mut shot = Shot::at(
                GunClass::Window,
                s,
                eel.tail_toward(begins, c.turn),
                EEL_DRIVER_WIDE,
            );
            shot.hold_fire = true;
            shot.window = Some((begins, begins + c.kill + EEL_FINISH_SLACK));
            shot.tail_toward = Some(c.turn);
            j.shot = Some(shot);
            if climb_in <= 0.0 && !up {
                j.by_map = Some(c.climb + to_foot);
            } else if !up {
                j.then_over = Some((c.top, up_in, c.climb));
            }
            j.why = format!("{}, up in {climb_in:.0} at {:.1} off", j.why, flat(goal, p));
            if begins > arrive {
                j.why = format!("{}, its tail by in {begins:.0}", j.why);
            }
            ways.push(j);
        }
        for mut i in ways {
            if finishes {
                i.feet = Feet::Stay;
                i.swim = false;
            }
            // The shot now wins over a stand's held one, at the tail where it will be, while the
            // driver is in reach; else that stays its own. It is open from now as long as the held
            // one was, so a climb's kill from the top still counts in the look, not only what a
            // window of the kill's own frames from now holds
            if shooting {
                let mut shot = Shot::at(GunClass::Window, s, driver, EEL_DRIVER_WIDE);
                shot.vel = tail_vel;
                shot.window = i
                    .shot
                    .as_ref()
                    .and_then(|own| own.window)
                    .map(|(_, until)| (0.0, until));
                shot.tail_toward = i.shot.as_ref().and_then(|own| own.tail_toward);
                i.shot = Some(shot);
            } else if gun::reaches(p, driver, EEL_LOOK_OVER) {
                i.look = Some(driver);
            }
            out.push(i);
        }
    }

    /// The way to run from an Eel, as the player does: round its head, keeping off it, and toward its tail, the only
    /// thing that ends it ("circle it, open the distance from its head, then use the terrain to come in fast on
    /// its tail"). Each way is walked ahead in the mind at the speed its ground gives, its head coming on: a way
    /// counts by how far off the head stays, up to [`EEL_HEAD_SAFE`], and past that by how near its tail it
    /// ends. The speed against a head of 0.086 is what makes it work: 0.17 on our ink, 0.13 a thunder step,
    /// 0.096 on a grate, so a run comes round where the ground takes ink
    fn away_from_eel(&self, w: &World, eel: &EelNow) -> [f32; 2] {
        const FRAMES: i32 = 120;
        const STEP: i32 = 10;
        let p = w.pos();
        let f = w.f;
        let nav = self.nav.as_ref();
        let bare = if w.me.ink > crate::brain::THUNDER_RUN_INK {
            crate::brain::THUNDER_WALK
        } else {
            WALK
        };
        let speed_at = |q: [f32; 3]| {
            if nav.is_some_and(|n| !n.grid.takes_ink(q[0], q[1], q[2], n.water)) {
                WALK
            } else if self.paint.ours(q[0], q[2], f) {
                SWIM
            } else if self.paint.enemy(q[0], q[2]) {
                EEL_OVER_INK
            } else {
                bare
            }
        };
        let tail = eel.tail_in(FRAMES as f32);
        let mut best = (f32::MIN, toward(eel.head(), p));
        for k in 0..16 {
            let a = k as f32 * core::f32::consts::FRAC_PI_8;
            let dir = [a.cos(), a.sin()];
            let mut q = p;
            let mut head = eel.head();
            let mut off_head = f32::MAX;
            let mut off_body = f32::MAX;
            let mut on_grate = false;
            for t in (STEP..=FRAMES).step_by(STEP as usize) {
                on_grate |= nav.is_some_and(|n| !n.grid.takes_ink(q[0], q[1], q[2], n.water));
                let step = speed_at(q) * STEP as f32;
                if nav.is_none_or(|n| n.dry_ahead(q, dir, step)) {
                    let (x, z) = (q[0] + dir[0] * step, q[2] + dir[1] * step);
                    let y = nav.and_then(|n| n.grid.ground(x, q[1] + 0.5, z));
                    q = [x, y.unwrap_or(q[1]), z];
                }
                let to = toward(head, q);
                head[0] += to[0] * EEL_SPEED * STEP as f32;
                head[2] += to[1] * EEL_SPEED * STEP as f32;
                off_head = off_head.min(flat(head, q));
                // Its body moves on as its tail does, and all of it hurts: the first of the way is what counts
                if t <= EEL_BODY_LOOK {
                    for b in eel.points.iter().skip(1) {
                        off_body = off_body.min(flat(*b, q));
                    }
                }
            }
            let mut score = off_head.min(EEL_HEAD_SAFE) * EEL_HEAD_WORTH - flat(q, tail);
            if off_body < danger::EEL_BODY_RADIUS + EEL_BODY_MARGIN {
                score -= EEL_BODY_COST;
            }
            if let Some(n) = nav {
                if n.is_shore(q[0], q[2]) {
                    score -= EEL_SHORE_COST;
                }
                // A grate takes no ink, so no swim and no gain on its head, and past its end a run
                // stops: where the ground takes ink is where it can be got round. Anywhere on the
                // way, not only at its end
                if on_grate || !n.grid.takes_ink(q[0], q[1], q[2], n.water) {
                    score -= EEL_GRATE_COST;
                }
                if !n.on_a_round(q) {
                    score -= EEL_OFF_ROUND_COST;
                }
                // And from where it ends, a way on away from its head for some way yet: else it is
                // a corridor whose end is its head's, as bad as the head at the feet
                score -= EEL_HEAD_SAFE * EEL_HEAD_WORTH * self.eel_cornered(q, head, None, f);
            }
            // What it was doing, a dither losing more than a slightly worse way
            score += EEL_WAY_KEPT * (dir[0] * self.guard_dir[0] + dir[1] * self.guard_dir[1]);
            if score > best.0 {
                best = (score, dir);
            }
        }
        best.1
    }

    /// How much of a corridor's end a place is with an Eel's head at a place: none where the feet
    /// go on [`EEL_ONWARD_FAR`] by the ground's ways surely ahead of it, all of one where they go
    /// no further than [`EEL_ONWARD_GOES`], what a way out from a plan's place has to give, and
    /// between by how far and by how sure the race is ([`Nav::onward_of`])
    pub(crate) fn eel_cornered(
        &self,
        q: [f32; 3],
        head: [f32; 3],
        later: Option<(f32, Option<f32>)>,
        f: u64,
    ) -> f32 {
        let Some(nav) = self.nav.as_ref() else {
            return 0.0;
        };
        // Each stretch of a way on at its own ground's pace: the place's own ground for all of it
        // said none to be had from a patch's last cell of the enemy's ink and all from its first
        // cell of ours
        let pace_of = |at: [f32; 2]| match self.paint.owner(at[0], at[1], f).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => EEL_OVER_INK,
            _ => WALK,
        };
        // A way on's places are its cells' middles, and a frame's ways on cross the same cells again and again
        let mut paces = self.paces.borrow_mut();
        if paces.0 != f || paces.1.len() != nav.grid.nx * nav.grid.nz {
            *paces = (f, vec![f32::NAN; nav.grid.nx * nav.grid.nz]);
        }
        let paces = std::cell::RefCell::new(&mut paces.1);
        let pace = |at: [f32; 2]| {
            let Some((ix, iz)) = nav.grid.cell_of(at[0], at[1]) else {
                return pace_of(at);
            };
            let i = iz * nav.grid.nx + ix;
            let mut paces = paces.borrow_mut();
            if paces[i].is_nan() {
                paces[i] = pace_of(at);
            }
            paces[i]
        };
        let Some(node) = nav.node_at(q) else {
            return 1.0;
        };
        let key = (
            node,
            (head[0] * 4.0).round() as i32,
            (head[2] * 4.0).round() as i32,
            later.map_or(-1, |(t, foot)| {
                (t / EEL_CORNER_FRAMES).round() as i32 * 2 + i32::from(foot.is_some())
            }),
        );
        let mut kept = self.cornered.borrow_mut();
        if kept.0 != f {
            *kept = (f, std::collections::HashMap::new());
        }
        *kept.1.entry(key).or_insert_with(|| {
            let head_frames = |at: [f32; 2]| self.eel_head_frames(at, head, later, f);
            1.0 - nav.onward_of(
                q,
                &pace,
                &head_frames,
                EEL_RACE_LEAD,
                (EEL_ONWARD_GOES, EEL_ONWARD_FAR),
            )
        })
    }

    /// Frames an Eel's head at a place takes to get to another: as the crow flies, and, `later` frames of the look on, no sooner than its ground
    /// lets it from where it was when that was read, nor than its way round from the step stand's foot once it was there (`at_foot`), as the
    /// look has it (`eel_ground_left`)
    pub(crate) fn eel_head_frames(
        &self,
        at: [f32; 2],
        head: [f32; 3],
        later: Option<(f32, Option<f32>)>,
        f: u64,
    ) -> f32 {
        let mut frames = (at[0] - head[0]).hyp(at[1] - head[2]) / EEL_SPEED;
        let Some(nav) = self.nav.as_ref() else {
            return frames;
        };
        if let (Some((t, foot)), Some((ix, iz))) = (later, nav.grid.cell_of(at[0], at[1])) {
            let i = iz * nav.grid.nx + ix;
            if let Some((times, made_f)) = self.eel_ground.as_ref()
                && let Some(g) = times.get(i).filter(|g| g.is_finite())
            {
                frames = frames.max(g - f.saturating_sub(*made_f) as f32 - t);
            }
            // The step stand's way round, while its head is on the foot's level ([`crate::brain::EelClimb::round_left`])
            if let Some(round) = self
                .eel_climb
                .as_ref()
                .filter(|c| (head[1] - c.foot[1]).abs() < (c.top[1] - c.foot[1]).abs() / 2.0)
                .and_then(|c| c.round_left(i, f, t, foot))
            {
                frames = frames.max(round);
            }
        }
        frames
    }

    /// Where to be, with an Eel about: every place walked to in the mind, at the speed each ground gives,
    /// through only what can be got to ahead of its head and clear of its body. The best is furthest from
    /// the head, so a long way to go with no need to stop, or better where its tail comes by with time
    /// to shoot it, the only thing that ends it: its body's points are its tail's next seconds. A plan is
    /// kept until got to or overtaken, or the feet would dither; it names the place, and the route goes
    /// round what is in the way
    pub(crate) fn plan_eel(&mut self, w: &World, fc: &Forecast) {
        let Some(eel) = fc.eel.as_ref() else {
            self.eel_plan = None;
            self.eel_stand = None;
            self.eel_race = None;
            self.eel_ground = None;
            self.eel_ground_from = None;
            self.eel_climb = None;
            return;
        };
        let p = w.pos();
        let head = eel.head();
        let body_clear = |q: [f32; 3]| eel.body_off(q) >= EEL_BODY_KEEP;
        // Near its head things change as fast as it comes: a plan is made again as often as it can
        // be
        if let Some(plan) = self.eel_plan
            && w.f < plan.made_f + EEL_PLAN_KEPT
            && (w.f < plan.made_f + EEL_PLAN_LEAST || flat(head, p) > EEL_HEAD_SAFE)
            && (w.f < plan.made_f + EEL_PLAN_LEAST
                || (flat(plan.goal, p) > EEL_PLAN_NEAR
                    && flat(plan.goal, head) / EEL_SPEED > flat(plan.goal, p) / WALK
                    && body_clear(plan.goal)))
        {
            return;
        }
        let f = w.f;
        let stretched = eel.stretched() > EEL_STRETCHED;
        let paint = &self.paint;
        let Some(nav) = self.nav.as_mut() else {
            return;
        };
        let (ox, oz, cell, nx, nz) = (
            nav.grid.ox,
            nav.grid.oz,
            nav.grid.cell,
            nav.grid.nx,
            nav.grid.nz,
        );
        let cell_of = move |q: [f32; 3]| {
            let (ix, iz) = (((q[0] - ox) / cell) as usize, ((q[2] - oz) / cell) as usize);
            (ix < nx && iz < nz).then_some(iz * nx + ix)
        };
        let (head_times, heard) = eel_head_ground(nav, head, p);
        let head_times = alloc::sync::Arc::new(head_times);
        self.eel_ground = Some((alloc::sync::Arc::clone(&head_times), f));
        self.eel_ground_from = cell_of(head);
        // In the sea, as it starts: as the crow flies
        let head_frames = |q: [f32; 3]| {
            let by_ground = cell_of(q).map_or(f32::INFINITY, |i| head_times[i]);
            // What it has no way to, up a wall: safe well over it, in its bite's reach as the crow flies if not
            let t = if heard && (by_ground.is_finite() || q[1] > head[1] + EEL_OVER_HEAD) {
                by_ground.min(EEL_HEAD_LOOK)
            } else {
                flat(head, q) / EEL_SPEED
            };
            (t - EEL_HEAD_KEEP / EEL_SPEED).max(0.0)
        };
        // On the enemy's ink shots go ahead and what they paint is swum: slower than feet, and not the wall
        // a crawl would be, which sends a plan to the end of a pier rather than over its old trail
        let speed = |q: [f32; 3]| {
            if paint.ours(q[0], q[2], f) {
                SWIM
            } else if paint.enemy(q[0], q[2]) {
                EEL_OVER_INK
            } else {
                WALK
            }
        };
        // Its head chases the feet, toward where they are as they go (`Nav::spread_chased`), and
        // goes over its own ground, which a climb takes from it: a place is got to ahead of it by
        // as much as the later of the two says, the frames it then takes to cover what is left
        // between them, or its ground way there from where it is now
        let to_feet = head_frames(p);
        let lead_of = |q: [f32; 3], t: f32, chased: f32| {
            ((chased - EEL_HEAD_KEEP) / EEL_SPEED).max(head_frames(q) - t)
        };
        // Near it there is less to spare, and still the only thing to do is go
        let margin = EEL_PLAN_MARGIN.min(to_feet * 0.5);
        // Nor through what bites: three Chums at once took all its HP in 10 frames, its way led among them
        let chasers = &fc.chasers;
        // What the gun kills on the way before it gets to the feet is no wall: a lesser is a
        // constraint, the DPS race says
        let killed_first = |c: &Chaser| {
            w.foes.iter().find(|s| s.key() == c.key).is_some_and(|s| {
                let off = flat(c.pos, p);
                let kill = s.hp as f32 / gun::shot_damage() * gun::shot_frames()
                    / crate::rollout::share_on(s.raw.kind, off).max(0.05)
                    + EEL_GUN_UP;
                gun::reaches(p, s.pos, 0.0) && kill < (off - c.reach).max(0.0) / c.speed.max(0.01)
            })
        };
        let bitten = |q: [f32; 3], t: f32| {
            let ahead = t.min(EEL_PLAN_CHASER_FRAMES);
            chasers
                .iter()
                .any(|c| flat(c.pos, q) < c.reach + 0.5 + c.speed * ahead && !killed_first(c))
        };
        // Beside its body already, the first steps may be near it, to get away
        let allow = |q: [f32; 3], t: f32, chased: f32| {
            lead_of(q, t, chased) > margin && (t < EEL_BODY_LEAVE || body_clear(q)) && !bitten(q, t)
        };
        // Shore places end in the sea at a bite's knock, so they are gone through but not stopped at, and
        // a place not on a way round is where a run ends
        let shore: Vec<bool> = nav.shore_mask();
        let (rounds, k, width) = nav.rounds();
        let on_round = |q: [f32; 3]| {
            let (ix, iz) = (((q[0] - ox) / cell) as usize, ((q[2] - oz) / cell) as usize);
            rounds.get(iz / k * width + ix / k).copied().unwrap_or(true)
        };
        let mut places: Vec<(f32, crate::brain::EelPlan)> = Vec::new();
        // The driver's kill, frames, from so far off: its HP by the shots that land, fewer and weaker further off by the spread and the fall-off
        // (`rollout::share_on`), and the gun coming up
        let eel_kill = |off: f32| {
            eel.hp as f32 / gun::shot_damage() * gun::shot_frames()
                / (EEL_HITS * crate::rollout::share_on(KIND_EEL, off)).max(0.05)
                + EEL_GUN_UP
        };
        // Points it can be won from, and the best margin, for the log
        let mut race = (0u32, f32::MIN);
        let mut visit = |q: [f32; 3], t: f32, chased: f32| {
            // Not what lies right over the feet: the walk to it is by a long way round, and the
            // feet stop when under it
            if cell_of(q).is_none_or(|i| shore[i])
                || !body_clear(q)
                || (flat(q, p) < EEL_PLAN_NEAR + 2.0 && (q[1] - p[1]).abs() > 1.0)
            {
                return;
            }
            let lead = lead_of(q, t, chased);
            let mut score = t + lead;
            if !on_round(q) {
                score -= EEL_OFF_ROUND;
            }
            if paint.ours(q[0], q[2], f) {
                score += EEL_OWN_INK;
            }
            // A race, wherever its head is: the driver's kill from here, by its HP and the shots
            // that land, against its head's way here by its own ground, which a climb takes from
            // it. Its driver goes on along the head's own trail, in reach for all of the kill
            let kill = eel_kill(flat(eel.tail_in(t), q));
            let stand = lead - kill >= EEL_RACE_MARGIN && {
                let (tail, later) = (eel.tail_in(t), eel.tail_in(t + kill));
                eel.driver_in_reach(q, tail)
                    && eel.driver_in_reach(q, later)
                    && !eel.blocks(q, tail)
            };
            if stand {
                race.0 += 1;
                race.1 = race.1.max(lead - kill);
            }
            if stand {
                // All the more with little left of it: what ends it is worth more than a long way to run
                score += EEL_STAND_WORTH
                    + EEL_STAND_NEAR_END * (1.0 - eel.hp as f32 / EEL_FULL_HP).max(0.0);
            }
            places.push((
                score,
                crate::brain::EelPlan {
                    goal: q,
                    made_f: f,
                    lead,
                    stand,
                    frames: t,
                    from: p,
                },
            ));
        };
        nav.spread_chased(
            p,
            EEL_PLAN_FRAMES,
            true,
            &speed,
            (head, EEL_SPEED),
            &allow,
            &mut visit,
        );
        self.eel_race = Some(race);
        // A climb begun is kept while its kill is to come: up its top, or on the way up, there is
        // no step to be found, and its head's way round goes on from where it turned (steel-eel.md:
        // go up as the head nears, and shoot the tail point-blank as it passes)
        let begun = self
            .eel_climb
            .take()
            .filter(|c| c.begun(f, flat(head, p)) && flat(c.top, p) <= EEL_FOOT_REACH + 1.0);
        self.eel_climb = begun.or_else(|| {
            Self::step_stand(
                nav,
                w,
                eel,
                &head_times,
                cell_of,
                &places,
                margin,
                &body_clear,
                &eel_kill,
            )
        });
        // The best that is no corner: a corner is where a run ends with its head at the only way
        // out
        places.sort_by(|a, b| b.0.total_cmp(&a.0));
        // Whatever the plan goes for, the best stand there is goes to the sum as a candidate of its
        // own
        self.eel_stand = places
            .iter()
            .find(|(_, plan)| plan.stand)
            .map(|(_, plan)| *plan);
        // And one that stays a way out: from it the feet go on, ahead of its head and clear of its
        // body, for some way yet. The far end of a corridor is furthest from its head and has its
        // ways along the corridor, and its only way on is back past it
        let goes_on = |nav: &mut Nav, plan: &crate::brain::EelPlan| {
            let from = plan.frames;
            let mut far = 0.0f32;
            nav.spread(
                plan.goal,
                EEL_ONWARD_FRAMES,
                true,
                &speed,
                &|q, t| from + t + margin < head_frames(q) && body_clear(q) && !bitten(q, from + t),
                &mut |q, _| far = far.max(flat(q, plan.goal)),
            );
            far >= EEL_ONWARD_GOES
        };
        let open_ones: Vec<crate::brain::EelPlan> = places
            .iter()
            .take(EEL_PLACES_TRIED)
            .step_by(EEL_PLACES_STEP)
            .filter(|(_, plan)| nav.open_ways(plan.goal, EEL_OPEN_FOR) >= EEL_OPEN_WAYS)
            .map(|(_, plan)| *plan)
            .collect();
        let open = open_ones
            .iter()
            .take(EEL_ONWARD_TRIED)
            .find(|plan| goes_on(nav, plan))
            .or(open_ones.first())
            .copied();
        self.eel_plan = open.or(places.first().map(|(_, plan)| *plan));
        // No stand this side of it: back past its head and along its body to its tail, where its
        // head has the whole of its length to come back
        if stretched
            && !self.eel_plan.is_some_and(|plan| plan.stand)
            && flat(head, p) >= EEL_PASS_HEAD_AT
            && let Some(plan) = self.eel_pass(w, fc, eel)
        {
            self.eel_plan = Some(plan);
            self.eel_stand = self.eel_stand.or(Some(plan));
        }
    }

    /// A stand up a step its head does not come up, from that step's foot on its level where the
    /// feet wait for it: they go up as it nears ([`EEL_CLIMB_AT`]) and shoot its driver from beside
    /// its tail while its head goes round by the ground's own way from there, which a spread from
    /// where it turns at its speed gives
    #[allow(clippy::too_many_arguments)]
    fn step_stand(
        nav: &mut Nav,
        w: &World,
        eel: &EelNow,
        head_times: &[f32],
        cell_of: impl Fn([f32; 3]) -> Option<usize>,
        places: &[(f32, crate::brain::EelPlan)],
        margin: f32,
        body_clear: &dyn Fn([f32; 3]) -> bool,
        eel_kill: &dyn Fn(f32) -> f32,
    ) -> Option<crate::brain::EelClimb> {
        let p = w.pos();
        // Wherever the head comes to them: whether it comes up after them is the way round's to say
        let feet = places
            .iter()
            .filter(|(_, pl)| pl.lead > margin)
            .map(|(_, pl)| (pl.goal, pl.frames))
            .chain(core::iter::once((p, 0.0)));
        // Each foot with its tops: where its head is as the feet go up from it, and when, where it turns, and the tops with the frame each has
        // its kill begin
        struct Foot {
            at: [f32; 3],
            turn: [f32; 3],
            climb_from: f32,
            tops: Vec<([f32; 3], f32, f32)>,
            soonest: f32,
        }
        let cell = nav.grid.cell;
        let reach = (EEL_FOOT_REACH / cell) as i32;
        let ring = (EEL_CLIMB_AT / cell).ceil() as i32 + 1;
        let mut found: Vec<Foot> = Vec::new();
        // Why feet are left out, for the trace: no head time, the head there first, no top, its tail never by a top
        let mut left_out = [0u32; 4];
        for (at, t) in feet {
            let Some(arrives) = cell_of(at).map(|i| head_times[i]).filter(|t| t.is_finite()) else {
                left_out[0] += 1;
                continue;
            };
            if arrives - t < EEL_HEAD_KEEP / EEL_SPEED {
                left_out[1] += 1;
                continue;
            }
            let mut tops = Vec::new();
            for dz in -reach..=reach {
                for dx in -reach..=reach {
                    let (x, z) = (at[0] + dx as f32 * cell, at[2] + dz as f32 * cell);
                    if (x - at[0]).hyp(z - at[2]) > EEL_FOOT_REACH {
                        continue;
                    }
                    let Some(g) = nav.grid.ground(x, at[1] + crate::nav::JUMP_UP, z) else {
                        continue;
                    };
                    let top = [x, g, z];
                    if (EEL_STEP_LEAST..=crate::nav::JUMP_UP + 0.1).contains(&(g - at[1]))
                        && body_clear(top)
                    {
                        tops.push(top);
                    }
                }
            }
            if tops.is_empty() {
                left_out[2] += 1;
                continue;
            }
            // Its head as the feet go up: on its way to the foot, as near it as the feet let it come, on the foot's level, where it gets first
            let mut from = at;
            let mut first = f32::INFINITY;
            for dz in -ring..=ring {
                for dx in -ring..=ring {
                    let (x, z) = (at[0] + dx as f32 * cell, at[2] + dz as f32 * cell);
                    if ((x - at[0]).hyp(z - at[2]) - EEL_CLIMB_AT).abs() > cell {
                        continue;
                    }
                    let Some(g) = nav
                        .grid
                        .ground(x, at[1], z)
                        .filter(|g| (g - at[1]).abs() < EEL_STEP_LEAST * 0.5)
                    else {
                        continue;
                    };
                    if let Some(t) = cell_of([x, g, z])
                        .map(|i| head_times[i])
                        .filter(|t| *t < first)
                    {
                        first = t;
                        from = [x, g, z];
                    }
                }
            }
            // Got to late, they go up at once, with its head no nearer than it is kept; and once it
            // is there and no sooner: the way round is reckoned from there, and from a ramp still
            // above the foot's level it turns back up it
            let climb_from = (arrives - EEL_CLIMB_AT / EEL_SPEED)
                .max(t)
                .max(if first.is_finite() { first } else { 0.0 });
            // It does not turn as the feet go up: it goes on toward them on its level for a while first, and its way round starts where it turns,
            // its tail coming on after it toward there
            let turn = Self::eel_turn(nav, from, at);
            let mut timed = Vec::new();
            let mut soonest = f32::INFINITY;
            for top in tops {
                let climb = crate::nav::up_cost(top[1] - at[1]) + flat(top, at) / WALK;
                // The first frame from the feet's getting up there that its driver is in reach of the top, and for as much of the kill as a pass
                // up a step gives at the least: its tail goes on as it is shot
                let Some((shoot_at, kill)) = (0..=EEL_STEP_WAITS)
                    .map(|k| climb_from + climb + k as f32 * EEL_STEP_WAIT_EVERY)
                    .find_map(|at_f| {
                        let tail = eel.tail_toward(at_f, turn);
                        let kill = eel_kill(flat(tail, top)).min(EEL_STEP_SHOOTS);
                        (eel.driver_in_reach(top, tail)
                            && eel.driver_in_reach(top, eel.tail_toward(at_f + kill, turn))
                            && !eel.blocks(top, tail))
                        .then_some((at_f, kill))
                    })
                else {
                    continue;
                };
                soonest = soonest.min(shoot_at + kill);
                timed.push((top, climb, shoot_at));
            }
            if timed.is_empty() {
                left_out[3] += 1;
            } else {
                found.push(Foot {
                    at,
                    turn,
                    climb_from,
                    tops: timed,
                    soonest,
                });
            }
        }
        found.sort_by(|a, b| a.soonest.total_cmp(&b.soonest));
        let mut best: Option<crate::brain::EelClimb> = None;
        for foot in found.iter().take(EEL_FEET_TRIED) {
            let mut times = alloc::vec![f32::INFINITY; head_times.len()];
            // On ramps alone 144-line checks were lost by near ties with the times at the climb's
            // top and along the step the same
            nav.spread_on_ramps(
                foot.turn,
                EEL_HEAD_LOOK,
                &|_| crate::nav::DROP,
                &|_| EEL_SPEED,
                &mut |q, t| {
                    if let Some(i) = cell_of(q) {
                        times[i] = times[i].min(t + EEL_TURN_FRAMES);
                    }
                },
            );
            for &(top, climb, shoot_at) in &foot.tops {
                let round = cell_of(top)
                    .map_or(f32::INFINITY, |i| times[i])
                    .min(EEL_HEAD_LOOK);
                let kill = eel_kill(flat(eel.tail_toward(shoot_at, foot.turn), top));
                // What of the kill the pass gives, from its tail's coming by to its head's coming
                // round: its HP stays down for the next
                let shoots =
                    (foot.climb_from + round - EEL_HEAD_KEEP / EEL_SPEED - shoot_at).min(kill);
                let done = shoot_at + shoots;
                let better = |b: &crate::brain::EelClimb| {
                    let (mine, theirs) = (shoots / kill, b.shoots / b.kill);
                    mine > theirs + 0.05 || (mine > theirs - 0.05 && done < b.done)
                };
                if shoots > 0.0 && best.as_ref().is_none_or(better) {
                    best = Some(crate::brain::EelClimb {
                        top,
                        foot: foot.at,
                        turn: foot.turn,
                        made_f: w.f,
                        climb_from: foot.climb_from,
                        climb,
                        shoot_at,
                        kill,
                        shoots,
                        done,
                        round: None,
                    });
                }
            }
            if let Some(b) = best.as_mut().filter(|b| b.foot == foot.at) {
                b.round = Some(alloc::sync::Arc::new(times));
            }
        }
        best
    }

    /// Where an Eel's head turns to go round once the feet are up a step: from where it is then, on toward the step's foot on its own level by
    /// as much as it goes on ([`EEL_TURN_GOES`]), no further than the foot, nor off its level
    fn eel_turn(nav: &Nav, from: [f32; 3], foot: [f32; 3]) -> [f32; 3] {
        const STEP: f32 = 0.5;
        let goes = flat(from, foot).min(EEL_TURN_GOES);
        let dir = toward(from, foot);
        let mut turn = from;
        let mut along = STEP;
        while along <= goes + 0.01 {
            let (x, z) = (from[0] + dir[0] * along, from[2] + dir[1] * along);
            match nav
                .grid
                .ground(x, foot[1], z)
                .filter(|g| (g - foot[1]).abs() < EEL_STEP_LEAST * 0.5)
            {
                Some(g) => turn = [x, g, z],
                None => break,
            }
            along += STEP;
        }
        turn
    }

    /// A way to a place its tail comes in reach of, walked in the mind with its head coming after the feet all the way:
    /// it turns toward them only as fast as it goes, so a swim can pass it at some distance, where a place it could
    /// get to first is no place to stop
    fn eel_pass(
        &mut self,
        w: &World,
        fc: &Forecast,
        eel: &EelNow,
    ) -> Option<crate::brain::EelPlan> {
        let (f, p) = (w.f, w.pos());
        let paint = &self.paint;
        let nav = self.nav.as_mut()?;
        // Bare ground goes by the thunder step, the gun being free for it
        let bare = if w.me.ink > crate::brain::THUNDER_RUN_INK {
            crate::brain::THUNDER_WALK
        } else {
            WALK
        };
        let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => EEL_OVER_INK,
            Owner::Neither => bare,
        };
        let chasers = &fc.chasers;
        let head_now = eel.head();
        let near_body = |q: [f32; 3]| eel.body_off(q) < EEL_BODY_KEEP;
        let risk = |q: [f32; 3], t: f32| {
            let ahead = t.min(EEL_PLAN_CHASER_FRAMES);
            let bitten = chasers
                .iter()
                .any(|c| flat(c.pos, q) < c.reach + 0.5 + c.speed * ahead);
            if near_body(q) || flat(q, head_now) < EEL_PASS_WIDE {
                EEL_PASS_BODY
            } else if bitten {
                EEL_PASS_BITTEN
            } else {
                0.0
            }
        };
        // The race as for a stand: its driver in reach for all of its kill, the head coming back from half its body away at its walk
        let done = |q: [f32; 3], t: f32| {
            let tail = eel.tail_in(t);
            let kill = eel.hp as f32 / gun::shot_damage() * gun::shot_frames()
                / (EEL_HITS * crate::rollout::share_on(KIND_EEL, flat(tail, q))).max(0.05)
                + EEL_GUN_UP;
            let later = eel.tail_in(t + kill.min(EEL_PASS_FIRE));
            eel.driver_in_reach(q, tail)
                && eel.driver_in_reach(q, later)
                && flat(q, head_now) >= EEL_PASS_ENDS_OFF
                && !near_body(q)
                && !eel.blocks(q, tail)
        };
        let (path, _) = nav.route(p, f, EEL_PASS_FRAMES, &speed, &risk, &done, &|_| 0.0)?;
        // Its head after the feet, a step at a time
        let mut head = eel.head();
        let mut from = p;
        let mut way = 0.0;
        for q in &path {
            let frames = flat(from, *q) / speed(*q).max(0.01);
            way += frames;
            let to = toward(head, *q);
            head = [
                head[0] + to[0] * EEL_SPEED * frames,
                head[1],
                head[2] + to[1] * EEL_SPEED * frames,
            ];
            if flat(head, *q) < EEL_PASS_KEEP {
                return None;
            }
            from = *q;
        }
        let goal = *path.last()?;
        let lead = (flat(head, goal) - danger::EEL_HEAD_RADIUS) / EEL_SPEED;
        // A pass is worth it for part of the kill too
        (lead >= EEL_PASS_LEAD).then_some(crate::brain::EelPlan {
            goal,
            made_f: f,
            lead,
            stand: true,
            frames: way,
            from: p,
        })
    }

    /// A Scrapper, as a player does: shoot its front until it stops, then go round behind it and shoot
    /// the driver at its rear, not the armour. Never near its middle
    fn scrapper(&self, w: &World, out: &mut Vec<Proposal>) {
        let Some(s) = w.nearest(|s| s.raw.kind == KIND_SCRAPPER && s.dist < 30.0) else {
            return;
        };
        if w.me.ink < INK_FLOOR * 2.0 {
            return;
        }
        let beh = s.raw.behaviour_state;
        let p = w.pos();
        let d = flat(s.pos, p);
        let f = unit2([s.raw.forward[0], s.raw.forward[2]]);
        if beh == SCRAPPER_DOWNED {
            let rear = [
                s.pos[0] - f[0] * SCRAPPER_REAR,
                s.pos[1] + SCRAPPER_DRIVER,
                s.pos[2] - f[1] * SCRAPPER_REAR,
            ];
            let mut i = Proposal::new(
                Layer::Window,
                1.8,
                "scrapper_rear",
                format!("hp {:?} at {d:.1}", s.raw.hp),
            );
            let behind = toward(s.pos, p);
            let cos = behind[0] * -f[0] + behind[1] * -f[1];
            // Behind it as planned; if the ground allows none it is no reason to stand here
            let Some(plan) = self.rear_plan.filter(|r| r.key == s.key()) else {
                return;
            };
            i.feet = if cos < 0.75 || !(3.0..=SCRAPPER_BEHIND + 3.0).contains(&d) {
                // Up a ledge or round a wall the look ahead goes the map's way there, at its time:
                // a straight line stops at the wall's foot
                i.by_map = Some(crate::brain::way_left(
                    plan.frames,
                    w.f.saturating_sub(plan.made_f) as f32,
                    plan.from,
                    plan.stand,
                    p,
                ));
                Feet::To(plan.stand, 1.0)
            } else {
                Feet::Stay
            };
            // Its shot all the way round, held till the feet are behind it: the look ahead counts
            // the kill the way round is for, which otherwise lost to a place From behind it kills;
            // from anywhere else one hit keeps it down another 240 frames (`scrapper_down_left`),
            // so a single tap before that runs out, the aim's turn and the shot's way allowed for,
            // and no ink spent besides
            let mut shot = Shot::at(GunClass::Window, s, rear, 0.8);
            shot.hold_fire = cos < SCRAPPER_REAR_HITS
                && self.scrapper_down_left(w, s) > SCRAPPER_DOWN_FRAMES - SCRAPPER_TAP_AT;
            // Its window and its back are what the look ahead weighs the way round by: shots tell
            // from behind it and till it gets up, so the walk there has its kill at its end Each
            // shot that lands on it keeps it down another 240 frames: it gets up 240 frames after
            // the later of its going down and its last hit
            shot.window = Some((0.0, self.scrapper_down_left(w, s)));
            shot.back = Some((s.pos, [-f[0], -f[1]]));
            i.shot = Some(shot);
            i.look = Some(rear);
            out.push(i);
            return;
        }
        // Stopped by a shot, it stands for over 2 s, and its armour falls only then: 17 shots break
        // it and open its rear, and it is whole again when it moves on. So a stand and all the
        // shots there are A stop is worth the window it opens only as far as the window is used:
        // its rear, which will face away from the feet, got round to and its driver killed before
        // it rises; else only the time it buys (a stop with no time left to get round and kill it
        // is ink wasted)
        let round = (d.max(REAR_ROUND_LEAST) * REAR_ROUND_ARC)
            / if self.paint.ours(p[0], p[2], w.f) {
                SWIM
            } else {
                WALK
            };
        let driver_frames = s.raw.hp[0].max(0) as f32 / gun::shot_damage() * gun::shot_frames()
            / SCRAPPER_HITS
            + SCRAPPER_GUN_UP;
        // And a stop out here, when the plan brings it home to be killed by the basket, is not
        // where its window is used
        let led_home = self
            .schedule
            .tasks
            .contains(&crate::schedule::Task::Lure(s.key()))
            && w.basket
                .is_some_and(|b| flat(s.pos, b) > crate::schedule::LURE_STOPS);
        // Brought home, it is not stopped or downed out here: only the shot that stops it as it is
        // about to touch the feet, which is all it costs
        if led_home && (beh == SCRAPPER_STOPPED || d > crate::danger::SCRAPPER_STOP_AT) {
            return;
        }
        // The window lasts while shots keep landing: each keeps it down another 240 frames (`scrapper_down_left`), so the way round is no limit
        // as long as the gun stays on it on the way, at a walk firing, a shot every few frames
        let round = round.min(SCRAPPER_DOWN_FRAMES - driver_frames).max(0.0);
        let stop_use = if round + driver_frames <= SCRAPPER_DOWN_FRAMES && !led_home {
            1.0
        } else {
            SCRAPPER_STOP_BUYS
        };
        if beh == SCRAPPER_STOPPED {
            let mut i = Proposal::new(
                Layer::Window,
                1.6,
                "scrapper_front",
                format!("hp {:?} at {d:.1}", s.raw.hp),
            );
            let point = [s.pos[0], s.pos[1] + SCRAPPER_ARMOUR, s.pos[2]];
            let mut shot = Shot::at(GunClass::Window, s, point, 1.2);
            shot.worth_share = stop_use;
            // Its front follows the feet until it goes down: shots tell, for the window they open, from the side of the place where its rear will
            // then have ground behind it, and from nowhere else (`plan_front`)
            if let Some(q) = self.front_stand {
                shot.back = Some((s.pos, toward(s.pos, q)));
            }
            i.shot = Some(shot);
            i.feet = if let Some(q) = self.front_stand {
                Feet::To(q, 0.8)
            } else if d > gun::full_damage() {
                Feet::To(s.pos, gun::full_damage())
            } else {
                Feet::Stay
            };
            out.push(i);
            return;
        }
        // Coming: stop it from the front, at a distance
        if d > gun::full_damage() + 6.0 {
            return;
        }
        let mut i = Proposal::new(
            Layer::Work,
            1.1,
            "scrapper_front",
            format!("hp {:?} at {d:.1}", s.raw.hp),
        );
        let point = [s.pos[0], s.pos[1] + SCRAPPER_ARMOUR, s.pos[2]];
        let mut shot = Shot::at(GunClass::Threat, s, point, 1.2);
        shot.worth_share = stop_use;
        i.shot = Some(shot);
        // Waited for where the feet are: a shot stops it the moment it lands, however near, so
        // nothing is gained by backing
        if d > gun::full_damage() {
            i.feet = Feet::To(s.pos, gun::full_damage());
        }
        out.push(i);
    }

    /// Frames a downed Scrapper stays down from now: 240 from the later of its going down and the last hit on it
    pub(crate) fn scrapper_down_left(&self, w: &World, s: &crate::world::Foe) -> f32 {
        let down_at = w.f.saturating_sub(s.raw.state_time.max(0.0) as u64);
        let last = self
            .fire_logs
            .get(&s.key())
            .map_or(down_at, |l| l.hit_f.max(down_at));
        (SCRAPPER_DOWN_FRAMES - w.f.saturating_sub(last) as f32).max(SCRAPPER_DOWN_MORE)
    }

    /// Where an egg is to be got: where it lies, or under it on the ground as it comes down
    pub(crate) fn egg_at(&self, e: &gameplay_data::state::Entity) -> [f32; 3] {
        let lying = e.state == gameplay_data::state::EGG_WAIT;
        if lying {
            return e.position;
        }
        // Coming down over a Fish Stick's top it lands on that, which is no part of the map's
        // ground: put on the floor under it, it was got from there by every move of the look while
        // it fell
        if let Some(axis) = self.pillars.iter().find(|a| {
            flat(**a, e.position) < PILLAR_ON_TOP && e.position[1] >= a[1] + PILLAR_TOP - 0.6
        }) {
            return [
                e.position[0],
                axis[1] + PILLAR_TOP + EGG_OVER_TOP,
                e.position[2],
            ];
        }
        self.on_ground(e.position, e.position[1] - 1.0)
    }

    /// A place at the height of the ground under it
    pub(crate) fn on_ground(&self, q: [f32; 3], feet_y: f32) -> [f32; 3] {
        let y = self
            .nav
            .as_ref()
            .and_then(|n| n.grid.ground(q[0], feet_y + 1.0, q[2]))
            .unwrap_or(feet_y);
        [q[0], y, q[2]]
    }

    /// A Slammin' Lid: step just inside its light to bring it down, step out, and shoot the small
    /// Salmonid on top while it recovers. Its fall crushes what is under it. What stands under it raised
    /// is not shot at: the light stops ink
    fn lid(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let Some(s) = w.nearest(|s| s.raw.kind == KIND_LID) else {
            return;
        };
        let beh = s.raw.behaviour_state;
        let p = w.pos();
        let d = flat(s.pos, p);
        if beh == LID_LANDED {
            let mut i = Proposal::new(
                Layer::Window,
                1.9,
                "lid_head",
                format!("hp {} at {d:.1}", s.hp),
            );
            let head = s
                .aim_weak()
                .unwrap_or([s.pos[0], s.pos[1] + LID_HEAD_UP, s.pos[2]]);
            let mut shot = Shot::at(GunClass::Window, s, head, 0.9);
            shot.vel = [0.0; 3];
            shot.rim = Some(Rim {
                centre: s.pos,
                radius: LID_RIM,
                top: s.pos[1] + LID_RIM_UP,
            });
            shot.patience = LID_PATIENCE;
            shot.window = Some((0.0, (LID_DOWN_FRAMES - s.raw.state_time).max(0.0)));
            i.shot = Some(shot);
            i.look = Some(head);
            self.lid_feet(w, fc, s, s.pos, head, Some(shot), &mut i);
            out.push(i);
            return;
        }
        // Coming down: its 100 frames are only as good as the feet's place when it lands, so that is where they go now
        if matches!(beh, LID_CHARGE | LID_FALL) {
            let ground = self
                .nav
                .as_ref()
                .and_then(|n| n.grid.ground(s.pos[0], s.pos[1], s.pos[2]))
                .unwrap_or(p[1]);
            let lands = [s.pos[0], ground + LID_LANDED_UP, s.pos[2]];
            let head = [lands[0], lands[1] + LID_HEAD_UP, lands[2]];
            let mut i = Proposal::new(Layer::Window, 1.8, "lid_ready", format!("at {d:.1}"));
            // The aim is where its head will be before it is there, the same aim as then, a lob if
            // it takes one, and the shots are on their way as it lands: its 100 frames take 14 hits
            // at one each 6, and a first hit a median of 23 frames in left it one or two short
            let down_in = if beh == LID_CHARGE {
                (LID_CHARGE_FRAMES - s.raw.state_time).max(0.0) + LID_FALL_FRAMES
            } else {
                (LID_FALL_FRAMES - s.raw.state_time).max(0.0)
            };
            let mut shot = Shot::at(GunClass::Window, s, head, 0.9);
            shot.vel = [0.0; 3];
            shot.rim = Some(Rim {
                centre: lands,
                radius: LID_RIM,
                top: lands[1] + LID_RIM_UP,
            });
            shot.patience = LID_PATIENCE;
            shot.hold_fire = down_in > gun::flight_frames(dist(p, head));
            shot.window = Some((down_in, down_in + LID_DOWN_FRAMES));
            i.shot = Some(shot);
            i.look = Some(head);
            self.lid_feet(w, fc, s, lands, head, None, &mut i);
            // Its top is no place to be under it
            if matches!(i.feet, Feet::Climb(_)) {
                i.feet = Feet::Stay;
            }
            i.swim = w.me.under_feet == 0;
            out.push(i);
            return;
        }
        // Carried up on it from where its head was shot: off, whatever it does next, there is
        // nothing to do up here
        if p[1] > s.pos[1] && d < LID_RIDE {
            let mut i = Proposal::new(Layer::Work, 2.0, "lid_off", format!("at {d:.1}"));
            i.feet = Feet::Climb(toward(s.pos, p));
            out.push(i);
            return;
        }
        // It stops 14 off and waits: it is three eggs, so the feet go to it. Unless the plan is to have it come home by itself, on
        // its way there as long as the feet keep off it
        if !matches!(beh, LID_PATH | LID_LINEAR | LID_STANDBY_START | LID_STANDBY)
            || d > LID_SEEK
            || w.me.ink < INK_LOW
            || (beh == LID_PATH
                && self
                    .schedule
                    .tasks
                    .contains(&crate::schedule::Task::Lure(s.key())))
        {
            return;
        }
        // Its fall crushes what is under it, and all the more worth it with anything big there
        let under = w
            .foes
            .iter()
            .filter(|o| o.alive() && o.raw.kind != KIND_LID && flat(o.pos, s.pos) < LID_FALL_RADIUS)
            .count();
        let mut i = Proposal::new(
            Layer::Work,
            1.3 + 0.1 * under.min(3) as f32,
            "lid_lure",
            format!("at {d:.1}, {under} under it"),
        );
        // The way in is on the level it will land on: that is where its head can be shot from after
        let level = self
            .nav
            .as_ref()
            .and_then(|n| n.grid.ground(s.pos[0], s.pos[1], s.pos[2]))
            .unwrap_or(p[1]);
        let spot = self.lid_place(w, fc, s.pos, level + LID_HEAD_UP, LID_FALL_RADIUS - 0.8);
        i.feet = match spot {
            Some(q) if d > LID_FALL_RADIUS - 0.4 || flat(q, p) > 1.5 => Feet::To(q, 0.5),
            None if d > LID_FALL_RADIUS - 0.4 => {
                let from = toward(s.pos, p);
                Feet::To(
                    self.on_ground(
                        [
                            s.pos[0] + from[0] * (LID_FALL_RADIUS - 0.8),
                            p[1],
                            s.pos[2] + from[1] * (LID_FALL_RADIUS - 0.8),
                        ],
                        p[1],
                    ),
                    0.5,
                )
            }
            _ => Feet::Stay,
        };
        i.look = Some(s.pos);
        out.push(i);
    }

    /// Where the feet go for a Lid's head, its middle `lid` and head where they will be when it is down: whichever gets
    /// the shots on soonest of here, a place from where a straight shot clears the rim, a place from where a lob does
    /// (further off), and on top of it, a jump, shooting from its lid, and off when it rises.
    /// With the shot in hand, five shots with nothing lost from here make here no such place
    #[allow(clippy::too_many_arguments)]
    fn lid_feet(
        &self,
        w: &World,
        fc: &Forecast,
        s: &Foe,
        lid: [f32; 3],
        head: [f32; 3],
        shot: Option<Shot>,
        i: &mut Proposal,
    ) {
        let p = w.pos();
        let on_top = p[1] >= lid[1] + LID_ON_TOP && flat(lid, p) < LID_RIM + 0.3;
        if on_top {
            i.feet = Feet::Stay;
            return;
        }
        let rim = Rim {
            centre: lid,
            radius: LID_RIM,
            top: lid[1] + LID_RIM_UP,
        };
        let blocked = self
            .fire_logs
            .get(&s.key())
            .is_some_and(|log| log.blocked(p, w.f));
        let speed_to = |q: [f32; 3]| {
            let v = if self.paint.ours(q[0], q[2], w.f) {
                SWIM
            } else {
                WALK
            };
            flat(q, p) / v
        };
        let here_does = !blocked && self.head_shot_from(w, p, head, &rim).is_some();
        if here_does && (shot.is_some() || flat(lid, p) >= LID_FALL_RADIUS) {
            i.feet = Feet::Stay;
            return;
        }
        let mut best: Option<(f32, Feet)> = None;
        if let Some(nav) = self.nav.as_ref() {
            for r in [LID_SHOOT_FROM, LID_SHOOT_FROM - 0.8, LID_SHOOT_FROM + 0.8] {
                for k in 0..16 {
                    let a = k as f32 * core::f32::consts::FRAC_PI_8;
                    let (x, z) = (lid[0] + a.cos() * r, lid[2] + a.sin() * r);
                    let Some(y) = nav.grid.ground(x, head[1], z) else {
                        continue;
                    };
                    let q = [x, y, z];
                    if nav.is_shore(x, z)
                        || !nav.reachable(q)
                        || (blocked && flat(q, p) <= gun::ANOTHER_PLACE + 0.5)
                        || self.head_shot_from(w, q, head, &rim).is_none()
                    {
                        continue;
                    }
                    let frames = speed_to(q);
                    let cost = frames + self.crowd_cost(w, fc, q, frames);
                    if best.as_ref().is_none_or(|(b, _)| cost < *b) {
                        best = Some((cost, Feet::To(q, 0.4)));
                    }
                }
            }
        }
        // On top: the walk to its rim and a jump, where one reaches
        let under = lid[1] + LID_RIM_UP - p[1];
        if shot.is_some() && under <= LID_JUMP_UNDER {
            let frames = (flat(lid, p) - LID_RIM).max(0.0) / WALK + LID_JUMP_FRAMES;
            let cost = frames + self.crowd_cost(w, fc, lid, frames);
            if best.as_ref().is_none_or(|(b, _)| cost < *b) {
                best = Some((cost, Feet::Climb(toward(p, lid))));
                i.jump = flat(lid, p) <= LID_JUMP_FROM;
            }
        }
        match best {
            Some((_, feet)) => {
                if !matches!(feet, Feet::Climb(_)) {
                    i.jump = false;
                }
                i.feet = feet;
            }
            None => i.feet = Feet::Stay,
        }
        i.swim = w.me.under_feet == 0 && !i.jump;
    }

    /// The pitch of a shot from feet at a place that gets to a Lid's head, straight over its rim or coming down on it;
    /// a straight one past what stays straight falls short of the rim's line, so only a lob from there
    fn head_shot_from(&self, w: &World, feet: [f32; 3], head: [f32; 3], rim: &Rim) -> Option<f32> {
        let forward = w.view.map_or([1.0, 0.0], |v| v.forward_flat());
        let solution = gun::solve(feet, forward, head);
        let nav = self.nav.as_ref()?;
        if solution.in_reach
            && flat(feet, head) <= gun::straight()
            && rim.clears(solution.muzzle, head)
            && nav.grid.clear_line(solution.muzzle, head)
        {
            return Some(solution.pitch);
        }
        crate::brain::lob_over(nav, &solution, head, LID_HEAD_HIT, Some(rim))
    }

    /// The place at some distance from a Lid, on the level of its head, for bringing it down: see [`Brain::crowd_cost`]
    fn lid_place(
        &self,
        w: &World,
        fc: &Forecast,
        lid: [f32; 3],
        head_y: f32,
        r: f32,
    ) -> Option<[f32; 3]> {
        let me = w.pos();
        let nav = self.nav.as_ref()?;
        let mut best: Option<(f32, [f32; 3])> = None;
        for k in 0..16 {
            let a = k as f32 * core::f32::consts::FRAC_PI_8;
            let (x, z) = (lid[0] + a.cos() * r, lid[2] + a.sin() * r);
            let Some(y) = nav.grid.ground(x, head_y, z) else {
                continue;
            };
            let q = [x, y, z];
            if nav.is_shore(x, z) || !nav.reachable(q) {
                continue;
            }
            let frames = flat(q, me) / WALK;
            let cost = frames + self.crowd_cost(w, fc, q, frames);
            if best.is_none_or(|(b, _)| cost < b) {
                best = Some((cost, q));
            }
        }
        best.map(|(_, q)| q)
    }

    /// A Steelhead: a few shots at the bomb on its head blow it up there, which kills it. It is kept
    /// within reach while it walks, so that its bomb's 85 frames are enough
    fn steelhead(&self, w: &World, out: &mut Vec<Proposal>) {
        let Some(s) = w.nearest(|s| s.raw.kind == KIND_STEELHEAD && s.dist < 40.0) else {
            return;
        };
        let p = w.pos();
        let d = flat(s.pos, p);
        let shooting = matches!(s.raw.behaviour_state, 5 | 6);
        let st = if s.raw.state_time.is_finite() {
            s.raw.state_time
        } else {
            0.0
        };
        // Its cycle is fixed: it walks, then 78 frames of wind-up in which it is plain what comes,
        // then 86 with the bomb on its head, which takes 9 shots of 54 frames, then the throw
        let bomb_out = shooting && s.raw.flags & 1 != 0;
        let winding = shooting && !bomb_out && st < STEEL_BOMB_AT;
        let mut i = Proposal::new(
            Layer::Work,
            1.0,
            "steelhead",
            format!("{} at {d:.1}, {st:.0} into {}", s.hp, s.raw.behaviour_state),
        );
        // What takes the shots is the weak point on the bomb it holds, not the actor the bomb
        // becomes once thrown. Before it shows, where it will come up: over its head on the side of
        // the feet
        let to_me = toward(s.pos, p);
        let up_there = [
            s.pos[0] + to_me[0] * STEEL_WEAK_OFF,
            s.pos[1] + STEEL_WEAK_UP,
            s.pos[2] + to_me[1] * STEEL_WEAK_OFF,
        ];
        let held = if bomb_out && st >= STEEL_WEAK_SETTLED {
            s.aim_weak().unwrap_or(up_there)
        } else {
            up_there
        };
        let stand = self
            .steel_stand
            .filter(|r| r.key == s.key())
            .map(|r| r.stand);
        i.feet = match stand {
            Some(q) if flat(q, p) > STAND_NEAR => Feet::To(q, STAND_ARRIVE),
            Some(_) => Feet::Stay,
            None if d > STEELHEAD_NEAR => Feet::To(s.pos, STEELHEAD_NEAR),
            None => Feet::None,
        };
        // It comes after the feet as long as they keep off: with the plan to bring it home it is not gone to until it turns (a lure
        // that stands too near sets off its throw)
        if !shooting
            && self
                .schedule
                .tasks
                .contains(&crate::schedule::Task::Lure(s.key()))
        {
            i.feet = Feet::None;
        }
        // The aim is there before it comes up, and the shots go as it comes (as its head comes up, or a little
        // before): a stand that started on the wind-up has nothing else to do
        i.look = Some(held);
        if bomb_out || (winding && st >= STEEL_READY_FROM) {
            i.layer = Layer::Window;
            i.value = 2.2;
            i.name = "steelhead_bomb";
            i.shot = Some(Shot {
                class: GunClass::Window,
                point: held,
                vel: [0.0; 3],
                radius: 1.0,
                foe: Some(s.key()),
                kill_frames: s.hp as f32 / gun::shot_damage() * gun::shot_frames(),
                free: false,
                rim: None,
                patience: STEEL_PATIENCE,
                hold_fire: !bomb_out && st < STEEL_FIRE_FROM,
                window: Some((
                    (STEEL_WEAK_SETTLED - st).max(0.0),
                    (STEEL_THROWN_AT - st).max(0.0),
                )),
                back: None,
                worth_share: 1.0,
                bomb: false,
                throw: None,
                tail_toward: None,
            });
            // In reach of where it will be the feet are where they go: its 9 hits take all of that
            // time, and a swim has no shot. Reach by the line, from the muzzle to where the bomb is
            let along = flat(up_there, p).hyp(up_there[1] - p[1] - gun::MUZZLE_UP);
            if (STEEL_HITS_FROM..=STEEL_HITS_TO).contains(&along) {
                i.feet = Feet::Stay;
            }
        } else if i.feet == Feet::Stay
            && w.me.ink > PAINT_KEEPS
            && let Some(q) = self.ground_to_paint(w)
        {
            // Waiting at its stand: the ground round about made ours
            i.shot = Some(Shot::paint(GunClass::Paint, q));
            i.look = Some(q);
        }
        out.push(i);
    }

    /// A Drizzler: stand far enough off beforehand for its rain bomb to come a long way, and shoot the
    /// bomb when it is in reach, from the line through it: it goes back and kills what sent it
    fn drizzler(&self, w: &World, out: &mut Vec<Proposal>) {
        let p = w.pos();
        let bomb = w
            .attacks
            .iter()
            .filter(|a| {
                a.kind == ATTACK_RAIN_BOMB && matches!(a.state, 1 | 2) && finite(a.position)
            })
            .min_by(|a, b| dist(a.position, p).total_cmp(&dist(b.position, p)));
        if let Some(a) = bomb {
            let d = dist(a.position, p);
            if d <= RAIN_WATCHED && w.me.ink >= INK_FLOOR * 2.0 {
                let mut i = Proposal::new(Layer::Window, 1.7, "rain_bomb", format!("at {d:.1}"));
                let mut shot = Shot::paint(GunClass::Window, a.position);
                shot.free = false;
                shot.radius = 1.2;
                shot.kill_frames = RAIN_SHOTS;
                shot.vel = if finite(a.a) {
                    let speed = if a.state == 1 { RAIN_FAST } else { RAIN_SLOW };
                    [a.a[0] * speed, 0.0, a.a[2] * speed]
                } else {
                    [0.0; 3]
                };
                i.look = Some(a.position);
                // It hangs in the air: out at its speed, then its last 3 units at 0.03 a frame, a
                // window of some 100 frames that a shot's first hit does not have to take the first
                // of. So the feet get into line while it hangs, and the shots go just before that
                // runs out, with the feet in line, or earlier if they will not make it
                let hangs_for = if a.state == 1 {
                    (RAIN_FAST_FRAMES - a.state_time).max(0.0) + RAIN_SLOW_FOR / RAIN_SLOW
                } else {
                    ((RAIN_SLOW_FOR - a.r).max(0.0)) / RAIN_SLOW
                };
                let hang = if a.state == 1 && finite(a.a) && finite(a.b) {
                    [
                        a.b[0] + a.a[0] * RAIN_HANGS_AT,
                        a.position[1],
                        a.b[2] + a.a[2] * RAIN_HANGS_AT,
                    ]
                } else {
                    a.position
                };
                // Where it goes back is read once, as it turns: along the line on the ground from
                // the feet through it. Within 0.17 rad of a Drizzler it flies to its launcher's
                // height and hits, any Drizzler, open or not; else it goes down at 25 degrees and
                // bursts where that meets the ground. So the feet are on that line on its far side,
                // off its cloud, in reach
                let drizzler = w
                    .nearest(|s| s.raw.kind == KIND_DRIZZLER)
                    .map(|s| s.pos)
                    .or(finite(a.b).then_some(a.b));
                let stand = drizzler.map(|t| {
                    let to = toward(hang, t);
                    // A gun with less reach than the least distance goes as far as it reaches
                    let reach = gun::reach() - 1.0;
                    let far = flat(hang, p).clamp(RAIN_OFF_LEAST.min(reach), reach);
                    (
                        [hang[0] - to[0] * far, p[1], hang[2] - to[1] * far],
                        far * RAIN_LINE,
                    )
                });
                let off_line = stand.map_or(0.0, |(q, near)| (flat(p, q) - near).max(0.0));
                let speed = if w.me.under_feet == 0 { SWIM } else { WALK };
                let time_needed = RAIN_SHOTS + RAIN_SHOTS_SPARE;
                let fire = off_line <= 0.0
                    || hangs_for <= time_needed
                    || off_line / speed + time_needed >= hangs_for;
                if fire && d <= gun::reach() + RAIN_FIRES_PAST {
                    i.shot = Some(shot);
                }
                // The line is a place to get to, and the way there a way like any other: what would
                // bite on it is met with the gun as the feet go, in the look and the drive alike
                if let Some((q, near)) = stand
                    && off_line > 0.0
                    && self
                        .nav
                        .as_ref()
                        .is_none_or(|n| n.dry_ahead(p, toward(p, q), 1.5))
                {
                    // A stand off the land, on the shore or past it, has no way to it the map
                    // finds, and the feet would stand where they are with the gun silent: toward it
                    // as a stick's way
                    let ground = self.on_ground(q, p[1]);
                    i.feet = if self
                        .nav
                        .as_ref()
                        .is_none_or(|n| n.dry_at(ground) && n.reachable(ground))
                    {
                        Feet::To(q, near)
                    } else {
                        Feet::Dir(toward(p, q))
                    };
                    i.swim = w.me.under_feet == 0 && !(fire && d <= gun::reach() + RAIN_FIRES_PAST);
                } else {
                    i.feet = Feet::Stay;
                }
                // What it takes down with it is what it is worth
                i.worth = w
                    .nearest(|s| s.raw.kind == KIND_DRIZZLER)
                    .map_or(0.0, |s| crate::schedule::kill_worth(s, w));
                out.push(i);
                return;
            }
        }
        let Some(s) = w.nearest(|s| {
            s.raw.kind == KIND_DRIZZLER
                && matches!(
                    s.raw.behaviour_state,
                    DRIZZLER_LANDED | DRIZZLER_WAIT | DRIZZLER_SHOT
                )
                && s.dist < DRIZZLER_STAND + 7.0
        }) else {
            return;
        };
        let d = flat(s.pos, p);
        let mut i = Proposal::new(Layer::Work, 0.85, "drizzler_away", format!("at {d:.1}"));
        let inside = s.weak(0).unwrap_or([s.pos[0], s.pos[1] + 1.0, s.pos[2]]);
        if let Some(q) = self.stands.get("drizzler").copied()
            && (d < DRIZZLER_STAND || flat(q, p) > 1.5)
        {
            i.feet = Feet::To(q, 1.0);
        } else if d < DRIZZLER_STAND {
            let from = toward(s.pos, p);
            let spot = [
                s.pos[0] + from[0] * DRIZZLER_STAND,
                p[1],
                s.pos[2] + from[1] * DRIZZLER_STAND,
            ];
            i.feet = Feet::To(self.on_ground(spot, p[1]), 1.5);
        }
        i.look = Some(inside);
        // Waiting for what it sends, the ground round about is made ours
        if i.feet == Feet::None
            && w.me.ink > PAINT_KEEPS
            && let Some(q) = self.ground_to_paint(w)
        {
            i.shot = Some(Shot::paint(GunClass::Paint, q));
            i.look = Some(q);
            i.feet = Feet::Stay;
        }
        out.push(i);
    }

    /// A Flyfish: a bomb into each launcher, from a stand well off and not at the shore. Its
    /// launchers come down a while into its Shot and stay low until it ends; out of it they are out
    /// of a bomb's reach, so that time goes to the tank
    fn flyfish(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let Some(s) = w.nearest(|s| s.raw.kind == KIND_FLYFISH && s.dist < FLYFISH_WAIT_SEEK)
        else {
            return;
        };
        if w.held > 0 {
            return;
        }
        if s.raw.behaviour_state != FLYFISH_SHOT {
            self.flyfish_wait(w, s, out);
            return;
        }
        if s.dist >= FLYFISH_SEEK {
            return;
        }
        let p = w.pos();
        let since = self
            .flyfish_states
            .get(&s.key())
            .filter(|(beh, _)| *beh == s.raw.behaviour_state)
            .map_or(0, |(_, f)| w.f - f);
        // The launchers' HP are the second and third receivers, the left's and the right's, their
        // places read through their bodies. Not the one a bomb is on its way to: it takes that long
        // to tell
        let bomb_on_its_way = |q: &[f32; 3]| {
            w.f < self.bomb_f + BOMB_TELLS && flat(*q, self.bomb_aim) < LAUNCHER_SAME
        };
        let alive = flyfish_cups(s);
        let open: Vec<(bool, [f32; 3])> = alive
            .iter()
            .copied()
            .filter(|(_, q)| !bomb_on_its_way(q))
            .collect();
        let Some(nearest) = open
            .iter()
            .chain(alive.iter())
            .min_by(|a, b| flat(a.1, p).total_cmp(&flat(b.1, p)))
            .copied()
        else {
            return;
        };
        // Where it will be once low
        let low = since >= FLYFISH_LOW_FROM;
        let low_cup = |cup: [f32; 3]| {
            if low {
                cup
            } else {
                let still = FLYFISH_DROP * (1.0 - since as f32 / FLYFISH_LOW_FROM as f32);
                [cup[0], cup[1] - still, cup[2]]
            }
        };
        // Its launcher sways and the feet slide: a throw a little off the exact sum still goes in,
        // and looking for the exact one had the feet off to a stand again at each sway, the window
        // gone
        let solve = |cup: [f32; 3]| {
            let far = flat(cup, p);
            let up = flyfish_up(low_cup(cup), p[1]);
            gun::bomb_solve(far, up)
                .or_else(|| gun::bomb_solve(far + FLYFISH_THROW_SLACK, up))
                .or_else(|| gun::bomb_solve(far - FLYFISH_THROW_SLACK, up))
        };
        let grid = self.nav.as_ref().map(|n| &n.grid);
        let ground_will_do = self.nav.as_ref().is_none_or(|n| !n.is_shore(p[0], p[2]))
            && grid.is_none_or(|g| !g.grate(p[0], p[1], p[2]));
        let stand = self.stands.get("flyfish").copied();
        let arrive = stand.map(|q| self.flyfish_arrive(w, q));
        // The first release from now: from here once the aim is on, else from the stand once there, and never before the launchers are low
        let to_low = FLYFISH_LOW_FROM.saturating_sub(since) as f32;
        // The aim's settling by how far off it is: the pitch's change takes its time, a turn of the
        // camera alone the gun's turn onto a target (`rollout::acquire`); on it, none. A fixed 45
        // for every turn had the throw stand under what lands while the camera came round a few
        // degrees
        let aim = |cup: [f32; 3]| {
            let pitch = solve(cup).map(|(pitch, _)| pitch);
            if aim_on(w, cup, pitch, THROW_AIMED) {
                0.0
            } else if pitch_off(w, pitch) <= THROW_AIMED {
                let bearing = w.view.map_or(180.0, |v| {
                    gun::solve(p, v.forward_flat(), cup).bearing.abs()
                });
                crate::rollout::acquire(bearing).min(THROW_SETTLE)
            } else {
                THROW_SETTLE
            }
        };
        // The tank short of a bomb: the release waits for it, the lock after a throw and the swim's
        // refill
        let lock_left = self.bomb_ink_f.map_or(0.0, |f| {
            (f as f32 + crate::rollout::BOMB_INK_LOCK - w.f as f32).max(0.0)
        });
        let tank_in = lock_left + (BOMB_INK - w.me.ink).max(0.0) / crate::rollout::TANK_FILLS;
        // A throw from here goes unless what is fixed on the feet lands before it leaves, its
        // tank's wait included: the rest is the look's
        let lands_first = |t: f32| {
            fc.zones
                .iter()
                .any(|z| z.hard && z.holds(p, 0.5) && z.frames <= t)
        };
        let here_for = |cup: [f32; 3]| {
            solve(cup).is_some()
                && ground_will_do
                && !lands_first(aim(cup).max(to_low).max(tank_in) + BOMB_HOLD)
        };
        let first_from = |cup: [f32; 3]| {
            if here_for(cup) {
                aim(cup).max(to_low) + BOMB_HOLD
            } else {
                (arrive.unwrap_or(f32::MAX) + THROW_SETTLE).max(to_low) + BOMB_HOLD
            }
        };
        // The order: which kill saves more of the salvo, the second after the first's lock and
        // refill; with one left, that one
        let (cup, second) = match open.as_slice() {
            [a, b] => {
                let first = first_from(nearest.1).max(tank_in + BOMB_HOLD);
                let ink_then = w.me.ink.clamp(BOMB_INK, 1.0);
                let order = flyfish_left_first(since as f32, first, ink_then);
                let (one, other) = match order {
                    Some(left) if a.0 == left => (*a, *b),
                    Some(_) => (*b, *a),
                    None if a.1 == nearest.1 => (*a, *b),
                    None => (*b, *a),
                };
                (one.1, Some(other.1))
            }
            _ => (nearest.1, None),
        };
        let solved = solve(cup);
        let here = here_for(cup);
        let window_left = FLYFISH_LOW_TO.saturating_sub(since) as f32;
        // Between the bombs, the tank short of one with a throw still to come in this window, or
        // with no throw from here: the feet swim on our ink within a bomb's reach of the launcher,
        // off what lands and away from what chases, the camera on the launcher, the tank filling,
        // and the throw goes from wherever they are once it is back
        let between = w.me.ink < BOMB_INK && tank_in + BOMB_HOLD <= window_left;
        let swim_to = (between || !here)
            .then(|| self.flyfish_swim_place(w, fc, low_cup(cup), tank_in))
            .flatten();
        // With the feet swimming on to such a place, the throw goes on the move, from where they will be as it leaves
        let on_the_move = swim_to
            .filter(|(q, _)| flat(*q, p) > SWIM_THERE)
            .and_then(|_| self.moving_throw(w, low_cup(cup)))
            .filter(|m| {
                self.nav.as_ref().is_none_or(|n| {
                    !n.is_shore(m.launch[0], m.launch[2])
                        && !n.grid.grate(m.launch[0], m.launch[1], m.launch[2])
                })
            });
        let mut i = Proposal::new(
            Layer::Work,
            1.15,
            "flyfish",
            format!(
                "hp {:?} launcher at {:.1}, {since} in{}",
                s.raw.hp,
                flat(cup, p),
                if second.is_some() {
                    ", then the other"
                } else {
                    ""
                }
            ),
        );
        i.look = Some(cup);
        let far = flat(cup, p);
        if far < FLYFISH_TOO_NEAR && solved.is_none() && !here {
            // Too near for a bomb to come down on it: straight back from it, not by way of a stand
            let away = toward(cup, p);
            i.feet = Feet::Dir(away);
            i.swim = w.me.under_feet == 0;
            out.push(i);
            return;
        }
        // Between the bombs the camera holds the throw's pitch from where the feet fill, so that
        // the throw goes the frame the tank is back, its aim on
        if between && let Some((q, _)) = swim_to {
            let r = flat(q, cup);
            i.pitch = gun::bomb_solve(r, flyfish_up(low_cup(cup), q[1]))
                .or_else(|| {
                    gun::bomb_solve(r + FLYFISH_THROW_SLACK, flyfish_up(low_cup(cup), q[1]))
                })
                .or_else(|| {
                    gun::bomb_solve(r - FLYFISH_THROW_SLACK, flyfish_up(low_cup(cup), q[1]))
                })
                .map(|(pitch, _)| pitch);
        }
        let (from, to_from) = match swim_to {
            Some((q, frames)) => {
                if flat(q, p) <= SWIM_THERE {
                    i.feet = Feet::Stay;
                    i.swim = w.me.under_feet == 0;
                } else {
                    i.feet = Feet::To(q, SWIM_THERE * 0.5);
                    i.swim = true;
                    i.by_map = Some(frames);
                }
                (q, frames)
            }
            None if here => {
                i.feet = Feet::Stay;
                i.swim = w.me.ink < BOMB_INK && w.me.under_feet == 0;
                (p, 0.0)
            }
            None => {
                let Some(q) = stand else {
                    return;
                };
                i.feet = Feet::To(q, 0.6);
                i.swim = true;
                i.by_map = arrive;
                (q, arrive.unwrap_or(0.0))
            }
        };
        let release = first_from(cup).max(tank_in + BOMB_HOLD);
        if w.me.ink < BOMB_INK {
            // The tank's turn: to the stand all the same, a squid's swim filling it, and the throw when it is back
            i.why = format!(
                "ink {:.2}, for a bomb in {:.0}: {}",
                w.me.ink, tank_in, i.why
            );
        }
        // The throw's kill, for the look to weigh with the rest: each launcher gone a flight after
        // its release, while it is open, the feet staying where they throw from
        if release <= window_left {
            let mut shot = Shot::at(GunClass::Window, s, cup, 1.0);
            shot.vel = [0.0; 3];
            shot.hold_fire = true;
            shot.bomb = true;
            shot.kill_frames = 1.0;
            shot.window = Some((release + BOMB_FLIES, window_left + BOMB_FLIES));
            shot.worth_share = 1.0;
            shot.throw = Some(crate::brain::Throw {
                from,
                arrive: to_from,
                second: second
                    .filter(|_| release + flyfish_again(w.me.ink.max(BOMB_INK)) <= window_left),
                // The one a bomb is on its way to is as good as down
                cups: open.len().max(1) as u8,
                // From wherever in reach: the launchers low and the aim, which the swim keeps on it
                ready: to_low.max(aim(cup)) + BOMB_HOLD,
                due: if here {
                    to_low
                } else {
                    arrive.unwrap_or(f32::MAX).max(to_low)
                }
                .max(tank_in)
                    + BOMB_HOLD,
            });
            i.shot = Some(shot);
        }
        if let Some((pitch, _)) = solved
            && here
            && w.me.ink >= BOMB_INK
            && self.bomb.is_none()
            && w.f >= self.bomb_f + BOMB_AGAIN
            && since < FLYFISH_LOW_TO
        {
            i.pitch = Some(pitch);
            let aimed = aim_on(w, cup, Some(pitch), THROW_AIMED);
            i.aiming = Some(if aimed { BOMB_HOLD } else { THROW_SETTLE });
            if low && aimed {
                i.commit = Commit::StartBomb(Bomb {
                    aim: cup,
                    pitch,
                    release_f: w.f + BOMB_HOLD as u64,
                    latest_f: w.f + BOMB_HOLD as u64 + BOMB_WAIT,
                    way: None,
                    within: None,
                    cup: None,
                });
            }
        } else if let Some(m) = on_the_move
            && w.me.ink >= BOMB_INK
            && self.bomb.is_none()
            && w.f >= self.bomb_f + BOMB_AGAIN
            && since < FLYFISH_LOW_TO
            && low
        {
            // The throw on the move: the feet go on along their way through R's hold and the
            // release, the bomb taking their speed, the aim led for what of it goes across
            i.pitch = Some(m.pitch);
            i.look = Some(m.aim);
            let aimed = aim_on(w, m.aim, Some(m.pitch), THROW_AIMED);
            i.aiming = Some(if aimed { BOMB_HOLD } else { THROW_SETTLE });
            i.why = format!("on the move from {:.1}: {}", flat(m.launch, cup), i.why);
            if aimed {
                i.commit = Commit::StartBomb(Bomb {
                    aim: m.aim,
                    pitch: m.pitch,
                    release_f: w.f + BOMB_HOLD as u64,
                    latest_f: w.f + BOMB_HOLD as u64 + BOMB_WAIT,
                    way: Some(m.way),
                    within: None,
                    cup: None,
                });
            }
        }
        // A lesser that bites before the throw from here goes: the throw swum off it as well, for the sum to weigh against meeting it
        let off = (here
            && swim_to.is_none()
            && w.me.ink >= BOMB_INK
            && self.bomb.is_none()
            && w.f >= self.bomb_f + BOMB_AGAIN
            && since < FLYFISH_LOW_TO
            && release <= window_left)
            .then(|| self.flyfish_swim_off(w, fc, &i, low_cup(cup), release, low))
            .flatten();
        out.push(i);
        out.extend(off);
    }

    /// A Flyfish's throw swum off what bites before it could go from where the feet stand: of the
    /// ways within a right angle of straight away from those lessers, the one most straight away
    /// whose ground is free and ours as far as the swim goes before R, which none of them gets to
    /// within its bite's reach meanwhile at its pace, and from whose end a throw on the move gets
    /// into the launcher; the feet swim along it with the aim on the throw on the move, and the
    /// bomb leaves from the swim once the aim is on (`Bomb::way`)
    fn flyfish_swim_off(
        &self,
        w: &World,
        fc: &Forecast,
        base: &Proposal,
        cup: [f32; 3],
        release: f32,
        low: bool,
    ) -> Option<Proposal> {
        let p = w.pos();
        if w.me.under_feet != 0 {
            return None;
        }
        // What bites before the throw goes, by the hands' own time to the aim from how far off it is now, whatever the mind's turn says
        let off = w.view.map_or(180.0, |v| {
            gun::solve(p, v.forward_flat(), cup)
                .bearing
                .abs()
                .max(pitch_off(w, base.pitch))
        });
        let release = release.max(aim_settles(off) + BOMB_HOLD);
        let biting: Vec<_> = fc.chasers.iter().filter(|c| c.t_bite <= release).collect();
        let mut from = [0.0f32, 0.0f32];
        for c in &biting {
            let d = flat(c.pos, p).max(0.5);
            let t = toward(c.pos, p);
            from = [from[0] + t[0] / (d * d), from[1] + t[1] / (d * d)];
        }
        let from = unit2(from);
        if from == [0.0, 0.0] {
            return None;
        }
        // To R's first frame the swim goes on at a squid's speed: R's hold is the throw's own
        let swim_for = (release - BOMB_HOLD).max(0.0);
        let steps = ((swim_for * crate::brain::SWIM / SWIM_OFF_STEP).ceil() as usize).max(1);
        let way = (0..SWIM_OFF_WAYS)
            .filter_map(|k| {
                let a = k as f32 * core::f32::consts::TAU / SWIM_OFF_WAYS as f32;
                let d = [a.cos(), a.sin()];
                let straight = d[0] * from[0] + d[1] * from[1];
                if straight < 0.0 {
                    return None;
                }
                let mut q = p;
                for _ in 0..steps {
                    if !self.step_free(q, d, SWIM_OFF_STEP, false) {
                        return None;
                    }
                    q = [
                        q[0] + d[0] * SWIM_OFF_STEP,
                        q[1],
                        q[2] + d[1] * SWIM_OFF_STEP,
                    ];
                    if !self.paint.ours(q[0], q[2], w.f) {
                        return None;
                    }
                }
                let caught = biting.iter().any(|c| {
                    (0..=steps).any(|n| {
                        let t = n as f32 * SWIM_OFF_STEP / crate::brain::SWIM;
                        let at = [
                            p[0] + d[0] * crate::brain::SWIM * t,
                            p[1],
                            p[2] + d[1] * crate::brain::SWIM * t,
                        ];
                        flat(c.pos, at) - c.speed * t <= c.reach
                    })
                });
                if caught {
                    return None;
                }
                let r_at = [
                    p[0] + d[0] * crate::brain::SWIM * swim_for,
                    p[1],
                    p[2] + d[1] * crate::brain::SWIM * swim_for,
                ];
                let v = [d[0] * crate::brain::SWIM, 0.0, d[1] * crate::brain::SWIM];
                Self::moving_throw_from(r_at, v, cup)?;
                Some((straight, d))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, d)| d)?;
        // Going along it already, the throw from the feet as they go; else as they will go
        let v = w.me.velocity;
        let speed = v[0].hyp(v[2]);
        let going =
            speed >= MOVING_THROW_FROM && (v[0] * way[0] + v[2] * way[1]) / speed >= SWIM_OFF_SAME;
        let m = if going {
            self.moving_throw(w, cup)
        } else {
            Self::moving_throw_from(
                p,
                [
                    way[0] * crate::brain::SWIM,
                    0.0,
                    way[1] * crate::brain::SWIM,
                ],
                cup,
            )
        }?;
        let mut i = base.clone();
        i.feet = Feet::Dir(way);
        i.swim = true;
        i.by_map = None;
        i.look = Some(m.aim);
        i.pitch = Some(m.pitch);
        let aimed = aim_on(w, m.aim, Some(m.pitch), THROW_AIMED);
        i.aiming = Some(if aimed { BOMB_HOLD } else { THROW_SETTLE });
        i.commit = if going && aimed && low {
            Commit::StartBomb(Bomb {
                aim: m.aim,
                pitch: m.pitch,
                release_f: w.f + BOMB_HOLD as u64,
                latest_f: w.f + BOMB_HOLD as u64 + BOMB_WAIT,
                way: Some(m.way),
                within: None,
                cup: None,
            })
        } else {
            Commit::None
        };
        i.why = format!(
            "swum off {} biting, from {:.1}: {}",
            biting.len(),
            flat(m.launch, cup),
            base.why
        );
        Some(i)
    }

    /// A throw into a launcher on the move, the feet going on as they go now: where they will be as
    /// the bomb leaves, R's hold and the launch's few frames on, their speed then taken by the bomb
    /// by the game's law, the pitch that brings it down into the cup from there and the aim led for
    /// what goes across
    fn moving_throw(&self, w: &World, cup: [f32; 3]) -> Option<MovingThrow> {
        if w.me.under_feet == crate::walls::AIR {
            return None;
        }
        Self::moving_throw_from(w.pos(), w.me.velocity, cup)
    }

    /// [`Brain::moving_throw`] with the feet at a place going at a velocity, R's first frame there
    fn moving_throw_from(p: [f32; 3], v: [f32; 3], cup: [f32; 3]) -> Option<MovingThrow> {
        let speed = v[0].hyp(v[2]);
        if speed < MOVING_THROW_FROM {
            return None;
        }
        let way = [v[0] / speed, v[2] / speed];
        let then = speed.min(MOVING_LAUNCH_SPEED);
        let gone = (speed + then) * 0.5 * MOVING_LAUNCH_AFTER;
        let launch = [p[0] + way[0] * gone, p[1], p[2] + way[1] * gone];
        let far = flat(launch, cup);
        let up = flyfish_up(cup, launch[1]);
        let to = toward(launch, cup);
        let m = [way[0] * then, way[1] * then];
        // The flat aim turned against what goes across until the bomb's own flat speed is on the launcher
        let mut d = to;
        let mut solved = None;
        for _ in 0..3 {
            let along = m[0] * d[0] + m[1] * d[1];
            let across = m[1] * d[0] - m[0] * d[1];
            let (pitch, _) = gun::bomb_solve_going(far, up, along, 0.0)
                .or_else(|| gun::bomb_solve_going(far + FLYFISH_THROW_SLACK, up, along, 0.0))
                .or_else(|| gun::bomb_solve_going(far - FLYFISH_THROW_SLACK, up, along, 0.0))?;
            let lead = gun::bomb_lead(pitch, along, across);
            let a = to[1].atan2(to[0]) - lead;
            d = [a.cos(), a.sin()];
            solved = Some(pitch);
        }
        let pitch = solved?;
        Some(MovingThrow {
            launch,
            pitch,
            // From the launch: the camera stays on this point through R's hold, so the flat aim as the bomb leaves is the way to it from there
            aim: [launch[0] + d[0] * far, cup[1], launch[2] + d[1] * far],
            way,
        })
    }

    /// Where the feet swim to between a Flyfish's bombs, and the frames there: of the places near
    /// by the map's flood (`Brain::points`) and the feet's own, one on our ink within a bomb's
    /// reach of the launcher, an arc to it there, what lands not landing on it once the feet are
    /// there, the most frames before what chases gets to it up to the tank's wait and a margin,
    /// then the soonest there and the nearest the reach's middle
    fn flyfish_swim_place(
        &self,
        w: &World,
        fc: &Forecast,
        cup: [f32; 3],
        tank_in: f32,
    ) -> Option<([f32; 3], f32)> {
        let p = w.pos();
        let here = (w.me.under_feet == 0 || self.paint.ours(p[0], p[2], w.f)).then_some((p, 0.0));
        let mut ranked: Vec<(f32, [f32; 3], f32)> = here
            .into_iter()
            .chain(
                self.points
                    .iter()
                    .filter(|d| d.wall.is_none() && self.paint.ours(d.at[0], d.at[2], w.f))
                    .map(|d| (d.at, self.frames_from_here(d, p))),
            )
            .filter(|(q, _)| {
                let r = flat(*q, cup);
                (FLYFISH_TOO_NEAR..=FLYFISH_REACH - SWIM_REACH_IN).contains(&r)
            })
            .filter(|(q, arrive)| {
                !fc.zones
                    .iter()
                    .any(|z| z.hard && z.holds(*q, 0.5) && z.frames + SWIM_LANDS_SLACK >= *arrive)
            })
            .map(|(q, arrive)| {
                let chased = fc
                    .chasers
                    .iter()
                    .map(|c| (flat(c.pos, q) - c.reach).max(0.0) / c.speed.max(0.01))
                    .fold(f32::MAX, f32::min);
                let margin = (chased - arrive).min(tank_in + SWIM_CHASED_MORE);
                let score = margin
                    - arrive * SWIM_WAY_COSTS
                    - (flat(q, cup) - SWIM_BEST_OFF).abs() * SWIM_OFF_COSTS;
                (score, q, arrive)
            })
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        ranked
            .into_iter()
            .find(|(_, q, _)| self.flyfish_stands_at(cup, *q, flat(*q, cup)))
            .map(|(_, q, arrive)| (q, arrive))
    }

    /// Frames from now until the feet are at a Flyfish's stand by the map's way, as last planned; a straight line's swim where it was not
    fn flyfish_arrive(&self, w: &World, stand: [f32; 3]) -> f32 {
        self.flyfish_way
            .filter(|(q, _, _, _)| flat(*q, stand) < 0.5)
            .map(|(q, frames, f, from)| {
                crate::brain::way_left(frames, w.f.saturating_sub(f) as f32, from, q, w.pos())
            })
            .unwrap_or_else(|| flat(w.pos(), stand) * WALK_DETOUR / SWIM)
    }

    /// A Flyfish's course while it can be run: in its Shot, a launcher alive and no egg in the
    /// hands, the nearest live launcher and the ring round it, from too near for a bomb to come
    /// down on it to as far as one still goes in, where every way of meeting what comes keeps the
    /// feet
    pub fn flyfish_ring(&self, w: &World) -> Option<([f32; 3], f32, f32)> {
        if w.held > 0 {
            return None;
        }
        let s = w.nearest(|s| s.raw.kind == KIND_FLYFISH && s.dist < FLYFISH_SEEK)?;
        if s.raw.behaviour_state != FLYFISH_SHOT {
            return None;
        }
        let p = w.pos();
        let cup = flyfish_cups(s)
            .into_iter()
            .map(|c| c.1)
            .min_by(|a, b| flat(*a, p).total_cmp(&flat(*b, p)))?;
        // Its age in the Shot as the game counts it, else since it was seen to begin
        let age = if s.raw.state_time.is_finite() {
            s.raw.state_time.max(0.0)
        } else {
            self.flyfish_states
                .get(&s.key())
                .filter(|(beh, _)| *beh == s.raw.behaviour_state)
                .map_or(0.0, |(_, f)| w.f.saturating_sub(*f) as f32)
        };
        let out = (flat(p, cup) - FLYFISH_REACH).max(0.0);
        let arrive = if out > 0.0 {
            self.stands
                .get("flyfish")
                .map_or(out * WALK_DETOUR / SWIM, |q| self.flyfish_arrive(w, *q))
        } else {
            0.0
        };
        let lock_left = self.bomb_ink_f.map_or(0.0, |f| {
            (f as f32 + crate::rollout::BOMB_INK_LOCK - w.f as f32).max(0.0)
        });
        let tank_in = lock_left + (BOMB_INK - w.me.ink).max(0.0) / crate::rollout::TANK_FILLS;
        let release = arrive.max(tank_in) + THROW_SETTLE + BOMB_HOLD;
        (age + release <= FLYFISH_LOW_TO as f32).then_some((cup, FLYFISH_TOO_NEAR, FLYFISH_REACH))
    }

    /// So the feet wait at the stand, the ground round it made ours and the tank full. It waits
    /// there for no one and it is three eggs: a goal. Its walk there by the map's way, and the
    /// first throw's kill in the look when the launchers come low within it
    fn flyfish_wait(&self, w: &World, s: &Foe, out: &mut Vec<Proposal>) {
        let p = w.pos();
        let alive = flyfish_cups(s);
        let Some((_, cup)) = alive
            .iter()
            .min_by(|a, b| flat(a.1, p).total_cmp(&flat(b.1, p)))
            .copied()
        else {
            return;
        };
        let Some(q) = self.stands.get("flyfish").copied() else {
            return;
        };
        let mut i = Proposal::new(
            Layer::Work,
            1.0,
            "flyfish_wait",
            format!("stand at {:.0} {:.0}", q[0], q[2]),
        );
        i.look = Some(cup);
        let arrive = self.flyfish_arrive(w, q);
        if flat(p, q) > 1.5 {
            i.feet = Feet::To(q, 0.8);
            i.by_map = Some(arrive);
            i.swim = true;
        } else {
            i.feet = Feet::Stay;
            if w.me.ink > PAINT_KEEPS
                && let Some(ground) = self.ground_to_paint(w)
            {
                i.shot = Some(Shot::paint(GunClass::Paint, ground));
                i.look = Some(ground);
            } else {
                i.swim = w.me.under_feet == 0;
            }
        }
        // Frames until its next Shot, its launchers low 60 into it
        let t = if s.raw.state_time.is_finite() {
            s.raw.state_time.max(0.0)
        } else {
            0.0
        };
        let to_shot = match s.raw.behaviour_state {
            crate::rollout::FLYFISH_AFTER => {
                (crate::rollout::FLYFISH_AFTER_FRAMES - t).max(0.0)
                    + crate::rollout::FLYFISH_MOVES_FRAMES
            }
            _ => (crate::rollout::FLYFISH_MOVES_FRAMES - t).max(0.0),
        };
        let at_stand = if flat(p, q) > 1.5 { arrive } else { 0.0 };
        let release = (at_stand + THROW_SETTLE).max(to_shot + FLYFISH_LOW_FROM as f32) + BOMB_HOLD;
        if i.shot.is_none() && release + BOMB_FLIES <= WAIT_SHOT_LOOK {
            let others: Vec<[f32; 3]> = alive.iter().map(|c| c.1).filter(|c| *c != cup).collect();
            let order = (alive.len() == 2)
                .then(|| flyfish_left_first(-to_shot, release, w.me.ink.min(1.0)))
                .flatten();
            let (first, second) = match order {
                Some(left) => {
                    let one = alive.iter().find(|c| c.0 == left).map_or(cup, |c| c.1);
                    (one, alive.iter().map(|c| c.1).find(|c| *c != one))
                }
                None => (cup, others.first().copied()),
            };
            let mut shot = Shot::at(GunClass::Window, s, first, 1.0);
            shot.vel = [0.0; 3];
            shot.hold_fire = true;
            shot.bomb = true;
            shot.kill_frames = 1.0;
            let window_left = to_shot + FLYFISH_LOW_TO as f32;
            shot.window = Some((release + BOMB_FLIES, window_left + BOMB_FLIES));
            shot.throw = Some(crate::brain::Throw {
                from: q,
                arrive: at_stand,
                second: second.filter(|_| release + flyfish_again(1.0) <= window_left),
                cups: alive.len() as u8,
                ready: release,
                due: at_stand.max(to_shot + FLYFISH_LOW_FROM as f32) + BOMB_HOLD,
            });
            i.shot = Some(shot);
        }
        out.push(i);
    }

    /// Whether a place will do to throw into a launcher from: not at the shore or on a grate, and
    /// an arc that fits
    fn flyfish_stands_at(&self, cup: [f32; 3], q: [f32; 3], r: f32) -> bool {
        let Some(nav) = self.nav.as_ref() else {
            return true;
        };
        !nav.is_shore(q[0], q[2])
            && !nav.grid.grate(q[0], q[1], q[2])
            && nav.reachable(q)
            && gun::bomb_solve(r, flyfish_up(cup, q[1])).is_some()
    }

    /// Where to throw into a launcher from, its nearest as it will be when low: see [`Brain::crowd_cost`]
    pub(crate) fn flyfish_place(&self, w: &World, fc: &Forecast) -> Option<[f32; 3]> {
        let s = w.nearest(|s| s.raw.kind == KIND_FLYFISH && s.dist < FLYFISH_WAIT_SEEK)?;
        let p = w.pos();
        let cup = [0, 1]
            .into_iter()
            .filter(|slot| s.raw.hp[slot + 1] > 0)
            .filter_map(|slot| s.weak(slot))
            .min_by(|a, b| flat(*a, p).total_cmp(&flat(*b, p)))?;
        let since = self
            .flyfish_states
            .get(&s.key())
            .filter(|(beh, _)| *beh == s.raw.behaviour_state)
            .map_or(0, |(_, f)| w.f - f);
        let cup = match s.raw.behaviour_state {
            b if b == FLYFISH_SHOT + 1 => cup,
            b if b == FLYFISH_SHOT && since >= FLYFISH_LOW_FROM => cup,
            b if b == FLYFISH_SHOT => [
                cup[0],
                cup[1] - FLYFISH_DROP * (1.0 - since as f32 / FLYFISH_LOW_FROM as f32),
                cup[2],
            ],
            _ => [cup[0], cup[1] - FLYFISH_DROP, cup[2]],
        };
        let kept = self.stands.get("flyfish").copied();
        let nav = self.nav.as_ref()?;
        let mut best: Option<(f32, [f32; 3])> = None;
        for r in FLYFISH_STAND_AT {
            for k in 0..16 {
                let a = k as f32 * core::f32::consts::FRAC_PI_8;
                let (x, z) = (cup[0] + a.cos() * r, cup[2] + a.sin() * r);
                // The highest ground in reach of the arc under it
                let Some(y) = nav.grid.ground(x, cup[1] - FLYFISH_OVER_GROUND, z) else {
                    continue;
                };
                let q = [x, y, z];
                if !self.flyfish_stands_at(cup, q, r) {
                    continue;
                }
                let speed = if self.paint.ours(x, z, w.f) {
                    SWIM
                } else {
                    WALK
                };
                let frames = flat(q, p) * WALK_DETOUR / speed;
                let mut cost = frames + self.crowd_cost(w, fc, q, frames);
                if kept.is_some_and(|k| flat(k, q) < 1.5) {
                    cost -= PLACE_KEPT;
                }
                if best.is_none_or(|(b, _)| cost < b) {
                    best = Some((cost, q));
                }
            }
        }
        best.map(|(_, q)| q)
    }

    /// Where to wait for a Drizzler's rain bomb from: as far as it flies and more, see [`Brain::crowd_cost`]
    pub(crate) fn drizzler_place(&self, w: &World, fc: &Forecast) -> Option<[f32; 3]> {
        let s = w.nearest(|s| {
            s.raw.kind == KIND_DRIZZLER
                && matches!(
                    s.raw.behaviour_state,
                    DRIZZLER_LANDED | DRIZZLER_WAIT | DRIZZLER_SHOT
                )
                && s.dist < DRIZZLER_STAND + 7.0
        })?;
        let p = w.pos();
        let kept = self.stands.get("drizzler").copied();
        let nav = self.nav.as_ref()?;
        let mut best: Option<(f32, [f32; 3])> = None;
        for r in [DRIZZLER_STAND, DRIZZLER_STAND + 2.0, DRIZZLER_STAND + 4.0] {
            for k in 0..16 {
                let a = k as f32 * core::f32::consts::FRAC_PI_8;
                let (x, z) = (s.pos[0] + a.cos() * r, s.pos[2] + a.sin() * r);
                let Some(y) = nav.grid.ground(x, p[1] + 3.0, z) else {
                    continue;
                };
                let q = [x, y, z];
                if nav.is_shore(x, z) || !nav.reachable(q) || !fc.clear(q, 1.0) {
                    continue;
                }
                let speed = if self.paint.ours(x, z, w.f) {
                    SWIM
                } else {
                    WALK
                };
                let frames = flat(q, p) * WALK_DETOUR / speed;
                let mut cost = frames + self.crowd_cost(w, fc, q, frames);
                if kept.is_some_and(|k| flat(k, q) < 1.5) {
                    cost -= PLACE_KEPT;
                }
                if best.is_none_or(|(b, _)| cost < b) {
                    best = Some((cost, q));
                }
            }
        }
        best.map(|(_, q)| q)
    }

    /// Where to shoot a Stinger's pots from, the lowest pot in reach and the line to it free: see [`Brain::crowd_cost`]
    pub(crate) fn stinger_place(&self, w: &World, fc: &Forecast) -> Option<[f32; 3]> {
        let s = w.nearest(|s| s.raw.kind == KIND_STINGER && s.dist < STINGER_SEEK)?;
        let p = w.pos();
        let point = (0..HP_RECEIVERS)
            .filter(|slot| s.raw.hp[*slot] > 0)
            .filter_map(|slot| s.weak(slot))
            .min_by(|a, b| a[1].total_cmp(&b[1]))
            .unwrap_or([s.pos[0], s.pos[1] + 1.0, s.pos[2]]);
        let kept = self.stands.get("stinger").copied();
        let nav = self.nav.as_ref()?;
        let mut best: Option<(f32, [f32; 3])> = None;
        for off in [0.5, 2.0, 3.5] {
            for k in 0..16 {
                let a = k as f32 * core::f32::consts::FRAC_PI_8;
                let reach = flat_reach(s.pos[1], point[1], gun::reach() - 1.5);
                let r = reach - off;
                let (x, z) = (s.pos[0] + a.cos() * r, s.pos[2] + a.sin() * r);
                let Some(y) = nav.grid.ground(x, s.pos[1] + 3.0, z) else {
                    continue;
                };
                let q = [x, y, z];
                let muzzle = [x, y + gun::MUZZLE_UP, z];
                if flat(q, s.pos) > flat_reach(y, point[1], gun::reach() - 1.5)
                    || nav.is_shore(x, z)
                    || !nav.reachable(q)
                    || !nav.grid.clear_line(muzzle, point)
                {
                    continue;
                }
                let speed = if self.paint.ours(x, z, w.f) {
                    SWIM
                } else {
                    WALK
                };
                let frames = flat(q, p) * WALK_DETOUR / speed;
                let mut cost = frames + self.crowd_cost(w, fc, q, frames);
                if kept.is_some_and(|k| flat(k, q) < 1.5) {
                    cost -= PLACE_KEPT;
                }
                if best.is_none_or(|(b, _)| cost < b) {
                    best = Some((cost, q));
                }
            }
        }
        best.map(|(_, q)| q)
    }

    /// A Fish Stick standing: only the fish round its top take damage, one hit each. They go round
    /// fast, so the aim holds one spot of their circle and fires as each comes by, as a player does.
    /// Its ground is the enemy's ink and its fish just about out of a shot's reach from there, so it is
    /// painted and climbed, which the player calls generally rather safe: on top nothing that walks can
    /// reach, the fish are near and
    /// level, and the eggs fall right there. From a stand below only when a shot gets there anyway.
    fn pillar(&self, w: &World, _fc: &Forecast, out: &mut Vec<Proposal>) {
        let Some(s) = w.nearest(column_states) else {
            self.pillar_coming(w, out);
            return;
        };
        let p = w.pos();
        let d = flat(s.pos, p);
        if d > PILLAR_SEEK || w.me.ink < INK_FLOOR * 2.0 {
            return;
        }
        let why = format!("{} fish at {d:.1}", s.parts_left());
        let top = s.pos[1] + PILLAR_TOP;
        let forward = w.view.map_or([1.0, 0.0], |v| v.forward_flat());
        // Near the top on its side is not on top, nor just past it in the air
        let on_top = p[1] >= top - 0.4 && d < 3.0 && !walls::on_wall(w) && w.me.under_feet != 5;
        if on_top {
            let mut i = Proposal::new(Layer::Work, 1.3, "pillar_top", why);
            // In from the edge as a squid, the wall's way still under it, as far as a stand that does not slip off; the fish are in reach
            // from all of it, and a walk to its middle is frames of no shot
            if d > PILLAR_STAND {
                i.feet = Feet::Climb(toward(p, s.pos));
                i.swim = true;
            } else {
                i.feet = Feet::Stay;
            }
            let angle = fish_angle_held(s, p, forward);
            i.look = Some(fish_spot(s, angle));
            i.shot = self.fish_shot(w, s, angle, forward, true);
            out.push(i);
            return;
        }
        // Its fish from off it, from where they are in reach, the trigger held on a spot of their
        // circle: climbing is for what lies up there afterwards
        if let Some(stand) = self
            .fish_stand
            .filter(|c| flat(c.axis, s.pos) < 1.0 && !walls::on_wall(w))
        {
            let mut i = Proposal::new(Layer::Work, 1.3, "pillar_shot", why);
            match crate::stands::fish_in_reach(s.pos, p).filter(|_| w.me.under_feet != 2) {
                Some(angle) => {
                    i.feet = Feet::Stay;
                    i.look = Some(fish_spot(s, angle));
                    i.shot = self.fish_shot(w, s, angle, forward, true);
                }
                None => {
                    i.feet = Feet::To(stand.stand, crate::stands::STAND_ARRIVE);
                    i.look = Some([s.pos[0], s.pos[1] + FISH_UP, s.pos[2]]);
                }
            }
            out.push(i);
            return;
        }
        // Its side would not take us up: left for a while, or it holds the feet for the rest of the wave
        if self.wall_left([s.pos[0], top, s.pos[2]], w.f) {
            return;
        }
        // From below, if the reach is there from where the feet are
        let up = s.pos[1] + FISH_UP - (p[1] + gun::MUZZLE_UP);
        let least = up / STEEPEST.to_radians().tan();
        let r = d.max(0.1);
        let rho = (r - FISH_RADIUS).abs().max(least);
        let reach_below = (rho * rho + up * up).sqrt() <= gun::reach() - FISH_REACH_SHORT;
        let mut i = self.climb(w, s.pos, top, 1.2, "pillar", why);
        if reach_below && w.me.under_feet != 2 && matches!(i.feet, Feet::To(..)) {
            // Taken while it stands here, on the way or not: what comes by gets shot
            let from = toward(s.pos, p);
            let mut angle = from[1].atan2(from[0]);
            if (r - FISH_RADIUS).abs() < least {
                let cos =
                    (r * r + FISH_RADIUS * FISH_RADIUS - least * least) / (2.0 * r * FISH_RADIUS);
                angle += cos.clamp(-1.0, 1.0).acos();
            }
            if let Some(shot) = self.fish_shot(w, s, angle, forward, false)
                && !matches!(i.feet, Feet::Climb(_))
                && i.shot.is_none()
            {
                i.shot = Some(shot);
                i.look = Some(fish_spot(s, angle));
            }
        }
        out.push(i);
    }

    /// A Fish Stick on its way: where it comes down is known from the moment it shows, about 7 s
    /// ahead. So the feet are at the place its side is painted from when it lands, the ground there
    /// made ours before its rain, instead of setting out when the rain has begun
    fn pillar_coming(&self, w: &World, out: &mut Vec<Proposal>) {
        // To where its fish can be shot from, there before it lands
        if let Some(stand) = self
            .fish_stand
            .filter(|c| flat(c.axis, w.pos()) <= PILLAR_SEEK)
            && w.foes.iter().any(|s| {
                s.raw.kind == KIND_PILLAR
                    && landing_of(s).is_some_and(|q| flat(q, stand.axis) < 1.0)
            })
        {
            let p = w.pos();
            let mut i = Proposal::new(
                Layer::Prepare,
                1.0,
                "pillar_coming",
                format!(
                    "to shoot from {:.1} {:.1} {:.1}",
                    stand.stand[0], stand.stand[1], stand.stand[2]
                ),
            );
            i.look = Some([stand.axis[0], stand.axis[1] + FISH_UP, stand.axis[2]]);
            if flat(p, stand.stand) > crate::stands::STAND_NEAR {
                i.feet = Feet::To(stand.stand, crate::stands::STAND_ARRIVE);
            } else {
                i.feet = Feet::Stay;
                i.swim = w.me.under_feet == 0;
            }
            out.push(i);
            return;
        }
        let Some(plan) = self
            .column_plan
            .filter(|c| flat(c.axis, w.pos()) <= PILLAR_SEEK)
        else {
            return;
        };
        if !w.foes.iter().any(|s| {
            s.raw.kind == KIND_PILLAR && landing_of(s).is_some_and(|q| flat(q, plan.axis) < 1.0)
        }) {
            return;
        }
        let p = w.pos();
        let mut i = Proposal::new(
            Layer::Prepare,
            1.0,
            "pillar_coming",
            format!(
                "to {:.1} {:.1} {:.1} in {:.0}",
                plan.stand[0], plan.stand[1], plan.stand[2], plan.walk
            ),
        );
        if flat(p, plan.stand) > STAND_NEAR {
            i.feet = Feet::To(plan.stand, STAND_ARRIVE);
            i.look = Some([plan.axis[0], p[1] + 3.0, plan.axis[2]]);
        } else {
            i.feet = Feet::Stay;
            if w.me.ink > PAINT_KEEPS
                && let Some(q) = self.ground_to_paint(w)
            {
                i.shot = Some(Shot::paint(GunClass::Paint, q));
                i.look = Some(q);
            } else {
                i.swim = w.me.under_feet == 0;
            }
        }
        out.push(i);
    }

    /// A shot at a spot of a Fish Stick's circle: held down for as long as there are fish (`hold`), or if a fish will be there when it gets there
    fn fish_shot(
        &self,
        w: &World,
        s: &Foe,
        angle: f32,
        forward: [f32; 2],
        hold: bool,
    ) -> Option<Shot> {
        let spot = fish_spot(s, angle);
        let sol = gun::solve(w.pos(), forward, spot);
        // From the line going out: the shot leaves some frames on, and has its way to go, what the width below was measured at less
        let arrive = gun::flight_frames(sol.along) + FISH_SHOT_LAG;
        let hp_of = |slot: usize| {
            if slot < HP_RECEIVERS {
                s.raw.hp[slot]
            } else {
                s.raw.hp_past[slot - HP_RECEIVERS]
            }
        };
        // With a live fish about to go by, the trigger down: a shot every 6 frames is 18 degrees of
        // its turn, and it takes one of the two that go in the width it can be hit in, so one that
        // goes by gets its shot
        let coming = (0..gameplay_data::state::WEAK_POINTS)
            .filter(|slot| hp_of(*slot) > 0)
            .filter_map(|slot| s.weak(slot))
            .any(|q| {
                let a = (q[2] - s.pos[2]).atan2(q[0] - s.pos[0]).to_degrees() + FISH_TURN * arrive;
                let gap = (a - angle.to_degrees() + 540.0).rem_euclid(360.0) - 180.0;
                (FISH_HIT_FROM..=FISH_HIT_TO).contains(&gap)
            });
        // Up on its top the trigger stays down: a burst for each that comes by misses what comes
        // between, and each lap costs a fish's 120 frames against 18% of a tank
        (sol.in_reach && (hold || coming)).then(|| {
            let mut shot = Shot::at(GunClass::Task, s, spot, 1.5);
            shot.vel = [0.0; 3];
            shot.kill_frames = 12.0;
            if hold {
                shot.patience = FISH_LAP_PATIENCE;
            }
            shot
        })
    }

    /// Up a column that is not in the terrain, given its axis on the ground and its top: from a place a
    /// little off it, paint a way along the ground to its foot and on up its side to the top, then swim
    /// the lot. A squid leaves a wall where the ink ends, and the ground round a Fish Stick is the enemy's,
    /// so it is one strip, and the chain that goes up any wall ([`crate::walls`]) does the sweep and the swim
    fn climb(
        &self,
        w: &World,
        axis: [f32; 3],
        top: f32,
        value: f32,
        name: crate::brain::Name,
        why: String,
    ) -> Proposal {
        let p = w.pos();
        let d = flat(axis, p);
        let mut i = Proposal::new(Layer::Work, value, name, why);
        i.look = Some([axis[0], p[1] + 3.0, axis[2]]);
        let on_top = [axis[0], top, axis[2]];
        // A side it is going up, or whose ink it knows: on with that, from anywhere near
        if let Some(going) = self.column_going(w, on_top) {
            let side = toward(axis, going.base);
            let to = walls::column_paint_to(going.base[1], axis[1], top);
            let from = walls::paint_band(to, p[1]).1 + PILLAR_WIDTH;
            // From the far side of it, round to its strip: there is no ink here to go up on, and
            // what lies under it may be the sea
            let here = toward(axis, p);
            let on_its_side = here[0] * side[0] + here[1] * side[1] > CLIMB_SAME_SIDE;
            if d > from + CLIMB_BACK_FAR || (!on_its_side && !walls::on_wall(w)) {
                let start = [axis[0] + side[0] * from, p[1], axis[2] + side[1] * from];
                i.feet = Feet::To(self.on_ground(start, p[1]), 0.5);
            } else if w.me.ink >= INK_FLOOR * 2.0 || walls::on_wall(w) {
                i.feet = Feet::Wall(going);
            }
            return i;
        }
        // To where its side can be painted from, as planned: a place on its level with the reach and the angle
        let Some(plan) = self.column_plan.filter(|c| flat(c.axis, axis) < 1.0) else {
            // None yet: toward it, its own tactic making one on the way
            i.feet = Feet::To(axis, CLIMB_FROM);
            return i;
        };
        // In the look the climb goes on from its stand when its paint is done, up the side to the
        // top, out of what walks' reach
        let strip = walls::strip_climb();
        let paint = if strip {
            walls::strip_paint_mind(walls::STRIP_FROM, walls::STRIP_TO)
        } else {
            walls::paint_frames_about(top - plan.foot[1])
        };
        let needs = if strip { walls::STRIP_INK } else { CLIMB_INK };
        let up = (top - plan.foot[1]) / crate::brain::SWIM;
        // The feet face the side they paint as the stand does ([`crate::stands::faces_its_side`]):
        // a plan's way to the stand ends at the first of its points within its reach, 35 degrees
        // round it on the platform
        let facing = crate::stands::faces_its_side(toward(axis, p), toward(axis, plan.foot));
        if flat(p, plan.stand) > STAND_NEAR || !plan.in_band(p) || !facing {
            i.feet = Feet::To(plan.stand, STAND_ARRIVE);
            i.then_over = Some((on_top, flat(p, plan.stand) / crate::brain::SWIM + paint, up));
            i.why = format!(
                "{}, to its stand at {:.1} {:.1} {:.1} in {:.0}",
                i.why, plan.stand[0], plan.stand[1], plan.stand[2], plan.walk
            );
            return i;
        }
        // Too low to start: on our ink it fills here as a squid, its feet kept from what would
        // spend the tank the climb takes, and goes up after; off it the refill's turn
        if w.me.ink < needs {
            if w.me.under_feet == 0 {
                i.feet = Feet::Stay;
                i.swim = true;
                let fill = (needs - w.me.ink) / crate::rollout::TANK_FILLS;
                i.then_over = Some((on_top, fill + paint, up));
                i.why = format!("{}, filling for the climb at {:.2}", i.why, w.me.ink);
            }
            return i;
        }
        i.feet = Feet::Wall(walls::Up {
            base: plan.foot,
            top: on_top,
            face: plan.foot,
            hold: None,
        });
        i
    }

    /// Whether a lane from a stand off a column to its wall is ground at its foot's level that
    /// takes ink: no grate, which a squid falls through; and no shore, but, where the shore is
    /// ground like any
    pub(crate) fn lane_clear(&self, axis: [f32; 3], side: [f32; 2], from: f32) -> bool {
        let Some(nav) = self.nav.as_ref() else {
            return true;
        };
        let mut r = PILLAR_WIDTH + 0.3;
        while r <= from {
            let (x, z) = (axis[0] + side[0] * r, axis[2] + side[1] * r);
            let level = nav
                .grid
                .ground(x, axis[1] + 1.0, z)
                .is_some_and(|y| (y - axis[1]).abs() < CLIMB_LEVEL);
            if !level || nav.grid.grate(x, axis[1], z) {
                return false;
            }
            r += 0.5;
        }
        true
    }

    /// Whether a place stands well above the stage's own ground: on top of a pillar, which is not in
    /// the terrain
    pub(crate) fn up_high(&self, q: [f32; 3]) -> bool {
        self.nav
            .as_ref()
            .and_then(|n| n.grid.ground(q[0], q[1], q[2]))
            .is_some_and(|g| q[1] - g > HIGH_OVER_GROUND)
    }

    /// The column an egg up high lies on: its axis as last seen, else the egg's own place
    pub(crate) fn column_of_egg(&self, e: [f32; 3]) -> Option<[f32; 3]> {
        self.pillars
            .iter()
            .filter(|a| flat(**a, e) < 8.0)
            .min_by(|a, b| flat(**a, e).total_cmp(&flat(**b, e)))
            .copied()
            .or(Some([e[0], e[1] - PILLAR_TOP - EGG_OVER_TOP, e[2]]))
    }

    /// Up a Fish Stick for what is to be done from its top, none of its eggs lying there yet: one
    /// on its way, to the stand its column plan has and there till it is down (as
    /// [`Brain::pillar_coming`] goes to it); one down, its side painted and swum up by the brain's
    /// own climb ([`Brain::climb`]), as for its eggs ([`Brain::climb_for_egg`])
    pub(crate) fn climb_column(
        &self,
        w: &World,
        axis: [f32; 3],
        top: f32,
        out: &mut Vec<Proposal>,
    ) {
        let p = w.pos();
        let coming = w
            .foes
            .iter()
            .any(|s| landing_of(s).is_some_and(|q| flat(q, axis) < 1.0));
        if coming {
            let Some(plan) = self.column_plan.filter(|c| flat(c.axis, axis) < 1.0) else {
                return;
            };
            let mut i = Proposal::new(
                Layer::Work,
                1.25,
                "climb",
                format!(
                    "to {:.1} {:.1} {:.1} before it lands",
                    plan.stand[0], plan.stand[1], plan.stand[2]
                ),
            );
            i.look = Some([axis[0], p[1] + 3.0, axis[2]]);
            let dropping = w.foes.iter().any(|s| {
                s.raw.behaviour_state == walls::POST_DROPPING
                    && landing_of(s).is_some_and(|q| flat(q, axis) < 1.0)
            });
            if flat(p, plan.stand) > STAND_NEAR {
                i.feet = Feet::To(plan.stand, STAND_ARRIVE);
            } else if walls::strip_climb() && dropping {
                // Its strip goes on as it drops, a kid's trigger, its ramp ending as it lands
                // (`walls::WallMove`'s)
                i.feet = Feet::Wall(walls::Up {
                    base: plan.foot,
                    top: [axis[0], axis[1] + PILLAR_TOP, axis[2]],
                    face: plan.foot,
                    hold: None,
                });
            } else {
                i.feet = Feet::Stay;
                i.swim = w.me.under_feet == 0;
                // The aim waits on its strip's first shot, and the feet stand as a kid as it comes
                // down, so that its trigger fires at once ([`walls::STRIP_FIRST`]) from the frame
                // it is down
                if walls::strip_climb()
                    && let Some((look, pitch)) = self.strip_first(w, axis, plan.foot)
                {
                    i.look = Some(look);
                    i.pitch = Some(pitch);
                    i.swim &= w
                        .foes
                        .iter()
                        .find(|s| landing_of(s).is_some_and(|q| flat(q, axis) < 1.0))
                        .and_then(crate::stands::lands_in)
                        .is_none_or(|t| t > STRIP_KID_BEFORE + walls::strip_early_frames());
                }
            }
            out.push(i);
            return;
        }
        // Over its lip or on its top short of its middle: onto it ([`Brain::onto_the_top`])
        if let Some(i) = self.onto_the_top(w, axis, top) {
            out.push(i);
            return;
        }
        if self.wall_left([axis[0], top, axis[2]], w.f) {
            return;
        }
        out.push(self.climb(w, axis, top, 1.25, "climb", "for its fish".into()));
    }

    /// The feet at a Fish Stick's lip or on its top short of its middle, off its side: the stick
    /// straight at its middle, out of the air too, till they stand within [`PILLAR_MIDDLE`] of it
    /// ([`on_the_top`]), where they stay; none elsewhere
    pub(crate) fn onto_the_top(&self, w: &World, axis: [f32; 3], top: f32) -> Option<Proposal> {
        let p = w.pos();
        let off = flat(p, axis);
        if walls::on_wall(w) || p[1] < top - LIP_UNDER || off >= PILLAR_ON_TOP {
            return None;
        }
        let mut i = Proposal::new(
            Layer::Work,
            1.25,
            "climb",
            format!("onto its top, {off:.2} off its axis"),
        );
        i.look = Some([axis[0], p[1] + 3.0, axis[2]]);
        i.feet = if on_the_top(w, axis, top) {
            Feet::Stay
        } else {
            Feet::Climb(toward(p, axis))
        };
        Some(i)
    }

    /// The first shot of a Fish Stick side's strip from the feet as they stand ([`walls::strip_heights`]), the Fish Stick down at `axis` or on
    /// its way there: its place on the side `foot` is at, and the aim pitch the game's shot law puts it there by ([`walls::side_pitch`])
    pub(crate) fn strip_first(
        &self,
        w: &World,
        axis: [f32; 3],
        foot: [f32; 3],
    ) -> Option<([f32; 3], f32)> {
        let s = w.foes.iter().find(|s| {
            s.raw.kind == KIND_PILLAR
                && (landing_of(s).is_some_and(|q| flat(q, axis) < 1.0)
                    || (column_states(s) && flat(s.pos, axis) < 1.0))
        })?;
        let forward = unit2([s.raw.forward[0], s.raw.forward[2]]);
        let way = ink_map::side_way(forward, ink_map::column_side(forward, toward(axis, foot)));
        let h = *walls::strip_heights(walls::STRIP_FROM, walls::STRIP_TO).first()?;
        let p = w.pos();
        // The first shot goes as it drops: its post that much over where it lands then
        let post = [axis[0], axis[1] + walls::strip_first_over(), axis[2]];
        let pitch = walls::side_pitch(p, toward(p, axis), h, post, forward)?;
        let half = walls::post_half(h);
        Some((
            [
                axis[0] + way[0] * half,
                post[1] + h,
                axis[2] + way[1] * half,
            ],
            pitch,
        ))
    }

    /// An egg left on top of a pillar: its side painted and swum up as for the fish, the egg taken, and
    /// the walk to the basket goes on from there
    pub(crate) fn climb_for_egg(&self, w: &World, out: &mut Vec<Proposal>) {
        let p = w.pos();
        if w.held > 0 {
            return;
        }
        // Up high and lying there, or coming down onto a Fish Stick's top: one coming down from a
        // kill elsewhere is in the air, and lands on the ground under it
        let Some(e) = w
            .eggs
            .iter()
            .filter(|e| {
                finite(e.position)
                    && self.up_high(e.position)
                    && (self.egg_at(e) == e.position
                        || self.pillars.iter().any(|a| flat(*a, e.position) < 8.0))
            })
            .min_by(|a, b| dist(a.position, p).total_cmp(&dist(b.position, p)))
            .map(|e| e.position)
        else {
            return;
        };
        let value = 1.25;
        let Some(axis) = self.column_of_egg(e) else {
            return;
        };
        if p[1] >= axis[1] + PILLAR_TOP - 0.6 && flat(axis, p) < 3.0 && !walls::on_wall(w) {
            // On top: they are still falling, or lie round its edge
            let wait = EGG_WAIT;
            let settled = w
                .eggs
                .iter()
                .filter(|e| finite(e.position) && e.state == wait && self.up_high(e.position))
                .min_by(|a, b| dist(a.position, p).total_cmp(&dist(b.position, p)))
                .map(|e| e.position);
            let mut i = Proposal::new(
                Layer::Work,
                value + 0.5,
                "climb_top",
                format!("egg at {:.1}", flat(e, p)),
            );
            // The eggs lie round its edge: not past it after one. It is taken from a little short
            // of it
            i.feet = match settled {
                Some(q) => {
                    let short = toward(q, axis);
                    let q = [
                        q[0] + short[0] * EGG_TOP_SHORT,
                        q[1],
                        q[2] + short[1] * EGG_TOP_SHORT,
                    ];
                    if flat(p, q) > 0.2 {
                        Feet::Climb(toward(p, q))
                    } else {
                        Feet::Stay
                    }
                }
                None => Feet::Stay,
            };
            i.look = Some(e);
            // An egg a step off up here is taken ahead of a guard: it stands there anyway, and what
            // is on its way up is why this is no place to wait about
            if settled.is_some() {
                i.layer = Layer::Guard;
                i.value = EGG_TOP_OVER_GUARD;
            }
            out.push(i);
            return;
        }
        let top = axis[1] + PILLAR_TOP;
        if self.wall_left([axis[0], top, axis[2]], w.f) {
            return;
        }
        let mut i = self.climb(
            w,
            axis,
            top,
            value,
            "climb",
            format!("egg at {:.1}", flat(e, p)),
        );
        // Its eggs as the hands bank them: the climb's frames as the move has them (on its way to the stand, its paint and the swim; on the wall what is
        // left of it), and the paint's ink spent first unless it is done
        let on_top = [axis[0], top, axis[2]];
        let going = self
            .wall
            .filter(|m| flat(m.up.top, on_top) < PILLAR_ON_TOP && (m.up.top[1] - top).abs() < 1.0);
        let to_top = i
            .then_over
            .map(|(_, walk, up)| walk + up)
            .or_else(|| going.and_then(|m| m.climb_left(p)))
            .unwrap_or_else(|| {
                flat(axis, p) / crate::brain::SWIM
                    + walls::paint_frames_about(top - axis[1])
                    + (top - axis[1]) / walls::SWIM_UP
            });
        let painted = going.is_some_and(|m| m.stage == walls::Stage::Swim);
        let ink = if painted {
            w.me.ink
        } else {
            (w.me.ink - CLIMB_INK).max(0.0)
        };
        let eggs = w
            .eggs
            .iter()
            .filter(|e| {
                finite(e.position)
                    && flat(e.position, axis) < PILLAR_ON_TOP
                    && self.up_high(e.position)
            })
            .count();
        let carry_down = w.basket.map_or(f32::MAX, |b| {
            (flat(axis, b) - crate::brain::DEPOSIT_NEAR).max(0.0) / CARRY_SPEED
        });
        let up_again = (top - axis[1]) / walls::SWIM_UP;
        i.worth = top_eggs_worth(eggs, to_top, ink, w.timer as f32, carry_down, up_again);
        i.why = format!("{}, {eggs} up there worth {:.2}", i.why, i.worth);
        out.push(i);
    }

    /// A Stinger: its pots from the bottom up, each two shots, in reach; under its beam, keep moving
    /// across it, since healing starts too late to help
    fn stinger(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let Some(s) = w.nearest(|s| s.raw.kind == KIND_STINGER && s.dist < STINGER_SEEK) else {
            return;
        };
        let p = w.pos();
        let d = flat(s.pos, p);
        let mut i = Proposal::new(
            Layer::Work,
            1.4,
            "stinger",
            format!("{} pots at {d:.1}", s.parts_left()),
        );
        let hp_of = |slot: usize| {
            if slot < HP_RECEIVERS {
                s.raw.hp[slot]
            } else {
                s.raw.hp_past[slot - HP_RECEIVERS]
            }
        };
        let pot = (0..7)
            .filter(|slot| hp_of(*slot) > 0)
            .filter_map(|slot| s.weak(slot))
            .min_by(|a, b| a[1].total_cmp(&b[1]));
        let point = pot.unwrap_or([s.pos[0], s.pos[1] + 1.0, s.pos[2]]);
        if w.me.ink >= INK_FLOOR * 2.0 {
            let mut shot = Shot::at(GunClass::Window, s, point, 1.0);
            shot.vel = [0.0; 3];
            shot.kill_frames = 12.0;
            i.shot = Some(shot);
        }
        let reach = flat_reach(p[1], point[1], gun::reach() - 1.5);
        if d > reach {
            i.feet = match self.stands.get("stinger") {
                Some(q) => Feet::To(*q, 0.8),
                None => Feet::To(s.pos, reach - 0.5),
            };
            i.swim = w.me.under_feet == 0;
        }
        // Its beam: across the line from it, back and forth, as much on the way in as it can: it does
        // 10 HP a frame, and what stops it is its pots
        if s.raw.behaviour_state == STINGER_SHOT && s.raw.target == w.me.slot as i8 {
            let to = toward(s.pos, p);
            let side = if (w.f / BEAM_STEP).is_multiple_of(2) {
                1.0
            } else {
                -1.0
            };
            let across = [-to[1] * side, to[0] * side];
            let in_reach = d <= reach;
            let dir = if in_reach {
                across
            } else {
                unit2([across[0] - to[0], across[1] - to[1]])
            };
            i.feet = Feet::Dir(dir);
            i.swim = !in_reach && w.me.under_feet == 0;
            i.hurry = !in_reach;
            i.layer = Layer::Guard;
            i.value = 0.2;
            i.name = "stinger_beam";
        }
        let _ = fc;
        out.push(i);
    }

    /// A Snatcher: it carries eggs off, and three hits end it. Off with eggs past the basket, it is
    /// cut there from a stand by the basket as it passes, so that its eggs come down by it; else
    /// shot on sight when in reach, and gone after
    fn snatcher(&self, w: &World, out: &mut Vec<Proposal>) {
        if w.me.ink < INK_FLOOR * 2.0 {
            return;
        }
        let p = w.pos();
        if let Some((s, cut)) = w.basket.and_then(|b| {
            w.foes
                .iter()
                .filter_map(|s| crate::schedule::snatcher_cut(s, b).map(|c| (s, c)))
                .min_by(|a, b| a.1.from.total_cmp(&b.1.from))
        }) {
            let mut i = Proposal::new(
                Layer::Work,
                0.82,
                "snatcher",
                format!(
                    "{} eggs, cut by the basket in {:.0} to {:.0}",
                    s.carries, cut.from, cut.to
                ),
            );
            // The gun on it as it comes: a held aim at its pass, or shots told only from when it is
            // in reach of the stand, lost the gun to what came meanwhile
            i.shot = Some(Shot::at(
                GunClass::Threat,
                s,
                [s.pos[0], s.pos[1] + BODY, s.pos[2]],
                1.0,
            ));
            if flat(cut.stand, p) > SNATCHER_STAND_NEAR {
                i.feet = Feet::To(cut.stand, SNATCHER_STAND_NEAR);
            }
            out.push(i);
            return;
        }
        let Some(s) = w.nearest(|s| s.raw.kind == KIND_SNATCHER && s.dist < SNATCHER_SEEK) else {
            return;
        };
        let point = [s.pos[0], s.pos[1] + BODY, s.pos[2]];
        let mut i = Proposal::new(
            Layer::Work,
            0.82,
            "snatcher",
            format!("hp {} at {:.1}", s.hp, s.dist),
        );
        i.shot = Some(Shot::at(GunClass::Threat, s, point, 1.0));
        let up = s.pos[1] - (p[1] + gun::MUZZLE_UP);
        if up.abs() < SHOOT_FROM {
            let under = gun::flat_reach(SHOOT_FROM, up);
            if flat(s.pos, p) > under {
                i.feet = Feet::To(s.pos, under.max(1.0));
            }
        }
        out.push(i);
    }

    /// A golden egg on the ground
    pub(crate) fn fetch(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let p = w.pos();
        // An egg in the shallows or at the water's edge is got from the nearest dry place in reach
        // of it: it comes to the feet from 1.75 off, with no step into the water. With something on
        // the feet's heels the shore's edge can wait, a knock there being the sea
        let calm = fc.next_bite().is_none_or(|c| c.t_bite > FETCH_SHORE_CLEAR);
        let Some((e, place)) = w
            .eggs
            .iter()
            // Up high by where it comes down: one in the air is got from the ground under it
            .filter(|e| finite(e.position) && crate::world::egg_to_get(e))
            .map(|e| self.egg_at(e))
            .filter(|e| !self.up_high(*e))
            .filter(|e| self.egg_makes_it(w, *e))
            .filter_map(|e| {
                let place = self.fetch_place(e, p, calm)?;
                Some((e, place))
            })
            .min_by(|a, b| dist(a.0, p).total_cmp(&dist(b.0, p)))
        else {
            return;
        };
        if w.held > 0 {
            return;
        }
        // Eggs are what counts: this comes before all other work. Late, it comes before a kill
        // window too
        let mut i = Proposal::new(
            if w.timer < FETCH_LATE {
                Layer::Deliver
            } else {
                Layer::Work
            },
            1.6,
            "fetch",
            format!("egg at {:.1}", dist(e, p)),
        );
        i.feet = Feet::To(place, if place == e { 0.4 } else { 0.3 });
        i.swim = w.me.under_feet == 0;
        i.look = self.shuttle_look(w);
        // At speed the way home starts before the egg is reached: the stick turns the squid back,
        // it drifts on as it stops, and the game draws the egg to the feet from its reach, so the
        // turn carries it. Only on its level
        let v = [w.me.velocity[0], w.me.velocity[2]];
        let to = toward(p, e);
        let along = v[0] * to[0] + v[1] * to[1];
        if place == e
            && (e[1] - p[1]).abs() < FETCH_TURN_LEVEL
            && along > 0.0
            && flat(e, p) <= FETCH_TAKES + along * FETCH_DRIFT
            && let Some(b) = w.basket
        {
            i.feet = Feet::To(b, DEPOSIT_GOAL);
            i.why = format!("{}, home on the take", i.why);
        }
        out.push(i);
    }

    /// Whether an egg can still be got and banked before the wave ends: the way to it, then a throw
    /// from there if the tank has one, else the carry. Only the last seconds ask
    fn egg_makes_it(&self, w: &World, e: [f32; 3]) -> bool {
        if w.timer >= EGGS_ONLY {
            return true;
        }
        let p = w.pos();
        let to_egg = flat(e, p) / SWIM;
        let home = w.basket.map_or(0.0, |b| {
            let far = flat(e, b);
            if far >= EGG_THROW_FAR && w.me.ink >= EGG_THROW_INK {
                EGG_THROW_TAKES
            } else {
                far / CARRY_SPEED
            }
        });
        to_egg + home < w.timer as f32
    }

    /// Where to go for an egg: to it; high over the water at its edge too; by the water, the
    /// nearest dry place from which it comes to the feet
    fn fetch_place(&self, e: [f32; 3], p: [f32; 3], calm: bool) -> Option<[f32; 3]> {
        let Some(nav) = self.nav.as_ref() else {
            return Some(e);
        };
        if !nav.is_shore(e[0], e[2]) || e[1] > nav.water + EGG_OVER_SEA {
            return Some(e);
        }
        if !calm {
            return None;
        }
        let mut best: Option<(f32, [f32; 3])> = None;
        let mut r = 0.0;
        while r <= PICKUP_REACH {
            for k in 0..16 {
                let a = k as f32 * core::f32::consts::FRAC_PI_8;
                let (x, z) = (e[0] + a.cos() * r, e[2] + a.sin() * r);
                let Some(y) = nav.grid.ground(x, e[1] + 1.0, z) else {
                    continue;
                };
                let q = [x, y, z];
                if nav.dry_at(q) && (e[1] - y).abs() <= PICKUP_HEIGHT {
                    let cost = flat(q, p);
                    if best.is_none_or(|(c, _)| cost < c) {
                        best = Some((cost, q));
                    }
                }
            }
            r += 0.35;
        }
        best.map(|(_, q)| q)
    }

    /// Lesser Salmonids: a proposal for each of the nearest by the time they take to bite. The first one
    /// not yet in full reach is walked towards
    fn fight(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        if w.me.ink < INK_FLOOR {
            return;
        }
        let p = w.pos();
        // What is after a teammate in reach gets shot too, once nothing is after these feet
        let mut near: Vec<&Chaser> = fc.chasers.iter().chain(fc.after_mate.iter()).collect();
        near.sort_by(|a, b| a.t_bite.total_cmp(&b.t_bite));
        let mut walked = false;
        for c in near.iter().take(5) {
            let Some(s) = w
                .foes
                .iter()
                .find(|s| s.key() == c.key && is_lesser(s.raw.kind) && !under_lid(w, s))
            else {
                continue;
            };
            let d = flat(s.pos, p);
            if d > ENGAGE {
                continue;
            }
            // Coming up what the feet stand on: no shot gets to it there, so the aim waits where it
            // comes over the edge, the shots starting as it gets near, and they meet it there
            let under = p[1] - s.pos[1];
            if s.raw.behaviour_state == danger::LESSER_LEAP && under > LEAP_LEVEL {
                let mut i = Proposal::new(
                    Layer::Fight,
                    1.0,
                    "fight",
                    format!("{} up at {d:.1}, {under:.1} under", s.raw.kind),
                );
                let edge = [s.pos[0], p[1] + BODY, s.pos[2]];
                if under <= LEAP_SHOT_FROM {
                    let mut shot = Shot::at(GunClass::Throat, s, edge, width_of(s.raw.kind));
                    shot.vel = [0.0; 3];
                    i.shot = Some(shot);
                }
                // The gun is there before it is: a turn takes up to 40 frames of the 34 it leaves up there
                i.look = Some(edge);
                out.push(i);
                continue;
            }
            // A Cohock takes more shots than its swing leaves time for: running beats that
            let class = if c.t_bite < THROAT_FRAMES && s.raw.kind != KIND_COHOCK {
                GunClass::Throat
            } else {
                GunClass::Threat
            };
            let mut i = Proposal::new(
                Layer::Fight,
                1.0 - d / 100.0,
                "fight",
                format!("{} at {d:.1}", s.raw.kind),
            );
            i.shot = Some(Shot::at(class, s, body_of(s), width_of(s.raw.kind)));
            i.look = Some(body_of(s));
            // Still out of reach, ink to spare: the ground on its way is made ours, where the fight will be
            // (the player: ZR on 38% of the frames with the nearest at 11 to 15, the bot's 12%)
            if !crate::rollout::in_gun_reach(p, s.pos, s.raw.kind) && w.me.ink > PAINT_KEEPS {
                let to = toward(p, s.pos);
                let q = [p[0] + to[0] * FIGHT_PAINT, p[1], p[2] + to[1] * FIGHT_PAINT];
                if !self.paint.ours_lately(q[0], q[2], w.f, PAINT_FRESH)
                    && self
                        .nav
                        .as_ref()
                        .is_none_or(|n| n.grid.takes_ink(q[0], q[1], q[2], n.water))
                {
                    i.shot = Some(Shot::paint(GunClass::Paint, q));
                    i.look = None;
                }
            }
            if !walked && d <= ENGAGE {
                // Near enough, it stands and fires, if it can: below a ledge or behind one, standing here
                // does nothing, and the feet are for what else there is. What comes by itself is not walked
                // to: the walk to it is the time it would have come in, off whatever else there is to do
                let to_me = toward(s.pos, p);
                let coming = s.vel[0] * to_me[0] + s.vel[2] * to_me[1] > FIGHT_COMING;
                i.feet = if d > FIGHT_AT + 1.0 && !coming {
                    Feet::To(s.pos, FIGHT_AT)
                } else if i.shot.is_some_and(|shot| self.can_fire_at(w, &shot)) {
                    i.fires = true;
                    Feet::Stay
                } else {
                    Feet::None
                };
                walked = true;
            }
            out.push(i);
        }
    }

    /// A Big Shot: it walks the shore between its shells and its cannon, 15 s a round, and sends
    /// them to land round the basket whoever is where, so it does not come: it is gone to and shot,
    /// 34 shots from about the reach it stays in, and it is three eggs. Not while it is coming out
    /// of the water with its cannon
    fn big_shot(&self, w: &World, out: &mut Vec<Proposal>) {
        let Some(s) = w.nearest(|s| s.raw.kind == KIND_BIG_SHOT && s.raw.behaviour_state != 255)
        else {
            return;
        };
        if w.me.ink < INK_PAINT {
            return;
        }
        let p = w.pos();
        let d = flat(s.pos, p);
        let mut i = Proposal::new(
            Layer::Work,
            1.2,
            "big_shot",
            format!("hp {} at {d:.1}, {}", s.hp, s.raw.behaviour_state),
        );
        let point = [s.pos[0], s.pos[1] + BIG_SHOT_BODY, s.pos[2]];
        let mut shot = Shot::at(GunClass::Task, s, point, 1.5);
        shot.vel = s.vel;
        i.shot = Some(shot);
        let reach = flat_reach(p[1], point[1], gun::reach() - 1.5);
        i.feet = if d > reach {
            i.swim = w.me.under_feet == 0;
            Feet::To(s.pos, reach - 0.5)
        } else {
            Feet::Stay
        };
        out.push(i);
    }

    /// Low on HP with nothing at the throat: our ink heals fast
    fn heal(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        if w.me.hp >= HP_LOW || w.me.hp < 0 {
            return;
        }
        if fc.next_bite().is_some_and(|c| c.t_bite < 30.0) {
            return;
        }
        // Under a Stinger's beam healing starts too late to help: it does 10 a frame and the feet
        // go across it
        if w.foes.iter().any(|s| {
            s.raw.kind == KIND_STINGER
                && s.raw.behaviour_state == STINGER_SHOT
                && s.raw.target == w.me.slot as i8
        }) {
            return;
        }
        let mut i = Proposal::new(Layer::Guard, 0.2, "heal", format!("hp {}", w.me.hp));
        // A squid only on our ink: it heals nothing elsewhere and walks slower than feet
        i.swim = w.me.under_feet == 0;
        // Hurt badly the way to our ink comes before all shots but at what is about to bite
        i.hurry = w.me.hp <= GUARD_HURT;
        i.feet = if w.me.under_feet == 0 {
            match fc.next_bite().filter(|c| c.t_bite < 90.0) {
                Some(c) => Feet::Dir(toward(c.pos, w.pos())),
                None => Feet::Stay,
            }
        } else {
            Feet::Find(Search::Ours)
        };
        out.push(i);
    }

    /// No egg about: a boss has them, and may be waiting far off (a Flipper-Flopper jumps at most 30 at a time, and
    /// stays where it can't get closer). Over the fight with what has not come yet
    fn hunt(&self, w: &World, out: &mut Vec<Proposal>) {
        if w.held > 0 {
            return;
        }
        // Only what stays where it is: a Flipper throws its rings on the spot when it is far. The
        // others come by themselves or have their own way to them
        let Some(s) = w.nearest(|s| s.raw.kind == KIND_FLIPPER || column_states(s)) else {
            return;
        };
        if flat(s.pos, w.pos()) <= HUNT_NEAR {
            return;
        }
        let mut i = Proposal::new(
            Layer::Work,
            0.8,
            "hunt",
            format!("{} at {:.1}", s.raw.kind, s.dist),
        );
        i.feet = Feet::To(s.pos, HUNT_NEAR);
        out.push(i);
    }

    /// With nothing on: the shortest way to where it waits, and there the feet stay, the ground
    /// round about made ours from where they stand and a squid in the ink when there is none to
    /// make: the player's aim and legs are calm with nothing near
    fn patrol(&self, w: &World, fc: &Forecast, out: &mut Vec<Proposal>) {
        let p = w.pos();
        let mut i = Proposal::new(Layer::Idle, 1.0, "patrol", "");
        i.feet = if finite(self.home) && flat(p, self.home) > PATROL_RADIUS {
            Feet::To(self.home, PATROL_RADIUS)
        } else {
            Feet::Stay
        };
        // Not in a Fish Stick's rain, with nothing to do there: the feet stay on the enemy's ink,
        // tap or no tap
        if let Some(rain) = fc
            .zones
            .iter()
            .find(|z| z.name == "rain" && z.holds(p, 0.5))
        {
            i.feet = Feet::Dir(toward(rain.centre, p));
        }
        // Paint first: nothing on, the ground round about is made ours as the feet go, as the
        // player does. The tank keeps a throw's worth. The aim on the ground is no use with
        // something coming
        let coming = fc.next_bite().is_some_and(|c| c.t_bite < PAINT_CLEAR);
        if w.me.ink > PAINT_KEEPS
            && !coming
            && let Some(q) = self.ground_to_paint(w)
        {
            i.shot = Some(Shot::paint(GunClass::Paint, q));
            i.look = Some(q);
        }
        // Nothing to paint and nowhere to be: in the ink it refills and hides, and off it that is where to go
        if i.shot.is_none() && i.feet == Feet::Stay {
            if w.me.under_feet == 0 {
                i.swim = true;
            } else {
                i.feet = Feet::Find(Search::Ours);
            }
        }
        out.push(i);
    }

    /// Where a paint shot does the most: along each way round the feet, as far as a shot goes at
    /// their level, the ground not known as ours counted, and the far end aimed at, since a shot
    /// paints all its way and its end. None where a shot would add little
    fn ground_to_paint(&self, w: &World) -> Option<[f32; 3]> {
        let p = w.pos();
        let nav = self.nav.as_ref()?;
        let forward = w.view.map_or([1.0, 0.0], |v| v.forward_flat());
        let at = forward[1].atan2(forward[0]);
        let mut best: Option<(f32, [f32; 3])> = None;
        for k in 0..16 {
            let turn = k as f32 * core::f32::consts::FRAC_PI_8;
            let (sin, cos) = (at + turn).sin_cos();
            let (mut new, mut end) = (0.0, None);
            let mut r = PAINT_NEAREST;
            while r <= PAINT_FARTHEST {
                let (x, z) = (p[0] + cos * r, p[2] + sin * r);
                let Some(y) = nav.grid.ground(x, p[1] + 0.5, z) else {
                    break;
                };
                let q = [x, y, z];
                if (y - p[1]).abs() > PAINT_LEVEL || !nav.walk_clear(p, q) {
                    break;
                }
                if nav.grid.takes_ink(x, y, z, nav.water) && !nav.is_shore(x, z) {
                    match self.paint.owner(x, z, w.f).0 {
                        Owner::Ours => {}
                        Owner::Enemy => new += PAINT_ENEMY,
                        Owner::Neither => new += 1.0,
                    }
                    end = Some(q);
                }
                r += 1.0;
            }
            let Some(q) = end else { continue };
            let off = turn.min(core::f32::consts::TAU - turn);
            let score = new - off * PAINT_TURN;
            if new >= PAINT_NEW_LEAST && best.is_none_or(|(b, _)| score > b) {
                best = Some((score, q));
            }
        }
        best.map(|(_, q)| q)
    }
}

/// What the old law asked of `aim_pitch` for a throw at a point, as the sine of its elevation from a
/// point a unit over the feet: kept for the Maws' bomb
fn old_pitch(w: &World, aim: [f32; 3]) -> f32 {
    let p = w.pos();
    let up = aim[1] - (p[1] + 1.0);
    up / (up * up + flat(aim, p).powi(2)).sqrt().max(0.1)
}

/// Whether the aim is on a point, or on a point's bearing and a pitch of its own. How far the
/// camera's pitch is off a wanted `aim_pitch`, degrees; none wanted is none off
fn pitch_off(w: &World, pitch: Option<f32>) -> f32 {
    let now = if w.me.aim_pitch.is_finite() {
        w.me.aim_pitch
    } else {
        0.0
    };
    pitch.map_or(0.0, |wanted| {
        ((wanted - now) * gun::ELEVATION_PER_PITCH).abs()
    })
}

pub(crate) fn aim_on(w: &World, point: [f32; 3], pitch: Option<f32>, degrees: f32) -> bool {
    let Some(v) = w.view else { return false };
    let s = gun::solve(w.pos(), v.forward_flat(), point);
    let wanted = pitch.unwrap_or(s.pitch);
    let now = if w.me.aim_pitch.is_finite() {
        w.me.aim_pitch
    } else {
        0.0
    };
    s.bearing.abs() <= degrees && ((wanted - now) * gun::ELEVATION_PER_PITCH).abs() <= degrees
}

/// How far a bomb still goes into a launcher from: its stands' 10.9 to 14.0 and the throw's slack
pub const FLYFISH_REACH: f32 = 14.5;

/// A place put back into such a ring along the line from its middle, and how far out of it it was
pub(crate) fn into_ring(q: [f32; 3], ring: ([f32; 3], f32, f32)) -> ([f32; 3], f32) {
    let (c, near, far) = ring;
    let r = flat(q, c);
    if r < 1e-3 {
        return (q, near);
    }
    let to = if r > far {
        far
    } else if r < near {
        near
    } else {
        return (q, 0.0);
    };
    let k = to / r;
    (
        [c[0] + (q[0] - c[0]) * k, q[1], c[2] + (q[2] - c[2]) * k],
        (r - to).abs(),
    )
}

/// A Flyfish's launchers alive, the left's and the right's, by their HP's receivers, with their places
fn flyfish_cups(s: &Foe) -> Vec<(bool, [f32; 3])> {
    [0, 1]
        .into_iter()
        .filter(|slot| s.raw.hp[slot + 1] > 0)
        .filter_map(|slot| s.weak(slot).map(|q| (slot == 0, q)))
        .collect()
}

/// Frames from one bomb's release to the next's with the tank at so much when the first goes: the
/// throw's lock, the swim's refill back to a bomb's ink, and R's hold
fn flyfish_again(ink: f32) -> f32 {
    crate::rollout::BOMB_INK_LOCK
        + (2.0 * BOMB_INK - ink).max(0.0) / crate::rollout::TANK_FILLS
        + BOMB_HOLD
}

/// Of a Flyfish's two launchers, whether to bomb the left first: the order whose kills leave fewer
/// of their missiles to leave, each kill a flight after its release and the second's release
/// [`flyfish_again`] after the first's; none for a tie
fn flyfish_left_first(age: f32, first: f32, ink: f32) -> Option<bool> {
    let second = first + flyfish_again(ink);
    let last = FLYFISH_LOW_TO as f32 - age;
    let saved = |ticks: &[f32; 4], release: f32| {
        if release > last {
            return 0;
        }
        let dead = age + release + BOMB_FLIES;
        ticks.iter().filter(|t| **t + 1.0 >= dead).count()
    };
    let left =
        saved(&crate::rollout::SALVO_LEFT, first) + saved(&crate::rollout::SALVO_RIGHT, second);
    let right =
        saved(&crate::rollout::SALVO_RIGHT, first) + saved(&crate::rollout::SALVO_LEFT, second);
    match left.cmp(&right) {
        core::cmp::Ordering::Greater => Some(true),
        core::cmp::Ordering::Less => Some(false),
        core::cmp::Ordering::Equal => None,
    }
}

/// A kill past this many frames from now is none of a move's look, so a wait for a Flyfish's next Shot carries its throw only within it
const WAIT_SHOT_LOOK: f32 = crate::rollout::LOOK_FRAMES as f32;

/// A bomb down into a mouth from feet at a place going at a velocity: the point the camera is to be
/// on and the `aim_pitch`; none with no arc to it. With the feet moving by
/// [`Brain::moving_throw_from`], where they will be as it leaves
pub(crate) fn throw_into(p: [f32; 3], v: [f32; 3], mouth: [f32; 3]) -> Option<([f32; 3], f32)> {
    if v[0].hyp(v[2]) >= MOVING_THROW_FROM {
        return Brain::moving_throw_from(p, v, mouth)
            .map(|m| (m.aim, m.pitch))
            .filter(|m| m.1 >= LOB_PITCH);
    }
    let (far, up) = (flat(mouth, p), flyfish_up(mouth, p[1]));
    [0.0, FLYFISH_THROW_SLACK, -FLYFISH_THROW_SLACK]
        .iter()
        .find_map(|by| gun::bomb_solve(far + by, up))
        .map(|(pitch, _)| (mouth, pitch))
        .filter(|m| m.1 >= LOB_PITCH)
}

const LOB_PITCH: f32 = 0.45;

/// How far over the muzzle a bomb has to be to come over a launcher's rim, from feet at a height
pub(crate) fn flyfish_up(cup: [f32; 3], feet_y: f32) -> f32 {
    cup[1] + FLYFISH_RIM_OVER - (feet_y + gun::MUZZLE_UP)
}

/// How far along the ground the shots come down on a ring at most, from the feet and from a jump's top, by the held weapon's flight: past
/// the straight line's reach a lob gets there, and from higher up further still (a jump while painting a ring paints more)
pub(crate) fn ring_reaches(feet: [f32; 3], centre: [f32; 3]) -> (f32, f32) {
    // From under its level it reaches less far, as a shot up a step does
    let over = gun::MUZZLE_UP + (feet[1] - centre[1]);
    (
        gun::ground_reach(over),
        gun::ground_reach(over + RING_HOP_TOP),
    )
}

/// Points to paint a ring from outside it, as players do: arcs across it around the place shot from,
/// the far one first, since a shot from afar paints all along its flight and a sweep of them lays strips
/// side by side. Only what takes ink and what the shots reach from there: filling that part is enough,
/// and water and grates take none.
pub fn ring_points(nav: Option<&Nav>, centre: [f32; 3], stand: [f32; 3]) -> Vec<[f32; 3]> {
    const REACHES: [f32; 4] = [11.0, 8.5, 6.0, 3.5];
    const STEP: f32 = 0.5;
    let to = toward(stand, centre);
    let middle = to[1].atan2(to[0]);
    let mut out = Vec::new();
    for (row, reach) in REACHES.iter().enumerate() {
        let half = (danger::FLIPPER_RING + 1.0).min(*reach) / *reach;
        let half = half.min(1.0).asin();
        let n = (2.0 * half * reach / STEP).ceil() as i32;
        let line: Vec<i32> = if row % 2 == 0 {
            (0..=n).collect()
        } else {
            (0..=n).rev().collect()
        };
        for k in line {
            let a = middle - half + 2.0 * half * k as f32 / n.max(1) as f32;
            let (x, z) = (stand[0] + a.cos() * reach, stand[2] + a.sin() * reach);
            if flat([x, centre[1], z], centre) > danger::FLIPPER_RING + 0.5 {
                continue;
            }
            match nav {
                Some(nav) => {
                    let Some(y) = nav.grid.ground(x, centre[1], z) else {
                        continue;
                    };
                    let q = [x, y, z];
                    let muzzle = [stand[0], stand[1] + gun::MUZZLE_UP, stand[2]];
                    if (y - centre[1]).abs() <= RING_LEVEL
                        && nav.grid.takes_ink(x, y, z, nav.water)
                        && nav.grid.clear_line(muzzle, [x, y + OVER_GROUND, z])
                    {
                        out.push(q);
                    }
                }
                None => out.push([x, centre[1], z]),
            }
        }
    }
    out
}

/// The place outside a ring to paint it from: the one reaching the most of what takes ink, less a
/// little for the walk there
pub fn ring_stand(nav: Option<&Nav>, centre: [f32; 3], from: [f32; 3]) -> Option<[f32; 3]> {
    let out = danger::FLIPPER_RING + 1.5;
    let Some(nav) = nav else {
        let dir = toward(centre, from);
        return Some([
            centre[0] + dir[0] * out,
            centre[1],
            centre[2] + dir[1] * out,
        ]);
    };
    let mut best: Option<(f32, [f32; 3])> = None;
    for k in 0..16 {
        let a = k as f32 * core::f32::consts::FRAC_PI_8;
        let (x, z) = (centre[0] + a.cos() * out, centre[2] + a.sin() * out);
        let Some(y) = nav.grid.ground(x, centre[1], z) else {
            continue;
        };
        let stand = [x, y, z];
        if (y - centre[1]).abs() > RING_LEVEL || nav.node_at(stand).is_none() || nav.is_shore(x, z)
        {
            continue;
        }
        let reach = ring_points(Some(nav), centre, stand).len() as f32;
        let score =
            reach - flat(stand, from) * RING_WALK_COST - (y - centre[1]).abs() * RING_LEVEL_COST;
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, stand));
        }
    }
    best.map(|(_, stand)| stand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control;
    use crate::terrain::Grid;
    use crate::world::testing::*;
    use crate::world::{KIND_CHUM, Tracker};
    use gameplay_data::state::Row;

    fn brain() -> Brain {
        // A stage around the middle of Spawning Grounds, so that its basket is on it
        let mut grid = Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        Brain::new(Some(Nav::new(grid, 15.0)))
    }

    /// An Eel's head 3 off the feet's west on open ground, all of it the enemy's ink but for our ink where `ours` says: how much of a
    /// corridor's end a place is
    fn cornered_on(ours: impl Fn(f32, f32) -> bool, q: [f32; 3]) -> f32 {
        let mut b = brain();
        for i in -80..80 {
            for k in -80..80 {
                let (x, z) = (i as f32 * 0.5, k as f32 * 0.5);
                b.paint.feet(x, z, if ours(x, z) { 0 } else { 2 }, 1);
            }
        }
        b.eel_cornered(q, [q[0] - 3.0, 15.5, q[2]], None, 2)
    }

    /// The way on from a place goes at each stretch's own ground's pace: the last cell of a patch
    /// of ours, the enemy's ink all round it, is as much a corridor's end as the first cell of the
    /// enemy's next to it, and the start of a long lane of ours is none
    #[test]
    fn a_way_on_from_a_patchs_edge_goes_at_the_paces_of_its_ground_and_not_of_the_place_alone() {
        let patch = |x: f32, z: f32| x.hyp(z) <= 3.0;
        let inside = cornered_on(patch, [2.5, 15.5, 0.0]);
        let outside = cornered_on(patch, [3.5, 15.5, 0.0]);
        assert!(outside > 0.6, "{outside}");
        assert!((inside - outside).abs() < 0.25, "{inside} {outside}");
        let lane = |x: f32, z: f32| (0.0..=30.0).contains(&x) && z.abs() <= 1.0;
        let start = cornered_on(lane, [0.5, 15.5, 0.0]);
        assert!(start < 0.2, "{start}");
    }

    /// A brain whose ground is all ours, so that nothing is there to go and paint
    fn painted() -> Brain {
        let mut b = brain();
        for x in -60..60 {
            for z in -60..60 {
                b.paint.feet(x as f32, z as f32, 0, 1);
            }
        }
        b
    }

    fn see(row: &Row) -> World {
        Tracker::default().see(row).unwrap()
    }

    /// The test row's camera looks along +z with the aim level: a point ahead at the muzzle's height
    /// asks for the pitch of elevation 0
    fn level_row(
        f: u64,
        mut me: gameplay_data::state::Player,
        foes: Vec<gameplay_data::state::Entity>,
    ) -> Row {
        me.aim_pitch = gun::pitch_of(0.0);
        row(f, me, foes)
    }

    #[test]
    fn a_chum_in_range_is_aimed_at_and_shot_once_the_aim_is_on() {
        let me = player([30.0, 15.5, 30.0]);
        // Straight ahead of the muzzle, level with it
        let s = salmonid(KIND_CHUM, [29.76, 15.9, 38.0], 1000);
        let d = brain().decide(&see(&level_row(10, me, vec![s])));
        assert_eq!(d.gun, "fight");
        assert!(d.action.buttons.contains(&"zr"), "{:?}", d.err);
    }

    /// A row of the feet at (30, 15.5, 30) looking along +z, a Chum straight ahead 8 off, and a Steel Eel's head 4 ahead across the line,
    /// its body going west
    fn chum_behind_an_eels_head() -> World {
        let me = player([30.0, 15.5, 30.0]);
        let s = salmonid(KIND_CHUM, [29.76, 15.9, 38.0], 1000);
        let mut e = salmonid(crate::world::KIND_EEL, [30.0, 15.5, 34.0], 5000);
        e.record = 30;
        e.state_time = 600.0;
        let mut r = level_row(10, me, vec![s, e]);
        r.attacks = Some(
            (0..10)
                .map(|k: u16| gameplay_data::state::Attack {
                    position: [30.0 - 1.7 * f32::from(k), 19.0, 34.0],
                    a: [30.0 - 1.7 * f32::from(k), 15.5, 34.0],
                    ..gameplay_data::state::Attack::unknown(
                        gameplay_data::state::ATTACK_EEL_POINT,
                        k,
                    )
                })
                .collect(),
        );
        see(&r)
    }

    /// The trigger is up while the shot the aim as it is would fire meets the Steel Eel's head
    /// before its point ([`Brain::shot_into_eel`]), and down for a point short of the head along
    /// the same aim
    #[test]
    fn the_trigger_is_up_while_the_aim_sends_the_shot_into_the_eels_head() {
        let w = chum_behind_an_eels_head();
        let mut b = brain();
        let _ = b.prepare(&w);
        let at_the_chum = Shot::at(GunClass::Threat, &w.foes[0], [29.76, 16.9, 38.0], 0.9);
        let mut short = at_the_chum;
        short.point = [30.0, 15.5, 31.5];
        short.foe = None;
        short.free = true;
        let into = (
            b.shot_into_eel(&w, &at_the_chum),
            b.shot_into_eel(&w, &short),
        );
        assert_eq!(into, (true, false));
    }

    #[test]
    fn a_chum_out_of_the_cone_is_turned_to_and_not_shot() {
        let me = player([30.0, 15.5, 30.0]);
        let s = salmonid(KIND_CHUM, [38.0, 15.9, 30.0], 1000);
        let d = brain().decide(&see(&level_row(10, me, vec![s])));
        assert_eq!(d.gun, "fight");
        assert!(d.target.is_none(), "{:?} {}", d.target, d.feet);
    }

    #[test]
    fn a_target_a_shot_cannot_reach_is_not_fired_at() {
        let me = player([30.0, 15.5, 30.0]);
        let mut pillar = salmonid(KIND_PILLAR, [30.0, 15.5, 30.0], 320);
        pillar.behaviour_state = PILLAR_ATTACK;
        // The only fish left is far over the head
        pillar.weak[0] = [30.0, 40.0, 30.0];
        let d = brain().decide(&see(&level_row(10, me, vec![pillar])));
        assert_ne!(d.class, Some(GunClass::Task), "{:?}", d.action);
        assert!(d.target.is_none(), "{:?}", d.action);
    }

    #[test]
    fn five_shots_with_no_hp_lost_block_the_target_from_there() {
        let mut b = brain();
        let mut t = Tracker::default();
        let me = player([30.0, 15.5, 30.0]);
        let s = salmonid(KIND_CHUM, [29.76, 15.9, 38.0], 1000);
        let mut last = None;
        for k in 0..60u64 {
            let w = t.see(&level_row(10 + k, me, vec![s])).unwrap();
            last = Some(b.decide(&w));
        }
        assert!(!last.unwrap().action.buttons.contains(&"zr"));
    }

    #[test]
    fn an_empty_tank_does_not_fire_and_goes_for_ink() {
        let mut me = player([30.0, 15.5, 30.0]);
        me.ink = 0.02;
        let s = salmonid(KIND_CHUM, [30.0, 15.5, 35.0], 1000);
        let d = brain().decide(&see(&level_row(10, me, vec![s])));
        assert!(!d.action.buttons.contains(&"zr"));
    }

    #[test]
    fn a_low_tank_on_own_ink_with_nothing_near_is_a_squid() {
        let mut me = player([30.0, 15.5, 30.0]);
        me.ink = 0.1;
        me.under_feet = 0;
        let d = brain().decide(&see(&row(10, me, vec![])));
        assert_eq!(d.feet, "refill");
        assert!(d.action.buttons.contains(&"zl"));
    }

    /// A brain with home 12 off the feet at (30, 30) to the south and our ink on a strip from the feet to it
    fn strip_to_home() -> Brain {
        let mut b = brain();
        b.home = [30.0, 15.5, 42.0];
        for x in 29..=31 {
            for z in 29..=43 {
                b.paint.feet(x as f32, z as f32, 0, 1);
            }
        }
        b
    }

    #[test]
    fn a_low_tank_on_our_ink_swims_toward_the_next_place_along_it_and_does_not_stand() {
        // The tank fills as fast on the move: with nothing biting, the refill goes where the feet
        // are wanted next, home here, as far as our ink goes
        let b = strip_to_home();
        let mut me = player([30.0, 15.5, 30.0]);
        me.ink = 0.1;
        me.under_feet = 0;
        let w = see(&row(10, me, vec![]));
        let mut out = Vec::new();
        b.ink(&w, &Forecast::new(&w), &mut out);
        let i = out.iter().find(|i| i.name == "refill").expect("a refill");
        match i.feet {
            Feet::To(q, _) => assert!(flat(q, b.home) < 1.5, "{q:?} {}", i.why),
            ref f => panic!("{f:?} {}", i.why),
        }
        assert!(i.swim);
        // With no ink of ours that way, it stands where it is ours
        let mut bare = brain();
        bare.home = b.home;
        for x in 29..=31 {
            bare.paint.feet(x as f32, 30.0, 0, 1);
        }
        let mut out = Vec::new();
        bare.ink(&w, &Forecast::new(&w), &mut out);
        let i = out.iter().find(|i| i.name == "refill").expect("a refill");
        assert!(matches!(i.feet, Feet::Stay), "{:?}", i.feet);
    }

    #[test]
    fn with_a_maws_s_kill_first_in_the_plan_the_refill_swims_home_and_not_toward_it() {
        // The refill went to the plan's first task's place, which for a Maws's kill is where it is
        // now
        let mut b = strip_to_home();
        for x in 29..=31 {
            for z in 18..=30 {
                b.paint.feet(x as f32, z as f32, 0, 1);
            }
        }
        let mut me = player([30.0, 15.5, 30.0]);
        me.ink = 0.3;
        me.under_feet = 0;
        let mut maws = salmonid(KIND_MAWS, [30.0, 15.5, 18.0], 12000);
        maws.behaviour_state = 4;
        let w = see(&row(10, me, vec![maws]));
        b.schedule.tasks = vec![crate::schedule::Task::Kill(w.foes[0].key())];
        assert!(b.plan_first(&w).is_some_and(|t| t.comes_to_feet()));
        let mut out = Vec::new();
        b.ink(&w, &Forecast::new(&w), &mut out);
        let i = out.iter().find(|i| i.name == "refill").expect("a refill");
        match i.feet {
            Feet::To(q, _) => assert!(flat(q, b.home) < 1.5, "{q:?}"),
            ref f => panic!("{f:?}"),
        }
    }

    #[test]
    fn a_move_that_swims_and_fires_goes_at_a_walk_firing_in_the_mind() {
        // The previous agent's last gap: a step both swimming and firing went at a squid's 0.17 in
        // the mind, which the drive cannot do. Its first stage, 45 frames, at the walk firing's
        // 0.072 goes 3.2, not 7.7
        let b = painted();
        let mut me = player([30.0, 15.5, 30.0]);
        me.ink = 0.9;
        me.under_feet = 0;
        let chum = salmonid(KIND_CHUM, [30.0, 15.5, 37.0], 1000);
        let w = see(&row(10, me, vec![chum]));
        let mut p = Proposal::new(Layer::Work, 1.0, "point", "");
        p.feet = Feet::To([30.0, 15.5, 50.0], 0.5);
        p.swim = true;
        let foe = &w.foes[0];
        p.shot = Some(Shot::at(
            GunClass::Threat,
            foe,
            [foe.pos[0], foe.pos[1] + BODY, foe.pos[2]],
            CHUM_WIDTH,
        ));
        let (_, o) = b.weighed_for_test(&w, &p);
        let f = o.foresight.feet[0];
        let gone = (f[0] - 30.0).hyp(f[1] - 30.0);
        assert!(
            gone < 4.5,
            "{gone} in the first stage, {:?}",
            o.foresight.ends
        );
    }

    #[test]
    fn with_a_maws_coming_the_refill_swum_home_outweighs_the_refill_standing() {
        // The look's word on it: the same tank by the Maws's rise, and home where its kill's eggs
        // bank at once
        let b = strip_to_home();
        let mut me = player([30.0, 15.5, 30.0]);
        me.ink = 0.3;
        me.under_feet = 0;
        let mut maws = salmonid(KIND_MAWS, [30.0, 15.5, 10.0], 12000);
        maws.behaviour_state = 4;
        let w = see(&row(10, me, vec![maws]));
        let mut out = Vec::new();
        b.ink(&w, &Forecast::new(&w), &mut out);
        let swim = out
            .iter()
            .find(|i| i.name == "refill")
            .expect("a refill")
            .clone();
        assert!(matches!(swim.feet, Feet::To(..)), "{:?}", swim.feet);
        let mut stand = swim.clone();
        stand.feet = Feet::Stay;
        let (swum, _) = b.weighed_for_test(&w, &swim);
        let (stood, _) = b.weighed_for_test(&w, &stand);
        assert!(swum > stood, "swum {swum} stood {stood}");
    }

    #[test]
    fn a_maws_coming_up_under_the_feet_short_of_a_bombs_ink_has_its_throw_proposed_with_the_camera_on_it()
     {
        // Up 0.8 off the feet with the tank at 0.59, nothing proposed for its bomb till 20 frames
        // before its Attack, the camera 145 degrees off it as `away` stepped out; R went down 111
        // off and let go 59 off
        let b = painted();
        let mut me = player([30.0, 15.5, 30.0]);
        me.ink = 0.59;
        me.under_feet = 0;
        let mut maws = salmonid(KIND_MAWS, [30.8, 15.5, 30.0], 12000);
        maws.behaviour_state = MAWS_PRE_ATTACK;
        maws.state_time = 6.0;
        let w = see(&row(1000, me, vec![maws]));
        let fc = Forecast::new(&w);
        let mut out = Vec::new();
        b.maws(&w, &fc, &mut out);
        let i = out
            .iter()
            .find(|i| i.name == "maws_bomb")
            .expect("its throw proposed");
        let look = i.look.expect("the camera on it");
        assert!(flat(look, w.foes[0].pos) < 0.1, "{look:?}");
        assert!(i.swim, "{}", i.why);
        assert!(matches!(i.feet, Feet::To(..)), "{:?}", i.feet);
        assert!(matches!(i.commit, Commit::None), "{:?}", i.commit);
        // With no time left to fill the tank it is not proposed
        let mut late = maws;
        late.state_time = 55.0;
        let w = see(&row(1000, me, vec![late]));
        let mut out = Vec::new();
        b.maws(&w, &Forecast::new(&w), &mut out);
        assert!(out.iter().all(|i| i.name != "maws_bomb"));
    }

    #[test]
    fn a_low_tank_with_an_egg_fills_on_the_swim_home() {
        if !crate::world::testing::tables_here() {
            return;
        }
        // Throw one, carry one: the second egg goes home as a squid, and the tank fills on the way
        let mut me = player([30.0, 15.5, 30.0]);
        me.ink = 0.1;
        me.under_feet = 0;
        let mut r = row(10, me, vec![]);
        r.egg_counts[0].held = 1;
        let d = brain().decide(&see(&r));
        assert_eq!(d.feet, "carry", "{}", d.why);
        assert_ne!(d.action.left_stick.unwrap(), control::stick_rest());
    }

    #[test]
    fn with_an_egg_it_goes_for_the_basket_with_a_far_chum_and_a_snatcher_about() {
        if !crate::world::testing::tables_here() {
            return;
        }
        let me = player([30.0, 15.5, 30.0]);
        let mut r = row(
            10,
            me,
            vec![
                salmonid(KIND_CHUM, [30.0, 15.5, 42.0], 1000),
                salmonid(KIND_SNATCHER, [28.0, 15.5, 32.0], 1000),
            ],
        );
        r.egg_counts[0].held = 1;
        let w = see(&r);
        let d = brain().decide(&w);
        assert_eq!(d.feet, "carry");
        assert_ne!(d.action.left_stick.unwrap(), control::stick_rest());
    }

    /// A world with a Snatcher off with eggs, flying north past the basket, the feet on the other side of it
    fn snatcher_off_past_the_basket(me: [f32; 3]) -> (Brain, World) {
        let mut b = brain();
        let mut tracker = crate::world::Tracker::default();
        let mut w = None;
        for f in 10..=30u64 {
            let mut s = salmonid(
                KIND_SNATCHER,
                [-31.0, 24.5, -20.0 + 0.09 * (f - 10) as f32],
                1000,
            );
            s.behaviour_state = crate::schedule::SNATCHER_FLIES_OFF;
            s.record = 102;
            w = tracker.see(&row(f, player(me), vec![s]));
            if let Some(w) = w.as_ref() {
                b.decide(w);
            }
        }
        (b, w.unwrap())
    }

    /// A Snatcher off with eggs past the basket is cut there: the feet go to a stand by the basket,
    /// not after it, and the gun has its kill in the frames it is in reach from there as it passes,
    /// its eggs coming down by the basket
    #[test]
    fn a_snatcher_off_with_eggs_past_the_basket_is_cut_from_a_stand_by_it() {
        if !crate::world::testing::tables_here() {
            return;
        }
        let (b, w) = snatcher_off_past_the_basket([-20.0, 15.5, -5.0]);
        let basket = w.basket.expect("Spawning Grounds' basket");
        let fc = Forecast::new(&w);
        let i = b
            .proposals(&w, &fc)
            .into_iter()
            .find(|i| i.name == "snatcher")
            .expect("a snatcher proposal");
        let Feet::To(stand, _) = i.feet else {
            panic!("{:?}", i.feet)
        };
        assert!(flat(stand, basket) < 3.0, "{stand:?} {basket:?}");
        assert_eq!(i.shot.and_then(|s| s.foe), Some(w.foes[0].key()));
    }

    #[test]
    fn with_an_egg_and_a_kill_window_the_egg_goes_home() {
        if !tables_here() {
            return;
        }
        let me = player([30.0, 15.5, 30.0]);
        let mut flipper = salmonid(KIND_FLIPPER, [35.0, 15.5, 30.0], 3000);
        flipper.behaviour_state = danger::FLIPPER_DOWN;
        let mut r = row(10, me, vec![flipper]);
        r.egg_counts[0].held = 1;
        let d = brain().decide(&see(&r));
        assert_eq!(d.feet, "carry");
    }

    #[test]
    fn a_fish_stick_with_its_first_fish_down_is_still_alive() {
        let me = player([30.0, 15.5, 30.0]);
        let mut s = salmonid(KIND_PILLAR, [30.0, 15.5, 34.0], 320);
        s.hp = [0, 0, 0];
        s.hp_past = [320, 0, 0, 0, 0];
        s.behaviour_state = PILLAR_ATTACK;
        let d = brain().decide(&see(&row(10, me, vec![s])));
        assert_eq!(d.feet, "pillar_shot");
    }

    /// A Fish Stick on its ground, 4.5 ahead of feet at a stand for it
    fn at_a_fish_stick() -> (gameplay_data::state::Player, gameplay_data::state::Entity) {
        let mut s = salmonid(KIND_PILLAR, [30.0, 15.5, 34.5], 320);
        s.behaviour_state = PILLAR_ATTACK;
        (player([30.0, 15.5, 30.0]), s)
    }

    #[test]
    fn on_a_fish_sticks_side_near_its_top_is_not_on_top() {
        let (mut me, s) = at_a_fish_stick();
        me.position = [30.0, 25.3, 33.5];
        me.under_feet = 0;
        me.normal = [0.0, -0.03, -1.0];
        let d = brain().decide(&see(&row(10, me, vec![s])));
        assert_eq!(d.feet, "pillar");
        me.normal = [0.0, 1.0, 0.0];
        let d = brain().decide(&see(&row(10, me, vec![s])));
        assert_eq!(d.feet, "pillar_top");
    }

    #[test]
    fn on_top_of_a_fish_stick_a_chum_come_up_with_nothing_under_it_has_the_feet_off_it() {
        let (mut me, s) = at_a_fish_stick();
        me.position = [30.0, 25.5, 33.0];
        // Its bite comes before the gun has killed it, and a bite up there is mostly a knock off
        // it, which the look ahead counts for most of a job's end: nothing under it, the way off is
        // the safer one. Its attack is 4 frames under way, facing the feet
        let mut chum = salmonid(KIND_CHUM, [30.0, 25.5, 36.0], 1000);
        chum.record = 100;
        chum.behaviour_state = crate::danger::LESSER_ATTACK;
        chum.state_time = 4.0;
        chum.forward = [0.0, 0.0, -1.0];
        let d = brain().decide(&see(&row(10, me, vec![s, chum])));
        assert_eq!(d.feet, "away", "{} {:?}", d.why, d.rejected);
    }

    /// A stage with a wall 4 high across it, 3 ahead of feet at z 30
    fn before_a_wall() -> Brain {
        let mut grid = Grid::flat(240, 240, 15.5).raised(186, 19.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        Brain::new(Some(Nav::new(grid, 15.0)))
    }

    #[test]
    fn a_fish_stick_on_its_way_has_the_feet_at_its_stand_before_it_lands() {
        let mut s = salmonid(KIND_PILLAR, [-10.0, 22.0, 34.0], 320);
        // Close enough to landing that there is no time for the ground first (with some, the plan paints: `PAINT_SPARE_LEAST`)
        s.behaviour_state = 7;
        s.aim = [30.0, 15.5, 44.0];
        let me = player([30.0, 15.5, 20.0]);
        let mut b = brain();
        let d = b.decide(&see(&row(10, me, vec![s])));
        assert_eq!(d.feet, "pillar_coming", "{}", d.why);
        let stand = b.fish_stand.expect("a place for its fish").stand;
        assert!(flat(stand, [30.0, 15.5, 44.0]) < 11.0, "{stand:?}");
        // There, it waits: nothing else on
        let at = player(stand);
        let d = b.decide(&see(&row(11, at, vec![s])));
        assert_eq!(d.feet, "pillar_coming", "{}", d.why);
        assert!(
            d.action
                .left_stick
                .is_none_or(|k| (k[1] - 1847).abs() < 400),
            "{:?}",
            d.action
        );
        // Gone from the row, or down: it is no longer on its way
        s.hp = [0, -1, -1];
        let d = b.decide(&see(&row(12, at, vec![s])));
        assert_ne!(d.feet, "pillar_coming", "{}", d.why);
    }

    /// An egg coming down from a Fish Stick's kill over its top lands on the top, which is no part
    /// of the map's ground, and one off its edge on the ground
    #[test]
    fn an_egg_coming_down_over_a_fish_sticks_top_lands_on_it_and_not_on_the_floor_under_it() {
        let mut b = brain();
        b.note_column_for_test([30.0, 15.5, 34.5]);
        let mut egg = salmonid(0, [30.6, 27.8, 34.9], 0);
        egg.state = crate::world::EGG_DROPS;
        let at = b.egg_at(&egg);
        assert!(
            (at[1] - (15.5 + PILLAR_TOP + EGG_OVER_TOP)).abs() < 0.01,
            "{at:?}"
        );
        egg.position = [34.5, 27.8, 34.5];
        assert!((b.egg_at(&egg)[1] - 15.5).abs() < 0.01);
    }

    /// Eggs on a Fish Stick's top, a Chum 6 off the feet: the feet go for the climb to them, and at
    /// its stand on our ink short of its paint's ink they fill there as a squid and go on up, the
    /// gun on no fight meanwhile The eggs on a Fish Stick's top are worth to its climb what they
    /// bank, each by when the hands bank it: the climb, then on the top the tank to a throw's ink
    /// and the throw, one after another, and nothing past the wave's end
    #[test]
    fn the_eggs_on_a_fish_sticks_top_are_worth_what_they_bank_before_the_wave_ends() {
        // Three, up in 260 frames with 0.65 of a tank, 30 frames' carry from the top to the basket and 70 up again: about 2.3 eggs with 1000 frames left
        let worth = |eggs, timer| top_eggs_worth(eggs, 260.0, 0.65, timer, 30.0, 70.0);
        let all = worth(3, 1000.0);
        assert!((2.0..3.0).contains(&all), "{all}");
        // With 400 left there is no waiting for ink up there: the first is carried down and banked at 290, the next at 390, the third too late
        let late = worth(3, 400.0);
        assert!((1.5..2.0).contains(&late), "{late}");
        // None in 280
        assert_eq!(worth(3, 280.0), 0.0);
        // One egg is worth less than three
        assert!(worth(1, 1000.0) < all / 2.0);
    }

    /// A small step's top left for its jumps falling short is not a Fish Stick's top 8 over it,
    /// though its axis stands 1.8 off: the climb to the eggs on that top stays
    #[test]
    fn a_small_step_left_beside_a_fish_stick_does_not_leave_the_climb_to_the_eggs_on_its_top() {
        let axis = [30.0, 15.5, 34.5];
        let top = 15.5 + PILLAR_TOP + EGG_OVER_TOP;
        let wait = gameplay_data::state::EGG_WAIT;
        let eggs: Vec<_> = [[30.6, top, 34.9], [29.4, top, 34.2], [30.2, top, 33.8]]
            .iter()
            .enumerate()
            .map(|(k, q)| {
                let mut e = salmonid(0, *q, 0);
                e.record = 70 + k as u16;
                e.state = wait;
                e
            })
            .collect();
        let mut me = player([30.0, 15.5, 29.0]);
        me.under_feet = 0;
        let mut b = painted();
        b.note_column_for_test(axis);
        b.leave_wall([31.25, 17.0, 35.75], 5);
        assert!(b.wall_left([31.25, 17.0, 35.75], 10));
        assert!(!b.wall_left([30.0, 15.5 + PILLAR_TOP, 34.5], 10));
        let mut r = row(10, me, vec![]);
        r.eggs = Some(eggs);
        r.timer_frames = 860;
        let d = b.decide(&see(&r));
        assert_eq!(d.feet, "climb", "{} {:?} {}", d.why, d.rejected, d.sums);
    }

    #[test]
    fn a_chum_on_its_way_is_not_walked_to() {
        let me = player([0.0, 15.5, 0.0]);
        let at = |z: f32| salmonid(KIND_CHUM, [0.0, 15.5, z], 400);
        let mut t = Tracker::default();
        for k in 0..6 {
            t.see(&row(10 + k * 10, me, vec![at(15.0 - k as f32 * 0.77)]));
        }
        let w = t.see(&row(70, me, vec![at(10.4)])).unwrap();
        let mut b = brain();
        b.home = [0.0, 15.5, 0.0];
        let d = b.decide(&w);
        assert_ne!(d.path_left, usize::MAX);
        assert!(
            d.action.left_stick.is_none_or(|s| s[1] < 2500),
            "walks at it: {} {:?}",
            d.feet,
            d.action
        );
    }

    #[test]
    fn hunted_feet_do_not_stop_to_paint_a_wall() {
        let w = see(&row(10, player([30.0, 15.5, 30.0]), vec![]));
        let up = walls::Up::step([30.0, 15.5, 32.5], [30.0, 19.5, 33.5]);
        let mut i = Proposal::new(Layer::Work, 1.0, "test", "");
        i.feet = Feet::Wall(up);
        let d = before_a_wall().drive_for_test(&w, i.clone());
        assert_eq!(d.wall, Some(walls::Stage::Paint), "{}", d.why);
        i.hurry = true;
        let d = before_a_wall().drive_for_test(&w, i);
        assert_eq!(d.wall, None, "{}", d.why);
    }

    #[test]
    fn a_place_held_on_a_wall_is_no_climb_to_its_top_for_the_meters() {
        let w = see(&row(10, player([30.0, 15.5, 30.0]), vec![]));
        let up = walls::Up::step([30.0, 15.5, 32.5], [30.0, 19.5, 33.5]);
        let mut i = Proposal::new(Layer::Work, 1.0, "test", "");
        i.feet = Feet::Wall(up);
        let d = before_a_wall().drive_for_test(&w, i.clone());
        assert_eq!(d.wall_rise, Some(4.0), "{}", d.why);
        let mut held = up;
        held.hold = Some(18.1);
        i.feet = Feet::Wall(held);
        let d = before_a_wall().drive_for_test(&w, i);
        assert!(d.wall.is_some(), "{}", d.why);
        assert_eq!(d.wall_rise, None, "{}", d.why);
    }

    #[test]
    fn stepping_onto_the_enemys_ink_at_speed_it_does_not_hop_slow_it_shoots_along_its_way_and_stuck_it_taps()
     {
        let mut me = player([30.0, 15.5, 30.0]);
        me.under_feet = 2;
        me.velocity = [0.0, 0.0, 0.15];
        let mut go = Proposal::new(Layer::Work, 1.0, "test", "");
        go.feet = Feet::To([30.0, 15.5, 60.0], 1.0);
        let mut b = brain();
        let d = b.drive_for_test(&see(&row(100, me, vec![])), go.clone());
        assert!(!d.action.buttons.contains(&"b"), "{:?}", d.action);
        // Slow: shots along the way, at once and low
        me.velocity = [0.0, 0.0, 0.03];
        let mut b = brain();
        let d = b.drive_for_test(&see(&level_row(100, me, vec![])), go.clone());
        assert!(!d.action.buttons.contains(&"b"), "{:?}", d.action);
        assert_eq!(d.flick, 0);
        assert!(d.fired, "{:?} {:?}", d.err, d.action);
        // Still on it after that long: the tap
        let d = b.drive_for_test(&see(&level_row(140, me, vec![])), go);
        assert_ne!(d.flick, 0, "{:?}", d.action);
    }

    /// A squid at 0.17 with the map's enemy ink 0.8 ahead taps it before the feet are on it, and
    /// its wait for the blot is a stop: never the stick at rest with ZL down, which slides the
    /// squid on onto it
    #[test]
    fn a_squid_with_the_enemys_ink_just_ahead_taps_it_first_and_waits_with_zl_let_go() {
        let mut b = brain();
        // A band of it right across the way, which no route goes round
        for x in -60..60 {
            for z in 20..31 {
                b.paint.feet(x as f32, z as f32, 0, 5);
            }
            for z in 31..40 {
                b.paint.feet(x as f32, z as f32, 2, 5);
            }
        }
        let mut go = Proposal::new(Layer::Work, 1.0, "test", "");
        go.feet = Feet::To([30.0, 15.5, 60.0], 1.0);
        go.swim = true;
        let mut tapped = None;
        // The aim goes where the drive asks, as a camera turning at once would
        let mut pitch = 0.0;
        for f in 100..130 {
            let mut me = player([30.0, 15.5, 30.2]);
            me.under_feet = 0;
            me.motion = 0x96;
            me.aim_pitch = pitch;
            me.velocity = [0.0, 0.0, if f < 103 { 0.17 } else { 0.02 }];
            let d = b.drive_for_test(&see(&row(f, me, vec![])), go.clone());
            if d.err.1.is_finite() {
                pitch = (pitch + d.err.1 / gun::ELEVATION_PER_PITCH).clamp(-1.0, 1.0);
            }
            let rest = d.action.left_stick == Some(control::stick_rest());
            assert!(
                !(rest && d.action.buttons.contains(&"zl")),
                "frame {f}: {:?} edge {:?}",
                d.action,
                d.enemy_edge
            );
            if d.action.buttons.contains(&"zr") {
                tapped.get_or_insert(f);
            }
        }
        assert!(tapped.is_some_and(|f| f <= 120), "{tapped:?}");
    }

    /// A closed loop for the drive's tests: the feet moved by the stick as the camera has it, at a swim on our ink with ZL down, a walk else and a
    /// wade on the enemy's; the camera turned by the drive's error at a hand's rate, the aim's pitch at once; a shot's blot ours 16 frames on,
    /// 1.5 along the aim; the ground under the feet read off that
    struct Loop {
        me: gameplay_data::state::Player,
        forward: [f32; 2],
        /// The most the camera turns a frame, degrees: 0 for one that does not turn
        turn_most: f32,
        /// The enemy's ink: boxes of x and z ranges
        enemy: Vec<([f32; 2], [f32; 2])>,
        /// Shots' blots: where, and from which frame they are ours
        blots: Vec<([f32; 2], u64)>,
    }

    impl Loop {
        fn ground(&self, x: f32, z: f32, f: u64) -> u8 {
            if self
                .blots
                .iter()
                .any(|(c, from)| f >= *from && (c[0] - x).hyp(c[1] - z) < 1.2)
            {
                return 0;
            }
            let enemy = self
                .enemy
                .iter()
                .any(|(xs, zs)| (xs[0]..xs[1]).contains(&x) && (zs[0]..zs[1]).contains(&z));
            if enemy { 2 } else { 0 }
        }

        /// The brain's memory of the ground as it is when the loop starts, as the ink map would have it
        fn tell(&self, b: &mut Brain, f: u64) {
            for x in -60..60 {
                for z in -60..60 {
                    let (x, z) = (x as f32, z as f32);
                    b.paint.feet(x, z, self.ground(x, z, f), f);
                }
            }
        }

        fn row(&mut self, f: u64, foes: Vec<gameplay_data::state::Entity>) -> Row {
            let p = self.me.position;
            self.me.under_feet = self.ground(p[0], p[2], f);
            let mut r = row(f, self.me, foes);
            let [fx, fz] = self.forward;
            r.camera.rotation = [[-fz, 0.0, fx], [0.0, 1.0, 0.0], [-fx, 0.0, -fz]];
            r.camera.position = [p[0] - 4.0 * fx, p[1] + 2.0, p[2] - 4.0 * fz];
            r
        }

        /// One frame of what the decision does, the blots it lands told to the brain as the ink map would
        fn step(&mut self, b: &mut Brain, f: u64, d: &crate::brain::Decision) {
            let [fx, fz] = self.forward;
            let right = [-fz, fx];
            if d.err.0.is_finite() {
                let a = (d.err.0 * control::YAW_GAIN)
                    .clamp(-self.turn_most, self.turn_most)
                    .to_radians();
                self.forward = unit2([
                    fx * a.cos() + right[0] * a.sin(),
                    fz * a.cos() + right[1] * a.sin(),
                ]);
            }
            if d.err.1.is_finite() {
                self.me.aim_pitch =
                    (self.me.aim_pitch + d.err.1 / gun::ELEVATION_PER_PITCH).clamp(-1.0, 1.0);
            }
            let p = self.me.position;
            if d.action.buttons.contains(&"zr") {
                let at = [p[0] + fx * 1.5, p[2] + fz * 1.5];
                self.blots.push((at, f + 16));
                for k in -2..=2 {
                    for j in -2..=2 {
                        let (x, z) = (at[0] + k as f32 * 0.5, at[1] + j as f32 * 0.5);
                        if (x - at[0]).hyp(z - at[1]) < 1.2 {
                            b.paint.feet(x, z, 0, f + 16);
                        }
                    }
                }
            }
            let stick = d.action.left_stick.unwrap_or(control::stick_rest());
            let up = (stick[1] as f32 - control::STICK_REST[1]) / control::STICK_FULL;
            let side = (stick[0] as f32 - control::STICK_REST[0]) / control::STICK_FULL;
            let way = [fx * up + right[0] * side, fz * up + right[1] * side];
            let push = way[0].hyp(way[1]).min(1.0);
            if push < 0.2 {
                self.me.velocity = [0.0; 3];
                return;
            }
            let way = unit2(way);
            let speed = match self.ground(p[0], p[2], f) {
                2 => 0.03,
                _ if d.action.buttons.contains(&"zl") && !d.action.buttons.contains(&"zr") => {
                    crate::brain::SWIM
                }
                _ if d.action.buttons.contains(&"zr") => crate::brain::WALK_FIRING,
                _ => WALK,
            } * push;
            self.me.position = [p[0] + way[0] * speed, p[1], p[2] + way[1] * speed];
            self.me.velocity = [way[0] * speed, 0.0, way[1] * speed];
        }
    }

    /// From the first frame of a Maws's rise under the feet at the edge of the enemy's ink, 61
    /// frames before it comes up, the feet never wait at the edge for a tap: what lands within a
    /// tap's window and its blot was all that ended the wait, and a stop from a swim slides 1.2 to
    /// 1.5 in its 12 frames
    #[test]
    fn a_maws_coming_up_under_the_feet_at_the_enemys_inks_edge_is_not_waited_at_from_its_first_frame()
     {
        let mut b = brain();
        let mut l = Loop {
            me: player([30.0, 15.5, 30.2]),
            forward: [0.0, -1.0],
            turn_most: 0.0,
            enemy: vec![([-60.0, 60.0], [31.0, 32.0])],
            blots: Vec::new(),
        };
        l.me.motion = 0x68;
        l.tell(&mut b, 5);
        let mut maws = salmonid(KIND_MAWS, [30.2, 15.5, 30.0], 12000);
        maws.behaviour_state = MAWS_PRE_ATTACK;
        let mut idle = Proposal::new(Layer::Idle, 0.1, "idle", "");
        idle.feet = Feet::Stay;
        let mut waited = 0;
        for k in 0..15u64 {
            maws.state_time = k as f32;
            let mut w = see(&l.row(100 + k, vec![maws]));
            w.basket = Some([30.0, 16.6, 44.0]);
            let d = b.arbitrate_for_test(&w, vec![idle.clone()]);
            if d.enemy_edge.is_some_and(|e| e <= 1.0)
                && d.action.left_stick == Some(control::stick_rest())
            {
                waited += 1;
            }
            l.step(&mut b, 100 + k, &d);
        }
        assert_eq!(waited, 0, "at {:?}", l.me.position);
    }

    /// A Maws come up under the feet at the edge of the enemy's ink, the way the look goes being
    /// over it and the aim never coming onto a tap: no wait at the edge, which its rise does not
    /// leave time for, the feet along the edge as the look's own go and out of its swallow before
    /// it comes up
    #[test]
    fn a_maws_coming_up_under_the_feet_at_the_enemys_inks_edge_is_left_before_it_comes_up() {
        let mut b = brain();
        let mut l = Loop {
            me: player([30.0, 15.5, 30.2]),
            // Looking back, and stuck there
            forward: [0.0, -1.0],
            turn_most: 0.0,
            enemy: vec![([-60.0, 60.0], [31.0, 32.0])],
            blots: Vec::new(),
        };
        l.me.motion = 0x68;
        l.tell(&mut b, 5);
        let mut maws = salmonid(KIND_MAWS, [30.2, 15.5, 30.0], 12000);
        maws.behaviour_state = MAWS_PRE_ATTACK;
        let mut idle = Proposal::new(Layer::Idle, 0.1, "idle", "");
        idle.feet = Feet::Stay;
        let mut waited = 0;
        for k in 15..61u64 {
            maws.state_time = k as f32;
            let mut w = see(&l.row(100 + k, vec![maws]));
            // Home past the ink, where the look's ways go
            w.basket = Some([30.0, 16.6, 44.0]);
            let d = b.arbitrate_for_test(&w, vec![idle.clone()]);
            if d.enemy_edge.is_some_and(|e| e <= 1.0)
                && d.action.left_stick == Some(control::stick_rest())
            {
                waited += 1;
            }
            l.step(&mut b, 100 + k, &d);
        }
        let off = flat(l.me.position, maws.position);
        assert!(
            off > MAWS_SWALLOW + 0.5,
            "{off:.2} off at {:?}, {waited} frames waiting at the edge",
            l.me.position
        );
    }

    /// A climb under way up a wall too high for a jump is held: with its paint done and the feet at
    /// its foot, the look's other ways go only by beating it by the switch margin, and it goes on
    /// up
    #[test]
    fn a_climb_under_way_up_a_high_wall_is_held_and_goes_on_up() {
        let grid = Grid::flat(120, 120, 15.5).raised(80, 19.5);
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        for x in 0..60 {
            for z in 0..60 {
                b.paint.feet(x as f32, z as f32, 0, 1);
            }
        }
        let mut me = player([30.0, 15.5, 39.0]);
        me.under_feet = 0;
        // A Chum far off, so that the look runs
        let chum = salmonid(KIND_CHUM, [30.0, 15.5, 22.0], 1000);
        let up = walls::Up::step([30.0, 15.5, 39.75], [30.0, 19.5, 40.25]);
        b.wall = Some(walls::WallMove::new(up, 90).painted_again(90));
        let mut held = 0;
        let mut why = String::new();
        for f in 100..110u64 {
            let d = b.decide(&see(&row(f, me, vec![chum])));
            if d.feet == crate::rollout::CLIMB && d.wall == Some(walls::Stage::Swim) {
                held += 1;
            }
            why = format!("{} {:?} | {}", d.feet, d.wall, d.sums);
        }
        assert!(held >= 9, "{held}: {why}");
    }

    /// A climb's swim with the feet at its foot in the enemy's ink taps the foot first, at once: a
    /// squid swims nowhere there, up the wall or on
    #[test]
    fn a_climbs_swim_at_its_foot_in_the_enemys_ink_taps_the_foot_first() {
        let grid = Grid::flat(120, 120, 15.5).raised(80, 19.5);
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        for x in 0..60 {
            for z in 0..60 {
                b.paint.feet(x as f32, z as f32, 0, 1);
            }
        }
        let mut me = player([30.0, 15.5, 39.0]);
        me.under_feet = 2;
        me.in_enemy_ink = 1;
        let chum = salmonid(KIND_CHUM, [30.0, 15.5, 22.0], 1000);
        let up = walls::Up::step([30.0, 15.5, 39.75], [30.0, 19.5, 40.25]);
        b.wall = Some(walls::WallMove::new(up, 90).painted_again(90));
        let mut first = None;
        let mut why = String::new();
        for f in 100..112u64 {
            let d = b.decide(&see(&row(f, me, vec![chum])));
            if d.flick > 0 && first.is_none() {
                first = Some(f - 100);
            }
            why = format!("{} {:?} flick {} | {}", d.feet, d.wall, d.flick, d.sums);
        }
        assert!(first.is_some_and(|k| k <= 2), "{first:?}: {why}");
    }

    #[test]
    fn on_the_enemys_ink_with_the_aim_on_what_comes_the_shots_go_before_a_tap() {
        let mut me = player([30.0, 15.5, 30.0]);
        me.under_feet = 2;
        let ahead = salmonid(KIND_CHUM, [29.76, 15.9, 38.0], 1000);
        let d = brain().decide(&see(&level_row(10, me, vec![ahead])));
        assert_eq!(d.flick, 0);
    }

    #[test]
    fn going_over_our_ink_it_swims_with_no_shot_and_a_shot_of_its_own_task_goes_on_foot() {
        let mut me = player([30.0, 15.5, 30.0]);
        me.under_feet = 0;
        let s = salmonid(KIND_CHUM, [29.76, 15.9, 58.0], 1000);
        let drive = |own: bool| {
            let mut b = brain();
            for k in 0..12 {
                b.paint.shot(30.0, 30.0 + k as f32, 5);
            }
            let w = see(&level_row(22, me, vec![s]));
            let mut i = Proposal::new(Layer::Fight, 1.0, "test", "");
            i.feet = Feet::Dir([0.0, 1.0]);
            // A shot of its own task, which the look has nothing of and leaves to it (a lesser's shot is the look's: what its gun goes on)
            if own {
                i.shot = Some(Shot::paint(GunClass::Task, [29.76, 15.5, 38.0]));
            }
            b.drive_for_test(&w, i).action.buttons
        };
        let swim = drive(false);
        assert!(swim.contains(&"zl") && !swim.contains(&"zr"), "{swim:?}");
        let fire = drive(true);
        assert!(fire.contains(&"zr") && !fire.contains(&"zl"), "{fire:?}");
    }

    #[test]
    fn a_doubtful_cell_ahead_does_not_end_a_swim_and_a_stretch_of_bare_ground_does() {
        let mut me = player([30.0, 15.5, 30.0]);
        me.under_feet = 0;
        me.velocity = [0.0, 0.0, 0.17];
        let swims = |gap: core::ops::Range<i32>| {
            let mut b = brain();
            for k in 0..40 {
                if !gap.contains(&k) {
                    b.paint.feet(30.0, 30.0 + k as f32, 0, 5);
                }
            }
            let w = see(&level_row(22, me, vec![]));
            let mut i = Proposal::new(Layer::Work, 1.0, "test", "");
            i.feet = Feet::Dir([0.0, 1.0]);
            // Was a squid already
            b.drive_for_test(&w, i.clone());
            let w = see(&level_row(23, me, vec![]));
            b.drive_for_test(&w, i).action.buttons.contains(&"zl")
        };
        assert!(swims(40..40));
        // One unit it cannot speak for, ahead
        assert!(swims(2..3));
    }

    #[test]
    fn two_chums_near_are_shot_with_the_trigger_held_and_no_swim_in_it() {
        // Two Chums coming, ours all round, the aim on the nearer
        let mut me = player([30.0, 15.5, 30.0]);
        me.under_feet = 0;
        let chums = |f: u64| {
            let mut near = salmonid(KIND_CHUM, [30.0, 15.5, 36.0], 1000);
            near.record = 1;
            let mut far = salmonid(KIND_CHUM, [29.0, 15.5, 37.0], 1000);
            far.record = 2;
            level_row(f, me, vec![near, far])
        };
        let mut b = brain();
        for x in 20..40 {
            for z in 15..45 {
                b.paint.feet(x as f32, z as f32, 0, 5);
            }
        }
        let (mut zl, mut zr) = (0, 0);
        for f in 100..144 {
            let d = b.decide(&see(&chums(f)));
            zl += i32::from(d.action.buttons.contains(&"zl"));
            zr += i32::from(d.action.buttons.contains(&"zr"));
        }
        assert!(zl == 0 && zr >= 40, "swim {zl} shots {zr}");
    }

    #[test]
    fn up_the_wall_is_among_the_places_looked_at_when_what_comes_has_the_feet_against_it() {
        let me = player([30.0, 15.5, 32.0]);
        let foes: Vec<_> = (0..5)
            .map(|k| {
                let mut chum = salmonid(KIND_CHUM, [27.0 + k as f32 * 1.5, 15.5, 27.0], 1000);
                chum.record = 2 + k as u16;
                chum
            })
            .collect();
        let mut b = before_a_wall();
        b.decide(&see(&row(100, me, foes)));
        let up = b.places.iter().find(|d| d.up).expect("a place up the wall");
        assert!(up.at[1] > 18.0 && up.frames > 30.0, "{up:?}");
    }

    #[test]
    fn a_squid_told_to_stop_cancels_its_slide_with_r_or_with_the_shot_it_has() {
        let (mut b, w) = at_speed_on_our_ink();
        let mut stop = Proposal::new(Layer::Work, 1.0, "test", "");
        stop.feet = Feet::Stay;
        // With nothing to fire at: R, no bomb: ZL back with R down, R let go under it once it is a squid again
        let at = |me: gameplay_data::state::Player, f| see(&row(f, me, vec![]));
        let buttons = |d: crate::brain::Decision| d.action.buttons;
        let line = buttons(b.drive_for_test(&w, stop.clone()));
        assert_eq!(line, vec!["r"]);
        let mut stance = w.me;
        stance.motion = 0x55;
        let line = buttons(b.drive_for_test(&at(stance, 107), stop.clone()));
        assert_eq!(line, vec!["r"]);
        let line = buttons(b.drive_for_test(&at(stance, 108), stop.clone()));
        assert!(line.contains(&"r") && line.contains(&"zl"), "{line:?}");
        // A squid again before frame 11: R stays down, since R let go before 11 frames throws the bomb
        let line = buttons(b.drive_for_test(&at(w.me, 110), stop.clone()));
        assert!(line.contains(&"r") && line.contains(&"zl"), "{line:?}");
        // Not a squid yet: R stays down, however long: let go now it is a bomb
        let line = buttons(b.drive_for_test(&at(stance, 130), stop.clone()));
        assert!(line.contains(&"r") && line.contains(&"zl"), "{line:?}");
        let line = buttons(b.drive_for_test(&at(w.me, 131), stop.clone()));
        assert_eq!(line, vec!["zl"]);
        // With a shot to fire: the shot
        let (mut b, w) = at_speed_on_our_ink();
        let mut shoot = stop.clone();
        shoot.shot = Some(Shot::paint(GunClass::Task, [30.0, 18.0, 36.0]));
        let d = b.drive_for_test(&w, shoot.clone());
        assert!(d.action.buttons.contains(&"zr"), "{:?}", d.action);
        // And for some frames after a shot none: its lock on the feet keeps the stance off
        let d = b.drive_for_test(&at(w.me, 112), stop.clone());
        assert!(!d.action.buttons.contains(&"r"), "{:?}", d.action);
        // Slow, or walking: nothing
        let (mut b, w) = at_speed_on_our_ink();
        let mut slow = w.me;
        slow.velocity = [0.0, 0.0, 0.02];
        let d = b.drive_for_test(&see(&row(101, slow, vec![])), stop);
        assert!(!d.action.buttons.contains(&"zr"), "{:?}", d.action);
        assert!(!d.action.buttons.contains(&"r"), "{:?}", d.action);
    }

    #[test]
    fn falling_over_the_sea_the_feet_keep_zl_down_and_fire_at_nothing() {
        // In the air over the sea short of the land with a Chum on it 6 off: the way back over
        // land, a squid's air
        let mut grid = Grid::flat(240, 240, 13.0).raised(130, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        let mut me = player([30.0, 16.2, 3.5]);
        me.under_feet = crate::walls::AIR;
        me.velocity = [0.0, -0.05, 0.08];
        me.motion = 0x96;
        let chum = salmonid(KIND_CHUM, [29.8, 15.5, 6.8], 1000);
        let mut d = b.decide(&see(&level_row(10, me, vec![chum])));
        for f in 11..16 {
            d = b.decide(&see(&level_row(f, me, vec![chum])));
            assert!(
                !d.action.buttons.contains(&"zr"),
                "{f} {:?} {} {}",
                d.action.buttons,
                d.feet,
                d.gun
            );
        }
        assert_eq!(d.feet, "land", "{}", d.why);
        assert!(d.action.buttons.contains(&"zl"), "{:?}", d.action.buttons);
        assert!(!d.action.buttons.contains(&"zr"), "{:?}", d.action.buttons);
    }

    #[test]
    fn a_cancel_keeps_the_squid_in_the_air_and_none_begins_there() {
        let (mut b, w) = at_speed_on_our_ink();
        let mut stop = Proposal::new(Layer::Work, 1.0, "test", "");
        stop.feet = Feet::Stay;
        let at = |me: gameplay_data::state::Player, f| see(&row(f, me, vec![]));
        // Begun on the ground, then off a ledge or a jump the rows took: ZL at once with R still
        // down, the squid's flight kept
        assert_eq!(b.drive_for_test(&w, stop.clone()).action.buttons, vec!["r"]);
        let mut air = w.me;
        air.under_feet = crate::walls::AIR;
        air.motion = 0x55;
        let line = b.drive_for_test(&at(air, 102), stop.clone()).action.buttons;
        assert!(line.contains(&"r") && line.contains(&"zl"), "{line:?}");
        // In the air from the first: no cancel, there being no ground speed to take
        let (mut b, w) = at_speed_on_our_ink();
        let mut air = w.me;
        air.under_feet = crate::walls::AIR;
        let line = b.drive_for_test(&at(air, 101), stop).action.buttons;
        assert!(!line.contains(&"r"), "{line:?}");
    }

    /// A squid at full speed on our ink, along +z, the feet having been told to go that way
    fn at_speed_on_our_ink() -> (Brain, World) {
        let mut b = brain();
        let mut me = player([30.0, 15.5, 30.0]);
        me.under_feet = 0;
        me.velocity = [0.0, 0.0, 0.19];
        me.motion = 0x96;
        let w = see(&row(100, me, vec![]));
        for k in 0..12 {
            b.paint.feet(30.0, 31.0 + k as f32, 0, 5);
        }
        let mut go = Proposal::new(Layer::Work, 1.0, "test", "");
        go.feet = Feet::Dir([0.0, 1.0]);
        go.swim = true;
        assert!(b.drive_for_test(&w, go).action.buttons.contains(&"zl"));
        (b, w)
    }

    #[test]
    fn a_short_way_back_turns_with_r_where_a_long_one_rolls() {
        let (mut b, w) = swimming_back();
        // Nearer than a roll's arc: R, and no roll
        let mut i = Proposal::new(Layer::Work, 1.0, "test", "");
        i.feet = Feet::To([30.0, 15.5, 25.0], 1.0);
        i.swim = true;
        // With an egg it has no stance
        b.drive_for_test(&w, i.clone());
        assert_eq!(b.rolls, 0);
        let mut me = w.me;
        let (mut b, _) = swimming_back();
        me.under_feet = 0;
        me.motion = 0x96;
        let free = see(&row(100, me, vec![]));
        let mut on = Proposal::new(Layer::Work, 1.0, "test", "");
        on.feet = Feet::Dir([0.0, 1.0]);
        on.swim = true;
        b.drive_for_test(&free, on);
        let d = b.drive_for_test(&free, i);
        assert_eq!(b.rolls, 0);
        assert!(d.action.buttons.contains(&"r"), "{:?}", d.action);
        assert!(!d.action.buttons.contains(&"zl"), "{:?}", d.action);
    }

    #[test]
    fn a_stopped_scrapper_far_from_home_is_left_for_home() {
        if !crate::world::testing::tables_here() {
            return;
        }
        // 65 off the basket, the plan brings it home to be killed there: no shots here to down it
        let me = player([30.0, 15.5, 30.0]);
        let mut scrapper = salmonid(KIND_SCRAPPER, [29.76, 15.5, 37.0], 5000);
        scrapper.behaviour_state = SCRAPPER_STOPPED;
        scrapper.forward = [0.0, 0.0, -1.0];
        let d = brain().decide(&see(&level_row(10, me, vec![scrapper])));
        assert!(d.schedule.contains("lure"), "{}", d.schedule);
        assert_ne!(d.gun, "scrapper_front", "{}", d.why);
    }

    #[test]
    fn a_stopped_scrapper_with_a_wall_behind_it_is_shot_from_where_its_rear_will_have_ground() {
        // Its rear would point up onto the raised part: from the low ground; the feet go round to shoot along the edge
        let mut scrapper = salmonid(KIND_SCRAPPER, [30.0, 15.5, 30.0], 5000);
        scrapper.behaviour_state = SCRAPPER_STOPPED;
        scrapper.forward = [0.0, 0.0, -1.0];
        let me = player([30.0, 15.5, 24.0]);
        let mut b = before_a_wall();
        // By the basket, where it is to be killed
        let at_home = |mut w: World| {
            w.basket = Some([36.0, 15.5, 30.0]);
            w
        };
        let d = b.decide(&at_home(see(&row(10, me, vec![scrapper]))));
        assert_eq!(
            d.feet, "scrapper_front",
            "{} {} {:?} {}",
            d.schedule, d.why, d.rejected, d.sums
        );
        let q = b.front_stand.expect("another place");
        assert!(q[2] > 27.0, "{q:?}");
        // From there, nothing more to plan, and the gun on it: standing, or backing as it fires, which the look weighs alike as long as its rear
        // keeps ground behind it where the feet are when it goes down (`stands::rear_has_ground`)
        let d = b.decide(&at_home(see(&row(11, player(q), vec![scrapper]))));
        assert_eq!(d.gun, "scrapper_front", "{} {}", d.feet, d.why);
        assert!(b.front_stand.is_none(), "{:?}", b.front_stand);
    }

    #[test]
    fn in_front_of_a_downed_scrapper_the_feet_go_round_to_a_place_behind_it_and_fire_from_there() {
        let mut scrapper = salmonid(KIND_SCRAPPER, [30.0, 15.5, 37.0], 5000);
        scrapper.behaviour_state = SCRAPPER_DOWNED;
        scrapper.forward = [0.0, 0.0, -1.0];
        let me = player([30.0, 15.5, 32.0]);
        let mut b = brain();
        let d = b.decide(&see(&row(10, me, vec![scrapper])));
        assert_eq!(d.feet, "scrapper_rear");
        let stand = b.rear_plan.expect("a place behind it").stand;
        assert!(stand[2] > 37.0, "{stand:?}");
        assert!(
            d.action.left_stick != Some(control::stick_rest()),
            "{:?}",
            d.action
        );
        // Behind it, it stands and the gun is on its driver
        let d = b.decide(&see(&row(11, player(stand), vec![scrapper])));
        // Or backing as it fires, the gun on its driver all the same, which the sum may weigh the better
        assert!(
            d.feet == "scrapper_rear" || (d.feet == "clear" && d.gun == "scrapper_rear"),
            "{} {} {:?}",
            d.feet,
            d.why,
            d.rejected
        );
        assert_eq!(d.class, Some(GunClass::Window), "{}", d.why);
    }

    #[test]
    fn on_a_fish_sticks_far_side_an_egg_goes_from_the_rim_nearest_the_basket() {
        if !tables_here() {
            return;
        }
        let (mut me, s) = at_a_fish_stick();
        // The far side from the basket, which lies toward -x of this column
        me.position = [30.9, 25.5, 34.5];
        me.aim_pitch = -0.5;
        let mut r = row(10, me, vec![s]);
        r.egg_counts[0].held = 1;
        let d = brain().decide(&see(&r));
        assert_eq!(d.feet, "carry");
        assert!(!d.action.buttons.contains(&"a"), "{:?}", d.action);
        assert_ne!(d.action.left_stick, Some(control::stick_rest()));
    }

    #[test]
    fn a_throw_once_a_went_keeps_the_camera_from_what_comes_till_the_egg_has_gone() {
        let (mut me, s) = at_a_fish_stick();
        me.position = [29.0, 25.5, 34.5];
        // A Chum come up onto the top, about to bite
        let chum = salmonid(KIND_CHUM, [29.0, 25.5, 36.0], 1000);
        let mut b = brain();
        b.throw_under_way = Some((26, [0.0, 18.0, 34.5], Some(-0.5)));
        let mut r = row(16, me, vec![s, chum]);
        r.egg_counts[0].held = 1;
        let d = b.decide(&see(&r));
        assert!(d.action.buttons.contains(&"a"), "{:?}", d.action);
        assert_eq!(d.class, None, "{}", d.why);
        assert!(b.throw_under_way.is_some());
        // Gone: the gun is free again
        let d = b.decide(&see(&row(17, me, vec![s, chum])));
        assert!(!d.action.buttons.contains(&"a"), "{:?}", d.action);
        assert!(b.throw_under_way.is_none());
        assert_eq!(d.class, Some(GunClass::Throat), "{}", d.why);
    }

    #[test]
    fn under_a_stingers_beam_low_on_hp_the_feet_go_across_it_and_do_not_stop_to_heal() {
        let mut me = player([30.0, 15.5, 30.0]);
        me.hp = 300;
        me.under_feet = 0;
        let mut s = salmonid(KIND_STINGER, [30.0, 15.5, 58.0], 600);
        s.behaviour_state = STINGER_SHOT;
        s.target = 0;
        let d = brain().decide(&see(&row(10, me, vec![s])));
        assert_eq!(d.feet, "stinger_beam", "{} {:?}", d.why, d.rejected);
        assert_ne!(d.action.left_stick, Some(control::stick_rest()));
    }

    #[test]
    fn eggs_beside_the_feet_on_a_fish_sticks_top_come_before_all_else_whatever_is_under_it() {
        if !tables_here() {
            return;
        }
        let (mut me, s) = at_a_fish_stick();
        me.position = [30.0, 25.5, 34.5];
        let mut steelhead = salmonid(KIND_STEELHEAD, [30.0, 15.5, 62.0], 3000);
        steelhead.behaviour_state = 4;
        let mut foes = vec![s, steelhead];
        for k in 0..8 {
            foes.push(salmonid(
                KIND_CHUM,
                [29.0 + 0.3 * k as f32, 15.5, 33.0],
                1000,
            ));
        }
        let mut b = brain();
        b.decide(&see(&row(10, me, foes.clone())));
        let mut egg = salmonid(0, [31.2, 25.5, 34.5], 0);
        egg.state = EGG_WAIT;
        let mut r = row(11, me, foes);
        r.eggs = Some(vec![egg]);
        let d = b.decide(&see(&r));
        assert!(
            matches!(
                b.schedule.tasks.first(),
                Some(crate::schedule::Task::Fetch(_))
            ),
            "{:?}",
            b.schedule.tasks
        );
        assert_ne!(d.feet, "away", "{} {:?}", d.why, d.rejected);
    }

    #[test]
    fn on_a_fish_sticks_top_low_on_ink_the_feet_walk_to_the_rim_and_only_then_fill_as_a_squid() {
        if !tables_here() {
            return;
        }
        let (mut me, mut s) = at_a_fish_stick();
        // A column 10.4 from the basket, as it was: a squid on its way to the rim slides over the
        // edge
        let basket = see(&row(10, me, vec![s])).basket.expect("a basket");
        let to = [0.866, 0.5];
        s.position = [
            basket[0] - to[0] * 10.4,
            basket[1],
            basket[2] - to[1] * 10.4,
        ];
        let top = basket[1] + PILLAR_TOP;
        me.under_feet = 0;
        me.ink = 0.4;
        me.position = [s.position[0], top, s.position[2]];
        let mut r = row(10, me, vec![s]);
        r.egg_counts[0].held = 1;
        let d = brain().decide(&see(&r));
        assert_eq!(d.feet, "carry", "{}", d.why);
        assert!(!d.action.buttons.contains(&"zl"), "{:?}", d.action);
        assert_ne!(d.action.left_stick, Some(control::stick_rest()));
        // There: no way to go, and the tank fills
        me.position = [
            s.position[0] + to[0] * TOP_THROW_RIM,
            top,
            s.position[2] + to[1] * TOP_THROW_RIM,
        ];
        let mut r = row(10, me, vec![s]);
        r.egg_counts[0].held = 1;
        let d = brain().decide(&see(&r));
        assert_eq!(d.feet, "carry", "{}", d.why);
        // As a squid, unless a shot of the top's at the fish on it already passes through them by its flight, which goes first
        assert!(
            d.action.buttons.contains(&"zl")
                || (d.gun == "pillar_top" && d.action.buttons.contains(&"zr")),
            "{:?} gun {} target {:?}",
            d.action,
            d.gun,
            d.target
        );
    }

    /// Ground from z 33 on, the sea before it, the feet on its edge
    fn at_the_sea_s_edge() -> (Brain, gameplay_data::state::Player) {
        let mut grid = Grid::flat(240, 240, 14.0).raised(186, 19.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let mut me = player([0.0, 19.5, 33.5]);
        me.under_feet = 0;
        (Brain::new(Some(Nav::new(grid, 15.0))), me)
    }

    #[test]
    fn a_fish_stick_s_circle_is_in_reach_from_a_height_and_from_a_ring_on_the_level() {
        let axis = [0.0, 15.5, 0.0];
        // The player's: 10 off and 3.9 up, 8 off on the level
        assert!(crate::stands::fish_in_reach(axis, [10.0, 19.4, 0.0]).is_some());
        assert!(crate::stands::fish_in_reach(axis, [8.0, 15.5, 0.0]).is_some());
        // Too far on the level, or far too far from a height
        assert!(crate::stands::fish_in_reach(axis, [12.0, 15.5, 0.0]).is_none());
        assert!(crate::stands::fish_in_reach(axis, [20.0, 19.4, 0.0]).is_none());
    }

    #[test]
    fn a_fish_stick_in_reach_is_shot_from_off_it_the_trigger_held_with_no_fish_at_the_spot() {
        let (mut me, s) = at_a_fish_stick();
        let side = toward(s.position, me.position);
        me.position = [
            s.position[0] + side[0] * 8.0,
            s.position[1],
            s.position[2] + side[1] * 8.0,
        ];
        let mut b = brain();
        let d = b.decide(&see(&row(10, me, vec![s])));
        assert_eq!(d.feet, "pillar_shot", "{} {:?}", d.why, d.rejected);
    }

    #[test]
    fn what_the_gun_has_all_but_killed_it_finishes_when_the_feet_go_elsewhere() {
        let me = player([30.0, 15.5, 30.0]);
        let mut chum = salmonid(KIND_CHUM, [29.76, 15.9, 36.0], 300);
        let w = see(&level_row(10, me, vec![chum]));
        let mut b = brain();
        let mut fight = Proposal::new(Layer::Fight, 1.0, "fight", "");
        fight.shot = Some(Shot::at(GunClass::Threat, &w.foes[0], chum.position, 1.0));
        let d = b.arbitrate_for_test(&w, vec![fight]);
        assert!(d.action.buttons.contains(&"zr"), "{:?}", d.action);
        // Next, nothing asks for a shot, and the feet would go
        chum.position[2] += 0.05;
        let w = see(&level_row(11, me, vec![chum]));
        let mut go = Proposal::new(Layer::Survive, 1.0, "knocked", "");
        go.feet = Feet::Dir([1.0, 0.0]);
        go.swim = true;
        let d = b.arbitrate_for_test(&w, vec![go]);
        assert_eq!(d.gun, crate::brain::FINISH, "{:?}", d.action);
        assert!(d.action.buttons.contains(&"zr"), "{:?}", d.action);
    }

    #[test]
    fn a_shot_goes_as_far_as_its_flight_and_no_further() {
        // Past the table's 11.72 along the line, on the level: the shot's fall gets there
        let me = player([30.0, 15.5, 30.0]);
        let s = salmonid(KIND_STEELHEAD, [30.0, 15.5, 42.4], 3000);
        let w = see(&level_row(10, me, vec![s]));
        let b = brain();
        let shot = Shot::at(GunClass::Window, &w.foes[0], [30.0, 16.5, 42.4], 1.0);
        assert!(b.can_fire_at(&w, &shot));
        // And past where any elevation comes down, nothing
        let s = salmonid(KIND_STEELHEAD, [30.0, 15.5, 44.5], 3000);
        let w = see(&level_row(11, me, vec![s]));
        let mut shot = Shot::at(GunClass::Window, &w.foes[0], [30.0, 16.5, 44.5], 1.0);
        assert!(!b.can_fire_at(&w, &shot));
        shot.window = Some((0.0, 30.0));
        assert!(!b.can_fire_at(&w, &shot));
        // From high ground over it, the same distance is in reach
        let me = player([30.0, 19.5, 30.0]);
        let w = see(&level_row(12, me, vec![s]));
        let shot = Shot::at(GunClass::Window, &w.foes[0], [30.0, 16.5, 44.5], 1.0);
        assert!(b.can_fire_at(&w, &shot));
    }

    #[test]
    fn a_shot_on_the_swim_goes_with_zl_still_down_and_a_shot_from_a_stand_without() {
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 0;
        me.motion = 0x96;
        me.velocity = [0.0, 0.0, 0.17];
        let mut b = Brain::new(None);
        let mut i = Proposal::new(Layer::Work, 1.0, "go", "");
        i.feet = Feet::To([0.0, 15.5, 40.0], 1.0);
        i.swim = true;
        // Swimming on our ink, then ground that is not ours ahead: the shot goes down with ZL
        b.was_swimming = true;
        b.way_paint_until = 11;
        b.way_rest_until = 20;
        b.way_reach = 0.6;
        // With the aim level it swims on, for the shot to go down at the feet
        me.aim_pitch = 0.0;
        let d = b.drive_for_test(&see(&row(10, me, vec![])), i.clone());
        assert!(!d.action.buttons.contains(&"zr"), "{:?}", d.action);
        assert!(d.action.buttons.contains(&"zl"), "{:?}", d.action);
        // The aim nearly at its lowest: the trigger, a tap from then on, with ZL
        me.aim_pitch = -0.89;
        b.was_swimming = true;
        b.way_paint_until = 11;
        let d = b.drive_for_test(&see(&row(10, me, vec![])), i.clone());
        assert!(d.action.buttons.contains(&"zr"), "{:?}", d.action);
        assert!(d.action.buttons.contains(&"zl"), "{:?}", d.action);
        assert_eq!(b.way_paint_until, 12);
        // Stood firing, ZL lets go
        let mut stand = Proposal::new(Layer::Fight, 1.0, "fight", "");
        stand.feet = Feet::Stay;
        stand.fires = true;
        // Far enough that no look has it bite before the gun kills it: what is weighed here is the drive's ZL, not the stand
        let chum = salmonid(KIND_CHUM, [0.0, 15.9, 12.0], 1000);
        stand.shot = Some(Shot::at(
            GunClass::Threat,
            &see(&row(10, me, vec![chum])).foes[0].clone(),
            chum.position,
            1.0,
        ));
        let mut b = Brain::new(None);
        b.was_swimming = true;
        let d = b.drive_for_test(&see(&row(10, me, vec![chum])), stand);
        assert!(!d.action.buttons.contains(&"zl"), "{:?}", d.action);
    }

    #[test]
    fn the_end_of_a_knock_still_drifting_for_the_sea_is_met_with_the_stick() {
        // Slow by now, and the sea 0.4 on: no time for the work that had the feet
        let (mut b, me) = at_the_sea_s_edge();
        let at = |f: u64, hp: i32, z: f32| {
            let mut me = me;
            me.hp = hp;
            me.position[2] = z;
            see(&row(f, me, vec![]))
        };
        b.decide(&at(10, 1000, 33.5));
        b.decide(&at(11, 600, 33.48));
        let d = b.decide(&at(12, 600, 33.46));
        assert_eq!(d.feet, "knocked", "{}", d.why);
    }

    #[test]
    fn feet_going_where_the_stick_asks_at_a_walk_after_a_knock_are_the_looks_and_not_held_as_knocked()
     {
        // Bitten by the sea's edge and the knock met; 30 frames on the feet go along the edge where
        // the stick asks, at a walk's 0.05 a frame and a little toward the sea, the sea 0.5 on
        // along that way
        let (mut b, me) = at_the_sea_s_edge();
        let at = |f: u64, hp: i32, x: f32, z: f32| {
            let mut me = me;
            me.hp = hp;
            me.position[0] = x;
            me.position[2] = z;
            see(&row(f, me, vec![]))
        };
        let walk = |b: &mut Brain, asked: Option<[f32; 2]>| {
            b.decide(&at(10, 1000, 0.0, 34.0));
            b.decide(&at(11, 500, 0.0, 34.0));
            let mut d = None;
            for k in 0..4u64 {
                b.asked = asked;
                let (x, z) = (0.04 * k as f32, 33.34 - 0.03 * k as f32);
                d = Some(b.decide(&at(40 + k, 500, x, z)));
            }
            d.expect("a decision")
        };
        let d = walk(&mut at_the_sea_s_edge().0, Some([1.0, 0.0]));
        assert_ne!(d.feet, "knocked", "{}", d.why);
        // The same drift with the stick asking nothing is still met
        let d = walk(&mut b, None);
        assert_eq!(d.feet, "knocked", "{}", d.why);
    }

    #[test]
    fn a_swim_for_a_gap_the_path_jumps_is_not_turned_back_as_a_slide_for_the_sea() {
        let (mut b, me) = at_the_sea_s_edge();
        let at = |f: u64, z: f32| {
            let mut me = me;
            me.position[2] = z;
            see(&row(f, me, vec![]))
        };
        b.decide(&at(10, 34.0));
        b.decide(&at(11, 33.8));
        let carried = b.decide(&at(12, 33.6));
        assert_eq!(carried.feet, "knocked", "{}", carried.why);
        let (mut b, _) = at_the_sea_s_edge();
        b.decide(&at(10, 34.0));
        b.decide(&at(11, 33.8));
        b.path = vec![[0.0, 19.5, 33.5], [0.0, 19.5, 27.0]];
        let going = b.decide(&at(12, 33.6));
        assert_ne!(going.feet, "knocked", "{}", going.why);
    }

    #[test]
    fn a_knock_going_for_the_sea_is_met_with_the_stick_and_one_going_inland_is_not() {
        let (mut b, me) = at_the_sea_s_edge();
        let bite = |f: u64, hp: i32, z: f32| {
            let mut me = me;
            me.hp = hp;
            me.position[2] = z;
            see(&row(f, me, vec![]))
        };
        b.decide(&bite(10, 1000, 35.0));
        b.decide(&bite(11, 600, 34.7));
        let d = b.decide(&bite(12, 600, 34.4));
        assert_eq!(d.feet, "knocked", "{}", d.why);
        // Back inland, in these tests: the camera looks along +z
        let stick = d.action.left_stick.expect("a stick");
        assert!(stick[1] > control::stick_rest()[1] + 1000, "{:?}", d.action);
        let (mut b, me) = at_the_sea_s_edge();
        let bite = |f: u64, hp: i32, z: f32| {
            let mut me = me;
            me.hp = hp;
            me.position[2] = z;
            see(&row(f, me, vec![]))
        };
        b.decide(&bite(10, 1000, 40.0));
        b.decide(&bite(11, 600, 40.3));
        let d = b.decide(&bite(12, 600, 40.6));
        assert_ne!(d.feet, "knocked", "{}", d.why);
    }

    #[test]
    fn falling_with_the_sea_under_it_the_stick_takes_the_feet_back_over_land() {
        // All under the water but for what lies past z 33
        let mut grid = Grid::flat(240, 240, 14.0).raised(186, 19.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        let mut me = player([30.0, 18.0, 31.5]);
        me.under_feet = 5;
        let w = see(&row(10, me, vec![]));
        let d = b.decide(&w);
        assert_eq!(d.feet, "land", "{}", d.why);
        // The camera looks along +z in these tests: on, within a turn of that
        let stick = d.action.left_stick.expect("a stick");
        assert!(stick[1] > control::stick_rest()[1] + 1000, "{:?}", d.action);
        assert!(d.action.buttons.contains(&"zl"), "{:?}", d.action);
    }

    #[test]
    fn with_nothing_due_the_plan_goes_to_the_bare_ground_and_paints_it_and_idles_only_when_there_is_none()
     {
        if !tables_here() {
            return;
        }
        let me = player([30.0, 15.5, 30.0]);
        let mut b = brain();
        let d = b.decide(&see(&row(10, me, vec![])));
        assert_eq!(d.feet, "paint_ground", "{}", d.why);
        let task = b.schedule.paint.expect("a place");
        assert!(
            b.schedule_in_words(&see(&row(10, me, vec![])))
                .starts_with("paint the ground")
        );
        // Standing there: a shot at what is bare
        let there = player(task.at);
        let d = b.decide(&see(&row(11, there, vec![])));
        assert_eq!(d.feet, "paint_ground", "{}", d.why);
        assert_eq!(d.class, Some(GunClass::Paint), "{}", d.why);
        // A boss on the plan, nothing to wait for: its task first
        let s = salmonid(KIND_STINGER, [30.0, 15.5, 45.0], 600);
        let mut b = brain();
        let d = b.decide(&see(&row(200, me, vec![s])));
        assert_eq!(d.feet, "stinger", "{} {:?}", d.why, b.schedule.tasks);
    }

    #[test]
    fn low_on_ink_with_time_to_fill_it_the_tank_goes_on_and_short_of_time_it_stops_painting() {
        if !tables_here() {
            return;
        }
        let me = player([30.0, 15.5, 30.0]);
        let mut b = brain();
        b.decide(&see(&row(10, me, vec![])));
        let at = b.schedule.paint.expect("a place").at;
        let mut there = player(at);
        there.under_feet = 0;
        there.ink = 0.5;
        // Time for it: it fires
        b.schedule.paint.as_mut().unwrap().until = 100_000;
        let d = b.decide(&see(&row(11, there, vec![])));
        assert_eq!(d.class, Some(GunClass::Paint), "{}", d.why);
    }

    #[test]
    fn what_is_done_from_range_is_done_from_the_place_the_chums_reach_last() {
        // A Stinger ahead, Chums between it and the feet on this side: not the near side, which is theirs
        let me = player([30.0, 15.5, 25.0]);
        let stinger = salmonid(KIND_STINGER, [30.0, 15.5, 45.0], 600);
        let mut foes = vec![stinger];
        for k in 0..4 {
            foes.push(salmonid(KIND_CHUM, [28.0 + k as f32, 15.5, 33.0], 1000));
        }
        let mut b = painted();
        b.decide(&see(&row(100, me, foes.clone())));
        let place = b.stands.get("stinger").copied().expect("a place");
        let chums = [29.5, 15.5, 33.0];
        // The nearest of those places lies on the way, some 3 from them; a walk round gets it 10 or more off
        assert!(flat(place, chums) >= 10.0, "{place:?}");
        assert!(flat(place, stinger.position) <= gun::reach(), "{place:?}");
        // With nobody about, the nearest
        let mut b = painted();
        b.decide(&see(&row(100, me, vec![stinger])));
        let near = b.stands.get("stinger").copied().expect("a place");
        assert!(near[2] < 45.0, "{near:?}");
        assert!(
            flat(near, me.position) < flat(place, me.position),
            "{near:?} {place:?}"
        );
    }

    #[test]
    fn the_plan_goes_by_the_place_the_task_is_done_from() {
        let me = player([30.0, 15.5, 25.0]);
        let stinger = salmonid(KIND_STINGER, [30.0, 15.5, 45.0], 600);
        let mut b = painted();
        let d = b.decide(&see(&row(100, me, vec![stinger])));
        assert_eq!(d.feet, "stinger", "{}", d.why);
        let place = b.stands.get("stinger").copied().expect("a place");
        let path_end = b.path_of_test().last().copied().expect("a way");
        assert!(flat(path_end, place) < 2.0, "{path_end:?} {place:?}");
    }

    #[test]
    fn falling_onto_a_crowd_the_stick_goes_away_from_it() {
        let mut me = player([30.0, 24.0, 30.0]);
        me.under_feet = 5;
        me.velocity = [0.0, -0.2, 0.0];
        // Three, each its own, no nearer each other than their capsules let them (`rollout::LesserBite::body`)
        let crowd: Vec<_> = [[30.0, 15.5, 32.0], [31.5, 15.5, 33.0], [28.5, 15.5, 33.0]]
            .into_iter()
            .zip(1u16..)
            .map(|(at, record)| {
                let mut c = salmonid(KIND_CHUM, at, 1000);
                c.record = record;
                c
            })
            .collect();
        let d = brain().decide(&see(&row(10, me, crowd)));
        assert_eq!(d.feet, "fall_clear", "{}", d.why);
        // Back, in these tests: the camera looks along +z
        let stick = d.action.left_stick.expect("a stick");
        assert!(stick[1] < control::stick_rest()[1] - 1000, "{:?}", d.action);
        // And as a squid, which goes twice as far in the air
        assert!(d.action.buttons.contains(&"zl"), "{:?}", d.action);
    }

    /// Feet on a Fish Stick's top, an egg lying beside them, a crowd at its foot of which so many have begun to come up
    fn on_a_top_with_a_crowd(rising: usize) -> (Brain, Row) {
        let (mut me, s) = at_a_fish_stick();
        me.position = [30.0, 25.5, 34.5];
        let mut foes = vec![s];
        for k in 0..6 {
            let mut chum = salmonid(KIND_CHUM, [28.5 + 0.6 * k as f32, 15.5, 33.0], 1000);
            chum.record = 100 + k as u16;
            chum.behaviour_state = 4;
            if k < rising {
                chum.behaviour_state = danger::LESSER_LEAP;
                chum.position[1] = 21.5;
            }
            foes.push(chum);
        }
        let mut b = brain();
        b.decide(&see(&row(10, me, foes.clone())));
        let mut egg = salmonid(0, [31.2, 25.5, 34.5], 0);
        egg.state = EGG_WAIT;
        let mut r = row(11, me, foes);
        r.eggs = Some(vec![egg]);
        (b, r)
    }

    #[test]
    fn a_crowd_standing_at_a_fish_sticks_foot_is_no_reason_to_leave_its_top() {
        let (mut b, r) = on_a_top_with_a_crowd(0);
        let d = b.decide(&see(&r));
        // On it: the egg there, or its last fish, whose kill now counts what the Fish Stick costs while it stands
        assert!(
            ["climb_top", "pillar_top"].contains(&d.feet),
            "{} {} {:?}",
            d.feet,
            d.why,
            d.rejected
        );
    }

    /// Feet on our ink at speed along +z, heading for a place behind them on the path
    fn swimming_back() -> (Brain, World) {
        let mut b = brain();
        // Known ours all along the way, and back
        for k in -20..40 {
            b.paint.shot(30.0, 30.0 - k as f32 * 0.5, 5);
        }
        let mut me = player([30.0, 15.5, 30.0]);
        me.under_feet = 0;
        me.velocity = [0.0, 0.0, 0.19];
        let mut r = row(10, me, vec![]);
        r.egg_counts[0].held = 1;
        (b, see(&r))
    }

    #[test]
    fn a_roll_goes_on_a_turn_past_the_games_gate_and_not_under_its_speed() {
        // The game's gate: 0.144 and a turn past 60 degrees; a turn of 75 rolls at 0.18, a turn
        // back at 0.145 does not
        let mut i = Proposal::new(Layer::Work, 1.0, "test", "");
        i.swim = true;
        let a = 75f32.to_radians();
        i.feet = Feet::To([30.0 + a.sin() * 20.0, 15.5, 30.0 + a.cos() * 20.0], 1.0);
        let mut me = player([30.0, 15.5, 30.0]);
        me.under_feet = 0;
        me.velocity = [0.0, 0.0, 0.18];
        let mut b = painted();
        b.drive_for_test(&see(&row(10, me, vec![])), i.clone());
        assert_eq!(b.rolls, 1);
        let mut b = painted();
        i.feet = Feet::To([30.0, 15.5, 10.0], 1.0);
        me.velocity = [0.0, 0.0, 0.145];
        b.drive_for_test(&see(&row(10, me, vec![])), i);
        assert_eq!(b.rolls, 0);
    }

    #[test]
    fn a_squid_at_speed_turning_back_rolls_and_a_slow_one_does_not() {
        let (mut b, w) = swimming_back();
        let target = [30.0, 15.5, 10.0];
        let mut i = Proposal::new(Layer::Work, 1.0, "test", "");
        i.feet = Feet::To(target, 1.0);
        i.swim = true;
        let d = b.drive_for_test(&w, i.clone());
        assert!(d.action.buttons.contains(&"zl"), "{:?}", d.action);
        assert_eq!(b.rolls, 1, "{:?}", d.action);
        // On a wait, or with the way's end nearer than its arc: no
        let (mut waiting, w2) = swimming_back();
        let mut idle = i.clone();
        idle.layer = Layer::Idle;
        waiting.drive_for_test(&w2, idle);
        assert_eq!(waiting.rolls, 0);
        let (mut near, w2) = swimming_back();
        let mut short = i.clone();
        short.feet = Feet::To([30.0, 15.5, 25.0], 1.0);
        near.drive_for_test(&w2, short);
        assert_eq!(near.rolls, 0);
        // B comes with what follows, ZL held, while the arc lasts
        let mut me = player([30.0, 16.5, 29.0]);
        me.under_feet = 5;
        me.velocity = [0.0, 0.0, -0.18];
        let later = see(&row(13, me, vec![]));
        let d = b.drive_for_test(&later, i.clone());
        assert!(d.action.buttons.contains(&"b"), "{:?}", d.action);
        assert!(d.action.buttons.contains(&"zl"), "{:?}", d.action);
        // Slow: no
        let (mut slow, w) = swimming_back();
        let mut me = w.me;
        me.velocity = [0.0, 0.0, 0.05];
        let w = see(&row(10, me, vec![]));
        slow.drive_for_test(&w, i);
        assert_eq!(slow.rolls, 0);
    }

    #[test]
    fn a_fish_stick_whose_side_would_not_go_is_left() {
        let (me, s) = at_a_fish_stick();
        let mut b = brain();
        b.walls_left.push(([30.0, 25.5, 34.5], 1000));
        let d = b.decide(&see(&row(10, me, vec![s])));
        assert_ne!(d.feet, "pillar");
    }

    #[test]
    fn a_lid_waiting_14_off_with_the_quota_met_and_chums_off_is_gone_to() {
        let me = player([0.0, 15.5, 0.0]);
        let mut lid = salmonid(KIND_LID, [14.0, 24.0, 0.0], 5000);
        lid.behaviour_state = LID_STANDBY;
        let mut chum = salmonid(KIND_CHUM, [-8.0, 15.5, 0.0], 1000);
        chum.record = 2;
        let mut r = row(10, me, vec![lid, chum]);
        r.egg_counts[0].banked_wave = 1;
        let d = brain().decide(&see(&r));
        assert_eq!(d.feet, "lid_lure", "{}", d.why);
    }

    #[test]
    fn a_stinger_at_30_with_the_quota_met_is_gone_to_and_a_chum_about_to_bite_is_left_behind() {
        let me = player([0.0, 15.5, 0.0]);
        let stinger = salmonid(KIND_STINGER, [30.0, 15.5, 0.0], 600);
        let mut chum = salmonid(KIND_CHUM, [-4.5, 15.5, 0.0], 1000);
        chum.record = 2;
        let mut r = row(10, me, vec![stinger, chum]);
        r.egg_counts[0].banked_wave = 1;
        // A swim leaves it behind on the way to three eggs, and no shot stops the swim
        let d = brain().decide(&see(&r));
        assert_eq!(d.feet, "stinger", "{} {:?}", d.why, d.rejected);
        assert!(!d.action.buttons.contains(&"zr"), "{:?}", d.action);
    }

    /// A stage with a drop: at z 33 and past it the ground is 12 up, with the feet on its edge and these Chums below it
    fn on_a_height_over(chums: &[[f32; 3]]) -> (Brain, World) {
        let mut grid = Grid::flat(240, 240, 15.5).raised(186, 27.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let b = Brain::new(Some(Nav::new(grid, 15.0)));
        let me = player([0.0, 27.5, 33.5]);
        let foes = chums
            .iter()
            .enumerate()
            .map(|(k, q)| {
                let mut s = salmonid(KIND_CHUM, *q, 1000);
                s.record = k as u16 + 1;
                s
            })
            .collect();
        let w = see(&row(10, me, foes));
        (b, w)
    }

    #[test]
    fn a_drop_into_six_chums_is_turned_down_and_with_none_under_it_goes() {
        let down = |w: &World| {
            let mut i = Proposal::new(Layer::Work, 1.0, "test", "");
            i.feet = Feet::To([0.0, 15.5, 28.0], 0.5);
            let _ = w;
            i
        };
        let six: Vec<[f32; 3]> = (0..6)
            .map(|k| [k as f32 - 2.5, 15.5, 31.0 + (k % 2) as f32])
            .collect();
        let (mut b, w) = on_a_height_over(&six);
        let d = b.arbitrate_for_test(&w, vec![down(&w)]);
        assert_ne!(d.feet, "test", "{} {}", d.why, d.plan);
        assert!(d.rejected[0].starts_with("test: "), "{:?}", d.rejected);
        // Nothing near where it lands
        let (mut b, w) = on_a_height_over(&[[0.0, 15.5, 2.0]]);
        let d = b.arbitrate_for_test(&w, vec![down(&w)]);
        assert_eq!(d.feet, "test", "{} {:?}", d.why, d.rejected);
    }

    #[test]
    fn a_swarm_at_3_at_full_hp_is_backed_away_from_and_not_stood_in() {
        let me = player([0.0, 15.5, 0.0]);
        let foes: Vec<_> = (0..8)
            .map(|k| {
                let mut s = salmonid(
                    KIND_CHUM,
                    [3.0 + (k % 3) as f32 * 0.5, 15.5, k as f32 - 3.5],
                    1000,
                );
                s.record = k as u16 + 1;
                s
            })
            .collect();
        let w = see(&row(10, me, foes));
        let mut stay = Proposal::new(Layer::Work, 1.0, "test", "");
        stay.feet = Feet::Stay;
        let d = brain().arbitrate_for_test(&w, vec![stay]);
        assert!(
            matches!(d.feet, "away" | "clear"),
            "{} {:?}",
            d.feet,
            d.rejected
        );
        // Away, the way they are not
        let stick = d.action.left_stick.unwrap();
        assert_ne!(stick, control::stick_rest());
    }

    #[test]
    fn a_chum_or_two_not_about_to_bite_are_shot_from_a_stand_and_it_is_not_turned_down() {
        let me = player([0.0, 15.5, 0.0]);
        let chum = salmonid(KIND_CHUM, [7.0, 15.5, 0.0], 1000);
        let w = see(&row(10, me, vec![chum]));
        let mut stay = Proposal::new(Layer::Fight, 1.0, "test", "");
        stay.feet = Feet::Stay;
        let d = brain().arbitrate_for_test(&w, vec![stay]);
        assert_eq!(d.feet, "test", "{:?}", d.rejected);
        assert!(d.rejected.is_empty(), "{:?}", d.rejected);
    }

    #[test]
    fn nothing_near_nothing_is_looked_at_and_a_fall_with_a_bomb_landing_is_turned_down() {
        let me = player([0.0, 15.5, 0.0]);
        let w = see(&row(10, me, vec![]));
        let mut any = Proposal::new(Layer::Idle, 1.0, "test", "");
        any.feet = Feet::Stay;
        let d = brain().arbitrate_for_test(&w, vec![any]);
        assert!(d.rejected.is_empty());
        assert_eq!(d.feet, "test");
        // A Steelhead's bomb on its way to where the feet are
        let mut bomb = gameplay_data::state::Attack::unknown(gameplay_data::state::ATTACK_BOMB, 0);
        bomb.state = 2;
        bomb.state_time = 25.0;
        bomb.position = [0.0, 15.5, 0.0];
        let mut r = row(10, me, vec![]);
        r.attacks = Some(vec![bomb]);
        let w = see(&r);
        let mut stay = Proposal::new(Layer::Work, 1.0, "test", "");
        stay.feet = Feet::Stay;
        let d = brain().arbitrate_for_test(&w, vec![stay]);
        assert_eq!(d.feet, "away", "{:?}", d.rejected);
        assert!(d.rejected[0].contains("zones"), "{:?}", d.rejected);
    }

    #[test]
    fn on_the_way_to_a_boss_a_far_chum_takes_no_shot_and_one_about_to_bite_does() {
        if !crate::world::testing::tables_here() {
            return;
        }
        // On the way: walking to it already (from a stand the first frames are the game's steering's, `rollout::STEER`)
        let mut me = player([0.0, 15.5, 0.0]);
        me.velocity = [crate::brain::WALK, 0.0, 0.0];
        let stinger = salmonid(KIND_STINGER, [30.0, 15.5, 0.0], 600);
        let mut chum = salmonid(KIND_CHUM, [-11.0, 15.5, 0.0], 1000);
        chum.record = 2;
        chum.state_time = 0.0;
        let d = brain().decide(&see(&row(10, me, vec![stinger, chum])));
        assert_eq!(d.feet, "stinger", "{}", d.why);
        assert_ne!(d.gun, "fight", "{}", d.why);
        // One 3 off on the way bites before the feet are by it, and is shot. One 3 off behind them
        // never gets to them going on, and is not: the game's
        let mut near = salmonid(KIND_CHUM, [3.0, 15.5, 0.0], 1000);
        near.record = 2;
        near.forward = [-1.0, 0.0, 0.0];
        let d = brain().decide(&see(&row(10, me, vec![stinger, near])));
        assert_eq!(d.gun, "fight", "{} {}", d.feet, d.why);
        let mut behind = salmonid(KIND_CHUM, [-3.0, 15.5, 0.0], 1000);
        behind.record = 2;
        let d = brain().decide(&see(&row(10, me, vec![stinger, behind])));
        assert_eq!(d.feet, "stinger", "{}", d.why);
        assert_ne!(d.gun, "fight", "{}", d.why);
    }

    /// A Flyfish in its Shot with both launchers open, 30 frames in, 20 off the feet: its cups 2.88
    /// apart at its body's height, the left first in its weak points as in the game
    fn open_flyfish() -> gameplay_data::state::Entity {
        let mut fly = salmonid(KIND_FLYFISH, [30.0, 15.5, 0.0], 3600);
        fly.hp = [3600, 3000, 3000];
        fly.behaviour_state = FLYFISH_SHOT;
        fly.weak[0] = [30.0, 15.77, -1.44];
        fly.weak[1] = [30.0, 15.77, 1.44];
        fly
    }

    #[test]
    fn a_flyfishs_launchers_are_bombed_in_the_order_that_saves_more_of_its_salvo() {
        assert_eq!(flyfish_left_first(0.0, 62.0, 1.0), Some(false));
        // At 80 the right's first is out before its kill at 192: the left's four, against the right's three
        assert_eq!(flyfish_left_first(0.0, 80.0, 1.0), Some(true));
        assert_eq!(flyfish_left_first(150.0, 10.0, 1.0), Some(true));
        // And at 300 there is nothing left that a kill comes in time for, either way
        assert_eq!(flyfish_left_first(300.0, 10.0, 1.0), None);
    }

    /// The launchers low, the aim on the live one 13 off and
    /// a tank full, a Chum coming on 4 off that bites after the throw would leave
    #[test]
    fn a_chum_the_mind_shoots_after_the_throw_does_not_take_the_camera_off_the_launcher() {
        let mut b = painted();
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 0;
        me.motion = 150;
        me.ink = 1.0;
        let mut fly = open_flyfish();
        fly.position = [0.0, 19.5, 14.0];
        fly.weak[0] = [0.0, 19.77, 13.0];
        fly.weak[1] = [2.88, 19.77, 13.0];
        fly.hp = [3600, 3000, 0];
        fly.state_time = 100.0;
        let (pitch, _) = gun::bomb_solve(13.0, flyfish_up(fly.weak[0], 15.5)).expect("an arc");
        me.aim_pitch = pitch;
        let mut chum = salmonid(KIND_CHUM, [4.0, 15.5, -1.0], 1000);
        chum.record = 20;
        let w = see(&row(400, me, vec![fly, chum]));
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 400 - 70));
        let d = b.decide(&w);
        let chum_key = w.foes[1].key();
        assert!(
            matches!(d.feet, "flyfish" | "bomb") && d.gun_on.is_none_or(|(key, _)| key != chum_key),
            "{} gun on {:?} why {}",
            d.feet,
            d.gun_on,
            d.why
        );
    }

    /// The gun meets it now, the feet staying on the
    /// throw
    #[test]
    fn a_chum_that_bites_before_the_launchers_are_low_is_shot_while_the_throw_waits() {
        let mut b = painted();
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 0;
        me.motion = 150;
        me.ink = 1.0;
        let mut fly = open_flyfish();
        fly.position = [0.0, 19.5, 14.0];
        fly.weak[0] = [0.0, 19.77, 13.0];
        fly.weak[1] = [2.88, 19.77, 13.0];
        fly.hp = [3600, 3000, 0];
        fly.state_time = 20.0;
        let (pitch, _) = gun::bomb_solve(13.0, flyfish_up(fly.weak[0], 15.5)).expect("an arc");
        me.aim_pitch = pitch;
        let mut chum = salmonid(KIND_CHUM, [3.5, 15.5, -2.8], 280);
        chum.record = 20;
        let w = see(&row(400, me, vec![fly, chum]));
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 400 - 20));
        let d = b.decide(&w);
        let chum_key = w.foes[1].key();
        assert!(
            matches!(d.feet, "flyfish" | "bomb") && d.gun_on == Some((chum_key, true)),
            "{} gun on {:?} why {} sums {}",
            d.feet,
            d.gun_on,
            d.why,
            d.sums
        );
    }

    /// The same with the Chum 14 off, which does not get to the feet before the throw: the gun
    /// stays off it, the throw first
    #[test]
    fn a_chum_that_comes_only_after_the_throw_leaves_the_gun_off_it_while_the_throw_waits() {
        let mut b = painted();
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 0;
        me.motion = 150;
        me.ink = 1.0;
        let mut fly = open_flyfish();
        fly.position = [0.0, 19.5, 14.0];
        fly.weak[0] = [0.0, 19.77, 13.0];
        fly.weak[1] = [2.88, 19.77, 13.0];
        fly.hp = [3600, 3000, 0];
        fly.state_time = 20.0;
        let (pitch, _) = gun::bomb_solve(13.0, flyfish_up(fly.weak[0], 15.5)).expect("an arc");
        me.aim_pitch = pitch;
        let mut chum = salmonid(KIND_CHUM, [8.0, 15.5, -11.5], 1000);
        chum.record = 20;
        let w = see(&row(400, me, vec![fly, chum]));
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 400 - 20));
        let d = b.decide(&w);
        let chum_key = w.foes[1].key();
        assert!(
            matches!(d.feet, "flyfish" | "bomb") && d.gun_on.is_none_or(|(key, _)| key != chum_key),
            "{} gun on {:?} why {}",
            d.feet,
            d.gun_on,
            d.why
        );
    }

    /// The Eel killed at its driver 4.9 off, its head coming on along its way,
    /// and eggs behind it
    #[test]
    fn a_dying_eels_head_coming_on_is_not_walked_into_for_its_eggs() {
        let mut b = painted();
        let mut me = player([4.0, 15.5, 0.4]);
        me.under_feet = 0;
        me.hp = 500;
        let mut eel = salmonid(KIND_EEL, [0.0, 15.5, 0.0], 5000);
        eel.hp = [0, -1, -1];
        eel.behaviour_state = 1;
        eel.state_time = 2.0;
        eel.forward = [1.0, 0.0, 0.0];
        let mut r = row(400, me, vec![eel]);
        let wait = gameplay_data::state::EGG_WAIT;
        r.eggs = Some(
            [[-4.0, 15.5, 0.3], [-4.5, 15.5, 0.8], [-4.0, 15.5, -0.2]]
                .iter()
                .enumerate()
                .map(|(k, q)| {
                    let mut e = salmonid(0, *q, 0);
                    e.record = 70 + k as u16;
                    e.state = wait;
                    e
                })
                .collect(),
        );
        let w = see(&r);
        let d = b.decide(&w);
        // Its head comes to where the feet stand in some 20 frames: they leave its line, not stand
        // in it nor go along it toward the eggs
        let a = d.asked.unwrap_or([0.0, 0.0]);
        assert!(
            a[1].abs() > 0.7,
            "{} asked {a:?} why {} sums {}",
            d.feet,
            d.why,
            d.sums
        );
    }

    /// At the throw's place with a step's paint
    /// and rest still running from the way there, the feet wishing nowhere, the step's point was
    /// taken along the camera's own look, 9 degrees off it wherever it turned, and the camera went
    /// round after it, painting, for 30 frames
    #[test]
    fn a_steps_rest_with_the_feet_wishing_nowhere_leaves_the_aim_on_the_throw() {
        let mut b = painted();
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 0;
        me.motion = 150;
        me.ink = 1.0;
        let mut fly = open_flyfish();
        fly.position = [0.0, 19.5, 14.0];
        fly.weak[0] = [0.0, 19.77, 13.0];
        fly.weak[1] = [2.88, 19.77, 13.0];
        fly.hp = [3600, 3000, 0];
        fly.state_time = 40.0;
        let (pitch, _) = gun::bomb_solve(13.0, flyfish_up(fly.weak[0], 15.5)).expect("an arc");
        me.aim_pitch = pitch;
        let w = see(&row(400, me, vec![fly]));
        // The launchers not low yet: the feet stay at the place and wait
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 400 - 40));
        b.way_paint_until = 405;
        b.way_rest_until = 420;
        b.was_swimming = true;
        let d = b.decide(&w);
        assert!(
            d.feet == "flyfish" && !d.fired && d.err.0.abs() < 3.0,
            "{} fired {} err {:?} why {}",
            d.feet,
            d.fired,
            d.err,
            d.why
        );
    }

    #[test]
    fn the_walk_to_a_flyfishs_stand_carries_both_throws_in_the_look() {
        if !crate::world::testing::tables_here() {
            return;
        }
        // 20 off its launchers: no throw from here, so the stand by the map's way, and in the look
        // the feet go there, throw at one, fill the tank as a squid after the throw's lock and
        // throw at the other
        let mut b = painted();
        let me = player([10.0, 15.5, 0.0]);
        let fly = open_flyfish();
        let w = see(&row(100, me, vec![fly]));
        b.flyfish_states.insert(w.foes[0].key(), (FLYFISH_SHOT, 70));
        let fc = Forecast::new(&w);
        b.plan_stands(&w, &fc);
        let mut out = Vec::new();
        b.flyfish(&w, &fc, &mut out);
        let p = out.first().expect("a proposal").clone();
        assert!(matches!(p.feet, Feet::To(..)), "{:?} {}", p.feet, p.why);
        assert!(p.by_map.is_some(), "{}", p.why);
        let throw = p.shot.and_then(|s| s.throw).expect("its throws' kill");
        assert!(throw.second.is_some() && throw.cups == 2, "{throw:?}");
        let (_, both) = b.weighed_for_test(&w, &p);
        let mut one = p.clone();
        if let Some(shot) = one.shot.as_mut() {
            shot.throw = Some(crate::brain::Throw {
                second: None,
                ..throw
            });
        }
        let (_, first) = b.weighed_for_test(&w, &one);
        assert!(
            first.terms.boss > 0.0 && both.terms.boss > 1.5 * first.terms.boss,
            "{} {:?} | {} {:?}",
            both.terms.boss,
            both.dead_at,
            first.terms.boss,
            first.dead_at
        );
    }

    /// At a Flyfish's stand 12.5 off, 60 frames into its Shot with its launchers low and the tank
    /// full, a Chum 8 off that bites in no less than 75 frames: the gun's aim is on no lesser, the
    /// camera left to the throw
    #[test]
    fn at_a_flyfishs_stand_a_chum_8_off_does_not_take_the_aim_from_the_throw() {
        let mut b = painted();
        let me = player([17.5, 15.5, 0.0]);
        let mut fly = open_flyfish();
        fly.state_time = 60.0;
        let mut chum = salmonid(KIND_CHUM, [17.5, 15.5, -8.0], 1000);
        chum.record = 9;
        let w = see(&row(200, me, vec![fly, chum]));
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 140));
        let d = b.decide(&w);
        assert_eq!(d.feet, "flyfish", "{} {:?} {}", d.why, d.rejected, d.sums);
        assert!(!d.fired, "{} {:?} {:?}", d.gun, d.gun_on, d.action);
        assert!(
            d.gun_on
                .is_none_or(|(key, _)| key != (chum.record, chum.activation)),
            "{} {:?}",
            d.gun,
            d.gun_on
        );
    }

    /// One launcher left, the tank back and the aim on it, a missile fixed 3 off the feet landing
    /// in 37 frames: the throw's look throws in its first frames and gets out of the landing after
    /// it, where it stood on at its stand through the first stage's 45 frames, took the landing
    /// and, with the salvo's rest and the Chums, died, its kill never counted and every plain move
    /// winning
    #[test]
    fn a_throw_due_before_a_landing_is_thrown_and_the_feet_get_out_after_it() {
        if !crate::world::testing::tables_here() {
            return;
        }
        let mut b = painted();
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 0;
        let mut fly = open_flyfish();
        fly.position = [0.0, 15.5, 13.5];
        fly.weak[0] = [0.0, 15.77, 12.5];
        fly.weak[1] = [2.88, 15.77, 12.5];
        fly.hp = [3600, 3000, 0];
        fly.state_time = 250.0;
        let up = flyfish_up(fly.weak[0], 15.5);
        let (pitch, _) = gun::bomb_solve(12.5, up).expect("a throw from 12.5");
        me.aim_pitch = pitch;
        let mut missile = missile_at([3.0, 15.5, 0.0]);
        missile.state = 5;
        missile.state_time = 10.0;
        let mut r = row(300, me, vec![fly]);
        r.attacks = Some(vec![missile]);
        let w = see(&r);
        b.flyfish_states.insert(w.foes[0].key(), (FLYFISH_SHOT, 50));
        let fc = Forecast::new(&w);
        let lands = fc
            .zones
            .iter()
            .filter(|z| z.name == "missile" && z.holds(w.pos(), 0.0))
            .map(|z| z.frames)
            .fold(f32::MAX, f32::min);
        b.plan_stands(&w, &fc);
        let mut out = Vec::new();
        b.flyfish(&w, &fc, &mut out);
        let p = out.first().expect("the throw").clone();
        let release = p.shot.and_then(|s| s.window).expect("its kill's window").0 - BOMB_FLIES;
        assert!(
            release < lands && lands < 45.0,
            "the throw at {release}, the landing at {lands}"
        );
        let (_, o) = b.weighed_for_test(&w, &p);
        assert!(
            o.dead_at.is_none() && o.terms.boss > 0.0 && o.lost < 100.0,
            "{:?} lost {} {:?} {:?}",
            o.dead_at,
            o.lost,
            o.terms,
            o.then
        );
    }

    /// With a missile fixed on the feet landing before the tank is back to a bomb, no throw goes
    /// from here: the feet are not held there to fill for it under the landing
    #[test]
    fn a_landing_before_the_tank_is_back_holds_no_feet_at_the_throws_place() {
        let mut b = painted();
        let mut me = player([17.5, 15.5, 0.0]);
        me.ink = 0.3;
        me.under_feet = 0;
        let mut fly = open_flyfish();
        fly.hp = [3600, 3000, 0];
        fly.state_time = 200.0;
        let mut r = row(300, me, vec![fly]);
        r.attacks = Some(vec![missile_at([17.5, 15.5, 0.0])]);
        let w = see(&r);
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 100));
        let fc = Forecast::new(&w);
        b.plan_stands(&w, &fc);
        let mut out = Vec::new();
        b.flyfish(&w, &fc, &mut out);
        assert!(
            out.iter().all(|p| p.feet != Feet::Stay),
            "{:?}",
            out.iter()
                .map(|p| (p.feet.clone(), p.why.clone()))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn short_of_a_bomb_at_a_flyfishs_stand_the_feet_stay_and_fill_and_the_throw_waits_for_the_tank()
    {
        // Its first launcher bombed 20 frames ago from where the feet stand, 12.5 off: the tank at
        // 0.28 under the throw's lock, and the proposal keeps the feet there as a squid with the
        // other's throw when the tank is back
        let mut b = painted();
        let mut me = player([17.5, 15.5, 0.0]);
        me.ink = 0.28;
        me.under_feet = 0;
        let mut fly = open_flyfish();
        fly.hp = [3600, 0, 3000];
        let w = see(&row(200, me, vec![fly]));
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 100));
        b.bomb_ink_f = Some(180);
        let fc = Forecast::new(&w);
        b.plan_stands(&w, &fc);
        let mut out = Vec::new();
        b.flyfish(&w, &fc, &mut out);
        let p = out.first().expect("a proposal").clone();
        assert_eq!(p.feet, Feet::Stay, "{}", p.why);
        assert!(p.swim, "{}", p.why);
        let shot = p.shot.expect("the throw to come");
        let tank = (crate::rollout::BOMB_INK_LOCK - 20.0) + (BOMB_INK - 0.28) * 180.0;
        assert!(
            shot.window.unwrap().0 >= tank + BOMB_FLIES,
            "{:?} {tank}",
            shot.window
        );
        assert!(!matches!(p.commit, Commit::StartBomb(_)), "{}", p.why);
    }

    /// One launcher left 13 off at 150 frames into its Shot, the other's bomb thrown 12 frames ago
    /// and the tank at 0.3 under its lock, a missile in the air and a Chum 6.5 off walking in
    #[test]
    fn between_a_flyfishs_bombs_the_feet_swim_in_reach_and_fire_at_no_chum_they_outrun() {
        if !crate::world::testing::tables_here() {
            return;
        }
        let mut b = painted();
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 0;
        me.ink = 0.3;
        // Swimming already, as between the bombs (from a stand the swim's first frames are the game's steering's, `rollout::STEER`)
        me.velocity = [crate::brain::SWIM * 0.707, 0.0, crate::brain::SWIM * 0.707];
        let mut fly = open_flyfish();
        fly.position = [0.0, 15.5, 14.0];
        fly.weak[0] = [0.0, 15.77, 13.0];
        fly.weak[1] = [2.88, 15.77, 13.0];
        fly.hp = [3600, 3000, 0];
        fly.state_time = 150.0;
        let mut chum = salmonid(KIND_CHUM, [-6.0, 15.5, -2.5], 1000);
        chum.record = 9;
        let mut r = row(300, me, vec![fly, chum]);
        r.attacks = Some(vec![missile_at([4.0, 15.5, 2.0])]);
        let w = see(&r);
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 150));
        b.bomb_ink_f = Some(288);
        let d = b.decide(&w);
        assert_eq!(d.feet, "flyfish", "{} {:?} {}", d.why, d.rejected, d.sums);
        assert!(!d.fired, "{} {:?} {:?}", d.gun, d.gun_on, d.action);
        assert!(
            d.gun_on
                .is_none_or(|(key, _)| key != (chum.record, chum.activation)),
            "{} {:?}",
            d.gun,
            d.gun_on
        );
    }

    /// The same launcher 210 frames into its Shot, the tank back to 0.76 after the first bomb's
    /// lock and refill, the aim on it, a missile landing 6 off and a Chum 9 off
    #[test]
    fn with_the_tank_back_between_a_flyfishs_bombs_the_second_goes() {
        let mut b = painted();
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 0;
        me.ink = 0.76;
        let mut fly = open_flyfish();
        fly.position = [0.0, 15.5, 14.0];
        fly.weak[0] = [0.0, 15.77, 13.0];
        fly.weak[1] = [2.88, 15.77, 13.0];
        fly.hp = [3600, 3000, 0];
        fly.state_time = 210.0;
        let up = flyfish_up(fly.weak[0], 15.5);
        let (pitch, _) = gun::bomb_solve(13.0, up).expect("a throw from 13");
        me.aim_pitch = pitch;
        let mut chum = salmonid(KIND_CHUM, [-8.5, 15.5, -3.0], 1000);
        chum.record = 9;
        let mut missile = missile_at([6.0, 15.5, 0.0]);
        missile.state = 5;
        missile.state_time = 10.0;
        let mut r = row(400, me, vec![fly, chum]);
        r.attacks = Some(vec![missile]);
        let w = see(&r);
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 190));
        b.bomb_ink_f = Some(250);
        b.bomb_f = 240;
        b.decide(&w);
        let mut r = r.clone();
        r.f += 1;
        let d = b.decide(&see(&r));
        assert!(
            d.action.buttons.contains(&"r"),
            "{} {} {:?} {} {:?}",
            d.feet,
            d.why,
            d.rejected,
            d.sums,
            d.action.buttons
        );
    }

    /// A throw on the move: the feet swimming at 0.19 partly across the way to a launcher 18 off,
    /// past a standing throw's reach: the bomb leaves from further on with the feet's speed in it,
    /// and flown by the game's law from there with the aim as led it comes down into the cup
    #[test]
    fn a_throw_on_the_move_leaves_ahead_and_its_led_arc_comes_down_in_the_cup() {
        let b = painted();
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 0;
        me.velocity = [-0.19 * 0.6, 0.0, 0.19 * 0.8];
        let w = see(&row(100, me, vec![]));
        let cup = [-17.5, 15.77, 4.0];
        let up = flyfish_up(cup, 15.5);
        assert!(
            gun::bomb_solve(flat(cup, w.pos()), up).is_none(),
            "standing reaches it"
        );
        let m = b.moving_throw(&w, cup).expect("a throw on the move");
        assert!(m.launch[2] > 0.5 && m.launch[0] < -0.3, "{:?}", m.launch);
        // The flight: the standing launch along the flat aim, the feet's speed at the launch added by the law, a frame's drag at a time
        let then = 0.19f32.min(MOVING_LAUNCH_SPEED);
        let feet = [-0.6 * then, 0.8 * then];
        let d = toward(m.launch, m.aim);
        let (vh, vy) = gun::bomb_launch(m.pitch);
        let keep = 1.0 - 0.05866;
        let mut v = [
            vh * d[0] + 2.0 * (feet[0] * d[0] + feet[1] * d[1]) * d[0] / keep,
            vy,
            vh * d[1] + 2.0 * (feet[0] * d[0] + feet[1] * d[1]) * d[1] / keep,
        ];
        let across = feet[1] * d[0] - feet[0] * d[1];
        v[0] += 1.6 * across * -d[1] / keep;
        v[2] += 1.6 * across * d[0] / keep;
        let mut q = [m.launch[0], 0.0, m.launch[2]];
        let mut came = None;
        for _ in 0..150 {
            v = [v[0] * keep, v[1] * keep - 0.016, v[2] * keep];
            q = [q[0] + v[0], q[1] + v[1], q[2] + v[2]];
            if v[1] < 0.0 && q[1] <= up {
                came = Some(q);
                break;
            }
        }
        let q = came.expect("it comes down");
        assert!(
            (q[0] - cup[0]).hyp(q[2] - cup[2]) < 0.6,
            "{q:?} against {cup:?}, {m:?}"
        );
    }

    /// Between a Flyfish's bombs the mind throws the next from wherever the feet are in its reach
    /// once the tank is back, not only from the first one's place
    #[test]
    fn between_a_flyfishs_bombs_the_mind_throws_the_next_from_anywhere_in_reach() {
        if !crate::world::testing::tables_here() {
            return;
        }
        let mut b = painted();
        let mut me = player([0.0, 15.5, 0.0]);
        me.under_feet = 0;
        me.ink = 0.3;
        let mut fly = open_flyfish();
        fly.position = [0.0, 15.5, 14.0];
        fly.weak[0] = [0.0, 15.77, 13.0];
        fly.weak[1] = [2.88, 15.77, 13.0];
        fly.hp = [3600, 3000, 0];
        fly.state_time = 100.0;
        let w = see(&row(300, me, vec![fly]));
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 200));
        b.bomb_ink_f = Some(290);
        let fc = Forecast::new(&w);
        b.plan_stands(&w, &fc);
        let mut out = Vec::new();
        b.flyfish(&w, &fc, &mut out);
        let mut p = out.first().expect("a proposal").clone();
        assert!(p.shot.is_some_and(|s| s.throw.is_some()), "{}", p.why);
        p.feet = Feet::To([3.0, 15.5, 0.5], 0.4);
        p.swim = true;
        p.by_map = None;
        let (_, o) = b.weighed_for_test(&w, &p);
        assert!(
            o.terms.boss > 0.0,
            "{:?} {:?} {:?}",
            o.terms,
            o.dead_at,
            o.then
        );
    }

    /// The second bomb is the decision
    #[test]
    fn a_second_bomb_with_the_tank_back_and_no_chum_near_is_thrown() {
        if !crate::world::testing::tables_here() {
            return;
        }
        let mut b = painted();
        let mut me = player([-7.57, 15.5, -7.97]);
        me.under_feet = 0;
        me.motion = 150;
        me.ink = 0.73;
        me.velocity = [-0.002, 0.0, -0.04];
        me.aim_pitch = 0.253;
        let mut fly = open_flyfish();
        fly.position = [2.04, 19.5, -10.02];
        fly.forward = [-0.97, 0.0, 0.22];
        fly.weak[0] = [1.72, 19.77, -11.42];
        fly.weak[1] = [2.36, 19.77, -8.62];
        fly.hp = [3600, 3000, 0];
        fly.state_time = 215.0;
        fly.shots_left = 1;
        fly.shots_right = 1;
        let chums: Vec<_> = [
            [-24.59, 15.5, -13.08],
            [-25.73, 15.5, 6.08],
            [-22.35, 15.5, 4.84],
        ]
        .into_iter()
        .enumerate()
        .map(|(k, q)| {
            let mut c = salmonid(KIND_CHUM, q, 1000);
            c.record = 20 + k as u16;
            c
        })
        .collect();
        let mut missile = missile_at([-7.55, 15.5, -7.23]);
        missile.state_time = 6.0;
        let mut foes = vec![fly];
        foes.extend(chums);
        let mut r = row(67767, me, foes);
        r.attacks = Some(vec![missile]);
        let w = see(&r);
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 67767 - 215));
        b.bomb_ink_f = Some(67631);
        b.bomb_f = 67627;
        b.bomb_aim = [2.36, 19.77, -8.62];
        let d = b.decide(&w);
        assert!(
            matches!(d.feet, "flyfish" | "bomb"),
            "{} {} {:?} {}",
            d.feet,
            d.why,
            d.rejected,
            d.sums
        );
    }

    /// A second bomb with the aim held on the live launcher through the refill
    #[test]
    fn a_second_bomb_with_the_aim_held_through_the_refill_is_thrown_and_the_feet_swim_off() {
        let mut b = painted();
        let mut me = player([-7.57, 15.5, -7.97]);
        me.under_feet = 0;
        me.motion = 150;
        me.ink = 0.73;
        me.velocity = [-0.002, 0.0, -0.04];
        me.aim_pitch = 0.253;
        let mut fly = open_flyfish();
        fly.position = [2.04, 19.5, -10.02];
        fly.forward = [-0.97, 0.0, 0.22];
        fly.weak[0] = [1.72, 19.77, -11.42];
        fly.weak[1] = [2.36, 19.77, -8.62];
        fly.hp = [3600, 3000, 0];
        fly.state_time = 215.0;
        fly.shots_left = 1;
        fly.shots_right = 1;
        let chums: Vec<_> = [
            [-24.59, 15.5, -13.08],
            [-25.73, 15.5, 6.08],
            [-22.35, 15.5, 4.84],
        ]
        .into_iter()
        .enumerate()
        .map(|(k, q)| {
            let mut c = salmonid(KIND_CHUM, q, 1000);
            c.record = 20 + k as u16;
            c
        })
        .collect();
        let mut missile = missile_at([-7.55, 15.5, -7.23]);
        missile.state_time = 6.0;
        let mut foes = vec![fly];
        foes.extend(chums);
        // Its bearing and the throw's pitch
        let cup = [1.72, 19.77, -11.42];
        let (pitch, _) = gun::bomb_solve(flat(cup, me.position), flyfish_up(cup, 15.5))
            .or_else(|| {
                gun::bomb_solve(
                    flat(cup, me.position) + FLYFISH_THROW_SLACK,
                    flyfish_up(cup, 15.5),
                )
            })
            .expect("a throw from the refill's place");
        me.aim_pitch = pitch;
        let [fx, fz] = toward(me.position, cup);
        let mut r = row(67767, me, foes);
        r.camera.rotation = [[-fz, 0.0, fx], [0.0, 1.0, 0.0], [-fx, 0.0, -fz]];
        r.camera.position = [-7.57 - 4.0 * fx, 17.5, -7.97 - 4.0 * fz];
        r.attacks = Some(vec![missile]);
        let w = see(&r);
        b.flyfish_states
            .insert(w.foes[0].key(), (FLYFISH_SHOT, 67767 - 215));
        b.bomb_ink_f = Some(67631);
        b.bomb_f = 67627;
        b.bomb_aim = [2.36, 19.77, -8.62];
        let d = b.decide(&w);
        assert!(
            matches!(d.feet, "flyfish" | "bomb"),
            "{} {} {:?} {}",
            d.feet,
            d.why,
            d.rejected,
            d.sums
        );
    }

    #[test]
    fn a_chum_or_three_about_does_not_take_a_flyfishs_throw_out_of_the_sum() {
        // Three Chums within 6 at 780 HP: the pressed rule still waits a Stinger, and no longer a
        // Flyfish's throw or its stand
        let mut me = player([0.0, 15.5, 0.0]);
        me.hp = 780;
        let chums: Vec<_> = (0..3u16)
            .map(|k| {
                let mut c = salmonid(KIND_CHUM, [4.0, 15.5, f32::from(k) - 1.0], 1000);
                c.record = 10 + k;
                c
            })
            .collect();
        let w = see(&row(10, me, chums));
        let fc = Forecast::new(&w);
        let mut all: Vec<Proposal> = ["flyfish", "flyfish_wait", "stinger"]
            .into_iter()
            .map(|name| Proposal::new(Layer::Work, 1.0, name, ""))
            .collect();
        crate::brain::pressed(&w, &fc, &mut all);
        assert_eq!(all[0].layer, Layer::Work);
        assert_eq!(all[1].layer, Layer::Work);
        assert_eq!(all[2].layer, Layer::Idle);
    }

    /// Under a salvo with a launcher alive the dodge ends where a bomb still goes in: 13.6 off an
    /// open Flyfish 150 frames into its Shot, a missile fixed on the feet and the tank short of a
    /// bomb, the way `salvo_way` gives, gone along for 30 frames, and the feet at the end of the
    /// look's first stage on the move the brain decides are within its reach
    #[test]
    fn under_a_salvo_with_a_launcher_alive_the_dodge_ends_where_a_bomb_still_goes_in() {
        let mut me = player([16.5, 15.5, 0.0]);
        me.ink = 0.3;
        let mut fly = open_flyfish();
        fly.state_time = 150.0;
        let mut r = row(100, me, vec![fly]);
        r.attacks = Some(vec![missile_at([16.5, 15.5, 0.0])]);
        let w = see(&r);
        let fc = Forecast::new(&w);
        let b = painted();
        let (cup, _, far) = b.flyfish_ring(&w).expect("the ring of a firing Flyfish");
        let way = b.salvo_way(&w, &fc);
        let go = SWIM * 30.0;
        let then = [16.5 + way[0] * go, 15.5, way[1] * go];
        assert!(flat(then, cup) <= far, "{way:?} {:.1} off", flat(then, cup));
        let mut b = painted();
        let d = b.decide(&w);
        assert!(d.risk.looked, "{} {}", d.feet, d.why);
        let q = d.risk.foresight.feet[0];
        let off = (q[0] - cup[0]).hyp(q[1] - cup[2]);
        assert!(
            off <= far + 0.5,
            "{} {off:.1} off: {} | {:?} | {}",
            d.feet,
            d.why,
            d.rejected,
            d.sums
        );
    }

    /// The ring holds while a Flyfish's throw can still be made: 12 off with its launchers open 100
    /// frames into its Shot and a full tank; not when its throw would come after its launchers go
    /// up, nor once it has shot
    #[test]
    fn a_flyfishs_ring_holds_while_its_throw_can_still_be_made() {
        let b = painted();
        let ring_at = |feet: [f32; 3], ink: f32, beh: u8, age: f32| {
            let mut me = player(feet);
            me.ink = ink;
            let mut fly = open_flyfish();
            fly.behaviour_state = beh;
            fly.state_time = age;
            b.flyfish_ring(&see(&row(100, me, vec![fly])))
        };
        assert!(ring_at([18.0, 15.5, 0.0], 1.0, FLYFISH_SHOT, 100.0).is_some());
        assert!(ring_at([-30.0, 15.5, 0.0], 1.0, FLYFISH_SHOT, 0.0).is_none());
        assert!(ring_at([18.0, 15.5, 0.0], 0.1, FLYFISH_SHOT, 300.0).is_none());
        assert!(ring_at([18.0, 15.5, 0.0], 1.0, crate::rollout::FLYFISH_AFTER, 20.0).is_none());
    }

    /// A Flyfish 60 off in its Shot, its throw out of time from here, is where missiles come from
    /// and no more: a downed Scrapper's rear in reach has the gun, and the feet do not set off for
    /// the Flyfish
    #[test]
    fn a_flyfish_60_off_out_of_time_leaves_a_downed_scrappers_rear_in_reach_to_the_gun() {
        let mut scrapper = salmonid(KIND_SCRAPPER, [30.0, 15.5, 37.0], 5000);
        scrapper.behaviour_state = SCRAPPER_DOWNED;
        scrapper.forward = [0.0, 0.0, -1.0];
        let mut fly = salmonid(KIND_FLYFISH, [-30.0, 15.5, 41.0], 3600);
        fly.record = 2;
        fly.hp = [3600, 3000, 3000];
        fly.behaviour_state = FLYFISH_SHOT;
        fly.state_time = 100.0;
        fly.weak[0] = [-30.0, 15.77, 39.56];
        fly.weak[1] = [-30.0, 15.77, 42.44];
        let w = see(&row(10, player([30.0, 15.5, 41.0]), vec![scrapper, fly]));
        let mut b = brain();
        assert!(b.flyfish_ring(&w).is_none());
        let d = b.decide(&w);
        assert_eq!(
            d.gun, "scrapper_rear",
            "{} {} {:?} {}",
            d.feet, d.why, d.rejected, d.sums
        );
        assert!(
            !matches!(d.feet, "flyfish" | "flyfish_wait"),
            "{} {}",
            d.feet,
            d.why
        );
    }

    #[test]
    fn with_the_tank_down_to_a_bomb_a_chum_coming_is_shot_all_the_same() {
        // A reserve is for starting a fight with a window about to open, not a stop at each shot
        let mut me = player([0.0, 15.5, 0.0]);
        me.ink = 0.5;
        let mut fly = salmonid(KIND_FLYFISH, [35.0, 15.5, 0.0], 3600);
        fly.behaviour_state = 4;
        let mut chum = salmonid(KIND_CHUM, [6.0, 15.5, 0.0], 1000);
        chum.record = 2;
        let d = brain().decide(&see(&row(10, me, vec![fly, chum])));
        assert_eq!(
            d.gun, "fight",
            "{} {} {:?} {}",
            d.feet, d.why, d.rejected, d.sums
        );
    }

    #[test]
    fn running_from_an_eels_head_on_bare_ground_it_fires_as_it_goes_and_never_stands() {
        let me = player([30.0, 15.5, 39.0]);
        let mut s = salmonid(KIND_EEL, [30.0, 15.5, 30.0], 5000);
        // Grown: its tail follows its head (`danger::EEL_TAIL_STILL`)
        s.state_time = 600.0;
        s.aim = [30.0, 17.0, 9.6];
        let mut chum = salmonid(KIND_CHUM, [37.0, 15.5, 39.0], 1000);
        chum.record = 2;
        let mut b = brain();
        for f in 0..20u64 {
            let mut r = row(10 + f, me, vec![s, chum]);
            r.attacks = Some(
                (0..13)
                    .map(|k: u16| gameplay_data::state::Attack {
                        position: [30.0, 19.0, 30.0 - f32::from(k) * 1.7],
                        a: [30.0, 15.5, 30.0 - f32::from(k) * 1.7],
                        ..gameplay_data::state::Attack::unknown(
                            gameplay_data::state::ATTACK_EEL_POINT,
                            k,
                        )
                    })
                    .collect(),
            );
            let d = b.decide(&see(&r));
            // Its head 9 off comes at 0.086 a frame against a walk firing's 0.072: the Chum's three
            // shots cost the gap a unit at most, and a shot at a lesser with its head 7 to 11 off
            // was no likelier to be followed by its bite; what it must not do is stand
            assert_ne!(
                d.action.left_stick,
                Some(control::stick_rest()),
                "{} {}",
                d.feet,
                d.why
            );
            // And the gun, if on anything, on the Chum: the head takes nothing (the rows here never turn the aim, so whether the shot goes is not
            // what this can say)
            assert!(
                d.target.is_none_or(|(k, _)| k == KIND_CHUM),
                "{} {} {:?}",
                d.feet,
                d.gun,
                d.target
            );
        }
    }

    #[test]
    fn a_big_shot_waiting_is_gone_to_and_shot_within_reach() {
        let me = player([0.0, 15.5, 0.0]);
        let mut s = salmonid(KIND_BIG_SHOT, [30.0, 15.5, 0.0], 12000);
        s.behaviour_state = 6;
        let d = brain().decide(&see(&row(10, me, vec![s])));
        assert_eq!(d.feet, "big_shot", "{}", d.why);
        assert_ne!(d.action.left_stick, Some(control::stick_rest()));
        let mut s = salmonid(KIND_BIG_SHOT, [6.0, 15.5, 0.0], 12000);
        s.behaviour_state = 6;
        let d = brain().decide(&see(&row(10, me, vec![s])));
        assert_eq!(d.feet, "big_shot", "{}", d.why);
        assert_eq!(d.gun, "big_shot", "{}", d.why);
    }

    #[test]
    fn a_rain_bomb_with_the_feet_too_near_where_it_ends_goes_back_along_its_way() {
        let me = player([18.0, 15.5, 0.0]);
        let mut bomb = gameplay_data::state::Attack::unknown(ATTACK_RAIN_BOMB, 0);
        bomb.state = 1;
        bomb.position = [2.0, 16.5, 0.0];
        bomb.a = [1.0, 0.0, 0.0];
        bomb.b = [0.0, 16.5, 0.0];
        let mut r = row(10, me, vec![]);
        r.attacks = Some(vec![bomb]);
        let w = see(&r);
        let mut out = Vec::new();
        brain().drizzler(&w, &mut out);
        let Feet::To(q, _) = out[0].feet else {
            panic!("{:?}", out[0].feet)
        };
        assert!(toward(w.pos(), q)[0] > 0.9, "{q:?}");
        assert_eq!(out[0].name, "rain_bomb");
    }

    /// A rain bomb hanging at 16.5 along +x from its launcher at the origin, with so many frames left of it
    fn a_rain_bomb_hanging(left: f32, me: [f32; 3]) -> Vec<Proposal> {
        let mut bomb = gameplay_data::state::Attack::unknown(ATTACK_RAIN_BOMB, 0);
        bomb.state = 2;
        bomb.position = [16.5, 16.5, 0.0];
        bomb.a = [1.0, 0.0, 0.0];
        bomb.b = [0.0, 16.5, 0.0];
        bomb.r = RAIN_SLOW_FOR - left * RAIN_SLOW;
        let mut me = player(me);
        me.under_feet = 0;
        let mut r = row(10, me, vec![]);
        r.attacks = Some(vec![bomb]);
        let w = see(&r);
        let mut out = Vec::new();
        brain().drizzler(&w, &mut out);
        out
    }

    #[test]
    fn a_rain_bomb_hanging_has_the_feet_get_into_line_and_the_shots_wait_for_it_or_for_its_end() {
        // Off its line in time to get there: no shot yet, and the feet go for the line
        let out = a_rain_bomb_hanging(90.0, [20.0, 15.5, 6.0]);
        assert!(out[0].shot.is_none());
        let Feet::To(q, _) = out[0].feet else {
            panic!("{:?}", out[0].feet)
        };
        assert!(toward([20.0, 15.5, 6.0], q)[1] < -0.5, "{q:?}");
        // In line: at once, standing
        let out = a_rain_bomb_hanging(90.0, [24.0, 15.5, 0.0]);
        assert!(out[0].shot.is_some());
        assert_eq!(out[0].feet, Feet::Stay);
        // Off its line with its time nearly out: the shots go all the same
        let out = a_rain_bomb_hanging(30.0, [20.0, 15.5, 6.0]);
        assert!(out[0].shot.is_some());
    }

    #[test]
    fn a_chum_on_the_way_to_a_rain_bombs_line_has_the_gun_as_the_feet_go() {
        // The bomb hangs 16.5 along +x from its Drizzler at the origin with 90 frames left, the
        // feet 6.3 off its line on our ink, and a Chum 3 off between them and the line, where they
        // go
        let mut bomb = gameplay_data::state::Attack::unknown(ATTACK_RAIN_BOMB, 0);
        bomb.state = 2;
        bomb.position = [16.5, 16.5, 0.0];
        bomb.a = [1.0, 0.0, 0.0];
        bomb.b = [0.0, 16.5, 0.0];
        bomb.r = RAIN_SLOW_FOR - 90.0 * RAIN_SLOW;
        let mut me = player([20.0, 15.5, 6.0]);
        me.under_feet = 0;
        let mut drizzler = salmonid(KIND_DRIZZLER, [0.0, 15.5, 0.0], 9000);
        drizzler.record = 3;
        drizzler.behaviour_state = DRIZZLER_SHOT;
        let mut chum = salmonid(KIND_CHUM, [21.5, 15.5, 3.4], 1000);
        chum.record = 7;
        let mut r = row(10, me, vec![drizzler, chum]);
        r.attacks = Some(vec![bomb]);
        let d = painted().decide(&see(&r));
        assert_eq!(d.feet, "rain_bomb", "{} {}", d.why, d.sums);
        assert_eq!(
            d.gun_on.map(|(key, _)| key),
            Some((7, 1)),
            "{} {:?} {}",
            d.gun,
            d.gun_on,
            d.plan
        );
    }

    #[test]
    fn a_lids_head_is_shot_straight_from_where_that_clears_its_rim_and_lobbed_from_under_it() {
        let of = |lid_y: f32| {
            let rim = Rim {
                centre: [0.0, lid_y, 0.0],
                radius: LID_RIM,
                top: lid_y + LID_RIM_UP,
            };
            (rim, [0.0, lid_y + LID_HEAD_UP, 0.0])
        };
        let muzzle = |d: f32| [d, 15.5 + gun::MUZZLE_UP, 0.0];
        // From beside it on its ground: not from 4.5, and from 7
        let (rim, head) = of(16.54);
        assert!(!rim.clears(muzzle(4.5), head));
        assert!(rim.clears(muzzle(7.0), head));
        // Its middle 2.4 over the feet: no straight shot from there, and a lob
        let (rim, head) = of(17.9);
        assert!(!rim.clears(muzzle(7.0), head));
        let b = brain();
        let w = see(&row(10, player([7.0, 15.5, 0.0]), vec![]));
        assert!(b.head_shot_from(&w, w.pos(), head, &rim).is_some());
    }

    #[test]
    fn in_a_waves_last_seconds_kills_stop_and_what_is_held_goes_before_getting_away() {
        if !tables_here() {
            return;
        }
        let me = player([0.0, 15.5, 0.0]);
        let stinger = salmonid(KIND_STINGER, [8.0, 15.5, 0.0], 600);
        let mut r = row(10, me, vec![stinger]);
        r.timer_frames = EGGS_ONLY - 10;
        let d = brain().decide(&see(&r));
        assert_ne!(d.feet, "stinger", "{}", d.why);
        // An egg on the back, a Chum about to bite: home all the same
        let me = player([0.0, 15.5, 0.0]);
        let chum = salmonid(KIND_CHUM, [2.0, 15.5, 0.0], 1000);
        let mut r = row(10, me, vec![chum]);
        r.timer_frames = EGGS_ONLY - 10;
        r.egg_counts[0].held = 1;
        let d = brain().decide(&see(&r));
        assert_eq!(d.feet, "carry", "{}", d.why);
    }

    #[test]
    fn with_time_for_an_egg_and_not_for_a_fish_stick_the_egg_comes_first() {
        let (me, s) = at_a_fish_stick();
        let mut r = row(10, me, vec![s]);
        // From off it a Fish Stick takes about 2 s now, so that only a wave's last seconds leave no time for it
        r.timer_frames = EGGS_ONLY - 10;
        let mut egg = salmonid(0, [36.0, 15.5, 30.0], 0);
        egg.state = EGG_WAIT;
        r.eggs = Some(vec![egg]);
        let d = brain().decide(&see(&r));
        assert_eq!(d.feet, "fetch", "{}", d.schedule);
    }

    #[test]
    fn an_egg_over_the_shore_is_fetched_when_high_over_the_sea_and_not_at_its_edge() {
        // The sea from z 33 on: the shore's margin from 31.5
        let by_the_sea = || {
            let mut grid = Grid::flat(240, 240, 15.5).raised(186, 10.0);
            grid.ox = -60.0;
            grid.oz = -60.0;
            Brain::new(Some(Nav::new(grid, 15.0)))
        };
        let with_egg = |y: f32| {
            let mut r = row(10, player([30.0, 15.5, 28.0]), vec![]);
            let mut egg = salmonid(0, [30.0, y, 32.0], 0);
            egg.state = EGG_WAIT;
            r.eggs = Some(vec![egg]);
            r
        };
        // On a cliff's edge a Snatcher dropped it on
        assert_eq!(by_the_sea().decide(&see(&with_egg(18.5))).feet, "fetch");
        // At the water's edge, from a dry place in its reach, never into the sea
        let mut b = by_the_sea();
        assert_eq!(b.decide(&see(&with_egg(15.5))).feet, "fetch");
        let goal = b.path_of_test().last().copied().expect("a way");
        assert!(
            goal[1] > 15.2 && flat(goal, [30.0, 15.5, 32.0]) <= 1.6,
            "{goal:?}"
        );
        // On the sea's floor, out of reach from anywhere dry: no
        let mut r = row(10, player([30.0, 15.5, 28.0]), vec![]);
        let mut egg = salmonid(0, [30.0, 10.9, 34.0], 0);
        egg.state = EGG_WAIT;
        r.eggs = Some(vec![egg]);
        assert_ne!(by_the_sea().decide(&see(&r)).feet, "fetch");
    }

    #[test]
    fn a_throw_through_a_fish_stick_is_no_throw_and_a_clear_place_near_the_feet_is_gone_to() {
        // The basket 14 off along +x, a Fish Stick standing 6 along the way
        let me = player([30.0, 15.5, 30.0]);
        let mut b = brain();
        let basket = [44.0, 18.0, 30.0];
        let free = gun::egg_solve(14.0, 2.5, &b.egg_clear(me.position, basket));
        assert!(free.is_some(), "{free:?}");
        b.note_column_for_test([36.0, 15.5, 30.0]);
        let blocked = gun::egg_solve(14.0, 2.5, &b.egg_clear(me.position, basket));
        assert!(blocked.is_none(), "{blocked:?}");
        let q = [30.0, 15.5, 25.0];
        assert!(gun::egg_solve(flat(q, basket), 2.5, &b.egg_clear(q, basket)).is_some());
    }

    #[test]
    fn a_throw_is_made_only_where_its_way_to_the_basket_is_clear() {
        // Flat ground, the basket of Spawning Grounds 13 away; a wall a step ahead of the feet, higher than any arc
        // that clears it gets to the basket
        let free = gun::egg_solve(13.0, 2.5, &|_, _| true);
        assert!(free.is_some());
        let wall = gun::egg_solve(13.0, 2.5, &|x, y| !(1.5..3.0).contains(&x) || y > 12.0);
        assert!(wall.is_none(), "{wall:?}");
        // A low ledge half way: a higher arc than the flat one
        let ledge = gun::egg_solve(13.0, 2.5, &|x, y| !(5.0..6.0).contains(&x) || y > 4.5);
        let (flat_pitch, _) = free.unwrap();
        let (over, _) = ledge.expect("an arc over it");
        assert!(over > flat_pitch, "{over} {flat_pitch}");
    }

    #[test]
    fn a_lid_coming_down_has_the_aim_on_where_its_head_will_be_and_the_shots_as_it_lands() {
        let mut s = salmonid(KIND_LID, [30.0, 24.0, 37.0], 5000);
        s.behaviour_state = LID_CHARGE;
        s.state_time = 10.0;
        let me = player([30.0, 15.5, 30.0]);
        let d = brain().decide(&see(&level_row(10, me, vec![s])));
        assert_eq!(d.feet, "lid_ready", "{} {:?}", d.why, d.rejected);
        assert_eq!(d.class, Some(GunClass::Window), "{}", d.why);
        assert!(!d.action.buttons.contains(&"zr"), "{:?}", d.action);
    }

    #[test]
    fn a_steelhead_is_shot_from_far_and_from_before_its_bomb_shows() {
        if !crate::world::testing::tables_here() {
            return;
        }
        let mut s = salmonid(KIND_STEELHEAD, [30.0, 15.5, 40.0], 3000);
        s.forward = [0.0, 0.0, -1.0];
        // Walking: to a stand well off it, not under it
        s.behaviour_state = 4;
        let near = player([30.0, 15.5, 36.0]);
        let mut b = painted();
        let d = b.decide(&see(&row(10, near, vec![s])));
        assert_ne!(d.feet, "fight", "{} {}", d.why, d.schedule);
        let stand = b.steel_stand.expect("a place").stand;
        assert!(flat(stand, s.position) >= 9.0, "{stand:?}");
        // In its wind-up, there, the aim goes up already; the shots start before the bomb shows. The feet are put there, a situation of its
        // own: its sums are its own and not read on from the frame before, where they were elsewhere
        let there = player(stand);
        s.behaviour_state = 6;
        s.state_time = 40.0;
        b.forget_sums();
        let d = b.decide(&see(&row(11, there, vec![s])));
        assert_eq!(
            d.feet, "steelhead_bomb",
            "{} {:?} {}",
            d.why, d.rejected, d.schedule
        );
        assert!(!d.fired, "{}", d.why);
        s.state_time = 76.0;
        let d = b.decide(&see(&row(12, there, vec![s])));
        assert_eq!(d.class, Some(GunClass::Window), "{}", d.why);
    }

    #[test]
    fn a_maws_bomb_due_holds_the_camera_from_as_long_before_its_release_as_the_turn_takes_over_a_chum_ahead()
     {
        // `fight` on a Chum had the camera 135 degrees off the Maws till R went down 6 frames
        // before the release
        let b = painted();
        let mut me = player([30.0, 15.5, 30.0]);
        me.ink = 0.9;
        me.under_feet = 0;
        let mut maws = salmonid(KIND_MAWS, [34.5, 15.5, 30.0], 12000);
        maws.behaviour_state = MAWS_PRE_ATTACK;
        maws.state_time = 50.0;
        let chum = salmonid(KIND_CHUM, [30.0, 15.5, 36.0], 1000);
        let w = see(&row(1000, me, vec![maws, chum]));
        let mut out = Vec::new();
        b.maws(&w, &Forecast::new(&w), &mut out);
        let i = out
            .iter()
            .find(|i| i.name == "maws_bomb")
            .expect("its bomb");
        assert!(i.aiming.is_some(), "{}", i.why);
        let mut b = painted();
        let d = b.decide(&w);
        assert!(
            d.err.0.abs() > 45.0,
            "the camera on the Chum: {} {} err {:?}",
            d.feet,
            d.gun,
            d.err
        );
    }

    #[test]
    fn a_maws_bomb_whose_time_runs_out_far_off_its_aim_is_let_go_by_a_cancel_and_one_near_it_is_thrown()
     {
        // R let go 59 degrees off the Maws 4.9 off, the bomb landed 13 beyond, the tank 0.75 to
        // 0.05 for nothing
        let me = player([30.0, 15.5, 30.0]);
        let w = see(&row(30, me, vec![]));
        let held = |aim: [f32; 3]| Bomb {
            aim,
            pitch: 0.0,
            release_f: 15,
            latest_f: 25,
            way: None,
            within: Some(MAWS_SWALLOW - MAWS_PASS_MARGIN),
            cup: None,
        };
        // The camera looks down +z: 60 degrees off at 5
        let far = [30.0 + 5.0 * 0.866, 15.5, 30.0 + 5.0 * 0.5];
        let mut b = brain();
        b.bomb = Some(held(far));
        let d = b.decide(&w);
        assert!(b.bomb.is_none() && b.bomb_going.is_none(), "{}", d.why);
        assert!(
            d.action.buttons.contains(&"r") && d.action.buttons.contains(&"zl"),
            "{:?}",
            d.action.buttons
        );
        // 15 degrees off: thrown
        let near = [30.0 + 5.0 * 0.259, 15.5, 30.0 + 5.0 * 0.966];
        let mut b = brain();
        b.bomb = Some(held(near));
        b.decide(&w);
        assert!(b.bomb.is_none() && b.bomb_going.is_some());
    }

    #[test]
    fn with_r_down_the_camera_stays_on_the_bomb_target_and_a_chum_takes_no_shot() {
        let me = player([30.0, 15.5, 30.0]);
        let mut b = brain();
        let s = salmonid(KIND_CHUM, [36.0, 15.5, 30.0], 1000);
        let w = see(&row(10, me, vec![s]));
        b.bomb = Some(Bomb {
            aim: [30.0, 16.0, 36.0],
            pitch: 0.0,
            release_f: 15,
            latest_f: 25,
            way: None,
            within: None,
            cup: None,
        });
        let d = b.decide(&w);
        assert_eq!(d.feet, "bomb");
        assert!(d.action.buttons.contains(&"r") && !d.action.buttons.contains(&"zr"));
    }

    #[test]
    fn a_kill_window_keeps_the_feet_from_a_chum_not_biting_and_the_gun_too() {
        let me = player([30.0, 15.5, 30.0]);
        let chum = salmonid(KIND_CHUM, [30.0, 15.5, 38.0], 1000);
        let mut flipper = salmonid(KIND_FLIPPER, [29.76, 15.1, 36.0], 3000);
        flipper.record = 2;
        flipper.behaviour_state = danger::FLIPPER_DOWN;
        // The basket as near as on a stage, not the level scene's 65 off, whose carry would fade any kill's eggs by a quarter
        let mut w = see(&level_row(10, me, vec![chum, flipper]));
        w.basket = Some([22.0, 15.5, 30.0]);
        let d = brain().decide(&w);
        assert_eq!(d.gun, "flipper_down", "{}", d.why);
    }

    /// A Chum of 280 HP coming on 2.5 off, one shot from dead, takes the gun from one of 1000 HP 7
    /// off the camera was turned to: the gun held on what it was on gives way to what bites first
    #[test]
    fn a_chum_about_to_bite_takes_the_gun_from_a_far_one_it_was_held_on() {
        let mut me = player([30.0, 15.5, 12.0]);
        me.under_feet = 0;
        let mut far = salmonid(KIND_CHUM, [37.0, 15.5, 12.0], 1000);
        far.record = 2;
        let mut b = brain();
        for x in 0..40 {
            for z in 0..60 {
                b.paint.feet(10.0 + x as f32, z as f32, 0, 5);
            }
        }
        for f in 10..20 {
            b.decide(&see(&row(f, me, vec![far])));
        }
        let mut near = salmonid(KIND_CHUM, [30.0, 15.5, 14.5], 280);
        near.record = 3;
        let mut on_near = 0;
        for f in 20..30 {
            let d = b.decide(&see(&row(f, me, vec![far, near])));
            if d.gun_on.is_some_and(|(key, _)| key.0 == 3) {
                on_near += 1;
            }
        }
        assert!(on_near >= 7, "{on_near}");
    }

    /// A corridor of floor between the sea, up to a step with the upper level beyond it, with a ramp up part of the step when `ramp`; the feet are at the step's foot and an Eel comes at them along the corridor
    fn eel_at_a_step(ramp: bool, me: gameplay_data::state::Player) -> (Brain, World, Forecast) {
        let mut grid = Grid::flat(200, 200, 15.5)
            .raised(140, 17.0)
            .platform((0, 56), (0, 140), 10.0)
            .platform((64, 200), (0, 140), 10.0);
        if ramp {
            grid = grid.ramp((62, 64), (128, 140), 15.5, 17.0);
        }
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        let mut eel = salmonid(KIND_EEL, [30.0, 15.5, 47.5], 5000);
        // Grown: its tail follows its head (`danger::EEL_TAIL_STILL`)
        eel.state_time = 600.0;
        eel.record = 7;
        eel.aim = [30.0, 17.0, 47.5 - 12.0 * 1.7];
        let mut r = row(10, me, vec![eel]);
        r.attacks = Some(
            (0..13)
                .map(|k: u16| gameplay_data::state::Attack {
                    position: [30.0, 19.0, 47.5 - f32::from(k) * 1.7],
                    a: [30.0, 15.5, 47.5 - f32::from(k) * 1.7],
                    ..gameplay_data::state::Attack::unknown(
                        gameplay_data::state::ATTACK_EEL_POINT,
                        k,
                    )
                })
                .collect(),
        );
        let w = see(&r);
        let fc = Forecast::new(&w);
        b.plan_eel(&w, &fc);
        (b, w, fc)
    }

    /// At a step's foot with an Eel's head coming 20 off and its tail 20 behind it, the driver is
    /// far from the top as the feet would go up, and comes in reach some 150 frames later on along
    /// the head's way after them, its head with no way up: the top is a stand, its kill from when
    /// the tail comes by, the shot held for then where the tail will be, and the look's tail going
    /// that way too
    #[test]
    fn a_steps_top_is_a_stand_where_the_tail_comes_by_after_the_climb_and_the_head_goes_round() {
        let me = player([30.0, 15.5, 69.0]);
        let (b, w, fc) = eel_at_a_step(false, me);
        let c = b.eel_climb.clone().expect("a climb");
        let eel = fc.eel.as_ref().unwrap();
        assert!(
            c.top[1] > 16.9 && flat(c.top, me.position) <= EEL_FOOT_REACH,
            "{c:?}"
        );
        let up = c.climb_from + c.climb;
        assert!(
            !eel.driver_in_reach(c.top, eel.tail_toward(up, c.turn)),
            "{c:?}"
        );
        assert!(c.shoot_at > up + 100.0, "{c:?}");
        assert!(eel.driver_in_reach(c.top, eel.tail_toward(c.shoot_at, c.turn)));
        assert!(c.shoots >= c.kill - 1.0, "{c:?}");
        let mut out = Vec::new();
        b.eel(&w, &fc, &mut out);
        let j = out
            .iter()
            .find(|p| p.name == "eel_climb")
            .expect("the climb's move");
        let shot = j.shot.expect("its held shot");
        assert!(
            shot.hold_fire && shot.tail_toward == Some(c.turn),
            "{shot:?}"
        );
        assert!(
            (shot.window.unwrap().0 - c.shoot_at).abs() < 1.0,
            "{shot:?} {c:?}"
        );
        let (b, _, _) = eel_at_a_step(true, me);
        assert!(b.eel_climb.is_none(), "{:?}", b.eel_climb);
    }

    /// A Flyfish's stand found 40 frames ago 17 off by a way of 100 frames, the feet gone nowhere
    /// since: 100 frames to it in the look, not the 60 the clock leaves
    #[test]
    fn a_flyfish_stand_the_feet_have_not_gone_toward_is_as_far_in_the_look_as_when_it_was_found() {
        let mut b = brain();
        let me = player([10.0, 15.5, 0.0]);
        let w = see(&row(140, me, vec![]));
        let stand = [27.0, 15.5, 0.0];
        b.flyfish_way = Some((stand, 100.0, 100, me.position));
        let frames = b.flyfish_arrive(&w, stand);
        assert!(frames >= 99.0, "{frames}");
    }

    /// The gun on a downed Scrapper's rear stays there while a Chum walks in from 12 to 8 off, not
    /// about to bite: a change to it costs the switch's egg in the sum, which nothing of the Chum's
    /// makes up
    #[test]
    fn the_gun_on_a_downed_scrappers_rear_stays_there_while_a_chum_walks_in_not_about_to_bite() {
        let mut scrapper = salmonid(KIND_SCRAPPER, [30.0, 15.5, 37.0], 5000);
        scrapper.behaviour_state = SCRAPPER_DOWNED;
        scrapper.forward = [0.0, 0.0, -1.0];
        let feet = [30.0, 15.5, 41.0];
        let mut b = brain();
        let (mut on_rear, mut on_chum, mut changes, mut last) = (0, 0, 0, None);
        for k in 0..40u16 {
            let mut chum = salmonid(KIND_CHUM, [42.0 - f32::from(k) * 0.1, 15.5, 41.0], 1000);
            chum.record = 3;
            let d = b.decide(&see(&row(
                10 + u64::from(k),
                player(feet),
                vec![scrapper, chum],
            )));
            let on = d.gun_on.map(|(key, _)| key.0);
            match on {
                Some(1) => on_rear += 1,
                Some(3) => on_chum += 1,
                _ => {}
            }
            if on.is_some() && last.is_some() && on != last {
                changes += 1;
            }
            if on.is_some() {
                last = on;
            }
        }
        assert!(
            on_rear >= 30 && on_chum == 0 && changes <= 1,
            "rear {on_rear} chum {on_chum} changes {changes}"
        );
    }

    /// A Maws's bomb is thrown from out of what its rise takes: with the feet 3 off its middle in
    /// its rise the feet go out of its zone first, and 5 off they stand
    #[test]
    fn a_maws_bomb_goes_from_out_of_its_rise() {
        let stand_of = |off: f32| {
            let me = player([30.0, 15.5, 30.0]);
            let mut maws = salmonid(KIND_MAWS, [30.0, 15.5, 30.0 + off], 12000);
            maws.behaviour_state = MAWS_PRE_ATTACK;
            maws.state_time = 20.0;
            let w = see(&row(1000, me, vec![maws]));
            let fc = Forecast::new(&w);
            let mut out = Vec::new();
            brain().maws(&w, &fc, &mut out);
            let i = out
                .into_iter()
                .find(|i| i.name == "maws_bomb")
                .expect("a bomb for it");
            (i.feet, maws.position)
        };
        let (feet, at) = stand_of(3.0);
        let Feet::To(q, r) = feet else {
            panic!("{feet:?}")
        };
        assert!(flat(q, at) - r >= 3.5 + MAWS_STAND_OUT - 0.01, "{q:?} {r}");
        assert!(q[2] < 30.0, "away from it: {q:?}");
        assert_eq!(stand_of(5.0).0, Feet::Stay);
    }

    #[test]
    fn a_maws_about_to_come_up_gets_its_bomb_at_its_time() {
        let me = player([30.0, 15.5, 30.0]);
        let mut maws = salmonid(KIND_MAWS, [30.0, 15.5, 35.0], 12000);
        maws.behaviour_state = MAWS_PRE_ATTACK;
        maws.state_time = 58.0;
        let mut b = brain();
        let w = see(&row(1000, me, vec![maws]));
        // The first present commits R, the next holds it
        b.decide(&w);
        let d = b.decide(&w);
        assert!(d.action.buttons.contains(&"r"), "{:?}", d.action.buttons);
    }

    #[test]
    fn home_is_where_a_banks_within_reach_of_the_basket() {
        // The basket 3 in from a step's edge, 1.1 over its level, and the feet 11 off on the ground
        // 1.5 under it as a wave starts, as on Spawning Grounds at normal tide
        let grid = Grid::flat(80, 80, 15.5).raised(40, 17.0);
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        let basket = [20.0, 18.1, 23.0];
        let mut w = see(&row(10, player([20.0, 15.5, 12.0]), vec![]));
        w.basket = Some(basket);
        b.decide(&w);
        let home = b.home;
        assert!(crate::brain::bank_level(home[1], basket), "{home:?}");
        // And the feet that come within reach of it stop where A banks
        let arrive = flat(home, basket) + crate::brain::HOME_ARRIVE;
        assert!(arrive <= crate::brain::DEPOSIT_GOAL + 0.01, "{home:?}");
        // On the side the feet came from
        assert!(home[2] < basket[2], "{home:?}");
    }

    #[test]
    fn an_egg_by_the_basket_from_under_its_step_is_banked_there_with_no_jump() {
        // The basket 4.75 in from a 1.5 step's face, as Spawning Grounds'; the feet under the step
        // 4.9 off with an egg
        let grid = Grid::flat(80, 80, 15.5).raised(40, 17.0);
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        let basket = [20.0, 18.1, 24.75];
        let mut me = player([20.5, 15.5, 19.9]);
        me.under_feet = 0;
        let mut r = row(10, me, vec![]);
        r.egg_counts[0].held = 1;
        let mut w = see(&r);
        w.basket = Some(basket);
        let mut a = false;
        for f in 10..20 {
            let mut r = row(f, me, vec![]);
            r.egg_counts[0].held = 1;
            let mut w = see(&r);
            w.basket = Some(basket);
            let d = b.decide(&w);
            assert!(
                !d.action.buttons.contains(&"b"),
                "{f} {:?} {} {}",
                d.action.buttons,
                d.feet,
                d.why
            );
            a |= d.action.buttons.contains(&"a");
        }
        assert!(a);
        let _ = w;
    }

    #[test]
    fn a_running_scrapper_in_front_gets_the_feet_going() {
        let me = player([30.0, 15.5, 30.0]);
        let mut scrapper = salmonid(KIND_SCRAPPER, [30.0, 15.5, 33.0], 5000);
        scrapper.behaviour_state = 4;
        scrapper.forward = [0.0, 0.0, -1.0];
        let mut flipper = salmonid(KIND_FLIPPER, [38.0, 15.5, 30.0], 3000);
        flipper.record = 2;
        flipper.behaviour_state = danger::FLIPPER_DOWN;
        let d = brain().decide(&see(&row(10, me, vec![scrapper, flipper])));
        assert_ne!(
            d.action.left_stick,
            Some(control::stick_rest()),
            "{}",
            d.why
        );
    }

    /// A missile in its `Curve`, its place fixed, landing about 70 frames on
    fn missile_at(place: [f32; 3]) -> gameplay_data::state::Attack {
        let mut missile =
            gameplay_data::state::Attack::unknown(gameplay_data::state::ATTACK_MISSILE, 0);
        missile.state = 4;
        missile.state_time = 0.0;
        missile.position = [place[0], place[1] + 20.0, place[2]];
        missile.b = place;
        missile.r = 0.42;
        missile
    }

    /// A Chum coming on with a downed Flipper about: the gun stays on what it went on, frame after
    /// frame, and does not swing from one to the other and back
    #[test]
    fn a_chum_coming_on_by_a_downed_flipper_keeps_the_gun_on_what_it_went_on() {
        let mut b = painted();
        let mut flipper = salmonid(KIND_FLIPPER, [-8.0, 15.5, 6.0], 2000);
        flipper.record = 2;
        flipper.behaviour_state = danger::FLIPPER_DOWN;
        let mut first = None;
        for f in 10..40 {
            let chum = salmonid(KIND_CHUM, [0.0, 15.5, 9.5 - 0.077 * (f - 10) as f32], 400);
            let d = b.decide(&see(&row(f, player([0.0, 15.5, 0.0]), vec![chum, flipper])));
            let Some((key, _)) = d.gun_on else { continue };
            match first {
                None => first = Some(key),
                Some(k) => assert_eq!(k, key, "frame {f}: {} {}", d.feet, d.why),
            }
        }
        assert!(first.is_some());
    }

    #[test]
    fn a_missile_counts_from_shortly_before_its_place_is_fixed() {
        let me = player([0.0, 15.5, 0.0]);
        let mut missile =
            gameplay_data::state::Attack::unknown(gameplay_data::state::ATTACK_MISSILE, 0);
        missile.state = 3;
        missile.state_time = 10.0;
        let mut r = row(10, me, vec![]);
        r.attacks = Some(vec![missile]);
        assert!(!Forecast::new(&see(&r)).salvo);
        missile.state_time = 60.0;
        r.attacks = Some(vec![missile]);
        assert!(Forecast::new(&see(&r)).salvo);
    }

    #[test]
    fn a_missile_lands_when_its_states_say_and_not_by_its_height() {
        let me = player([0.0, 15.5, 0.0]);
        let mut missile = missile_at([0.0, 15.5, 0.0]);
        let lands_in = |m: gameplay_data::state::Attack| {
            let mut r = row(10, me, vec![]);
            r.attacks = Some(vec![m]);
            Forecast::new(&see(&r)).zones[0].frames
        };
        assert_eq!(lands_in(missile), 72.0);
        missile.state = 5;
        missile.state_time = 26.0;
        assert_eq!(lands_in(missile), 21.0);
        missile.state = 6;
        missile.state_time = 11.0;
        assert_eq!(lands_in(missile), 10.0);
    }

    #[test]
    fn under_a_salvo_the_feet_go_on_as_they_were_and_past_what_lands_ahead_they_turn() {
        let mut me = player([0.0, 15.5, 0.0]);
        me.velocity = [0.19, 0.0, 0.0];
        // Where the feet were
        let mut r = row(10, me, vec![]);
        r.attacks = Some(vec![missile_at([-6.0, 15.5, 0.0])]);
        let w = see(&r);
        let fc = Forecast::new(&w);
        let way = brain().salvo_way(&w, &fc);
        assert!(way[0] > 0.9, "{way:?}");
        // Landing where the way would have them then: anywhere else
        let mut r = row(10, me, vec![]);
        let mut ahead = missile_at([13.0, 15.5, 0.0]);
        ahead.state = 5;
        ahead.state_time = 0.0;
        // 47 frames on, at a walk's speed over ground not known as ours
        ahead.b = [4.5, 15.5, 0.0];
        r.attacks = Some(vec![ahead]);
        let w = see(&r);
        let fc = Forecast::new(&w);
        let way = brain().salvo_way(&w, &fc);
        assert!(way[1].abs() > 0.5, "{way:?}");
    }

    #[test]
    fn under_a_salvo_a_throw_being_aimed_keeps_the_feet() {
        let me = player([0.0, 15.5, 0.0]);
        let mut r = row(10, me, vec![]);
        r.attacks = Some(vec![missile_at([20.0, 15.5, 0.0])]);
        let w = see(&r);
        let mut b = brain();
        let mut aiming = Proposal::new(Layer::Work, 1.0, "test", "");
        aiming.feet = Feet::Stay;
        aiming.aiming = Some(10.0);
        let mut run = Proposal::new(Layer::Survive, 1.5, "under_fire", "");
        run.feet = Feet::Dir([1.0, 0.0]);
        run.keep_going = true;
        assert_eq!(b.arbitrate_for_test(&w, vec![run, aiming]).feet, "test");
    }

    #[test]
    fn a_place_with_no_way_to_it_does_not_hold_the_feet() {
        let me = player([30.0, 15.5, 30.0]);
        let w = see(&row(10, me, vec![]));
        let mut b = brain();
        // Off the map: no path, and shore as far as the map says
        let mut i = Proposal::new(Layer::Work, 1.0, "test", "");
        i.feet = Feet::To([500.0, 15.5, 500.0], 0.5);
        b.drive_for_test(&w, i);
        assert!(b.has_no_way("test", 11));
    }

    #[test]
    fn hit_again_and_again_with_nothing_near_the_feet_still_go() {
        let me = player([0.0, 15.5, 0.0]);
        let mut b = brain();
        b.escape_until = 100;
        let d = b.decide(&see(&row(10, me, vec![])));
        assert_eq!(d.feet, "escape");
        assert_ne!(d.action.left_stick, Some(control::stick_rest()));
    }

    #[test]
    fn hit_three_times_in_a_second_it_gets_out_whatever_it_was_doing() {
        let mut b = brain();
        let mut t = Tracker::default();
        let mut last = None;
        for (k, hp) in [1000, 900, 800, 700, 700].into_iter().enumerate() {
            let mut me = player([30.0, 15.5, 30.0]);
            me.hp = hp;
            let w = t.see(&row(100 + k as u64 * 10, me, vec![])).unwrap();
            last = Some(b.decide(&w));
        }
        assert_eq!(last.unwrap().feet, "escape");
    }

    #[test]
    fn at_a_ring_with_nothing_on_it_the_trigger_is_down() {
        let mut me = player([30.0, 15.5, 22.5]);
        me.under_feet = 4;
        let mut s = salmonid(crate::world::KIND_FLIPPER, [30.0, 15.5, 30.0], 12000);
        s.behaviour_state = danger::FLIPPER_THROW;
        s.aim = [30.0, 15.5, 30.0];
        let mut b = brain();
        let fired = (10..70).any(|f| {
            let d = b.decide(&see(&row(f, me, vec![s])));
            d.feet == PAINT_RING && d.action.buttons.contains(&"zr")
        });
        assert!(fired);
    }

    #[test]
    fn a_ring_about_to_land_is_left() {
        let me = player([30.0, 15.5, 30.0]);
        let mut s = salmonid(KIND_FLIPPER, [31.0, 25.0, 30.0], 12000);
        s.behaviour_state = danger::FLIPPER_DIVE_START;
        s.state_time = 100.0;
        s.aim = [31.0, 15.5, 30.0];
        let d = brain().decide(&see(&row(10, me, vec![s])));
        assert_eq!(d.feet, "leave");
        assert_ne!(d.action.left_stick.unwrap(), control::stick_rest());
    }

    #[test]
    fn nothing_going_on_stays_and_is_not_idle() {
        let mut me = player([-10.0, 15.5, -10.0]);
        me.under_feet = 0;
        let mut b = painted();
        // The first present sets home, and it fills the tank as a squid with all the ground ours
        let first = b.decide(&see(&row(10, me, vec![])));
        let line = &first.action.buttons;
        assert!(line.contains(&"zl") || line.contains(&"zr"), "{line:?}");
        let d = b.decide(&see(&row(11, me, vec![])));
        assert_eq!(d.feet, "patrol");
        assert!(!d.idle, "{:?}", d.feet);
    }

    #[test]
    fn the_arcs_cross_the_ring_from_outside() {
        let c = [10.0, 15.5, 10.0];
        let stand = [2.5, 15.5, 10.0];
        let points = ring_points(None, c, stand);
        assert!(
            points
                .iter()
                .all(|q| flat(*q, c) <= danger::FLIPPER_RING + 0.5)
        );
        assert!(points.iter().any(|q| q[0] > 13.0));
        assert!(points.iter().any(|q| q[2] > 14.5));
        assert!(points.iter().any(|q| q[2] < 5.5));
        assert!(points.iter().all(|q| flat(*q, stand) <= 11.01));
    }

    /// A Chum walking across beyond a wall: the lob over it is aimed ahead of the Chum by the lob's
    /// own flight, longer than a straight shot's, so it comes down where the Chum is by then
    #[test]
    fn a_lob_at_a_chum_walking_across_is_led_by_its_own_flight() {
        // A wall 2 high across the way at z 25 to 26.5, the Chum 12 off beyond it walking +x at a Chum's 0.077
        let grid = Grid::flat(120, 120, 15.5).platform((0, 120), (50, 53), 17.5);
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        let mut t = Tracker::default();
        let me = player([30.0, 15.5, 20.0]);
        let mut w = None;
        for k in 0..10u64 {
            let chum = salmonid(KIND_CHUM, [29.0 + 0.077 * k as f32, 15.5, 32.0], 1000);
            w = t.see(&level_row(10 + k, me, vec![chum]));
        }
        let w = w.unwrap();
        let s = w.foes[0].clone();
        let mut go = Proposal::new(Layer::Fight, 1.0, "fight", "");
        go.feet = Feet::Stay;
        go.shot = Some(Shot::at(GunClass::Threat, &s, s.pos, 1.0));
        let d = b.drive_for_test(&w, go);
        assert!(d.lob, "no lob: {:?}", d.err);
        // The bearing the aim was asked for, against a straight shot's lead: further along the Chum's way, which is to the camera's left (+x)
        let forward = w.view.unwrap().forward_flat();
        let flat_lead = crate::geom::along(s.pos, s.vel, gun::flight_frames(12.0) + 3.0);
        let straight = gun::solve(w.pos(), forward, flat_lead).bearing;
        assert!(
            d.err.0 < straight - 1.0,
            "aimed {:.1}, a straight shot's lead {straight:.1}",
            d.err.0
        );
    }

    /// A downed Scrapper's rear toward the sea, a Cohock coming: the stand is one from which its
    /// knock does not carry the feet over the sea, round the back's side, not the best distance
    /// straight behind on the cliff
    #[test]
    fn a_downed_scrappers_rear_by_the_sea_is_shot_from_where_a_knock_does_not_go_in() {
        // The sea from z 40, the Scrapper down at z 30 facing -z, so its back to the sea
        let grid = Grid::flat(120, 120, 15.5).channel(80, 120, 10.0);
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        let mut scrapper = salmonid(KIND_SCRAPPER, [30.0, 15.5, 30.0], 5000);
        scrapper.behaviour_state = SCRAPPER_DOWNED;
        scrapper.forward = [0.0, 0.0, -1.0];
        let cohock = salmonid(crate::world::KIND_COHOCK, [30.0, 15.5, 26.0], 4000);
        let me = player([36.0, 15.5, 30.0]);
        let w = see(&row(10, me, vec![scrapper, cohock]));
        let fc = Forecast::new(&w);
        b.plan_rear(&w, &fc);
        let stand = b.rear_plan.expect("a rear stand").stand;
        let knocked = b.sea_along(stand, toward([30.0, 15.5, 26.0], stand), 8.0);
        assert!(knocked.is_none_or(|d| d > 4.8), "{stand:?} {knocked:?}");
    }

    /// An Eel's head on top of a step 1.5 high, its feet below it 8 off the step's face: its ground
    /// has it at them by the ramp 15 east and back, not off the step's face in some 90 frames
    #[test]
    fn an_eels_head_on_a_step_gets_to_feet_under_it_by_the_ramp() {
        let grid = Grid::flat(120, 120, 15.5)
            .raised(60, 17.0)
            .ramp((70, 80), (50, 60), 15.5, 17.0);
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        // The feet 8 off the face, farther than it follows them down off it ([`EEL_FOLLOWS_DOWN`])
        let mut me = player([20.0, 15.5, 22.0]);
        me.under_feet = 0;
        // Its head on the step at z 35 going west, its body back east along it, its driver at the tail
        let mut s = salmonid(KIND_EEL, [21.5, 17.0, 35.0], 5000);
        s.forward = [-1.0, 0.0, 0.0];
        s.aim = [40.0, 18.5, 35.0];
        let mut r = row(10, me, vec![s]);
        r.attacks = Some(
            (0..12)
                .map(|k: u16| gameplay_data::state::Attack {
                    position: [20.0 + f32::from(k) * 1.7, 20.5, 35.0],
                    a: [20.0 + f32::from(k) * 1.7, 17.0, 35.0],
                    ..gameplay_data::state::Attack::unknown(
                        gameplay_data::state::ATTACK_EEL_POINT,
                        k,
                    )
                })
                .collect(),
        );
        let w = see(&r);
        let fc = Forecast::new(&w);
        b.plan_eel(&w, &fc);
        let (times, _) = b.eel_ground.as_ref().expect("its ground");
        let nav = b.nav.as_ref().unwrap();
        let (ix, iz) = nav.grid.cell_of(20.0, 22.0).unwrap();
        let at_feet = times[iz * nav.grid.nx + ix];
        // The way round: 15 east on top, down the ramp's 5, and 17 back west, at its speed
        assert!(at_feet > 30.0 / EEL_SPEED, "{at_feet}");
    }

    /// The same step, its head on top 2 from the face and 5.2 off the feet below: that near it
    /// follows them straight off the face, as the real one does
    #[test]
    fn an_eels_head_on_a_step_near_feet_under_it_follows_them_off_its_face() {
        let grid = Grid::flat(120, 120, 15.5)
            .raised(60, 17.0)
            .ramp((70, 80), (50, 60), 15.5, 17.0);
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        let mut me = player([20.0, 15.5, 27.0]);
        me.under_feet = 0;
        let mut s = salmonid(KIND_EEL, [21.5, 17.0, 32.0], 5000);
        s.state_time = 600.0;
        s.forward = [-1.0, 0.0, 0.0];
        s.aim = [40.0, 18.5, 32.0];
        let mut r = row(10, me, vec![s]);
        r.attacks = Some(
            (0..12)
                .map(|k: u16| gameplay_data::state::Attack {
                    position: [20.0 + f32::from(k) * 1.7, 20.5, 32.0],
                    a: [20.0 + f32::from(k) * 1.7, 17.0, 32.0],
                    ..gameplay_data::state::Attack::unknown(
                        gameplay_data::state::ATTACK_EEL_POINT,
                        k,
                    )
                })
                .collect(),
        );
        let w = see(&r);
        let fc = Forecast::new(&w);
        b.plan_eel(&w, &fc);
        let (times, _) = b.eel_ground.as_ref().expect("its ground");
        let nav = b.nav.as_ref().unwrap();
        let (ix, iz) = nav.grid.cell_of(20.0, 27.0).unwrap();
        let at_feet = times[iz * nav.grid.nx + ix];
        // Straight down the face: its 5 or so to the feet, not the 30 round by the ramp
        assert!(at_feet < 8.0 / EEL_SPEED, "{at_feet}");
    }

    /// Feet on the step's top by its face with the head 11 off on the same top: a way down off the
    /// face is no way out of it, since by the time it gets to the face it is near them and follows
    /// them down
    #[test]
    fn a_way_down_a_steps_face_has_the_head_following_from_where_it_gets_near() {
        let grid = Grid::flat(120, 120, 15.5)
            .raised(60, 17.0)
            .ramp((70, 80), (50, 60), 15.5, 17.0);
        let mut b = Brain::new(Some(Nav::new(grid, 15.0)));
        let me = player([20.0, 17.0, 31.0]);
        let mut s = salmonid(KIND_EEL, [31.0, 17.0, 33.0], 5000);
        s.state_time = 600.0;
        s.forward = [-1.0, 0.0, 0.0];
        s.aim = [45.0, 18.5, 33.0];
        let mut r = row(10, me, vec![s]);
        r.attacks = Some(
            (0..12)
                .map(|k: u16| gameplay_data::state::Attack {
                    position: [31.0 + f32::from(k) * 1.2, 20.5, 33.0],
                    a: [31.0 + f32::from(k) * 1.2, 17.0, 33.0],
                    ..gameplay_data::state::Attack::unknown(
                        gameplay_data::state::ATTACK_EEL_POINT,
                        k,
                    )
                })
                .collect(),
        );
        let w = see(&r);
        let fc = Forecast::new(&w);
        b.plan_eel(&w, &fc);
        let (times, _) = b.eel_ground.as_ref().expect("its ground");
        let nav = b.nav.as_ref().unwrap();
        // Below the face, 3 off the feet
        let (ix, iz) = nav.grid.cell_of(20.0, 28.0).unwrap();
        let below = times[iz * nav.grid.nx + ix];
        // Along the top to the face by the feet and down it, some 12, not the 25 round by the ramp
        assert!(below < 16.0 / EEL_SPEED, "{below}");
    }
}
