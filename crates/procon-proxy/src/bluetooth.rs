//! Waking a sleeping Switch 2 over Bluetooth LE
//!
//! A sleeping Switch 2 keeps listening for one advertisement: Nintendo's
//! manufacturer data with a controller's product ID, a byte that means "wake"
//! and the console's own address, sent from the public address of a controller
//! the console has paired with. [`Hci::wake`] sends it from this machine's
//! adapter, whose address the console knows once [`crate::register`] has
//! introduced it as a Pro Controller 2.
//!
//! The commands go straight to the controller chip through a raw HCI socket
//! (as `hcitool cmd` does), beside whatever else the Bluetooth stack is doing;
//! that needs root.
//!
//! What the advertisement holds was worked out by
//! [switch2_controller_research](https://github.com/ndeadly/switch2_controller_research)
//! and [switch2-waker](https://github.com/amdydesign/switch2-waker).

use crate::pro2::PRODUCT;
use anyhow::{Context, Result, bail};
use core::fmt;
use core::str::FromStr;
use core::time::Duration;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};

/// `HCI_Read_BD_ADDR`
const READ_ADDRESS: u16 = 0x1009;
/// `HCI_LE_Set_Advertising_Parameters`
const ADVERTISING_PARAMETERS: u16 = 0x2006;
/// `HCI_LE_Set_Advertising_Data`
const ADVERTISING_DATA: u16 = 0x2008;
/// `HCI_LE_Set_Advertising_Enable`
const ADVERTISING_ENABLE: u16 = 0x200A;
/// Every 20 to 30 ms, connectable (`ADV_IND`), from the public address, on all
/// three channels, to anyone
const PARAMETERS: [u8; 15] = [0x20, 0, 0x30, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x07, 0];

/// First byte of an HCI packet: a command, an event
const PACKET_COMMAND: u8 = 0x01;
const PACKET_EVENT: u8 = 0x04;
/// The event that carries a command's answer
const EVENT_COMMAND_COMPLETE: u8 = 0x0E;
/// Answers come within milliseconds
const ANSWER_TIMEOUT: libc::timeval = libc::timeval {
    tv_sec: 1,
    tv_usec: 0,
};
/// Not in the `libc` crate for this socket family
const BTPROTO_HCI: libc::c_int = 1;
const SOL_HCI: libc::c_int = 0;
const HCI_FILTER: libc::c_int = 2;

/// A Bluetooth address in wire order (last byte first), as the console's and
/// the controllers' messages carry it; shown and read the usual way round
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address(pub [u8; 6]);

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [a, b, c, d, e, g] = self.0;
        write!(f, "{g:02X}:{e:02X}:{d:02X}:{c:02X}:{b:02X}:{a:02X}")
    }
}

impl FromStr for Address {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let bytes = text
            .trim()
            .split(':')
            .rev()
            .map(|hex| u8::from_str_radix(hex, 16))
            .collect::<Result<Vec<u8>, _>>();
        match bytes.map(<[u8; 6]>::try_from) {
            Ok(Ok(wire)) => Ok(Address(wire)),
            _ => bail!("not a Bluetooth address: {text:?}"),
        }
    }
}

/// The advertisement that wakes the console of this address
fn wake_advertisement(console: Address) -> [u8; 31] {
    let mut data = [0; 31];
    // Flags: discoverable, no classic Bluetooth
    data[..3].copy_from_slice(&[0x02, 0x01, 0x06]);
    // Manufacturer data, Nintendo (0x0553)
    data[3..7].copy_from_slice(&[0x1B, 0xFF, 0x53, 0x05]);
    data[7..12].copy_from_slice(&[0x01, 0x00, 0x03, 0x7E, 0x05]);
    data[12..14].copy_from_slice(&PRODUCT.to_le_bytes());
    // 0x81: wake (0 in a controller's other advertisements)
    data[14..17].copy_from_slice(&[0x00, 0x01, 0x81]);
    data[17..23].copy_from_slice(&console.0);
    data[23] = 0x0F;
    data
}

/// The first Bluetooth adapter, spoken to directly
pub struct Hci(File);

