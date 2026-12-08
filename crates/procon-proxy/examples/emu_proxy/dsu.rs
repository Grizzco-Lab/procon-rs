//! A DSU (cemuhook) server: how emulators take motion from outside
//!
//! A UDP protocol on port [`DEFAULT_PORT`]. Each packet is a 16-byte header
//! (magic, protocol version, length after the header, CRC-32 over the whole
//! packet with its own field zero, sender id) and then a message: a 32-bit
//! type and its payload, all little-endian. A client asks for the protocol
//! version, for the slots' info, and subscribes to a slot's data, again and
//! again; the server sends it data until it has gone quiet for
//! [`SUBSCRIPTION`].
//!
//! Only slot 0 has a controller, and only its motion means anything here:
//! the emulator takes buttons and sticks from the uinput device.

use core::time::Duration;
use std::net::{SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

/// The port emulators expect a DSU server on
pub const DEFAULT_PORT: u16 = 26760;

/// Version of the protocol in every header
const PROTOCOL: u16 = 1001;
const MAGIC_CLIENT: &[u8; 4] = b"DSUC";
const MAGIC_SERVER: &[u8; 4] = b"DSUS";
const HEADER_BYTES: usize = 16;

const MESSAGE_VERSION: u32 = 0x10_0000;
const MESSAGE_INFO: u32 = 0x10_0001;
const MESSAGE_DATA: u32 = 0x10_0002;

/// How long a subscription lasts after the client's last request
const SUBSCRIPTION: Duration = Duration::from_secs(5);

/// Raw accelerometer units per g, as in a report
const ACCEL_PER_G: f32 = 4096.0;
/// Degrees per second of a raw gyro unit, as in a report
const DPS_PER_GYRO: f32 = 0.07;

/// One motion reading as DSU counts it
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Motion {
    /// Accelerometer x, y, z in g
    pub accel: [f32; 3],
    /// Gyroscope pitch, yaw, roll in °/s
    pub gyro: [f32; 3],
}

impl Motion {
    /// From a report's raw axes. A Pro Controller's raw x points forward, y
    /// left, z up. DSU's frame is the DualShock's: x right, y up, z towards
    /// the player, with the accelerometer's sign reversed (a controller lying
    /// still reads y = -1 g). The same turn SDL's HIDAPI driver makes for
    /// this controller, whose frame differs from DSU's only by that sign:
    /// `(-y, z, -x)`, which makes the gyro's pitch, yaw and roll
    /// `(-y, -z, x)` and the guest's turn the one the report's gyro read.
    pub fn from_raw(accel: [i16; 3], gyro: [i16; 3]) -> Self {
        let g = |raw: i16| f32::from(raw) / ACCEL_PER_G;
        let dps = |raw: i16| f32::from(raw) * DPS_PER_GYRO;
        Self {
            accel: [g(accel[1]), -g(accel[2]), g(accel[0])],
            gyro: [-dps(gyro[1]), -dps(gyro[2]), dps(gyro[0])],
        }
    }
}

/// CRC-32 (IEEE, reflected), a bit at a time: packets are 100 bytes or less
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A whole packet from the server `id`: header, message type, payload
fn packet(id: u32, message: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER_BYTES + 4 + payload.len());
    bytes.extend_from_slice(MAGIC_SERVER);
    bytes.extend_from_slice(&PROTOCOL.to_le_bytes());
    bytes.extend_from_slice(&((4 + payload.len()) as u16).to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(&id.to_le_bytes());
    bytes.extend_from_slice(&message.to_le_bytes());
    bytes.extend_from_slice(payload);
    let crc = crc32(&bytes);
    bytes[8..12].copy_from_slice(&crc.to_le_bytes());
    bytes
}

/// A client's packet: its message type and payload, if it is well formed
fn parse_request(bytes: &[u8]) -> Option<(u32, &[u8])> {
    if bytes.len() < HEADER_BYTES + 4 || &bytes[..4] != MAGIC_CLIENT {
        return None;
    }
    let length = usize::from(u16::from_le_bytes([bytes[6], bytes[7]]));
    if bytes.len() < HEADER_BYTES + length || length < 4 {
        return None;
    }
    let bytes = &bytes[..HEADER_BYTES + length];
    let crc = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let mut zeroed = bytes.to_vec();
    zeroed[8..12].fill(0);
    if crc32(&zeroed) != crc {
        return None;
    }
    let message = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    Some((message, &bytes[20..]))
}

/// The part every info and data answer begins with: slot, state (2 is
/// connected), model (2 is full gyro), connection (1 is USB), MAC, battery
/// (5 is full)
fn slot_info(slot: u8) -> [u8; 11] {
    let mut info = [0u8; 11];
    info[0] = slot;
    if slot == 0 {
        info[1] = 2;
        info[2] = 2;
        info[3] = 1;
        info[4..10].copy_from_slice(&[0x02, 0, 0, 0, 0, 0x01]);
        info[10] = 5;
    }
    info
}

/// The data message of slot 0: what the controller reads, buttons and sticks
/// left at rest
fn data_payload(number: u32, timestamp_us: u64, motion: Motion) -> [u8; 80] {
    let mut data = [0u8; 80];
    data[..11].copy_from_slice(&slot_info(0));
    data[11] = 1; // connected
    data[12..16].copy_from_slice(&number.to_le_bytes());
    data[20..24].fill(128); // sticks centred, as DSU counts them
    data[48..56].copy_from_slice(&timestamp_us.to_le_bytes());
    for (i, value) in motion.accel.iter().chain(&motion.gyro).enumerate() {
        data[56 + i * 4..60 + i * 4].copy_from_slice(&value.to_le_bytes());
    }
    data
}

/// The answers to a client's request; a data request answers with its
/// subscription instead, returned as `true`
fn answer(id: u32, message: u32, payload: &[u8]) -> (Vec<Vec<u8>>, bool) {
    match message {
        MESSAGE_VERSION => (
            vec![packet(id, MESSAGE_VERSION, &PROTOCOL.to_le_bytes())],
            false,
        ),
        MESSAGE_INFO if payload.len() >= 4 => {
            let count = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
            let answers = payload[4..]
                .iter()
                .take(count as usize)
                .map(|&slot| {
                    let mut info = [0u8; 12];
                    info[..11].copy_from_slice(&slot_info(slot));
                    packet(id, MESSAGE_INFO, &info)
                })
                .collect();
            (answers, false)
        }
        // Flags, slot, MAC: a subscription to all of them, or to slot 0
        MESSAGE_DATA if payload.len() >= 2 => {
            let (flags, slot) = (payload[0], payload[1]);
            (Vec::new(), flags == 0 || flags & 1 == 0 || slot == 0)
        }
        _ => (Vec::new(), false),
    }
}

/// The server: answers on a thread of its own, [`send`](Self::send) streams
/// to whoever subscribed
pub struct Server {
    socket: UdpSocket,
    subscribers: Arc<Mutex<Vec<(SocketAddr, Instant)>>>,
    id: u32,
    number: u32,
    started: Instant,
}

impl Server {
    /// Listen on `127.0.0.1:port`: motion is for this machine's emulator
    pub fn listen(port: u16) -> anyhow::Result<Self> {
        let socket = UdpSocket::bind(("127.0.0.1", port))?;
        log::info!("DSU server for the gyro on 127.0.0.1:{port}");
        let id = std::process::id();
        let subscribers: Arc<Mutex<Vec<(SocketAddr, Instant)>>> = Arc::default();
        let requests = socket.try_clone()?;
        let list = Arc::clone(&subscribers);
        thread::spawn(move || {
            let mut bytes = [0u8; 128];
            while let Ok((size, from)) = requests.recv_from(&mut bytes) {
                let Some((message, payload)) = parse_request(&bytes[..size]) else {
                    continue;
                };
                let (answers, subscribes) = answer(id, message, payload);
                for reply in answers {
                    let _ = requests.send_to(&reply, from);
                }
                if subscribes {
                    let mut list = list.lock().unwrap();
                    match list.iter_mut().find(|(address, _)| *address == from) {
                        Some((_, asked)) => *asked = Instant::now(),
                        None => {
                            log::info!("DSU client {from} takes the gyro");
                            list.push((from, Instant::now()));
                        }
                    }
                }
            }
        });
        Ok(Self {
            socket,
            subscribers,
            id,
            number: 0,
            started: Instant::now(),
        })
    }

    /// Send a reading to every subscriber not gone quiet
    pub fn send(&mut self, motion: Motion) {
        let mut list = self.subscribers.lock().unwrap();
        list.retain(|(_, asked)| asked.elapsed() < SUBSCRIPTION);
        if list.is_empty() {
            return;
        }
        self.number = self.number.wrapping_add(1);
        let timestamp = self.started.elapsed().as_micros() as u64;
        let bytes = packet(
            self.id,
            MESSAGE_DATA,
            &data_payload(self.number, timestamp, motion),
        );
        for (address, _) in list.iter() {
            let _ = self.socket.send_to(&bytes, address);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client's request, as an emulator builds it
    fn request(message: u32, payload: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC_CLIENT);
        bytes.extend_from_slice(&PROTOCOL.to_le_bytes());
        bytes.extend_from_slice(&((4 + payload.len()) as u16).to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&7u32.to_le_bytes());
        bytes.extend_from_slice(&message.to_le_bytes());
        bytes.extend_from_slice(payload);
        let crc = crc32(&bytes);
        bytes[8..12].copy_from_slice(&crc.to_le_bytes());
        bytes
    }

    #[test]
    fn crc_is_the_ieee_one() {
        // The standard check value
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn data_packet_has_the_layout_clients_read() {
        let motion = Motion {
            accel: [0.5, -1.0, 0.25],
            gyro: [10.0, -20.0, 30.0],
        };
        let bytes = packet(9, MESSAGE_DATA, &data_payload(3, 1234, motion));
        // Ryujinx reads 16 + 4 + 80; the header's length counts the type
        assert_eq!(bytes.len(), 100);
        assert_eq!(&bytes[..4], b"DSUS");
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 1001);
        assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]), 84);
        assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 9);
        assert_eq!(
            u32::from_le_bytes(bytes[16..20].try_into().unwrap()),
            0x10_0002
        );
        let crc = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let mut zeroed = bytes.clone();
        zeroed[8..12].fill(0);
        assert_eq!(crc32(&zeroed), crc);

        let data = &bytes[20..];
        assert_eq!(data[0], 0, "slot");
        assert_eq!(data[1], 2, "connected");
        assert_eq!(data[11], 1, "connected");
        assert_eq!(u32::from_le_bytes(data[12..16].try_into().unwrap()), 3);
        assert_eq!(u64::from_le_bytes(data[48..56].try_into().unwrap()), 1234);
        let float = |at: usize| f32::from_le_bytes(data[at..at + 4].try_into().unwrap());
        assert_eq!(
            [float(56), float(60), float(64)],
            [0.5, -1.0, 0.25],
            "accel"
        );
        assert_eq!(
            [float(68), float(72), float(76)],
            [10.0, -20.0, 30.0],
            "gyro"
        );
    }

    #[test]
    fn requests_are_checked_and_answered() {
        let version = request(MESSAGE_VERSION, &[]);
        let (message, payload) = parse_request(&version).unwrap();
        let (answers, subscribes) = answer(1, message, payload);
        assert!(!subscribes);
        assert_eq!(answers.len(), 1);
        assert_eq!(&answers[0][20..22], &1001u16.to_le_bytes());

        // A broken CRC, the server's own magic, a short packet: not requests
        let mut broken = version.clone();
        broken[8] ^= 1;
        assert!(parse_request(&broken).is_none());
        let mut theirs = version.clone();
        theirs[3] = b'S';
        assert!(parse_request(&theirs).is_none());
        assert!(parse_request(&version[..10]).is_none());

        // Info on the slots asked: only slot 0 has a controller
        let info = request(MESSAGE_INFO, &[2, 0, 0, 0, 0, 1]);
        let (message, payload) = parse_request(&info).unwrap();
        let (answers, _) = answer(1, message, payload);
        assert_eq!(answers.len(), 2);
        assert_eq!(answers[0].len(), 32);
        assert_eq!((answers[0][20], answers[0][21]), (0, 2));
        assert_eq!((answers[1][20], answers[1][21]), (1, 0));

        // Data: by slot, of slot 0 only; or everything
        let subscribed = |payload: &[u8]| {
            let data = request(MESSAGE_DATA, payload);
            let (message, payload) = parse_request(&data).unwrap();
            answer(1, message, payload).1
        };
        assert!(subscribed(&[1, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!subscribed(&[1, 3, 0, 0, 0, 0, 0, 0]));
        assert!(subscribed(&[0, 0, 0, 0, 0, 0, 0, 0]));
    }

    #[test]
    fn a_controller_lying_still_reads_as_dsu_expects() {
        let still = Motion::from_raw([0, 0, 4096], [0, 0, 0]);
        assert_eq!(still.accel, [0.0, -1.0, 0.0]);
        assert_eq!(still.gyro, [0.0, 0.0, 0.0]);

        // Raw axes reach the frames named in `from_raw`: y to pitch and
        // accel x; z to yaw and accel y; x to roll and accel z
        let turned = Motion::from_raw([2048, 1024, 0], [100, 200, 300]);
        assert_eq!(turned.accel, [0.25, 0.0, 0.5]);
        assert_eq!(turned.gyro, [-14.0, -21.0, 7.0]);
    }
}
