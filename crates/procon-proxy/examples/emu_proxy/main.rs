//! Stand-in for `procon-proxy` with an emulator as the console
//!
//! ```sh
//! cargo run -p procon-proxy --example emu_proxy [port] [--dsu-port N] [--gyro-rest X,Y,Z]
//!     [--person] [--person-from HOST:PORT] [--socket-pad HOST:PORT]
//! ```
//!
//! It speaks the Pi's link: frames on `port` (7331), replayed actions on the
//! next one, with `mix` as the proxy applies it, so recordings, the Replay
//! panel, the Predictor's online mode and takeovers go through it as they go
//! through the Pi. Its controller is virtual: a uinput gamepad
//! ([`uinput`], for buttons and sticks) and a DSU server ([`dsu`], for the
//! gyro and the accelerometer), which the emulator takes as a pad of the
//! host. What the replay client plays goes to those, and streams as frames.
//!
//! Nothing here knows the emulator or what runs in it.
//!
//! A person has no controller here unless one is brought: `--person-from`
//! reads a `procon-proxy`'s frame stream, the same one the lab reads, as the
//! controller in a person's hands, gyro included ([`person`]); with
//! `--person`, a client on the port after the replay port sends the same
//! JSON lines as the state of that controller. What a replay line mixes with
//! is that, as it is a real controller on the Pi, so a takeover reads as one.
//! A report of the stream goes on as it arrives and the ticks follow it, so
//! it waits for no tick, and frames keep their rate.
//!
//! The gyro reaches the emulator less its rest bias, as a console subtracts
//! the controller's calibration: `--gyro-rest` (raw units), by default the
//! recorded controller's ([`person::GYRO_REST`]), and with `--person-from`
//! what that controller reads while it lies still ([`person::GyroRest`]).
//! Frames keep the raw gyro, as the Pi's do.
//!
//! With `--socket-pad` the controller goes to an emulator's socket instead of
//! the two virtual devices ([`socket_pad`]), the same link to the same bot for
//! an emulator on another machine.

mod dsu;
mod person;
mod socket_pad;
mod uinput;

use core::time::Duration;
use procon_core::dump::{Dumper, stamped};
use procon_core::replay::{Action, Replay};
use procon_core::stream::FrameStreamer;
use std::time::Instant;

/// A wired Pro Controller reports every 8 ms
const REPORT_EVERY: Duration = Duration::from_millis(8);

/// How many times in a report's time the virtual controller takes what is
/// played. At once a report, a line waited up to 8 ms for its turn, and which
/// of the game's frames it reached, the second after it or the third, went by
/// chance: a client that counts on the one swings past its aim at the other.
/// An emulator also turns its pad by each motion reading for all the time
/// since the last one, so a line of a 60th of a second counted 16 ms or 24
const READINGS: u32 = 8;

/// Raw z of the accelerometer of a controller lying still: 1 g
const ACCEL_REST: i16 = 4096;

/// Where the controller goes
enum Output {
    /// The virtual devices of this machine
    Devices(uinput::Gamepad, dsu::Server),
    /// An emulator's socket
    Socket(socket_pad::Pad),
}

impl Output {
    fn update(&mut self, action: &Action, motion: dsu::Motion) -> anyhow::Result<()> {
        match self {
            Self::Devices(gamepad, server) => {
                gamepad.update(action)?;
                server.send(motion);
            }
            Self::Socket(pad) => pad.update(action, motion),
        }
        Ok(())
    }
}

