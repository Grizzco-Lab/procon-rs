//! Going up: the one chain every task calls, whether the path has a step on it, a Fish Stick has to
//! be climbed or a place up a wall is the way out. A step a held jump gets over is jumped. Anything
//! higher takes one sweep of the gun as the player does it, then ZL and the stick into the wall: a
//! tap if the feet are on the enemy's ink, as anywhere, and the squid swims up what was painted, at
//! 0.139 a frame with B going in pulses, 0.096 without, and comes out on top by itself.
//!
//! Past the ink it goes on by what it has and falls, and ZL with the stick into the wall takes it
//! back into the ink lower down. So a strip that ends within a tap of the top is enough, and it
//! reaches from further off than one past it. B held on the ink for 55 frames charges a surge,
//! still climbing at 0.094, and let go it runs to the ink's end at 0.2 a frame and 2 to 3 past it.
//! That goes high and falls back, a waste of frames and a weak move, so it is only for a top a tap
//! does not reach: after a fall with the top nearly reached a surge goes from where the ink takes
//! it back, else it paints from there up. What still does not go is given up, saying why: nothing
//! stands below a wall looking up.
//!
//! It does not know why it is going up. The brain starts one when a task asks ([`crate::brain::Feet::Wall`])
//! or the next step of the path is one, and the planners count its frames ([`crate::nav::up_cost`]).

use crate::fishlaw::{POST_FOOT, POST_TALL, POST_TOP};
use crate::geom::{flat, toward, unit2};
use crate::gun;
use crate::nav::JUMP_UP;
use crate::world::World;

/// Frames B is held for a jump: the longer the higher
pub const JUMP_HOLD: u64 = 32;
/// A small step's jump, by the form it goes in: a squid at speed on our ink takes off this far off
/// the face and no nearer, ZL held to the top; anything else jumps as a kid, ZL let go, from where
/// it is once within the kid's distance, which a kid may be flush with
pub const STEP_SQUID_FROM: f32 = 1.75;
pub const STEP_SQUID_TO: f32 = 2.5;
pub const STEP_KID_TO: f32 = 2.0;
/// The speed toward the step a squid jumps as one at, and how often in all
const STEP_SQUID_SPEED: f32 = 0.12;
const STEP_TRIES: u32 = 3;
/// Frames after B before the feet may be off the ground for sure
const JUMP_LEAVES: u64 = 10;
/// A jump is down again with the feet on its top, or back within this of its foot's height, or this
/// many frames after B at the most: going up the face the feet read ground, not the air
const JUMP_DOWN: f32 = 0.3;
const JUMP_MOST: u64 = 90;
/// What the feet read in the air
pub const AIR: u8 = 5;
/// How far along its line a shot paints from
pub const PAINT_REACH: f32 = 10.2;
/// The steepest a shot is asked for, degrees: the aim comes up to about 0.93 quickly
pub const STEEPEST: f32 = 73.0;
/// The sweep's frames for each unit of wall going up, how near its top the aim has to get, degrees,
/// the most it is waited for (near its top the aim comes slowly, 26 frames to halve what is left),
/// and frames of fire there after
const PAINT_WALL: f32 = 5.5;
const PAINT_AT_TOP: f32 = 2.0;
const PAINT_TOP_WAIT: f32 = 30.0;
const PAINT_REST: f32 = 12.0;
/// The aim's way to where the sweep starts, for a plan: from level
pub(crate) const PAINT_AIM: f32 = 10.0;
/// How far up from the foot the wall's part starts, and past the top it ends
const PAINT_START: f32 = 0.3;
pub const PAINT_OVER: f32 = 0.5;
/// Frames of acting on the paint over what its sweep takes, before it is given up: the aim is not getting there
const PAINT_SLACK: u64 = 60;
/// Frames of a swim gaining nothing along the lane, and up the wall, before it is painted from there
const SWIM_STALL: u64 = 30;
pub(crate) const WALL_STALL: u64 = 12;
/// A short B press going into the face, then ZL and the stick through the lip, including any air
/// above it.
pub(crate) const INK_JUMP_NEAR: f32 = 1.0;
/// And out of the enemy's ink, where a jump goes 0.02 a frame forward and 0.6 up: at the wall
const WADE_JUMP_NEAR: f32 = 0.45;

/// How near the wall feet are to be to jump at its ink, by the ground they jump from
pub(crate) fn ink_jump_near(on_enemy: bool) -> f32 {
    if on_enemy {
        WADE_JUMP_NEAR
    } else {
        INK_JUMP_NEAR
    }
}
/// B held for a surge, frames, and the frames it then runs with the stick up and B off
const SURGE_CHARGE: u64 = 55;
const SURGE_RUN: u64 = 40;
/// How much higher a surge gets than B's pulses did, past the same ink's end
const SURGE_OVER_PULSES: f32 = 1.3;
/// A wall this tall has its strip end this far short of its top: none now, for a top left bare is no way onto it for anyone, and a wall bare at its top edge does not count as painted; 0.5 had
/// it reach from a little further off, near the edge of a Fish Stick's rain, and B's pulses carry 0.8 past the ink
const TALL_FROM: f32 = 6.0;
const TAP_SHORT: f32 = 0.0;
/// How many paints after the first a swim may ask for
const REPAINTS: u32 = 2;
/// The map's word on a wall: how far short of the sweep's top still counts as all of it, how much
/// already held is worth starting further up for, and how far under that
const MAP_HOLDS_SPARE: f32 = 0.5;
const MAP_WORTH_SKIPPING: f32 = 1.5;
const MAP_HOLDS_BACK: f32 = 0.5;
/// How far short of a column's top its ink may end: what B's pulses carry past the ink, a little
/// off
pub const COLUMN_CARRIES: f32 = 0.7;
/// A tap at a column's foot, units up it
const COLUMN_TAP: f32 = 1.2;
/// Feet this far under its foot are on their way up to it
const PAINT_BELOW_FOOT: f32 = 0.2;
/// How far past its reach a walk to the paint's stand may end, for what it then slides
const PAINT_SLIDE: f32 = 0.5;
/// How far under where it stopped a stalled swim's paint starts
const REPAINT_UNDER: f32 = 1.0;
/// Frames without being acted on after which it has been left for something else
const RESUMED_AFTER: u64 = 8;
/// Frames of acting all of it may take, and of walking to where it starts
const MOST_FRAMES: u64 = 600;
const WALK_MOST: u64 = 150;
/// How far along the face from an inked lane the feet may be to go up it, and how far before the
/// face the way to it goes
const INK_LANE_WIDE: f32 = 0.7;
const INK_LANE_BEFORE: f32 = 1.2;
/// How far on, frames, the feet's speed takes them before the stick has turned it, on their way to
/// an inked lane
const INK_LANE_LEAD: f32 = 8.0;
/// And of standing at a small step's foot in the enemy's ink ([`crate::nav::JUMP_UP_ENEMY`])
const ENEMY_FOOT_MOST: u64 = 30;
/// Nearer the top than this, down on something, it is over
pub(crate) const TOP_NEAR: f32 = 0.2;
/// Past a step's face by this the feet are on its top's side, whatever their height
const PAST_FACE: f32 = 0.6;
/// What a jump's feet rise a frame at the least while it goes up: a walk up a slope rises far less
const JUMP_RISING: f32 = 0.02;
/// Within this of a place's height on a wall the feet are there
const HOLD_NEAR: f32 = 0.3;
/// Under this the surface's normal is a wall's
const WALL_NORMAL: f32 = 0.5;
/// How near the wall a squid goes on bare ground: slower there than feet
const SQUID_NEAR: f32 = 1.2;
/// How near its foot on the ground the feet are, on this wall
const ON_THIS_WALL: f32 = 2.5;
/// A climb is under way while the feet are this near its face: on its way into it, or at its
/// paint's stand, which is in reach of its top (`paint_band`)
const CLIMB_HELD_NEAR: f32 = 6.0;
/// A squid's speed on its lane to the face, for the frames a climb has left (`brain::SWIM`)
const SWIM_ON: f32 = crate::brain::SWIM;
/// How hard a swim is steered back onto its strip's line, per unit off it
const STRIP_BACK: f32 = 1.0;

/// What is asked for: a wall to go up
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Up {
    /// The last place at its foot
    pub base: [f32; 3],
    /// The first place on top
    pub top: [f32; 3],
    /// Where the wall's face is, on the ground
    pub face: [f32; 3],
    /// A height on it to stay at as a squid in our ink, for a place to be: none goes over its top
    pub hold: Option<f32>,
}

impl Up {
    /// A step of the path, from one cell to the next: its face lies between them
    pub fn step(base: [f32; 3], top: [f32; 3]) -> Self {
        Self {
            base,
            top,
            face: [(base[0] + top[0]) / 2.0, base[1], (base[2] + top[2]) / 2.0],
            hold: None,
        }
    }

    /// Whether feet at a place are on its top's side, past its face by the body's width: up on it, or gone on past it and down its far side
    pub fn passed(&self, p: [f32; 3]) -> bool {
        let inward = unit2([self.top[0] - self.base[0], self.top[2] - self.base[2]]);
        (self.face[0] - p[0]) * inward[0] + (self.face[2] - p[2]) * inward[1] < -PAST_FACE
    }

    /// Clear the face before handing the feet to the next move. On a narrow top the centre of the
    /// first cell is only 0.25 inside.
    pub(crate) fn inside_lip(&self, p: [f32; 3]) -> bool {
        let inward = toward(self.base, self.top);
        (p[0] - self.face[0]) * inward[0] + (p[2] - self.face[2]) * inward[1] > 0.05
    }

    /// The feet have support at the height of the landing. Being level with
    /// the lip in midair or clinging to its face is not a landing.
    pub(crate) fn supported_at_top(&self, w: &World) -> bool {
        w.me.under_feet != AIR
            && !on_wall(w)
            && w.pos()[1] >= self.top[1] - TOP_NEAR
            && (!self.ink_wall()
                || (w.pos()[1] <= self.top[1] + TOP_NEAR
                    && w.me.under_feet.is_multiple_of(2)
                    && self.inside_lip(w.pos())))
    }

    /// Whether this is the same wall as another
    pub fn same(&self, other: &Up, near: f32) -> bool {
        flat(self.top, other.top) <= near && (self.top[1] - other.top[1]).abs() < 1.0
    }

    /// Only a terrain step. A Fish Stick puts the face at its base and
    /// reads its own texture. A short jump or a hold has its own controls.
    pub(crate) fn ink_wall(&self) -> bool {
        self.hold.is_none() && self.face != self.base && self.top[1] - self.base[1] > JUMP_UP
    }
}

/// What is at which stage
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Over it in a jump
    Jump,
    /// One sweep from the feet up it
    Paint,
    /// ZL and the stick into it
    Swim,
}

/// What the feet and the hands do now
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    /// To where a jump or the paint starts
    Walk([f32; 2]),
    /// At it, B held
    Jump([f32; 2]),
    /// Stand and fire at this point of it
    Paint([f32; 3]),
    /// Along this, looking there
    Swim {
        /// Into the wall, on its strip's line; none while a surge charges
        dir: Option<[f32; 2]>,
        /// What keeps the camera square to it
        look: [f32; 3],
        /// ZL down: all but the feet on bare ground far from the wall
        squid: bool,
        /// B down
        b: bool,
    },
    /// Up
    Over,
    /// It does not go, and why: to be left out of the ways for a while
    Failed(&'static str),
}

/// Units a frame up a painted wall with B in pulses
pub const SWIM_UP: f32 = 0.139;
/// B's pulses on a wall: down for this many frames of each so many
const WALL_B_EVERY: u64 = 9;
const WALL_B_DOWN: u64 = 4;

/// How high a wall's strip goes the first time, for a wall from its foot's height to its top's
pub fn paint_to(foot_y: f32, top: f32) -> f32 {
    if top - foot_y >= TALL_FROM {
        top - TAP_SHORT
    } else {
        top + PAINT_OVER
    }
}

/// How far to the side of a lane its paint is shot from, right at the wall and more by so much for
/// each unit out from it, units
const PAINT_SIDE: f32 = 0.5;
const PAINT_SIDE_OUT: f32 = 0.5;

/// How near a wall and how far from it the feet can be, at a height, and fire on it up to that height: not so near
/// that the aim can't get up there, in reach of a shot. The first more than the second: from nowhere there
pub fn paint_band(to: f32, feet_y: f32) -> (f32, f32) {
    let up = to - (feet_y + gun::MUZZLE_UP);
    (
        up / STEEPEST.to_radians().tan(),
        gun::flat_reach(PAINT_REACH * gun::reach() / 11.8, up),
    )
}

/// Where a wall's chain walks to paint it up to `to` from feet at `p`, its paint stage's own rule:
/// toward its foot while out of a shot's reach of that height, away from its foot while too near
/// for the aim to get up there (the band's least, by [`STEEPEST`]), none where it paints from
pub(crate) fn paint_way(up: &Up, to: f32, p: [f32; 3]) -> Option<[f32; 2]> {
    let far = flat(p, up.face);
    let (least, most) = paint_band(to, p[1]);
    if up.ink_wall() {
        let out = toward(up.top, up.base);
        let off = (p[0] - up.face[0]) * out[0] + (p[2] - up.face[2]) * out[1];
        if off_lane(up, p).abs() > PAINT_SIDE + PAINT_SIDE_OUT * off.max(0.0) {
            let least = least.max(0.0);
            let stand = [
                up.face[0] + out[0] * least,
                p[1],
                up.face[2] + out[1] * least,
            ];
            return Some(toward(p, stand));
        }
    }
    if far > most + PAINT_SLIDE {
        Some(toward(p, up.base))
    } else if far < least {
        // At the foot itself, or between the foot cell and the face,
        // walking away from the cell would stand still or push into the wall.
        let away = toward(up.base, p);
        if up.ink_wall() {
            let out = toward(up.top, up.base);
            if away[0] * out[0] + away[1] * out[1] <= 0. {
                return Some(out);
            }
        }
        Some(away)
    } else {
        None
    }
}

/// A step of the mind's walk along [`paint_way`] to a strip's stand, units, and the most it walks
const STAND_STEP: f32 = 0.05;
const STAND_WALK_MOST: f32 = 12.0;
/// How far into its band the mind's stand for a strip's paint is taken, units: a walk to it stops within its own reach of it
pub(crate) const STAND_IN: f32 = 0.1;

