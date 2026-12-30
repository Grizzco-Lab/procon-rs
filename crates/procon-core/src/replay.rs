//! Replaying actions to the Switch instead of the physical controller
//!
//! An [`Action`] is one controller state as a JSON line:
//!
//! ```json
//! {"t_ms": 40, "buttons": ["zr", "a"], "left_stick": [2048, 3500], "right_stick": [1200, 2048], "gyro": [0, -300, 12]}
//! ```
//!
//! Every field is optional, and each one given replaces the controller's own
//! value: `buttons` lists the pressed buttons (names as in
//! [`BUTTONS`](gameplay_data::controller::BUTTONS)), sticks are raw 12-bit
//! `[x, y]` (center ≈ 2048), `gyro` and `accel` are raw IMU readings (0.07 °/s
//! and 1/4096 g per unit) for all three samples of a report. `t_ms` is when
//! the line plays, counted from the first line; the proxy ignores it.
//!
//! With `"mix": true` the line is combined with the controller instead, so a
//! person holding it can correct what the line plays, live:
//!
//! - **buttons**: pressed on either count (OR);
//! - **each stick**: the controller's while it is pushed further than
//!   [`STICK_DEADZONE`] from the centre, else the line's. The deadzone is
//!   measured from 2048 and so has to hold a stick at rest, which reads its
//!   calibrated centre, not 2048: a controller measured rests 70 to 205 raw
//!   units off it (its sessions of 2026-09-25/27), a thumb on it adds some,
//!   and past about 250 its readings are the stick on its way out;
//! - **the gyro**: the controller's while it turns faster than
//!   [`GYRO_DEADZONE_DPS`] in any of a report's three samples (all three are
//!   then its own), else the line's. The person's turn wins over the line's
//!   rather than adding to it: both raw readings carry the controller's rest
//!   bias (2 to 3 °/s on the one measured), which the Switch subtracts once, so a
//!   sum would drift; and a line that aims by what it sees (a policy) would
//!   turn twice as far as the two meant when both turn towards the same
//!   thing. Below the deadzone, hands holding the controller still, the
//!   line aims alone;
//! - **the accelerometer** stays the controller's.
//!
//! The proxy listens on its `[replay]` port for one client at a time; the
//! Studio's Replay panel is one, and a model can be another. While a client is
//! connected, the latest line it sent is applied to every input report on its
//! way to the Switch (and to what is recorded); when it disconnects, the
//! physical controller takes over again. The physical controller stays plugged
//! in either way: it answers the Switch's handshake.
//!
//! The line `{"wake": true}` is no action: it asks the proxy to wake a
//! sleeping console, and leaves the controller as it is; `{"wake": false}`
//! only asks whether it can. The proxy answers both with a line of the same
//! form, `true` if it can ([`ask_to_wake`]).

use crate::dump::{FRAME_SIZE, Frame};
use crate::recorder::CONTROLLER_FILE;
use anyhow::{Context, Result, bail};
use core::time::Duration;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

/// Standard input report: buttons, sticks and three IMU samples
const REPORT_FULL: u8 = 0x30;
/// Subcommand reply: buttons and sticks, no IMU
const REPORT_REPLY: u8 = 0x21;
/// Stick value at rest
const STICK_CENTER: i32 = 2048;
/// Offset of the first of three IMU samples in a full report
const IMU_OFFSET: usize = 13;
/// Bytes per IMU sample: accel x, y, z then gyro x, y, z, each i16 LE
const IMU_SAMPLE: usize = 12;
/// With `mix`, a controller's stick further than this from the centre (raw
/// units, under a quarter of the way out) is a person's and wins; see the
/// module docs
pub const STICK_DEADZONE: i32 = 300;
/// With `mix`, a controller turning faster than this (°/s) is turned by a
/// person and keeps its own gyro; see the module docs
pub const GYRO_DEADZONE_DPS: f64 = 10.0;
/// Degrees per second of a raw gyro unit
const GYRO_DPS_PER_LSB: f64 = 0.07;

