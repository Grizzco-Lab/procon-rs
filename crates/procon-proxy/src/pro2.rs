//! What a Pro Controller 2 is on USB: its descriptors and its answers
//!
//! The Switch 2 talks to its own controllers through a vendor bulk interface
//! beside the HID one. A request is eight bytes (command, `0x91`, transport,
//! subcommand, `0`, length, `0`, `0`) and its data; the answer has the same
//! command and subcommand, `0x01` for its direction and `0xF8` for the length.
//! While it sets the controller up, the console pairs with it (command `0x15`):
//!
//! 1. `01`: the console's Bluetooth addresses, answered with the controller's;
//! 2. `04`: the console's half of a key, answered with the controller's half,
//!    which is the same in every controller; the key is the two XORed;
//! 3. `02`: a challenge, answered with the key's AES-128 encryption of it (all
//!    three in reverse byte order);
//! 4. `03`: the console keeps the pairing.
//!
//! From then on it takes the wake signal from that address (see
//! [`crate::bluetooth`]). [`Pairing`] answers all of it, and the console's other
//! questions as a real controller would.
//!
//! The protocol is known from
//! [Pico-NS2-Waker](https://github.com/david419kr/Pico-NS2-Waker), which showed
//! that a device answering like this is accepted, and
//! [switch2_controller_research](https://github.com/ndeadly/switch2_controller_research),
//! which documents the commands, the flash and the descriptors.

use crate::bluetooth::Address;
use aes::Aes128;
use aes::cipher::{BlockCipherEncrypt, KeyInit};

/// Nintendo's USB vendor ID
pub const VENDOR: u16 = 0x057E;
/// The Pro Controller 2's product ID
pub const PRODUCT: u16 = 0x2069;
/// Its device release
pub const RELEASE: u16 = 0x0200;

/// Direction byte of a request and of its answer
const FROM_CONSOLE: u8 = 0x91;
const TO_CONSOLE: u8 = 0x01;
/// The controller's half of every pairing key, in wire order
const KEY_HALF: [u8; 16] = [
    0x5C, 0xF6, 0xEE, 0x79, 0x2C, 0xDF, 0x05, 0xE1, 0xBA, 0x2B, 0x63, 0x25, 0xC4, 0x1A, 0x5F, 0x10,
];

/// The HID interface's report descriptor: input reports 5 and 9, output report 2
pub const REPORT_DESCRIPTOR: [u8; 97] = [
    0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, // Generic Desktop, Game Pad, Application
    // Input report 5: 63 vendor bytes
    0x85, 0x05, 0x05, 0xFF, 0x09, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x95, 0x3F, 0x75, 0x08, 0x81,
    0x02, //
    // Input report 9: 2 vendor bytes, 21 buttons, 4 stick axes of 12 bits, 52 vendor bytes
    0x85, 0x09, 0x09, 0x01, 0x95, 0x02, 0x81, 0x02, //
    0x05, 0x09, 0x19, 0x01, 0x29, 0x15, 0x25, 0x01, 0x95, 0x15, 0x75, 0x01, 0x81, 0x02, //
    0x95, 0x01, 0x75, 0x03, 0x81, 0x03, //
    0x05, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x09, 0x30, 0x09, 0x31, 0x09, 0x33, 0x09, 0x35, //
    0x26, 0xFF, 0x0F, 0x95, 0x04, 0x75, 0x0C, 0x81, 0x02, 0xC0, //
    0x05, 0xFF, 0x09, 0x02, 0x26, 0xFF, 0x00, 0x95, 0x34, 0x75, 0x08, 0x81, 0x02, //
    // Output report 2: 63 vendor bytes (rumble)
    0x85, 0x02, 0x09, 0x01, 0x95, 0x3F, 0x91, 0x02, 0xC0,
];

/// The HID descriptor inside [`INTERFACES`]: HID 1.11, one report descriptor
pub const HID_DESCRIPTOR: [u8; 9] = [
    0x09,
    0x21,
    0x11,
    0x01,
    0x00,
    0x01,
    0x22,
    REPORT_DESCRIPTOR.len() as u8,
    0x00,
];