/// How far to the side of an inked lane a place is, along the face
fn off_lane(up: &Up, p: [f32; 3]) -> f32 {
    let inward = toward(up.base, up.top);
    (p[2] - up.face[2]) * inward[0] - (p[0] - up.face[0]) * inward[1]
}

/// Beside an inked lane by more than a squid's width: no jump up it from there
pub(crate) fn beside_lane(up: &Up, p: [f32; 3]) -> bool {
    off_lane(up, p).abs() > INK_LANE_WIDE
}

/// The stick's way to an inked lane's foot for feet at a speed, the one code of it for the hands
/// and the mind's run. Beside the lane they go to before it first, and by where their speed takes
/// them: of 117 climbs 36 did not get up, the swim along the face carried past the lane by a unit
/// and more
pub(crate) fn to_lane(up: &Up, p: [f32; 3], v: [f32; 2]) -> [f32; 2] {
    let inward = toward(up.base, up.top);
    let side = [-inward[1], inward[0]];
    // Not into the wall by it: only what of the speed runs along the face
    let along = (v[0] * side[0] + v[1] * side[1]) * INK_LANE_LEAD;
    let ahead = [p[0] + side[0] * along, p[1], p[2] + side[1] * along];
    if !beside_lane(up, ahead) {
        return toward(ahead, up.face);
    }
    let before = [
        up.face[0] - inward[0] * INK_LANE_BEFORE,
        p[1],
        up.face[2] - inward[1] * INK_LANE_BEFORE,
    ];
    toward(ahead, before)
}

/// Where a wall's strip is painted from, by its chain, for feet at `from`: the chain's walk
/// ([`paint_way`]) followed to where it paints from, and [`STAND_IN`] on, its height the feet's
pub(crate) fn paint_stand(up: &Up, from: [f32; 3]) -> [f32; 3] {
    let to = paint_to(up.base[1], up.top[1]);
    let out = toward(up.top, up.base);
    let mut p = from;
    let mut walked = 0.0;
    let mut last: Option<[f32; 2]> = None;
    while walked < STAND_WALK_MOST {
        let way = match paint_way(up, to, p) {
            Some(d) if d != [0.0, 0.0] => d,
            Some(_) => out,
            None => break,
        };
        p[0] += way[0] * STAND_STEP;
        p[2] += way[1] * STAND_STEP;
        walked += STAND_STEP;
        last = Some(way);
    }
    if let Some(way) = last {
        p[0] += way[0] * STAND_IN;
        p[2] += way[1] * STAND_IN;
    }
    p
}

/// During an ordinary climb, spend the sweep on the wall except for an
/// imminent bite. Both the planner and the hands use the strip's gun rule.
pub(crate) fn sweep_priority(up: &Up) -> bool {
    up.hold.is_none() && up.top[1] - up.base[1] > JUMP_UP
}

/// About the frames of a sweep over so much ground and so much wall, for a plan: with the aim's way there
pub fn paint_frames_about(height: f32) -> f32 {
    PAINT_AIM + (height + PAINT_OVER) * PAINT_WALL + PAINT_REST
}

/// The frames a jump up a small step takes from the face that stops the feet to its top, measured
pub const STEP_RISE: f32 = 16.0;

/// Whether the feet are on a wall: its normal says so, whatever the height
pub fn on_wall(w: &World) -> bool {
    w.me.normal[1].abs() < WALL_NORMAL && w.me.under_feet != AIR
}

/// The way out from the wall a squid swims up, flat, as the chasers' point has it: by its up
/// vector
pub(crate) fn swims_up(w: &World) -> Option<[f32; 2]> {
    const STEEP: f32 = 0.641_449_7;
    let up = w.me.normal;
    (w.squid()
        && up[1] < STEEP
        && (w.me.under_feet & 1 == 0 || w.me.velocity[1] > 0.0)
        && (up[0] != 0.0 || up[2] != 0.0))
        .then(|| crate::geom::unit2([up[0], up[2]]))
}

/// The aim at rest moves less than this a row, degrees of elevation, and for so many rows in a row;
/// the error it rests at is taken in where it is within this many degrees, at this share, and the
/// bias goes no further than this, radians of the aim's angle
const SETTLE_REST: f32 = 0.2;
const SETTLE_REST_ROWS: u32 = 4;
const SETTLE_NEAR: f32 = 12.0;
const SETTLE_GAIN: f32 = 0.6;
const SETTLE_MOST: f32 = 0.15;
/// The share of that bias a ramp keeps as it sets off: the law's own follower has learnt some of
/// the same error by then, and all of it put the shots high
const SETTLE_KEPT: f32 = 0.5;

/// Decision frames from the trigger going down to the row whose aim a strip's first shot leaves
/// with
pub const STRIP_FIRST: u64 = 3;

/// Where the foot's shot's strip ends over the foot: its one height asked is [`STRIP_ASK_FROM`]
pub(crate) fn foot_to() -> f32 {
    STRIP_ASK_FROM + STRIP_HEARD_ASK_TO
}

/// The frames a dropping strip's foot shot adds from the landing to the swim: the aim's way down
/// from the ramp's top to the foot, its rest there ([`STRIP_SETTLED`]), the ramp's lead to the shot
/// ([`STRIP_LEAD`]) and the step into the swim, as the hands take them on the camera's plant with
/// the law that hears every line
pub(crate) const FOOT_FRAMES: f32 = 40.0;

/// Whether a Fish Stick's side is climbed by its strip's shots with the gun held
pub(crate) fn strip_climb() -> bool {
    gun::weapon().fire == gun::Fire::Hold && gun::shot_frames() == STRIP_EVERY as f32
}

/// What one of our shots paints of a Fish Stick's side, units under and over the height it meets it
/// at: the least seen
pub const STRIP_UNDER: f32 = 1.08;
pub const STRIP_OVER: f32 = 0.78;
/// The strip a squid goes up by, heights over the column's foot: ours from the foot to 9.0
pub const STRIP_FROM: f32 = 0.0;
pub const STRIP_TO: f32 = 9.0;
pub const STRIP_EVERY: u64 = 6;
/// Frames each shot's pitch is asked for before its launch: the camera law's lag behind a ramp, its lines answered from 5 frames on and
/// spread over the 10 after ([`crate::control`])
pub const STRIP_LEAD: u64 = 12;
/// The heights asked of the aim ([`strip_heights`]): the first this far over where the strip's ours
/// is to start, the last this far under where it is to end, and at most this far apart
pub const STRIP_ASK_FROM: f32 = 0.6;
/// The last height asked, under the strip's top, and the most apart two are: 6 shots asked from 0.6
/// to 9.0
const STRIP_HEARD_ASK_TO: f32 = 0.0;
const STRIP_HEARD_ASK_STEP: f32 = 1.7;
/// The most shots past those planned that a strip's trigger is held for while its ours ends short
/// of the top and its last shot joined: no new settle
pub const STRIP_TOP_UP: u64 = 2;
/// The aim on the first shot within this, degrees of the shot's elevation, before the trigger goes down, and its turn within this
const STRIP_ON: f32 = 1.5;
const STRIP_BEARING: f32 = 6.0;
/// A shot's paint that begins this far over where the strip's ours ends still joins it: the reader's own gap, `ink_map`'s two texels
const STRIP_JOINS: f32 = 0.25;
/// The most shots a strip plans
const STRIP_MOST: usize = 8;
/// What a strip's tank must hold: its 5 shots' and a second strip's, about
pub const STRIP_INK: f32 = 0.15;
/// A shot's radius against the stage
const SHOT_SPHERE: f32 = 0.2;
/// The swim up a side: B as the feet come onto it, for so many frames, and the frames that takes in
/// the mind
const STRIP_B_FIRST: u64 = 3;
pub const STRIP_WALL_RAMP: f32 = 3.0;

/// How far a dropping Fish Stick's foot is over where it lands on each of its last frames
const DROP_SPEED: f32 = 0.106;
const DROP_LAST: [f32; 9] = [0.0, 0.077, 0.161, 0.248, 0.338, 0.429, 0.522, 0.615, 0.721];
/// Where a Fish Stick comes down, over the place its aim names
pub const POST_OVER_AIM: f32 = 0.085;
/// A Fish Stick's behaviour state as it drops
pub const POST_DROPPING: u8 = 7;
/// The post over the actor's place as it drops
const POST_BOB: f32 = 0.25;
/// Frames from a shot's launch to its contact with a side from a stand, about (2.27 a frame over 3
/// to 6)
const SHOT_FLIGHT: u64 = 2;
/// Frames the aim is given to settle on a dropping Fish Stick's first shot once its planned start
/// went by with the aim not on it
const STRIP_SETTLE: u64 = 12;
/// Frames the aim stays on a strip's first shot, within [`STRIP_ON`] and [`STRIP_BEARING`], before
/// its ramp sets off: the camera at rest there, not swinging through it
const STRIP_SETTLED: u64 = 3;

/// A dropping Fish Stick's foot over where it lands, so many frames before it is down
pub fn drop_over(frames: f32) -> f32 {
    let k = frames.max(0.0);
    let last = (DROP_LAST.len() - 1) as f32;
    if k >= last {
        return DROP_LAST[DROP_LAST.len() - 1] + (k - last) * DROP_SPEED;
    }
    let i = k as usize;
    DROP_LAST[i] + (DROP_LAST[i + 1] - DROP_LAST[i]) * (k - i as f32)
}

/// Frames before a Fish Stick is down that a whole side's strip sets off at the earliest, its last
/// shot as it lands
pub fn strip_early_frames() -> f32 {
    let n = strip_heights(STRIP_FROM, STRIP_TO).len() as u64;
    (STRIP_LEAD + STRIP_EVERY * n.saturating_sub(1)) as f32
}

/// How far over where it lands a Fish Stick's post is as a whole side's first shot meets it: as it
/// drops, the strip set off at [`strip_early_frames`]
pub fn strip_first_over() -> f32 {
    let first = strip_early_frames() - (STRIP_LEAD + SHOT_FLIGHT) as f32;
    drop_over(first) + POST_BOB
}

/// The frames before a dropping Fish Stick is down, from its foot's height over where it lands ([`drop_over`] turned round)
pub fn drop_frames(over: f32) -> f32 {
    let top = DROP_LAST[DROP_LAST.len() - 1];
    if over >= top {
        return (DROP_LAST.len() - 1) as f32 + (over - top) / DROP_SPEED;
    }
    let i = DROP_LAST
        .iter()
        .rposition(|h| *h <= over.max(0.0))
        .unwrap_or(0);
    i as f32 + (over.max(0.0) - DROP_LAST[i]) / (DROP_LAST[i + 1] - DROP_LAST[i])
}

/// Half a Fish Stick post's width at a height over its foot
pub fn post_half(height: f32) -> f32 {
    let t = (height / POST_TALL).clamp(0.0, 1.0);
    POST_FOOT + (POST_TOP - POST_FOOT) * t
}

/// How far a place is off a Fish Stick's post, out positive, and its height over the post's foot: the post's foot on its axis and its forward
pub fn off_post(q: [f32; 3], axis: [f32; 3], forward: [f32; 2]) -> (f32, f32) {
    let f = unit2(forward);
    let d = [q[0] - axis[0], q[1] - axis[1], q[2] - axis[2]];
    let across = d[0] * f[1] - d[2] * f[0];
    let along = d[0] * f[0] + d[2] * f[1];
    (across.abs().max(along.abs()) - post_half(d[1]), d[1])
}

/// The height over a Fish Stick's foot one of our shots meets its post at, from feet standing at a place with the aim's way on the ground and
/// its pitch: the game's shot ([`crate::shot`]: its muzzle, pitch curve and flight from a standing launch), met where its sphere touches the
/// post; none if it does not within its first 30 updates or goes over its top
pub fn side_hit(
    feet: [f32; 3],
    aim: [f32; 2],
    pitch: f32,
    axis: [f32; 3],
    forward: [f32; 2],
) -> Option<f32> {
    let a = [aim[0], 0.0, aim[1]];
    let d = crate::shot::nominal(a, pitch);
    let (dir, base) = crate::shot::launch(d, [0.0; 3], d, 0);
    let mut flight = crate::shot::Flight::new(crate::shot::muzzle(feet, a, pitch), dir, base, 0.0);
    let mut before = (off_post(flight.at, axis, forward).0, flight.at);
    for _ in 0..30 {
        flight.step();
        let (off, _) = off_post(flight.at, axis, forward);
        if before.0 > SHOT_SPHERE && off <= SHOT_SPHERE {
            let t = (before.0 - SHOT_SPHERE) / (before.0 - off);
            let h = before.1[1] + (flight.at[1] - before.1[1]) * t - axis[1];
            return (h <= POST_TALL).then_some(h);
        }
        before = (off, flight.at);
    }
    None
}

/// The aim pitch whose shot meets a Fish Stick's post at a height over its foot, from feet standing at a place with the aim's way on the
/// ground: [`side_hit`] turned round, by halves over the pitches the law asks for (`control::PITCH_END`); none out of their reach
pub fn side_pitch(
    feet: [f32; 3],
    aim: [f32; 2],
    height: f32,
    axis: [f32; 3],
    forward: [f32; 2],
) -> Option<f32> {
    // A shot that never meets it goes under it aimed low and over its top aimed high
    let at = |p: f32| {
        side_hit(feet, aim, p, axis, forward).unwrap_or(if p < 0.0 {
            f32::NEG_INFINITY
        } else {
            f32::INFINITY
        })
    };
    let (mut low, mut high) = (-crate::control::PITCH_END, crate::control::PITCH_END);
    if at(low) > height || at(high) < height {
        return None;
    }
    for _ in 0..20 {
        let mid = (low + high) / 2.0;
        if at(mid) < height {
            low = mid;
        } else {
            high = mid;
        }
    }
    Some((low + high) / 2.0)
}

/// The heights over a Fish Stick's foot a strip asks of the aim for its shots, to have ours from
/// `from` to `to` over it
pub fn strip_heights(from: f32, to: f32) -> Vec<f32> {
    if to <= from {
        return Vec::new();
    }
    let (ask_to, step) = (STRIP_HEARD_ASK_TO, STRIP_HEARD_ASK_STEP);
    let (first, last) = (from + STRIP_ASK_FROM, to - ask_to);
    if last <= first {
        return alloc::vec![(first + last) / 2.0];
    }
    let n = (((last - first) / step).ceil() as usize + 1).min(STRIP_MOST);
    (0..n)
        .map(|k| first + (last - first) * k as f32 / (n - 1) as f32)
        .collect()
}

