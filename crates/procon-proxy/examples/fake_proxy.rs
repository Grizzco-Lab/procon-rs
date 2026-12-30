//! Stand-in for `procon-proxy`: streams a synthetic controller like it does
//!
//! ```sh
//! cargo run -p procon-proxy --example fake_proxy [port] [--still | --bursts]
//! ```
//!
//! Then point `config.toml`'s `[proxy] address` at `localhost:7331` (or the given
//! port) and run `grizzco-lab`. No Pro Controller or USB gadget needed.
//!
//! Like the proxy, it takes replayed actions on the next port (7332, its
//! `replay_address`) and applies them to its reports. `--still` leaves the
//! synthetic controller at rest, as if put down, so what a replay client
//! (the Replay panel, AgentZero) sends is all that moves; otherwise its
//! sticks circle and its buttons take turns, as a person playing would.
//! `--bursts` does both: at rest, but for a second in every four
//! ([`BURST_EVERY`]) in which it plays, as a person taking over from a
//! replay client now and then would. Asked to wake its console, it says it
//! can and logs that it was asked.

use core::f64::consts::TAU;
use core::time::Duration;
use procon_core::dump::{Dumper, stamped};
use procon_core::replay::Replay;
use procon_core::stream::FrameStreamer;

/// (byte offset, bit mask) of every Pro Controller button in an input report
const BUTTONS: [(usize, u8); 18] = [
    (3, 0x08), // A
    (3, 0x04), // B
    (3, 0x02), // X
    (3, 0x01), // Y
    (5, 0x40), // L
    (3, 0x40), // R
    (5, 0x80), // ZL
    (3, 0x80), // ZR
    (5, 0x02), // Up
    (5, 0x04), // Right
    (5, 0x01), // Down
    (5, 0x08), // Left
    (4, 0x01), // Minus
    (4, 0x02), // Plus
    (4, 0x20), // Capture
    (4, 0x10), // Home
    (4, 0x08), // Left stick
    (4, 0x04), // Right stick
];

/// With `--bursts`, it plays for the first [`BURST_TICKS`] reports of
/// every [`BURST_EVERY`] (4 s at 8 ms a report) and rests the rest
const BURST_EVERY: u64 = 500;

/// One second of reports
const BURST_TICKS: u64 = 125;

fn main() -> anyhow::Result<()> {
    env_logger::builder()
        .filter_level(log::LevelFilter::Info)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let still = args.iter().any(|a| a == "--still");
    let bursts = args.iter().any(|a| a == "--bursts");
    let port: u16 = match args.iter().find(|a| !a.starts_with("--")) {
        Some(port) => port.parse()?,
        None => 7331,
    };

    let mut streamer = FrameStreamer::listen(port)?;
    let replay = Replay::listen_waking(port + 1, |wake| {
        if wake {
            log::info!("Asked to wake the console");
        }
        true
    })?;

    // A wired Pro Controller reports every 8 ms
    for tick in 0u64.. {
        let resting = still || (bursts && tick % BURST_EVERY >= BURST_TICKS);
        let mut report = if resting {
            still_report(tick)
        } else {
            fake_report(tick)
        };
        // Recordings see what the Switch sees
        replay.apply(&mut report);
        let mut frame = stamped(tick as u32, &report);
        // About what a real proxy adds before the Switch takes a report
        frame.forward_us = 400 + (tick % 7) as u16 * 90;
        streamer.dump(&frame)?;
        std::thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}

/// Build a 0x30 input report of a controller at rest: nothing pressed,
/// sticks a little off centre, the gyro's small bias and noise
fn still_report(tick: u64) -> [u8; 64] {
    let mut report = [0u8; 64];
    report[0] = 0x30;
    report[1] = tick as u8;
    report[2] = 0x91;
    let stick = |x: u16, y: u16| [x as u8, (x >> 8) as u8 | (y << 4) as u8, (y >> 4) as u8];
    report[6..9].copy_from_slice(&stick(2031, 2066));
    report[9..12].copy_from_slice(&stick(2059, 2040));
    for sample in 0..3 {
        let noise = ((tick * 3 + sample as u64) % 5) as f64 - 2.0;
        let imu = [0.0, -200.0, 4096.0, 19.0 + noise, -6.0 - noise, 4.0 + noise];
        for (i, value) in imu.iter().enumerate() {
            let offset = 13 + sample * 12 + i * 2;
            report[offset..offset + 2].copy_from_slice(&(*value as i16).to_le_bytes());
        }
    }
    report
}

/// Build a 0x30 input report: sticks circle, buttons take turns, gyro wobbles
fn fake_report(tick: u64) -> [u8; 64] {
    let t = tick as f64 * 0.008;
    let mut report = [0u8; 64];
    report[0] = 0x30;
    report[1] = tick as u8;
    report[2] = 0x91; // battery full and charging

    let (byte, mask) = BUTTONS[(tick / 60) as usize % BUTTONS.len()];
    report[byte] |= mask;

    let stick = |angle: f64, radius: f64| {
        let x = (2048.0 + radius * angle.cos()) as u16;
        let y = (2048.0 + radius * angle.sin()) as u16;
        [x as u8, (x >> 8) as u8 | (y << 4) as u8, (y >> 4) as u8]
    };
    report[6..9].copy_from_slice(&stick(t * TAU / 3.0, 1300.0));
    report[9..12].copy_from_slice(&stick(-t * TAU / 5.0, 900.0 * (t * 0.7).sin()));

    // Three IMU samples of accel xyz then gyro xyz, little-endian i16
    for sample in 0..3 {
        let t = t + sample as f64 * 0.005;
        let imu: [f64; 6] = [
            300.0 * (t * 1.1).sin(),
            -200.0,
            4096.0,
            450.0 * (t * 1.9).sin(),
            350.0 * (t * 1.3).cos(),
            200.0 * (t * 0.7).sin(),
        ];
        for (i, value) in imu.iter().enumerate() {
            let offset = 13 + sample * 12 + i * 2;
            report[offset..offset + 2].copy_from_slice(&(*value as i16).to_le_bytes());
        }
    }
    report
}
