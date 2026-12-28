//! From what a task wants to controller lines: the camera law and the stick. Nothing here knows why.
//!
//! Measured with clean gyro steps on the live game:
//!
//! - **Yaw** is an integrator in game frames at any speed of the emulator: [`YAW_PER_FRAME`] camera
//!   degrees a frame per gyro deg/s, within 2 or 3 frames. A positive yaw turns left.
//! - **Pitch follows a tilt the emulator's filter keeps.** Ryubing's `MotionSensorFilter` is a
//!   Mahony filter whose accelerometer says "flat": the tilt moves with the gyro and relaxes by
//!   `sin(tilt)`, 0.9 of it a second. The aim moves as that tilt does, so with gyro `g` the aim's
//!   angle `theta = asin(aim_pitch)` goes `theta' = -K g - R sin(T / N)`, `T` being the tilt in the
//!   aim's angle ([`PITCH_K`], [`PITCH_RELAX`], [`PITCH_TILT`]; pulses from level, `pitch1`, 76 000
//!   frames of jobs). To hold a pitch takes a steady gyro. Old laws that held by asking only for
//!   the error stood some degrees off for good.
//! - **The aim and the tilt part.** `T - theta` stays as it is until the aim meets the ends of its
//!   range, or a pulse takes it near them, each taking its rest point up to 0.25 from where it was.
//!   So what the aim does when nothing asks of it is measured ([`CameraLaw::off`]). A push against
//!   the end of the range winds the tilt: 30 frames of it at 320 deg/s and the aim comes back
//!   through level and on to the other end by itself, so [`PITCH_END`] is as far as the law ever
//!   asks.
//! - **`aim_pitch` is no measure to close an error in**: the same gyro moves it 4 times less at
//!   -0.95 than at level, so a law on it pushes hard from low down and shoots past. In `theta` the
//!   answer is the same at all heights.
//! - The pitch's answer to a line starts 5 frames after it goes out and is spread over the 10 after
//!   that ([`PITCH_ANSWER`]; at 1.0x).
//!
//! A person's controller on `--person-from` moves the zero of the gyro by its rest, which reads as a tilt too.

use crate::world::View;

/// Camera degrees a game frame per gyro deg/s of yaw
pub const YAW_PER_FRAME: f32 = 0.046;
/// The share of the yaw error, after what is on its way, closed a frame
pub const YAW_GAIN: f32 = 0.30;
/// The fastest turn asked for, degrees a frame: for what is about to bite, for what the gun is to
/// meet, and with nothing to look at. The player's camera goes 0.95 degrees a frame on average and
/// beyond 6.8 one frame in 100
pub const YAW_CAP: f32 = 14.0;
/// See [`YAW_CAP`]
pub const YAW_AIM: f32 = 9.0;
/// See [`YAW_CAP`]
pub const YAW_REST: f32 = 4.0;
/// Frames a yaw line takes to show in the camera
pub const YAW_DELAY: usize = 3;
/// How much the aim's angle moves per second per gyro deg/s
pub const PITCH_K: f32 = 0.045;
/// The most the filter's relaxing moves the aim's angle a second, at a tilt of a quarter turn (Ryubing's filter,
/// 0.9 a second, by [`PITCH_TILT`])
pub const PITCH_RELAX: f32 = 2.25;
/// The aim's angle per angle of the filter's tilt, about
pub const PITCH_TILT: f32 = 2.5;
/// How much of a line's effect has shown by each 60th of a second after it goes out
const PITCH_ANSWER: [f32; 16] = [
    0.0, 0.0, 0.0, 0.0, 0.0, 0.12, 0.28, 0.44, 0.6, 0.72, 0.82, 0.9, 0.96, 0.98, 1.0, 1.0,
];
/// Where the middle of that answer lies, seconds
const PITCH_LAG_S: f32 = 0.14;
/// Seconds the pitch's error, less what is on its way, is asked to close in; and while a shot at
/// the pitch the aim has passes what it is for by more than its width, at once, which the answer
/// then spreads over its frames. The plant's answer is the most of a closing's time
pub const PITCH_CLOSE_S: f32 = 0.067;
pub const PITCH_FAST_S: f32 = 1.0 / 60.0;
/// The fastest pitch asked for, gyro deg/s
pub const PITCH_CAP: f32 = 320.0;
/// The furthest `aim_pitch` asked for: past it a push moves the tilt and not the aim
pub const PITCH_END: f32 = 0.95;
/// Seconds over which the aim's own motion moves [`CameraLaw::off`], and how big the lines landing may be for it
/// to say anything, in deg/s: a big line says more of the plant's gain than of the tilt
const OFF_FOLLOW_S: f32 = 1.5;
const OFF_QUIET_GYRO: f32 = 60.0;
/// The most the tilt is taken to stand apart from the aim
const OFF_MOST: f32 = 3.0;
/// With [`CameraLaw::hears`], `aim_pitch` within this of level for the aim's own motion to move
/// [`CameraLaw::off`]: near the ends of its range the aim stops where the tilt goes on, and the
/// motion there is no relaxing
const OFF_ENDS: f32 = 0.9;
/// The gyro's reach: more goes nowhere the proxy can carry
pub const GYRO_CAP: f32 = 400.0;
/// Deg/s of a raw gyro unit
pub const GYRO_LSB: f32 = 0.07;
/// The raw reading of a still controller, as `emu_proxy` and AgentZero's training hold it
pub const GYRO_REST: [f32; 3] = [21.0, -28.0, 4.0];
/// The left stick at rest, raw
pub const STICK_REST: [f32; 2] = [2100.0, 1847.0];
/// Raw distance from rest that reads as all the way out
pub const STICK_FULL: f32 = 1500.0;

/// One controller line
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Action {
    /// Pressed buttons by the replay port's names
    pub buttons: Vec<&'static str>,
    /// Raw left stick
    pub left_stick: Option<[i32; 2]>,
    /// Raw gyro
    pub gyro: Option<[i32; 3]>,
}

impl Action {
    /// As a JSON line for the replay port, `mix` so that a person can always step in
    pub fn line(&self) -> String {
        let mut out = String::from("{\"mix\":true,\"buttons\":[");
        for (i, b) in self.buttons.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('"');
            out.push_str(b);
            out.push('"');
        }
        out.push(']');
        if let Some([x, y]) = self.left_stick {
            out.push_str(&format!(",\"left_stick\":[{x},{y}]"));
        }
        if let Some([x, y, z]) = self.gyro {
            out.push_str(&format!(",\"gyro\":[{x},{y},{z}]"));
        }
        out.push_str("}\n");
        out
    }
}

/// The raw gyro of a turn: pitch and yaw in gyro deg/s
pub fn gyro_raw(pitch: f32, yaw: f32) -> [i32; 3] {
    [
        GYRO_REST[0] as i32,
        (GYRO_REST[1] + pitch.clamp(-GYRO_CAP, GYRO_CAP) / GYRO_LSB).round() as i32,
        (GYRO_REST[2] + yaw.clamp(-GYRO_CAP, GYRO_CAP) / GYRO_LSB).round() as i32,
    ]
}

/// The aim law: the yaw on the bearing to turn (a Smith predictor over what the last lines will still
/// do), the pitch in the aim's angle by what cancels its relaxing, plus what closes the error less what is on
/// its way.
#[derive(Clone, Default)]
pub struct CameraLaw {
    /// Degrees right asked of each recent frame, newest last
    sent: Vec<f32>,
    /// The game's yaw under the lines sent, as of the present it was last brought to
    turning: Option<Turning>,
    tick: Option<u32>,
    came_s: Option<f64>,
    /// Each recent pitch line: its time in seconds, how long it stood and gyro deg/s, newest last
    pitch_sent: Vec<(f64, f32, f32)>,
    /// The filter's tilt less the aim's angle
    off: f32,
    /// The aim's angle at the last line
    last_angle: Option<f32>,
    /// The last line's time
    last_s: Option<f64>,
    /// The next line closes the pitch's error at once ([`PITCH_FAST_S`]): a shot at the pitch the aim has misses what it is for
    pub fast: bool,
    /// Its lines so far
    lines: u64,
    /// It hears every line that goes out, whichever brain made it: each line in its history as it
    /// went and for as long as it stood, and its offset following the aim only with nothing loud on
    /// its way and the aim off the ends of its range ([`OFF_ENDS`])
    pub hears: bool,
    /// Its lines go out a present after the row they are made for: at a row, the line that goes at
    /// that present is its last, while the drive still sends it ([`AHEAD_FRESH_S`]), else the last
    /// that went, and the line it makes waits as [`CameraLaw::pending`] for the next present
    pub ahead: bool,
    /// The line it made last with [`CameraLaw::ahead`], not yet gone: the time of its row, gyro deg/s of pitch, and degrees right a frame
    pending: Option<(f64, f32, f32)>,
    /// The game's own tilt of the controller from flat for its next line, radians: its offset is
    /// then that tilt less the aim's angle, by the game's word, and its follower stays quiet; none,
    /// its follower
    pub tilt: Option<f32>,
}

