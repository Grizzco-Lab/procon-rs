//! The console's sound, for the recordings and the Studio's Sound toggle
//!
//! A small ffmpeg reads the PulseAudio source (the capture card's sound
//! device, or the monitor of a software console's own sink) while it is
//! wanted ([`Audio::want`]: while the lab reads the picture, so a capture card
//! that nobody watches, or that rests, is not read at all) as raw 48 kHz
//! stereo, in 10 ms chunks stamped with their arrival. The last two
//! seconds are kept, so a recording can start its sound at the sample that
//! arrived with its first video frame, however late that frame is; from then
//! on chunks stream straight to its encoder. The video file then holds both
//! tracks, both starting at time 0.
//!
//! The chunks also go to whoever listens live ([`Audio::listen`]), a slow
//! listener only losing its own. A source that is not there yet (a console not
//! started) is tried again every 3 s and said once, not every time.
//!
//! The source follows the Studio's input ([`Audio::set_source`],
//! [`crate::studio::route`]): another one ends the running ffmpeg and
//! forgets what the last one said.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use anyhow::{Context, Result};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use core::time::Duration;
use procon_core::dump::unix_ms;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::thread;
use tokio::sync::broadcast;

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u32 = 2;
/// Bytes per sample frame: 16-bit samples for each channel
const FRAME_BYTES: usize = 2 * CHANNELS as usize;
/// Chunk the grabber hands over at once
const CHUNK_MS: u64 = 10;
const CHUNK_BYTES: usize = (SAMPLE_RATE as u64 * CHUNK_MS / 1000) as usize * FRAME_BYTES;
/// Sound kept for a recording whose first frame is still on its way
const HISTORY_MS: u64 = 2000;
/// Chunks a live listener may fall behind by before it loses some
const LISTENER_CHUNKS: usize = 32;
/// How often a reader nobody wants looks whether it is wanted again
const WANT_EVERY: Duration = Duration::from_millis(50);

/// A chunk of samples and the Unix µs its last sample arrived
struct Chunk {
    arrived_us: u64,
    data: Arc<Vec<u8>>,
}

#[derive(Default)]
struct Inner {
    history: VecDeque<Chunk>,
    /// Encoder input of the recording being made, once its sound started
    sink: Option<SyncSender<Arc<Vec<u8>>>>,
}

/// The console's sound; clones share it
#[derive(Clone)]
pub struct Audio {
    inner: Arc<Mutex<Inner>>,
    /// The PulseAudio source read, "" for none ([`Audio::set_source`])
    source: Arc<Mutex<String>>,
    /// Unix ms of the latest chunk
    last_chunk_ms: Arc<AtomicU64>,
    /// The sources sound has arrived from since the lab started
    heard: Arc<Mutex<Vec<String>>>,
    /// Process id of the running ffmpeg, 0 if none
    pid: Arc<AtomicU32>,
    /// Set on exit: ffmpeg is stopped and not restarted
    stopped: Arc<AtomicBool>,
    /// The source is read only while this is set ([`Audio::want`])
    wanted: Arc<AtomicBool>,
    /// No sound since the last failure, which has been said
    failing: Arc<AtomicBool>,
    /// Live listeners
    live: broadcast::Sender<Arc<Vec<u8>>>,
}

impl Audio {
    fn new() -> Self {
        Self {
            inner: Arc::default(),
            source: Arc::default(),
            last_chunk_ms: Arc::default(),
            heard: Arc::default(),
            pid: Arc::default(),
            stopped: Arc::default(),
            wanted: Arc::default(),
            failing: Arc::default(),
            live: broadcast::channel(LISTENER_CHUNKS).0,
        }
    }

    /// Read `source` (a PulseAudio source name, "" for none) whenever it is
    /// wanted, restarting ffmpeg if it exits meanwhile
    pub fn start(source: String) -> Self {
        let audio = Audio::new();
        *audio.source.lock().unwrap() = source;
        let reader = audio.clone();
        thread::spawn(move || {
            while !reader.stopped.load(Ordering::Relaxed) {
                let source = reader.source();
                if !reader.wanted.load(Ordering::Relaxed) || source.is_empty() {
                    thread::sleep(WANT_EVERY);
                    continue;
                }
                if let Err(e) = reader.grab(&source)
                    && !reader.stopped.load(Ordering::Relaxed)
                    && reader.wanted.load(Ordering::Relaxed)
                    && reader.source() == source
                {
                    let said = reader.failing.swap(true, Ordering::Relaxed);
                    let level = if said {
                        log::Level::Debug
                    } else {
                        log::Level::Warn
                    };
                    log::log!(level, "Audio capture from {}: {:#}", source, e);
                    thread::sleep(Duration::from_secs(3));
                }
            }
        });
        audio
    }

