//! A client of the software console's memory socket (`RYUJINX_MEM_SOCKET`,
//! `tools/emulator/README.md`): JSON lines over a Unix socket. The lab only
//! reads; the emulator's write operation, off by default, is RL's.
//!
//! [`GuestMemory::read`] asks for many ranges at once and hands the bytes back
//! in order, so what one read of the game costs is one round trip however many
//! values it holds.

use alloc::borrow::Cow;
use anyhow::{Context, Result, bail, ensure};
use core::time::Duration;
use serde::Deserialize;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

/// How long an answer may take before the connection counts as lost
const PATIENCE: Duration = Duration::from_secs(2);

/// The adapter's limit on a range; a request's is 1 MiB
const MAX_RANGE: u32 = 64 * 1024;

/// A module of the game as `info` lists it
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Module {
    /// Its name, `main` for the game's own
    pub name: String,
    /// Where it was loaded in the guest
    pub base: u64,
    /// SHA-256 of its source file, in hex
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Deserialize)]
struct InfoAnswer {
    #[serde(default)]
    modules: Vec<Module>,
    #[serde(default)]
    error: Option<String>,
}

/// A base64 text borrowed from the answer's line where it has no escapes (the
/// emulator's JSON writer escapes `+`)
#[derive(Deserialize)]
struct Text<'a>(#[serde(borrow)] Cow<'a, str>);

#[derive(Deserialize)]
struct ReadAnswer<'a> {
    #[serde(default)]
    f: Option<u64>,
    #[serde(default)]
    t_ns: Option<u64>,
    #[serde(default)]
    read_start_ns: Option<u64>,
    #[serde(default)]
    read_end_ns: Option<u64>,
    #[serde(default, borrow)]
    data: Vec<Option<Text<'a>>>,
    #[serde(default)]
    error: Option<String>,
}

/// What one read answered
#[derive(Default)]
pub struct Reply {
    /// The latest present when the read began, none before the first
    pub f: Option<u64>,
    /// When it was presented, ns on `CLOCK_MONOTONIC`
    pub t_ns: Option<u64>,
    /// When the copying began, ns on `CLOCK_MONOTONIC`
    pub read_start_ns: u64,
    /// When it ended
    pub read_end_ns: u64,
    /// Each range's place in `bytes`, none for an unmapped one
    spans: Vec<Option<(u32, u32)>>,
    bytes: Vec<u8>,
    /// The next range [`Reply::range`] gives
    at: usize,
}

impl Reply {
    /// Next range in the order asked for, none when it was unmapped
    pub fn range(&mut self) -> Option<&[u8]> {
        let span = self.spans.get(self.at).copied().flatten();
        self.at += 1;
        let (start, len) = span?;
        Some(&self.bytes[start as usize..(start + len) as usize])
    }

    /// Next range as a u64; none when unmapped
    pub fn next_u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.range()?.first_chunk()?.to_owned()))
    }

    /// Next range as an i32; none when unmapped
    pub fn next_i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.range()?.first_chunk()?.to_owned()))
    }

    /// Back to the first range, to read the reply again
    pub fn rewind(&mut self) {
        self.at = 0;
    }

    /// Bytes of guest memory the reply holds
    pub fn bytes(&self) -> usize {
        self.bytes.len()
    }
}

/// One connection to the memory socket
pub struct GuestMemory {
    writer: UnixStream,
    reader: BufReader<UnixStream>,
    /// The request being written, and the answer's line: kept for their room
    request: Vec<u8>,
    line: Vec<u8>,
}

impl GuestMemory {
    /// Connect to the socket at `path`
    pub fn connect(path: &Path) -> Result<Self> {
        let stream = UnixStream::connect(path)
            .with_context(|| format!("cannot connect to {}", path.display()))?;
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        Ok(Self {
            reader: BufReader::with_capacity(64 * 1024, stream.try_clone()?),
            writer: stream,
            request: Vec::new(),
            line: Vec::new(),
        })
    }

    /// Send what `request` holds and wait for the answer's line
    fn exchange(&mut self) -> Result<()> {
        self.writer.write_all(&self.request)?;
        self.line.clear();
        let n = self.reader.read_until(b'\n', &mut self.line)?;
        ensure!(n > 0, "the emulator closed the memory socket");
        Ok(())
    }

    /// The modules of the running game
    pub fn modules(&mut self) -> Result<Vec<Module>> {
        self.request.clear();
        self.request.extend_from_slice(b"{\"op\":\"info\"}\n");
        self.exchange()?;
        let answer: InfoAnswer =
            serde_json::from_slice(&self.line).context("the memory socket's info")?;
        if let Some(error) = answer.error {
            bail!("the memory socket: {error}");
        }
        Ok(answer.modules)
    }

