//! Waking the console from the Studio
//!
//! A proxy registered with a Switch 2 can wake it over Bluetooth, and says so
//! when asked on its replay port ([`replay::ask_to_wake`]). [`Wake::watch`] asks
//! each proxy the link reaches, so the page offers the button only where it
//! does something.

use alloc::sync::Arc;
use anyhow::{Result, ensure};
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use procon_core::replay;
use procon_core::stream::{Address, LinkStats};
use std::thread;
use std::time::Instant;

/// How often to look whether the link reached another proxy
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// How long to leave a proxy alone that did not answer: one from before it
/// could be asked, or one whose replay port another client holds
const ASK_AGAIN: Duration = Duration::from_secs(60);

/// Whether the proxy of the Studio's input can wake its console, and its waking
pub struct Wake {
    link: Arc<LinkStats>,
    /// The replay port, which follows the Studio's input
    address: Address,
    can: AtomicBool,
}

impl Wake {
    pub fn new(link: Arc<LinkStats>, address: Address) -> Self {
        Self {
            link,
            address,
            can: AtomicBool::new(false),
        }
    }

    /// The proxy said it can wake its console
    pub fn can(&self) -> bool {
        self.can.load(Ordering::Relaxed)
    }

    /// Have the proxy send the signal
    pub fn wake(&self) -> Result<()> {
        ensure!(
            replay::ask_to_wake(&self.address.get(), true)?,
            "this proxy is registered with no console (procon-proxy --register)"
        );
        log::info!("The proxy sends the console the wake signal");
        Ok(())
    }

    /// Ask every proxy the link reaches, once it is reached, whether it can;
    /// for a thread of its own
    pub fn watch(&self) -> ! {
        // Which proxy answered, or when one did not
        let mut answered: Option<String> = None;
        let mut silent: Option<(String, Instant)> = None;
        loop {
            let address = self.address.get();
            if !self.link.connected.load(Ordering::Relaxed) {
                // It may come back as another version, or registered
                self.can.store(false, Ordering::Relaxed);
                (answered, silent) = (None, None);
            } else if answered.as_ref() != Some(&address)
                && !silent
                    .as_ref()
                    .is_some_and(|(asked, at)| *asked == address && at.elapsed() < ASK_AGAIN)
            {
                self.can.store(false, Ordering::Relaxed);
                match replay::ask_to_wake(&address, false) {
                    Ok(can) => {
                        self.can.store(can, Ordering::Relaxed);
                        answered = Some(address);
                    }
                    Err(e) => {
                        log::debug!("The proxy at {address} was asked about waking: {e:#}");
                        silent = Some((address, Instant::now()));
                    }
                }
            }
            thread::sleep(LOOK_EVERY);
        }
    }
}