/// The decision frames of a strip of so many shots from the aim on its first: the ramp's lead to the first launch, then the gun's cadence
/// to the last
pub fn strip_frames(shots: usize) -> f32 {
    if shots == 0 {
        0.0
    } else {
        (STRIP_LEAD + STRIP_EVERY * (shots as u64 - 1) + 1) as f32
    }
}

/// The frames of a Fish Stick side's paint from its stand as its strip's shots paint it from `from` to `to` over its foot: the aim's way to
/// the first ([`PAINT_AIM`]) and the trigger's hold ([`strip_frames`])
pub fn strip_paint_frames(from: f32, to: f32) -> f32 {
    match strip_heights(from, to).len() {
        0 => 0.0,
        n => PAINT_AIM + strip_frames(n),
    }
}

/// Frames from a strip's first ask of the aim to the start of its ramp, and what the ramp takes past [`strip_frames`]
pub const STRIP_SETTLE_LIVE: f32 = 25.0;
pub const STRIP_RAMP_LIVE_MORE: f32 = 12.0;

/// A strip's paint from its stand in the mind's climb (`sequences::column_climb`, a climb under
/// way's left, the look's)
pub fn strip_paint_mind(from: f32, to: f32) -> f32 {
    match strip_heights(from, to).len() {
        0 => 0.0,
        n => STRIP_SETTLE_LIVE + strip_frames(n) + STRIP_RAMP_LIVE_MORE,
    }
}

/// Where a Fish Stick's side is painted from at the highest, for a stand: its strip's last shot under [`strip_climb`], else the sweep's top
/// ([`paint_to`]); the post's foot on its axis at `axis_y`, the ground at its side at `foot_y`
pub fn column_paint_to(foot_y: f32, axis_y: f32, top: f32) -> f32 {
    if strip_climb() {
        axis_y + STRIP_TO - STRIP_OVER
    } else {
        paint_to(foot_y, top)
    }
}

/// A Fish Stick's side painted by its strip's shots ([`strip_climb`]): what its ours holds so far and the trigger's hold
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    /// The post: its foot on its axis and its forward
    axis: [f32; 3],
    forward: [f32; 2],
    /// Ours from the foot up to here, over the foot: what the texture said, then what each shot paints onto it
    lane: f32,
    /// What it is to reach, over the foot
    to: f32,
    /// The frame the aim set off along its shots' ramp from the first, the trigger going down [`STRIP_LEAD`] less [`STRIP_FIRST`] frames
    /// on and held, and its shots on that ramp
    ramp_f: Option<u64>,
    launches: u64,
    /// Where its ours ended as the ramp set off: the ramp's heights are planned from there ([`strip_heights`])
    ramp_from: f32,
    /// The frame a dropping Fish Stick will be down at, its foot over `axis` till then; none
    /// standing
    land_f: Option<u64>,
    /// The frame its ramp is to set off at, while its post drops: the aim waits on that ramp's first shot, which stays put
    start_f: Option<u64>,
    /// The frame from which the aim has been on its ramp's first shot without a break, its ramp not set off ([`STRIP_SETTLED`])
    on_since: Option<u64>,
    /// Its shots in all
    shots: u32,
    /// The frame the feet came onto the side in the swim
    on_side_f: Option<u64>,
    /// The row before's frame, aim pitch and aim's way
    last_aim: Option<(u64, f32, [f32; 2])>,
    /// Radians added to the aim's angle the strip asks of the law: the error the aim rested at off
    /// its first shot, taken in a share at a time; and the rows the aim has rested so far
    bias: f32,
    rested: u32,
    /// Its ramp set off while its post dropped; and, the foot's shot asked of it once the post
    /// stands
    dropped: bool,
    foot: bool,
}

/// Letting go of ZL for a wall's top: frames from the line to its effect, what the feet lose of
/// their speed up a frame out of a squid, how far past the top the speed is to carry them, for a
/// margin against falling short, and how long it is let go before ZL may take them back to the wall
const LET_GO_LAG: f32 = 3.0;
const KID_FALLS: f32 = 0.012;
const LET_GO_SPARE: f32 = 0.45;
const LET_GO_FOR: u64 = 24;
/// A wall being gone up
#[derive(Clone, Copy, Debug)]
pub struct WallMove {
    /// Which
    pub up: Up,
    /// Toward the wall, on the ground
    inward: [f32; 2],
    /// What it is doing
    pub stage: Stage,
    /// Frames of acting on it
    spent: u64,
    /// The frame the jump went, if it has
    jumped_f: Option<u64>,
    /// Frames of fire at it
    painted: f32,
    /// The aim got to the top, or was waited for long enough
    at_top: bool,
    /// Frames of fire waiting for that
    top_waited: f32,
    /// Frames of acting on the paint
    paint_spent: u64,
    /// The height the wall's paint starts from: its foot, or under where a swim stopped
    paint_from: f32,
    /// Where the sweep ends short of the top, its ink going on from there
    paint_until: Option<f32>,
    /// The frame the paint was finished
    pub painted_f: Option<u64>,
    /// A stage wall with a continuous strip of our ink from its foot. One
    /// press per approach, even if the horizon replaces the plan mid-jump.
    ink_lane: bool,
    /// Frame of reaching the foot and whether a jump helped then. The
    /// controller may pick the wall up again partway through its climb.
    ink_foot: Option<(u64, bool)>,
    /// The highest the feet have been in the swim, the nearest to the foot, and when either last moved
    best_y: f32,
    best_d: f32,
    moved_f: u64,
    /// Paints a swim has asked for
    repaints: u32,
    /// The feet were on the wall a frame ago
    was_wall: bool,
    /// The highest the feet have been since the paint, and whether they have gone off the wall's ink upward
    peak_y: f32,
    popped: bool,
    /// The frame a surge's charge started and when it was let go
    charged_f: Option<u64>,
    surged_f: Option<u64>,
    /// The frame ZL was let go for the top
    let_go_f: Option<u64>,
    /// The last frame it was acted on
    acted_f: u64,
    /// Frames of walking to where it starts
    walked: u64,
    /// A small step's jumps so far, and whether the one under way went as a squid
    tries: u32,
    squid_jump: bool,
    /// The feet's height at the row before, for whether a jump's feet are still rising
    last_y: f32,
    /// A Fish Stick's side painted by its strip's shots ([`strip_climb`]), once [`WallMove::strip_on`] says so
    strip: Option<Strip>,
}

impl WallMove {
    /// A wall from its foot to its top, a jump first where one gets there
    pub fn new(up: Up, f: u64) -> Self {
        Self {
            up,
            inward: unit2([up.top[0] - up.base[0], up.top[2] - up.base[2]]),
            // A place on it is only where our ink holds already
            stage: if up.hold.is_some() {
                Stage::Swim
            } else if up.top[1] - up.base[1] <= JUMP_UP {
                Stage::Jump
            } else {
                Stage::Paint
            },
            spent: 0,
            jumped_f: None,
            painted: 0.0,
            at_top: false,
            top_waited: 0.0,
            paint_spent: 0,
            paint_from: up.base[1] + PAINT_START,
            paint_until: None,
            painted_f: None,
            ink_lane: false,
            ink_foot: None,
            best_y: up.base[1],
            best_d: f32::MAX,
            moved_f: f,
            repaints: 0,
            was_wall: false,
            peak_y: up.base[1],
            popped: false,
            charged_f: None,
            surged_f: None,
            let_go_f: None,
            acted_f: f,
            walked: 0,
            tries: 0,
            squid_jump: false,
            last_y: f32::NAN,
            strip: None,
        }
    }

    /// To stay at a height on it instead of going over its top: a place on it, in the ink there is
    pub fn hold_at(&mut self, height: f32) {
        self.up.hold = Some(height);
        self.stage = Stage::Swim;
    }

    /// The same wall, its ink still on it: straight to the swim, but for a step a jump gets over,
    /// which is jumped whatever is on its face
    pub fn painted_again(&self, f: u64) -> Self {
        let jumped = self.up.hold.is_none() && self.up.top[1] - self.up.base[1] <= JUMP_UP;
        Self {
            stage: if jumped { Stage::Jump } else { Stage::Swim },
            jumped_f: None,
            ink_foot: None,
            tries: 0,
            walked: 0,
            spent: 0,
            best_y: self.up.base[1],
            best_d: f32::MAX,
            moved_f: f,
            repaints: 0,
            was_wall: false,
            peak_y: self.up.base[1],
            popped: false,
            charged_f: None,
            surged_f: None,
            let_go_f: None,
            acted_f: f,
            ..*self
        }
    }

    /// The feet are on this wall going up, or in the air from a jump at it: this is finished
    /// whatever else comes up, and the stick stays into the wall until they are down. On some other
    /// wall they are not
    pub fn committed(&self, w: &World) -> bool {
        match self.stage {
            // Held at a place on it, whatever else is wished takes the feet from there
            Stage::Swim => {
                on_wall(w)
                    && flat(w.pos(), self.up.face) < ON_THIS_WALL
                    && !self.up.hold.is_some_and(|h| w.pos()[1] >= h - HOLD_NEAR)
            }
            Stage::Jump => self.jumped_f.is_some(),
            Stage::Paint => false,
        }
    }

    /// How far off the face the feet are, along the way into it
    fn face_off(&self, p: [f32; 3]) -> f32 {
        (self.up.face[0] - p[0]) * self.inward[0] + (self.up.face[2] - p[2]) * self.inward[1]
    }

    /// A small step's jump within a squid's takeoff of its face ([`STEP_SQUID_TO`]) or under way,
    /// and the feet not past its top
    pub fn step_near(&self, w: &World) -> bool {
        let p = w.pos();
        self.stage == Stage::Jump
            && !self.up.passed(p)
            && (self.jumping(w) || self.face_off(p) <= STEP_SQUID_TO)
    }

    /// While a small step's jump is to go or under way, whether as a squid: ZL down through it, or let go for a kid's
    pub fn jump_squid(&self, w: &World) -> Option<bool> {
        if self.stage != Stage::Jump {
            return None;
        }
        if self.jumped_f.is_some() {
            return Some(self.squid_jump);
        }
        Some(self.squid_now(w))
    }

    /// Whether the feet go at the step as a squid that jumps as one: on our ink, at speed toward it
    fn squid_now(&self, w: &World) -> bool {
        let v = w.me.velocity;
        w.squid()
            && w.me.under_feet == 0
            && v[0] * self.inward[0] + v[2] * self.inward[1] >= STEP_SQUID_SPEED
    }

    /// Whether the feet are in the air on their way up it: its jump under way, or off its face from
    /// the swim, near it, the move acted on within the last few frames. One left behind, which
    /// nothing asked for since, is none: the feet in the air from a jump or a fall of something
    /// else are that move's
    pub fn in_the_air_up(&self, w: &World) -> bool {
        w.me.under_feet == AIR
            && w.f <= self.acted_f + RESUMED_AFTER
            && match self.stage {
                Stage::Jump => self.jumped_f.is_some(),
                Stage::Swim => flat(w.pos(), self.up.face) < ON_THIS_WALL,
                Stage::Paint => false,
            }
    }

    /// Whether its jump is under way: B gone and the feet not down again. Nothing takes them from
    /// it, whatever comes: in the air the stick steers little, and turned away it takes them back
    /// down the step
    pub fn jumping(&self, w: &World) -> bool {
        self.stage == Stage::Jump && self.jumped_f.is_some_and(|at| !self.jump_down(w, at))
    }

    /// What the feet did since the frame before, whatever the move is acted on or not: a jump of it
    /// that has come down is over, so that what asks for the wall next starts from there. A landing
    /// is no jump under way, and a hop off its top a while later no jump again
    pub fn see(&mut self, w: &World) {
        if let Some(at) = self.jumped_f
            && self.jump_down(w, at)
        {
            self.jumped_f = None;
        }
    }

    /// Whether the jump begun at a frame has the feet down again: on its top, below it, or on the
    /// ground past its face, gone on over it and down its far side
    fn jump_down(&self, w: &World, at: u64) -> bool {
        let p = w.pos();
        let y = p[1];
        (w.f > at + JUMP_LEAVES
            && w.me.under_feet != AIR
            && (y <= self.up.base[1] + JUMP_DOWN
                || y >= self.up.top[1] - TOP_NEAR
                || self.up.passed(p)))
            || w.f > at + JUMP_MOST
    }

    /// Some frames of fire went at it, the aim this many degrees of elevation off what was asked
    pub fn fired(&mut self, frames: u64, off: f32) {
        let frames = frames as f32;
        if self.at_top {
            self.painted += frames;
            return;
        }
        let up = self.wall_frames();
        self.painted = (self.painted + frames).min(up);
        if self.painted >= up {
            self.top_waited += frames;
            self.at_top = off.abs() <= PAINT_AT_TOP || self.top_waited >= PAINT_TOP_WAIT;
        }
    }

    /// Its ink is on it: for a test, the sweep done
    #[cfg(test)]
    pub fn paint_done(&mut self) {
        self.at_top = true;
        self.painted = 10_000.0;
    }

    /// In a few words, for the log
    pub fn say(&self, w: &World) -> String {
        match self.stage {
            Stage::Jump => format!("jump, top {:.1}", self.up.top[1]),
            Stage::Paint if let Some(s) = self.strip => format!(
                "strip {} shots, ours to {:.1} of {:.1}{} in {}",
                s.shots,
                s.lane,
                s.to,
                if s.ramp_f.is_some() {
                    ", on its ramp"
                } else {
                    ""
                },
                self.paint_spent
            ),
            Stage::Paint => format!(
                "paint {:.0} of {:.0} in {}",
                self.painted,
                self.paint_frames(),
                self.paint_spent
            ),
            Stage::Swim => format!(
                "swim, y {:.1} of {:.1}{}",
                w.pos()[1],
                self.up.top[1],
                if on_wall(w) { " on the wall" } else { "" }
            ),
        }
    }

    /// How high the sweep goes: over the top, or within a tap of it the first time on a tall wall; on a side of a Fish Stick as far as its ink is missing
    fn paint_top(&self) -> f32 {
        if let Some(s) = self.strip {
            s.axis[1] + strip_heights(s.lane, s.to).last().copied().unwrap_or(s.to)
        } else if let Some(until) = self.paint_until {
            until
        } else if self.repaints == 0 {
            paint_to(self.up.base[1], self.up.top[1])
        } else {
            self.up.top[1] + PAINT_OVER
        }
    }