/// The fastest turn, degrees a frame: a line of 354 deg/s at [`PLANT_YAW_PER_FRAME`], under
/// [`GYRO_CAP`]
pub const YAW_FAST: f32 = 18.0;
/// The share of the error left after the lines on their way that a line closes
pub const YAW_FAST_GAIN: f32 = 0.6;
/// The lines sent that no row shows yet when the next is made: the last [`PLANT_YAW_LAG`].
/// [`YAW_DELAY`] counts one more, a brake that costs a fast turn its last frames; at a gain of 0.8
/// with it counted the law hunts round the target
const YAW_FAST_DELAY: usize = PLANT_YAW_LAG;

/// The law of a turn asked at `cap` degrees a frame: its gain, its cap and how many of the last lines it counts as on their way
fn yaw_law(cap: f32, fast: bool) -> (f32, f32, usize) {
    if fast && cap > YAW_REST {
        (YAW_FAST_GAIN, YAW_FAST, YAW_FAST_DELAY)
    } else {
        (YAW_GAIN, cap, YAW_DELAY)
    }
}

/// Degrees a frame the law takes a deg/s of yaw for: the plant's own, where some 10% too much would
/// swing past
fn yaw_per_frame(fast: bool) -> f32 {
    if fast {
        PLANT_YAW_PER_FRAME
    } else {
        YAW_PER_FRAME
    }
}

/// The turn a look takes the aim's coming round at, degrees a frame
pub fn yaw_aim() -> f32 {
    yaw_most()
}

/// The fastest turn, degrees a frame: a line of 374 deg/s at [`PLANT_YAW_PER_FRAME`], under
/// [`GYRO_CAP`]
pub const YAW_GAME: f32 = 19.0;
fn yaw_most() -> f32 {
    YAW_GAME * GYRO_CAP / GYRO_CAP
}
/// A line the game holds back asks for more than what is left to turn, at most this many times it and [`YAW_OVER`] degrees: the game taking
/// it for whole a frame early turns past by no more
const YAW_OVER_SHARE: f32 = 1.5;
const YAW_OVER: f32 = 3.0;

/// The spring of one way to turn: how far it stands out, its speed and its lag. A line pushes it out, and it comes back by itself
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Spring {
    out: f32,
    speed: f32,
    lag: f32,
}

impl Spring {
    /// A frame, pushed by `by` degrees
    fn step(&mut self, by: f32) {
        self.lag = (self.lag + by) * 0.8;
        self.speed = (self.speed - 0.001 * self.out - 0.05 * self.lag) * 0.97;
        self.out += by + self.speed;
        if self.out < 0.0 {
            self.out = 0.0;
            self.speed = self.speed.max(-by);
        }
    }
}

/// The share of a step the game takes after a frame of one of this size, by how far the other way's
/// spring stands out (one law for its yaw and its pitch, 50 of the spring to a step for the one and
/// 10 for the other)
fn reversed(gain: f32, size: f32, against: f32, by: f32) -> f32 {
    let (mut rise, mut top) = (0.15, 1.0);
    if size >= 0.001 && against > 0.0 {
        let small = 1.0 - ((size - 0.001) / 0.004).clamp(0.0, 1.0);
        let share = (size / (by * against)).max(small).min(1.0);
        rise = 0.15 * share.powf(2.321_928);
        top = 0.1 + 0.9 * share;
    }
    (gain + (1.0 - gain) * rise).min(top)
}

/// The game's own yaw of the gyro
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameYaw {
    left: Spring,
    right: Spring,
    /// The share of a line that turns the camera
    gain: f32,
    /// Degrees right held back and not made up yet
    owed: f32,
}

impl Default for GameYaw {
    fn default() -> Self {
        Self {
            left: Spring::default(),
            right: Spring::default(),
            gain: 1.0,
            owed: 0.0,
        }
    }
}

impl GameYaw {
    /// A frame under a line of `asked` degrees right: the degrees right the camera turns
    pub fn step(&mut self, asked: f32) -> f32 {
        self.left.step((-asked).max(0.0));
        self.right.step(asked.max(0.0));
        let against = if asked > 0.0 {
            self.left.out
        } else {
            self.right.out
        };
        let (gain, turned, made_up) = self.taken(asked, against);
        self.gain = gain;
        self.owed -= made_up;
        self.owed += asked - turned;
        turned + made_up
    }

    /// What the game takes of a line of `asked` with the other way's spring standing out by `against`: the share, the degrees right the
    /// camera turns by it, and those of what is owed
    fn taken(&self, asked: f32, against: f32) -> (f32, f32, f32) {
        let gain = reversed(self.gain, asked.abs(), against, 50.0);
        let turned = asked * gain;
        let made_up = if self.owed * turned > 0.0 {
            (0.3 * turned).clamp(-self.owed.abs(), self.owed.abs())
        } else {
            0.0
        };
        (gain, turned, made_up)
    }

    /// The line, degrees right at no more than `cap`, whose frame turns the camera by `rest`, or as near as [`YAW_OVER_SHARE`] lets it
    fn line_for(&self, rest: f32, cap: f32) -> f32 {
        let (size, way) = (rest.abs(), rest.signum());
        // The spring of the other way after the frame, whatever the line's size
        let mut other = if way > 0.0 { self.left } else { self.right };
        other.step(0.0);
        let turns = |d: f32| {
            let (_, turned, made_up) = self.taken(d * way, other.out);
            (turned + made_up) * way
        };
        let most = cap.min(YAW_OVER_SHARE * size + YAW_OVER);
        if turns(most) <= size {
            return most * rest.signum();
        }
        if size <= most && (turns(size) - size).abs() <= 0.02 * size {
            return rest;
        }
        // The turn grows with the line, so the halves close on it
        let (mut low, mut high) = (0.0, most);
        for _ in 0..10 {
            let mid = 0.5 * (low + high);
            if turns(mid) < size {
                low = mid;
            } else {
                high = mid;
            }
        }
        0.5 * (low + high) * rest.signum()
    }
}

/// How much of a pitch line's turn of the pad the game's tilt of it has by so many frames after the
/// row the line was made at, and how much that is of the line's own
const TILT_SHOWN: [f32; 12] = [
    0.0, 0.0, 0.0, 0.0, 0.0, 0.08, 0.45, 0.74, 0.87, 0.96, 1.0, 1.0,
];
const TILT_K: f32 = 1.06;
/// Where the middle of that lies, frames
const TILT_LAG: f32 = 6.9;
/// The emulator's filter takes the pad back to flat, by the sine of its tilt a second
const TILT_RELAX: f32 = 1.1;
/// The degrees of tilt under the curve's level that take `aim_pitch` to -1, and over it to 1 (at
/// the motion sensitivity the console has)
const TILT_DOWN: f32 = 25.0;
const TILT_UP: f32 = 38.0;
/// The share of what is left to the curve's that `aim_pitch` goes a frame, but for a reversal
/// (0.38, F 0.39)
const PITCH_FOLLOWS: f32 = 0.38;
/// The share of the tilt still to turn a line asks for, a little under all of it for what the answer's own fit leaves
const PITCH_GAME_GAIN: f32 = 0.7;

/// `aim_pitch` as the game would have it at a tilt so many degrees over its curve's level
fn pitch_at(tilt: f32) -> f32 {
    let cubic = |t: f32, [a, b, c, d]: [f32; 4]| {
        let u = 1.0 - t;
        a * u * u * u + 3.0 * t * u * (b * u + c * t) + d * t * t * t
    };
    if tilt < 0.0 {
        cubic((1.0 + tilt / TILT_DOWN).max(0.0), [-1.0, -1.0, -0.32, 0.0])
    } else {
        cubic((tilt / TILT_UP).min(1.0), [0.0, 0.579, 1.0, 1.0])
    }
}

/// The tilt over its curve's level the game has an `aim_pitch` at. Kept for the last one asked for: a turn's frames all go to the same
fn tilt_at(pitch: f32) -> f32 {
    std::thread_local! {
        static LAST: core::cell::Cell<(u32, f32)> = const { core::cell::Cell::new((u32::MAX, 0.0)) };
    }
    let (of, tilt) = LAST.get();
    if of == pitch.to_bits() {
        return tilt;
    }
    let tilt = tilt_worked(pitch);
    LAST.set((pitch.to_bits(), tilt));
    tilt
}

fn tilt_worked(pitch: f32) -> f32 {
    let (mut low, mut high) = if pitch < 0.0 {
        (-TILT_DOWN, 0.0)
    } else {
        (0.0, TILT_UP)
    };
    for _ in 0..12 {
        let mid = 0.5 * (low + high);
        if pitch_at(mid) < pitch {
            low = mid;
        } else {
            high = mid;
        }
    }
    0.5 * (low + high)
}