/// The full-speed interface descriptors, each with its association: HID, then
/// the vendor's. A real controller has a sound card after them, which the
/// console does not ask for, and names for the two (`iInterface`)
pub const INTERFACES: [&[u8]; 9] = [
    &[8, 0x0B, 0, 1, 0x03, 0, 0, 0],
    &[9, 0x04, 0, 0, 2, 0x03, 0, 0, 0],
    &HID_DESCRIPTOR,
    &[7, 0x05, 0x81, 0x03, 64, 0, 4],
    &[7, 0x05, 0x01, 0x03, 64, 0, 4],
    &[8, 0x0B, 1, 1, 0xFF, 0, 0, 0],
    &[9, 0x04, 1, 0, 2, 0xFF, 0, 0, 0],
    &[7, 0x05, 0x02, 0x02, 64, 0, 0],
    &[7, 0x05, 0x82, 0x02, 64, 0, 0],
];

/// Input report 9 of a controller nobody touches
pub fn idle_report(counter: u8) -> [u8; 64] {
    let mut report = [0; 64];
    report[..3].copy_from_slice(&[0x09, counter, 0x23]); // 0x23: on USB power, full
    report[6..12].copy_from_slice(&[0x00, 0x08, 0x80, 0x00, 0x08, 0x80]); // both sticks at 2048
    report[12] = 0x30; // no motion data
    report
}

/// The answer to a vendor control request for data, which the console makes
/// before it uses the bulk interface: 3 for the factory data, 2 for the
/// firmware's versions and the controller's address
pub fn device_info(request: u8, own: Address) -> Option<Vec<u8>> {
    match request {
        2 => {
            let mut info = vec![2, 1, 4, 0, 0, 0, 0x0C, 0, 2, 3];
            info.extend(own.0);
            Some(info)
        }
        3 => Some(flash(FACTORY, 64)),
        _ => None,
    }
}

/// One pairing with a console, from the controller's side
pub struct Pairing {
    own: Address,
    console: Option<Address>,
    key: Option<[u8; 16]>,
    /// The console was sent the right answer to its challenge
    proven: bool,
    done: bool,
}

impl Pairing {
    /// A controller whose Bluetooth address is `own`
    pub fn new(own: Address) -> Self {
        Pairing {
            own,
            console: None,
            key: None,
            proven: false,
            done: false,
        }
    }

    /// The console's address, once it has kept the pairing
    pub fn finished(&self) -> Option<Address> {
        self.console.filter(|_| self.done)
    }

    /// The answer to a request on the bulk interface; `None` if it is not one
    pub fn answer(&mut self, request: &[u8]) -> Option<Vec<u8>> {
        let &[
            command,
            FROM_CONSOLE,
            transport,
            subcommand,
            _,
            _,
            _,
            _,
            ref data @ ..,
        ] = request
        else {
            return None;
        };
        let mut answer = vec![command, TO_CONSOLE, transport, subcommand, 0, 0xF8, 0, 0];
        answer.extend(match command {
            0x15 => self.pair(subcommand, data),
            _ => describe(command, subcommand, data),
        });
        Some(answer)
    }

    /// The pairing itself, command `0x15`
    fn pair(&mut self, step: u8, data: &[u8]) -> Vec<u8> {
        // After a zero, the sixteen bytes of a key half or a challenge
        let block = data.get(1..).and_then(|rest| rest.first_chunk::<16>());
        let mut answer = vec![0x01];
        match step {
            0x01 => {
                // The console's addresses: how many, then each; the first is
                // the one its controllers wake it by
                if let Some(console) = data.get(2..).and_then(|rest| rest.first_chunk()) {
                    self.console = Some(Address(*console));
                }
                answer.extend([0x04, 0x01]);
                answer.extend(self.own.0);
            }
            0x04 => {
                self.key = block.map(|theirs| core::array::from_fn(|i| theirs[i] ^ KEY_HALF[i]));
                answer.extend(KEY_HALF);
            }
            0x02 => {
                let proof = self.key.zip(block).map(|(key, asked)| prove(key, *asked));
                self.proven = proof.is_some();
                answer.extend(proof.unwrap_or_default());
            }
            0x03 => self.done = self.proven,
            _ => {}
        }
        answer
    }
}

