//! A controller for an emulator that takes it on a socket: the Windows build's `SocketPad`, which has
//! no uinput or DSU client to speak to. JSON lines, a line per report: `buttons` by name, `left` and
//! `right` from their rest to [`uinput::STICK_FULL`] as -1 to 1 with up positive, and motion as a DSU
//! packet counts it, `accel`, `gyro` and `t_us`. The emulator applies its deadzone and its motion
//! filter to them as it does to a pad and a DSU server's packets, and drops all of it after `ttl_ms`
//! without a line, so a link that goes down leaves nothing held.

use crate::dsu::Motion;
use crate::uinput::{self, STICK_REST};
use core::time::Duration;
use procon_core::replay::Action;
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::time::Instant;

/// The buttons it knows; a name it does not know ends its connection
const BUTTONS: [&str; 16] = [
    "a", "b", "x", "y", "l", "r", "zl", "zr", "plus", "minus", "up", "down", "left", "right",
    "l_stick", "r_stick",
];

/// How long what was sent holds without another line
const TTL_MS: u32 = 200;

/// How often a connection is tried while there is none
const RETRY: Duration = Duration::from_secs(1);

/// The socket and the clock of its motion
pub struct Pad {
    address: SocketAddr,
    stream: Option<TcpStream>,
    tried: Option<Instant>,
    started: Instant,
}

impl Pad {
    /// A pad that connects when it can
    pub fn new(address: SocketAddr) -> Self {
        Self {
            address,
            stream: None,
            tried: None,
            started: Instant::now(),
        }
    }

    /// Send what a report holds; a failure only loses the line and is tried again
    pub fn update(&mut self, action: &Action, motion: Motion) {
        if self.stream.is_none() && self.tried.is_none_or(|t| t.elapsed() >= RETRY) {
            self.tried = Some(Instant::now());
            self.stream = TcpStream::connect_timeout(&self.address, Duration::from_millis(100))
                .and_then(|s| {
                    s.set_nodelay(true)?;
                    s.set_write_timeout(Some(Duration::from_millis(50)))?;
                    Ok(s)
                })
                .inspect(|_| log::info!("Controller socket {} connected", self.address))
                .ok();
        }
        let Some(stream) = &mut self.stream else {
            return;
        };
        let t_us = self.started.elapsed().as_micros() as u64 + 1;
        if let Err(e) = stream.write_all(line(action, motion, t_us).as_bytes()) {
            log::warn!("Controller socket {}: {e}", self.address);
            self.stream = None;
        }
    }
}

/// A stick's raw reading from its rest, -1 to 1
fn stick(raw: Option<[u16; 2]>, rest: [u16; 2]) -> [f32; 2] {
    let [x, y] = raw.unwrap_or(rest);
    let unit = |raw, rest| uinput::axis(raw, rest) as f32 / 32767.0;
    [unit(x, rest[0]), unit(y, rest[1])]
}

/// The line of a report
fn line(action: &Action, motion: Motion, t_us: u64) -> String {
    let pressed = action.buttons.as_deref().unwrap_or_default();
    let names: Vec<String> = pressed
        .iter()
        .filter(|name| BUTTONS.contains(&name.as_str()))
        .map(|name| format!("\"{name}\""))
        .collect();
    let [left, right] = STICK_REST;
    let l = stick(action.left_stick, left);
    let r = stick(action.right_stick, right);
    let [ax, ay, az] = motion.accel;
    let [gx, gy, gz] = motion.gyro;
    format!(
        "{{\"buttons\":[{}],\"left\":[{},{}],\"right\":[{},{}],\"accel\":[{ax},{ay},{az}],\"gyro\":[{gx},{gy},{gz}],\"t_us\":{t_us},\"ttl_ms\":{TTL_MS}}}\n",
        names.join(","),
        l[0],
        l[1],
        r[0],
        r[1],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_what_the_pad_knows_with_up_positive() {
        let [left, right] = STICK_REST;
        let action = Action {
            buttons: Some(vec!["zr".into(), "home".into()]),
            left_stick: Some([
                left[0] - uinput::STICK_FULL as u16,
                left[1] + uinput::STICK_FULL as u16,
            ]),
            right_stick: Some(right),
            ..Default::default()
        };
        let line = line(&action, Motion::default(), 7);
        assert!(line.starts_with(r#"{"buttons":["zr"],"left":[-1,1],"right":[0,0],"#));
        assert!(line.ends_with("\"t_us\":7,\"ttl_ms\":200}\n"));
    }
}