/// Button names with their byte in the report and bit mask
const BUTTONS: [(&str, usize, u8); 22] = [
    ("y", 3, 0x01),
    ("x", 3, 0x02),
    ("b", 3, 0x04),
    ("a", 3, 0x08),
    ("sr_right", 3, 0x10),
    ("sl_right", 3, 0x20),
    ("r", 3, 0x40),
    ("zr", 3, 0x80),
    ("minus", 4, 0x01),
    ("plus", 4, 0x02),
    ("r_stick", 4, 0x04),
    ("l_stick", 4, 0x08),
    ("home", 4, 0x10),
    ("capture", 4, 0x20),
    ("down", 5, 0x01),
    ("up", 5, 0x02),
    ("right", 5, 0x04),
    ("left", 5, 0x08),
    ("sr_left", 5, 0x10),
    ("sl_left", 5, 0x20),
    ("l", 5, 0x40),
    ("zl", 5, 0x80),
];

/// One controller state to play; see the module docs for the format
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    /// When to play it, in milliseconds from the first line
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t_ms: Option<u64>,
    /// Names of the pressed buttons; all others are released
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buttons: Option<Vec<String>>,
    /// Raw 12-bit `[x, y]`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_stick: Option<[u16; 2]>,
    /// Raw 12-bit `[x, y]`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_stick: Option<[u16; 2]>,
    /// Raw gyro `[x, y, z]`, 0.07 °/s per unit
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gyro: Option<[i16; 3]>,
    /// Raw accelerometer `[x, y, z]`, 1/4096 g per unit
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accel: Option<[i16; 3]>,
    /// Combine with the controller instead of replacing it
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub mix: bool,
}

impl Action {
    /// Parse one JSON line, checking button names and stick ranges
    pub fn parse(line: &str) -> Result<Self> {
        let action: Action = serde_json::from_str(line)?;
        for name in action.buttons.iter().flatten() {
            if !BUTTONS.iter().any(|(n, _, _)| n == name) {
                bail!("unknown button {:?}", name);
            }
        }
        for [x, y] in [action.left_stick, action.right_stick]
            .into_iter()
            .flatten()
        {
            if x > 0xFFF || y > 0xFFF {
                bail!("stick values are 12-bit (0-4095), got [{}, {}]", x, y);
            }
        }
        Ok(action)
    }

    /// The state an input report carries, or `None` for other reports
    pub fn from_report(report: &[u8]) -> Option<Self> {
        if report.len() < 12 || !matches!(report[0], REPORT_FULL | REPORT_REPLY) {
            return None;
        }
        let buttons = BUTTONS
            .iter()
            .filter(|(_, byte, mask)| report[*byte] & mask != 0)
            .map(|(name, _, _)| name.to_string())
            .collect();
        let mut action = Action {
            buttons: Some(buttons),
            left_stick: Some(read_stick(&report[6..9])),
            right_stick: Some(read_stick(&report[9..12])),
            ..Default::default()
        };
        if report[0] == REPORT_FULL && report.len() >= IMU_OFFSET + 3 * IMU_SAMPLE {
            // Average the three samples into one reading per axis
            let mean = |axis: usize| {
                let sum: i32 = (0..3)
                    .map(|s| {
                        let at = IMU_OFFSET + s * IMU_SAMPLE + axis * 2;
                        i16::from_le_bytes([report[at], report[at + 1]]) as i32
                    })
                    .sum();
                (sum / 3) as i16
            };
            action.accel = Some([mean(0), mean(1), mean(2)]);
            action.gyro = Some([mean(3), mean(4), mean(5)]);
        }
        Some(action)
    }