    /// The wall's height the sweep goes over
    fn wall_height(&self) -> f32 {
        (self.paint_top() - self.paint_from).max(0.0)
    }

    /// About the frames until the feet are on the wall, from where they are
    pub fn frames_to_wall(&self, w: &World) -> f32 {
        let lane = flat(w.pos(), self.up.base) / crate::brain::SWIM;
        match self.stage {
            Stage::Paint => self.paint_left() + lane,
            Stage::Swim if on_wall(w) => 0.0,
            _ => lane,
        }
    }

    /// Frames of the sweep up the wall
    fn wall_frames(&self) -> f32 {
        (self.wall_height() * PAINT_WALL).max(1.0)
    }

    /// Frames of the sweep, its rest at the top with them
    fn paint_frames(&self) -> f32 {
        self.wall_frames() + PAINT_REST
    }

    /// The frames of the paint still to come: a strip's by its shots left, from its next ([`strip_frames`], the aim's way to the first with
    /// them while the trigger is not down), else the sweep's left
    fn paint_left(&self) -> f32 {
        match self.strip {
            Some(s) if s.ramp_f.is_some() => {
                let n = strip_heights(s.ramp_from, s.to).len();
                let left = n.saturating_sub(s.launches as usize).max(1);
                // A ramp on the dropping post has its foot's shot still to come
                let foot = if s.dropped && !s.foot {
                    FOOT_FRAMES
                } else {
                    0.0
                };
                (STRIP_EVERY * (left as u64 - 1) + 1) as f32 + foot
            }
            // One still to set off on a post that drops ramps on it
            Some(s) if (s.dropped || s.land_f.is_some()) && !s.foot => {
                strip_paint_mind(s.lane, s.to) + FOOT_FRAMES
            }
            Some(s) => strip_paint_mind(s.lane, s.to),
            None => (self.paint_frames() - self.painted).max(0.0),
        }
    }

    /// The frames of the swim up from `under` its top
    fn swim_up_frames(&self, under: f32) -> f32 {
        under / SWIM_UP
    }

    /// A climb under way up a wall too high for a jump, from feet at a place: its paint begun or
    /// done and the feet still at it, and the frames left to its top, what is left of the paint and
    /// the swim from where they are (`nav::up_cost`'s parts)
    pub fn climb_left(&self, p: [f32; 3]) -> Option<f32> {
        let height = self.up.top[1] - self.up.base[1];
        if height <= JUMP_UP || self.up.hold.is_some() || flat(p, self.up.face) > CLIMB_HELD_NEAR {
            return None;
        }
        let swim =
            self.swim_up_frames((self.up.top[1] - p[1]).max(0.0)) + flat(p, self.up.face) / SWIM_ON;
        match self.stage {
            Stage::Paint if self.is_painting() => Some(self.paint_left() + swim),
            Stage::Swim => Some(swim),
            _ => None,
        }
    }

    /// A Fish Stick's climb under way from feet at a place, as the mind's column parts take it: the
    /// frames of its strip's paint left, the aim's wait at the top still to come among them
    /// ([`crate::sequences::COLUMN_TOP_WAIT`], as the mind's paint of a whole side has it), and of
    /// the swim up its side from their height (the way from the stand to the side is the mind's own
    /// phase, `judge`'s); none where [`WallMove::climb_left`] has none
    pub fn column_left(&self, p: [f32; 3]) -> Option<(f32, f32)> {
        self.climb_left(p)?;
        let swim = self.swim_up_frames((self.up.top[1] - p[1].max(self.up.base[1])).max(0.0));
        let paint = match self.stage {
            // A strip has no wait at the top: its last shot is its end
            Stage::Paint if self.strip.is_some() => self.paint_left(),
            Stage::Paint => {
                let wait = if self.at_top {
                    0.0
                } else {
                    (crate::sequences::COLUMN_TOP_WAIT - self.top_waited).max(0.0)
                };
                (self.paint_frames() - self.painted).max(0.0) + wait
            }
            _ => 0.0,
        };
        Some((paint, swim))
    }

    /// Whether its strip is being painted at a present: its paint stage, acted on within the last few frames (one left for something else
    /// is not)
    pub fn painting(&self, f: u64) -> bool {
        self.stage == Stage::Paint && f <= self.acted_f + RESUMED_AFTER
    }

    /// A paint request has actually reached the drive. The approach may still
    /// be the current part when the wall move starts taking the trigger.
    pub(crate) fn sweeping(&self, f: u64) -> bool {
        self.painting(f) && self.paint_spent > 0 && !self.is_strip() && sweep_priority(&self.up)
    }

    /// Where the sweep has got to, up the wall from its foot
    fn paint_point(&self) -> [f32; 3] {
        let t = (self.painted / self.wall_frames()).min(1.0);
        [
            self.up.face[0],
            self.paint_from + t * self.wall_height(),
            self.up.face[2],
        ]
    }

    /// The strip is on the wall: on to the swim
    fn painted_up(&mut self, w: &World) {
        let p = w.pos();
        self.stage = Stage::Swim;
        self.painted_f = Some(w.f);
        self.best_y = p[1];
        self.best_d = f32::MAX;
        self.moved_f = w.f;
        self.was_wall = false;
        self.peak_y = p[1];
        self.popped = false;
        self.charged_f = None;
        self.surged_f = None;
        if let Some(s) = self.strip.as_mut() {
            s.ramp_f = None;
            s.launches = 0;
            s.on_side_f = None;
        }
    }

    /// Where a sweep is about to start, or under way: what the game's own map says of the wall, how high it holds our ink from its foot. All of it: no sweep at all. Some of it, with
    /// the sweep not begun: from where it ends, for what is painted is not painted again. What it says is a second or two old and has our latest shots in it or
    /// not, so it only ever takes paint away, and a swim that stops below where the map said asks for no such word again
    pub fn map_says(&mut self, held_to: f32, w: &World) {
        if self.stage != Stage::Paint || self.repaints > 0 {
            return;
        }
        if held_to >= self.paint_top() - PAINT_OVER - MAP_HOLDS_SPARE {
            self.painted_up(w);
        } else if self.painted <= 0.0 && held_to > self.paint_from + MAP_WORTH_SKIPPING {
            self.paint_from = held_to - MAP_HOLDS_BACK;
        }
    }

    /// Apply the same continuous height as the look. For a partial lane
    /// the sweep starts at the seam. A reading mid-sweep can finish it.
    pub fn ink_says(&mut self, held_to: f32, w: &World) {
        if !self.wants_the_map() || self.is_strip() || held_to <= self.up.base[1] {
            return;
        }
        self.ink_lane = true;
        if held_to >= self.up.top[1] {
            self.painted_up(w);
        } else if !self.is_painting() {
            self.paint_from = self.paint_from.max(held_to);
        }
    }

    pub(crate) fn ink_swim(&self) -> bool {
        self.ink_lane && self.stage == Stage::Swim && self.up.hold.is_none()
    }

    /// A map reading is not a shot of ours to remember after the map changes.
    pub(crate) fn ink_from_map_only(&self) -> bool {
        self.ink_lane && self.painted == 0.0
    }

    pub(crate) fn finishing_ink_swim(&self, w: &World) -> bool {
        self.ink_swim() && self.ink_foot.is_some() && !self.up.supported_at_top(w)
    }

    /// What the game's map says of a side of a Fish Stick, which it reads as it is, every texel of it: where its ink stops, going up, and goes on. All of it, near enough to its
    /// top for B's pulses: no sweep, or, a swim having stopped at its foot on it all the same, a tap there (the enemy's over the map's word, from what fell since). A part of it:
    /// the sweep goes over what is missing and no more
    pub fn column_says(&mut self, from: f32, to: f32, w: &World) {
        if self.stage != Stage::Paint || self.is_painting() {
            return;
        }
        // A strip's ours from the foot as far as its texture holds it, and as far as it is to go, under where its ours goes on to the top
        if let Some(mut s) = self.strip {
            let (held, above) = (from - s.axis[1], to - s.axis[1]);
            if held > STRIP_FROM + STRIP_JOINS {
                s.lane = s.lane.max(held);
            }
            s.to = STRIP_TO.min(above);
            // All of it held, a swim having stopped at its foot all the same: a shot there (the enemy's over the map's word)
            if s.lane >= s.to && self.repaints > 0 {
                s.lane = STRIP_FROM;
                s.to = COLUMN_TAP;
            }
            self.strip = Some(s);
            if s.lane >= s.to {
                self.painted_up(w);
            }
            return;
        }
        let top = self.up.top[1];
        let foot = self.up.base[1] + PAINT_START;
        if from >= top - COLUMN_CARRIES {
            if self.repaints == 0 {
                self.painted_up(w);
            } else {
                self.paint_from = foot;
                self.paint_until = Some(foot + COLUMN_TAP);
            }
        } else {
            self.paint_from = (from - MAP_HOLDS_BACK).max(foot);
            self.paint_until = (to < top - COLUMN_CARRIES).then_some(to + MAP_HOLDS_BACK);
        }
    }

    /// The face of the wall and the way out of it, for reading the map
    pub fn face_out(&self) -> ([f32; 3], [f32; 2]) {
        (self.up.face, [-self.inward[0], -self.inward[1]])
    }

    /// Whether its sweep has begun
    pub fn is_painting(&self) -> bool {
        self.stage == Stage::Paint
            && match self.strip {
                Some(s) => s.ramp_f.is_some() || s.shots > 0,
                None => self.painted > 0.0,
            }
    }

    /// Whether a Fish Stick's texture could be of use: a sweep to come
    pub fn wants_the_column(&self) -> bool {
        self.stage == Stage::Paint && !self.is_painting()
    }

    /// Whether the map's word could be of use: a sweep to come or going on, the first
    pub fn wants_the_map(&self) -> bool {
        self.stage == Stage::Paint && self.repaints == 0
    }

    /// A Fish Stick's side, the post's foot on its axis and its forward: painted by its strip's shots ([`strip_climb`]), from its paint's
    /// start
    pub fn strip_on(&mut self, axis: [f32; 3], forward: [f32; 2], land_f: Option<u64>) {
        if self.stage != Stage::Paint || self.strip.is_some() {
            return;
        }
        self.strip = Some(Strip {
            axis,
            forward: unit2(forward),
            lane: STRIP_FROM,
            to: STRIP_TO,
            ramp_f: None,
            launches: 0,
            ramp_from: STRIP_FROM,
            land_f,
            start_f: None,
            on_since: None,
            shots: 0,
            on_side_f: None,
            last_aim: None,
            bias: 0.0,
            rested: 0,
            dropped: false,
            foot: false,
        });
    }

    /// Where a strip's Fish Stick is as the rows have it at a present: its foot on its axis where it stands or will land, its forward, and
    /// while it drops the frame it will be down at
    pub fn strip_lands(&mut self, axis: [f32; 3], forward: [f32; 2], land_f: Option<u64>) {
        if let Some(s) = self.strip.as_mut() {
            s.axis = axis;
            s.forward = unit2(forward);
            s.land_f = land_f;
        }
    }

    /// A strip's post's foot at a frame: where it stands, or as it drops ([`drop_over`], with its bone's bob, [`POST_BOB`])
    fn post_at(s: &Strip, f: u64) -> [f32; 3] {
        match s.land_f {
            Some(land) if f < land => [
                s.axis[0],
                s.axis[1] + drop_over((land - f) as f32) + POST_BOB,
                s.axis[2],
            ],
            _ => s.axis,
        }
    }

    /// Whether its paint is a strip's ([`WallMove::strip_on`])
    pub fn is_strip(&self) -> bool {
        self.strip.is_some()
    }

    /// The way out of the side a strip goes up, on the ground
    fn strip_way(&self, s: &Strip) -> [f32; 2] {
        ink_map::side_way(
            s.forward,
            ink_map::column_side(s.forward, toward(s.axis, self.up.face)),
        )
    }

    /// The aim a strip asks for at a present: the pitch of the height its shots' ramp has
    /// [`STRIP_LEAD`] frames on (the game's shot law, [`side_pitch`], from the feet as they stand),
    /// the first shot's until the ramp sets off; and that height's place on the side's face
    pub fn strip_aim(&self, w: &World) -> Option<(f32, [f32; 3])> {
        let (wanted, point) = self.strip_target(w)?;
        // The error the aim rested at taken out of the ask
        let bias = self.strip.map_or(0.0, |s| s.bias);
        if bias != 0.0 {
            let end = crate::control::PITCH_END;
            let angle = wanted.clamp(-end, end).asin() + bias;
            return Some((angle.sin().clamp(-end, end), point));
        }
        Some((wanted, point))
    }

    /// [`WallMove::strip_aim`] as the game's shot law has it, before what the aim's rest asks away
    fn strip_target(&self, w: &World) -> Option<(f32, [f32; 3])> {
        let s = self.strip.filter(|_| self.stage == Stage::Paint)?;
        // The ramp's heights as planned when it set off, else from where its ours ends now
        let heights = strip_heights(s.ramp_f.map_or(s.lane, |_| s.ramp_from), s.to);
        if heights.is_empty() {
            return None;
        }
        let p = w.pos();
        let aim = toward(p, s.axis);
        // Each shot by where its post is as it meets it: the k-th's launch its lead's frames on from where the ramp sets off, or will: now, or
        // for a dropping Fish Stick's no sooner than its last shot goes as it lands, so that the aim waits on a first shot that stays put
        let start = s.ramp_f.unwrap_or_else(|| Self::strip_start(&s, w.f));
        let post = |k: usize| {
            Self::post_at(
                &s,
                start + STRIP_LEAD + STRIP_EVERY * k as u64 + SHOT_FLIGHT,
            )
        };
        let pitch = |h: f32, k: usize| side_pitch(p, aim, h, post(k), s.forward);
        // In shots along it: each shot's pitch asked its lead's frames before its launch, from the ramp's start
        let along = s.ramp_f.map_or(0.0, |at| {
            (w.f.saturating_sub(at) as f32 / STRIP_EVERY as f32).max(0.0)
        });
        let k = (along.floor() as usize).min(heights.len() - 1);
        let (h0, p0) = (heights[k], pitch(heights[k], k)?);
        let t = along - k as f32;
        let (h, wanted, foot) = match heights.get(k + 1).filter(|_| t > 0.0) {
            Some(&h1) => {
                let (y0, y1) = (post(k)[1], post(k + 1)[1]);
                (
                    h0 + (h1 - h0) * t,
                    p0 + (pitch(h1, k + 1)? - p0) * t,
                    y0 + (y1 - y0) * t,
                )
            }
            None => (h0, p0, post(k)[1]),
        };
        let way = self.strip_way(&s);
        let half = post_half(h);
        Some((
            wanted,
            [
                s.axis[0] + way[0] * half,
                foot + h,
                s.axis[2] + way[1] * half,
            ],
        ))
    }

