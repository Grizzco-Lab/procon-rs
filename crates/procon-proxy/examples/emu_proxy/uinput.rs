//! A virtual gamepad through `/dev/uinput`: what an emulator sees as a USB pad
//!
//! Every emulator takes its pads through SDL, which reads this as any evdev
//! pad. Its buttons are laid out by position, as on a Pro Controller: A on
//! the east, B on the south. The kernel removes the device when the file
//! closes, so it goes with this process however that ends.
//!
//! Only buttons of pads: nothing here can type or move a pointer on the
//! desktop.

use anyhow::{Context, Result};
use core::mem::{size_of, zeroed};
use procon_core::replay::Action;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;

/// The name the device shows, in `/proc/bus/input/devices` and in emulators
pub const NAME: &str = "Grizzco Lab virtual controller";

/// pid.codes's test id: this is no one's hardware
const VENDOR: u16 = 0x1209;
const PRODUCT: u16 = 0x0001;

/// Where the recorded Pro Controller's sticks rest, left then right, as raw
/// `[x, y]`: AgentZero's `stick_rest` (the left, 2100 and 1847, which its
/// policy sends to rest the stick) and the medians of the right in its
/// `actions.py`. A real console subtracts the controller's calibration; here
/// these read as the centre, so resting reaches the guest as resting. A
/// controller's rest wanders by up to about 100 raw from these (one measured
/// read 2049, 1922 and 2170, 2147 in October), which the input profile's
/// deadzone of 0.1 (150 raw) covers.
pub const STICK_REST: [[u16; 2]; 2] = [[2100, 1847], [2076, 2147]];

/// Raw distance from rest that reads as a stick all the way out: a real
/// console's calibration reaches its full value before the stick's stop
/// (about 1650 away), and a full push reads 1300 to 1650 (AgentZero's
/// `STICK_LENGTHS` decodes one to 1500)
pub const STICK_FULL: i32 = 1500;

/// The largest axis value, as SDL and the guest count one
const AXIS_MAX: i32 = 32767;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0;
const BUS_VIRTUAL: u16 = 0x06;

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_RX: u16 = 0x03;
const ABS_RY: u16 = 0x04;
/// Left stick x, y then right stick x, y
const AXES: [u16; 4] = [ABS_X, ABS_Y, ABS_RX, ABS_RY];

/// `(report's name, evdev code)` of each button a Pro Controller has
pub const BUTTONS: [(&str, u16); 18] = [
    ("b", 0x130),       // BTN_A, south
    ("a", 0x131),       // BTN_B, east
    ("y", 0x133),       // BTN_X, west to SDL as on an Xbox pad
    ("x", 0x134),       // BTN_Y, north to SDL
    ("capture", 0x135), // BTN_Z
    ("l", 0x136),       // BTN_TL
    ("r", 0x137),       // BTN_TR
    ("zl", 0x138),      // BTN_TL2
    ("zr", 0x139),      // BTN_TR2
    ("minus", 0x13a),   // BTN_SELECT
    ("plus", 0x13b),    // BTN_START
    ("home", 0x13c),    // BTN_MODE
    ("l_stick", 0x13d), // BTN_THUMBL
    ("r_stick", 0x13e), // BTN_THUMBR
    ("up", 0x220),      // BTN_DPAD_UP
    ("down", 0x221),    // BTN_DPAD_DOWN
    ("left", 0x222),    // BTN_DPAD_LEFT
    ("right", 0x223),   // BTN_DPAD_RIGHT
];

// The ioctls of `linux/uinput.h`
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_ABSBIT: libc::c_ulong = 0x4004_5567;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_ABS_SETUP: libc::c_ulong = 0x401c_5504;
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;

/// `struct uinput_setup`
#[repr(C)]
struct Setup {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
    name: [u8; 80],
    ff_effects_max: u32,
}