/// The key's encryption of a challenge. Key and challenge come in reverse
/// byte order; the answer goes out as AES gives it
fn prove(mut key: [u8; 16], mut challenge: [u8; 16]) -> [u8; 16] {
    key.reverse();
    challenge.reverse();
    let mut block = challenge.into();
    Aes128::new(&key.into()).encrypt_block(&mut block);
    block.into()
}

/// The data of the answer to every command but the pairing; empty where the
/// console only wants its request acknowledged
fn describe(command: u8, subcommand: u8, data: &[u8]) -> Vec<u8> {
    let first = data.first().copied().unwrap_or(0);
    match (command, subcommand) {
        (0x01, 0x0C) => vec![0x61, 0x12, 0x50, 0x10],
        // Flash: read a block, or as many bytes as asked; writes are not kept
        (0x02, 0x01 | 0x04) => {
            let size = if subcommand == 0x01 {
                64
            } else {
                first.min(80)
            };
            let address = data.get(4..).and_then(|rest| rest.first_chunk());
            let address = address.copied().unwrap_or_default();
            let mut answer = vec![size, 0, 0, 0];
            answer.extend(address);
            answer.extend(flash(u32::from_le_bytes(address), size.into()));
            answer
        }
        (0x02, 0x02 | 0x05) => data.iter().copied().take(8).collect(),
        (0x02, 0x03) => vec![0; 4],
        // Input reports on, USB on
        (0x03, 0x03 | 0x0D) => vec![1, 0, 0, 0],
        (0x03, 0x0F) => vec![5, 0, 0, 0],
        (0x07, 0x01) => vec![0],
        // Battery: 3.8 V, and charging states
        (0x0B, 0x03) => vec![0xD8, 0x0E, 0, 0],
        (0x0B, 0x04) => vec![0x34, 0, 0x83, 0],
        (0x0B, 0x06) => vec![0x11, 0, 0, 0],
        // Features: what each one asked for is like, then their settings
        (0x0C, 0x01) => {
            let have = |flag: u8, value: u8| if first & flag != 0 { value } else { 0 };
            vec![
                0,
                0,
                0,
                0,
                have(0x01, 7), // buttons
                have(0x02, 7), // sticks
                have(0x04, 1), // motion
                have(0x80, 1), // magnetometer
                0,             // mouse, which only Joy-Con 2 have
                have(0x20, 3), // rumble
                0,
                0,
            ]
        }
        (0x0C, 0x06) => {
            let mut answer = vec![0; 40];
            answer[4] = 2;
            answer[9] = 0x50;
            answer
        }
        (0x0C, _) => vec![0; 4],
        // Firmware 2.1.4 of a Pro Controller, Bluetooth 12.0.0, sound 2.3.0
        (0x10, 0x01) => vec![2, 1, 4, 2, 12, 0, 0, 0, 0, 2, 3, 0],
        (0x11, 0x01) => vec![3, 0, 0, 0],
        (0x11, 0x03) => vec![
            0x01, 0xC0, 0x03, 0x00, 0x00, 0xE7, 0xD0, 0x1C, 0x3B, 0x79, 0x22, 0xA0, 0x3A, 0x0A,
            0xE8, 0x9C, 0x42, 0x58, 0xA0, 0x0B, 0x42, 0x0A, 0xE8, 0x9C, 0x41, 0x58, 0xA0, 0x0B,
            0x41,
        ],
        (0x16, 0x01) => vec![0; 24],
        (0x18, 0x01) => vec![0x00, 0x00, 0x40, 0xF0, 0x00, 0x00, 0x60, 0x00],
        _ => Vec::new(),
    }
}

