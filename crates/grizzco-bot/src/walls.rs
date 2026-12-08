//! Going up: the one chain every task calls, whether the path has a step on it, a Fish Stick has to be
//! climbed or a place up a wall is the way out. A step a held jump gets over is jumped. Anything higher
//! takes one sweep of the gun as the player does it (F: their Fish Stick, up from its foot to its top in a
//! second), then ZL and the stick into the wall: a tap if the feet are on the enemy's ink, as anywhere, and
//! the squid swims up what was painted, at 0.139 a frame with B going in pulses, 0.096 without, and comes
//! out on top by itself.
//!
//! Past the ink it goes on by what it has (F: 0.8 at 0.14 a frame) and falls, and ZL with the stick into the
//! wall takes it back into the ink lower down (the player's way, F: job 223). So a strip that ends within a
//! tap of the top is enough, and it reaches from further off than one past it. B held on the ink for 55 frames
//! charges a surge (F, S), still climbing at 0.094, and let go it runs to the ink's end at 0.2 a frame and 2 to 3
//! past it (F, job 230: from 24.4 to 28.9, over a top at 27.1 with the ink ending at about 26). That goes high and
//! falls back, a waste of frames and a weak move, so it is only for a top a tap does not reach: after a
//! fall with the top nearly reached a surge goes from where the ink takes it back, else it paints from there up.
//! What still does not go is given up, saying why: nothing stands below a wall looking up.
//!
//! It does not know why it is going up. The brain starts one when a task asks ([`crate::brain::Feet::Wall`])
//! or the next step of the path is one, and the planners count its frames ([`crate::nav::up_cost`]).

use crate::geom::{flat, toward, unit2};
use crate::gun;
use crate::nav::JUMP_UP;
use crate::world::World;