/// `struct uinput_abs_setup`
#[repr(C)]
struct AbsSetup {
    code: u16,
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

/// `struct input_event` on 64-bit Linux; the kernel fills in the time
#[repr(C)]
struct Event {
    time: libc::timeval,
    kind: u16,
    code: u16,
    value: i32,
}

// The kernel's layouts, by the `_IOW` sizes above and `linux/input.h`
const _: () = assert!(size_of::<Setup>() == 92);
const _: () = assert!(size_of::<AbsSetup>() == 28);
const _: () = assert!(size_of::<Event>() == 24);

/// One change for the device: an event's type, code and value
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Change(u16, u16, i32);

/// A raw stick reading as an axis value, from its rest to [`STICK_FULL`]
pub fn axis(raw: u16, rest: u16) -> i32 {
    ((i32::from(raw) - i32::from(rest)) * AXIS_MAX / STICK_FULL).clamp(-AXIS_MAX, AXIS_MAX)
}

/// The state of the device an [`Action`] asks for: each button of [`BUTTONS`]
/// and each of [`AXES`]; evdev's y counts down, a report's up. Sticks a line
/// does not name rest.
fn state_of(action: &Action) -> ([bool; BUTTONS.len()], [i32; AXES.len()]) {
    let pressed = action.buttons.as_deref().unwrap_or_default();
    let buttons = BUTTONS.map(|(name, _)| pressed.iter().any(|p| p == name));
    let [left, right] = STICK_REST;
    let l = action.left_stick.unwrap_or(left);
    let r = action.right_stick.unwrap_or(right);
    let axes = [
        axis(l[0], left[0]),
        -axis(l[1], left[1]),
        axis(r[0], right[0]),
        -axis(r[1], right[1]),
    ];
    (buttons, axes)
}

/// The changes from one state to another
fn changes(
    before: &([bool; BUTTONS.len()], [i32; AXES.len()]),
    now: &([bool; BUTTONS.len()], [i32; AXES.len()]),
) -> Vec<Change> {
    let mut list = Vec::new();
    for (i, (_, code)) in BUTTONS.iter().enumerate() {
        if before.0[i] != now.0[i] {
            list.push(Change(EV_KEY, *code, i32::from(now.0[i])));
        }
    }
    for (i, code) in AXES.iter().enumerate() {
        if before.1[i] != now.1[i] {
            list.push(Change(EV_ABS, *code, now.1[i]));
        }
    }
    list
}

/// The virtual device; dropping it removes it
pub struct Gamepad {
    file: File,
    state: ([bool; BUTTONS.len()], [i32; AXES.len()]),
}

impl Gamepad {
    /// Create the device. A user needs write access to `/dev/uinput`, by an
    /// ACL or the `input` group.
    pub fn create() -> Result<Self> {
        let file = OpenOptions::new()
            .write(true)
            .open("/dev/uinput")
            .context("cannot open /dev/uinput for writing (is an ACL or the input group set?)")?;
        let fd = file.as_raw_fd();
        let call = |request: libc::c_ulong, value: libc::c_ulong, what: &str| -> Result<()> {
            // SAFETY: these requests take an integer, not a pointer
            if unsafe { libc::ioctl(fd, request, value) } < 0 {
                return Err(std::io::Error::last_os_error()).context(what.to_string());
            }
            Ok(())
        };
        call(UI_SET_EVBIT, u64::from(EV_KEY), "UI_SET_EVBIT")?;
        for (_, code) in BUTTONS {
            call(UI_SET_KEYBIT, u64::from(code), "UI_SET_KEYBIT")?;
        }
        call(UI_SET_EVBIT, u64::from(EV_ABS), "UI_SET_EVBIT")?;
        for code in AXES {
            call(UI_SET_ABSBIT, u64::from(code), "UI_SET_ABSBIT")?;
            let setup = AbsSetup {
                code,
                value: 0,
                minimum: -AXIS_MAX,
                maximum: AXIS_MAX,
                fuzz: 0,
                flat: 0,
                resolution: 0,
            };
            // SAFETY: the request reads one `uinput_abs_setup`
            if unsafe { libc::ioctl(fd, UI_ABS_SETUP, &setup) } < 0 {
                return Err(std::io::Error::last_os_error()).context("UI_ABS_SETUP");
            }
        }
        let mut setup = Setup {
            bustype: BUS_VIRTUAL,
            vendor: VENDOR,
            product: PRODUCT,
            version: 1,
            name: [0; 80],
            ff_effects_max: 0,
        };
        setup.name[..NAME.len()].copy_from_slice(NAME.as_bytes());
        // SAFETY: the request reads one `uinput_setup`
        if unsafe { libc::ioctl(fd, UI_DEV_SETUP, &setup) } < 0 {
            return Err(std::io::Error::last_os_error()).context("UI_DEV_SETUP");
        }
        call(UI_DEV_CREATE, 0, "UI_DEV_CREATE")?;
        log::info!("Virtual controller {NAME:?} created");
        Ok(Self {
            file,
            state: ([false; BUTTONS.len()], [0; AXES.len()]),
        })
    }