    /// The source read, "" for none
    pub fn source(&self) -> String {
        self.source.lock().unwrap().clone()
    }

    /// Read `source` from now on ("" for none): the running ffmpeg ends, and
    /// what the last source said is forgotten, so [`Audio::live`] and the
    /// sound a recording starts with are the new one's. Not while a
    /// recording takes the sound (the Studio changes no input then).
    pub fn set_source(&self, source: &str) {
        let mut now = self.source.lock().unwrap();
        if *now == source {
            return;
        }
        log::info!(
            "Sound from {}",
            if source.is_empty() { "nowhere" } else { source }
        );
        *now = String::from(source);
        drop(now);
        self.kill();
        self.last_chunk_ms.store(0, Ordering::Relaxed);
        self.failing.store(false, Ordering::Relaxed);
        self.inner.lock().unwrap().history.clear();
    }

    /// Read the source from now on, or stop reading it at once (so its
    /// device can rest)
    pub fn want(&self, wanted: bool) {
        if self.wanted.swap(wanted, Ordering::Relaxed) == wanted || wanted {
            return;
        }
        self.kill();
    }

    /// End the running ffmpeg, if any. SIGKILL: one waiting for sound that
    /// does not come (a capture card whose console sleeps sends none) acts
    /// on SIGTERM only once some arrives, and so never; it writes nothing
    /// worth finishing.
    fn kill(&self) {
        let pid = self.pid.swap(0, Ordering::Relaxed);
        if pid != 0 {
            // SAFETY: signals only the ffmpeg this handle started
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
        }
    }

    /// Hear the chunks from now on, each `CHUNK_MS` of s16le stereo
    pub fn listen(&self) -> broadcast::Receiver<Arc<Vec<u8>>> {
        self.live.subscribe()
    }