/// Frames B is held for a jump: the longer the higher (F: over the feet, standing, a hold of 2 to 3 frames
/// 0.90, 8 1.21, 16 1.51, 24 1.68, 32 1.73)
pub const JUMP_HOLD: u64 = 32;
/// How near the foot of a wall a jump starts: its top comes about 20 frames on, and the stick keeps pushing
const JUMP_FROM: f32 = 1.0;
/// Frames after B before the feet may be off the ground for sure (F: they rise 4 frames on)
const JUMP_LEAVES: u64 = 10;
/// What the feet read in the air
pub const AIR: u8 = 5;
/// How far along its line a shot paints from (F: 10.26 got to a Fish Stick's top, 10.5 ended 0.6 short)
pub const PAINT_REACH: f32 = 10.2;
/// The steepest a shot is asked for, degrees: the aim comes up to about 0.93 quickly (F: `aim_pitch` 1 is an
/// elevation of 78, but over 0.9 it creeps: job 223, a stand under this with 5 degrees left for good)
pub const STEEPEST: f32 = 73.0;
/// The sweep's frames for each unit of wall going up (F: the player's, 60 frames over a Fish Stick's 10),
/// how near its top the aim has to get, degrees, the most it is waited for (near its top the aim comes
/// slowly, F: 26 frames to halve what is left), and frames of fire there after
const PAINT_WALL: f32 = 5.5;
const PAINT_AT_TOP: f32 = 2.0;
const PAINT_TOP_WAIT: f32 = 30.0;
const PAINT_REST: f32 = 12.0;
/// The aim's way to where the sweep starts, for a plan: from level (F: about 10 frames)
const PAINT_AIM: f32 = 10.0;
/// How far up from the foot the wall's part starts, and past the top it ends
const PAINT_START: f32 = 0.3;
pub const PAINT_OVER: f32 = 0.5;
/// Frames of acting on the paint over what its sweep takes, before it is given up: the aim is not getting there
const PAINT_SLACK: u64 = 60;
/// Frames of a swim gaining nothing along the lane, and up the wall, before it is painted from there
const SWIM_STALL: u64 = 30;
const WALL_STALL: u64 = 12;
/// B held for a surge, frames (F: after 14 of B its speed let go is 0, after 26 0.10, 32 0.13, 40 0.17, the
/// player's 45 0.20; S: full at 55, the game's `WallJumpChargeFrm` 45 and a delay of 10), and the frames it
/// then runs with the stick up and B off
const SURGE_CHARGE: u64 = 55;
const SURGE_RUN: u64 = 40;
/// How much higher a surge gets than B's pulses did, past the same ink's end (F: 2.0 against 0.8)
const SURGE_OVER_PULSES: f32 = 1.3;
/// A wall this tall has its strip end this far short of its top: none now, for a top left bare is no way onto it for anyone, and a wall bare at its top edge does not count as painted; 0.5 had
/// it reach from a little further off, near the edge of a Fish Stick's rain, and B's pulses carry 0.8 past the ink
const TALL_FROM: f32 = 6.0;
const TAP_SHORT: f32 = 0.0;
/// How many paints after the first a swim may ask for
const REPAINTS: u32 = 2;
/// The map's word on a wall: how far short of the sweep's top still counts as all of it, how much already held is worth starting further up for, and how far under that (G)
const MAP_HOLDS_SPARE: f32 = 0.5;
const MAP_WORTH_SKIPPING: f32 = 1.5;
const MAP_HOLDS_BACK: f32 = 0.5;
/// How far short of a column's top its ink may end: what B's pulses carry past the ink (F: 0.8), a little off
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
/// Nearer the top than this, down on something, it is over
const TOP_NEAR: f32 = 0.2;
/// Within this of a place's height on a wall the feet are there
const HOLD_NEAR: f32 = 0.3;
/// Under this the surface's normal is a wall's
const WALL_NORMAL: f32 = 0.5;
/// How near the wall a squid goes on bare ground: slower there than feet (F: 0.074 to 0.096)
const SQUID_NEAR: f32 = 1.2;
/// How near its foot on the ground the feet are, on this wall
const ON_THIS_WALL: f32 = 2.5;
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

    /// Whether this is the same wall as another
    pub fn same(&self, other: &Up, near: f32) -> bool {
        flat(self.top, other.top) <= near && (self.top[1] - other.top[1]).abs() < 1.0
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

/// Units a frame up a painted wall with B in pulses (F: 0.139, the player's; 0.096 with no B)
pub const SWIM_UP: f32 = 0.139;
/// B's pulses on a wall: down for this many frames of each so many (F: the player's, 3 to 6 of 9)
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

/// How near a wall and how far from it the feet can be, at a height, and fire on it up to that height: not so near
/// that the aim can't get up there, in reach of a shot. The first more than the second: from nowhere there
pub fn paint_band(to: f32, feet_y: f32) -> (f32, f32) {
    let up = to - (feet_y + gun::MUZZLE_UP);
    (
        up / STEEPEST.to_radians().tan(),
        gun::flat_reach(PAINT_REACH * gun::reach() / 11.8, up),
    )
}

/// About the frames of a sweep over so much ground and so much wall, for a plan: with the aim's way there
pub fn paint_frames_about(height: f32) -> f32 {
    PAINT_AIM + (height + PAINT_OVER) * PAINT_WALL + PAINT_REST
}

/// Whether the feet are on a wall: its normal says so, whatever the height
pub fn on_wall(w: &World) -> bool {
    w.me.normal[1].abs() < WALL_NORMAL && w.me.under_feet != AIR
}

/// Letting go of ZL for a wall's top: frames from the line to its effect (F: bot's rows, mode 3), what the feet lose of their speed
/// up a frame out of a squid (F: the player's, 0.012 a frame, as 0.8 at 0.14 past the ink), how far past the top the speed is to
/// carry them, for a margin against falling short (G), and how long it is let go before ZL may take them back to the wall
const LET_GO_LAG: f32 = 3.0;
const KID_FALLS: f32 = 0.012;
const LET_GO_SPARE: f32 = 0.2;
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
        }
    }

    /// To stay at a height on it instead of going over its top: a place on it, in the ink there is (F: b223, this machine's job 115, a wall
    /// place's 55 frames as the feet went at the move kept for that wall, a jump for its top, never a hold)
    pub fn hold_at(&mut self, height: f32) {
        self.up.hold = Some(height);
        self.stage = Stage::Swim;
    }

    /// The same wall, its ink still on it: straight to the swim
    pub fn painted_again(&self, f: u64) -> Self {
        Self {
            stage: Stage::Swim,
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

    /// The feet are on this wall going up, or in the air from a jump at it: this is finished whatever else
    /// comes up, and the stick stays into the wall until they are down. On some other wall they are not:
    /// seen, job 220, 176 frames of a carry swum to a Fish Stick left long before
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
        if let Some(until) = self.paint_until {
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
            Stage::Paint => (self.paint_frames() - self.painted).max(0.0) + lane,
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

    /// What the game's map says of a side of a Fish Stick, which it reads as it is, every texel of it: where its ink stops, going up, and goes on. All of it, near enough to its
    /// top for B's pulses: no sweep, or, a swim having stopped at its foot on it all the same, a tap there (the enemy's over the map's word, from what fell since). A part of it:
    /// the sweep goes over what is missing and no more
    pub fn column_says(&mut self, from: f32, to: f32, w: &World) {
        if self.stage != Stage::Paint || self.painted > 0.0 {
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
        self.stage == Stage::Paint && self.painted > 0.0
    }

    /// Whether a Fish Stick's texture could be of use: a sweep to come
    pub fn wants_the_column(&self) -> bool {
        self.stage == Stage::Paint && self.painted <= 0.0
    }

    /// Whether the map's word could be of use: a sweep to come or going on, the first
    pub fn wants_the_map(&self) -> bool {
        self.stage == Stage::Paint && self.repaints == 0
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
        // Back to it after something else: what the swim has done counts from now, and its letting go at the top is still to come (F: b172, job 3, a Fish Stick climbed again with
        // ZL down to 1.8 over its top, the first climb's let go still on the move)
        if w.f > self.acted_f + RESUMED_AFTER {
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
        if p[1] >= self.up.top[1] - TOP_NEAR && !in_air && !on_wall(w) {
            return Do::Over;
        }
        match self.stage {
            Stage::Jump => {
                if let Some(at) = self.jumped_f {
                    // Down again below it: this one takes paint
                    if w.f > at + JUMP_LEAVES && !in_air {
                        self.stage = Stage::Paint;
                        return self.now(w);
                    }
                    return Do::Jump(self.inward);
                }
                if flat(p, self.up.base) > JUMP_FROM {
                    self.walked += w.df.max(1);
                    if self.walked > WALK_MOST {
                        return Do::Failed("no way to its foot");
                    }
                    return Do::Walk(toward(p, self.up.base));
                }
                self.jumped_f = Some(w.f);
                Do::Jump(self.inward)
            }
            Stage::Paint => {
                let frames = self.paint_frames();
                if self.at_top && self.painted >= frames {
                    self.painted_up(w);
                    return self.now(w);
                }
                // In reach of its top, and not so near that the aim can't get up there
                let far = flat(p, self.up.face);
                let (least, most) = paint_band(self.paint_top(), p[1]);
                if most < least {
                    // Still on the slope up to its foot: from there it reaches (seen, job 274: at 18.8 for a foot
                    // at 19.5, a Fish Stick given up for 20 s, no egg in the whole job)
                    if self.up.base[1] > p[1] + PAINT_BELOW_FOOT && self.walked <= WALK_MOST {
                        self.walked += w.df.max(1);
                        return Do::Walk(toward(p, self.up.base));
                    }
                    return Do::Failed("its top is out of a shot's reach from this height");
                }
                // Stopping takes some way: it slides that much closer (F: 0.9)
                if far > most + PAINT_SLIDE || far < least {
                    self.walked += w.df.max(1);
                    if self.walked > WALK_MOST {
                        return Do::Failed("no way to a stand for its paint");
                    }
                    return Do::Walk(if far > most + PAINT_SLIDE {
                        toward(p, self.up.base)
                    } else {
                        toward(self.up.base, p)
                    });
                }
                self.paint_spent += w.df.max(1);
                if self.paint_spent > (frames + PAINT_TOP_WAIT) as u64 + PAINT_SLACK {
                    return Do::Failed("the aim is not getting there");
                }
                Do::Paint(self.paint_point())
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
        self.stage = Stage::Paint;
        self.now(w)
    }

    /// The swim, along the lane, up the wall, past the ink and back into it
    fn swim(&mut self, w: &World) -> Do {
        let p = w.pos();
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
        // Its top within what the speed carries it, the frames ZL takes to let go counted in: let go here, and the feet come up over
        // the edge with no more speed than takes them there and stand, where a squid held to the end flies off it (F: b141, up to
        // 1.5 over a Fish Stick's top, 40 frames to its top from when it reached that height; the player: ZL let go at
        // `speed^2 / 2g` under the top, 0.3 at 0.085, 0.13 at 0.056, a hop of 0.1; time in the air is time lost)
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
            b: in_ink && !surging && w.f % WALL_B_EVERY < WALL_B_DOWN,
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
        // At 0.139 a frame it carries 0.8, and 0.4 in the frames before ZL's letting go tells
        assert!(!squid(wall.step(&at_y(111, 24.6))));
        assert!(!squid(wall.step(&at_y(112, 24.7))));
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

    #[test]
    fn a_jump_that_falls_short_paints_it_and_swims() {
        let mut wall = WallMove::new(up(1.5), 100);
        wall.step(&at(110, BASE, 4));
        // Still on the ground just after B: the feet rise some frames on
        assert!(matches!(wall.step(&at(112, BASE, 4)), Do::Jump(_)));
        let back = [10.0, 15.5, 4.0];
        assert!(matches!(wall.step(&at(160, BASE, 4)), Do::Walk(_)));
        assert!(matches!(wall.step(&at(161, back, 4)), Do::Paint(_)));
        wall.paint_done();
        assert!(matches!(wall.step(&at(162, back, 4)), Do::Swim { .. }));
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
        // 12.2 over the foot: from there it reaches, from 0.7 lower not (F: job 274)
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
}