    /// Bring the device to the state `action` asks for; an unchanged state
    /// sends nothing
    pub fn update(&mut self, action: &Action) -> Result<()> {
        let now = state_of(action);
        let list = changes(&self.state, &now);
        self.state = now;
        if list.is_empty() {
            return Ok(());
        }
        let mut bytes = Vec::with_capacity((list.len() + 1) * size_of::<Event>());
        for Change(kind, code, value) in list.into_iter().chain([Change(EV_SYN, SYN_REPORT, 0)]) {
            // SAFETY: an all-zero timeval is valid; the kernel stamps events
            let mut event: Event = unsafe { zeroed() };
            event.kind = kind;
            event.code = code;
            event.value = value;
            // SAFETY: `Event` is plain data of its own size, with no padding
            // the kernel reads
            bytes.extend_from_slice(unsafe {
                core::slice::from_raw_parts((&raw const event).cast(), size_of::<Event>())
            });
        }
        self.file.write_all(&bytes).context("writing to uinput")
    }
}

impl Drop for Gamepad {
    fn drop(&mut self) {
        // SAFETY: the request takes no argument
        unsafe { libc::ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY) };
        log::info!("Virtual controller removed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(json: &str) -> Action {
        Action::parse(json).unwrap()
    }

    fn code(name: &str) -> u16 {
        BUTTONS.iter().find(|(n, _)| *n == name).unwrap().1
    }

    #[test]
    fn rest_reads_as_the_centre() {
        let (buttons, axes) = state_of(&Action::default());
        assert_eq!(buttons, [false; BUTTONS.len()]);
        assert_eq!(axes, [0; 4]);
        // AgentZero's rest
        let rest = line(r#"{"left_stick": [2100, 1847], "right_stick": [2076, 2147]}"#);
        assert_eq!(state_of(&rest).1, [0; 4]);
    }

    #[test]
    fn sticks_scale_to_the_full_axis_and_y_flips() {
        let (_, axes) = state_of(&line(
            r#"{"left_stick": [3600, 3347], "right_stick": [576, 647]}"#,
        ));
        // Right and up on the left stick; left and down on the right one
        assert_eq!(axes, [AXIS_MAX, -AXIS_MAX, -AXIS_MAX, AXIS_MAX]);
        // Half way
        let (_, axes) = state_of(&line(r#"{"left_stick": [2850, 1847]}"#));
        assert_eq!(axes[0], AXIS_MAX / 2);
        // Past the stop stays at it
        let (_, axes) = state_of(&line(r#"{"left_stick": [4095, 0]}"#));
        assert_eq!(axes[0], AXIS_MAX);
        assert_eq!(axes[1], AXIS_MAX);
    }

    #[test]
    fn every_button_of_a_pro_controller_has_a_code_by_position() {
        for (name, _) in BUTTONS {
            let json = format!(r#"{{"buttons": ["{name}"]}}"#);
            let (buttons, _) = state_of(&line(&json));
            assert_eq!(buttons.iter().filter(|b| **b).count(), 1, "{name}");
        }
        // A on the east, B on the south, X on the north and Y on the west,
        // as a Pro Controller has them and SDL reads them
        assert_eq!(code("a"), 0x131);
        assert_eq!(code("b"), 0x130);
        assert_eq!(code("x"), 0x134);
        assert_eq!(code("y"), 0x133);
        // No code is used twice
        let mut codes: Vec<u16> = BUTTONS.iter().map(|(_, c)| *c).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), BUTTONS.len());
    }

    #[test]
    fn only_changes_are_sent() {
        let rest = state_of(&Action::default());
        assert!(changes(&rest, &rest).is_empty());

        let press = state_of(&line(r#"{"buttons": ["zr"], "left_stick": [3600, 1847]}"#));
        assert_eq!(
            changes(&rest, &press),
            [
                Change(EV_KEY, code("zr"), 1),
                Change(EV_ABS, ABS_X, AXIS_MAX)
            ]
        );
        assert_eq!(
            changes(&press, &rest),
            [Change(EV_KEY, code("zr"), 0), Change(EV_ABS, ABS_X, 0)]
        );
    }
}