/// Where the factory data starts in the flash
const FACTORY: u32 = 0x13000;
/// What the console reads of the flash: the serial number (made up), the IDs
/// and the colours; calibrations; and settings nobody knows the meaning of
const FLASH: [(u32, &[u8]); 11] = [
    (
        FACTORY,
        b"\x01\x00HEK10000000000\0\0\x7E\x05\x69\x20\x01\x06\x01\
          \x23\x23\x23\xA0\xA0\xA0\xE6\xE6\xE6\x32\x32\x32",
    ),
    (
        0x13040,
        &[
            0x8C, 0xCE, 0xDA, 0x41, 0x5E, 0xFF, 0x4A, 0x3B, 0xA9, 0x91, 0xDE, 0x3B, 0x62, 0x57,
            0x0A, 0xBB,
        ],
    ),
    (0x13080, &STICK),
    (
        0x130A8,
        &[0xAA, 0x27, 0x82, 0x6A, 0x96, 0x5F, 0x33, 0x66, 0x62],
    ),
    (0x130C0, &STICK),
    (
        0x130E8,
        &[0x4E, 0x98, 0x84, 0xEE, 0xA5, 0x65, 0x4C, 0x06, 0x64],
    ),
    (
        0x13100,
        &[
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xD5, 0x30, 0xA3, 0xB9, 0x96, 0x95, 0xDC, 0x3D,
            0x59, 0x3B, 0x1D, 0x41,
        ],
    ),
    // The same in every controller seen
    (
        0x13E00,
        b"17152528LD1743101\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\x02\x02\x02",
    ),
    (0x13E30, &[3, 2, 4, 1, 5, 2, 6, 2, 7, 2]),
    (0x1FA000, &[0]), // no pairings kept
    (0x1FB000, &[2, 0, 2, 0, 1, 0, 0x11, 3]),
];
/// The same before both sticks' calibrations
const STICK: [u8; 38] = [
    0x01, 0xAD, 0xD9, 0x9A, 0x55, 0x56, 0x65, 0xA0, 0x00, 0x0A, 0xA0, 0x00, 0x0A, 0xE2, 0x20, 0x0E,
    0xE2, 0x20, 0x0E, 0x9A, 0xAD, 0xD9, 0x9A, 0xAD, 0xD9, 0x0A, 0xA5, 0x50, 0x0A, 0xA5, 0x50, 0x2F,
    0xF6, 0x62, 0x2F, 0xF6, 0x62, 0x0A,
];