    /// Read `ranges` (`(address, length)`) into `reply`
    pub fn read(&mut self, ranges: &[(u64, u32)], reply: &mut Reply) -> Result<()> {
        self.request.clear();
        self.request
            .extend_from_slice(b"{\"op\":\"read\",\"ranges\":[");
        for (i, (address, length)) in ranges.iter().enumerate() {
            debug_assert!(*length > 0 && *length <= MAX_RANGE);
            if i > 0 {
                self.request.push(b',');
            }
            write!(self.request, "[{address},{length}]")?;
        }
        self.request.extend_from_slice(b"]}\n");
        self.exchange()?;
        let answer: ReadAnswer<'_> =
            serde_json::from_slice(&self.line).context("the memory socket's read")?;
        if let Some(error) = answer.error {
            bail!("the memory socket: {error}");
        }
        ensure!(
            answer.data.len() == ranges.len(),
            "the memory socket answered {} ranges of {}",
            answer.data.len(),
            ranges.len()
        );
        reply.f = answer.f;
        reply.t_ns = answer.t_ns;
        reply.read_start_ns = answer.read_start_ns.unwrap_or(0);
        reply.read_end_ns = answer.read_end_ns.unwrap_or(0);
        reply.at = 0;
        reply.spans.clear();
        reply.bytes.clear();
        for (text, (_, length)) in answer.data.iter().zip(ranges) {
            let Some(text) = text else {
                reply.spans.push(None);
                continue;
            };
            let start = reply.bytes.len();
            decode_base64(text.0.as_bytes(), &mut reply.bytes)?;
            let got = reply.bytes.len() - start;
            ensure!(
                got == *length as usize,
                "the memory socket gave {got} bytes of {length}"
            );
            reply.spans.push(Some((start as u32, *length)));
        }
        Ok(())
    }
}

/// Append what a base64 text holds to `out`
pub fn decode_base64(text: &[u8], out: &mut Vec<u8>) -> Result<()> {
    let value = |c: u8| -> Result<u32> {
        Ok(u32::from(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => bail!("not base64: {c}"),
        }))
    };
    let text = text
        .strip_suffix(b"==")
        .or_else(|| text.strip_suffix(b"="))
        .unwrap_or(text);
    let (groups, rest) = text.as_chunks::<4>();
    for group in groups {
        let bits = value(group[0])? << 18
            | value(group[1])? << 12
            | value(group[2])? << 6
            | value(group[3])?;
        out.extend_from_slice(&bits.to_be_bytes()[1..]);
    }
    match *rest {
        [] => {}
        [a, b] => out.push((value(a)? << 2 | value(b)? >> 4) as u8),
        [a, b, c] => {
            let bits = value(a)? << 10 | value(b)? << 4 | value(c)? >> 2;
            out.extend_from_slice(&(bits as u16).to_be_bytes());
        }
        _ => bail!("base64 of a wrong length"),
    }
    Ok(())
}

/// A stand-in for the emulator's memory socket, serving bytes put into it
#[cfg(test)]
pub mod stand_in {
    use alloc::collections::BTreeMap;
    use alloc::sync::Arc;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Guest memory as regions by address, and the frame numbers answers carry
    #[derive(Default)]
    pub struct Guest {
        pub regions: Mutex<BTreeMap<u64, Vec<u8>>>,
        pub f: AtomicU64,
        pub requests: AtomicU64,
        /// The sha256 of `main`, and its base
        pub main: Mutex<(String, u64)>,
    }

    impl Guest {
        /// Put `bytes` at `address`, over a region begun there
        pub fn put(&self, address: u64, bytes: &[u8]) {
            self.regions.lock().unwrap().insert(address, bytes.to_vec());
        }

        /// Write `bytes` inside a region put before
        pub fn poke(&self, address: u64, bytes: &[u8]) {
            let mut regions = self.regions.lock().unwrap();
            let (start, region) = regions.range_mut(..=address).next_back().unwrap();
            let at = (address - start) as usize;
            region[at..at + bytes.len()].copy_from_slice(bytes);
        }

        fn read(&self, address: u64, length: usize) -> Option<Vec<u8>> {
            let regions = self.regions.lock().unwrap();
            let (start, region) = regions.range(..=address).next_back()?;
            let at = (address - start) as usize;
            region.get(at..at.checked_add(length)?).map(<[u8]>::to_vec)
        }
    }

