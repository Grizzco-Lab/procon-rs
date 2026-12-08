//! Frames from a software console: an emulator's picture, no capture card
//!
//! The input `frames:<path>` (`[video] frame_socket` offers one in the
//! dashboard) has the lab listen on a Unix socket at `path` for one client at
//! a time, whatever it is. Each frame on it is a header of
//! [`HEADER_BYTES`], little-endian: the magic [`MAGIC`], its format (`RGBA`,
//! `BGRA` or `YUYV`), width and height (u32, [`SIZE`]), its number and when
//! it was presented (u64, ns on `CLOCK_MONOTONIC`); then its pixels, top row
//! first. Numbers count every frame the client made, so a gap is frames it
//! lost, as a driver's sequence numbers are.
//!
//! [`FrameSocket`] is a [`FrameSource`](super::video) like a V4L2 device: the
//! same reader hands the frames to the policy and puts them on the constant
//! rate, by the times the client gave. A console always sends a picture and
//! an emulator only when its game presents one, so while one is connected and
//! silent the last frame comes again every [`STILL_AFTER`]. When a client
//! goes and another comes, the reader starts its constant rate afresh
//! ([`FrameSource::restarted`](super::video)).
//! The socket exists only while someone needs the picture
//! ([`Video::follow_need`](super::video::Video)): the client must keep trying
//! to connect, and lose nothing but frames nobody wanted.

use crate::studio::v4l2::Dequeued;
use crate::studio::video::{FrameSource, mono_ns};
use anyhow::{Context, Result, ensure};
use core::time::Duration;
use std::io::{ErrorKind, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

/// How an input names a frame socket
pub const PREFIX: &str = "frames:";

/// What begins each frame
const MAGIC: &[u8; 4] = b"PCFR";

/// Bytes of a frame's header
const HEADER_BYTES: usize = 32;

/// The only size taken: the grabber's own, so a client's frames need no
/// scaling on the way to the recordings
pub const SIZE: (u32, u32) = (1920, 1080);

/// Buffers: one being read, one the reader holds for repeats, one spare
const BUFFERS: usize = 3;

/// How long a connected client may stay silent before its last frame comes
/// again
const STILL_AFTER: Duration = Duration::from_millis(100);

/// Longest wait in the middle of a frame: a client this slow has gone wrong
const FRAME_PATIENCE: Duration = Duration::from_secs(2);

/// The socket's path, when the input names one
pub fn socket_path(input: &str) -> Option<&Path> {
    input.strip_prefix(PREFIX).map(Path::new)
}

/// The input naming the socket at `path`
pub fn input_of(path: &str) -> String {
    format!("{PREFIX}{path}")
}

/// Pixel formats a client may send
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Rgba,
    Bgra,
    Yuyv,
}

impl Format {
    fn parse(bytes: &[u8]) -> Option<Self> {
        match bytes {
            b"RGBA" => Some(Self::Rgba),
            b"BGRA" => Some(Self::Bgra),
            b"YUYV" => Some(Self::Yuyv),
            _ => None,
        }
    }

    fn bytes_per_pixel(self) -> usize {
        if self == Self::Yuyv { 2 } else { 4 }
    }
}

/// One frame's header
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Header {
    format: Format,
    width: u32,
    height: u32,
    number: u64,
    presented: u64,
}

impl Header {
    /// Read a header, which must begin with [`MAGIC`] and name a format
    fn parse(bytes: &[u8; HEADER_BYTES]) -> Result<Self> {
        ensure!(&bytes[..4] == MAGIC, "not a frame header");
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let long = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        Ok(Self {
            format: Format::parse(&bytes[4..8]).context("unknown pixel format")?,
            width: word(8),
            height: word(12),
            number: long(16),
            presented: long(24),
        })
    }
}

/// YUV of a pixel, BT.601 limited range: the range a capture card's YUYV has
/// and AgentZero's `yuyv_to_rgb` reads
fn yuv(r: i32, g: i32, b: i32) -> (u8, i32, i32) {
    let y = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
    let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
    let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
    (y as u8, u, v)
}

/// Four-byte pixels into YUYV: each pair's chroma is their mean. `red` is
/// the red byte's offset in a pixel, 0 (RGBA) or 2 (BGRA).
fn to_yuyv(pixels: &[u8], red: usize, out: &mut [u8]) {
    let pairs = pixels.as_chunks::<8>().0.iter();
    for (pair, yuyv) in pairs.zip(out.as_chunks_mut::<4>().0.iter_mut()) {
        let channel = |at: usize| i32::from(pair[at]);
        let (y0, u0, v0) = yuv(channel(red), channel(1), channel(2 - red));
        let (y1, u1, v1) = yuv(channel(4 + red), channel(5), channel(6 - red));
        yuyv[0] = y0;
        yuyv[1] = ((u0 + u1) / 2) as u8;
        yuyv[2] = y1;
        yuyv[3] = ((v0 + v1) / 2) as u8;
    }
}