    /// The frame a strip's ramp sets off at from a present: then for a standing post; for a dropping one the frame its aim waits for, no
    /// sooner than its last shot goes as it lands
    fn strip_start(s: &Strip, f: u64) -> u64 {
        match s.land_f {
            Some(land) if f < land => f
                .max(Self::strip_earliest(s, land))
                .max(s.start_f.unwrap_or(0)),
            _ => f,
        }
    }

    /// The soonest a dropping Fish Stick's strip may set off at: its last shot as it lands at `land`
    fn strip_earliest(s: &Strip, land: u64) -> u64 {
        let n = strip_heights(s.lane, s.to).len() as u64;
        land.saturating_sub(STRIP_LEAD + STRIP_EVERY * n.saturating_sub(1))
    }

    /// Whether a strip's whole ramp, set off now, has each shot in reach of where its post will be, and its last no sooner than its post is
    /// down: a dropping Fish Stick's comes in reach only near the ground, and a swim begun before it lands goes at nothing
    fn strip_ready(&self, s: &Strip, w: &World) -> bool {
        let Some(_) = s.land_f.filter(|land| w.f < *land) else {
            return true;
        };
        let heights = strip_heights(s.lane, s.to);
        let p = w.pos();
        let aim = toward(p, s.axis);
        Self::strip_start(s, w.f) == w.f
            && heights.iter().enumerate().all(|(k, h)| {
                let at = w.f + STRIP_LEAD + STRIP_EVERY * k as u64 + SHOT_FLIGHT;
                side_pitch(p, aim, *h, Self::post_at(s, at), s.forward).is_some()
            })
    }

    /// Whether a strip's trigger is down at a present, `has` whether the strip has the trigger at
    /// all (what is about to bite has it else), from the aim's turn and pitch off what
    /// [`WallMove::strip_aim`] asks, degrees of elevation
    pub fn strip_trigger(&mut self, w: &World, has: bool, bearing: f32, pitch_off: f32) -> bool {
        let down = self.strip_counted(w, has, bearing, pitch_off);
        if let Some(s) = self.strip.as_mut() {
            let aim = [w.me.aim[0], w.me.aim[2]];
            let way = if aim[0].hypot(aim[1]) > 0.1 {
                unit2(aim)
            } else {
                toward(w.pos(), s.axis)
            };
            s.last_aim = Some((w.f, w.me.aim_pitch, way));
        }
        down
    }

    /// [`WallMove::strip_trigger`] but for the row's aim kept for the next
    fn strip_counted(&mut self, w: &World, has: bool, bearing: f32, pitch_off: f32) -> bool {
        // The aim against the first shot itself, what the ask has of the aim's rest aside
        let target = self.strip_target(w).map(|(t, _)| t);
        let Some(mut s) = self.strip.filter(|_| self.stage == Stage::Paint) else {
            return false;
        };
        let pitch_off = target.map_or(pitch_off, |t| {
            (t - w.me.aim_pitch).abs() * gun::ELEVATION_PER_PITCH
        });
        if !has {
            s.ramp_f = None;
            s.launches = 0;
            s.on_since = None;
            s.rested = 0;
            self.strip = Some(s);
            return false;
        }
        // The aim resting off its first shot while the ramp waits: a share of the error it rests at
        // joins what is asked
        if let Some(t) = target
            && s.ramp_f.is_none()
        {
            let rate = s.last_aim.filter(|l| w.f > l.0 && w.f <= l.0 + 2).map(|l| {
                (w.me.aim_pitch - l.1).abs() * gun::ELEVATION_PER_PITCH / (w.f - l.0) as f32
            });
            s.rested = if rate.is_some_and(|r| r <= SETTLE_REST) {
                s.rested + 1
            } else {
                0
            };
            if s.rested >= SETTLE_REST_ROWS && pitch_off > STRIP_ON && pitch_off <= SETTLE_NEAR {
                let end = crate::control::PITCH_END;
                let e = t.clamp(-end, end).asin() - w.me.aim_pitch.clamp(-1.0, 1.0).asin();
                s.bias = (s.bias + SETTLE_GAIN * e).clamp(-SETTLE_MOST, SETTLE_MOST);
                s.rested = 0;
            }
        }
        // The aim on the first shot since when: the ramp sets off with the camera at rest on it, which a camera swinging through it is not
        // ([`STRIP_SETTLED`])
        if s.ramp_f.is_none() {
            if pitch_off <= STRIP_ON && bearing.abs() <= STRIP_BEARING {
                s.on_since.get_or_insert(w.f);
            } else {
                s.on_since = None;
            }
        }
        // A dropping Fish Stick's ramp only once its whole ramp is in reach and ends as it lands ([`WallMove::strip_ready`])
        if s.ramp_f.is_none()
            && s.on_since.is_some_and(|since| w.f >= since + STRIP_SETTLED)
            && self.strip_ready(&s, w)
        {
            s.ramp_f = Some(w.f);
            s.ramp_from = s.lane;
            s.on_since = None;
            s.dropped |= s.land_f.is_some_and(|land| w.f < land);
            // What the aim's rest asked away, its share for the ramp ([`SETTLE_KEPT`])
            s.bias *= SETTLE_KEPT;
        }
        // Its start passed with the aim not yet on it, the aim is given its frames to settle on a later one, which stays put meanwhile
        if s.ramp_f.is_none()
            && let Some(land) = s.land_f.filter(|land| w.f < *land)
            && w.f >= Self::strip_start(&s, w.f)
        {
            s.start_f = Some((w.f + STRIP_SETTLE).max(Self::strip_earliest(&s, land)));
        }
        let Some(at) = s.ramp_f else {
            self.strip = Some(s);
            return false;
        };
        let aim = [w.me.aim[0], w.me.aim[2]];
        let aim = if aim[0].hypot(aim[1]) > 0.1 {
            unit2(aim)
        } else {
            toward(w.pos(), s.axis)
        };
        let planned = strip_heights(s.ramp_from, s.to).len() as u64;
        while at + STRIP_LEAD + STRIP_EVERY * s.launches <= w.f {
            s.launches += 1;
            s.shots += 1;
            let post = Self::post_at(&s, w.f + SHOT_FLIGHT);
            let hit = side_hit(w.pos(), aim, w.me.aim_pitch, post, s.forward);
            // The lower of this row's aim and the row before's, the one a shot leaves with when the
            // game fires it a row sooner
            let hit = match s.last_aim.filter(|l| l.0 + 1 == w.f) {
                Some((_, pitch, way)) => hit
                    .zip(side_hit(w.pos(), way, pitch, post, s.forward))
                    .map(|(a, b)| a.min(b)),
                None => hit,
            };
            let joins = hit.filter(|h| h - STRIP_UNDER <= s.lane + STRIP_JOINS);
            if let Some(h) = joins {
                s.lane = s.lane.max(h + STRIP_OVER);
            }
            // Its planned shots gone with the top still bare, the last joined: the trigger held for
            // the next, the aim on up at the last height, no new settle ([`STRIP_TOP_UP`])
            if joins.is_some()
                && s.lane < s.to
                && s.launches >= planned
                && s.launches < planned + STRIP_TOP_UP
            {
                continue;
            }
            // Over a gap, or its planned shots gone with some of it still bare: the ramp, its lines already two shots on, begins again from
            // the aim on what is left
            if joins.is_none() || (s.launches >= planned && s.lane < s.to) {
                s.ramp_f = None;
                s.launches = 0;
                self.strip = Some(s);
                return false;
            }
        }
        self.strip = Some(s);
        w.f + STRIP_FIRST >= at + STRIP_LEAD
    }

    /// What to do now, for the frames since the last
    pub fn step(&mut self, w: &World) -> Do {
        // Staying at a place on it is no going up, which has its time
        if !self.up.hold.is_some_and(|h| on_wall(w) && w.pos()[1] >= h) {
            self.spent += w.df.max(1);
        }
        if self.spent > MOST_FRAMES {
            return Do::Failed("took too long");
        }
        // Back to it after something else: what the swim has done counts from now, and its letting
        // go at the top is still to come
        if w.f > self.acted_f + RESUMED_AFTER && self.ink_foot.is_none() {
            self.moved_f = w.f;
            self.best_y = w.pos()[1];
            self.best_d = f32::MAX;
            if !on_wall(w) && w.me.under_feet != AIR {
                self.let_go_f = None;
                self.popped = false;
                self.peak_y = w.pos()[1];
            }
        }
        self.acted_f = w.f;
        self.now(w)
    }

    fn now(&mut self, w: &World) -> Do {
        let p = w.pos();
        let in_air = w.me.under_feet == AIR;
        // A jump's feet read the face's ground going past its lip: on its top only once they no
        // longer rise at a jump's rate; a slope of the top rises slower
        let rising = self.jumped_f.is_some()
            && self.last_y.is_finite()
            && (p[1] - self.last_y) / w.df.max(1) as f32 > JUMP_RISING;
        self.last_y = p[1];
        if !rising && self.up.supported_at_top(w) {
            return Do::Over;
        }
        match self.stage {
            Stage::Jump => {
                if let Some(at) = self.jumped_f {
                    if !self.jump_down(w, at) {
                        return Do::Jump(self.inward);
                    }
                    // Down again below it: another jump, never paint and a swim up its face
                    self.jumped_f = None;
                }
                // On its top's side already, whatever the height or the air: up there, or gone on
                // past it and down its far side, where a jump inward goes away from it
                if self.up.passed(p) {
                    return Do::Over;
                }
                // Never begun in the air: B there does nothing, and the next press waits for the
                // hold and `WALL_JUMP_AGAIN` after it, some 60 frames at the face's foot. Off the
                // top's lip and falling the feet keep the stick into the face, and jump as they
                // land
                if in_air {
                    return Do::Walk(self.inward);
                }
                // Each try counted at its start, so a miss down at its foot is tried again as many times
                if self.tries >= STEP_TRIES {
                    return Do::Failed("its jumps fall short");
                }
                let off = self.face_off(p);
                let squid = self.squid_now(w);
                let goes = if squid {
                    (STEP_SQUID_FROM..=STEP_SQUID_TO).contains(&off)
                } else {
                    off <= STEP_KID_TO
                };
                // A squid too near for its jump lets go and jumps as a kid: no going back for a run-up
                let too_near = squid && off < STEP_SQUID_FROM;
                // No jump from the enemy's ink gets up there: the feet wait for the tap that makes it ours, or it is given up
                if matches!(w.me.under_feet, 2 | 3)
                    && self.up.top[1] - p[1] > crate::nav::JUMP_UP_ENEMY
                {
                    self.walked += w.df.max(1);
                    if self.walked > ENEMY_FOOT_MOST {
                        return Do::Failed("no jump from the enemy's ink gets up it");
                    }
                    return Do::Walk(self.inward);
                }
                if !goes && !too_near {
                    self.walked += w.df.max(1);
                    if self.walked > WALK_MOST {
                        return Do::Failed("no way to its foot");
                    }
                    return Do::Walk(toward(p, self.up.base));
                }
                self.jumped_f = Some(w.f);
                self.squid_jump = squid && !too_near;
                self.tries += 1;
                Do::Jump(self.inward)
            }
            Stage::Paint => {
                let frames = self.paint_frames();
                // A strip's paint is done with its ours up to where it is to go: its last shot's launch, no wait for the aim or rest
                let mut done = match self.strip {
                    Some(s) => s.lane >= s.to,
                    None => self.at_top && self.painted >= frames,
                };
                // A ramp shot on the dropping post has its side's foot shot once more, from the
                // stand, as a standing strip's first
                if done && let Some(mut s) = self.strip.filter(|s| s.dropped && !s.foot) {
                    s.foot = true;
                    s.lane = STRIP_FROM;
                    s.to = foot_to();
                    s.ramp_f = None;
                    s.launches = 0;
                    s.on_since = None;
                    s.start_f = None;
                    self.strip = Some(s);
                    done = false;
                }
                if done {
                    self.painted_up(w);
                    return self.now(w);
                }
                // In reach of its top, and not so near that the aim can't get up there
                let (least, most) = paint_band(self.paint_top(), p[1]);
                if most < least {
                    // Still on the slope up to its foot: from there it reaches
                    if self.up.base[1] > p[1] + PAINT_BELOW_FOOT && self.walked <= WALK_MOST {
                        self.walked += w.df.max(1);
                        return Do::Walk(toward(p, self.up.base));
                    }
                    return Do::Failed("its top is out of a shot's reach from this height");
                }
                if let Some(way) = paint_way(&self.up, self.paint_top(), p) {
                    self.walked += w.df.max(1);
                    if self.walked > WALK_MOST {
                        return Do::Failed("no way to a stand for its paint");
                    }
                    return Do::Walk(way);
                }
                self.paint_spent += w.df.max(1);
                let most = if let Some(s) = self.strip {
                    strip_paint_frames(STRIP_FROM, STRIP_TO) as u64
                        + STRIP_EVERY * STRIP_MOST as u64
                        + if s.foot { FOOT_FRAMES as u64 } else { 0 }
                } else {
                    (frames + PAINT_TOP_WAIT) as u64
                };
                if self.paint_spent > most + PAINT_SLACK {
                    return Do::Failed("the aim is not getting there");
                }
                match self.strip_aim(w) {
                    Some((_, point)) => Do::Paint(point),
                    None if self.strip.is_some() => {
                        Do::Failed("its strip is out of a shot's reach")
                    }
                    None => Do::Paint(self.paint_point()),
                }
            }
            Stage::Swim => self.swim(w),
        }
    }

