//! How the bosses move over a run: a Stinger's walk to its place and its stand there, a
//! Snatcher's arc to an egg, its pickup and its way home, a Slammin' Lid's float after the feet,
//! its hover and its slam. Our own small models with numbers measured in play.

use crate::geom::{dist, flat, unit2};

/// What a law is given each frame
pub struct Ctx<'a> {
    /// The feet
    pub feet: [f32; 3],
    /// The stage's ground under a place, for what stands or floats over it
    pub ground: &'a dyn Fn([f32; 3]) -> Option<f32>,
    /// The golden eggs lying settled, for a Snatcher's target
    pub eggs: &'a [[f32; 3]],
    /// The water's height
    pub water: f32,
}

/// A boss's law
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Law {
    /// Held where it is: a kind with no law here, or one standing
    Held,
    /// A Stinger: `wait` frames still rising, then its walk's state time `k` and the tower point it walks to, where it stands
    Stinger {
        wait: i32,
        k: f32,
        to: [f32; 3],
    },
    Snatcher(Snatch),
    Lid(Lid),
    Flipper(Flipper),
    Drizzler(Drizzler),
    Steelhead(Steelhead),
    /// One whose life the run keeps elsewhere: its state and how long it has been in it
    Round {
        state: u8,
        age: f32,
    },
}

/// A Steelhead's walk, and its throw in either of its two states of it
pub const STEEL_WALK: u8 = 4;
pub const STEEL_THROWS: [u8; 2] = [5, 6];
/// Its frames in each
const STEEL_WALK_FRAMES: f32 = 181.0;
const STEEL_THROW_FRAMES: f32 = 234.0;

/// Its weak place in the throw by its frame: ahead of its feet, over them, to its right
const STEEL_WEAK: [(f32, [f32; 3]); 21] = [
    (84.0, [0.55, 7.48, -3.53]),
    (88.0, [2.64, 7.21, -1.69]),
    (92.0, [2.96, 7.15, 0.26]),
    (96.0, [2.85, 7.17, 0.24]),
    (100.0, [2.94, 7.02, 0.04]),
    (104.0, [2.81, 7.10, 0.19]),
    (108.0, [2.72, 7.27, 0.08]),
    (112.0, [2.75, 7.38, 0.10]),
    (116.0, [2.79, 7.46, 0.27]),
    (120.0, [2.75, 7.56, 0.39]),
    (124.0, [2.76, 7.55, 0.57]),
    (128.0, [2.69, 7.58, 0.74]),
    (132.0, [2.53, 7.67, 0.75]),
    (136.0, [2.51, 7.66, 0.76]),
    (140.0, [2.47, 7.69, 0.71]),
    (144.0, [2.41, 7.76, 0.53]),
    (148.0, [2.40, 7.79, 0.40]),
    (152.0, [2.38, 7.83, 0.23]),
    (156.0, [2.35, 7.88, -0.01]),
    (160.0, [1.99, 8.15, -0.12]),
    (164.0, [1.28, 8.62, -0.22]),
];
/// When shots that get there count
const STEEL_TAKES: core::ops::Range<f32> = 87.0..162.0;

