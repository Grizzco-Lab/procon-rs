//! The frame socket's side of the viewer: frames in, the newest one kept
//!
//! The format is the one the lab's input `frames:` reads
//! (`grizzco-lab/src/studio/frame_socket.rs` describes it): a header of
//! [`HEADER_BYTES`], little-endian, with the magic, the pixel format, width,
//! height, the frame's number and when it was presented; then its pixels, top
//! row first. A reader listens and the emulator connects, reconnecting when
//! one appears.
//!
//! [`Newest`] holds one frame: a frame that came while the window was busy is
//! replaced, never queued, so the window can only be behind by the frame it
//! is drawing. Three buffers go round and pixels are never copied.

use std::io::{self, Read};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// What begins each frame
const MAGIC: &[u8; 4] = b"PCFR";

/// Bytes of a frame's header
const HEADER_BYTES: usize = 32;

/// The largest frame taken: a broken header must not ask for all the memory
const MAX_SIDE: u32 = 7680;

/// Pixel formats a client may send
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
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

    /// Bytes of a pixel
    pub fn bytes_per_pixel(self) -> usize {
        if self == Self::Yuyv { 2 } else { 4 }
    }
}

/// One frame's header
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub number: u64,
    /// When the emulator presented it, ns on `CLOCK_MONOTONIC`
    pub presented: u64,
}

impl Header {
    /// Read a header, which must begin with [`MAGIC`] and name a format and a
    /// size that can be
    fn parse(bytes: &[u8; HEADER_BYTES]) -> Option<Self> {
        if &bytes[..4] != MAGIC {
            return None;
        }
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let long = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        let (width, height) = (word(8), word(12));
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return None;
        }
        Some(Self {
            format: Format::parse(&bytes[4..8])?,
            width,
            height,
            number: long(16),
            presented: long(24),
        })
    }

    /// Bytes of its pixels
    fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * self.format.bytes_per_pixel()
    }
}

/// A frame with its pixels
pub struct Frame {
    pub header: Header,
    pub pixels: Vec<u8>,
    /// When its last byte arrived, ns on `CLOCK_MONOTONIC`
    pub received: u64,
}

/// `CLOCK_MONOTONIC` in ns, the clock of [`Header::presented`]
pub fn mono_ns() -> u64 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a timespec of ours; this clock always exists
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
    time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
}

/// The newest frame, between the socket's thread and the window's
#[derive(Default)]
pub struct Newest {
    frame: Mutex<Option<Frame>>,
    arrived: Condvar,
    /// Pixel buffers ready to be read into
    spare: Mutex<Vec<Vec<u8>>>,
}

impl Newest {
    /// Put a frame in; one nobody took yet goes back to the spares
    fn put(&self, frame: Frame) {
        let old = self.frame.lock().unwrap().replace(frame);
        self.arrived.notify_one();
        if let Some(old) = old {
            self.give_back(old.pixels);
        }
    }

    /// The frame that came since the last call, waiting up to `timeout`
    pub fn take(&self, timeout: Duration) -> Option<Frame> {
        let frame = self.frame.lock().unwrap();
        let (mut frame, _) = self
            .arrived
            .wait_timeout_while(frame, timeout, |frame| frame.is_none())
            .unwrap();
        frame.take()
    }

    /// A buffer the window is done with
    pub fn give_back(&self, pixels: Vec<u8>) {
        self.spare.lock().unwrap().push(pixels);
    }

    /// A buffer of `size` bytes
    fn buffer(&self, size: usize) -> Vec<u8> {
        let mut pixels = self.spare.lock().unwrap().pop().unwrap_or_default();
        pixels.resize(size, 0);
        pixels
    }
}

/// Listen at `path`, which only this user can reach. A socket left there by an
/// earlier run goes; nothing else is ever removed.
pub fn listen(path: &Path) -> io::Result<UnixListener> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() {
            return Err(io::Error::other(format!(
                "{} exists and is no socket",
                path.display()
            )));
        }
        std::fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Read one client's frames into `newest` until it goes or breaks the format
fn read_client(mut stream: UnixStream, newest: &Newest) -> io::Result<()> {
    let mut bytes = [0u8; HEADER_BYTES];
    loop {
        stream.read_exact(&mut bytes)?;
        let header = Header::parse(&bytes).ok_or_else(|| io::Error::other("not a frame header"))?;
        let mut pixels = newest.buffer(header.bytes());
        stream.read_exact(&mut pixels)?;
        newest.put(Frame {
            header,
            pixels,
            received: mono_ns(),
        });
    }
}