    /// Goes on from where it stopped: with a paint from just under there, or it is given up
    fn paint_from_here(&mut self, w: &World) -> Do {
        if self.repaints >= REPAINTS {
            return Do::Failed("the swim stops below the top");
        }
        let p = w.pos();
        self.repaints += 1;
        self.paint_until = None;
        self.painted = 0.0;
        self.at_top = false;
        self.top_waited = 0.0;
        self.paint_spent = 0;
        self.paint_from =
            (self.peak_y.min(p[1]) - REPAINT_UNDER).max(self.up.base[1] + PAINT_START);
        // A strip's ours ends under where the swim stopped, whatever its shots were taken to paint
        if let Some(s) = self.strip.as_mut() {
            s.lane = (self.peak_y.min(p[1]) - REPAINT_UNDER - s.axis[1]).max(STRIP_FROM);
            s.to = STRIP_TO;
            s.ramp_f = None;
            s.launches = 0;
        }
        self.stage = Stage::Paint;
        self.now(w)
    }

    /// The swim, along the lane, up the wall, past the ink and back into it
    fn swim(&mut self, w: &World) -> Do {
        let p = w.pos();
        if self.ink_swim() {
            return self.swim_ink(w);
        }
        let d = flat(p, self.up.base);
        let wall = on_wall(w);
        let in_air = w.me.under_feet == AIR;
        self.peak_y = self.peak_y.max(p[1]);
        // Off the wall going up: past the ink. Back on it, what it gains counts from there
        if self.was_wall && !wall && in_air {
            self.popped = true;
        }
        if wall && !self.was_wall {
            self.best_y = p[1];
            self.moved_f = w.f;
            if let Some(s) = self.strip.as_mut()
                && s.on_side_f.is_none()
            {
                s.on_side_f = Some(w.f);
            }
        }
        self.was_wall = wall;
        if p[1] > self.best_y + 0.05 {
            self.best_y = p[1];
            self.moved_f = w.f;
        }
        if d < self.best_d - 0.05 {
            self.best_d = d;
            self.moved_f = w.f;
        }
        let tangent = [-self.inward[1], self.inward[0]];
        let off = (p[0] - self.up.base[0]) * tangent[0] + (p[2] - self.up.base[2]) * tangent[1];
        let into = unit2([
            self.inward[0] - tangent[0] * off * STRIP_BACK,
            self.inward[1] - tangent[1] * off * STRIP_BACK,
        ]);
        let look = [
            p[0] + self.inward[0] * 4.0,
            p[1] + 2.0,
            p[2] + self.inward[1] * 4.0,
        ];
        // On the wall and on its ink: what reads 1 is the wall past the ink, which it is falling down
        let in_ink = wall && w.me.under_feet == 0;
        // A place on it: there, the squid stays in the ink with the stick let go, ZL down
        if let Some(h) = self.up.hold
            && in_ink
            && p[1] >= h
        {
            self.moved_f = w.f;
            return Do::Swim {
                dir: None,
                look,
                squid: true,
                b: false,
            };
        }
        // A surge charging: on the ink, the stick up, B held; off it, it starts again from the ink
        if let Some(at) = self.charged_f {
            if !wall {
                self.charged_f = None;
            } else if w.f < at + SURGE_CHARGE {
                self.moved_f = w.f;
                return Do::Swim {
                    dir: Some(into),
                    look,
                    squid: true,
                    b: true,
                };
            } else {
                self.charged_f = None;
                self.surged_f = Some(w.f);
                self.moved_f = w.f;
            }
        }
        let surging = self.surged_f.is_some_and(|at| w.f < at + SURGE_RUN);
        if in_ink && !surging {
            // Back in the ink after going past it, or stopped at its end: nearly up, a surge; else paint
            let stopped = w.f > self.moved_f + WALL_STALL;
            if self.popped || stopped {
                self.popped = false;
                if self.surged_f.is_none() && self.up.top[1] - self.peak_y <= SURGE_OVER_PULSES {
                    self.charged_f = Some(w.f);
                    self.moved_f = w.f;
                    return Do::Swim {
                        dir: Some(into),
                        look,
                        squid: true,
                        b: true,
                    };
                }
                return self.paint_from_here(w);
            }
        }
        // Its top within what the speed carries it, the frames ZL takes to let go counted in: let
        // go here, and the feet come up over the edge with no more speed than takes them there and
        // stand, where a squid held to the end flies off it
        let vy = w.me.velocity[1];
        if self.let_go_f.is_none()
            && in_ink
            && !surging
            && vy > 0.0
            && p[1] + vy * LET_GO_LAG + vy * vy / (2.0 * KID_FALLS) >= self.up.top[1] + LET_GO_SPARE
        {
            self.let_go_f = Some(w.f);
        }
        if self.let_go_f.is_some_and(|at| w.f < at + LET_GO_FOR) {
            return Do::Swim {
                dir: Some(into),
                look,
                squid: false,
                b: false,
            };
        }
        // Down on the ground again after going past the ink, or going nowhere along the lane
        let down = !wall && !in_air && self.popped;
        if down || (!wall && w.f > self.moved_f + SWIM_STALL) {
            return self.paint_from_here(w);
        }
        // Into the wall, and back onto its line when off to a side; ZL held in the air, which takes it
        // back into the ink
        let dir = if !wall && !in_air && d > 0.8 {
            toward(p, self.up.base)
        } else {
            into
        };
        Do::Swim {
            dir: Some(dir),
            look,
            squid: wall || w.me.under_feet != 4 || flat(p, self.up.face) < SQUID_NEAR,
            // A strip's swim has B as the feet come onto the side, its speed up it then the most there is 2 frames on
            b: in_ink
                && !surging
                && (w.f % WALL_B_EVERY < WALL_B_DOWN
                    || self
                        .strip
                        .and_then(|s| s.on_side_f)
                        .is_some_and(|at| w.f < at + STRIP_B_FIRST)),
        }
    }