/// A Steelhead's weak place at a frame of its throw, and the middle of its head beside it, whose
/// ball (radius 1.4) stops a shot that comes up to the bomb from below
pub fn steel_weak(pos: [f32; 3], fwd: [f32; 2], age: f32) -> ([f32; 3], [f32; 3]) {
    let i = STEEL_WEAK
        .iter()
        .position(|k| k.0 >= age)
        .unwrap_or(STEEL_WEAK.len() - 1);
    let (b, a) = (STEEL_WEAK[i], STEEL_WEAK[i.saturating_sub(1)]);
    let u = if b.0 > a.0 {
        ((age - a.0) / (b.0 - a.0)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let [ahead, up, right]: [f32; 3] = core::array::from_fn(|k| a.1[k] + (b.1[k] - a.1[k]) * u);
    let at = |ahead: f32, up: f32| {
        [
            pos[0] + ahead * fwd[0] - right * fwd[1],
            pos[1] + up,
            pos[2] + ahead * fwd[1] + right * fwd[0],
        ]
    };
    (at(ahead, up), at(ahead - 0.75, up - 1.6))
}
/// The head's ball
pub const STEEL_HEAD: f32 = 1.4;

/// A Steelhead in a run: where it is for good, walking and throwing by turns
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steelhead {
    pub state: u8,
    pub age: f32,
    /// The row has its bomb out
    out: bool,
}

impl Steelhead {
    pub fn of_row(state: u8, age: f32, out: bool) -> Self {
        Self {
            state,
            age: if age.is_finite() { age } else { 0.0 },
            out,
        }
    }

    /// Whether a row had its bomb out in this throw
    pub fn out(&self) -> bool {
        self.out
    }

    /// Whether its bomb takes shots now
    pub fn bare(&self) -> bool {
        STEEL_THROWS.contains(&self.state) && STEEL_TAKES.contains(&self.age)
    }

    fn step(&mut self) {
        self.age += 1.0;
        let (frames, next) = if STEEL_THROWS.contains(&self.state) {
            (STEEL_THROW_FRAMES, STEEL_WALK)
        } else if self.state == STEEL_WALK {
            (STEEL_WALK_FRAMES, STEEL_THROWS[1])
        } else {
            return;
        };
        if self.age >= frames {
            (self.state, self.age, self.out) = (next, 0.0, false);
        }
    }
}

/// A Drizzler's states as the rows have them: its wait, its jump to another point, its landing, its
/// wait for a shot and the shot
pub const RAIN_WAIT: u8 = 0;
pub const RAIN_JUMP: u8 = 4;
pub const RAIN_LANDED: u8 = 5;
pub const RAIN_AIM: u8 = 6;
pub const RAIN_SHOT: u8 = 7;
/// Its frames in each
const RAIN_JUMP_FRAMES: f32 = 188.0;
const RAIN_LANDED_FRAMES: f32 = 40.0;
/// Between its landing and its aim
const RAIN_WAIT_FRAMES: f32 = 30.0;
const RAIN_AIM_FRAMES: f32 = 176.0;
const RAIN_SHOT_FRAMES: f32 = 210.0;
/// Its inside stands so high over its place in its shot, bare from its first frame to so many
pub const RAIN_INSIDE_UP: f32 = 2.35;
const RAIN_BARE_TO: f32 = 185.0;

/// The same in its jump, and in the first frames of its landing
const RAIN_FLYING_UP: f32 = 0.8;
const RAIN_LANDING_UP: f32 = 0.55;
const RAIN_LANDS_BARE: f32 = 5.0;

/// A Drizzler's jump from its place to its aim: along the way by a count that
/// goes up a frame at a time from its 29th frame and slower from ten frames after its top, over it
/// by a parabola
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hop {
    from: [f32; 3],
    pub to: [f32; 3],
    e: f32,
    step: f32,
    n: i32,
    down: bool,
}

const HOP_ALL: f32 = 123.0;
const HOP_FROM: f32 = 29.0;

impl Hop {
    fn new(from: [f32; 3], to: [f32; 3]) -> Self {
        Self {
            from,
            to,
            e: 0.0,
            step: 1.0,
            n: 0,
            down: false,
        }
    }

    fn at(&self) -> [f32; 3] {
        let u = self.e / HOP_ALL;
        let d = crate::geom::along(self.to, self.from, -1.0);
        [
            self.from[0] + u * d[0],
            self.from[1] + u * d[1] + (40.0 + 2.0 * d[1].abs()) * u * (1.0 - u),
            self.from[2] + u * d[2],
        ]
    }

    /// One frame on; whether it is there
    fn step(&mut self) -> bool {
        let was = self.at()[1];
        self.e += self.step;
        if !self.down && self.at()[1] < was {
            (self.down, self.n) = (true, 30);
        }
        if self.n > 0 {
            self.n -= 1;
            if self.n < 20 {
                self.step = 0.5 + 0.025 * self.n as f32;
            }
        }
        self.e >= HOP_ALL
    }

    /// From a row `age` frames into it: where it began by where it is and what of the way is behind
    /// it, on the ground there
    pub fn of_row(
        pos: [f32; 3],
        to: [f32; 3],
        age: f32,
        ground: &dyn Fn([f32; 3]) -> Option<f32>,
    ) -> Self {
        let mut from = [pos[0], to[1], pos[2]];
        let steps = (age - HOP_FROM + 1.0).max(0.0) as i32;
        if steps == 0 {
            return Self::new(pos, to);
        }
        let mut hop = Self::new(from, to);
        for _ in 0..3 {
            hop = Self::new(from, to);
            for _ in 0..steps {
                if hop.step() {
                    break;
                }
            }
            let u = (hop.e / HOP_ALL).min(0.95);
            for i in [0, 2] {
                from[i] = (pos[i] - u * to[i]) / (1.0 - u);
            }
            from[1] = ground([from[0], pos[1], from[2]]).unwrap_or(from[1]);
            hop.from = from;
        }
        hop
    }
}

/// A Drizzler in a run: where it is for good but for the jump a row has it in, its next point not had
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drizzler {
    pub state: u8,
    pub age: f32,
    pub hop: Option<Hop>,
}

impl Drizzler {
    pub fn of_row(state: u8, age: f32) -> Self {
        Self {
            state,
            age: if age.is_finite() { age } else { 0.0 },
            hop: None,
        }
    }

    /// In the air on its way to a landing the row has
    pub fn flying(
        mut self,
        pos: [f32; 3],
        to: [f32; 3],
        ground: &dyn Fn([f32; 3]) -> Option<f32>,
    ) -> Self {
        if self.state == RAIN_JUMP && crate::geom::finite(to) && crate::geom::flat(pos, to) < 60.0 {
            self.hop = Some(Hop::of_row(pos, to, self.age, ground));
        }
        self
    }

    /// Whether its inside takes shots now, and how high over its place it is
    pub fn inside(&self) -> Option<f32> {
        match self.state {
            RAIN_SHOT if (1.0..RAIN_BARE_TO).contains(&self.age) => Some(RAIN_INSIDE_UP),
            RAIN_JUMP if self.hop.is_some() && self.age >= 1.0 => Some(RAIN_FLYING_UP),
            RAIN_LANDED if self.age <= RAIN_LANDS_BARE => Some(RAIN_LANDING_UP),
            _ => None,
        }
    }

    /// Its umbrella is over its inside, and hides it from what comes from over it
    pub fn covered(&self) -> bool {
        self.state != RAIN_SHOT
    }

    /// Frames till its inside is bare from now, and how long it is then
    pub fn opens(&self) -> (f32, f32) {
        let left = |all: f32| (all - self.age).max(0.0);
        let opens = match self.state {
            RAIN_SHOT if self.age < RAIN_BARE_TO => return (0.0, RAIN_BARE_TO - self.age),
            RAIN_SHOT => left(RAIN_SHOT_FRAMES) + RAIN_AIM_FRAMES,
            RAIN_AIM => left(RAIN_AIM_FRAMES),
            RAIN_LANDED => left(RAIN_LANDED_FRAMES) + RAIN_AIM_FRAMES,
            RAIN_JUMP => left(RAIN_JUMP_FRAMES) + RAIN_LANDED_FRAMES + RAIN_AIM_FRAMES,
            _ => RAIN_AIM_FRAMES,
        };
        (opens, RAIN_BARE_TO)
    }

    /// Two shots a landing, whose second is not told from its first in the row: the inside is no sooner bare after either
    fn step(&mut self, pos: &mut [f32; 3]) {
        self.age += 1.0;
        if let Some(hop) = self.hop.as_mut() {
            if self.age >= HOP_FROM {
                let there = hop.step();
                *pos = if there { hop.to } else { hop.at() };
                if there {
                    *self = Self::of_row(RAIN_LANDED, 0.0);
                }
            }
            return;
        }
        let (frames, next) = match self.state {
            RAIN_WAIT => (RAIN_WAIT_FRAMES, RAIN_AIM),
            RAIN_LANDED => (RAIN_LANDED_FRAMES, RAIN_WAIT),
            RAIN_JUMP => (RAIN_JUMP_FRAMES, RAIN_LANDED),
            RAIN_AIM => (RAIN_AIM_FRAMES, RAIN_SHOT),
            RAIN_SHOT => (RAIN_SHOT_FRAMES, RAIN_AIM),
            _ => return,
        };
        if self.age >= frames {
            self.state = next;
            self.age = 0.0;
        }
    }
}

/// What lands on a frame of a law, and where
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lands {
    Slam(Sweep),
    Strike([f32; 3]),
    Down,
    Drill([f32; 3]),
}

/// A Stinger's rise before its walk, from its first row alive
pub const STINGER_RISE: i32 = crate::beam::RISE_FRAMES;

impl Law {
    /// One frame of the law, the boss at `pos`: where it goes, and what lands this frame. Where a
    /// strike under way of its own lands and in how many frames
    pub fn strikes(&self) -> Option<([f32; 3], f32)> {
        let Law::Flipper(f) = self else { return None };
        (!f.zoned).then_some((f.aim, f.left()?))
    }

    pub fn step(&mut self, pos: &mut [f32; 3], ctx: &Ctx) -> Option<Lands> {
        match self {
            Law::Held | Law::Round { .. } => None,
            Law::Flipper(f) => f.step(pos, ctx),
            Law::Stinger { wait, k, to } => {
                if *wait > 0 {
                    *wait -= 1;
                } else if !crate::beam::walked_to(*pos, *to) {
                    *k += 1.0;
                    let way = unit2([to[0] - pos[0], to[2] - pos[2]]);
                    *pos = crate::beam::walk_step(*pos, *k, way, ctx.ground);
                }
                None
            }
            Law::Snatcher(s) => {
                s.step(pos, ctx);
                None
            }
            Law::Lid(l) => l.step(pos, ctx).map(Lands::Slam),
            Law::Drizzler(d) => {
                d.step(pos);
                None
            }
            Law::Steelhead(s) => {
                s.step();
                None
            }
        }
    }
}

/// A Flipper-Flopper's states as the rows have them: its wait, its throw of the ring, its jump, its
/// stand at the top, its dive and the frame of its strike
pub const FLIP_WAIT: u8 = 0;
pub const FLIP_THROW: u8 = 4;
pub const FLIP_JUMP: u8 = 5;
pub const FLIP_DIVE_START: u8 = 6;
pub const FLIP_DIVE: u8 = 7;
pub const FLIP_ATTACK: u8 = 8;
/// Its frames in each
const FLIP_WAIT_FRAMES: f32 = 151.0;
const FLIP_THROW_FRAMES: f32 = 40.0;
const FLIP_JUMP_FRAMES: f32 = 160.0;
const FLIP_TOP_FRAMES: f32 = 120.0;
const FLIP_DIVE_FRAMES: f32 = 8.0;
/// Its jump's end over the ring and the arc's lift
const FLIP_TOP: f32 = 7.5;
const FLIP_ARC: f32 = 8.0;

/// A Flipper-Flopper in a run
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flipper {
    pub state: u8,
    pub age: f32,
    /// Its ring's place, where it dives (the row's `aim`), and where its jump began
    pub aim: [f32; 3],
    pub from: [f32; 3],
    /// Whether this dive's strike is the forecast's own zone's (one under way at the run's start)
    pub zoned: bool,
    pub captured: bool,
    pub share: f32,
}

impl Flipper {
    /// Whether its ring is on the ground: it flies for 120 frames, 40 of them before the jump
    /// begins
    pub(crate) fn down(&self) -> bool {
        (self.state == FLIP_JUMP && self.age >= 80.)
            || matches!(self.state, FLIP_DIVE_START | FLIP_DIVE)
    }

    /// Whether the ring's ink is looked at, which begins some frames after it is down
    pub(crate) fn samples(&self) -> bool {
        self.down() && (self.state != FLIP_JUMP || self.age >= 91.)
    }

    pub(crate) fn left(&self) -> Option<f32> {
        if self.captured || !crate::geom::finite(self.aim) {
            return None;
        }
        let after = match self.state {
            FLIP_THROW => FLIP_THROW_FRAMES + FLIP_JUMP_FRAMES + FLIP_TOP_FRAMES + FLIP_DIVE_FRAMES,
            FLIP_JUMP => FLIP_JUMP_FRAMES + FLIP_TOP_FRAMES + FLIP_DIVE_FRAMES,
            FLIP_DIVE_START => FLIP_TOP_FRAMES + FLIP_DIVE_FRAMES,
            FLIP_DIVE => FLIP_DIVE_FRAMES,
            _ => return None,
        };
        Some(after - self.age)
    }

    /// From a row: its state and frames in it, where it is and its ring's place
    pub fn of_row(
        state: u8,
        age: f32,
        at: [f32; 3],
        aim: [f32; 3],
        ground: &dyn Fn([f32; 3]) -> Option<f32>,
    ) -> Self {
        let age = if age.is_finite() { age } else { 0.0 };
        let mut from = at;
        if state == FLIP_JUMP && crate::geom::finite(aim) {
            let u = ((age - 1.0) / FLIP_JUMP_FRAMES).clamp(0.0, 0.9);
            let top = [aim[0], aim[1] + FLIP_TOP, aim[2]];
            from = [
                (at[0] - u * top[0]) / (1.0 - u),
                at[1],
                (at[2] - u * top[2]) / (1.0 - u),
            ];
            from[1] = ground(from).unwrap_or(at[1]);
        }
        Self {
            state,
            age,
            aim,
            from,
            zoned: matches!(state, FLIP_THROW | FLIP_JUMP | FLIP_DIVE_START | FLIP_DIVE),
            captured: false,
            share: 0.,
        }
    }

    fn step(&mut self, pos: &mut [f32; 3], ctx: &Ctx) -> Option<Lands> {
        self.age += 1.0;
        match self.state {
            // Down for 270 frames, then it waits again
            crate::danger::FLIPPER_DOWN if self.age >= 270. => {
                self.state = FLIP_WAIT;
                self.age = 0.;
                self.captured = false;
                self.share = 0.;
            }
            FLIP_WAIT | FLIP_ATTACK => {
                if self.age >= FLIP_WAIT_FRAMES {
                    self.state = FLIP_THROW;
                    self.age = 0.0;
                    self.aim = ctx.feet;
                    self.zoned = false;
                }
            }
            FLIP_THROW => {
                if self.age >= FLIP_THROW_FRAMES {
                    self.state = FLIP_JUMP;
                    self.age = 0.0;
                    self.from = *pos;
                }
            }
            FLIP_JUMP => {
                if !crate::geom::finite(self.aim) {
                    return None;
                }
                // Its arc a frame behind the rows' age, at its goal as it ends
                let u = if self.age >= FLIP_JUMP_FRAMES {
                    1.0
                } else {
                    ((self.age - 1.0) / FLIP_JUMP_FRAMES).clamp(0.0, 1.0)
                };
                let d = [
                    self.aim[0] - self.from[0],
                    self.aim[1] + FLIP_TOP - self.from[1],
                    self.aim[2] - self.from[2],
                ];
                for i in 0..3 {
                    pos[i] = self.from[i] + u * d[i];
                }
                pos[1] += 4.0 * u * (1.0 - u) * (FLIP_ARC + d[1].abs() / 2.0);
                if self.age >= FLIP_JUMP_FRAMES {
                    self.state = FLIP_DIVE_START;
                    self.age = 0.0;
                }
            }
            FLIP_DIVE_START => {
                if self.age >= FLIP_TOP_FRAMES {
                    self.state = FLIP_DIVE;
                    self.age = 0.0;
                    self.from = *pos;
                }
            }
            FLIP_DIVE => {
                let u = (self.age / FLIP_DIVE_FRAMES).min(1.0);
                *pos = crate::geom::between(self.from, self.aim, u);
                if self.age >= FLIP_DIVE_FRAMES {
                    self.age = 0.0;
                    if self.captured {
                        self.state = crate::danger::FLIPPER_DOWN;
                        self.zoned = false;
                        return Some(Lands::Down);
                    }
                    self.state = FLIP_WAIT;
                    if !self.zoned && crate::geom::finite(self.aim) {
                        return Some(Lands::Strike(self.aim));
                    }
                    self.zoned = false;
                }
            }
            _ => {}
        }
        None
    }
}

/// A Snatcher's states as the rows have them: its arc to the egg, its descent, its pickups and
/// their end, its rise, its float home and its escape into the sea
pub const SNATCH_MOVE: u8 = 4;
pub const SNATCH_DOWN: u8 = 5;
pub const SNATCH_PICKUP: u8 = 6;
pub const SNATCH_SECOND: u8 = 7;
pub const SNATCH_END: u8 = 8;
pub const SNATCH_UP: u8 = 9;
pub const SNATCH_FLOAT: u8 = 11;
pub const SNATCH_ESCAPE: u8 = 2;
/// Off the stage with its egg, no more of the run's
pub const SNATCH_GONE: u8 = 255;
/// Its arc's speed, units a frame; the arc's height over the water; its goal over the
/// egg
const SNATCH_SPEED: f32 = 0.096;
const SNATCH_ARC_OVER_WATER: f32 = 14.0;
const SNATCH_OVER_EGG: f32 = 3.0;
/// Its descent onto the egg, to 1 over it
const SNATCH_DOWN_FRAMES: f32 = 60.0;
const SNATCH_DOWN_TO: f32 = 1.0;
/// Its pickups' frames, the first and a second, and its end's wait
const SNATCH_PICKUP_FRAMES: f32 = 158.0;
const SNATCH_SECOND_FRAMES: f32 = 119.0;
const SNATCH_END_FRAMES: f32 = 121.0;
/// A second pickup where another egg lies this near the first
const SNATCH_SECOND_NEAR: f32 = 2.0;
/// Its rise after the pickups (3 in 60 frames)
const SNATCH_UP_FRAMES: f32 = 60.0;
const SNATCH_UP_BY: f32 = 3.0;
/// Its float home, over the ground by its float height, at a float's pace; home reached flat within
/// this
const SNATCH_FLOAT_SPEED: f32 = 0.1152;
const SNATCH_FLOAT_HEIGHT: f32 = 5.0;
const SNATCH_HOME_WITHIN: f32 = 0.5;
/// Its escape, a line to 3 under home at 9 a second
const SNATCH_ESCAPE_SPEED: f32 = 0.15;
const SNATCH_ESCAPE_DOWN: f32 = 3.0;

/// A Snatcher in a run
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snatch {
    pub state: u8,
    pub age: f32,
    /// Where its state's way began and where it ends, the frames it takes and the arc's height over the straight line at its middle
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub frames: f32,
    pub lift: f32,
    /// The egg it is for, and where it came out (its home, where it goes back to)
    pub egg: Option<[f32; 3]>,
    pub home: [f32; 3],
    /// A second pickup to come
    pub second: bool,
}

/// A Snatcher's arc from `from` to `to`: its height `h` the water's and [`SNATCH_ARC_OVER_WATER`]
/// less the higher end (negative too), its peak that over the higher end, its frames the two chords
/// through the peak over [`SNATCH_SPEED`]; with its lift over the straight line at its middle
pub fn snatch_arc(from: [f32; 3], to: [f32; 3], water: f32) -> (f32, f32) {
    let high = from[1].max(to[1]);
    let peak = high + ((water + SNATCH_ARC_OVER_WATER) - high);
    let d = dist(from, to);
    let half = d * 0.5;
    let frames = ((half * half + (peak - from[1]).powi(2)).sqrt()
        + (half * half + (peak - to[1]).powi(2)).sqrt())
        / SNATCH_SPEED;
    (frames.max(1.0), peak - (from[1] + to[1]) * 0.5)
}

impl Snatch {
    /// One come out at `at` (home), its arc to the nearest egg lying begun
    pub fn came(at: [f32; 3], eggs: &[[f32; 3]], water: f32) -> Self {
        let mut s = Self {
            state: SNATCH_MOVE,
            age: 0.0,
            from: at,
            to: at,
            frames: 1.0,
            lift: 0.0,
            egg: None,
            home: at,
            second: false,
        };
        s.aim(at, eggs, water);
        s
    }

    /// Its arc from `at` begun for the nearest egg, held where none lies
    fn aim(&mut self, at: [f32; 3], eggs: &[[f32; 3]], water: f32) {
        let egg = eggs
            .iter()
            .copied()
            .min_by(|a, b| dist(*a, at).total_cmp(&dist(*b, at)));
        self.egg = egg;
        self.from = at;
        self.age = 0.0;
        if let Some(e) = egg {
            self.to = [e[0], e[1] + SNATCH_OVER_EGG, e[2]];
            (self.frames, self.lift) = snatch_arc(at, self.to, water);
            self.second = eggs
                .iter()
                .any(|o| *o != e && dist(*o, e) <= SNATCH_SECOND_NEAR);
        } else {
            self.to = at;
            self.frames = 1.0;
            self.lift = 0.0;
        }
    }

    /// From a row: its state and frames in it, where it is now and where it came out
    pub fn of_row(
        state: u8,
        age: f32,
        at: [f32; 3],
        home: [f32; 3],
        eggs: &[[f32; 3]],
        water: f32,
    ) -> Self {
        let mut s = Self::came(at, eggs, water);
        s.home = home;
        s.state = state;
        if state != SNATCH_MOVE {
            s.age = if age.is_finite() { age } else { 0.0 };
            s.from = at;
            if state == SNATCH_FLOAT || state == SNATCH_ESCAPE {
                s.to = home;
            }
        }
        s
    }

    fn step(&mut self, pos: &mut [f32; 3], ctx: &Ctx) {
        self.age += 1.0;
        match self.state {
            SNATCH_MOVE => {
                if self.egg.is_none() {
                    self.aim(*pos, ctx.eggs, ctx.water);
                    return;
                }
                let u = (self.age / self.frames).min(1.0);
                *pos = crate::geom::between(self.from, self.to, u);
                pos[1] += self.lift * (core::f32::consts::PI * u).sin();
                if u >= 1.0 {
                    self.state = SNATCH_DOWN;
                    self.age = 0.0;
                    self.from = *pos;
                }
            }
            SNATCH_DOWN => {
                let egg = self.egg.unwrap_or(*pos);
                let to = [egg[0], egg[1] + SNATCH_DOWN_TO, egg[2]];
                let u = (self.age / SNATCH_DOWN_FRAMES).min(1.0);
                for i in 0..3 {
                    pos[i] = self.from[i] + (to[i] - self.from[i]) * u;
                }
                if self.age >= SNATCH_DOWN_FRAMES {
                    self.state = SNATCH_PICKUP;
                    self.age = 0.0;
                }
            }
            SNATCH_PICKUP | SNATCH_SECOND | SNATCH_END => {
                let held = match self.state {
                    SNATCH_PICKUP => SNATCH_PICKUP_FRAMES,
                    SNATCH_SECOND => SNATCH_SECOND_FRAMES,
                    _ => SNATCH_END_FRAMES,
                };
                if self.age >= held {
                    self.state = match self.state {
                        SNATCH_PICKUP if self.second => SNATCH_SECOND,
                        SNATCH_PICKUP | SNATCH_SECOND => SNATCH_END,
                        _ => SNATCH_UP,
                    };
                    self.age = 0.0;
                    self.from = *pos;
                }
            }
            SNATCH_UP => {
                let u = (self.age / SNATCH_UP_FRAMES).min(1.0);
                pos[1] = self.from[1] + SNATCH_UP_BY * u;
                if self.age >= SNATCH_UP_FRAMES {
                    self.state = SNATCH_FLOAT;
                    self.age = 0.0;
                }
            }
            SNATCH_FLOAT => {
                let off = flat(*pos, self.home);
                if off <= SNATCH_HOME_WITHIN {
                    self.state = SNATCH_ESCAPE;
                    self.age = 0.0;
                    self.from = *pos;
                    return;
                }
                let way = unit2([self.home[0] - pos[0], self.home[2] - pos[2]]);
                let go = SNATCH_FLOAT_SPEED.min(off);
                pos[0] += way[0] * go;
                pos[2] += way[1] * go;
                let over =
                    (ctx.ground)(*pos).unwrap_or(ctx.water).max(ctx.water) + SNATCH_FLOAT_HEIGHT;
                pos[1] += (over - pos[1]).clamp(-SNATCH_FLOAT_SPEED, SNATCH_FLOAT_SPEED);
            }
            SNATCH_ESCAPE => {
                let to = [
                    self.home[0],
                    self.home[1] - SNATCH_ESCAPE_DOWN,
                    self.home[2],
                ];
                let frames = (dist(self.from, to) / SNATCH_ESCAPE_SPEED).max(1.0);
                let u = (self.age / frames).min(1.0);
                for i in 0..3 {
                    pos[i] = self.from[i] + (to[i] - self.from[i]) * u;
                }
                if u >= 1.0 {
                    self.state = SNATCH_GONE;
                }
            }
            _ => {}
        }
    }
}

/// A Slammin' Lid's states as the rows have them: its climb to its float, its path after the feet,
/// its fixed move, its hover, its charge, its fall and its time down
pub const LID_WAIT: u8 = 0;
pub const LID_PATH: u8 = 4;
pub const LID_LINEAR: u8 = 5;
pub const LID_STANDBY_START: u8 = 6;
pub const LID_STANDBY: u8 = 7;
pub const LID_CHARGE: u8 = 8;
pub const LID_FALL: u8 = 9;
pub const LID_DOWN: u8 = 10;
pub const LID_CRASH: u8 = 11;
/// Its path's pace, flat, units a frame, and its climb's
const LID_PATH_SPEED: f32 = 0.1152;
const LID_CLIMB_SPEED: f32 = 0.114;
/// Its float over the ground, done within this
const LID_FLOAT_HEIGHT: f32 = 9.0;
const LID_REACHED: f32 = 0.02;
/// The feet within this of it, flat, stop its path where it is
const LID_FIX: f32 = 14.0;
/// How long its way back to the water takes, frames
const LID_TO_BANK: i32 = 200;
/// Its fixed move's frames, its stand's start one more
const LID_LINEAR_FRAMES: f32 = 31.0;
/// It looks again after this in its hover: the feet farther than [`LID_FIX`], it climbs and goes
/// after them [`LID_DEPARTS`] later
const LID_REARM: f32 = 480.0;
const LID_DEPARTS: f32 = 30.0;
/// Its slam begins with the feet this near it flat and more than [`LID_UNDER`] under it
const LID_TRIGGER: f32 = 4.5;
const LID_UNDER: f32 = 1.0;
/// Its charge, its fall until something holds it, and its crash, which begins from rest
const LID_CHARGE_FRAMES: f32 = 40.0;
const LID_FALL_STEP: f32 = 40.0 / 60.0;
const LID_CRASH_ACC: f32 = 28.0 / (60.0 * 60.0);
/// How high over level ground a Lid that is down stands
const LID_SUPPORT: f32 = 0.856;
const LID_DOWN_FRAMES: f32 = 100.0;

/// Where its underside went in a frame. It can strike the same one again as it comes down the next time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sweep {
    pub at: [f32; 3],
    pub from_y: f32,
    pub crash: bool,
    pub first: bool,
}

impl Sweep {
    pub(crate) fn damage(self) -> i32 {
        if self.crash { 1000 } else { 5000 }
    }

    /// Whether it strikes a ball of radius `r` at `p`: under its flat bottom, or at its edge
    pub(crate) fn meets(self, p: [f32; 3], r: f32) -> bool {
        let edge = (flat(self.at, p) - 4.2).max(0.);
        let below = (self.at[1] - 1.75 - p[1]).max(0.);
        p[1] < self.from_y - 1.125 && edge < r && edge * edge + below * below <= r * r
    }
}

/// A Slammin' Lid in a run
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lid {
    pub state: u8,
    pub age: f32,
    /// Frames to its next look in its hover
    pub rearm: f32,
    bank_left: i32,
    bank_way: [f32; 2],
}

impl Lid {
    /// From a row: its state and frames in it
    pub fn of_row(state: u8, age: f32) -> Self {
        let age = if age.is_finite() { age } else { 0.0 };
        Self {
            state,
            age,
            rearm: if state == LID_STANDBY {
                LID_REARM - age.rem_euclid(LID_REARM)
            } else {
                LID_REARM
            },
            bank_left: 0,
            bank_way: [0.; 2],
        }
    }

    /// It goes on along its path, or toward the basket where it has none yet
    pub fn bank(mut self, elapsed: i32, way: [f32; 2]) -> Self {
        self.bank_left = (LID_TO_BANK - elapsed.max(0)).max(0);
        self.bank_way = way;
        self
    }

    fn step(&mut self, pos: &mut [f32; 3], ctx: &Ctx) -> Option<Sweep> {
        self.age += 1.0;
        let q = ctx.feet;
        let floor = (ctx.ground)(*pos).unwrap_or(ctx.water);
        let float = floor.max(ctx.water) + LID_FLOAT_HEIGHT;
        let to_bank = self.bank_left > 0;
        if to_bank {
            self.bank_left -= 1;
        }
        match self.state {
            LID_WAIT => {
                pos[1] += (float - pos[1]).clamp(-LID_CLIMB_SPEED, LID_CLIMB_SPEED);
                if (float - pos[1]).abs() <= LID_REACHED {
                    self.state = LID_PATH;
                    self.age = 0.0;
                }
            }
            LID_PATH => {
                if to_bank {
                    pos[0] += self.bank_way[0] * LID_PATH_SPEED;
                    pos[2] += self.bank_way[1] * LID_PATH_SPEED;
                    pos[1] += (float - pos[1]).clamp(-LID_PATH_SPEED, LID_PATH_SPEED);
                    if self.bank_left == 0 && flat(*pos, q) < LID_FIX {
                        self.state = LID_LINEAR;
                        self.age = 0.;
                    }
                    return None;
                }
                let off = flat(*pos, q);
                if off < LID_FIX {
                    self.state = LID_LINEAR;
                    self.age = 0.0;
                    return None;
                }
                let way = unit2([q[0] - pos[0], q[2] - pos[2]]);
                pos[0] += way[0] * LID_PATH_SPEED;
                pos[2] += way[1] * LID_PATH_SPEED;
                pos[1] += (float - pos[1]).clamp(-LID_PATH_SPEED, LID_PATH_SPEED);
            }
            LID_LINEAR => {
                if self.age >= LID_LINEAR_FRAMES {
                    self.state = LID_STANDBY_START;
                    self.age = 0.0;
                }
            }
            LID_STANDBY_START => {
                self.state = LID_STANDBY;
                self.age = 0.0;
                self.rearm = LID_REARM;
            }
            LID_STANDBY => {
                self.rearm -= 1.0;
                if self.rearm <= -LID_DEPARTS {
                    self.state = LID_WAIT;
                    self.age = 0.0;
                } else if (pos[0] - q[0]).mul_add(pos[0] - q[0], (pos[2] - q[2]).powi(2))
                    <= LID_TRIGGER * LID_TRIGGER
                    && q[1] < pos[1] - LID_UNDER
                {
                    self.state = LID_CHARGE;
                    self.age = 0.0;
                } else if self.rearm <= 0.0 && self.rearm > -1.0 && flat(*pos, q) < LID_FIX {
                    self.rearm = LID_REARM;
                }
            }
            LID_CHARGE => {
                pos[1] += (float - pos[1]).clamp(-LID_CLIMB_SPEED, LID_CLIMB_SPEED);
                if self.age >= LID_CHARGE_FRAMES {
                    self.state = LID_FALL;
                    self.age = 0.0;
                    return Some(Sweep {
                        at: *pos,
                        from_y: pos[1],
                        crash: false,
                        first: true,
                    });
                }
            }
            LID_FALL | LID_CRASH => {
                let crash = self.state == LID_CRASH;
                let from_y = pos[1];
                // It begins to go down a frame after its fall begins
                let down = if crash {
                    self.age * LID_CRASH_ACC
                } else if self.age <= 1. {
                    0.
                } else {
                    LID_FALL_STEP
                };
                let support = if crash {
                    floor + 0.3
                } else {
                    floor + LID_SUPPORT
                };
                pos[1] = (from_y - down).max(support).min(from_y);
                // What it hits this frame. Once it is down it hits nothing more.
                let mut at = *pos;
                let mut top = from_y;
                if !crash {
                    at[1] = from_y;
                    if self.age > 2. {
                        top += LID_FALL_STEP;
                    }
                }
                let first = crash && self.age == 1.;
                if pos[1] <= support || (crash && self.age > 600.) {
                    self.state = if crash { 1 } else { LID_DOWN };
                    self.age = 0.0;
                }
                return Some(Sweep {
                    at,
                    from_y: top,
                    crash,
                    first,
                });
            }
            LID_DOWN if self.age >= LID_DOWN_FRAMES => {
                self.state = LID_WAIT;
                self.age = 0.0;
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_ground(_: [f32; 3]) -> Option<f32> {
        Some(17.0)
    }

    /// A jump of 15 comes down on its aim some 190 frames after it began, over 10 high half way, and a row in the middle of it goes on as it does
    #[test]
    fn a_drizzler_flies_to_its_aim() {
        let ground = |_: [f32; 3]| Some(17.0);
        let (from, to) = ([0.0, 17.0, 0.0], [15.0, 17.0, 0.0]);
        let mut d = Drizzler::of_row(RAIN_JUMP, 0.0).flying(from, to, &ground);
        let mut pos = from;
        let (mut top, mut landed, mut half) = (0.0f32, 0, None);
        for t in 1..260 {
            d.step(&mut pos);
            top = top.max(pos[1]);
            if t == 100 {
                half = Some((pos, d.age));
            }
            if d.state == RAIN_LANDED {
                landed = t;
                break;
            }
        }
        assert!(
            (26.5..27.5).contains(&top) && (180..200).contains(&landed),
            "{top} {landed}"
        );
        let (at, age) = half.unwrap();
        let mut again = Drizzler::of_row(RAIN_JUMP, age).flying(at, to, &ground);
        let mut pos = at;
        for t in 101..=landed {
            again.step(&mut pos);
            assert_eq!(again.state == RAIN_LANDED, t == landed);
        }
        assert!(crate::geom::dist(pos, to) < 0.01);
    }

    /// A Snatcher off with its egg ends as gone
    #[test]
    fn a_snatcher_home_is_gone() {
        let ctx = Ctx {
            feet: [0.0; 3],
            ground: &flat_ground,
            eggs: &[],
            water: 15.0,
        };
        let home = [3.0, 16.0, 0.0];
        let mut law = Law::Snatcher(Snatch::of_row(SNATCH_FLOAT, 0.0, home, home, &[], 15.0));
        let mut at = home;
        for _ in 0..60 {
            law.step(&mut at, &ctx);
        }
        assert!(matches!(law, Law::Snatcher(s) if s.state == SNATCH_GONE));
    }

    /// A Stinger rises its frames where it came out, then walks to its tower point at the walk's pace and stands within its reach there
    #[test]
    fn a_stinger_rises_walks_to_its_tower_and_stands() {
        let ctx = Ctx {
            feet: [0.0; 3],
            ground: &flat_ground,
            eggs: &[],
            water: 15.0,
        };
        let mut law = Law::Stinger {
            wait: 5,
            k: 0.0,
            to: [10.0, 17.0, 0.0],
        };
        let mut at = [0.0, 17.0, 0.0];
        for _ in 0..5 {
            law.step(&mut at, &ctx);
        }
        assert_eq!(at, [0.0, 17.0, 0.0]);
        for _ in 0..400 {
            law.step(&mut at, &ctx);
        }
        assert!(crate::beam::walked_to(at, [10.0, 17.0, 0.0]), "{at:?}");
        let stood = at;
        law.step(&mut at, &ctx);
        assert_eq!(at, stood);
    }

    /// A Snatcher's arc to 3 over the egg nearest it takes its two chords' frames at its speed, its
    /// middle lifted over the line, and its descent puts it 1 over the egg 60 frames on
    #[test]
    fn a_snatchers_arc_reaches_over_its_egg_and_comes_down_onto_it() {
        let eggs = [[-31.75, 30.5, -0.5], [-40.0, 15.5, 40.0]];
        let home = [29.44, 15.5, -8.14];
        let s = Snatch::came(home, &eggs, 15.0);
        assert_eq!(s.egg, Some(eggs[0]));
        assert!((690.0..730.0).contains(&s.frames), "{}", s.frames);
        let ctx = Ctx {
            feet: [0.0; 3],
            ground: &flat_ground,
            eggs: &eggs,
            water: 15.0,
        };
        let mut law = Law::Snatcher(s);
        let mut at = home;
        let half = (s.frames / 2.0) as usize;
        for _ in 0..half {
            law.step(&mut at, &ctx);
        }
        let line = (home[1] + eggs[0][1] + SNATCH_OVER_EGG) / 2.0;
        assert!(at[1] > line + 3.0, "{at:?} over {line}");
        for _ in half..s.frames.ceil() as usize + 61 {
            law.step(&mut at, &ctx);
        }
        assert!(dist(at, [-31.75, 31.5, -0.5]) < 0.01, "{at:?}");
    }

    /// After its bank trip a Lid follows the feet until they are within 14.
    /// The 40-frame charge leads to consecutive sweeps down to support.
    #[test]
    fn a_lid_goes_after_the_feet_hovers_and_slams_with_them_under_it() {
        let mut ctx = Ctx {
            feet: [30.0, 17.0, 0.0],
            ground: &flat_ground,
            eggs: &[],
            water: 15.0,
        };
        let mut law = Law::Lid(Lid::of_row(LID_PATH, 0.0));
        let mut at = [0.0, 26.0, 0.0];
        law.step(&mut at, &ctx);
        assert!((at[0] - LID_PATH_SPEED).abs() < 1e-5, "{at:?}");
        for _ in 0..400 {
            assert!(law.step(&mut at, &ctx).is_none());
        }
        // Stopped within 14 of the feet
        assert!((16.0 - 0.2..16.0 + 0.2).contains(&at[0]), "{at:?}");
        ctx.feet = [at[0] + 2.0, 17.0, 0.0];
        let mut sweeps = Vec::new();
        for t in 0..60 {
            if let Some(Lands::Slam(c)) = law.step(&mut at, &ctx) {
                sweeps.push((t, c));
            }
        }
        assert_eq!(sweeps[0].0, 40);
        assert!(sweeps[0].1.first);
        assert!(sweeps.windows(2).all(|w| w[0].0 + 1 == w[1].0
            && (w[0].1.at[1] - w[1].1.from_y).abs() < 1e-5
            && !w[1].1.first));
        assert!(matches!(
            law,
            Law::Lid(Lid {
                state: LID_DOWN,
                ..
            })
        ));
    }

    #[test]
    fn the_first_path_counts_its_climb_in_the_bank_trip() {
        let mut lid = Lid::of_row(LID_PATH, 57.).bank(173, [-1., 0.]);
        let mut at = [0., 26., 0.];
        let ctx = Ctx {
            feet: [0., 17., 4.],
            ground: &flat_ground,
            eggs: &[],
            water: 15.,
        };
        for _ in 0..26 {
            lid.step(&mut at, &ctx);
            assert_eq!(lid.state, LID_PATH);
        }
        let mut far = lid;
        let mut other = at;
        lid.step(&mut at, &ctx);
        assert_eq!(lid.state, LID_LINEAR);
        assert!((at[0] + 27. * LID_PATH_SPEED).abs() < 1e-5);
        far.step(
            &mut other,
            &Ctx {
                feet: [20., 17., 0.],
                ..ctx
            },
        );
        assert_eq!(far.state, LID_PATH);
    }

    #[test]
    fn lid_trigger_has_a_strict_height_and_latches_once_inside() {
        let mut ctx = Ctx {
            feet: [4.5, 25., 0.],
            ground: &flat_ground,
            eggs: &[],
            water: 15.,
        };
        let mut at = [0., 26., 0.];
        let mut lid = Lid::of_row(LID_STANDBY, 1.);
        lid.step(&mut at, &ctx);
        assert_eq!(lid.state, LID_STANDBY);
        ctx.feet[1] -= 0.01;
        lid.step(&mut at, &ctx);
        assert_eq!(lid.state, LID_CHARGE);
        ctx.feet[0] = 20.;
        for _ in 0..39 {
            assert!(lid.step(&mut at, &ctx).is_none());
        }
        assert!(lid.step(&mut at, &ctx).unwrap().first);
        while lid.state == LID_FALL {
            lid.step(&mut at, &ctx);
        }
        for _ in 0..99 {
            assert!(lid.step(&mut at, &ctx).is_none());
        }
        assert_eq!(lid.state, LID_DOWN);
        lid.step(&mut at, &ctx);
        assert_eq!(lid.state, LID_WAIT);
    }

    #[test]
    fn a_mid_fall_row_continues_from_its_height_and_meets_a_rounded_rim() {
        let ctx = Ctx {
            feet: [0.; 3],
            ground: &flat_ground,
            eggs: &[],
            water: 15.,
        };
        let mut lid = Lid::of_row(LID_FALL, 8.);
        let mut at = [0., 21., 0.];
        let s = lid.step(&mut at, &ctx).unwrap();
        assert!(!s.first && !s.crash);
        assert!((at[1] - (21. - LID_FALL_STEP)).abs() < 1e-5);
        assert!(s.meets([4.8, 18.65, 0.], 0.9));
        assert!(!s.meets([5., 18.65, 0.], 0.9));
        assert!(!s.meets([0., 22., 0.], 1.5));
        assert!(!s.meets([0., 17., 0.], 0.9));
    }

    /// A Flipper-Flopper waits, throws its ring where the feet are, jumps to 7.5 over it in 160
    /// frames, stands there 120 and dives onto it in 8, its strike landing there
    #[test]
    fn a_flipper_throws_its_ring_at_the_feet_jumps_and_strikes_it() {
        let ctx = Ctx {
            feet: [10.0, 17.0, 0.0],
            ground: &flat_ground,
            eggs: &[],
            water: 15.0,
        };
        let mut law = Law::Flipper(Flipper::of_row(
            FLIP_WAIT,
            0.0,
            [0.0, 17.0, 0.0],
            [f32::NAN; 3],
            &flat_ground,
        ));
        let mut at = [0.0, 17.0, 0.0];
        let mut strike = None;
        for t in 1..=480 {
            if let Some(Lands::Strike(c)) = law.step(&mut at, &ctx) {
                strike = Some((t, c));
            }
            if t == 151 + 40 + 160 {
                assert!(dist(at, [10.0, 24.5, 0.0]) < 1e-3, "{at:?}");
            }
        }
        let (t, c) = strike.expect("a strike");
        assert_eq!((t, c), (151 + 40 + 160 + 120 + 8, [10.0, 17.0, 0.0]));
        assert!(dist(at, [10.0, 17.0, 0.0]) < 1e-3, "{at:?}");
    }
}