/// The game's own pitch of the pad's tilt (camera update 4): the tilt has a target on a curve,
/// which `aim_pitch` goes to by a share of what is left a frame, a tenth of that at the least right
/// after it turned the other way ([`reversed`])
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GamePitch {
    /// `aim_pitch`
    control: f32,
    /// Degrees over the curve's level the game has the tilt at, and the pad's own over flat. Past an end of the curve its level goes with the pad
    tilt: f32,
    pad: f32,
    down: Spring,
    up: Spring,
    gain: f32,
    /// Degrees up each frame's line turns the pad by, the newest last
    lines: [f32; TILT_SHOWN.len() - 1],
    /// The line that stands, deg/s up
    said: f32,
    /// The time of the row it was last brought to, seconds
    at_s: Option<f64>,
}

impl GamePitch {
    /// At rest at an `aim_pitch`
    fn at(pitch: f32) -> Self {
        let tilt = tilt_at(pitch);
        Self {
            control: pitch,
            tilt,
            pad: tilt,
            down: Spring::default(),
            up: Spring::default(),
            gain: 1.0,
            lines: [0.0; TILT_SHOWN.len() - 1],
            said: 0.0,
            at_s: None,
        }
    }

    /// A frame of `aim_pitch` on its way to a target `off` from it: its springs and its gain after it, and its step
    fn follows(&self, off: f32) -> (Spring, Spring, f32, f32) {
        let (mut down, mut up) = (self.down, self.up);
        down.step((-off).max(0.0));
        up.step(off.max(0.0));
        let against = if off > 0.0 { down.out } else { up.out };
        let gain = reversed(self.gain, off.abs(), against, 10.0);
        (down, up, gain, PITCH_FOLLOWS * gain * off)
    }

    /// How far off a target was whose frame took this step
    fn off_of(&self, step: f32) -> f32 {
        let (mut low, mut high) = (0.0, 2.0);
        for _ in 0..14 {
            let mid = 0.5 * (low + high);
            if self.follows(mid * step.signum()).3.abs() < step.abs() {
                low = mid;
            } else {
                high = mid;
            }
        }
        if step.abs() < 1e-6 {
            0.0
        } else {
            0.5 * (low + high) * step.signum()
        }
    }

    /// A frame gone under the line that stands, of so many seconds: the pad turns by the clock, whatever the game's pace. With the `aim_pitch` a row
    /// has after it the tilt is what that step says
    fn frame(&mut self, secs: f32, seen: Option<f32>) {
        let n = self.lines.len();
        self.lines.rotate_left(1);
        self.lines[n - 1] = self.said * TILT_K * secs;
        let came: f32 = self
            .lines
            .iter()
            .enumerate()
            .map(|(i, line)| line * (TILT_SHOWN[n - i] - TILT_SHOWN[n - i - 1]))
            .sum();
        let by = came + self.falls() * secs;
        self.pad += by;
        self.tilt = (self.tilt + by).clamp(-TILT_DOWN, TILT_UP);
        // A step the curve's own target explains leaves the tilt as the lines have it: after a reversal a small step has two targets
        let own = pitch_at(self.tilt) - self.control;
        let step = seen.map(|p| p - self.control);
        let off = step
            .filter(|step| (self.follows(own).3 - step).abs() > 0.0007)
            .map_or(own, |step| self.off_of(step));
        let (down, up, gain, step) = self.follows(off);
        if let Some(p) = seen {
            // The less of a step the game takes, the less it says of the target
            let to = self.control + off;
            if to.abs() < 0.99 {
                self.tilt += (tilt_at(to) - self.tilt) * gain * gain;
            }
            self.control = p;
        } else {
            self.control += step;
        }
        (self.down, self.up, self.gain) = (down, up, gain);
    }

    /// Degrees a second the pad goes back to flat by itself
    fn falls(&self) -> f32 {
        -TILT_RELAX * self.pad.to_radians().sin().to_degrees()
    }

    /// Seconds gone in which the game took nothing: the line that stands turned the pad all the same
    fn waits(&mut self, secs: f32) {
        let last = self.lines.len() - 1;
        self.lines[last] += self.said * TILT_K * secs;
    }

    /// How far over flat the pad is once the lines sent have turned it, degrees
    fn lies(&self) -> f32 {
        let n = self.lines.len();
        let still = |(i, line): (usize, &f32)| line * (1.0 - TILT_SHOWN[n - i]);
        self.pad + self.lines.iter().enumerate().map(still).sum::<f32>()
    }

    /// The line onto an `aim_pitch`, deg/s up: the tilt the curve has it at, less what the lines on their way have still to turn, the pad's own way
    /// back to flat meanwhile and a line that goes before it (`then`, deg/s up), and what holds it there
    fn line(&self, wanted: f32, then: f32) -> f32 {
        let still = self.lies() - self.pad;
        let falls = self.falls();
        let to = tilt_at(wanted.clamp(-PITCH_END, PITCH_END));
        let rest = to - (self.tilt + still + then * TILT_K / 60.0 + falls * TILT_LAG / 60.0);
        ((PITCH_GAME_GAIN * rest * 60.0 - falls) / TILT_K).clamp(-GYRO_CAP, GYRO_CAP)
    }
}

/// The camera's turn between a row and the lines sent: the game's yaw as it stands at the row, the lines no row shows yet, and the last that
/// went out, which goes on until the next
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turning {
    game: GameYaw,
    /// Degrees right a frame, the oldest first, and how many of them the game has yet to take
    way: [f32; PLANT_YAW_LAG + 2],
    left: usize,
    said: f32,
    /// The player's tick at the row it was last brought to
    tick: Option<u32>,
    /// The same of its pitch
    pub(crate) pitch: Option<GamePitch>,
}

impl Default for Turning {
    fn default() -> Self {
        Self {
            game: GameYaw::default(),
            way: [0.0; PLANT_YAW_LAG + 2],
            left: PLANT_YAW_LAG,
            said: 0.0,
            tick: None,
            pitch: Some(GamePitch::at(0.0)),
        }
    }
}

impl Turning {
    /// The line that went out, degrees right a frame
    pub fn say(&mut self, right: f32) {
        self.said = right;
    }

    /// Its pitch, gyro deg/s, which lowers the aim
    pub fn say_pitch(&mut self, gyro: f32) {
        if let Some(p) = self.pitch.as_mut() {
            p.said = -gyro;
        }
    }

    /// A row, `df` presents after the one before, with the player's own tick then and its
    /// `aim_pitch`, at a time in seconds. The game takes a line a tick: a row read before its
    /// present's update has the player of the row before it still, and the next has two ticks at
    /// once
    pub fn came(&mut self, df: u64, tick: u32, now_s: f64, aim_pitch: f32) {
        let df = df.clamp(1, 8);
        let known = tick != gameplay_data::state::UNKNOWN_U32;
        let ticks = self
            .tick
            .filter(|_| known)
            .and_then(|was| tick.checked_sub(was))
            .filter(|t| *t <= 8)
            .map_or(df, u64::from);
        self.tick = known.then_some(tick);
        for _ in 0..df {
            self.push();
        }
        for _ in 0..ticks {
            self.turn();
        }
        if let Some(p) = self.pitch.as_mut() {
            let secs = p
                .at_s
                .map_or(df as f32 / 60.0, |at| (now_s - at) as f32)
                .clamp(0.004, 0.2);
            p.at_s = Some(now_s);
            let seen = aim_pitch.is_finite().then(|| aim_pitch.clamp(-1.0, 1.0));
            if ticks == 0 {
                p.waits(secs);
            }
            for k in 1..=ticks {
                p.frame(secs / ticks as f32, seen.filter(|_| k == ticks));
            }
        }
    }

    /// The line that stands joins those on their way
    fn push(&mut self) {
        if self.left == self.way.len() {
            self.way.rotate_left(1);
            self.left -= 1;
        }
        self.way[self.left] = self.said;
        self.left += 1;
    }

    /// The game takes the oldest: the degrees right the camera turned by it
    fn turn(&mut self) -> f32 {
        let line = if self.left > 0 { self.way[0] } else { 0.0 };
        self.way.rotate_left(1);
        self.left = self.left.saturating_sub(1);
        self.game.step(line)
    }

    /// A frame gone: the degrees right the camera turned in it
    fn frame(&mut self) -> f32 {
        self.push();
        self.turn()
    }

    /// Degrees right the lines on their way have still to turn the camera, with one more after them (`then`) or none, and the game's yaw
    /// after them all
    fn on_its_way(&self, then: Option<f32>) -> (f32, GameYaw) {
        let mut game = self.game;
        let turned = self.way[..self.left]
            .iter()
            .copied()
            .chain(then)
            .map(|d| game.step(d))
            .sum();
        (turned, game)
    }