    /// Base64, `+` escaped as the emulator's JSON writer does
    fn encode(bytes: &[u8]) -> String {
        const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let bits = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
            for i in 0..4 {
                if i <= chunk.len() {
                    match TABLE[(bits >> (18 - 6 * i) & 63) as usize] {
                        b'+' => out.push_str("\\u002B"),
                        c => out.push(c as char),
                    }
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    fn serve(guest: &Guest, stream: UnixStream) {
        let mut writer = stream.try_clone().unwrap();
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { return };
            let request: serde_json::Value = serde_json::from_str(&line).unwrap();
            let f = guest.f.load(Ordering::SeqCst);
            let t_ns = f * 16_666_667 + 1000;
            guest.requests.fetch_add(1, Ordering::SeqCst);
            let answer = if request["op"] == "info" {
                let (sha, base) = guest.main.lock().unwrap().clone();
                format!(
                    "{{\"title\":\"Splatoon 3\",\"modules\":[{{\"name\":\"main\",\"base\":{base},\
                     \"sha256\":\"{sha}\"}}],\"f\":{f},\"t_ns\":{t_ns}}}"
                )
            } else {
                let data: Vec<String> = request["ranges"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|range| {
                        let address = range[0].as_u64().unwrap();
                        let length = range[1].as_u64().unwrap() as usize;
                        guest
                            .read(address, length)
                            .map_or("null".into(), |bytes| format!("\"{}\"", encode(&bytes)))
                    })
                    .collect();
                format!(
                    "{{\"f\":{f},\"t_ns\":{t_ns},\"read_start_ns\":{},\"read_end_ns\":{},\
                     \"data\":[{}]}}",
                    t_ns + 500,
                    t_ns + 900,
                    data.join(",")
                )
            };
            if writer.write_all(answer.as_bytes()).is_err() || writer.write_all(b"\n").is_err() {
                return;
            }
        }
    }

    /// A path for a test's socket, free now
    pub fn socket_path(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("grizzco-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    /// Serve `guest` at `path`, on threads of their own
    pub fn listen(path: &Path) -> Arc<Guest> {
        let guest = Arc::new(Guest::default());
        let listener = UnixListener::bind(path).unwrap();
        let serving = Arc::clone(&guest);
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let guest = Arc::clone(&serving);
                std::thread::spawn(move || serve(&guest, stream));
            }
        });
        guest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::Ordering;

    #[test]
    fn base64_decodes_every_ending() {
        let decode = |text: &str| {
            let mut out = Vec::new();
            decode_base64(text.as_bytes(), &mut out).map(|()| out)
        };
        assert_eq!(decode("").unwrap(), b"");
        assert_eq!(decode("TQ==").unwrap(), b"M");
        assert_eq!(decode("TWE=").unwrap(), b"Ma");
        assert_eq!(decode("TWFu").unwrap(), b"Man");
        assert_eq!(decode("TWFuTQ==").unwrap(), b"ManM");
        assert_eq!(decode("+/+/").unwrap(), [0xFB, 0xFF, 0xBF]);
        assert!(decode("T").is_err());
        assert!(decode("T!==").is_err());
    }

    #[test]
    fn reads_come_back_in_order_with_their_numbers() {
        let path = stand_in::socket_path("guest-memory-reads");
        let guest = stand_in::listen(&path);
        guest.put(0x1000, &[0xFB, 0xEF, 0xBE, 1, 2, 3, 4, 5]);
        guest.f.store(7, Ordering::SeqCst);
        let mut memory = GuestMemory::connect(&path).unwrap();
        let mut reply = Reply::default();
        memory
            .read(&[(0x1000, 3), (0x9000, 4), (0x1003, 5)], &mut reply)
            .unwrap();
        assert_eq!(reply.f, Some(7));
        assert_eq!(reply.t_ns, Some(7 * 16_666_667 + 1000));
        assert_eq!(reply.read_end_ns - reply.read_start_ns, 400);
        assert_eq!(reply.bytes(), 8);
        // Base64 with a `+`, which the emulator's writer escapes
        assert_eq!(reply.range(), Some(&[0xFB, 0xEF, 0xBE][..]));
        assert_eq!(reply.range(), None);
        assert_eq!(reply.range(), Some(&[1, 2, 3, 4, 5][..]));
        reply.rewind();
        assert_eq!(reply.range(), Some(&[0xFB, 0xEF, 0xBE][..]));
    }

    #[test]
    fn modules_come_from_info() {
        let path = stand_in::socket_path("guest-memory-modules");
        let guest = stand_in::listen(&path);
        *guest.main.lock().unwrap() = ("abc".into(), 0x8506000);
        let mut memory = GuestMemory::connect(&path).unwrap();
        let modules = memory.modules().unwrap();
        assert_eq!(modules[0].name, "main");
        assert_eq!(modules[0].base, 0x8506000);
        assert_eq!(modules[0].sha256.as_deref(), Some("abc"));
    }
}