    /// Write the given fields into an input report, or combine them with it
    /// when [`mix`](Self::mix) is set; other reports are left alone
    pub fn apply(&self, report: &mut [u8]) {
        if report.len() < 12 || !matches!(report[0], REPORT_FULL | REPORT_REPLY) {
            return;
        }
        if let Some(pressed) = &self.buttons {
            if !self.mix {
                report[3..6].fill(0);
            }
            for (name, byte, mask) in BUTTONS {
                if pressed.iter().any(|p| p == name) {
                    report[byte] |= mask;
                }
            }
        }
        for (stick, at) in [(self.left_stick, 6), (self.right_stick, 9)] {
            let Some(stick) = stick else { continue };
            if !self.mix || !stick_pushed(read_stick(&report[at..at + 3])) {
                write_stick(&mut report[at..at + 3], stick);
            }
        }
        if report[0] != REPORT_FULL || report.len() < IMU_OFFSET + 3 * IMU_SAMPLE {
            return;
        }
        let gyro_at = |sample: usize| IMU_OFFSET + sample * IMU_SAMPLE + 6;
        let turning = (0..3).any(|sample| {
            let at = gyro_at(sample);
            gyro_turning(read_axes(&report[at..at + 6]))
        });
        for sample in 0..3 {
            let at = IMU_OFFSET + sample * IMU_SAMPLE;
            if let Some(accel) = self.accel
                && !self.mix
            {
                write_axes(&mut report[at..at + 6], accel);
            }
            if let Some(gyro) = self.gyro
                && !(self.mix && turning)
            {
                write_axes(&mut report[gyro_at(sample)..gyro_at(sample) + 6], gyro);
            }
        }
    }
}

/// A stick (raw `[x, y]`) pushed further than [`STICK_DEADZONE`] from the
/// centre: by the mix's rule, a person's (see the module docs)
pub fn stick_pushed([x, y]: [u16; 2]) -> bool {
    let (dx, dy) = (x as i32 - STICK_CENTER, y as i32 - STICK_CENTER);
    dx * dx + dy * dy > STICK_DEADZONE * STICK_DEADZONE
}

/// A gyro reading (raw `[x, y, z]`) turning faster than
/// [`GYRO_DEADZONE_DPS`]: by the mix's rule, a person's (see the module
/// docs)
pub fn gyro_turning(gyro: [i16; 3]) -> bool {
    // Squared raw units, to compare without roots
    let deadzone = (GYRO_DEADZONE_DPS / GYRO_DPS_PER_LSB).powi(2);
    let speed: f64 = gyro.iter().map(|&v| f64::from(v).powi(2)).sum();
    speed > deadzone
}

/// Read a recorded `controller.bin`, a session folder holding one, or a
/// JSON-lines file of actions (`.jsonl`, every line with `t_ms`)
pub fn load(path: &Path) -> Result<Vec<Action>> {
    let file = if path.is_dir() {
        path.join(CONTROLLER_FILE)
    } else {
        path.to_path_buf()
    };
    let mut actions = Vec::new();
    if file.extension().is_some_and(|ext| ext == "jsonl") {
        let text = std::fs::read_to_string(&file)
            .with_context(|| format!("cannot read {}", file.display()))?;
        let mut last_ms = 0;
        for (number, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let action = Action::parse(line).with_context(|| format!("line {}", number + 1))?;
            let Some(t_ms) = action.t_ms else {
                bail!("line {}: every line needs t_ms", number + 1)
            };
            if t_ms < last_ms {
                bail!(
                    "line {}: t_ms goes back from {} to {}",
                    number + 1,
                    last_ms,
                    t_ms
                );
            }
            last_ms = t_ms;
            actions.push(action);
        }
    } else {
        let bytes =
            std::fs::read(&file).with_context(|| format!("cannot read {}", file.display()))?;
        let mut first_ms = None;
        for chunk in bytes.as_chunks::<FRAME_SIZE>().0 {
            let frame = Frame::parse(chunk);
            let Some(mut action) = Action::from_report(frame.payload()) else {
                continue;
            };
            let timestamp_ms = frame.timestamp_ms;
            let first = *first_ms.get_or_insert(timestamp_ms);
            action.t_ms = Some(timestamp_ms - first);
            actions.push(action);
        }
    }
    if actions.is_empty() {
        bail!("no actions in {}", file.display());
    }
    Ok(actions)
}

/// Read three i16 LE values
fn read_axes(bytes: &[u8]) -> [i16; 3] {
    core::array::from_fn(|i| i16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]))
}