    /// The line for a bearing, degrees right: what the lines on their way leave of it, at no more than `cap` degrees a frame along the way
    /// ([`YAW_REST`]) and at the fastest onto anything else
    fn line(&self, bearing: f32, cap: f32, then: Option<f32>) -> f32 {
        let (turned, game) = self.on_its_way(then);
        let rest = bearing - turned;
        if cap > YAW_REST {
            game.line_for(rest, yaw_most())
        } else {
            (YAW_GAIN * rest).clamp(-cap, cap)
        }
    }

    /// Nothing sent that has still to turn it
    fn quiet(&self) -> bool {
        self.said.abs() + self.way[..self.left].iter().map(|d| d.abs()).sum::<f32>() < 0.25
    }
}

/// Degrees right a frame a raw gyro line asks of the camera: its turn about the upright, whose share about the pad's own length a tilted pad has
/// ([`CameraLaw::upright`])
pub fn right_of(gyro: Option<[i32; 3]>) -> f32 {
    gyro.map_or(0.0, |g| {
        let (along, up) = (g[0] as f32 - GYRO_REST[0], g[2] as f32 - GYRO_REST[2]);
        -along.hypot(up).copysign(up) * GYRO_LSB * PLANT_YAW_PER_FRAME
    })
}

/// The deg/s a raw gyro line lowers the aim at
pub fn down_of(gyro: Option<[i32; 3]>) -> f32 {
    gyro.map_or(0.0, |g| (g[1] as f32 - GYRO_REST[1]) * GYRO_LSB)
}

/// What of an action the drive sent the planner's looks go by: whether ZR was held, and the turn its gyro asks of the camera
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sent {
    pub zr: bool,
    /// Degrees right a frame ([`right_of`])
    pub right: f32,
    /// The pitch it lowers the aim at, deg/s ([`down_of`])
    pub down: f32,
}

impl Sent {
    /// Of an action
    pub fn of(action: &Action) -> Self {
        Self {
            zr: action.buttons.contains(&"zr"),
            right: right_of(action.gyro),
            down: down_of(action.gyro),
        }
    }
}

/// How long the drive goes on by the last decision for want of a newer one, seconds
pub const AHEAD_FRESH_S: f64 = 12.0 / 60.0;

/// How much of a line's effect has shown this many seconds after it went out
fn answered(age: f32) -> f32 {
    let at = (age * 60.0).clamp(0.0, (PITCH_ANSWER.len() - 1) as f32);
    let k = (at as usize).min(PITCH_ANSWER.len() - 2);
    PITCH_ANSWER[k] + (at - k as f32) * (PITCH_ANSWER[k + 1] - PITCH_ANSWER[k])
}

impl CameraLaw {
    /// A law at rest, hearing every line that goes out or not ([`CameraLaw::hears`])
    pub fn hearing(hears: bool) -> Self {
        Self {
            hears,
            turning: true.then(Turning::default),
            ..Default::default()
        }
    }

    /// The game's camera at a present, `df` frames after the one before, brought there once under the line that went out last; `aim_pitch` as the
    /// present's row has it
    pub fn came(&mut self, df: u64, now_s: f64, aim_pitch: f32) -> Option<Turning> {
        let tick = self
            .tick
            .take()
            .unwrap_or(gameplay_data::state::UNKNOWN_U32);
        if let Some(t) = self.turning.as_mut()
            && self.came_s != Some(now_s)
        {
            t.came(df, tick, now_s, aim_pitch);
            self.came_s = Some(now_s);
        }
        self.turning
    }

    /// The player's own tick at the row that comes next ([`Turning::came`])
    pub fn at_tick(&mut self, tick: u32) {
        self.tick = Some(tick);
    }

    /// A line's turn made one about the upright: a pad whose nose is up turns about its length as
    /// well. Turned about its own upright alone its pitch goes into roll, a quarter turn of it
    /// whole, and the aim with it
    pub fn upright(&self, gyro: Option<[i32; 3]>) -> Option<[i32; 3]> {
        let Some(game) = self.turning.and_then(|t| t.pitch) else {
            return gyro;
        };
        gyro.map(|g| {
            let turn = -right_of(Some(g)) / (GYRO_LSB * PLANT_YAW_PER_FRAME);
            let (along, up) = game.lies().clamp(-45.0, 45.0).to_radians().sin_cos();
            [
                (GYRO_REST[0] + turn * along).round() as i32,
                g[1],
                (GYRO_REST[2] + turn * up).round() as i32,
            ]
        })
    }

    /// The line that goes at this present before the law's next has its turn, a present ahead ([`CameraLaw::ahead`]); none at the row's own
    fn line_between(&self) -> Option<f32> {
        self.ahead.then(|| {
            let said = self.turning.map_or(0.0, |t| t.said);
            let now_s = self.came_s.unwrap_or(0.0);
            self.pending
                .filter(|p| now_s - p.0 <= AHEAD_FRESH_S)
                .map_or(said, |p| p.2)
        })
    }

    /// The gyro `(pitch, yaw)` in deg/s for a bearing error in degrees (right) at no more than `cap` degrees a
    /// frame, `aim_pitch` now and the one wanted, at a time in seconds, `df` game frames after the last call
    pub fn turn(
        &mut self,
        bearing: f32,
        cap: f32,
        pitch_now: f32,
        pitch_wanted: f32,
        df: u64,
        now_s: f64,
    ) -> (f32, f32) {
        let dt = self
            .last_s
            .map_or(1.0 / 60.0, |t| (now_s - t) as f32)
            .clamp(0.002, 0.05);
        self.came(df, now_s, pitch_now);
        let between = self.line_between();
        if !self.ahead {
            self.stood_until(now_s);
        } else if self.last_s.is_none_or(|t| t < now_s) {
            // A present ahead: the line that goes at this one, unless it was heard, is its last while the drive still sends it, else the
            // last that went
            self.stood_until(now_s);
            let (pitch, right) = match self.pending.filter(|p| now_s - p.0 <= AHEAD_FRESH_S) {
                Some((_, pitch, right)) => (pitch, right),
                None => (
                    self.pitch_sent.last().map_or(0.0, |l| l.2),
                    self.sent.last().copied().unwrap_or(0.0),
                ),
            };
            self.push(right, pitch, dt, df, now_s);
        }
        let asked_cap = cap;
        let (gain, cap, counted) = yaw_law(cap, false);
        let on_its_way: f32 = self.sent.iter().rev().take(counted).sum();
        let right = self.turning.map_or_else(
            || (gain * (bearing - on_its_way)).clamp(-cap, cap),
            |t| t.line(bearing, asked_cap, between),
        );
        let angle = pitch_now.clamp(-1.0, 1.0).asin();
        let wanted = pitch_wanted.clamp(-PITCH_END, PITCH_END).asin();
        // What the lines sent have landed since the last call, and what they have still to do
        let (mut landed, mut still) = (0.0, 0.0);
        for (t, stood, g) in &self.pitch_sent {
            let age = (now_s - t) as f32;
            let effect = -g * PITCH_K * stood;
            landed += effect * (answered(age) - answered(age - dt));
            still += effect * (1.0 - answered(age));
        }
        // What the aim does beside the lines is the filter's relaxing, which says where the tilt is
        let relax = |off: f32| -PITCH_RELAX * ((angle + off) / PITCH_TILT).sin();
        let quiet = !self.hears
            || (pitch_now.abs() <= OFF_ENDS
                && self.pitch_sent.iter().all(|(t, _, g)| {
                    g.abs() <= OFF_QUIET_GYRO || answered((now_s - t) as f32) >= 1.0
                }));
        if let Some(tilt) = self.tilt.take() {
            // The game's own tilt: the offset by its word
            self.off = (PITCH_TILT * tilt - angle).clamp(-OFF_MOST, OFF_MOST);
        } else if let Some(last) = self.last_angle
            && quiet
            && landed.abs() <= PITCH_K * OFF_QUIET_GYRO * dt
        {
            let seen = (angle - last - landed) / dt;
            let per_off = PITCH_RELAX / PITCH_TILT;
            let by = (seen - relax(self.off)) / per_off;
            self.off = (self.off - by * (dt / OFF_FOLLOW_S).min(1.0)).clamp(-OFF_MOST, OFF_MOST);
        }
        self.last_angle = Some(angle);
        let drift = relax(self.off);
        // A present ahead, its line answers a present later
        let lag = PITCH_LAG_S + if self.ahead { dt } else { 0.0 };
        let error = wanted - (angle + still + drift * lag);
        let hold = drift / PITCH_K;
        let fast = self.fast;
        let close_s = if fast { PITCH_FAST_S } else { PITCH_CLOSE_S };
        self.fast = false;
        let close = -error / (PITCH_K * close_s);
        let mut pitch = (hold + close).clamp(-PITCH_CAP, PITCH_CAP);
        if let Some(game) = self.turning.and_then(|t| t.pitch) {
            let then = self
                .pending
                .filter(|p| self.ahead && now_s - p.0 <= AHEAD_FRESH_S)
                .map_or(0.0, |p| -p.1);
            pitch = -game.line(pitch_wanted, then);
        }
        self.lines += 1;
        if self.ahead {
            self.pending = Some((now_s, pitch, right));
        } else {
            self.push(right, pitch, dt, df, now_s);
            if let Some(t) = self.turning.as_mut() {
                t.say(right);
                t.say_pitch(pitch);
            }
        }
        let per_frame = if self.turning.is_some() {
            PLANT_YAW_PER_FRAME
        } else {
            yaw_per_frame(false)
        };
        (pitch, -right / per_frame)
    }