    /// Before takeoff count progress toward the strip. At its foot only
    /// height counts. Sliding sideways or reattaching cannot reset the clock.
    fn swim_ink(&mut self, w: &World) -> Do {
        let p = w.pos();
        let distance = flat(p, self.up.face);
        let side = [-self.inward[1], self.inward[0]];
        let off = (p[0] - self.up.face[0]) * side[0] + (p[2] - self.up.face[2]) * side[1];
        if self.ink_foot.is_none() {
            if distance <= ink_jump_near(w.me.under_feet == 2)
                && !beside_lane(&self.up, p)
                && p[1] >= self.up.base[1] - 0.6
            {
                let jump = w.me.under_feet != AIR && p[1] < self.up.base[1] + 0.3;
                self.ink_foot = Some((w.f, jump));
                self.best_y = p[1];
                self.moved_f = w.f;
            } else if distance + 0.05 < self.best_d {
                self.best_d = distance;
                self.moved_f = w.f;
            }
        } else if p[1] > self.best_y + 0.05 {
            self.best_y = p[1];
            self.moved_f = w.f;
        } else if w.me.under_feet == AIR && p[1] >= self.up.top[1] - TOP_NEAR {
            // It may take longer than the stall window to land after a vault.
            self.moved_f = w.f;
        }
        if w.f >= self.moved_f + WALL_STALL {
            return Do::Failed(if self.ink_foot.is_some() {
                "no rise on the inked wall"
            } else {
                "cannot reach the inked wall"
            });
        }
        let mut dir = to_lane(&self.up, p, [w.me.velocity[0], w.me.velocity[2]]);
        if self.ink_foot.is_some() {
            // Resist drift along the face without steering back over the lip.
            dir = unit2([
                self.inward[0] - off * side[0],
                self.inward[1] - off * side[1],
            ]);
        }
        Do::Swim {
            dir: Some(dir),
            look: self.up.top,
            squid: true,
            b: self.ink_foot.is_some_and(|(at, jump)| {
                let age = w.f.saturating_sub(at);
                (jump && age < WALL_B_DOWN)
                    || (on_wall(w) && w.me.under_feet == 0 && age % WALL_B_EVERY < WALL_B_DOWN)
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Tracker;
    use crate::world::testing::*;

    const BASE: [f32; 3] = [10.0, 15.5, 5.0];

    fn at(f: u64, position: [f32; 3], under_feet: u8) -> World {
        let mut me = player(position);
        me.under_feet = under_feet;
        Tracker::default().see(&row(f, me, vec![])).unwrap()
    }

    /// Up a wall: its normal is level
    fn on_it(f: u64, position: [f32; 3]) -> World {
        let mut me = player(position);
        me.under_feet = 0;
        me.normal = [0.0, -0.03, -1.0];
        Tracker::default().see(&row(f, me, vec![])).unwrap()
    }

    fn up(height: f32) -> Up {
        Up::step(BASE, [10.0, 15.5 + height, 5.5])
    }

    #[test]
    fn partial_ink_starts_the_sweep_at_the_seam_and_full_ink_stops_it() {
        let up = up(4.0);
        for z in [5., 5.15] {
            let w = at(99, [10., 15.5, z], 0);
            let mut m = WallMove::new(up, 99);
            m.ink_says(16.5, &w);
            assert_eq!(m.step(&w), Do::Walk([0., -1.]));
            assert!(paint_stand(&up, w.pos())[2] < 4.5);
        }
        let mut m = WallMove::new(up, 100);
        let w = at(100, [10.0, 15.5, 3.0], 0);
        m.ink_says(16.5, &w);
        assert!(matches!(m.step(&w), Do::Paint(q) if q[1] == 16.5));
        m.fired(1, 0.0);
        m.ink_says(up.top[1], &w);
        assert!(matches!(
            m.step(&w),
            Do::Swim {
                squid: true,
                b: false,
                ..
            }
        ));
        assert!(!m.ink_from_map_only());
    }

    #[test]
    fn an_inked_lane_is_come_at_from_before_it() {
        let up = up(4.0);
        // Round the corner, 2 along the face from the lane and half a unit out from it: out first, no jump there
        let w = at(101, [12.0, 15.5, 4.8], 0);
        let mut m = WallMove::new(up, 100);
        m.ink_says(up.top[1], &w);
        let Do::Swim {
            dir: Some(d), b, ..
        } = m.step(&w)
        else {
            panic!("no way to the lane");
        };
        assert!(d[0] < -0.9 && d[1] < 0.0 && !b, "{d:?}");
        // Before it, at it
        let w = at(102, [10.2, 15.5, 4.2], 0);
        let Do::Swim { dir: Some(d), .. } = m.step(&w) else {
            panic!("no way up");
        };
        assert!(d[1] > 0.9, "{d:?}");
    }

    #[test]
    fn inked_wall_jumps_once_pulses_on_contact_and_swims_through_the_vault() {
        let up = up(4.0);
        let mut m = WallMove::new(up, 100);
        m.ink_says(up.top[1], &at(100, BASE, 0));
        for (w, press) in [
            (at(100, BASE, 0), true),
            (at(103, [10.0, 15.8, 5.2], AIR), true),
            (at(104, [10.0, 15.9, 5.2], AIR), false),
            (on_it(109, [10.0, 16.5, 5.25]), true),
            (on_it(116, [10.0, 17.5, 5.25]), false),
            (on_it(125, [10.0, 18.8, 5.25]), false),
            (on_it(130, [10.0, 19.5, 5.25]), true),
            // The first upright normal on the real vault reads 1 above the lip.
            (at(137, [10.0, 20.5, 5.34], 1), false),
            (at(140, [10.0, 19.5, 5.2], 0), false),
            (at(145, [10.0, 19.5, 5.5], 1), false),
            (at(154, [10.0, 19.6, 6.0], AIR), false),
        ] {
            assert!(
                matches!(m.step(&w), Do::Swim { dir:Some([0.0,1.0]), squid:true, b, .. } if b == press),
                "{}",
                w.f
            );
        }
        assert_eq!(m.step(&at(155, [10.0, 19.5, 6.1], 0)), Do::Over);
        assert!(m.ink_from_map_only());
    }

    #[test]
    fn inked_wall_progress_is_height_after_takeoff_even_if_contact_toggles() {
        let up = up(4.0);
        let mut m = WallMove::new(up, 100);
        m.ink_says(up.top[1], &at(100, BASE, 0));
        let peak = [10.0, 16.4, 5.2];
        for w in [
            at(100, BASE, 0),
            on_it(108, peak),
            at(113, peak, AIR),
            on_it(119, peak),
        ] {
            assert!(matches!(m.step(&w), Do::Swim { .. }));
        }
        assert_eq!(
            m.step(&on_it(120, peak)),
            Do::Failed("no rise on the inked wall")
        );
    }

    /// The chain's own walk ([`paint_way`]) from the feet to its band, out from too near its face
    /// and in from out of reach, and the feet themselves where they are in it
    #[test]
    fn a_strips_stand_is_where_its_chain_paints_it_from() {
        let wall_up = Up::step(BASE, [10.0, 19.5, 5.5]);
        let to = paint_to(wall_up.base[1], wall_up.top[1]);
        let (least, most) = paint_band(to, BASE[1]);
        // At its foot, too near for the aim: the chain walks out, and its stand is past the band's least, the way the wall faces
        let mut chain = WallMove::new(wall_up, 10);
        let near = [10.0, 15.5, 4.9];
        let walks = chain.step(&at(10, near, 1));
        assert!(
            matches!(walks, Do::Walk(d) if d[1] < -0.9),
            "out: {walks:?}"
        );
        assert_eq!(
            paint_way(&wall_up, to, near),
            Some(toward(wall_up.base, near))
        );
        let stand = paint_stand(&wall_up, near);
        let off = flat(stand, wall_up.face);
        assert!(
            off >= least && off <= least + STAND_IN + STAND_STEP * 2.0,
            "{off} against {least}"
        );
        assert!(paint_way(&wall_up, to, stand).is_none());
        assert!(
            (stand[0] - 10.0).abs() < 0.01 && stand[1] == 15.5,
            "{stand:?}"
        );
        // From the very foot the same way out
        let from_foot = paint_stand(&wall_up, BASE);
        assert!(
            flat(from_foot, stand) < 0.1,
            "{from_foot:?} against {stand:?}"
        );
        // In its band the feet are its stand; out of reach, in to the band's most and the slide
        let fine = [10.0, 15.5, 2.0];
        assert_eq!(paint_stand(&wall_up, fine), fine);
        let far = [10.0, 15.5, 5.0 - most - 4.0];
        let stand = paint_stand(&wall_up, far);
        let off = flat(stand, wall_up.face);
        assert!(
            off <= most + PAINT_SLIDE && off >= most + PAINT_SLIDE - STAND_IN - STAND_STEP * 2.0,
            "{off}"
        );
        // The chain at the stand paints
        let mut chain = WallMove::new(wall_up, 10);
        let at_stand = paint_stand(&wall_up, near);
        assert!(matches!(chain.step(&at(10, at_stand, 1)), Do::Paint(_)));
    }

    #[test]
    fn a_place_on_a_wall_is_swum_up_to_and_stayed_at_in_the_ink_and_lets_the_feet_go() {
        let mut held = up(6.0);
        held.hold = Some(18.1);
        let mut wall = WallMove::new(held, 100);
        // Below it, up
        let below = wall.step(&on_it(101, [10.0, 17.0, 5.25]));
        assert!(matches!(below, Do::Swim { dir: Some(_), .. }), "{below:?}");
        assert!(wall.committed(&on_it(101, [10.0, 17.0, 5.25])));
        // There: the stick let go, ZL down, for as long as it is wished, and nothing holds the feet to it
        for f in 102..800 {
            let there = wall.step(&on_it(f, [10.0, 18.2, 5.25]));
            assert!(
                matches!(
                    there,
                    Do::Swim {
                        dir: None,
                        squid: true,
                        b: false,
                        ..
                    }
                ),
                "{there:?}"
            );
        }
        assert!(!wall.committed(&on_it(800, [10.0, 18.2, 5.25])));
    }

    #[test]
    fn a_fish_stick_s_texture_decides_what_of_its_side_is_painted() {
        let top = [10.0, 25.5, 6.0];
        let w = at(100, BASE, 4);
        // All of it, up to what B's pulses carry: no sweep
        let mut held = WallMove::new(Up::step(BASE, top), 100);
        held.column_says(top[1] - 0.5, top[1], &w);
        assert_eq!(held.stage, Stage::Swim);
        // Its lower part missing, the rest there: the sweep over that and no more
        let mut part = WallMove::new(Up::step(BASE, top), 100);
        part.column_says(16.0, 19.0, &w);
        assert_eq!(part.stage, Stage::Paint);
        assert_eq!(part.paint_top(), 19.5);
        assert_eq!(part.paint_from, BASE[1] + PAINT_START);
        // Nothing of it above where it stops: all the way up from there
        let mut upper = WallMove::new(Up::step(BASE, top), 100);
        upper.column_says(20.0, top[1], &w);
        assert_eq!(upper.paint_from, 19.5);
        assert_eq!(upper.paint_top(), top[1]);
    }

    #[test]
    fn what_the_game_s_map_says_of_a_wall_takes_paint_away_and_never_adds_any() {
        let wall_up = up(8.0);
        let mut m = WallMove::new(wall_up, 10);
        m.stage = Stage::Paint;
        let w = at(10, BASE, 1);
        // Half of it: the sweep starts where it ends
        let from = m.paint_from;
        m.map_says(BASE[1] + 4.0, &w);
        assert_eq!(m.stage, Stage::Paint);
        assert!(m.paint_from > from + 1.0);
        // All of it, about: on to the swim
        m.map_says(wall_up.top[1], &w);
        assert_eq!(m.stage, Stage::Swim);
        assert_eq!(m.painted_f, Some(10));
    }

    #[test]
    fn near_the_top_at_speed_zl_lets_go_where_the_speed_carries_it_up() {
        let mut wall = WallMove::new(up(10.0), 100);
        wall.paint_done();
        wall.stage = Stage::Swim;
        let at_y = |f: u64, y: f32| {
            let mut me = player([10.0, y, 5.0]);
            me.under_feet = 0;
            me.normal = [0.0, -0.03, -1.0];
            me.velocity = [0.0, 0.139, 0.0];
            Tracker::default().see(&row(f, me, vec![])).unwrap()
        };
        let squid = |d: Do| matches!(d, Do::Swim { squid: true, .. });
        // Top at 25.5: still far under it
        assert!(squid(wall.step(&at_y(110, 23.0))));
        // At 0.139 a frame it carries 0.8, and 0.4 in the frames before ZL's letting go tells, with 0.45 to spare
        assert!(squid(wall.step(&at_y(111, 24.6))));
        assert!(!squid(wall.step(&at_y(112, 24.8))));
        assert!(!squid(wall.step(&at_y(113, 24.9))));
    }

    /// A small step's jump is near from a squid's takeoff of its face and while it is under way,
    /// not from afar, past its top or up a taller wall
    #[test]
    fn a_small_steps_jump_is_near_from_a_squids_takeoff_till_its_top() {
        let mut wall = WallMove::new(up(1.5), 100);
        assert!(!wall.step_near(&at(101, [10.0, 15.5, 1.0], 4)));
        assert!(wall.step_near(&at(101, [10.0, 15.5, 3.0], 4)));
        assert_eq!(wall.step(&at(110, BASE, 4)), Do::Jump([0.0, 1.0]));
        assert!(wall.step_near(&at(120, [10.0, 16.6, 5.2], AIR)));
        assert!(!wall.step_near(&at(150, [10.0, 17.0, 6.6], 4)));
        assert!(!WallMove::new(up(4.0), 100).step_near(&at(101, [10.0, 15.5, 4.0], 4)));
    }

    #[test]
    fn a_step_a_jump_gets_over_is_jumped_with_the_stick_into_it_until_the_feet_are_down() {
        let mut wall = WallMove::new(up(1.5), 100);
        assert_eq!(wall.stage, Stage::Jump);
        // From afar it walks there, and only then is it committed
        let far = [10.0, 15.5, 3.0];
        assert!(matches!(wall.step(&at(101, far, 4)), Do::Walk(_)));
        assert!(!wall.committed(&at(101, far, 4)));
        assert_eq!(wall.step(&at(110, BASE, 4)), Do::Jump([0.0, 1.0]));
        // Up in the air, over the top and not down yet: still into the wall
        let over = [10.0, 17.2, 5.0];
        assert!(wall.committed(&at(130, over, AIR)));
        assert_eq!(wall.step(&at(130, over, AIR)), Do::Jump([0.0, 1.0]));
        assert_eq!(wall.step(&at(150, [10.0, 17.0, 5.6], 4)), Do::Over);
    }

    /// A squid at speed on our ink toward a step, at a place
    fn squid_at(f: u64, position: [f32; 3], speed: f32) -> World {
        let mut me = player(position);
        me.under_feet = 0;
        me.motion = 0x96;
        me.velocity = [0.0, 0.0, speed];
        Tracker::default().see(&row(f, me, vec![])).unwrap()
    }

    #[test]
    fn a_squid_at_speed_jumps_a_small_step_from_a_little_way_off_its_face_and_a_kid_from_where_it_is()
     {
        // The face at z 5.25: a squid at 0.17 goes on to 2.5 off it and takes off there, ZL held
        // through the air
        let mut wall = WallMove::new(up(1.5), 100);
        assert!(matches!(
            wall.step(&squid_at(101, [10.0, 15.5, 2.0], 0.17)),
            Do::Walk(_)
        ));
        assert_eq!(
            wall.step(&squid_at(102, [10.0, 15.5, 3.0], 0.17)),
            Do::Jump([0.0, 1.0])
        );
        assert_eq!(
            wall.jump_squid(&squid_at(103, [10.0, 15.5, 3.2], 0.17)),
            Some(true)
        );
        // Flush, a squid lets go and jumps as a kid, and so does one with no speed
        let mut wall = WallMove::new(up(1.5), 100);
        assert_eq!(
            wall.step(&squid_at(101, [10.0, 15.5, 4.8], 0.17)),
            Do::Jump([0.0, 1.0])
        );
        assert_eq!(
            wall.jump_squid(&squid_at(102, [10.0, 15.5, 4.9], 0.17)),
            Some(false)
        );
        let mut wall = WallMove::new(up(1.5), 100);
        assert_eq!(
            wall.step(&squid_at(101, [10.0, 15.5, 3.6], 0.05)),
            Do::Jump([0.0, 1.0])
        );
        assert_eq!(
            wall.jump_squid(&squid_at(102, [10.0, 15.5, 3.6], 0.05)),
            Some(false)
        );
        // Its strip kept, the same step is jumped again, not swum up its face
        let mut again = WallMove::new(up(1.5), 100);
        again.paint_done();
        again.painted_f = Some(100);
        assert_eq!(again.painted_again(200).stage, Stage::Jump);
    }

    #[test]
    fn a_steps_jump_is_not_begun_in_the_air_but_as_the_feet_land() {
        // Falling off its top's lip down the face, the feet in the air at its foot's side: the
        // stick into the face and no B, no try spent; landed, the jump
        let mut wall = WallMove::new(up(1.5), 100);
        let falling = at(110, [10.0, 16.4, 4.6], AIR);
        assert_eq!(wall.step(&falling), Do::Walk([0.0, 1.0]));
        assert!(!wall.committed(&falling));
        assert_eq!(wall.tries, 0);
        assert_eq!(
            wall.step(&at(118, [10.0, 15.5, 4.6], 4)),
            Do::Jump([0.0, 1.0])
        );
        assert_eq!(wall.tries, 1);
    }

    #[test]
    fn a_steps_jump_that_came_down_past_its_face_is_over_whatever_the_height() {
        // Down on the top and on past it, down a slope beyond it to 16.6, between the foot's 15.8
        // and the top's 16.8: no jump again inward, which went on down the slope into the sea
        let mut wall = WallMove::new(up(1.5), 100);
        assert_eq!(
            wall.step(&at(110, [10.0, 15.5, 4.0], 4)),
            Do::Jump([0.0, 1.0])
        );
        let beyond = at(150, [10.0, 16.6, 9.0], 4);
        assert!(!wall.jumping(&beyond));
        assert_eq!(wall.step(&beyond), Do::Over);
        // A miss at its foot is still jumped again
        let mut wall = WallMove::new(up(1.5), 100);
        wall.step(&at(110, [10.0, 15.5, 4.0], 4));
        assert_eq!(
            wall.step(&at(150, [10.0, 15.5, 4.5], 4)),
            Do::Jump([0.0, 1.0])
        );
    }

    #[test]
    fn a_jump_that_came_down_on_its_top_is_over_and_a_hop_later_is_no_jump_again() {
        // Down on its top 20 frames in, seen while another task had the feet; a hop off the top 30
        // frames on is no jump of it
        let mut wall = WallMove::new(up(1.5), 100);
        wall.step(&at(110, [10.0, 15.5, 4.0], 4));
        wall.see(&at(130, [10.0, 17.0, 5.6], 4));
        let hop = at(160, [10.0, 17.3, 5.4], AIR);
        assert!(!wall.jumping(&hop));
        assert!(!wall.committed(&hop));
    }

    #[test]
    fn a_step_with_the_feet_over_its_top_is_no_jump_in_the_air_or_on_the_ground() {
        // Over its top in the air from a hop, the path's rise still asked: nothing to jump
        let mut wall = WallMove::new(up(1.5), 100);
        assert_eq!(wall.step(&at(110, [10.0, 17.1, 7.0], AIR)), Do::Over);
        assert!(up(1.5).passed([10.0, 17.1, 7.0]));
        assert!(!up(1.5).passed([10.0, 15.5, 4.8]));
    }

    #[test]
    fn a_jump_is_over_on_its_top_past_the_face_while_the_feet_still_rise_and_not_at_its_lip() {
        let mut wall = WallMove::new(up(1.5), 100);
        wall.step(&at(110, BASE, 4));
        // At its lip, rising past it: the face's ground under the feet, and the jump goes on
        assert!(matches!(
            wall.step(&at(116, [10.0, 16.80, 5.2], 4)),
            Do::Jump(_)
        ));
        assert!(matches!(
            wall.step(&at(117, [10.0, 16.95, 5.3], 4)),
            Do::Jump(_)
        ));
        // Past the face still rising at a jump's rate, reading ground: the jump goes on
        assert!(matches!(
            wall.step(&at(118, [10.0, 17.10, 6.4], 4)),
            Do::Jump(_)
        ));
        // On the top going up its slope at 0.01 a frame: over
        assert_eq!(wall.step(&at(119, [10.0, 17.11, 6.5], 4)), Do::Over);
    }

    #[test]
    fn a_jump_that_falls_short_jumps_again_and_never_paints_its_face() {
        let mut wall = WallMove::new(up(1.5), 100);
        wall.step(&at(110, BASE, 4));
        // Still on the ground just after B: the feet rise some frames on
        assert!(matches!(wall.step(&at(112, BASE, 4)), Do::Jump(_)));
        // Back down at the foot: B again, from where it is, as a kid
        assert!(matches!(wall.step(&at(160, BASE, 4)), Do::Jump(_)));
        assert!(matches!(wall.step(&at(162, BASE, 4)), Do::Jump(_)));
        assert!(matches!(wall.step(&at(220, BASE, 4)), Do::Jump(_)));
        // The third falling short too, it is given up, the way left for a while
        assert!(matches!(wall.step(&at(280, BASE, 4)), Do::Failed(_)));
    }

    #[test]
    fn a_tall_walls_strip_goes_up_to_its_top_and_a_low_walls_over_it() {
        // A Fish Stick: 10 from its foot to its top, all of it painted (a wall bare at its top edge does not count as painted)
        let to = paint_to(15.5, 25.5);
        assert_eq!(to, 25.5);
        let (least, most) = paint_band(to, 15.5);
        assert!(least < 3.0 && most > 4.5, "{least} {most}");
        // A low wall's strip goes over its top
        assert!(paint_to(15.5, 19.5) > 19.5);
    }

    #[test]
    fn on_the_slope_under_its_foot_a_top_out_of_reach_is_walked_up_to() {
        // 12.2 over the foot: from there it reaches, from 0.7 lower not
        let top = [10.0, 27.7, 5.5];
        let mut wall = WallMove::new(Up::step(BASE, top), 100);
        let low = [10.0, 14.8, 3.0];
        assert!(matches!(wall.step(&at(101, low, 4)), Do::Walk(_)));
        // At its foot's level, the same top is what it was
        let mut wall = WallMove::new(Up::step([10.0, 14.8, 5.0], top), 100);
        assert!(matches!(wall.step(&at(101, low, 4)), Do::Failed(_)));
    }

    #[test]
    fn the_sweep_goes_up_the_wall_and_waits_for_the_aim_at_its_top() {
        let mut wall = WallMove::new(up(4.0), 100);
        assert_eq!(wall.stage, Stage::Paint);
        let stand = [10.0, 15.5, 2.0];
        let point = |wall: &mut WallMove, f: u64| {
            let Do::Paint(q) = wall.step(&at(f, stand, 4)) else {
                panic!("no paint")
            };
            q
        };
        // From the wall's foot
        let first = point(&mut wall, 101);
        assert!(
            (first[2] - 5.25).abs() < 0.01 && first[1] < 16.0,
            "{first:?}"
        );
        wall.fired(10, 30.0);
        let climbing = point(&mut wall, 111);
        assert!(climbing[1] > first[1] + 1.0, "{climbing:?}");
        // At its top it stays, the aim 8 degrees off and not there yet
        wall.fired(14, 8.0);
        let top = point(&mut wall, 112);
        assert!(top[1] > 19.9, "{top:?}");
        wall.fired(1, 8.0);
        assert_eq!(point(&mut wall, 113), top);
        // The aim there, a few more shots and it swims
        wall.fired(1, 1.0);
        assert!(matches!(wall.step(&at(114, stand, 4)), Do::Paint(_)));
        wall.fired(13, 1.0);
        assert!(matches!(wall.step(&at(115, stand, 4)), Do::Swim { .. }));
    }

    #[test]
    fn an_aim_that_will_not_get_to_the_top_is_waited_for_only_so_long() {
        let mut wall = WallMove::new(up(4.0), 100);
        wall.fired(24, 8.0);
        for _ in 0..PAINT_TOP_WAIT as u32 {
            wall.fired(1, 8.0);
        }
        wall.fired(10, 8.0);
        assert!(matches!(
            wall.step(&at(116, [10.0, 15.5, 2.0], 4)),
            Do::Swim { .. }
        ));
    }

    #[test]
    fn the_paint_starts_only_in_reach_of_the_top_and_not_under_it() {
        let mut high = WallMove::new(up(9.0), 100);
        assert!(matches!(
            high.step(&at(101, [10.0, 15.5, -5.0], 4)),
            Do::Walk(d) if d[1] > 0.0
        ));
        assert!(matches!(
            high.step(&at(102, [10.0, 15.5, 4.5], 4)),
            Do::Walk(d) if d[1] < 0.0
        ));
        assert!(matches!(
            high.step(&at(103, [10.0, 15.5, 2.0], 4)),
            Do::Paint(_)
        ));
    }

    #[test]
    fn a_swim_that_stops_paints_from_there_and_then_is_given_up() {
        let mut wall = WallMove::new(up(4.0), 100);
        wall.paint_done();
        let stand = [10.0, 15.5, 2.0];
        assert!(matches!(wall.step(&at(101, stand, 0)), Do::Swim { .. }));
        // On the wall nothing else takes it off, and it goes on rising
        let up_it = [10.0, 17.0, 5.0];
        assert!(wall.committed(&on_it(120, up_it)));
        assert!(matches!(
            wall.step(&on_it(120, up_it)),
            Do::Swim { squid: true, .. }
        ));
        // No higher for a while, far from the top: down, and the paint from just under there, from a stand
        // it reaches it from
        let stays = |wall: &mut WallMove, from: u64| {
            (from..from + 60)
                .map(|f| (f, wall.step(&on_it(f, up_it))))
                .find(|(_, act)| !matches!(act, Do::Swim { .. }))
                .unwrap()
        };
        let (f, act) = stays(&mut wall, 121);
        assert!(matches!(act, Do::Walk(_)), "{act:?}");
        let Do::Paint(top_up) = wall.step(&at(f + 1, stand, 4)) else {
            panic!("no paint")
        };
        assert!(top_up[1] > 15.9, "{top_up:?}");
        wall.paint_done();
        assert!(matches!(wall.step(&at(f + 2, stand, 0)), Do::Swim { .. }));
        wall.step(&on_it(f + 3, up_it));
        let (f, act) = stays(&mut wall, f + 4);
        assert!(matches!(act, Do::Walk(_)), "{act:?}");
        assert!(matches!(wall.step(&at(f + 1, stand, 4)), Do::Paint(_)));
        wall.paint_done();
        wall.step(&at(f + 2, stand, 0));
        wall.step(&on_it(f + 3, up_it));
        let (_, act) = stays(&mut wall, f + 4);
        assert_eq!(act, Do::Failed("the swim stops below the top"));
    }

    #[test]
    fn a_paint_the_aim_cannot_get_to_is_given_up_not_stood_at() {
        let mut wall = WallMove::new(up(4.0), 100);
        let stand = [10.0, 15.5, 2.0];
        let mut last = Do::Over;
        for f in 101..400 {
            last = wall.step(&at(f, stand, 4));
            if matches!(last, Do::Failed(_)) {
                break;
            }
        }
        assert_eq!(last, Do::Failed("the aim is not getting there"));
    }

    #[test]
    fn past_the_ink_with_the_top_near_it_charges_a_surge_and_lets_go() {
        let mut wall = WallMove::new(up(4.0), 100);
        wall.paint_done();
        let near_top = [10.0, 19.0, 5.0];
        wall.step(&on_it(101, [10.0, 18.0, 5.0]));
        assert!(matches!(wall.step(&on_it(102, near_top)), Do::Swim { .. }));
        // Past the ink: in the air, ZL and the stick into the wall, B off
        let air = wall.step(&at(103, [10.0, 19.0, 5.0], AIR));
        assert!(matches!(
            air,
            Do::Swim {
                dir: Some(_),
                squid: true,
                b: false,
                ..
            }
        ));
        // Back in it lower down: B held
        let charging = wall.step(&on_it(120, [10.0, 18.0, 5.0]));
        assert!(matches!(charging, Do::Swim { b: true, .. }));
        for f in 121..120 + SURGE_CHARGE {
            let act = wall.step(&on_it(f, [10.0, 18.0, 5.0]));
            assert!(matches!(act, Do::Swim { b: true, .. }), "{f} {act:?}");
        }
        // Let go: the stick up, B off
        let go = wall.step(&on_it(120 + SURGE_CHARGE, [10.0, 18.0, 5.0]));
        assert!(matches!(
            go,
            Do::Swim {
                dir: Some(_),
                b: false,
                ..
            }
        ));
    }

    #[test]
    fn a_tall_wall_painted_to_within_a_tap_of_its_top_is_swum_with_no_surge() {
        let mut wall = WallMove::new(up(10.0), 100);
        wall.paint_done();
        let stand = [10.0, 15.5, 2.0];
        assert!(matches!(wall.step(&at(101, stand, 4)), Do::Swim { .. }));
        // On the wall on its ink: B in pulses, not held
        let mut on = at(102, [10.0, 17.0, 4.9], 0);
        on.me.normal = [0.0, 0.0, -1.0];
        let mut b_frames = 0;
        for f in 102..120 {
            on.f = f;
            if let Do::Swim { b, .. } = wall.step(&on) {
                b_frames += i32::from(b);
            }
        }
        assert!((4..=12).contains(&b_frames), "{b_frames}");
        assert!(wall.charged_f.is_none());
    }

    #[test]
    fn past_the_ink_with_the_top_far_it_paints_from_there() {
        let mut wall = WallMove::new(up(4.0), 100);
        wall.paint_done();
        wall.step(&on_it(101, [10.0, 17.0, 5.0]));
        wall.step(&at(102, [10.0, 17.2, 5.0], AIR));
        assert!(matches!(
            wall.step(&on_it(120, [10.0, 16.5, 5.0])),
            Do::Walk(_)
        ));
    }

    #[test]
    fn a_wall_with_its_ink_on_it_goes_straight_to_the_swim() {
        let mut wall = WallMove::new(up(4.0), 100);
        wall.paint_done();
        wall.step(&at(101, [10.0, 15.5, 2.0], 4));
        let mut again = wall.painted_again(500);
        assert!(matches!(
            again.step(&at(501, [10.0, 15.5, 2.0], 0)),
            Do::Swim { .. }
        ));
    }

    #[test]
    fn a_squid_only_where_it_is_quicker() {
        let mut wall = WallMove::new(up(4.0), 100);
        wall.paint_done();
        // On bare ground far off, on foot; on our ink or at the wall, a squid
        assert!(matches!(
            wall.step(&at(101, [10.0, 15.5, 2.0], 4)),
            Do::Swim { squid: false, .. }
        ));
        assert!(matches!(
            wall.step(&at(102, [10.0, 15.5, 2.5], 0)),
            Do::Swim { squid: true, .. }
        ));
        assert!(matches!(
            wall.step(&at(103, [10.0, 15.5, 4.8], 4)),
            Do::Swim { squid: true, .. }
        ));
    }

    /// A Fish Stick that is down: its post's foot and its facing
    const AXIS: [f32; 3] = [-31.75, 19.605, -2.0];
    const FORWARD: [f32; 2] = [1.0, 0.0];
    /// Where feet stand to paint its east side
    const STAND: [f32; 3] = [-27.343, 19.5, -2.669];

    /// Feet standing at a place on our ink, the aim's way and its pitch
    fn aiming(f: u64, position: [f32; 3], aim: [f32; 2], pitch: f32) -> World {
        let mut me = player(position);
        me.under_feet = 0;
        me.aim = [aim[0], 0.0, aim[1]];
        me.aim_pitch = pitch;
        Tracker::default().see(&row(f, me, vec![])).unwrap()
    }

    /// Its east side's climb, a strip's
    fn east_strip() -> WallMove {
        let foot = [AXIS[0] + 1.0, 19.5, AXIS[2]];
        let mut wall = WallMove::new(
            Up {
                base: foot,
                top: [AXIS[0], AXIS[1] + 10.0, AXIS[2]],
                face: foot,
                hold: None,
            },
            0,
        );
        wall.strip_on(AXIS, FORWARD, None);
        wall
    }

    #[test]
    fn the_games_shot_law_meets_a_fish_sticks_side_where_its_rows_had_our_shots() {
        // The feet, the aim's way and its pitch at each shot's launch row, and the height the rows
        // had it end on the post at
        let shots: [([f32; 3], [f32; 2], f32, f32); 11] = [
            ([-27.345, 19.5, -2.677], [-0.983, 0.182], 0.003, 1.309),
            ([-27.345, 19.5, -2.677], [-0.983, 0.185], 0.197, 2.180),
            ([-27.344, 19.5, -2.675], [-0.982, 0.186], 0.356, 3.011),
            ([-27.344, 19.5, -2.672], [-0.982, 0.187], 0.496, 3.891),
            ([-27.343, 19.5, -2.670], [-0.982, 0.187], 0.606, 4.771),
            ([-27.343, 19.5, -2.669], [-0.983, 0.186], 0.696, 5.728),
            ([-27.343, 19.5, -2.669], [-0.982, 0.187], 0.762, 6.494),
            ([-27.343, 19.5, -2.669], [-0.982, 0.187], 0.815, 7.471),
            ([-27.343, 19.5, -2.669], [-0.982, 0.188], 0.848, 7.871),
            ([-27.343, 19.5, -2.666], [-0.982, 0.188], 0.863, 8.235),
            ([-27.342, 19.5, -2.664], [-0.982, 0.188], 0.873, 8.535),
        ];
        for (feet, aim, pitch, h) in shots {
            let law = side_hit(feet, unit2(aim), pitch, AXIS, FORWARD).unwrap();
            assert!((law - h).abs() < 0.2, "{pitch}: {law} against {h}");
            // And turned round
            let back = side_pitch(feet, unit2(aim), law, AXIS, FORWARD).unwrap();
            assert!((back - pitch).abs() < 1e-3, "{back} against {pitch}");
        }
    }

    #[test]
    fn a_dropping_fish_sticks_post_comes_down_as_its_rows_had_it() {
        assert!((drop_over(1.0) - 0.077).abs() < 1e-4);
        assert!((drop_over(8.0) - 0.721).abs() < 1e-4);
        assert!((drop_over(30.0) - (0.721 + 22.0 * DROP_SPEED)).abs() < 1e-3);
        for k in [0.0, 0.5, 3.0, 8.0, 20.0, 50.0] {
            assert!((drop_frames(drop_over(k)) - k).abs() < 1e-3, "{k}");
        }
    }

    #[test]
    fn a_strips_side_holding_ours_by_its_texture_is_not_shot_again() {
        let w = aiming(5, STAND, toward(STAND, AXIS), 0.0);
        // Ours to 6 over the foot: the strip from there, 2 shots
        let mut part = east_strip();
        part.column_says(AXIS[1] + 6.0, AXIS[1] + 10.0, &w);
        assert_eq!(part.stage, Stage::Paint);
        let s = part.strip.unwrap();
        assert_eq!(strip_heights(s.lane, s.to).len(), 3);
        // All of it: the swim at once
        let mut whole = east_strip();
        whole.column_says(AXIS[1] + 9.5, AXIS[1] + 10.0, &w);
        assert_eq!(whole.stage, Stage::Swim);
    }

    #[test]
    fn a_strips_swim_has_b_as_the_feet_come_onto_the_side() {
        let mut wall = east_strip();
        let w = aiming(45, STAND, toward(STAND, AXIS), 0.0);
        wall.column_says(AXIS[1] + 9.5, AXIS[1] + 10.0, &w);
        assert_eq!(wall.stage, Stage::Swim);
        let side = |f: u64| {
            let mut me = player([AXIS[0] + 0.9, 19.8, AXIS[2]]);
            me.under_feet = 0;
            me.normal = [1.0, 0.0, 0.0];
            Tracker::default().see(&row(f, me, vec![])).unwrap()
        };
        wall.step(&aiming(
            48,
            [AXIS[0] + 1.5, 19.5, AXIS[2]],
            [-1.0, 0.0],
            0.0,
        ));
        for f in 49..49 + STRIP_B_FIRST {
            assert!(
                matches!(wall.step(&side(f)), Do::Swim { b: true, .. }),
                "{f}"
            );
        }
        assert!(matches!(
            wall.step(&side(49 + STRIP_B_FIRST)),
            Do::Swim { b: false, .. }
        ));
        // A wall's swim of the sweep's has B in its pulses only
        let mut plain = WallMove::new(east_strip().up, 0);
        plain.paint_done();
        plain.step(&aiming(
            48,
            [AXIS[0] + 1.5, 19.5, AXIS[2]],
            [-1.0, 0.0],
            0.0,
        ));
        assert!(matches!(plain.step(&side(49)), Do::Swim { b: false, .. }));
    }
}