    /// Stop reading for good, before the lab exits: ffmpeg runs in its own
    /// process group, so a terminal's Ctrl+C does not reach it
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.kill();
    }

    /// Sound arrived within the last second
    pub fn live(&self) -> bool {
        unix_ms().saturating_sub(self.last_chunk_ms.load(Ordering::Relaxed)) < 1000
    }

    /// Sound has arrived from this source since the lab started: it is
    /// there, and comes back once wanted again
    pub fn heard(&self) -> bool {
        let source = self.source();
        self.heard.lock().unwrap().contains(&source)
    }

    /// Stream sound to a recording encoder, starting with the sample that
    /// arrived at Unix ms `start_ms`; returns the Unix ms of that sample, or
    /// `None` when there is no sound to give
    pub fn begin(&self, sink: SyncSender<Arc<Vec<u8>>>, start_ms: u64) -> Option<u64> {
        if !self.live() {
            return None;
        }
        let start_us = start_ms * 1000;
        let chunk_us = CHUNK_MS * 1000;
        let mut inner = self.inner.lock().unwrap();
        // The chunk holding start_ms and all after it; the first is cut at that sample
        let mut started = None;
        for chunk in inner.history.iter().filter(|c| c.arrived_us > start_us) {
            let data = match started {
                Some(_) => Arc::clone(&chunk.data),
                None => {
                    let first_us = chunk.arrived_us.saturating_sub(chunk_us);
                    let skip_frames =
                        start_us.saturating_sub(first_us) * SAMPLE_RATE as u64 / 1_000_000;
                    let skip = (skip_frames as usize * FRAME_BYTES).min(chunk.data.len());
                    started = Some(first_us.max(start_us) / 1000);
                    Arc::new(chunk.data[skip..].to_vec())
                }
            };
            if sink.try_send(data).is_err() {
                return None;
            }
        }
        inner.sink = Some(sink);
        // Nothing arrived since start_ms yet: the sound starts with the next chunk
        Some(started.unwrap_or(start_ms))
    }

    /// Stop streaming to the recording, which ends its sound input
    pub fn end(&self) {
        self.inner.lock().unwrap().sink = None;
    }

    /// Run one ffmpeg reading `source`, until it exits
    fn grab(&self, source: &str) -> Result<()> {
        let mut child = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-nostats", "-loglevel", "error"])
            // Small fragments, so chunks arrive as the sound does
            .args(["-f", "pulse", "-fragment_size", &CHUNK_BYTES.to_string()])
            .args(["-i", source])
            .args(["-f", "s16le", "-ar", &SAMPLE_RATE.to_string()])
            .args(["-ac", &CHANNELS.to_string(), "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .context("cannot run ffmpeg")?;
        self.pid.store(child.id(), Ordering::Relaxed);
        let mut stdout = child.stdout.take().context("no ffmpeg stdout")?;
        if let Some(stderr) = child.stderr.take() {
            let stopped = Arc::clone(&self.stopped);
            let wanted = Arc::clone(&self.wanted);
            let failing = Arc::clone(&self.failing);
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    // Complaints about the closed pipe while exiting or
                    // stopping are expected, and a source still missing has
                    // been said
                    if !stopped.load(Ordering::Relaxed)
                        && wanted.load(Ordering::Relaxed)
                        && !failing.load(Ordering::Relaxed)
                    {
                        log::warn!("ffmpeg (audio): {}", line);
                    }
                }
            });
        }
        let mut chunk = vec![0u8; CHUNK_BYTES];
        let mut first = true;
        // Wanted no more: stop, even if the signal came before the pid was
        // known; another source: what this one still says is not kept
        while self.wanted.load(Ordering::Relaxed) && stdout.read_exact(&mut chunk).is_ok() {
            if *self.source.lock().unwrap() != source {
                break;
            }
            let now_ms = unix_ms();
            self.last_chunk_ms.store(now_ms, Ordering::Relaxed);
            self.failing.store(false, Ordering::Relaxed);
            if core::mem::take(&mut first) {
                log::info!("Capturing audio from {}", source);
                let mut heard = self.heard.lock().unwrap();
                if !heard.iter().any(|heard| heard == source) {
                    heard.push(String::from(source));
                }
            }
            let data = Arc::new(chunk.clone());
            // No listener is no error
            let _ = self.live.send(Arc::clone(&data));
            let mut inner = self.inner.lock().unwrap();
            if let Some(sink) = &inner.sink
                && let Err(TrySendError::Disconnected(_)) = sink.try_send(Arc::clone(&data))
            {
                inner.sink = None;
            }
            inner.history.push_back(Chunk {
                arrived_us: now_ms * 1000,
                data,
            });
            while inner
                .history
                .front()
                .is_some_and(|c| c.arrived_us + HISTORY_MS * 1000 < now_ms * 1000)
            {
                inner.history.pop_front();
            }
        }
        self.pid.store(0, Ordering::Relaxed);
        let _ = child.kill();
        let status = child.wait()?;
        anyhow::bail!("ffmpeg exited ({status})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::broadcast::error::TryRecvError;

    #[test]
    fn another_source_is_heard_afresh() {
        let audio = Audio::new();
        audio.set_source("card.monitor");
        // As a grab of it does
        audio.last_chunk_ms.store(unix_ms(), Ordering::Relaxed);
        audio
            .heard
            .lock()
            .unwrap()
            .push(String::from("card.monitor"));
        assert!(audio.live() && audio.heard());

        audio.set_source("console.monitor");
        assert!(!audio.live() && !audio.heard());
        // Back to the first: it was there, so a recording plans its sound
        audio.set_source("card.monitor");
        assert!(!audio.live() && audio.heard());
        assert_eq!(audio.source(), "card.monitor");
    }

    #[test]
    fn a_slow_listener_only_loses_its_own() {
        let audio = Audio::new();
        // Nobody listening holds nothing up
        assert!(audio.live.send(Arc::new(vec![0])).is_err());

        let mut slow = audio.listen();
        for chunk in 0..LISTENER_CHUNKS * 2 {
            let mut quick = audio.listen();
            audio.live.send(Arc::new(vec![chunk as u8])).unwrap();
            assert_eq!(*quick.try_recv().unwrap(), vec![chunk as u8]);
        }
        // It hears that it fell behind, then the newest chunks
        assert!(matches!(slow.try_recv(), Err(TryRecvError::Lagged(_))));
        assert_eq!(*slow.try_recv().unwrap(), vec![LISTENER_CHUNKS as u8]);
    }
}