    /// The camera as it stands when the game takes a stick sent now: the row's, turned by the lines
    /// sent that it does not show, a present ahead by the line going at this one too
    /// ([`CameraLaw::ahead`])
    pub fn view_then(&self, view: &View) -> View {
        turned(view, self.turning())
    }

    /// Degrees right the lines sent have still to turn the camera when the game takes a stick sent now
    fn turning(&self) -> f32 {
        if let Some(t) = self.turning {
            return t.on_its_way(self.line_between()).0;
        }
        let shown: f32 = self.sent.iter().rev().take(PLANT_YAW_LAG).sum();
        let at_this: f32 = if self.ahead {
            self.pending
                .map_or_else(|| self.sent.last().copied().unwrap_or(0.0), |p| p.2)
        } else {
            0.0
        };
        shown + at_this
    }

    /// A present's line as it went out, whichever brain made it ([`CameraLaw::hears`]; the caller hears every line it sends): a line of
    /// its own at this present stays, unless another went in its place; else the line went at this present, and the aim is where the row
    /// has it
    pub fn heard(&mut self, gyro: Option<[i32; 3]>, aim_pitch: f32, df: u64, now_s: f64) {
        let (pitch, yaw) = gyro.map_or((0.0, 0.0), |g| {
            (
                (g[1] as f32 - GYRO_REST[1]) * GYRO_LSB,
                (g[2] as f32 - GYRO_REST[2]) * GYRO_LSB,
            )
        });
        self.came(df, now_s, aim_pitch);
        if let Some(t) = self.turning.as_mut() {
            t.say(right_of(gyro));
            t.say_pitch(pitch);
        }
        if self.last_s == Some(now_s) {
            if let Some(own) = self.pitch_sent.last_mut()
                && (own.2 - pitch).abs() > GYRO_LSB
            {
                own.2 = pitch;
                let n = (df.clamp(1, 8) as usize).min(self.sent.len());
                let k = self.sent.len() - n;
                for r in &mut self.sent[k..] {
                    *r = -yaw * yaw_per_frame(false);
                }
            }
            return;
        }
        let dt = self
            .last_s
            .map_or(1.0 / 60.0, |t| (now_s - t) as f32)
            .clamp(0.002, 0.05);
        self.stood_until(now_s);
        self.push(-yaw * yaw_per_frame(false), pitch, dt, df, now_s);
        self.last_angle = aim_pitch
            .is_finite()
            .then(|| aim_pitch.clamp(-1.0, 1.0).asin());
    }

    /// Hearing every line, the line before stood until this present: its effect is the gyro over that time, not over the gap before it,
    /// which a present after others' lines or a slow decision makes long
    fn stood_until(&mut self, now_s: f64) {
        if self.hears
            && let Some(last) = self.pitch_sent.last_mut()
        {
            last.1 = ((now_s - last.0) as f32).clamp(0.002, 0.05);
        }
    }

    /// Its offset, the filter's tilt less the aim's angle as it has it, for a test
    #[cfg(test)]
    pub(crate) fn off(&self) -> f32 {
        self.off
    }

    /// Nothing wanted: the pitch left to relax, no turn
    pub fn hold(&mut self, df: u64, now_s: f64, aim_pitch: f32) {
        self.came(df, now_s, aim_pitch);
        if let Some(t) = self.turning.as_mut() {
            t.say(0.0);
            t.say_pitch(0.0);
        }
        let dt = self
            .last_s
            .map_or(1.0 / 60.0, |t| (now_s - t) as f32)
            .clamp(0.002, 0.05);
        self.push(0.0, 0.0, dt, df, now_s);
    }

    /// A line goes out: it stands until the next, about as long as the last one did
    fn push(&mut self, right: f32, pitch: f32, stood: f32, df: u64, now_s: f64) {
        for _ in 0..df.clamp(1, 8) {
            self.sent.push(right);
        }
        if self.sent.len() > YAW_DELAY {
            self.sent.drain(..self.sent.len() - YAW_DELAY);
        }
        self.pitch_sent.push((now_s, stood, pitch));
        let last = PITCH_ANSWER.len() as f64 / 60.0;
        self.pitch_sent.retain(|(t, _, _)| now_s - t <= last);
        self.last_s = Some(now_s);
    }
}

/// Camera degrees a game frame per gyro deg/s of yaw in the game as the plant has it: the median
/// over steady lines of 20 to 150 deg/s, some 10% over what the law takes ([`YAW_PER_FRAME`])
pub const PLANT_YAW_PER_FRAME: f32 = 0.0508;
/// Frames between a yaw line's frame and the frame it turns the camera in, most of it
pub const PLANT_YAW_LAG: usize = 2;

/// A view turned round the upright by this many degrees right
fn turned(view: &View, right: f32) -> View {
    let (s, c) = (-right).to_radians().sin_cos();
    let mut out = *view;
    for r in &mut out.rotation {
        let (x, z) = (r[0], r[2]);
        r[0] = x * c + z * s;
        r[2] = -x * s + z * c;
    }
    out
}

/// The camera law and the game's camera together, a frame at a time, for a look ahead: where the
/// aim is after each frame of the law asking for a bearing and a pitch
#[derive(Clone, Copy, Debug)]
pub struct AimAhead {
    /// Degrees of the aim's heading, `atan2(x, z)`
    pub heading: f32,
    /// The aim's angle, `asin(aim_pitch)`
    pub angle: f32,
    tilt: f32,
    /// Degrees right the law asked of each recent frame, newest last
    sent: [f32; YAW_DELAY],
    /// The yaw lines in the game, deg/s, newest last
    yaw: [f32; PLANT_YAW_LAG + 1],
    /// The game's own yaw in place of the plain integrator
    turning: Option<Turning>,
    /// The pitch lines of the last frames, deg/s, newest last
    pitch: [f32; PITCH_ANSWER.len()],
}

impl AimAhead {
    /// The aim where a row has it, nothing on its way
    pub fn new(heading: f32, aim_pitch: f32) -> Self {
        let angle = if aim_pitch.is_finite() {
            aim_pitch.clamp(-1.0, 1.0).asin()
        } else {
            0.0
        };
        Self {
            heading: if heading.is_finite() { heading } else { 0.0 },
            angle,
            tilt: angle,
            sent: [0.0; YAW_DELAY],
            yaw: [0.0; PLANT_YAW_LAG + 1],
            turning: Some(Turning {
                pitch: Some(GamePitch::at(angle.sin())),
                ..Default::default()
            }),
            pitch: [0.0; PITCH_ANSWER.len()],
        }
    }

    /// From a row's aim: its flat direction and `aim_pitch`
    pub fn of_aim(aim: [f32; 3], aim_pitch: f32) -> Self {
        Self::new(aim[0].atan2(aim[2]).to_degrees(), aim_pitch)
    }

    /// The yaw lines still on their way, as a new observation would have them.
    pub(crate) fn pending_turn(&self) -> Option<Turning> {
        self.turning
    }

    /// The same with the lines on their way at the row, where they are known
    pub fn turning(mut self, turning: Option<Turning>) -> Self {
        if turning.is_some() {
            self.turning = turning;
        }
        self
    }

    /// `aim_pitch`
    pub fn aim_pitch(&self) -> f32 {
        self.angle.sin()
    }

    /// The aim's flat direction, `[x, 0, z]`
    pub fn aim(&self) -> [f32; 3] {
        let h = self.heading.to_radians();
        [h.sin(), 0.0, h.cos()]
    }

    /// Degrees right from the aim to a flat direction
    pub fn bearing_to(&self, dir: [f32; 2]) -> f32 {
        let to = dir[0].atan2(dir[1]).to_degrees();
        (self.heading - to + 540.0).rem_euclid(360.0) - 180.0
    }

    /// Whether the aim is on what it is asked for and nothing more is on its way: frames more change it by less than the law can see
    pub fn settled(&self, bearing: f32, wanted: f32) -> bool {
        bearing.abs() < 0.25
            && (self.angle - wanted.clamp(-PITCH_END, PITCH_END).asin()).abs()
                < if self.turning.is_some_and(|t| t.pitch.is_some()) {
                    0.01
                } else {
                    0.003
                }
            && self
                .turning
                .map_or_else(|| self.sent.iter().sum::<f32>().abs() < 0.25, |t| t.quiet())
    }

