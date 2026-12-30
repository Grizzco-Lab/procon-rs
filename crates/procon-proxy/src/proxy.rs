//! Forwarding between the Pro Controller and the Switch
//!
//! Input reports (controller → Switch: buttons, sticks, IMU) and output reports
//! (Switch → controller: rumble, LEDs, subcommands) run on separate threads. A
//! write to the controller blocks for about 9 ms, and the Switch sends rumble
//! all through a game, so in one loop every input report could wait for it.
//!
//! Each forwarded report's frame carries how long it spent in the proxy: from
//! reading it to the Switch taking it from the gadget ([`Frame::forward_us`]).

use crate::config::ProxyConfig;
use crate::device::ProController;
use crate::link::{Link, SETUP};
use crate::wake::RemoteWakeup;
use crate::waker::Waker;
use anyhow::{Result, bail};
use procon_core::dump::{Dumper, stamped};
use procon_core::replay::Replay;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::time::{Duration, Instant};

/// Least time between wakeup attempts while Home is held
const WAKE_RETRY: Duration = Duration::from_secs(1);
/// What keeps a controller the console has let go on USB, reporting: the
/// console's own handshake as it sets one up, ending with no more timeout. A
/// part of it is not always enough.
const STAY_ON_USB: [[u8; 2]; 5] = [
    [0x80, 0x01],
    [0x80, 0x02],
    [0x80, 0x03],
    [0x80, 0x02],
    [0x80, 0x04],
];
/// Time the controller gets to answer each of them
const ANSWER_TIME: Duration = Duration::from_millis(100);
/// Longest wait for the Switch to take a report; it polls every millisecond
const PICKUP_TIMEOUT_MS: i32 = 20;
/// Longest wait for an input report; the controller sends one every 8–16 ms
const READ_TIMEOUT_MS: i32 = 1000;

pub struct Proxy {
    controller: ProController,
    dumper: Box<dyn Dumper>,
    /// Actions from a replay client, applied to input reports while one is connected
    replay: Replay,
    /// Signals USB resume when Home is pressed while the Switch sleeps
    wakeup: Option<RemoteWakeup>,
    /// Wakes a registered Switch 2 over Bluetooth, on the same press
    waker: Waker,
    hidg_path: String,
    config: ProxyConfig,
}

impl Proxy {
    /// Initialize a new proxy with the given dumper and configuration
    pub fn new(
        dumper: Box<dyn Dumper>,
        replay: Replay,
        wakeup: Option<RemoteWakeup>,
        waker: Waker,
        hidg_path: &str,
        config: ProxyConfig,
    ) -> Result<Self> {
        log::info!("Initializing Proxy...");

        // Connect to Pro Controller
        let controller = ProController::connect()?;
        log::info!("Pro Controller connected");

        // Check if HID gadget device exists
        if !std::path::Path::new(hidg_path).exists() {
            bail!(
                "HID gadget device {} not found. Please configure HID gadget first.",
                hidg_path
            );
        }

        Ok(Proxy {
            controller,
            dumper,
            replay,
            wakeup,
            waker,
            hidg_path: hidg_path.to_string(),
            config,
        })
    }