/// Write three i16 LE values
fn write_axes(bytes: &mut [u8], axes: [i16; 3]) {
    for (i, value) in axes.iter().enumerate() {
        bytes[2 * i..2 * i + 2].copy_from_slice(&value.to_le_bytes());
    }
}

/// Unpack a 12-bit `[x, y]` pair from three report bytes
fn read_stick(bytes: &[u8]) -> [u16; 2] {
    let x = bytes[0] as u16 | ((bytes[1] as u16 & 0x0F) << 8);
    let y = (bytes[1] as u16 >> 4) | ((bytes[2] as u16) << 4);
    [x, y]
}

/// Pack a 12-bit `[x, y]` pair into three report bytes
fn write_stick(bytes: &mut [u8], [x, y]: [u16; 2]) {
    bytes[0] = x as u8;
    bytes[1] = ((x >> 8) as u8 & 0x0F) | ((y as u8 & 0x0F) << 4);
    bytes[2] = (y >> 4) as u8;
}

/// A line about waking the console, `{"wake": true}`: from a client it asks
/// for it, or with `false` only whether the proxy can; the answer says that
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wake {
    wake: bool,
}

impl Wake {
    /// The line's text, with its end
    fn line(wake: bool) -> String {
        let line = serde_json::to_string(&Wake { wake }).expect("a bool serializes");
        line + "\n"
    }
}

/// How long a proxy may take to answer about waking; one whose replay port
/// another client holds, or from before it could be asked, never does
const WAKE_ANSWER: Duration = Duration::from_secs(2);

/// Ask the proxy with the replay port `address` whether it can wake its
/// console, and with `wake` have it do so if it can
pub fn ask_to_wake(address: &str, wake: bool) -> Result<bool> {
    let mut stream = connect(address)?;
    stream.set_read_timeout(Some(WAKE_ANSWER))?;
    let mut answers = BufReader::new(stream.try_clone()?);
    let mut ask = |wake: bool| -> Result<bool> {
        stream.write_all(Wake::line(wake).as_bytes())?;
        let mut answer = String::new();
        answers
            .read_line(&mut answer)
            .context("the proxy did not answer: another client may hold its replay port")?;
        let answer: Wake = serde_json::from_str(&answer).context("no answer about waking")?;
        Ok(answer.wake)
    };
    // Asked first: a line nobody reads now would wake the console later
    Ok(ask(false)? && (!wake || ask(true)?))
}