    /// One frame: the law asks for a bearing (degrees right, at no more than `cap` a frame) and an `aim_pitch`, and the game moves the aim
    pub fn frame(&mut self, bearing: f32, cap: f32, wanted: f32) {
        self.frame_by(bearing, cap, wanted, false);
    }

    /// [`AimAhead::frame`]
    fn frame_by(&mut self, bearing: f32, cap: f32, wanted: f32, fast: bool) {
        const DT: f32 = 1.0 / 60.0;
        let asked_cap = cap;
        let (gain, cap, counted) = yaw_law(cap, fast);
        let right = self.turning.as_ref().map_or_else(
            || {
                let on_its_way: f32 = self.sent[YAW_DELAY - counted..].iter().sum();
                (gain * (bearing - on_its_way)).clamp(-cap, cap)
            },
            |t| t.line(bearing, asked_cap, None),
        );
        let game = self.turning.as_mut().and_then(|t| t.pitch.as_mut());
        let by_game = game.is_some();
        if let Some(p) = game {
            p.said = p.line(wanted, 0.0);
            p.frame(1.0 / 60.0, None);
            self.angle = p.control.clamp(-1.0, 1.0).asin();
        }
        self.sent.rotate_left(1);
        self.sent[YAW_DELAY - 1] = right;
        // The game: the yaw line in force [`PLANT_YAW_LAG`] frames late, the pitch's lines answered by their age
        self.yaw.rotate_left(1);
        self.yaw[PLANT_YAW_LAG] = -right / yaw_per_frame(fast);
        if let Some(turning) = self.turning.as_mut() {
            turning.say(right);
            self.heading -= turning.frame();
        } else {
            self.heading += self.yaw[0] * PLANT_YAW_PER_FRAME;
        }
        if by_game {
            return;
        }
        let wanted = wanted.clamp(-PITCH_END, PITCH_END).asin();
        let n = self.pitch.len();
        // What the lines sent have still to do, the newest a frame old now: a line's answer by whole frames is [`PITCH_ANSWER`]'s own
        let still: f32 = self
            .pitch
            .iter()
            .enumerate()
            .map(|(i, g)| -g * PITCH_K * DT * (1.0 - PITCH_ANSWER[(n - i).min(n - 1)]))
            .sum();
        let drift = -PITCH_RELAX * (self.angle / PITCH_TILT).sin();
        let error = wanted - (self.angle + still + drift * PITCH_LAG_S);
        let line =
            (drift / PITCH_K - error / (PITCH_K * PITCH_CLOSE_S)).clamp(-PITCH_CAP, PITCH_CAP);
        self.pitch.rotate_left(1);
        self.pitch[n - 1] = line;
        let moved: f32 = self
            .pitch
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let age = n - 1 - i;
                let was = if age == 0 { 0.0 } else { PITCH_ANSWER[age - 1] };
                -g * PITCH_K * DT * (PITCH_ANSWER[age] - was)
            })
            .sum();
        let d = moved - PITCH_RELAX * (self.tilt / PITCH_TILT).sin() * DT;
        self.tilt += d;
        self.angle = (self.angle + d).clamp(-1.53, 1.53);
    }
}

/// The raw stick for a ground direction in the world and a push of 0 to 1, given the camera
pub fn stick_for(view: &View, dir: [f32; 2], push: f32) -> [i32; 2] {
    let f = view.forward_flat();
    let r = view.right_flat();
    let up = dir[0] * f[0] + dir[1] * f[1];
    let right = dir[0] * r[0] + dir[1] * r[1];
    let raw = |rest: f32, a: f32| (rest + (a * push).clamp(-1.0, 1.0) * STICK_FULL).round() as i32;
    [raw(STICK_REST[0], right), raw(STICK_REST[1], up)]
}

/// The stick at rest
pub fn stick_rest() -> [i32; 2] {
    [STICK_REST[0] as i32, STICK_REST[1] as i32]
}

#[cfg(test)]
mod plant;
#[cfg(test)]
pub(crate) use plant::Plant;

#[cfg(test)]
mod tests {
    use super::plant::heading_of;
    use super::*;

    /// A look's camera and a law with the game's yaw, whatever the switch
    fn game_aim() -> AimAhead {
        AimAhead::new(0.0, 0.0).turning(Some(Turning::default()))
    }

    #[test]
    fn the_games_yaw_turns_a_steady_line_whole_and_holds_a_reversal_back() {
        let mut g = GameYaw::default();
        let steady: Vec<f32> = (0..4).map(|_| g.step(10.0)).collect();
        assert!(steady.iter().all(|t| (t - 10.0).abs() < 1e-3), "{steady:?}");
        // The numbers of the model fitted to the rows
        let (mut total, mut came) = (0.0, Vec::new());
        for _ in 0..10 {
            total -= g.step(-19.0);
            came.push(total);
        }
        for (f, want) in [(0, 2.1), (5, 15.9), (9, 55.4)] {
            assert!((came[f] - want).abs() < 0.1, "{f}: {came:?}");
        }
    }

    /// The law on a game that answers so much of a line, from an `aim_pitch` to another: the frames
    /// to within 0.05 of it for good, and how far past
    fn pitch_goes(from: f32, to: f32, answers: f32) -> (usize, f32) {
        let mut game = GamePitch::at(from);
        let mut law = game;
        let (mut on, mut past) = (0, 0.0f32);
        for f in 1..=60 {
            let line = law.line(to, 0.0);
            law.said = line;
            game.said = line * answers;
            game.frame(1.0 / 60.0, None);
            law.frame(1.0 / 60.0, Some(game.control));
            let off = (game.control - to) * (to - from).signum();
            past = past.max(off);
            if off.abs() > 0.05 {
                on = f + 1;
            }
        }
        (on, past)
    }

    #[test]
    fn by_the_games_pitch_the_law_comes_onto_an_aim_and_not_past_it() {
        for (from, to) in [
            (0.0, -0.3),
            (-0.3, 0.2),
            (0.0, 0.6),
            (0.0, -0.9),
            (-0.95, -0.1),
            (0.7, -0.2),
        ] {
            for answers in [0.9, 1.0, 1.1] {
                let (on, past) = pitch_goes(from, to, answers);
                assert!(
                    on <= 19 && past < 0.06,
                    "{from} to {to} at {answers}: on it after {on}, past it by {past}"
                );
            }
        }
    }

    #[test]
    fn a_tilted_pad_turns_about_the_upright_and_keeps_its_pitch() {
        let mut law = CameraLaw::hearing(true);
        law.turning = Some(Turning {
            pitch: Some(GamePitch::at(pitch_at(20.0))),
            ..Default::default()
        });
        let line = gyro_raw(0.0, 300.0);
        let turned = law.upright(Some(line)).unwrap();
        assert!((right_of(Some(turned)) - right_of(Some(line))).abs() < 0.02);
        // The pad's up, forward, left and up in its own frame, through a quarter turn of it
        let (s, c) = 20.0f32.to_radians().sin_cos();
        let mut up = [s, 0.0, c];
        for _ in 0..18 {
            let w: [f32; 3] = core::array::from_fn(|k| {
                ((turned[k] as f32 - GYRO_REST[k]) * GYRO_LSB / 60.0).to_radians()
            });
            up = [
                up[0] - (w[1] * up[2] - w[2] * up[1]),
                up[1] - (w[2] * up[0] - w[0] * up[2]),
                up[2] - (w[0] * up[1] - w[1] * up[0]),
            ];
        }
        let pitch = up[0].atan2(up[2]).to_degrees();
        assert!(
            (pitch - 20.0).abs() < 0.3 && up[1].abs() < 0.01,
            "{pitch}, {up:?}"
        );
        // At flat a line is as it was
        law.turning = Some(Turning {
            pitch: Some(GamePitch::at(0.0)),
            ..Default::default()
        });
        assert_eq!(law.upright(Some(line)), Some(line));
    }

    #[test]
    fn the_tilt_is_kept_by_the_aims_own_steps() {
        let mut game = GamePitch::at(0.1);
        let mut seen = GamePitch::at(0.1);
        for f in 0..90 {
            // Lines the game answers a little more of than the law has them for
            seen.said = if f % 30 < 12 { 150.0 } else { -90.0 };
            game.said = 1.06 * seen.said;
            game.frame(1.0 / 60.0, None);
            seen.frame(1.0 / 60.0, Some(game.control));
            if game.control.abs() < 0.9 {
                assert!(
                    (seen.tilt - game.tilt).abs() < 1.5,
                    "{f}: {} of {} at {}",
                    seen.tilt,
                    game.tilt,
                    game.control
                );
            }
        }
        assert_eq!(tilt_at(pitch_at(12.0)).round(), 12.0);
        assert_eq!(tilt_at(pitch_at(-9.0)).round(), -9.0);
    }