/// Wait up to `timeout` for `fd` to be readable; whether it is
fn readable(fd: &impl AsRawFd, timeout: Duration) -> Result<bool> {
    let mut poll = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one pollfd, ours
    let n = unsafe { libc::poll(&mut poll, 1, timeout.as_millis() as libc::c_int) };
    if n < 0 {
        let error = std::io::Error::last_os_error();
        if error.kind() == ErrorKind::Interrupted {
            return Ok(false);
        }
        return Err(error).context("cannot wait for frames");
    }
    Ok(n > 0)
}

/// The listening socket and its client's latest frames
pub struct FrameSocket {
    path: PathBuf,
    listener: UnixListener,
    client: Option<UnixStream>,
    /// YUYV frames: each buffer's whole frame, [`Dequeued::index`] into them
    buffers: Vec<Vec<u8>>,
    /// Buffers not with the reader
    free: Vec<u32>,
    /// A client's raw frame on its way
    raw: Vec<u8>,
    /// The buffer's index holding the last frame, and its number
    last: Option<u32>,
    last_number: u32,
    /// When the client last sent a frame or a still went out, ns
    last_ns: u64,
    /// A client came after another; told once
    restarted: bool,
    /// Some client has connected before
    had_client: bool,
}

impl FrameSocket {
    /// Listen at `path`, which only this user can reach. A socket left there
    /// by an earlier run goes; nothing else is ever removed.
    pub fn listen(path: &Path) -> Result<Self> {
        if let Ok(meta) = std::fs::symlink_metadata(path) {
            ensure!(
                meta.file_type().is_socket(),
                "{} exists and is no socket",
                path.display()
            );
            std::fs::remove_file(path)
                .with_context(|| format!("cannot remove the old socket {}", path.display()))?;
        }
        let listener = UnixListener::bind(path)
            .with_context(|| format!("cannot listen on {}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let bytes = (SIZE.0 * SIZE.1 * 2) as usize;
        log::info!(
            "Waiting for a software console's {}x{} frames on {}",
            SIZE.0,
            SIZE.1,
            path.display()
        );
        Ok(Self {
            path: path.to_path_buf(),
            listener,
            client: None,
            buffers: vec![vec![0; bytes]; BUFFERS],
            free: (0..BUFFERS as u32).collect(),
            raw: Vec::new(),
            last: None,
            last_number: 0,
            last_ns: 0,
            restarted: false,
            had_client: false,
        })
    }

    /// Read one frame from the client into a free buffer. `Err` means the
    /// client has gone or broke the protocol; its connection goes.
    fn read_frame(&mut self, stream: &mut UnixStream) -> Result<Option<Dequeued>> {
        stream.set_read_timeout(Some(FRAME_PATIENCE))?;
        let mut bytes = [0u8; HEADER_BYTES];
        stream.read_exact(&mut bytes)?;
        let header = Header::parse(&bytes)?;
        ensure!(
            (header.width, header.height) == SIZE,
            "frames must be {}x{}, not {}x{}",
            SIZE.0,
            SIZE.1,
            header.width,
            header.height
        );
        let size = (SIZE.0 * SIZE.1) as usize * header.format.bytes_per_pixel();
        self.raw.resize(size, 0);
        stream.read_exact(&mut self.raw)?;
        // The reader holds at most one and takes frames one by one, so one
        // is free; if not, this frame is lost, as a full driver's would be
        let Some(index) = self.free.pop() else {
            return Ok(None);
        };
        let out = &mut self.buffers[index as usize];
        match header.format {
            Format::Rgba => to_yuyv(&self.raw, 0, out),
            Format::Bgra => to_yuyv(&self.raw, 2, out),
            Format::Yuyv => out.copy_from_slice(&self.raw),
        }
        Ok(Some(self.dequeued(
            index,
            header.number as u32,
            header.presented,
        )))
    }

    /// The last frame again, now
    fn still(&mut self, now: u64) -> Option<Dequeued> {
        let last = self.last?;
        let index = self.free.pop()?;
        // The reader may have given the last frame's buffer back unused
        if index != last {
            let frame = core::mem::take(&mut self.buffers[last as usize]);
            self.buffers[index as usize].copy_from_slice(&frame);
            self.buffers[last as usize] = frame;
        }
        Some(self.dequeued(index, self.last_number, now))
    }

    /// Note a frame in buffer `index` as the last one, and describe it
    fn dequeued(&mut self, index: u32, number: u32, captured: u64) -> Dequeued {
        self.last = Some(index);
        self.last_number = number;
        self.last_ns = mono_ns();
        Dequeued {
            index,
            captured: Some(captured),
            sequence: number,
            bytes: self.buffers[index as usize].len() as u32,
            error: false,
        }
    }
}

impl FrameSource for FrameSocket {
    fn size(&self) -> (u32, u32) {
        SIZE
    }

    /// At most one frame: a client's, else after [`STILL_AFTER`] of silence
    /// the last one again
    fn ready(&mut self, timeout: Duration) -> Result<Vec<Dequeued>> {
        let Some(mut stream) = self.client.take() else {
            if readable(&self.listener, timeout)? {
                match self.listener.accept() {
                    Ok((stream, _)) => {
                        log::info!("A software console connected to {}", self.path.display());
                        self.restarted = self.had_client;
                        self.had_client = true;
                        self.client = Some(stream);
                        self.last = None;
                        self.last_ns = mono_ns();
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e).context("cannot accept a software console"),
                }
            }
            return Ok(Vec::new());
        };
        let wait = timeout.min(STILL_AFTER);
        if readable(&stream, wait)? {
            return match self.read_frame(&mut stream) {
                Ok(frame) => {
                    self.client = Some(stream);
                    Ok(frame.into_iter().collect())
                }
                Err(e) => {
                    log::warn!(
                        "The software console on {} left: {e:#}",
                        self.path.display()
                    );
                    Ok(Vec::new())
                }
            };
        }
        self.client = Some(stream);
        let now = mono_ns();
        if now.saturating_sub(self.last_ns) >= STILL_AFTER.as_nanos() as u64 {
            return Ok(self.still(now).into_iter().collect());
        }
        Ok(Vec::new())
    }

    fn frame(&self, index: u32) -> &[u8] {
        &self.buffers[index as usize]
    }

    fn requeue(&mut self, index: u32) -> Result<()> {
        self.free.push(index);
        Ok(())
    }

    fn restarted(&mut self) -> bool {
        core::mem::take(&mut self.restarted)
    }
}

impl Drop for FrameSocket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn frame_bytes(format: &[u8; 4], number: u64, presented: u64, pixel: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(format);
        bytes.extend_from_slice(&SIZE.0.to_le_bytes());
        bytes.extend_from_slice(&SIZE.1.to_le_bytes());
        bytes.extend_from_slice(&number.to_le_bytes());
        bytes.extend_from_slice(&presented.to_le_bytes());
        for _ in 0..(SIZE.0 * SIZE.1) as usize / (pixel.len() / format_pixel_bytes(format)) {
            bytes.extend_from_slice(pixel);
        }
        bytes
    }

    fn format_pixel_bytes(format: &[u8; 4]) -> usize {
        Format::parse(format).unwrap().bytes_per_pixel()
    }

    /// Write on a thread: a frame is more than the socket holds
    fn send(mut client: UnixStream, bytes: Vec<u8>) -> std::thread::JoinHandle<UnixStream> {
        std::thread::spawn(move || {
            client.write_all(&bytes).unwrap();
            client
        })
    }

    /// A folder only this test uses
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("frame-socket-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("frames.sock")
    }

    /// `ready` until it gives a frame
    fn next(socket: &mut FrameSocket) -> Dequeued {
        for _ in 0..200 {
            let mut frames = socket.ready(Duration::from_millis(50)).unwrap();
            if let Some(frame) = frames.pop() {
                return frame;
            }
        }
        panic!("no frame");
    }

    #[test]
    fn inputs_name_sockets() {
        assert_eq!(
            socket_path("frames:/run/x.sock"),
            Some(Path::new("/run/x.sock"))
        );
        assert_eq!(socket_path("/dev/video0"), None);
        assert_eq!(socket_path("screen"), None);
    }

    #[test]
    fn colours_are_bt601_limited_range() {
        // White, black, red, green, blue, as `video-limited` YUV counts them
        let mut out = [0u8; 4];
        let case = |rgba: [u8; 4]| {
            let mut pixels = [0u8; 8];
            pixels[..4].copy_from_slice(&rgba);
            pixels[4..].copy_from_slice(&rgba);
            pixels
        };
        to_yuyv(&case([255, 255, 255, 255]), 0, &mut out);
        assert_eq!(out, [235, 128, 235, 128]);
        to_yuyv(&case([0, 0, 0, 255]), 0, &mut out);
        assert_eq!(out, [16, 128, 16, 128]);
        to_yuyv(&case([255, 0, 0, 255]), 0, &mut out);
        assert_eq!(out, [82, 90, 82, 240]);
        to_yuyv(&case([0, 255, 0, 255]), 0, &mut out);
        assert_eq!(out, [144, 54, 144, 34]);
        to_yuyv(&case([0, 0, 255, 255]), 0, &mut out);
        assert_eq!(out, [41, 240, 41, 110]);
        // BGRA: the same red with its bytes the other way
        to_yuyv(&case([0, 0, 255, 255]), 2, &mut out);
        assert_eq!(out, [82, 90, 82, 240]);
    }

    #[test]
    fn a_pair_shares_its_chroma() {
        let pixels = [255, 255, 255, 255, 0, 0, 0, 255];
        let mut out = [0u8; 4];
        to_yuyv(&pixels, 0, &mut out);
        assert_eq!(out, [235, 128, 16, 128]);
    }

    #[test]
    fn frames_arrive_with_the_clients_time_and_number() {
        let path = scratch("arrive");
        let mut socket = FrameSocket::listen(&path).unwrap();
        let client = UnixStream::connect(&path).unwrap();
        // Red in RGBA, then a gap in the numbers, then YUYV as it is
        let writer = send(client, frame_bytes(b"RGBA", 7, 123_456, &[255, 0, 0, 255]));
        let frame = next(&mut socket);
        assert_eq!(frame.sequence, 7);
        assert_eq!(frame.captured, Some(123_456));
        assert!(!frame.error);
        assert_eq!(frame.bytes, SIZE.0 * SIZE.1 * 2);
        assert_eq!(socket.frame(frame.index)[..4], [82, 90, 82, 240]);
        socket.requeue(frame.index).unwrap();

        let writer = send(
            writer.join().unwrap(),
            frame_bytes(b"YUYV", 9, 200_000, &[1, 2, 3, 4]),
        );
        let frame = next(&mut socket);
        writer.join().unwrap();
        assert_eq!(frame.sequence, 9);
        assert_eq!(frame.captured, Some(200_000));
        assert_eq!(socket.frame(frame.index)[..4], [1, 2, 3, 4]);
        assert!(!socket.restarted());
        drop(socket);
        // Its socket goes with it
        assert!(!path.exists());
    }

    #[test]
    fn a_silent_client_repeats_its_last_frame_and_a_new_one_restarts() {
        let path = scratch("still");
        let mut socket = FrameSocket::listen(&path).unwrap();
        let client = UnixStream::connect(&path).unwrap();
        let writer = send(client, frame_bytes(b"RGBA", 1, 1000, &[0, 0, 0, 255]));
        let first = next(&mut socket);
        let client = writer.join().unwrap();
        assert_eq!(first.captured, Some(1000));

        // Nothing comes: the last frame again, with the time it went out,
        // while the reader still holds the first
        let before = mono_ns();
        let still = next(&mut socket);
        assert_ne!(still.index, first.index);
        assert!(still.captured.unwrap() >= before);
        assert_eq!(still.sequence, 1);
        assert_eq!(socket.frame(still.index)[0], 16);
        socket.requeue(first.index).unwrap();

        // The client goes and another comes
        drop(client);
        assert!(socket.ready(Duration::from_millis(50)).unwrap().is_empty());
        assert!(!socket.restarted());
        let _client = UnixStream::connect(&path).unwrap();
        socket.ready(Duration::from_millis(50)).unwrap();
        assert!(socket.restarted());
        assert!(!socket.restarted());
    }

    #[test]
    fn a_broken_client_only_loses_its_connection() {
        let path = scratch("broken");
        let mut socket = FrameSocket::listen(&path).unwrap();
        let mut client = UnixStream::connect(&path).unwrap();
        // Accepted; then a header of another size
        assert!(socket.ready(Duration::from_millis(50)).unwrap().is_empty());
        let mut bytes = frame_bytes(b"RGBA", 1, 1, &[0, 0, 0, 255]);
        bytes[8] = 1;
        client.write_all(&bytes[..HEADER_BYTES]).unwrap();
        assert!(socket.ready(Duration::from_millis(50)).unwrap().is_empty());
        assert!(socket.client.is_none());
    }

    #[test]
    fn only_old_sockets_are_replaced() {
        let path = scratch("taken");
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, b"a file").unwrap();
        assert!(FrameSocket::listen(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"a file");
        std::fs::remove_file(&path).unwrap();
        drop(FrameSocket::listen(&path).unwrap());
        let old = FrameSocket::listen(&path).unwrap();
        // A socket left behind, as a killed lab leaves one
        core::mem::forget(old);
        drop(FrameSocket::listen(&path).unwrap());
    }
}