/// Connect to a proxy's replay port
pub fn connect(address: &str) -> Result<TcpStream> {
    let socket = address
        .to_socket_addrs()?
        .next()
        .context("replay address did not resolve")?;
    let stream = TcpStream::connect_timeout(&socket, Duration::from_secs(3))
        .with_context(|| format!("cannot reach the proxy's replay port {address}"))?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// The action a connected replay client wants applied, shared with the proxy loop
#[derive(Clone, Default)]
pub struct Replay(Arc<Mutex<Option<Action>>>);

impl Replay {
    /// Accept replay clients on `port`, one at a time, in a background thread
    pub fn listen(port: u16) -> Result<Self> {
        Self::listen_waking(port, |_| false)
    }

    /// [`listen`](Self::listen), calling `wake` when a client asks for the
    /// console to be woken (`true`) or whether that is possible (`false`);
    /// it returns whether it is
    pub fn listen_waking(port: u16, wake: impl Fn(bool) -> bool + Send + 'static) -> Result<Self> {
        let listener = TcpListener::bind(("0.0.0.0", port))
            .with_context(|| format!("failed to listen for replay clients on port {}", port))?;
        log::info!("Waiting for replay clients on port {}", port);
        let replay = Replay::default();
        let shared = replay.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let peer = stream.peer_addr().ok();
                log::info!("Replay client {:?} took over the controller", peer);
                let _ = stream.set_nodelay(true);
                for line in BufReader::new(&stream).lines() {
                    let Ok(line) = line else { break };
                    if line.trim().is_empty() {
                        continue;
                    }
                    if let Ok(asked) = serde_json::from_str::<Wake>(&line) {
                        let answer = Wake::line(wake(asked.wake));
                        if (&stream).write_all(answer.as_bytes()).is_err() {
                            break;
                        }
                        continue;
                    }
                    match Action::parse(&line) {
                        Ok(action) => *shared.0.lock().unwrap() = Some(action),
                        Err(e) => log::warn!("Ignoring replay line {:?}: {}", line, e),
                    }
                }
                *shared.0.lock().unwrap() = None;
                log::info!("Replay client {:?} left; controller is back", peer);
            }
        });
        Ok(replay)
    }

    /// Apply the current action, if any, to an input report
    pub fn apply(&self, report: &mut [u8]) {
        if let Some(action) = self.0.lock().unwrap().as_ref() {
            action.apply(report);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_report() -> [u8; 64] {
        let mut report = [0u8; 64];
        report[0] = REPORT_FULL;
        report[3] = 0x80; // ZR
        write_stick(&mut report[6..9], [100, 4000]);
        write_stick(&mut report[9..12], [2048, 1]);
        for sample in 0..3 {
            let at = IMU_OFFSET + sample * IMU_SAMPLE;
            report[at + 6..at + 8].copy_from_slice(&(-300i16).to_le_bytes());
        }
        report
    }

    #[test]
    fn report_round_trips() {
        let report = full_report();
        let action = Action::from_report(&report).unwrap();
        assert_eq!(action.buttons.as_deref(), Some(&["zr".to_string()][..]));
        assert_eq!(action.left_stick, Some([100, 4000]));
        assert_eq!(action.right_stick, Some([2048, 1]));
        assert_eq!(action.gyro, Some([-300, 0, 0]));

        let mut replayed = [0u8; 64];
        replayed[0] = REPORT_FULL;
        action.apply(&mut replayed);
        assert_eq!(replayed, report);
    }

    #[test]
    fn missing_fields_keep_the_controller() {
        let mut report = full_report();
        Action::parse(r#"{"buttons": ["a", "zl"]}"#)
            .unwrap()
            .apply(&mut report);
        assert_eq!(report[3..6], [0x08, 0x00, 0x80]);
        assert_eq!(read_stick(&report[6..9]), [100, 4000]);
    }

    #[test]
    fn mix_combines_with_the_controller() {
        let mut report = full_report();
        // The controller holds ZR, both sticks far out, gyro -300 on x (21 °/s)
        let line = Action::parse(
            r#"{"mix": true, "buttons": ["a"], "left_stick": [2100, 2048], "right_stick": [0, 2048], "gyro": [10, 0, 0], "accel": [1, 2, 3]}"#,
        )
        .unwrap();
        line.apply(&mut report);
        assert_eq!(report[3], 0x88); // ZR and A
        // Pushed by a person: theirs, however far the line's goes
        assert_eq!(read_stick(&report[6..9]), [100, 4000]);
        assert_eq!(read_stick(&report[9..12]), [2048, 1]);
        // Turned by a person: theirs
        assert_eq!(read_axes(&report[IMU_OFFSET + 6..]), [-300, 0, 0]);
        assert_eq!(read_axes(&report[IMU_OFFSET..]), [0, 0, 0]); // accel untouched

        // A controller at rest, off 2048 as real sticks rest, the gyro
        // reading its bias: the line's sticks and turn
        let mut resting = [0u8; 64];
        resting[0] = REPORT_FULL;
        write_stick(&mut resting[6..9], [2068, 1876]);
        write_stick(&mut resting[9..12], [2230, 2200]);
        for sample in 0..3 {
            let at = IMU_OFFSET + sample * IMU_SAMPLE + 6;
            write_axes(&mut resting[at..at + 6], [21, -28, 4]);
        }
        line.apply(&mut resting);
        assert_eq!(resting[3], 0x08); // A
        assert_eq!(read_stick(&resting[6..9]), [2100, 2048]);
        assert_eq!(read_stick(&resting[9..12]), [0, 2048]);
        for sample in 0..3 {
            let at = IMU_OFFSET + sample * IMU_SAMPLE + 6;
            assert_eq!(read_axes(&resting[at..]), [10, 0, 0]);
        }
    }

    #[test]
    fn a_person_reaches_the_switch_unchanged() {
        // Whatever the line plays, a person's presses, sticks pushed past
        // the deadzone and turns faster than it come through as they are
        let line = Action::parse(
            r#"{"mix": true, "buttons": ["zr", "up"], "left_stick": [4000, 2048], "right_stick": [2048, 100], "gyro": [-2000, 900, 1500]}"#,
        )
        .unwrap();
        let person = |tick: i32| {
            let mut report = [0u8; 64];
            report[0] = REPORT_FULL;
            report[3] = 0x04 << (tick % 2); // B, then A
            report[5] = 0x80; // ZL
            write_stick(&mut report[6..9], [(2048 - 400 - tick) as u16, 2048]);
            write_stick(&mut report[9..12], [2048, (2048 + 1500 + tick) as u16]);
            for sample in 0..3 {
                let at = IMU_OFFSET + sample * IMU_SAMPLE;
                // 150 raw units: 10.5 °/s, just past the deadzone, in one sample
                let turn = if sample == 1 { 150 } else { 20 };
                write_axes(&mut report[at..at + 6], [0, -200, 4096]);
                write_axes(&mut report[at + 6..at + 12], [3, turn, -tick as i16]);
            }
            report
        };
        for tick in 0..8 {
            let before = person(tick);
            let mut mixed = before;
            line.apply(&mut mixed);
            // Every button of theirs, the line's added
            for byte in 3..6 {
                assert_eq!(mixed[byte] & before[byte], before[byte]);
            }
            assert_eq!(mixed[3..6], [before[3] | 0x80, 0, 0x80 | 0x02]);
            // Sticks, gyro and accelerometer: all theirs
            assert_eq!(
                mixed[6..IMU_OFFSET + 3 * IMU_SAMPLE],
                before[6..IMU_OFFSET + 3 * IMU_SAMPLE]
            );
        }
    }

    #[test]
    fn a_person_pushes_past_the_deadzones() {
        // At rest: the centre, and off it as real sticks rest
        for stick in [[2048, 2048], [2068, 1876], [2230, 2200], [2348, 2048]] {
            assert!(!stick_pushed(stick), "{stick:?}");
        }
        for stick in [[2349, 2048], [2048, 1700], [100, 4000]] {
            assert!(stick_pushed(stick), "{stick:?}");
        }
        // The rest bias, and just under 10 °/s; then just over it
        assert!(!gyro_turning([21, -28, 4]));
        assert!(!gyro_turning([142, 0, 0]));
        assert!(gyro_turning([143, 0, 0]));
        assert!(gyro_turning([0, -2000, 900]));
    }

    #[test]
    fn rejects_bad_lines() {
        assert!(Action::parse(r#"{"buttons": ["turbo"]}"#).is_err());
        assert!(Action::parse(r#"{"left_stick": [5000, 0]}"#).is_err());
        assert!(Action::parse(r#"{"rumble": true}"#).is_err());
    }

    /// A port nothing listens on
    fn free_port() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    }

    #[test]
    fn a_proxy_answers_about_waking() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        let (port, woken) = (free_port(), Arc::new(AtomicUsize::new(0)));
        let count = Arc::clone(&woken);
        let _replay = Replay::listen_waking(port, move |wake| {
            count.fetch_add(usize::from(wake), Ordering::Relaxed);
            true
        })
        .unwrap();
        let address = format!("127.0.0.1:{port}");
        assert!(ask_to_wake(&address, false).unwrap());
        assert_eq!(woken.load(Ordering::Relaxed), 0);
        assert!(ask_to_wake(&address, true).unwrap());
        assert_eq!(woken.load(Ordering::Relaxed), 1);

        // One that wakes nothing says so
        let port = free_port();
        let _replay = Replay::listen(port).unwrap();
        assert!(!ask_to_wake(&format!("127.0.0.1:{port}"), true).unwrap());

        // One from before it could be asked, or a held port: no answer
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = silent.local_addr().unwrap().to_string();
        assert!(ask_to_wake(&address, true).is_err());
        assert!(Action::parse(r#"{"wake": true}"#).is_err());
    }
}