    #[test]
    fn by_the_games_yaw_the_law_comes_onto_a_target_and_not_past_it() {
        for before in [0, 4, 8] {
            let mut a = game_aim();
            for _ in 0..before {
                a.frame(90.0, YAW_AIM, 0.0);
            }
            // 45 degrees left of where it is now
            let to = a.heading + 45.0;
            let (mut on, mut past) = (None, 0.0f32);
            for f in 1..=30 {
                a.frame(a.heading - to, YAW_AIM, 0.0);
                past = past.max(a.heading - to);
                if on.is_none() && (a.heading - to).abs() < 1.0 {
                    on = Some(f);
                }
            }
            assert!(
                (a.heading - to).abs() < 0.3,
                "{before}: {} of {to}",
                a.heading
            );
            assert!(past < 1.5, "{before}: past by {past}");
            let within = if before == 0 { 6 } else { 16 };
            assert!(
                on.is_some_and(|f| f <= within),
                "{before}: on it after {on:?}"
            );
        }
    }

    #[test]
    fn the_look_from_a_row_turns_as_the_hands_do_with_the_lines_on_their_way() {
        let mut plant = Plant::new(&view(), 0.0, 0.0);
        let mut law = CameraLaw::hearing(true);
        law.turning = Some(Turning::default());
        // Right for 6 frames, then left: a look made two frames into the reversal
        let start = plant.heading;
        let goal = |f: u32| if f < 6 { start - 60.0 } else { start + 40.0 };
        let mut ahead: Option<AimAhead> = None;
        for f in 0..24u32 {
            let t = f as f64 / 60.0;
            if f > 0 {
                law.came(1, t, 0.0);
            }
            if f == 8 {
                ahead = Some(AimAhead::new(plant.heading, 0.0).turning(law.turning));
            }
            if let Some(a) = ahead.as_ref() {
                assert!(
                    (a.heading - plant.heading).abs() < 0.3,
                    "{f}: {} against {}",
                    a.heading,
                    plant.heading
                );
            }
            let (pitch, yaw) = law.turn(plant.heading - goal(f), YAW_AIM, 0.0, 0.0, 1, t);
            plant.step(Some(gyro_raw(pitch, yaw)), 1, t + 1.0 / 60.0);
            if let Some(a) = ahead.as_mut() {
                a.frame(a.heading - goal(f), YAW_AIM, 0.0);
            }
        }
        assert!(
            (plant.heading - goal(23)).abs() < 1.0,
            "{} of {}",
            plant.heading,
            goal(23)
        );
    }

    #[test]
    fn the_aim_ahead_comes_round_onto_what_it_is_asked_for() {
        let mut a = AimAhead::new(0.0, 0.0);
        // A target 40 degrees right and up at 0.3: the heading goes down to -40, the pitch up
        let to = [-(40f32.to_radians().sin()), 40f32.to_radians().cos()];
        let mut within = None;
        for k in 0..60 {
            let b = a.bearing_to(to);
            a.frame(b, YAW_CAP, 0.3);
            if within.is_none()
                && a.bearing_to(to).abs() < 2.0
                && (a.aim_pitch() - 0.3).abs() < 0.03
            {
                within = Some(k);
            }
        }
        assert!((a.heading + 40.0).abs() < 1.0, "heading {}", a.heading);
        assert!(
            (a.aim_pitch() - 0.3).abs() < 0.02,
            "pitch {}",
            a.aim_pitch()
        );
        assert!(
            within.is_some_and(|k| (8..30).contains(&k)),
            "within {within:?}"
        );
    }

    #[test]
    fn a_view_turned_right_takes_the_stick_left() {
        let ahead = [0.0, 1.0];
        let v = turned(&view(), 30.0);
        // What was ahead is 30 degrees left of a camera turned 30 right
        let (s, c) = 30f32.to_radians().sin_cos();
        let f = v.forward_flat();
        let r = view().right_flat();
        assert!((f[0] * r[0] + f[1] * r[1] - s).abs() < 1e-5, "{f:?}");
        let stick = stick_for(&v, ahead, 1.0);
        let want = [
            STICK_REST[0] - s * STICK_FULL,
            STICK_REST[1] + c * STICK_FULL,
        ];
        assert!(
            (stick[0] as f32 - want[0]).abs() < 1.0 && (stick[1] as f32 - want[1]).abs() < 1.0,
            "{stick:?} against {want:?}"
        );
    }

    #[test]
    fn the_lines_no_row_shows_yet_turn_the_view_a_stick_is_made_for() {
        let mut law = CameraLaw::default();
        for k in 0..5 {
            law.turn(90.0, YAW_AIM, 0.0, 0.0, 1, 1.0 + f64::from(k) / 60.0);
        }
        let last: f32 = law.sent.iter().rev().take(PLANT_YAW_LAG).sum();
        assert!(last > 0.0 && (law.turning() - last).abs() < 1e-6);
    }