impl Hci {
    /// Open a raw HCI socket on `hci0`
    pub fn open() -> Result<Self> {
        #[repr(C)]
        struct SockaddrHci {
            family: libc::sa_family_t,
            device: u16,
            channel: u16,
        }
        #[repr(C)]
        struct Filter {
            packets: u32,
            events: [u32; 2],
            opcode: u16,
        }

        // SAFETY: a plain socket call; the result is checked before use
        let fd = unsafe {
            libc::socket(
                libc::AF_BLUETOOTH,
                libc::SOCK_RAW | libc::SOCK_CLOEXEC,
                BTPROTO_HCI,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error()).context("no Bluetooth socket");
        }
        // SAFETY: fd is a socket that was just opened and nothing else owns
        let socket = unsafe { File::from_raw_fd(fd) };
        let filter = Filter {
            packets: 1 << PACKET_EVENT,
            events: [1 << EVENT_COMMAND_COMPLETE, 0],
            opcode: 0,
        };
        set_option(&socket, SOL_HCI, HCI_FILTER, &filter)?;
        set_option(
            &socket,
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            &ANSWER_TIMEOUT,
        )?;
        let address = SockaddrHci {
            family: libc::AF_BLUETOOTH as libc::sa_family_t,
            device: 0,
            channel: 0,
        };
        // SAFETY: address is a sockaddr_hci and lives through the call
        let bound = unsafe {
            libc::bind(
                fd,
                (&raw const address).cast(),
                size_of::<SockaddrHci>() as libc::socklen_t,
            )
        };
        if bound < 0 {
            return Err(std::io::Error::last_os_error()).context("no Bluetooth adapter hci0");
        }
        Ok(Hci(socket))
    }

    /// The adapter's public address
    pub fn address(&mut self) -> Result<Address> {
        let answer = self.command(READ_ADDRESS, &[])?;
        let wire = answer.first_chunk().context("short answer")?;
        Ok(Address(*wire))
    }

    /// Advertise the wake signal for `console`, for `time`
    pub fn wake(&mut self, console: Address, time: Duration) -> Result<()> {
        // Parameters cannot change while something is being advertised; the
        // chip refuses to stop when nothing is, here and after a console's
        // connection has stopped it
        let _ = self.command(ADVERTISING_ENABLE, &[0]);
        self.command(ADVERTISING_PARAMETERS, &PARAMETERS)?;
        let mut data = vec![31];
        data.extend(wake_advertisement(console));
        self.command(ADVERTISING_DATA, &data)?;
        self.command(ADVERTISING_ENABLE, &[1])?;
        std::thread::sleep(time);
        let _ = self.command(ADVERTISING_ENABLE, &[0]);
        Ok(())
    }

    /// Send a command and return its answer without the leading status, which
    /// must be success
    fn command(&mut self, opcode: u16, parameters: &[u8]) -> Result<Vec<u8>> {
        let [low, high] = opcode.to_le_bytes();
        let mut packet = vec![PACKET_COMMAND, low, high, parameters.len() as u8];
        packet.extend(parameters);
        self.0
            .write_all(&packet)
            .with_context(|| format!("HCI command {opcode:#06x} not sent"))?;
        let mut event = [0; 260];
        loop {
            let size = self
                .0
                .read(&mut event)
                .with_context(|| format!("HCI command {opcode:#06x} not answered"))?;
            // Other programs' answers pass here too
            match &event[..size] {
                [_, _, _, _, l, h, status, answer @ ..] if [*l, *h] == [low, high] => {
                    if *status != 0 {
                        bail!("HCI command {opcode:#06x} failed with status {status:#04x}");
                    }
                    return Ok(answer.to_vec());
                }
                _ => {}
            }
        }
    }
}

/// `setsockopt` with a value of any plain type
fn set_option<T>(
    socket: &File,
    level: libc::c_int,
    name: libc::c_int,
    value: &T,
) -> std::io::Result<()> {
    // SAFETY: the kernel reads size_of::<T>() bytes of value, which outlives the call
    let result = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            level,
            name,
            (value as *const T).cast(),
            size_of::<T>() as libc::socklen_t,
        )
    };
    if result < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_read_as_they_are_shown() {
        let address: Address = "02:11:22:33:44:5a\n".parse().unwrap();
        assert_eq!(address.0, [0x5A, 0x44, 0x33, 0x22, 0x11, 0x02]);
        assert_eq!(address.to_string(), "02:11:22:33:44:5A");
        for wrong in [
            "",
            "02:11:22:33:44",
            "02:11:22:33:44:55:66",
            "02:11:22:33:44:xx",
        ] {
            assert!(wrong.parse::<Address>().is_err(), "{wrong:?}");
        }
    }

    /// Byte for byte what a Pro Controller 2 sends (its capture in
    /// switch2_controller_research), but for the made-up console
    #[test]
    fn the_wake_advertisement_is_a_pro_controller_2s() {
        let console = "02:11:22:33:44:55".parse().unwrap();
        assert_eq!(
            wake_advertisement(console),
            [
                0x02, 0x01, 0x06, 0x1B, 0xFF, 0x53, 0x05, 0x01, 0x00, 0x03, 0x7E, 0x05, 0x69, 0x20,
                0x00, 0x01, 0x81, 0x55, 0x44, 0x33, 0x22, 0x11, 0x02, 0x0F, 0, 0, 0, 0, 0, 0, 0,
            ]
        );
    }
}
