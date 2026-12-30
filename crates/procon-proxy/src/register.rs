//! Introducing this machine to a Switch 2 as a Pro Controller 2
//!
//! For some seconds the USB gadget is a Pro Controller 2 (see [`crate::pro2`])
//! that gives this machine's own Bluetooth address. The console pairs with it
//! as with any controller plugged into its dock and keeps the address, and
//! then it wakes when that address asks it to (see [`crate::bluetooth`]). Once
//! is enough, until the console forgets its controllers.
//!
//! Both interfaces are one FunctionFS function, answered here, so the console
//! sees them in a real controller's order and with its descriptors.

use crate::bluetooth::{Address, Hci};
use crate::pro2::{
    HID_DESCRIPTOR, INTERFACES, PRODUCT, Pairing, RELEASE, REPORT_DESCRIPTOR, VENDOR, device_info,
    idle_report,
};
use crate::waker::Waker;
use anyhow::{Context, Result};
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use usb_gadget::function::custom::Custom;
use usb_gadget::{Class, Config, Gadget, Id, Speed, Strings, default_udc, remove_all};

/// Longest wait for the console to pair; it takes a second or two
const LONGEST: Duration = Duration::from_secs(20);
/// How often a real controller reports
const REPORT_EVERY: Duration = Duration::from_millis(8);
/// How long to wait before trying an endpoint again that the console has not
/// enabled, or has shut down
const RETRY: Duration = Duration::from_millis(5);
/// How long to stay after the pairing, for what the console still asks
const STAY: Duration = Duration::from_secs(1);
/// Longest wait for a control request before looking whether to stop
const CONTROL_WAIT_MS: libc::c_int = 100;

/// FunctionFS: the descriptors' header (version 2), its flags for full-speed
/// descriptors, and for control requests to the device before and after it is
/// configured
const DESCRIPTORS_MAGIC: u32 = 3;
const DESCRIPTORS_FLAGS: u32 = 1 | 64 | 128;
/// FunctionFS: the strings' header
const STRINGS_MAGIC: u32 = 2;
/// FunctionFS: size of an event, and the type (at byte 8) that carries a
/// control request
const EVENT_SIZE: usize = 12;
const EVENT_SETUP: u8 = 4;

/// Pair with the console on the USB port, and have `waker` wake it from now on
pub fn register(waker: &Waker) -> Result<()> {
    let own = Hci::open()?.address()?;
    let console = pair(own, LONGEST)?
        .context("it did not pair: is it on this USB port, and awake for half a minute?")?;
    waker.remember(console)?;
    log::info!("Paired: {own} can wake the Switch {console}");
    Ok(())
}

/// Be a Pro Controller 2 until the console has paired with the Bluetooth
/// address `own`, but no longer than `longest`; the console's address, or
/// `None` if it did not pair. Takes the USB gadget from whatever had it and
/// leaves none
pub fn pair(own: Address, longest: Duration) -> Result<Option<Address>> {
    if let Err(e) = remove_all() {
        log::warn!("Failed to cleanup existing gadgets: {}", e);
    }

    let mut builder = Custom::builder();
    builder.ffs_no_init = true;
    let (mut function, handle) = builder.build();
    let mut config = Config::new("Pro Controller 2").with_function(handle);
    config.self_powered = true;
    let mut gadget = Gadget::new(
        Class::new(0xEF, 2, 1), // interfaces come in associations
        Id::new(VENDOR, PRODUCT),
        Strings::new("Nintendo", "Switch 2 Pro Controller", "00"),
    )
    .with_config(config);
    gadget.device_release = RELEASE;
    gadget.max_speed = Some(Speed::FullSpeed); // as the real one
    let gadget = gadget
        .register()
        .context("Failed to create the Pro Controller 2 gadget - are you root?")?;

    let folder = function.ffs_dir()?;
    let control = describe_function(&folder).context("FunctionFS refused the descriptors")?;
    // In the order of the descriptors
    let [hid_in, hid_out, bulk_out, bulk_in] = [1, 2, 3, 4].map(|n| open_endpoint(&folder, n));
    let (hid_in, hid_out, bulk_out, bulk_in) = (hid_in?, hid_out?, bulk_out?, bulk_in?);

    let udc = default_udc().context("No USB device controller found")?;
    gadget
        .bind(Some(&udc))
        .context("Failed to bind the Pro Controller 2 to the USB port")?;
    log::info!("The USB port is a Pro Controller 2 with the address {own}");

    let stop = AtomicBool::new(false);
    let (paired, console) = mpsc::channel();
    let console = thread::scope(|scope| {
        let stop = &stop;
        scope.spawn(move || answer_control(control, own, stop));
        scope.spawn(move || send_reports(hid_in, stop));
        // The console's rumble, which goes nowhere
        scope.spawn(move || receive(hid_out, stop, |_| {}));
        scope.spawn(move || answer_requests(bulk_out, bulk_in, own, stop, paired));

        let console = console.recv_timeout(longest).ok();
        if console.is_some() {
            thread::sleep(STAY);
        }
        // Taking the gadget off the port ends every transfer that still waits
        stop.store(true, Ordering::Relaxed);
        gadget.bind(None).map(|()| console)
    });
    gadget.remove()?;
    Ok(console?)
}