    /// Forward output reports on their own thread, and input reports on this one
    pub fn start(&mut self) -> Result<()> {
        log::info!("Starting bidirectional proxy...");
        log::info!("Press Ctrl+C to stop");

        let hidg_path = self.hidg_path.clone();
        let retry = Duration::from_millis(self.config.hidg_retry_delay_ms);
        // Inherits this thread's real-time priority
        let link = self.waker.link.clone();
        std::thread::spawn(move || forward_output(&hidg_path, retry, &link));

        let mut input_buffer = [0u8; 64];
        let mut hidg: Option<File> = None;
        // Numbers every report read, so consumers can spot dropped frames
        let mut seq = 0u32;
        // The Switch stopped taking reports (asleep), and when we last tried waking it
        let mut host_idle = false;
        let mut last_wake: Option<Instant> = None;

        loop {
            let Some(gadget) = hidg.as_mut() else {
                match open_hidg(&self.hidg_path, true) {
                    Ok(file) => {
                        log::info!("HID gadget device opened for input");
                        hidg = Some(file);
                    }
                    Err(e) => {
                        log::warn!("Failed to open HID gadget device: {} - retrying...", e);
                        std::thread::sleep(retry);
                    }
                }
                continue;
            };

            let size = match self
                .controller
                .read_timeout(&mut input_buffer, READ_TIMEOUT_MS)
            {
                Ok(0) => continue,
                Ok(size) => size,
                Err(e) => {
                    log::error!("Failed to read from Pro Controller: {}", e);
                    self.controller.reconnect();
                    continue;
                }
            };
            let read_at = Instant::now();

            // Recordings see what the Switch sees
            self.replay.apply(&mut input_buffer[..size]);
            // Timestamp once here so every dumper sees the same frame
            let mut frame = stamped(seq, &input_buffer[..size]);
            seq = seq.wrapping_add(1);

            match gadget.write(&input_buffer[..size]) {
                Ok(_) => {
                    if host_idle {
                        log::info!("Switch is taking input again");
                        host_idle = false;
                    }
                    if let Some(waited) = wait_for_pickup(gadget, read_at) {
                        frame.forward_us = waited.as_micros().clamp(1, u16::MAX as u128) as u16;
                    }
                }
                // The Switch is not reading (asleep: the report waits, or the
                // endpoint is shut down): drop the report and keep the
                // device, which reopening would not change
                Err(e) if host_gone(&e) => {
                    if !host_idle {
                        log::info!("Switch stopped taking input (asleep?)");
                        host_idle = true;
                    }
                }
                Err(e) => {
                    log::warn!(
                        "Failed to write input to HID gadget: {} - reopening device...",
                        e
                    );
                    hidg = None;
                }
            }

            if home_held(&input_buffer[..size])
                && (host_idle || self.waker.link.asleep(read_at))
                && last_wake.is_none_or(|at| at.elapsed() >= WAKE_RETRY)
            {
                last_wake = Some(Instant::now());
                self.wake();
            }

            if let Err(e) = self.dumper.dump(&frame) {
                log::warn!("Failed to dump input data: {}", e);
            }
        }
    }

    /// Home was pressed while the Switch sleeps: wake it, a Switch 2 over
    /// Bluetooth, an original Switch perhaps over USB
    fn wake(&self) {
        self.waker.start();
        match self.wakeup.as_ref().map(RemoteWakeup::wake) {
            Some(Some(true)) => log::info!("Home pressed: the Switch resumed the bus"),
            Some(Some(false)) => {
                log::info!("Home pressed: signalled resume, the Switch did not answer")
            }
            Some(None) => {
                log::info!("Home pressed, but the bus is not suspended; cannot wake over USB")
            }
            None => {}
        }
    }
}

/// With no console on the gadget, read the controller and hand each report to
/// the dumper, until the process ends. Nothing is ever written to the
/// controller, so what the kernel's driver set up at the reset stays: full
/// reports with the IMU, and no USB timeout
pub fn stream_only(mut dumper: Box<dyn Dumper>, replay: Replay) -> Result<()> {
    let mut controller = ProController::wait();
    log::info!("Pro Controller connected");
    let mut buffer = [0u8; 64];
    let mut seq = 0u32;
    loop {
        let size = match controller.read_timeout(&mut buffer, READ_TIMEOUT_MS) {
            Ok(0) => continue,
            Ok(size) => size,
            Err(e) => {
                log::error!("Failed to read from Pro Controller: {}", e);
                controller.reconnect();
                continue;
            }
        };
        replay.apply(&mut buffer[..size]);
        let frame = stamped(seq, &buffer[..size]);
        seq = seq.wrapping_add(1);
        if let Err(e) = dumper.dump(&frame) {
            log::warn!("Failed to dump input data: {}", e);
        }
    }
}

/// Home is held in an input report. Only the full report and the answer to a
/// subcommand hold buttons; in the answer to a USB command (0x81) the
/// controller's address is in their place.
fn home_held(report: &[u8]) -> bool {
    matches!(report, [0x21 | 0x30, _, _, _, buttons, ..] if buttons & 0x10 != 0)
}

/// The Switch is not taking reports: the previous one still waits
/// (`EAGAIN`), or it shut the endpoint down while asleep (`ESHUTDOWN`)
fn host_gone(error: &std::io::Error) -> bool {
    error.kind() == ErrorKind::WouldBlock || error.raw_os_error() == Some(libc::ESHUTDOWN)
}

/// Open the HID gadget device, optionally non-blocking
fn open_hidg(path: &str, nonblocking: bool) -> std::io::Result<File> {
    let flags = if nonblocking { libc::O_NONBLOCK } else { 0 };
    File::options()
        .read(true)
        .write(true)
        .custom_flags(flags)
        .open(path)
}