    fn view() -> View {
        // Looks along world +z, its right being world -x
        View {
            rotation: [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]],
            position: [0.0, 0.0, 0.0],
        }
    }

    #[test]
    fn the_stick_is_where_the_camera_looks() {
        assert_eq!(stick_for(&view(), [0.0, 1.0], 1.0), [2100, 3347]);
        assert_eq!(stick_for(&view(), [-1.0, 0.0], 1.0), [3600, 1847]);
        assert_eq!(stick_for(&view(), [0.0, -1.0], 0.5), [2100, 1097]);
    }

    #[test]
    fn a_target_to_the_right_turns_right_and_one_above_looks_up() {
        let mut law = CameraLaw::default();
        let (pitch, yaw) = law.turn(30.0, YAW_CAP, 0.0, 0.5, 1, 1.0);
        // A positive yaw turns left, a positive pitch looks down
        assert!(yaw < 0.0 && pitch < 0.0, "{yaw} {pitch}");
    }

    #[test]
    fn what_is_on_its_way_is_not_asked_for_again() {
        let mut law = CameraLaw::default();
        let (_, first) = law.turn(10.0, YAW_CAP, 0.0, 0.0, 1, 1.0);
        let (_, second) = law.turn(10.0, YAW_CAP, 0.0, 0.0, 1, 1.0 + 1.0 / 60.0);
        assert!(second.abs() < first.abs());
    }

    /// The game's pitch as measured (from level, the tilt in step with the aim), with a gain of its own and
    /// a bias on the gyro, its lag longer by some frames, against the law: `aim_pitch` at each frame
    fn pitch_run(start: f32, gain: f32, bias: f32, late: usize, wanted: f32, n: usize) -> Vec<f32> {
        let mut law = CameraLaw::default();
        let frame_s = 1.0 / 60.0;
        let mut angle = start.asin();
        let mut tilt = angle;
        let (mut lines, mut out) = (Vec::<f32>::new(), Vec::new());
        for f in 0..n {
            let t = f as f32 * frame_s;
            let (pitch, _) = law.turn(0.0, YAW_CAP, angle.sin(), wanted, 1, f64::from(t));
            lines.push(pitch);
            // Each line's effect shows as it was measured to
            let mut moved = 0.0;
            for (k, g) in lines.iter().enumerate() {
                let age = (f - k) as isize - late as isize;
                if age >= 0 {
                    let share =
                        answered(age as f32 * frame_s) - answered((age - 1) as f32 * frame_s);
                    moved += -(g + bias) * gain * PITCH_K * frame_s * share;
                }
            }
            let d = moved - PITCH_RELAX * (tilt / PITCH_TILT).sin() * frame_s;
            tilt += d;
            angle = (angle + d).clamp(-1.57, 1.57);
            out.push(angle.sin());
        }
        out
    }

    /// Frames for a step of `step` in `aim_pitch` from a held `start` to come within a degree of elevation and stay there, `fast` while it is
    /// past `past` degrees, and its overshoot in degrees, on the game's pitch with a gain of its own
    fn step_close(start: f32, step: f32, gain: f32, past: f32) -> (usize, f32) {
        let mut law = CameraLaw::default();
        let frame_s = 1.0 / 60.0;
        let mut angle = start.asin();
        let mut tilt = angle;
        let mut lines = Vec::<f32>::new();
        let (mut closed, mut most) = (None, 0.0f32);
        for f in 0..600 {
            let wanted = if f < 300 { start } else { start + step };
            let err = (angle.sin() - wanted) * crate::gun::ELEVATION_PER_PITCH;
            law.fast = err.abs() > past;
            let (pitch, _) = law.turn(
                0.0,
                YAW_CAP,
                angle.sin(),
                wanted,
                1,
                f64::from(f as f32 * frame_s),
            );
            lines.push(pitch);
            let mut moved = 0.0;
            for (k, g) in lines.iter().enumerate() {
                let age = (f - k) as f32 * frame_s;
                moved += -g * gain * PITCH_K * frame_s * (answered(age) - answered(age - frame_s));
            }
            let d = moved - PITCH_RELAX * (tilt / PITCH_TILT).sin() * frame_s;
            tilt += d;
            angle = (angle + d).clamp(-1.57, 1.57);
            if f >= 300 {
                let err = (angle.sin() - (start + step)) * crate::gun::ELEVATION_PER_PITCH;
                most = most.max(err * step.signum());
                closed = if err.abs() <= 1.0 {
                    closed.or(Some(f - 300))
                } else {
                    None
                };
            }
        }
        (closed.unwrap_or(usize::MAX), most)
    }

    #[test]
    fn a_pitch_past_the_target_closes_at_once_and_settles() {
        // 4 degrees of elevation up from -0.2, fast past 1 degree, against a quarter a line throughout
        let step = 4.0 / crate::gun::ELEVATION_PER_PITCH;
        for gain in [0.8, 1.0, 1.25] {
            let (slow, _) = step_close(-0.2, step, gain, f32::INFINITY);
            let (fast, most) = step_close(-0.2, step, gain, 1.0);
            assert!(fast + 3 <= slow, "{gain}: {fast} frames against {slow}");
            assert!(most < 1.0, "{gain}: overshoots by {most}");
        }
        assert!(step_close(-0.2, step, 1.0, 1.0).0 <= 11);
    }

    #[test]
    fn the_pitch_settles_without_swinging_whatever_its_gain_or_lag() {
        for (gain, bias, late) in [
            (1.0, 0.0, 0),
            (0.8, 0.0, 0),
            (1.25, 0.0, 0),
            (1.0, 0.0, 2),
            (1.0, 12.0, 0),
            (1.0, -12.0, 0),
        ] {
            let n = 240;
            let run = pitch_run(0.0, gain, bias, late, 0.4, n);
            let most = run.iter().cloned().fold(f32::MIN, f32::max);
            assert!(most < 0.5, "{gain} {bias} {late} overshoots to {most}");
            let end = run[n - 1];
            assert!(
                (end - 0.4).abs() < 0.03,
                "{gain} {bias} {late} ends at {end}"
            );
        }
    }

    #[test]
    fn from_low_down_it_does_not_shoot_past() {
        // The same gyro hardly moves `aim_pitch` down there: a law on it pushes hard and goes through level
        let run = pitch_run(-0.9, 1.0, 0.0, 0, -0.2, 90);
        let most = run.iter().cloned().fold(f32::MIN, f32::max);
        assert!(most < -0.1, "overshoots to {most}");
        assert!((run[89] + 0.2).abs() < 0.03, "ends at {}", run[89]);
    }

    #[test]
    fn nothing_past_the_end_of_the_range_is_asked_for() {
        // A wish past the end asks what a wish at the end does
        let mut far = CameraLaw::default();
        let mut end = CameraLaw::default();
        assert_eq!(
            far.turn(0.0, YAW_CAP, -0.2, -1.4, 1, 1.0).0,
            end.turn(0.0, YAW_CAP, -0.2, -PITCH_END, 1, 1.0).0
        );
    }

    #[test]
    fn the_plant_turns_left_on_a_positive_yaw_from_its_lag_on() {
        let mut plant = Plant::new(&view(), 0.0, 1.0);
        let frame = 1.0 / 60.0;
        let mut t = 1.0;
        let mut turned = Vec::new();
        for _ in 0..6 {
            t += frame;
            plant.step(Some(gyro_raw(0.0, 100.0)), 1, t);
            turned.push(heading_of(&plant.turn_view(&view())));
        }
        // Nothing for the lag's frames, then 100 deg/s a frame's worth each frame, to the left: the view now looks toward +x
        assert!(turned[PLANT_YAW_LAG - 1].abs() < 1e-3, "{turned:?}");
        let per = turned[5] - turned[4];
        assert!(
            (per - 100.0 * PLANT_YAW_PER_FRAME).abs() < 0.05,
            "{turned:?}"
        );
        let f = plant.turn_view(&view()).forward_flat();
        assert!(f[0] > 0.0, "{f:?}");
    }

    #[test]
    fn the_law_on_the_plant_comes_onto_a_bearing_and_a_pitch() {
        // A point 40 degrees right of the view, the aim wanted at 0.3 from level: the law's lines through the plant
        let mut law = CameraLaw::default();
        let start = view();
        let mut plant = Plant::new(&start, 0.0, 1.0);
        let want = heading_of(&start) - 40.0;
        let frame = 1.0 / 60.0;
        for f in 1..=90 {
            let t = 1.0 + f as f64 * frame;
            let now = heading_of(&plant.turn_view(&start));
            let bearing = now - want;
            let (gp, gy) = law.turn(bearing, YAW_AIM, plant.aim_pitch(), 0.3, 1, t);
            plant.step(Some(gyro_raw(gp, gy)), 1, t + frame);
        }
        let off = heading_of(&plant.turn_view(&start)) - want;
        assert!(off.abs() < 1.0, "{off}");
        assert!(
            (plant.aim_pitch() - 0.3).abs() < 0.03,
            "{}",
            plant.aim_pitch()
        );
    }

    /// A law holding the aim at 0.6 on the plant (its tilt on the aim), then 10 presents of other lines than its own, then the law again: what it makes of its offset, deaf to those lines or hearing them
    fn offset_after_others(hears: bool) -> (f32, f32) {
        let mut law = CameraLaw {
            hears,
            ..Default::default()
        };
        let mut plant = Plant::new(&view(), 0.6, 1.0);
        let frame = 1.0 / 60.0;
        let mut t = 1.0;
        for _ in 0..40 {
            t += frame;
            let (gp, _) = law.turn(0.0, YAW_REST, plant.aim_pitch(), 0.6, 1, t);
            if hears {
                law.heard(Some(gyro_raw(gp, 0.0)), plant.aim_pitch(), 1, t);
            }
            plant.step(Some(gyro_raw(gp, 0.0)), 1, t + frame);
        }
        let held = law.off();
        let others = [
            -59.6, -59.6, -59.6, -59.6, -59.6, -59.6, -59.6, -320.0, -320.0, -320.0,
        ];
        for g in others {
            t += frame;
            if hears {
                law.heard(Some(gyro_raw(g, 0.0)), plant.aim_pitch(), 1, t);
            }
            plant.step(Some(gyro_raw(g, 0.0)), 1, t + frame);
        }
        let mut worst = held;
        for _ in 0..20 {
            t += frame;
            let (gp, _) = law.turn(0.0, YAW_REST, plant.aim_pitch(), 0.6, 1, t);
            if hears {
                law.heard(Some(gyro_raw(gp, 0.0)), plant.aim_pitch(), 1, t);
            }
            plant.step(Some(gyro_raw(gp, 0.0)), 1, t + frame);
            if law.off().abs() > worst.abs() {
                worst = law.off();
            }
        }
        (held, worst)
    }

    #[test]
    fn a_law_that_hears_the_lines_another_brain_sent_does_not_take_their_answer_for_the_tilt() {
        // The plant's tilt stays on its aim: an offset is the law's mistake. Deaf, the aim's rise under the others' lines is the filter's
        // relaxing to it; hearing them, it knows what moved the aim
        let (held, deaf) = offset_after_others(false);
        assert!(held.abs() < 0.05, "{held}");
        assert!(deaf < -0.2, "{deaf}");
        let (held, heard) = offset_after_others(true);
        assert!(held.abs() < 0.05, "{held}");
        assert!(heard.abs() < 0.05, "{heard}");
    }

    #[test]
    fn a_line_heard_at_a_present_of_its_own_is_its_own_unless_another_went() {
        let mut law = CameraLaw {
            hears: true,
            ..Default::default()
        };
        let (gp, _) = law.turn(0.0, YAW_REST, 0.0, 0.3, 1, 1.0);
        law.heard(Some(gyro_raw(gp, 0.0)), 0.0, 1, 1.0);
        assert_eq!(law.pitch_sent.len(), 1);
        assert!((law.pitch_sent[0].2 - gp).abs() < 1e-6);
        // Another decision's line went in its place
        law.heard(Some(gyro_raw(25.0, 0.0)), 0.0, 1, 1.0);
        assert_eq!(law.pitch_sent.len(), 1);
        assert!((law.pitch_sent[0].2 - 25.0).abs() < GYRO_LSB);
        // A present it made no line at: the line that went, and the one before stood until it
        law.heard(Some(gyro_raw(-40.0, 0.0)), 0.05, 1, 1.0 + 2.0 / 60.0);
        assert_eq!(law.pitch_sent.len(), 2);
        assert!((law.pitch_sent[0].1 - 2.0 / 60.0).abs() < 1e-5);
        assert!((law.pitch_sent[1].2 + 40.0).abs() < GYRO_LSB);
    }

    #[test]
    fn a_line_is_what_the_replay_port_reads() {
        let a = Action {
            buttons: vec!["zr", "zl"],
            left_stick: Some([2100, 3347]),
            gyro: Some(gyro_raw(0.0, 0.0)),
        };
        assert_eq!(
            a.line(),
            "{\"mix\":true,\"buttons\":[\"zr\",\"zl\"],\"left_stick\":[2100,3347],\"gyro\":[21,-28,4]}\n"
        );
    }
}
