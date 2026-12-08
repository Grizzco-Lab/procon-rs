//! From what a task wants to controller lines: the camera law and the stick. Nothing here knows why.
//!
//! Measured with clean gyro steps on the live game (2026-11-05, probes `gyro1`, `hold1x`, `yaw1x`; F):
//!
//! - **Yaw** is an integrator in game frames at any speed of the emulator: [`YAW_PER_FRAME`] camera
//!   degrees a frame per gyro deg/s, within 2 or 3 frames. A positive yaw turns left.
//! - **Pitch follows a tilt the emulator's filter keeps.** Ryubing's `MotionSensorFilter` is a Mahony filter
//!   whose accelerometer says "flat": the tilt moves with the gyro and relaxes by `sin(tilt)`, 0.9 of it a
//!   second. The aim moves as that tilt does, so with gyro `g` the aim's angle `theta = asin(aim_pitch)`
//!   goes `theta' = -K g - R sin(T / N)`, `T` being the tilt in the aim's angle ([`PITCH_K`], [`PITCH_RELAX`],
//!   [`PITCH_TILT`]; F: pulses from level, `pitch1`, 76 000 frames of jobs). To hold a pitch takes a steady
//!   gyro. Old laws that held by asking only for the error stood some degrees off for good.
//! - **The aim and the tilt part.** `T - theta` stays as it is until the aim meets the ends of its range, or
//!   a pulse takes it near them, each taking its rest point up to 0.25 from where it was (F: `pitch2`,
//!   `pitch3`). So what the aim does when nothing asks of it is measured ([`CameraLaw::off`]). A push against
//!   the end of the range winds the tilt: 30 frames of it at 320 deg/s and the aim comes back through level
//!   and on to the other end by itself (F), so [`PITCH_END`] is as far as the law ever asks.
//! - **`aim_pitch` is no measure to close an error in**: the same gyro moves it 4 times less at -0.95 than at
//!   level, so a law on it pushes hard from low down and shoots past (F: job 253, from -0.9 to 0.3 for a wanted
//!   -0.2). In `theta` the answer is the same at all heights.
//! - The pitch's answer to a line starts 5 frames after it goes out and is spread over the 10 after that
//!   ([`PITCH_ANSWER`]; F: at 1.0x).
//!
//! A person's controller on `--person-from` moves the zero of the gyro by its rest, which reads as a tilt too.

use crate::world::View;

/// Camera degrees a game frame per gyro deg/s of yaw (F: 0.0475 and 0.0457 at 1.0x, 0.042 at 2.5x)
pub const YAW_PER_FRAME: f32 = 0.046;
/// The share of the yaw error, after what is on its way, closed a frame
pub const YAW_GAIN: f32 = 0.30;
/// The fastest turn asked for, degrees a frame: for what is about to bite, for what the gun is to meet, and with
/// nothing to look at. The player's camera goes 0.95 degrees a frame on average and beyond 6.8 one frame in 100 (F)
pub const YAW_CAP: f32 = 14.0;
/// See [`YAW_CAP`]
pub const YAW_AIM: f32 = 9.0;
/// See [`YAW_CAP`]
pub const YAW_REST: f32 = 4.0;
/// Frames a yaw line takes to show in the camera
pub const YAW_DELAY: usize = 3;
/// How much the aim's angle moves per second per gyro deg/s (F: 7.5e-4 a frame at 1.0x, 7.1e-4 at level to
/// 9e-4 low down)
pub const PITCH_K: f32 = 0.045;
/// The most the filter's relaxing moves the aim's angle a second, at a tilt of a quarter turn (Ryubing's filter,
/// 0.9 a second, by [`PITCH_TILT`])
pub const PITCH_RELAX: f32 = 2.25;
/// The aim's angle per angle of the filter's tilt, about (F: 7e-4 a frame for a filter's 2.6e-4)
pub const PITCH_TILT: f32 = 2.5;
/// How much of a line's effect has shown by each 60th of a second after it goes out (F: 76 000 frames)
const PITCH_ANSWER: [f32; 16] = [
    0.0, 0.0, 0.0, 0.0, 0.0, 0.12, 0.28, 0.44, 0.6, 0.72, 0.82, 0.9, 0.96, 0.98, 1.0, 1.0,
];
/// Where the middle of that answer lies, seconds
const PITCH_LAG_S: f32 = 0.14;
/// Seconds the pitch's error, less what is on its way, is asked to close in
pub const PITCH_CLOSE_S: f32 = 0.067;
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
#[derive(Default)]
pub struct CameraLaw {
    /// Degrees right asked of each recent frame, newest last
    sent: Vec<f32>,
    /// Each recent pitch line: its time in seconds, how long it stood and gyro deg/s, newest last
    pitch_sent: Vec<(f64, f32, f32)>,
    /// The filter's tilt less the aim's angle
    off: f32,
    /// The aim's angle at the last line
    last_angle: Option<f32>,
    /// The last line's time
    last_s: Option<f64>,
}

/// How much of a line's effect has shown this many seconds after it went out
fn answered(age: f32) -> f32 {
    let at = (age * 60.0).clamp(0.0, (PITCH_ANSWER.len() - 1) as f32);
    let k = (at as usize).min(PITCH_ANSWER.len() - 2);
    PITCH_ANSWER[k] + (at - k as f32) * (PITCH_ANSWER[k + 1] - PITCH_ANSWER[k])
}

impl CameraLaw {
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
        let on_its_way: f32 = self.sent.iter().rev().take(YAW_DELAY).sum();
        let right = (YAW_GAIN * (bearing - on_its_way)).clamp(-cap, cap);
        let dt = self
            .last_s
            .map_or(1.0 / 60.0, |t| (now_s - t) as f32)
            .clamp(0.002, 0.05);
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
        if let Some(last) = self.last_angle
            && landed.abs() <= PITCH_K * OFF_QUIET_GYRO * dt
        {
            let seen = (angle - last - landed) / dt;
            let per_off = PITCH_RELAX / PITCH_TILT;
            let by = (seen - relax(self.off)) / per_off;
            self.off = (self.off - by * (dt / OFF_FOLLOW_S).min(1.0)).clamp(-OFF_MOST, OFF_MOST);
        }
        self.last_angle = Some(angle);
        let drift = relax(self.off);
        let lag = PITCH_LAG_S;
        let error = wanted - (angle + still + drift * lag);
        let hold = drift / PITCH_K;
        let close = -error / (PITCH_K * PITCH_CLOSE_S);
        let pitch = (hold + close).clamp(-PITCH_CAP, PITCH_CAP);
        self.push(right, pitch, dt, df, now_s);
        (pitch, -right / YAW_PER_FRAME)
    }

    /// Nothing wanted: the pitch left to relax, no turn
    pub fn hold(&mut self, df: u64, now_s: f64) {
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
mod tests {
    use super::*;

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