/// Wait until the Switch has taken the report just written, and return the
/// time since it was read from the controller; `None` if it does not come
fn wait_for_pickup(gadget: &File, read_at: Instant) -> Option<Duration> {
    let mut poll = libc::pollfd {
        fd: gadget.as_raw_fd(),
        events: libc::POLLOUT,
        revents: 0,
    };
    // SAFETY: poll reads and writes only the one pollfd we pass
    let ready = unsafe { libc::poll(&mut poll, 1, PICKUP_TIMEOUT_MS) };
    (ready == 1 && poll.revents & libc::POLLOUT != 0).then(|| read_at.elapsed())
}

/// Wait until the Switch sends something, or `longest` is over; whether it did
fn wait_for_output(gadget: &File, longest: Duration) -> bool {
    let mut poll = libc::pollfd {
        fd: gadget.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: poll reads and writes only the one pollfd we pass
    unsafe { libc::poll(&mut poll, 1, longest.as_millis() as i32) != 0 }
}

/// Log what the Switch tells the controller, apart from rumble (0x10), which
/// never stops during a game: USB commands (0x80) and subcommands (0x01, id at
/// byte 10). Shows, for one, what it sends before going to sleep.
fn log_command(report: &[u8]) {
    match report {
        [0x80, command, ..] => log::info!("Switch -> controller: USB command 0x80 {command:02x}"),
        [0x01, rest @ ..] if rest.len() > 10 => log::info!(
            "Switch -> controller: subcommand {:02x} {:02x?}",
            rest[9],
            &rest[10..rest.len().min(16)]
        ),
        _ => {}
    }
}

/// Forward output reports from the Switch to the controller, with a gadget
/// handle and a controller handle of its own; never returns. A controller the
/// Switch lets go as it falls asleep is kept on USB, or it would send nothing
/// more and nobody would see Home pressed
fn forward_output(hidg_path: &str, retry: Duration, link: &Link) {
    let mut buffer = [0u8; 64];
    // Say once that the devices are missing, not on every retry
    let mut waiting = false;
    loop {
        let gadget = open_hidg(hidg_path, false);
        let controller = ProController::connect();
        let (Ok(mut gadget), Ok(mut controller)) = (gadget, controller) else {
            if !waiting {
                log::warn!("Output forwarding cannot open its devices - retrying...");
                waiting = true;
            }
            std::thread::sleep(retry);
            continue;
        };
        waiting = false;
        log::info!("Forwarding output reports to the controller");
        // The controller was told to stay on USB since the Switch last spoke
        let mut kept = false;
        loop {
            if let Some(since) = link.let_go(Instant::now())
                && !kept
                && !wait_for_output(&gadget, SETUP.saturating_sub(since))
            {
                log::info!("The Switch let the controller go (asleep?); keeping it on USB");
                kept = true;
                let mut told = Ok(0);
                for command in &STAY_ON_USB {
                    told = controller.write(command);
                    // Back already: its own setup follows
                    if told.is_err() || wait_for_output(&gadget, ANSWER_TIME) {
                        break;
                    }
                }
                if let Err(e) = told {
                    log::warn!("Failed to keep the controller on USB: {}", e);
                    break;
                }
            }
            // Blocks until the Switch sends something
            let size = match gadget.read(&mut buffer) {
                Ok(0) => continue,
                Ok(size) => size,
                // Asleep: nothing to read until the Switch is back
                Err(e) if host_gone(&e) => {
                    std::thread::sleep(retry);
                    continue;
                }
                Err(e) => {
                    log::warn!("Failed to read output from HID gadget: {}", e);
                    break;
                }
            };
            log_command(&buffer[..size]);
            if let Some(told) = link.heard(&buffer[..size], Instant::now()) {
                log::warn!("{told}");
            }
            kept = false;
            if let Err(e) = controller.write(&buffer[..size]) {
                log::warn!("Failed to write output to controller: {}", e);
                break;
            }
        }
        std::thread::sleep(retry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_read_only_where_buttons_are() {
        assert!(home_held(&[0x30, 0x01, 0x91, 0x00, 0x10, 0x00]));
        assert!(home_held(&[0x21, 0x01, 0x91, 0x00, 0x90, 0x00]));
        assert!(!home_held(&[0x30, 0x01, 0x91, 0x00, 0x80, 0x00]));
        // The answer to 0x80 01, with an address
        assert!(!home_held(&[0x81, 0x01, 0x00, 0x03, 0x55, 0x44, 0x33]));
        assert!(!home_held(&[0x30, 0x01]));
    }
}