/// Serve clients one after another, for as long as the process runs. The last
/// frame stays in the window while none is connected.
pub fn serve(listener: UnixListener, newest: &Newest) {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                println!("A console connected");
                if let Err(e) = read_client(stream, newest) {
                    println!("The console left: {e}");
                }
            }
            Err(e) => eprintln!("Cannot accept a console: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn header_bytes(format: &[u8; 4], width: u32, height: u32, number: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(format);
        bytes.extend_from_slice(&width.to_le_bytes());
        bytes.extend_from_slice(&height.to_le_bytes());
        bytes.extend_from_slice(&number.to_le_bytes());
        bytes.extend_from_slice(&(number * 1000).to_le_bytes());
        bytes
    }

    fn parsed(bytes: &[u8]) -> Option<Header> {
        Header::parse(bytes.try_into().unwrap())
    }

    /// A folder only this test uses
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("frame-viewer-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("frames.sock")
    }

    #[test]
    fn headers_read_as_the_lab_reads_them() {
        let header = parsed(&header_bytes(b"BGRA", 1920, 1080, 7)).unwrap();
        assert_eq!(header.format, Format::Bgra);
        assert_eq!((header.width, header.height), (1920, 1080));
        assert_eq!((header.number, header.presented), (7, 7000));
        assert_eq!(header.bytes(), 1920 * 1080 * 4);
        let yuyv = parsed(&header_bytes(b"YUYV", 4, 2, 0)).unwrap();
        assert_eq!(yuyv.bytes(), 16);
    }

    #[test]
    fn broken_headers_are_refused() {
        let mut magic = header_bytes(b"RGBA", 4, 2, 0);
        magic[0] = b'X';
        assert_eq!(parsed(&magic), None);
        assert_eq!(parsed(&header_bytes(b"NV12", 4, 2, 0)), None);
        assert_eq!(parsed(&header_bytes(b"RGBA", 0, 2, 0)), None);
        assert_eq!(parsed(&header_bytes(b"RGBA", 4, 100_000, 0)), None);
    }

    #[test]
    fn only_the_newest_frame_is_kept_and_buffers_go_round() {
        let newest = Newest::default();
        let frame = |number| Frame {
            header: parsed(&header_bytes(b"RGBA", 1, 1, number)).unwrap(),
            pixels: vec![number as u8; 4],
            received: 0,
        };
        assert!(newest.take(Duration::ZERO).is_none());
        newest.put(frame(1));
        newest.put(frame(2));
        let taken = newest.take(Duration::ZERO).unwrap();
        assert_eq!(taken.header.number, 2);
        assert!(newest.take(Duration::ZERO).is_none());
        // The frame replaced is the next one read into
        assert_eq!(newest.buffer(4), vec![1; 4]);
        newest.give_back(taken.pixels);
        assert_eq!(newest.buffer(8), vec![2, 2, 2, 2, 0, 0, 0, 0]);
    }

    #[test]
    fn a_client_is_read_and_the_next_one_too() {
        let path = scratch("clients");
        let listener = listen(&path).unwrap();
        let newest = std::sync::Arc::new(Newest::default());
        let serving = std::sync::Arc::clone(&newest);
        std::thread::spawn(move || serve(listener, &serving));
        for number in [3, 4] {
            let mut client = UnixStream::connect(&path).unwrap();
            let mut bytes = header_bytes(b"RGBA", 2, 1, number);
            bytes.extend_from_slice(&[number as u8; 8]);
            client.write_all(&bytes).unwrap();
            let frame = newest.take(Duration::from_secs(5)).unwrap();
            assert_eq!(frame.header.number, number);
            assert_eq!(frame.pixels, vec![number as u8; 8]);
            assert!(frame.received > 0);
        }
    }

    #[test]
    fn only_old_sockets_are_replaced() {
        let path = scratch("taken");
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, b"a file").unwrap();
        assert!(listen(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"a file");
        std::fs::remove_file(&path).unwrap();
        drop(listen(&path).unwrap());
        // The socket left behind by the one before
        assert!(path.exists());
        drop(listen(&path).unwrap());
    }
}
