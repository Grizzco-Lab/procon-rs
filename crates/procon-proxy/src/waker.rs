//! Waking the console the proxy is registered with
//!
//! `procon-proxy --register` introduces this machine to a Switch 2 once (see
//! [`crate::register`]) and keeps the console's address next to the
//! configuration, in `<config>.console`. From then on the signal of
//! [`crate::bluetooth`] wakes it: with `procon-proxy --wake`, with Home on the
//! controller while the console sleeps, and with the line `{"wake": true}` on
//! the replay port.
//!
//! The signal is always sent in full, since nothing says for certain that the
//! console sleeps or has woken: its USB port may stay configured all along.
//! What the log tells is what was seen: the port before and after, and in a
//! running proxy whether the console set the controller up again.

use crate::bluetooth::{Address, Hci};
use crate::link::Link;
use anyhow::{Context, Result};
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use usb_gadget::default_udc;

/// How long to signal
const SIGNAL: Duration = Duration::from_secs(10);
/// How long after the signal the console may take to set the controller up
const ANSWER: Duration = Duration::from_secs(10);
/// How often to look whether it has
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// Wakes the registered console; its clones share one signal at a time
#[derive(Clone)]
pub struct Waker {
    file: PathBuf,
    signalling: Arc<AtomicBool>,
    /// What the console was heard to say, in a running proxy
    pub link: Link,
}

impl Waker {
    /// The waker of the proxy with this configuration file
    pub fn new(config: &str) -> Self {
        Waker {
            file: format!("{config}.console").into(),
            signalling: Arc::default(),
            link: Link::default(),
        }
    }

    /// Keep the address of the console to wake
    pub fn remember(&self, console: Address) -> Result<()> {
        std::fs::write(&self.file, format!("{console}\n"))
            .with_context(|| format!("cannot write {}", self.file.display()))
    }

    /// Send the signal, whatever the console seems to be doing
    pub fn wake(&self) -> Result<()> {
        let console: Address = std::fs::read_to_string(&self.file)
            .with_context(|| {
                format!(
                    "no console registered (procon-proxy --register) in {}",
                    self.file.display()
                )
            })?
            .parse()?;
        log::info!("Sending the Switch the wake signal for {SIGNAL:?}");
        let before = usb_port();
        Hci::open()?.wake(console, SIGNAL)?;
        log::info!(
            "Wake signal sent; the USB port was {before} and is {}",
            usb_port()
        );
        Ok(())
    }

    /// A client of the replay port asks for the signal, or only whether it can
    /// be sent; returns whether it can
    pub fn asked(&self, wake: bool) -> bool {
        let can = self.file.exists();
        if wake && can {
            self.start();
        }
        can
    }

    /// [`wake`](Self::wake) on a thread of its own, unless one is at it, and
    /// tell whether the console answered
    pub fn start(&self) {
        if self.signalling.swap(true, Ordering::Relaxed) {
            return;
        }
        let waker = self.clone();
        std::thread::spawn(move || {
            let start = Instant::now();
            match waker.wake() {
                Ok(()) => waker.tell_answer(start),
                Err(e) => log::warn!("Cannot send the wake signal: {e:#}"),
            }
            waker.signalling.store(false, Ordering::Relaxed);
        });
    }

    /// Log whether the console has set the controller up since the signal began
    fn tell_answer(&self, start: Instant) {
        while !self.link.set_up_since(start) {
            if start.elapsed() > SIGNAL + ANSWER {
                log::info!("The Switch has not set the controller up since the wake signal");
                return;
            }
            std::thread::sleep(LOOK_EVERY);
        }
        log::info!("The Switch set the controller up after the wake signal began: it is awake");
    }
}

/// The state of the USB port towards the console, for the log
fn usb_port() -> String {
    match default_udc().and_then(|port| port.state()) {
        Ok(state) => state.to_string(),
        Err(e) => format!("unknown ({e})"),
    }
}