/// `size` bytes of the flash; what was never written reads as `0xFF`
fn flash(address: u32, size: usize) -> Vec<u8> {
    let byte = |at: u32| {
        FLASH.iter().find_map(|(start, bytes)| {
            let offset = at.checked_sub(*start)?;
            bytes.get(offset as usize).copied()
        })
    };
    (0..size as u32)
        .map(|offset| byte(address.wrapping_add(offset)).unwrap_or(0xFF))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: Address = Address([0x55, 0x44, 0x33, 0x22, 0x11, 0x02]);
    const CONSOLE: [u8; 6] = [0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0x02];

    /// A request with its data, as the console sends it over USB
    fn request(command: u8, subcommand: u8, data: &[u8]) -> Vec<u8> {
        let size = data.len() as u8;
        let mut request = vec![command, FROM_CONSOLE, 0, subcommand, 0, size, 0, 0];
        request.extend(data);
        request
    }

    fn hex(text: &str) -> [u8; 16] {
        core::array::from_fn(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
    }

    /// The console's side of a pairing: its key half, its challenge and the
    /// proof expected, from the captures of the two projects
    const EXCHANGES: [[&str; 3]; 2] = [
        [
            "79b4dd213baee68dfa682766aa7cdbd8",
            "99ff1b0da53d73bc653171172e46774c",
            "ef49ae18aa99c26f989349c93fca60cd",
        ],
        [
            "3503e92982877124bea80c664615834b",
            "6fc6df8ad8fedf15bb8c15e91f320544",
            "134c97f511b9b6dd4d86fd40f536e9ed",
        ],
    ];

    #[test]
    fn pairs_as_a_real_controller_does() {
        for exchange in EXCHANGES {
            let [half, challenge, proof] = exchange.map(hex);
            let mut pairing = Pairing::new(OWN);
            let mut ask = |step: u8, data: &[u8]| {
                let answer = pairing.answer(&request(0x15, step, data)).unwrap();
                assert_eq!(answer[..9], [0x15, 0x01, 0, step, 0, 0xF8, 0, 0, 1]);
                (answer[9..].to_vec(), pairing.finished())
            };
            let addresses = [&[0, 2][..], &CONSOLE, &[0xA0, 0xB2, 0xC3, 0xD4, 0xE5, 0x02]].concat();
            let (card, _) = ask(0x01, &addresses);
            assert_eq!(card, [0x04, 0x01, 0x55, 0x44, 0x33, 0x22, 0x11, 0x02]);
            assert_eq!(ask(0x04, &[&[0][..], &half].concat()).0, KEY_HALF);
            let (answer, finished) = ask(0x02, &[&[0][..], &challenge].concat());
            assert_eq!(answer, proof);
            assert_eq!(finished, None);
            assert_eq!(ask(0x03, &[0]), (vec![], Some(Address(CONSOLE))));
        }
    }

    #[test]
    fn a_pairing_without_its_proof_is_not_finished() {
        let mut pairing = Pairing::new(OWN);
        let addresses = [&[0, 1][..], &CONSOLE].concat();
        pairing.answer(&request(0x15, 0x01, &addresses));
        // A challenge before the key
        let answer = pairing.answer(&request(0x15, 0x02, &[0; 17])).unwrap();
        assert_eq!(answer[9..], [0; 16]);
        pairing.answer(&request(0x15, 0x03, &[0]));
        assert_eq!(pairing.finished(), None);
    }

    #[test]
    fn answers_the_other_commands() {
        let answer = |command, subcommand, data: &[u8]| {
            Pairing::new(OWN).answer(&request(command, subcommand, data))
        };
        // Header alone for what is only acknowledged, known or not
        assert_eq!(
            answer(0x09, 0x07, &[1]).unwrap(),
            [9, 1, 0, 7, 0, 0xF8, 0, 0]
        );
        assert_eq!(answer(0x7F, 0x01, &[]).unwrap().len(), 8);
        // Not a request
        assert_eq!(Pairing::new(OWN).answer(&[0x09, 0x23, 0x00]), None);
        assert_eq!(
            Pairing::new(OWN).answer(&[0x09, 0x01, 0, 7, 0, 0, 0, 0]),
            None
        );
        // Features, with the flags the console asks for (0x2F)
        assert_eq!(
            answer(0x0C, 0x01, &[0x2F, 0, 0, 0]).unwrap()[8..],
            [0, 0, 0, 0, 7, 7, 1, 0, 0, 3, 0, 0]
        );
        // The factory data, whole and in part
        let block = answer(0x02, 0x01, &[0, 0, 0, 0, 0x00, 0x30, 0x01, 0]).unwrap();
        assert_eq!(block.len(), 0x50);
        assert_eq!(block[8..21], *b"\x40\0\0\0\x00\x30\x01\0\x01\0HEK");
        assert_eq!(block[16..], device_info(3, OWN).unwrap());
        let ids = answer(0x02, 0x04, &[4, 0x7E, 0, 0, 0x12, 0x30, 0x01, 0]).unwrap();
        assert_eq!(
            ids[8..],
            [4, 0, 0, 0, 0x12, 0x30, 0x01, 0, 0x7E, 0x05, 0x69, 0x20]
        );
        // A stick's calibration follows what is before it
        assert_eq!(flash(0x130E5, 5), [0x0A, 0xFF, 0xFF, 0x4E, 0x98]);
    }

    #[test]
    fn the_descriptors_are_whole() {
        for descriptor in INTERFACES {
            assert_eq!(usize::from(descriptor[0]), descriptor.len());
        }
        // A report descriptor's items end where it does, its collections closed
        let (mut at, mut depth) = (0, 0);
        while at < REPORT_DESCRIPTOR.len() {
            let item = REPORT_DESCRIPTOR[at];
            depth += i32::from(item == 0xA1) - i32::from(item == 0xC0);
            at += 1 + [0, 1, 2, 4][usize::from(item & 3)];
        }
        assert_eq!((at, depth), (REPORT_DESCRIPTOR.len(), 0));
    }
}