fn main() -> anyhow::Result<()> {
    env_logger::builder()
        .filter_level(log::LevelFilter::Info)
        .init();
    let mut port = 7331u16;
    let mut dsu_port = dsu::DEFAULT_PORT;
    let mut person_port = false;
    let mut person_from = None;
    let mut socket_pad = None;
    let mut gyro_rest = person::GyroRest::new(person::GYRO_REST);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dsu-port" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--dsu-port takes a port"))?;
                dsu_port = value.parse()?;
            }
            "--gyro-rest" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--gyro-rest takes X,Y,Z"))?;
                gyro_rest = person::GyroRest::new(person::parse_axes(&value)?);
            }
            "--person" => person_port = true,
            "--socket-pad" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--socket-pad takes HOST:PORT"))?;
                socket_pad = Some(value.parse()?);
            }
            "--person-from" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--person-from takes HOST:PORT"))?;
                person_from = Some(person::Stream::follow(value));
            }
            _ => port = arg.parse()?,
        }
    }

    let mut output = match socket_pad {
        Some(address) => Output::Socket(socket_pad::Pad::new(address)),
        None => Output::Devices(uinput::Gamepad::create()?, dsu::Server::listen(dsu_port)?),
    };
    let mut streamer = FrameStreamer::listen(port)?;
    let replay = Replay::listen(port + 1)?;
    let person = if person_port {
        Some(Replay::listen(port + 2)?)
    } else {
        None
    };

    // A person's stream has its own pace
    let readings = if person_from.is_none() { READINGS } else { 1 };
    let mut next = Instant::now();
    for reading in 0u64.. {
        let tick = reading / u64::from(readings);
        let read = Instant::now();
        let mut report = rest_report(tick, gyro_rest.rest());
        if let Some(stream) = &person_from
            && let Some(hands) = stream.report()
        {
            hands.copy_onto(&mut report);
            gyro_rest.note(hands.gyro());
        }
        if let Some(person) = &person {
            person.apply(&mut report);
        }
        // Recordings see what the emulator sees
        replay.apply(&mut report);
        let mut frame = stamped(tick as u32, &report);
        let action = Action::from_report(&report).expect("a full report reads");
        output.update(
            &action,
            dsu::Motion::from_raw(
                action.accel.unwrap_or_default(),
                gyro_rest.without(action.gyro.unwrap_or_default()),
            ),
        )?;
        // The time to hand the report to the virtual devices, as the Pi's
        // counts until the Switch takes it; never 0, which means no reading
        frame.forward_us = read.elapsed().as_micros().clamp(1, u128::from(u16::MAX)) as u16;
        // Frames keep the report's pace
        if reading.is_multiple_of(u64::from(readings)) {
            streamer.dump(&frame)?;
        }

        next += REPORT_EVERY / readings;
        let now = Instant::now();
        if next <= now {
            next = now;
        } else if let Some(stream) = &person_from {
            if stream.wait_report(next - now) {
                next = Instant::now();
            }
        } else {
            std::thread::sleep(next - now);
        }
    }
    Ok(())
}

/// A 0x30 input report of a controller put down: nothing pressed, sticks at
/// their rest, flat and still, the gyro reading its rest
fn rest_report(tick: u64, gyro: [i16; 3]) -> [u8; 64] {
    let mut report = [0u8; 64];
    report[0] = 0x30;
    report[1] = tick as u8;
    report[2] = 0x91; // battery full and charging
    let [left, right] = uinput::STICK_REST;
    Action {
        left_stick: Some(left),
        right_stick: Some(right),
        accel: Some([0, 0, ACCEL_REST]),
        gyro: Some(gyro),
        ..Default::default()
    }
    .apply(&mut report);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use procon_core::replay::{gyro_turning, stick_pushed};

    #[test]
    fn at_rest_a_mixed_line_is_all_that_moves() {
        let mut report = rest_report(0, person::GYRO_REST);
        let action = Action::from_report(&report).unwrap();
        // The rest is under the mix's deadzones: nobody's holding it
        assert!(!stick_pushed(action.left_stick.unwrap()));
        assert!(!stick_pushed(action.right_stick.unwrap()));
        assert!(!gyro_turning(action.gyro.unwrap()));

        Action::parse(
            r#"{"mix": true, "buttons": ["zr"], "left_stick": [3600, 1847], "gyro": [10, 20, 30]}"#,
        )
        .unwrap()
        .apply(&mut report);
        let mixed = Action::from_report(&report).unwrap();
        assert_eq!(mixed.buttons.as_deref(), Some(&["zr".to_string()][..]));
        assert_eq!(mixed.left_stick, Some([3600, 1847]));
        assert_eq!(mixed.right_stick, Some(uinput::STICK_REST[1]));
        assert_eq!(mixed.gyro, Some([10, 20, 30]));
        assert_eq!(mixed.accel, Some([0, 0, ACCEL_REST]));
    }

    #[test]
    fn a_person_wins_a_mixed_line_as_on_the_pi() {
        // The person's stick and turn, and a line that plays the same axes
        let mut report = rest_report(0, person::GYRO_REST);
        Action::parse(r#"{"buttons": ["b"], "left_stick": [1000, 1847], "gyro": [500, 0, 0]}"#)
            .unwrap()
            .apply(&mut report);
        Action::parse(
            r#"{"mix": true, "buttons": ["zr"], "left_stick": [3600, 1847], "gyro": [10, 20, 30]}"#,
        )
        .unwrap()
        .apply(&mut report);
        let mixed = Action::from_report(&report).unwrap();
        assert_eq!(
            mixed.buttons.as_deref(),
            Some(&["b".to_string(), "zr".to_string()][..])
        );
        assert_eq!(mixed.left_stick, Some([1000, 1847]));
        assert_eq!(mixed.gyro, Some([500, 0, 0]));
    }
}