/// Write the function's descriptors, which creates its endpoints' files;
/// returns the file of its control requests
fn describe_function(folder: &Path) -> std::io::Result<File> {
    let mut control = File::options()
        .read(true)
        .write(true)
        .open(folder.join("ep0"))?;
    control.write_all(&with_length(
        DESCRIPTORS_MAGIC,
        &[
            &DESCRIPTORS_FLAGS.to_le_bytes()[..],
            &(INTERFACES.len() as u32).to_le_bytes(),
            &INTERFACES.concat(),
        ]
        .concat(),
    ))?;
    // No strings, in no languages
    control.write_all(&with_length(STRINGS_MAGIC, &[0; 8]))?;
    Ok(control)
}

/// A FunctionFS block: magic, whole length, content
fn with_length(magic: u32, content: &[u8]) -> Vec<u8> {
    let length = 8 + content.len() as u32;
    [&magic.to_le_bytes()[..], &length.to_le_bytes(), content].concat()
}

/// Open an endpoint; transfers on it wait for the console, but fail at once
/// while it has not enabled the function
fn open_endpoint(folder: &Path, number: u8) -> std::io::Result<File> {
    File::options()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(folder.join(format!("ep{number}")))
}

/// Hand everything the console sends to an endpoint to `take`
fn receive(mut endpoint: File, stop: &AtomicBool, mut take: impl FnMut(&[u8])) {
    let mut buffer = [0; 512];
    while !stop.load(Ordering::Relaxed) {
        match endpoint.read(&mut buffer) {
            Ok(size) => take(&buffer[..size]),
            Err(_) => thread::sleep(RETRY),
        }
    }
}

/// Answer the requests on the bulk interface, and say when the console has paired
fn answer_requests(
    from_console: File,
    mut to_console: File,
    own: Address,
    stop: &AtomicBool,
    paired: mpsc::Sender<Address>,
) {
    let mut pairing = Pairing::new(own);
    receive(from_console, stop, |request| {
        log::info!("Switch: {request:02x?}");
        let Some(answer) = pairing.answer(request) else {
            log::warn!("That is no request; not answered");
            return;
        };
        log::info!("    us: {answer:02x?}");
        if let Err(e) = to_console.write_all(&answer) {
            log::warn!("The Switch did not take the answer: {e}");
        } else if let Some(console) = pairing.finished() {
            let _ = paired.send(console);
        }
    });
}

/// Keep reporting a controller nobody touches
fn send_reports(mut hid: File, stop: &AtomicBool) {
    let mut counter = 0u8;
    while !stop.load(Ordering::Relaxed) {
        match hid.write_all(&idle_report(counter)) {
            Ok(()) => {
                counter = counter.wrapping_add(1);
                thread::sleep(REPORT_EVERY);
            }
            Err(_) => thread::sleep(RETRY),
        }
    }
}

/// Answer the control requests that the kernel leaves to the function
fn answer_control(mut control: File, own: Address, stop: &AtomicBool) {
    let mut event = [0; EVENT_SIZE];
    while !stop.load(Ordering::Relaxed) {
        let mut poll = libc::pollfd {
            fd: control.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: poll reads and writes only the one pollfd we pass
        if unsafe { libc::poll(&mut poll, 1, CONTROL_WAIT_MS) } != 1
            || !matches!(control.read(&mut event), Ok(EVENT_SIZE))
        {
            continue;
        }
        if event[8] != EVENT_SETUP {
            log::info!("USB event {}", event[8]);
            continue;
        }
        let [kind, request, value_low, value_high, _, _, l, h, ..] = event;
        let length = usize::from(u16::from_le_bytes([l, h]));
        let done = if kind & 0x80 != 0 {
            let answer = control_answer(kind, request, value_high, own);
            log::info!("Switch: control {:02x?}, us: {answer:02x?}", &event[..8]);
            match answer {
                Some(answer) => control.write(&answer[..answer.len().min(length)]),
                // The wrong direction refuses the request
                None => control.read(&mut []),
            }
        } else {
            // Nothing the console sets matters here; reading acknowledges it
            let mut data = vec![0; length];
            let read = control.read(&mut data);
            log::info!(
                "Switch: control {:02x?} {data:02x?}, value {value_high:02x}{value_low:02x}",
                &event[..8]
            );
            read
        };
        if let Err(e) = done {
            log::info!("That request ended with: {e}");
        }
    }
}

/// The data for a control request that asks for some; `None` refuses it
fn control_answer(kind: u8, request: u8, value_high: u8, own: Address) -> Option<Vec<u8>> {
    match (kind, request, value_high) {
        // To the device, the vendor's
        (0xC0, _, _) => device_info(request, own),
        // To the HID interface: its descriptors, and its report now
        (0x81, 0x06, 0x21) => Some(HID_DESCRIPTOR.to_vec()),
        (0x81, 0x06, 0x22) => Some(REPORT_DESCRIPTOR.to_vec()),
        (0xA1, 0x01, _) => Some(idle_report(0).to_vec()),
        _ => None,
    }
}
