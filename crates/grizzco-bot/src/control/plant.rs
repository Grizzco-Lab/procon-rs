//! A stand-in for the game's camera, turned by the lines the law sends, so that a test can close
//! its loop.

use super::*;

/// The yaw as the game turns it, the pitch by the law's own model of it: each line's answer spread over the frames after it, the
/// filter's tilt relaxing
#[derive(Clone, Debug)]
pub(crate) struct Plant {
    /// Degrees of the camera's heading, `atan2(x, z)` of where it looks
    pub(crate) heading: f32,
    /// The aim's angle, `asin(aim_pitch)`
    angle: f32,
    /// The filter's tilt in the aim's angle
    tilt: f32,
    pub(super) turning: Turning,
    /// The pitch line in force each frame: the frame's time in seconds, how long it stood and gyro deg/s, newest last
    pitch: Vec<(f64, f32, f32)>,
    /// The time of the last frame stepped
    last_s: f64,
    /// How much of [`PITCH_K`] a pitch line moves the aim by: 1 as measured, less for a test of a game answering less
    gain: f32,
}

/// A view's heading in degrees, `atan2(x, z)` of where it looks
pub(super) fn heading_of(view: &View) -> f32 {
    let f = view.forward_flat();
    f[0].atan2(f[1]).to_degrees()
}

impl Plant {
    /// The camera where a row has it, nothing on its way
    pub(crate) fn new(view: &View, aim_pitch: f32, now_s: f64) -> Self {
        let angle = if aim_pitch.is_finite() {
            aim_pitch.clamp(-1.0, 1.0).asin()
        } else {
            0.0
        };
        Self {
            heading: heading_of(view),
            angle,
            tilt: angle,
            turning: Turning::default(),
            pitch: Vec::new(),
            last_s: now_s,
            gain: 1.0,
        }
    }

    /// The frames up to a row `df` frames on at `now_s`, under the raw gyro line sent after the row before (none: at rest)
    pub(crate) fn step(&mut self, gyro: Option<[i32; 3]>, df: u64, now_s: f64) {
        let (pitch_g, yaw_g) = gyro.map_or((0.0, 0.0), |g| {
            (
                (g[1] as f32 - GYRO_REST[1]) * GYRO_LSB,
                (g[2] as f32 - GYRO_REST[2]) * GYRO_LSB,
            )
        });
        let n = df.clamp(1, 60);
        let frame_s = ((now_s - self.last_s) / n as f64).clamp(0.002, 0.05);
        for k in 1..=n {
            let t = self.last_s + frame_s * k as f64;
            // A positive yaw turns left, which raises the heading
            self.turning.say(-yaw_g * PLANT_YAW_PER_FRAME);
            self.heading -= self.turning.frame();
            self.pitch.push((t, frame_s as f32, pitch_g));
            let mut moved = 0.0;
            for (sent, stood, g) in &self.pitch {
                let age = (t - sent) as f32;
                moved += -g
                    * PITCH_K
                    * self.gain
                    * stood
                    * (answered(age) - answered(age - frame_s as f32));
            }
            let d = moved - PITCH_RELAX * (self.tilt / PITCH_TILT).sin() * frame_s as f32;
            self.tilt += d;
            self.angle = (self.angle + d).clamp(-1.53, 1.53);
            let last = PITCH_ANSWER.len() as f64 / 60.0;
            self.pitch.retain(|(s, _, _)| t - s <= last);
        }
        self.last_s += frame_s * n as f64;
        self.last_s = self.last_s.max(now_s);
    }

    /// `aim_pitch` as the plant has it
    pub(crate) fn aim_pitch(&self) -> f32 {
        self.angle.sin()
    }

    /// A row's view turned round the upright to the plant's heading
    pub(crate) fn turn_view(&self, view: &View) -> View {
        turned(view, heading_of(view) - self.heading)
    }
}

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
