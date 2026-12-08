//! The sessions under the Inkspector's root, kept in memory and in an
//! index file at the root, [`INDEX_FILE`]
//!
//! The root may be a network mount (rclone on Dropbox) where a file the
//! mount's cache lacks is a download of about a second: reading every
//! session's `session.json` took a minute and a half for 98 sessions, and
//! four apps and the Studio's checklist need every session's summary. So
//! the summaries are kept, in memory and in the index, and a request
//! answers at once with them as they are (`refreshing` while they are read
//! again), and `202` while there are none yet (no index, and the root's
//! first reading under way), which the page asks again:
//!
//! - When the lab starts ([`Sessions::open`]) or the root changes, a thread
//!   reads the index, one file, and serves it at once; then it lists the
//!   root once and reads only the folders the index lacks, [`READERS`] at
//!   once, drops the entries whose folder is gone, and rewrites the index
//!   if anything changed. Without an index, or with one of a version this
//!   lab does not know or that does not read, every session is read, then
//!   the index written.
//! - Every write of the lab ([`Sessions::written`]: a recording's
//!   `session.json`, markers saved from the Studio or the Inkspector, the
//!   bot's records) reads that session again and rewrites the index at
//!   once.
//! - Every [`REFRESH_EVERY`], a full refresh checks every session again:
//!   those whose `session.json` changed size or time, and those the index
//!   lacks, are read again, and the index is rewritten if anything changed.
//!
//! # The index
//!
//! `<root>/all_sessions.jsonl`, JSON lines: first `{"version":2}`
//! ([`INDEX_VERSION`]), then one line per session, newest first (folder
//! names in reverse order), a [`Listed`]:
//!
//! - `name`: the session's folder name
//! - `size`, `modified_ms`: its `session.json`'s size in bytes and
//!   modification time (Unix ms) when it was read
//! - `probed`: `[height, fps]` of its first video, read from the video's
//!   header for an older `session.json` without them; absent otherwise
//! - `bot`: `true` when its `session.json` holds the Studio's record of the
//!   bot's plays (`bot`, [`crate::studio::BotRecord`]), a run of AgentZero's
//!   policy, which AgentZero never trains on; absent otherwise
//! - `session`: its `session.json` as `gameplay-data` reads it
//!   ([`SessionInfo`]; what that model does not know, such as `bot`, is
//!   left out)
//!
//! It is written whole into a temporary file beside it, then renamed over
//! it ([`write_atomic`]), one write at a time, only when its text changed,
//! and never for a folder without sessions. Only a running lab writes it:
//! `grizzco-lab sample` and the CLIs never do. Its other readers only read
//! it, each the version it knows, and read every `session.json` as before
//! without one: the knowledge tools' recorded examples
//! (`cuttlefish::tools::Library`: the markers, read again when the index
//! changes) and AgentZero's `agentzero-refresh` (`bot` and `session`, for
//! each line whose `session.json` still has its `size` and `modified_ms`).

use crate::inspect::objects::write_atomic;
use alloc::collections::BTreeMap;
use alloc::sync::{Arc, Weak};
use anyhow::{Context, Result, bail, ensure};
use core::sync::atomic::{AtomicUsize, Ordering};
use core::time::Duration;
use gameplay_data::session::{SESSION_FILE, SessionInfo};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Instant, SystemTime};

/// The index of the sessions, in their root (see the module docs)
pub const INDEX_FILE: &str = "all_sessions.jsonl";

/// The index's format, its first line's `version`: an index of another
/// version is read as none (every session read, then the index rewritten).
/// 2 since each line says whether its session is a bot run (`bot`), which a
/// line of version 1 leaves out whatever the session holds
pub const INDEX_VERSION: u64 = 2;

/// How often every session is checked again (a full refresh)
pub const REFRESH_EVERY: Duration = Duration::from_secs(30 * 60);

/// How often the keeper thread looks whether a full refresh is due
const TICK: Duration = Duration::from_secs(60);

/// Session folders read at once
const READERS: usize = 16;

/// A session as listed, one line of the index: its folder's name, its
/// `session.json` with that file's size and time when it was read, the
/// height and rate of its first video when `session.json` lacks them (older
/// recordings, probed when listed), and whether it is a bot run
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub name: String,
    /// Bytes of its `session.json` when it was read
    pub size: u64,
    /// Modification time of its `session.json` when it was read, Unix ms
    pub modified_ms: u64,
    /// `(height, fps)` of the first video, for a `session.json` without them
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probed: Option<(u32, f64)>,
    /// Its `session.json` holds the Studio's record of the bot's plays
    /// (`bot`, [`crate::studio::BotRecord`], which [`SessionInfo`] leaves
    /// out): a run of AgentZero's policy, all of it or a stretch of a
    /// recording, never trained on
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub bot: bool,
    /// Its `session.json`
    #[serde(rename = "session")]
    pub info: SessionInfo,
}

/// Reads a video's header: its `(height, fps)`
pub type ProbeVideo = Box<dyn Fn(&Path) -> Result<(u32, f64)> + Send + Sync>;

/// The sessions as kept (see the module docs)
pub struct Sessions {
    probe: ProbeVideo,
    state: Mutex<State>,
    /// Signalled when a reading has a listing, and when it ends
    read: Condvar,
    /// Held while a session the lab wrote is read again and while the index
    /// is written: one at a time, each index of the listing as it is then
    saving: Mutex<()>,
}

struct State {
    /// The listing, newest first; none until the index or the root was
    /// first read
    listed: Option<Arc<Vec<Listed>>>,
    /// The root the listing is of
    root: PathBuf,
    /// When the root was last checked whole, for the next full refresh
    checked_at: Option<Instant>,
    /// A reading is under way
    reading: bool,
    /// The sessions the lab wrote while the reading was under way, by
    /// name: they win over what it read, which may be of before
    written: BTreeMap<String, Listed>,
    /// The index's text as last read or written; none while there is none
    saved: Option<String>,
    /// Why the first reading failed, told to the next request
    error: Option<String>,
}

impl Sessions {
    /// Sessions kept for the root asked for (none yet: [`Sessions::open`]
    /// starts reading one), and a keeper thread that refreshes them every
    /// [`REFRESH_EVERY`] for as long as they are kept
    pub fn new(probe: ProbeVideo) -> Arc<Self> {
        let sessions = Arc::new(Self {
            probe,
            state: Mutex::new(State {
                listed: None,
                root: PathBuf::new(),
                checked_at: None,
                reading: false,
                written: BTreeMap::new(),
                saved: None,
                error: None,
            }),
            read: Condvar::new(),
            saving: Mutex::new(()),
        });
        let kept = Arc::downgrade(&sessions);
        std::thread::spawn(move || keep(&kept));
        sessions
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Start reading `root` on a thread now, its index first, so that the
    /// first request finds its sessions (the lab's start)
    pub fn open(self: &Arc<Self>, root: &Path) {
        let mut state = self.lock();
        switch(&mut state, root);
        if state.listed.is_none() && !state.reading {
            self.read_on_a_thread(&mut state);
        }
    }

    /// The listing of `root` as it is and whether it is being read again,
    /// at once; none while there is none yet, which a thread reads now (a
    /// request answers `202`: ask again)
    pub fn rows(self: &Arc<Self>, root: &Path) -> Result<Option<(Arc<Vec<Listed>>, bool)>> {
        let mut state = self.lock();
        switch(&mut state, root);
        if let Some(listed) = &state.listed {
            return Ok(Some((Arc::clone(listed), state.reading)));
        }
        if let Some(e) = state.error.take() {
            bail!("{e}");
        }
        if !state.reading {
            self.read_on_a_thread(&mut state);
        }
        Ok(None)
    }

    /// The listing, waiting while there is none yet (for a change that must
    /// see every session)
    pub fn rows_read(self: &Arc<Self>, root: &Path) -> Result<Arc<Vec<Listed>>> {
        loop {
            if let Some((rows, _)) = self.rows(root)? {
                return Ok(rows);
            }
            let state = self.lock();
            if state.reading && state.listed.is_none() {
                drop(self.read.wait(state).unwrap());
            }
        }
    }

    /// The lab wrote the `session.json` of session folder `dir` (a
    /// recording, markers, the bot's record): its entry is read again and
    /// the index rewritten at once. A session the listing lacks joins it; a
    /// folder of another root is none of its sessions.
    pub fn written(&self, dir: &Path) {
        let root = self.lock().root.clone();
        let Some(name) = dir.file_name().and_then(|name| name.to_str()) else {
            return;
        };
        if !in_root(dir, &root) {
            return;
        }
        // Read under the lock of saving, so that of two writes of a session
        // the later one's reading is kept
        let saving = self.saving.lock().unwrap();
        let Some(listed) = read_one(&root, name, &self.probe) else {
            return;
        };
        {
            let mut state = self.lock();
            if state.root != root {
                return;
            }
            if state.reading {
                state.written.insert(listed.name.clone(), listed.clone());
            }
            let Some(rows) = &state.listed else {
                // The first reading, under way, takes it as it ends
                return;
            };
            let mut rows = Vec::clone(rows);
            put(&mut rows, listed);
            state.listed = Some(Arc::new(rows));
        }
        self.save(&saving);
    }

    /// Check every session again now, on a thread, unless a reading is
    /// under way or nothing was listed yet (a full refresh)
    fn refresh(self: &Arc<Self>) {
        let mut state = self.lock();
        if state.listed.is_some() && !state.reading {
            self.read_on_a_thread(&mut state);
        }
    }

    /// Read the root on a thread of its own (no reading is under way)
    fn read_on_a_thread(self: &Arc<Self>, state: &mut State) {
        state.reading = true;
        state.written.clear();
        let root = state.root.clone();
        let sessions = Arc::clone(self);
        std::thread::spawn(move || sessions.read_root(&root));
    }

    /// Read `root` (the caller set `reading`): while nothing is listed, its
    /// index first, served at once, then the folders it lacks; else every
    /// folder, those whose `session.json` changed read again. The reading
    /// ends once the index holds what it found.
    fn read_root(&self, root: &Path) {
        let started = Instant::now();
        let first = self.lock().listed.is_none();
        if first {
            let (text, indexed) = read_index(root);
            let mut state = self.lock();
            if state.root == root {
                state.saved = text;
                if let Some(rows) = indexed {
                    log::debug!(
                        "Read {} sessions from {INDEX_FILE} in {} ms",
                        rows.len(),
                        started.elapsed().as_millis()
                    );
                    state.listed = Some(Arc::new(rows));
                    // A wait for the first listing ends here
                    self.read.notify_all();
                }
            }
        }
        let known = self.lock().listed.clone().unwrap_or_default();
        let result = check(root, &known, !first, &self.probe);
        {
            let mut state = self.lock();
            // Unless the root moved meanwhile: this reading is of the folder
            // before then
            if state.root == root {
                state.checked_at = Some(Instant::now());
                let written = core::mem::take(&mut state.written);
                match result {
                    Ok((mut rows, read)) => {
                        for listed in written.into_values() {
                            put(&mut rows, listed);
                        }
                        log::debug!(
                            "Listed {} sessions in {} ms, {read} of them read",
                            rows.len(),
                            started.elapsed().as_millis()
                        );
                        state.listed = Some(Arc::new(rows));
                        state.error = None;
                        self.read.notify_all();
                    }
                    Err(e) => {
                        log::warn!("Could not list the sessions: {:#}", e);
                        if state.listed.is_none() {
                            state.error = Some(format!("{e:#}"));
                        }
                    }
                }
            }
        }
        self.save(&self.saving.lock().unwrap());
        self.lock().reading = false;
        self.read.notify_all();
    }

    /// Write the index of the listing as it is now, if its text changed;
    /// none is made for a folder without sessions (the caller holds
    /// `saving`)
    fn save(&self, _saving: &MutexGuard<'_, ()>) {
        let (root, listed) = {
            let state = self.lock();
            let Some(listed) = state.listed.clone() else {
                return;
            };
            if listed.is_empty() && state.saved.is_none() {
                return;
            }
            (state.root.clone(), listed)
        };
        let text = index_text(&listed);
        if self.lock().saved.as_ref() == Some(&text) {
            return;
        }
        let path = root.join(INDEX_FILE);
        let started = Instant::now();
        match write_atomic(&path, text.as_bytes()) {
            Ok(()) => {
                log::debug!(
                    "Wrote {} ({} sessions) in {} ms",
                    path.display(),
                    listed.len(),
                    started.elapsed().as_millis()
                );
                let mut state = self.lock();
                if state.root == root {
                    state.saved = Some(text);
                }
            }
            Err(e) => log::warn!("Could not write the sessions' index: {:#}", e),
        }
    }
}

/// Another root than the listing's: what was listed is not of it
fn switch(state: &mut State, root: &Path) {
    if state.root != root {
        state.listed = None;
        state.checked_at = None;
        state.written.clear();
        state.saved = None;
        state.error = None;
        state.root = root.to_path_buf();
    }
}

/// Every [`TICK`], a full refresh when one is due, for as long as the
/// sessions are kept
fn keep(sessions: &Weak<Sessions>) {
    loop {
        std::thread::sleep(TICK);
        let Some(sessions) = sessions.upgrade() else {
            return;
        };
        let due = sessions
            .lock()
            .checked_at
            .is_some_and(|at| at.elapsed() >= REFRESH_EVERY);
        if due {
            sessions.refresh();
        }
    }
}

/// Every session under `root` (a folder holding a `session.json`), newest
/// first, and how many were read: of those `known` lists whose folder is
/// still there, each is kept as it is unless `look`, then only while its
/// `session.json` has the same size and time; the others are read,
/// [`READERS`] at once
fn check(
    root: &Path,
    known: &[Listed],
    look: bool,
    probe: &ProbeVideo,
) -> Result<(Vec<Listed>, usize)> {
    let entries =
        std::fs::read_dir(root).with_context(|| format!("cannot list {}", root.display()))?;
    let names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    let known: BTreeMap<&str, &Listed> = known
        .iter()
        .map(|listed| (listed.name.as_str(), listed))
        .collect();
    let mut kept = Vec::new();
    let mut unsure = Vec::new();
    for name in &names {
        match known.get(name.as_str()) {
            Some(&listed) if !look => kept.push(listed.clone()),
            _ => unsure.push(name.as_str()),
        }
    }
    let next = AtomicUsize::new(0);
    let read = AtomicUsize::new(0);
    let found = Mutex::new(kept);
    std::thread::scope(|scope| {
        for _ in 0..READERS.min(unsure.len()) {
            scope.spawn(|| {
                while let Some(&name) = unsure.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let unchanged = known.get(name).copied().filter(|listed| {
                        stamp(&root.join(name).join(SESSION_FILE))
                            == Some((listed.size, listed.modified_ms))
                    });
                    let listed = match unchanged {
                        Some(listed) => Some(listed.clone()),
                        None => read_one(root, name, probe).inspect(|_| {
                            read.fetch_add(1, Ordering::Relaxed);
                        }),
                    };
                    if let Some(listed) = listed {
                        found.lock().unwrap().push(listed);
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort_unstable_by(|a, b| b.name.cmp(&a.name));
    Ok((found, read.into_inner()))
}

/// Size and modification time (Unix ms) of `file`, if it is one
fn stamp(file: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(file).ok().filter(|meta| meta.is_file())?;
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_millis() as u64);
    Some((meta.len(), modified_ms))
}

/// Session `name` under `root`, if its folder holds a readable
/// `session.json` (an older one without its video's height and rate has
/// the first video's header read; one whose video cannot be read is left
/// out, as before)
fn read_one(root: &Path, name: &str, probe: &ProbeVideo) -> Option<Listed> {
    let dir = root.join(name);
    let file = dir.join(SESSION_FILE);
    let (size, modified_ms) = stamp(&file)?;
    let (info, bot) = read_session(&file)
        .inspect_err(|e| log::warn!("Skipping session {name}: {:#}", e))
        .ok()?;
    let video = &info.video;
    let probed = match (video.height, video.fps, video.segments.first()) {
        (Some(_), Some(_), _) | (_, _, None) => None,
        (_, _, Some(first)) => Some(
            probe(&dir.join(&first.file))
                .inspect_err(|e| log::warn!("Skipping session {name}: {:#}", e))
                .ok()?,
        ),
    }
    // A rate that is no number (`0/0`) is not kept: JSON cannot hold it
    .filter(|(_, fps)| fps.is_finite());
    Some(Listed {
        name: name.to_string(),
        size,
        modified_ms,
        probed,
        bot,
        info,
    })
}

/// A `session.json` as `gameplay-data` reads it, and whether it holds the
/// Studio's record of the bot's plays (`bot`)
fn read_session(file: &Path) -> Result<(SessionInfo, bool)> {
    let text =
        std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))?;
    let value: Value =
        serde_json::from_str(&text).with_context(|| format!("cannot parse {}", file.display()))?;
    let info = SessionInfo::deserialize(&value)
        .with_context(|| format!("cannot parse {}", file.display()))?;
    let bot = value.get("bot").is_some_and(|record| !record.is_null());
    Ok((info, bot))
}

/// Put `listed` into `rows` (newest first), in place of the entry of its
/// name
fn put(rows: &mut Vec<Listed>, listed: Listed) {
    match rows.iter_mut().find(|row| row.name == listed.name) {
        Some(row) => *row = listed,
        None => {
            let at = rows.partition_point(|row| row.name > listed.name);
            rows.insert(at, listed);
        }
    }
}

/// Whether session folder `dir` is in `root`, however either is spelled
fn in_root(dir: &Path, root: &Path) -> bool {
    let Some(parent) = dir.parent() else {
        return false;
    };
    // A folder named without one is in the working folder
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    parent == root
        || matches!(
            (parent.canonicalize(), root.canonicalize()),
            (Ok(a), Ok(b)) if a == b
        )
}

/// The index at `root`: its text when there is one, and its sessions when
/// it reads (see [`parse_index`])
fn read_index(root: &Path) -> (Option<String>, Option<Vec<Listed>>) {
    let path = root.join(INDEX_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                log::warn!("Reading every session: cannot read {}: {e}", path.display());
            }
            return (None, None);
        }
    };
    let rows = parse_index(&text)
        .inspect_err(|e| log::warn!("Reading every session: {}: {:#}", path.display(), e))
        .ok();
    (Some(text), rows)
}

/// The sessions of an index's text: a first line of [`INDEX_VERSION`],
/// then every line a session
fn parse_index(text: &str) -> Result<Vec<Listed>> {
    let mut lines = text.lines();
    let head: Value = serde_json::from_str(lines.next().context("the index is empty")?)
        .context("its first line is no JSON")?;
    let version = head["version"].as_u64();
    ensure!(
        version == Some(INDEX_VERSION),
        "its version is {}, not {INDEX_VERSION}",
        head["version"]
    );
    lines
        .enumerate()
        .map(|(i, line)| {
            serde_json::from_str(line).with_context(|| format!("line {} does not read", i + 2))
        })
        .collect()
}

/// The index's text for `listed`
fn index_text(listed: &[Listed]) -> String {
    let mut text = json!({ "version": INDEX_VERSION }).to_string();
    text.push('\n');
    for session in listed {
        // A session is plain data (a rate that is no number is never kept)
        if let Ok(line) = serde_json::to_string(session) {
            text.push_str(&line);
            text.push('\n');
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    use std::sync::mpsc;

    /// A session's `session.json`: a finished recording with its height and
    /// rate, started `i` ms after a fixed time, with `markers` markers
    fn session_json(i: u64, markers: usize) -> String {
        let start = 1_790_000_000_000 + i;
        let markers: Vec<String> = (0..markers)
            .map(|m| {
                format!(
                    r#"{{"kind": "technique", "label": "Squid roll", "t_start_ms": {}, "t_end_ms": {}, "created_ms": {}}}"#,
                    start + m as u64,
                    start + m as u64 + 1,
                    start + m as u64 + 2
                )
            })
            .collect();
        format!(
            r#"{{"started_at_unix_ms": {start}, "stopped_at_unix_ms": {}, "controller": {{"file": "controller.bin", "frames": 10}},
                "video": {{"height": 720, "fps": 30, "segments": [{{"file": "video-01.mkv", "start_unix_ms": {start}}}]}},
                "markers": [{}]}}"#,
            start + 100_000,
            markers.join(", ")
        )
    }

    /// Session `name`'s folder under `root`, with `text` as its `session.json`
    fn write_session(root: &Path, name: &str, text: &str) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(SESSION_FILE), text).unwrap();
        dir
    }

    /// A fresh folder `test` of `n` sessions, `2026-10-01_10-00-00` on,
    /// and a file beside them, which is no session
    fn sessions_dir(test: &str, n: usize) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("procon-sessions-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..n {
            let name = format!("2026-10-{:02}_10-00-00", i + 1);
            write_session(&dir, &name, &session_json(i as u64, 0));
        }
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        dir
    }

    fn no_probe() -> ProbeVideo {
        Box::new(|_| bail!("not probed in this test"))
    }

    /// Wait for the reading under way, if any, to end
    fn settle(sessions: &Sessions) {
        let state = sessions.lock();
        drop(
            sessions
                .read
                .wait_while(state, |state| state.reading)
                .unwrap(),
        );
    }

    /// The names listed, newest first
    fn names(rows: &[Listed]) -> Vec<&str> {
        rows.iter().map(|listed| listed.name.as_str()).collect()
    }

    /// The index file at `root`, its inode and its sessions
    fn index_at(root: &Path) -> (u64, Vec<Listed>) {
        let path = root.join(INDEX_FILE);
        let inode = std::fs::metadata(&path).unwrap().ino();
        (
            inode,
            parse_index(&std::fs::read_to_string(path).unwrap()).unwrap(),
        )
    }

    #[test]
    fn the_first_reading_writes_the_index_which_the_next_start_serves() {
        let root = sessions_dir("first", 3);
        let sessions = Sessions::new(no_probe());
        // No index and never read: none at once (202) while a thread reads it
        assert!(sessions.rows(&root).unwrap().is_none());
        let rows = sessions.rows_read(&root).unwrap();
        assert_eq!(
            names(&rows),
            [
                "2026-10-03_10-00-00",
                "2026-10-02_10-00-00",
                "2026-10-01_10-00-00"
            ]
        );
        settle(&sessions);
        // The index holds them, after a line with its version
        let text = std::fs::read_to_string(root.join(INDEX_FILE)).unwrap();
        assert_eq!(text.lines().next(), Some(r#"{"version":2}"#));
        let (_, indexed) = index_at(&root);
        assert_eq!(indexed, *rows);
        assert_eq!(indexed[0].size, text_len(&root, "2026-10-03_10-00-00"));
        // Nothing but the index is written: no temporary file is left
        let mut files: Vec<String> = std::fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| !name.starts_with("2026-"))
            .collect();
        files.sort();
        assert_eq!(files, [INDEX_FILE, "notes.txt"]);

        // A session changed behind the lab's back: the next start serves
        // the index as it is (its session.json is not read), and only the
        // full refresh reads it again
        write_session(&root, "2026-10-02_10-00-00", &session_json(1, 2));
        let restarted = Sessions::new(no_probe());
        restarted.open(&root);
        let served = restarted.rows_read(&root).unwrap();
        assert_eq!(*served, *rows);
        settle(&restarted);
        let (now, _) = restarted.rows(&root).unwrap().unwrap();
        assert!(now[1].info.markers.is_empty());
        restarted.refresh();
        settle(&restarted);
        let (now, refreshing) = restarted.rows(&root).unwrap().unwrap();
        assert!(!refreshing);
        assert_eq!(now[1].info.markers.len(), 2);
        assert_eq!(index_at(&root).1, *now);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Bytes of session `name`'s `session.json` under `root`
    fn text_len(root: &Path, name: &str) -> u64 {
        std::fs::metadata(root.join(name).join(SESSION_FILE))
            .unwrap()
            .len()
    }

    #[test]
    fn a_start_reads_only_the_folders_the_index_lacks_and_drops_the_gone() {
        let root = sessions_dir("merge", 3);
        let sessions = Sessions::new(no_probe());
        sessions.rows_read(&root).unwrap();
        settle(&sessions);
        let (inode, _) = index_at(&root);

        // While the lab is stopped: a session is added, one is gone, and
        // one is changed
        write_session(&root, "2026-10-09_10-00-00", &session_json(9, 1));
        std::fs::remove_dir_all(root.join("2026-10-01_10-00-00")).unwrap();
        write_session(&root, "2026-10-02_10-00-00", &session_json(1, 3));
        let restarted = Sessions::new(no_probe());
        restarted.open(&root);
        settle(&restarted);
        let (rows, _) = restarted.rows(&root).unwrap().unwrap();
        assert_eq!(
            names(&rows),
            [
                "2026-10-09_10-00-00",
                "2026-10-03_10-00-00",
                "2026-10-02_10-00-00"
            ]
        );
        // The new one was read, the changed one kept as the index has it
        assert_eq!(rows[0].info.markers.len(), 1);
        assert!(rows[2].info.markers.is_empty());
        // and the index rewritten, through a file renamed over it
        let (rewritten, indexed) = index_at(&root);
        assert_ne!(rewritten, inode);
        assert_eq!(indexed, *rows);

        // The full refresh reads the changed one again
        restarted.refresh();
        settle(&restarted);
        let (rows, _) = restarted.rows(&root).unwrap().unwrap();
        assert_eq!(rows[2].info.markers.len(), 3);
        let (refreshed, indexed) = index_at(&root);
        assert_ne!(refreshed, rewritten);
        assert_eq!(indexed, *rows);

        // Nothing changed: a refresh leaves the index as it is
        restarted.refresh();
        settle(&restarted);
        assert_eq!(index_at(&root).0, refreshed);

        // A change of time alone, the size the same, is a change too
        let file = root.join("2026-10-03_10-00-00").join(SESSION_FILE);
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("\"frames\": 10", "\"frames\": 11")).unwrap();
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(later)
            .unwrap();
        restarted.refresh();
        settle(&restarted);
        let (rows, _) = restarted.rows(&root).unwrap().unwrap();
        assert_eq!(rows[1].info.controller.frames, Some(11));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_index_of_another_version_or_that_does_not_read_is_read_again() {
        for (test, index) in [
            ("version", String::from("{\"version\":99}\n")),
            // Its lines lack `bot`, whatever their sessions hold
            ("older", String::from("{\"version\":1}\n")),
            (
                "broken",
                format!("{{\"version\":{INDEX_VERSION}}}\n{{\"name\": \"2026-\n"),
            ),
            ("empty", String::new()),
        ] {
            let root = sessions_dir(test, 2);
            // An index of the right version and a line that does not read,
            // or another version: none of it is served
            let stale = Listed {
                name: String::from("2026-10-05_10-00-00"),
                size: 1,
                modified_ms: 1,
                probed: None,
                bot: false,
                info: serde_json::from_str(&session_json(5, 0)).unwrap(),
            };
            let line = serde_json::to_string(&stale).unwrap();
            std::fs::write(root.join(INDEX_FILE), format!("{index}{line}\n")).unwrap();
            let sessions = Sessions::new(no_probe());
            sessions.open(&root);
            let rows = sessions.rows_read(&root).unwrap();
            assert_eq!(
                names(&rows),
                ["2026-10-02_10-00-00", "2026-10-01_10-00-00"],
                "{test}"
            );
            // and the index is written again, of this version
            settle(&sessions);
            assert_eq!(index_at(&root).1, *rows, "{test}");
            std::fs::remove_dir_all(&root).unwrap();
        }
    }

    #[test]
    fn the_labs_writes_change_the_listing_and_the_index_at_once() {
        let root = sessions_dir("written", 2);
        let sessions = Sessions::new(no_probe());
        sessions.rows_read(&root).unwrap();
        settle(&sessions);

        // A recording starts: its folder joins the listing, no reading
        let dir = write_session(&root, "2026-10-04_10-00-00", &session_json(4, 0));
        sessions.written(&dir);
        let (rows, refreshing) = sessions.rows(&root).unwrap().unwrap();
        assert!(!refreshing);
        assert_eq!(rows[0].name, "2026-10-04_10-00-00");
        assert_eq!(index_at(&root).1, *rows);

        // Markers are saved: the entry changes, the order stays
        write_session(&root, "2026-10-04_10-00-00", &session_json(4, 2));
        sessions.written(&dir);
        let (rows, _) = sessions.rows(&root).unwrap().unwrap();
        assert_eq!(names(&rows).len(), 3);
        assert_eq!(rows[0].info.markers.len(), 2);
        assert_eq!(index_at(&root).1, *rows);

        // A session between the others goes in its place
        let between = write_session(&root, "2026-10-01_12-00-00", &session_json(7, 0));
        sessions.written(&between);
        let (rows, _) = sessions.rows(&root).unwrap().unwrap();
        assert_eq!(
            names(&rows),
            [
                "2026-10-04_10-00-00",
                "2026-10-02_10-00-00",
                "2026-10-01_12-00-00",
                "2026-10-01_10-00-00"
            ]
        );

        // A session of another folder is none of these
        let other = sessions_dir("written-other", 1);
        sessions.written(&other.join("2026-10-01_10-00-00"));
        assert_eq!(sessions.rows(&root).unwrap().unwrap().0.len(), 4);
        // nor is a folder spelled another way than the root, but the same
        let spelled = root.join(".").join("2026-10-04_10-00-00");
        write_session(&root, "2026-10-04_10-00-00", &session_json(4, 5));
        sessions.written(&spelled);
        let (rows, _) = sessions.rows(&root).unwrap().unwrap();
        assert_eq!(rows[0].info.markers.len(), 5);
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&other).unwrap();
    }

    #[test]
    fn a_write_during_a_reading_is_kept() {
        let root = sessions_dir("during", 1);
        // An older session, whose video's header is read: the reading
        // waits there until the test lets it go on
        write_session(
            &root,
            "2026-09-01_10-00-00",
            r#"{"started_at_unix_ms": 1, "controller": {"file": "controller.bin", "frames": 1},
                "video": {"segments": [{"file": "video-01.mkv", "start_unix_ms": 1}]}}"#,
        );
        let (entered, probing) = mpsc::channel::<()>();
        let (go_on, waiting) = mpsc::channel::<()>();
        let (entered, waiting) = (Mutex::new(entered), Mutex::new(waiting));
        let probe: ProbeVideo = Box::new(move |_| {
            entered.lock().unwrap().send(()).unwrap();
            waiting.lock().unwrap().recv().unwrap();
            Ok((1080, 60.0))
        });
        let sessions = Sessions::new(probe);
        assert!(sessions.rows(&root).unwrap().is_none());
        probing.recv().unwrap();
        // The root was listed before this session began: the lab's write
        // of it joins what the reading finds
        let dir = write_session(&root, "2026-10-08_10-00-00", &session_json(8, 1));
        sessions.written(&dir);
        go_on.send(()).unwrap();
        let rows = sessions.rows_read(&root).unwrap();
        settle(&sessions);
        let (rows, _) = if rows.len() == 3 {
            (rows, false)
        } else {
            sessions.rows(&root).unwrap().unwrap()
        };
        assert_eq!(
            names(&rows),
            [
                "2026-10-08_10-00-00",
                "2026-10-01_10-00-00",
                "2026-09-01_10-00-00"
            ]
        );
        assert_eq!(rows[2].probed, Some((1080, 60.0)));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn older_sessions_are_probed_once_and_kept_probed_in_the_index() {
        let root = sessions_dir("probed", 0);
        write_session(
            &root,
            "2026-10-01_10-00-00",
            r#"{"started_at_unix_ms": 1, "controller": {"file": "controller.bin", "frames": 1},
                "video": {"segments": [{"file": "video-01.mkv", "start_unix_ms": 1}]}}"#,
        );
        let probed = Arc::new(AtomicUsize::new(0));
        let probe = |count: &Arc<AtomicUsize>| -> ProbeVideo {
            let count = Arc::clone(count);
            Box::new(move |video| {
                count.fetch_add(1, Ordering::Relaxed);
                assert!(video.ends_with("video-01.mkv"));
                Ok((1080, 60.0))
            })
        };
        let sessions = Sessions::new(probe(&probed));
        let rows = sessions.rows_read(&root).unwrap();
        assert_eq!(rows[0].probed, Some((1080, 60.0)));
        assert_eq!(probed.load(Ordering::Relaxed), 1);
        settle(&sessions);
        // The next start has the header's facts from the index
        let restarted = Sessions::new(probe(&probed));
        restarted.open(&root);
        settle(&restarted);
        let (rows, _) = restarted.rows(&root).unwrap().unwrap();
        assert_eq!(rows[0].probed, Some((1080, 60.0)));
        assert_eq!(probed.load(Ordering::Relaxed), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_without_sessions_gets_no_index() {
        let root = sessions_dir("none", 0);
        let sessions = Sessions::new(no_probe());
        assert!(sessions.rows_read(&root).unwrap().is_empty());
        settle(&sessions);
        assert!(!root.join(INDEX_FILE).exists());
        // Another root: none of the first one's sessions
        let other = sessions_dir("none-other", 1);
        assert!(sessions.rows(&other).unwrap().is_none());
        assert_eq!(sessions.rows_read(&other).unwrap().len(), 1);
        settle(&sessions);
        assert!(other.join(INDEX_FILE).exists());
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&other).unwrap();
    }

    /// Session `i`'s `session.json` (see [`session_json`]) with the Studio's
    /// record of the bot's plays, as `Studio::bot_play_started` writes it
    fn bot_json(i: u64, own_session: bool) -> String {
        let record = format!(
            r#"{{"bot": {{"own_session": {own_session}, "log": "agentzero.jsonl", "plays": [], "takeovers": []}},"#
        );
        session_json(i, 0).replacen('{', &record, 1)
    }

    /// The names of the bot runs listed, newest first
    fn bots(rows: &[Listed]) -> Vec<&str> {
        rows.iter()
            .filter(|listed| listed.bot)
            .map(|listed| listed.name.as_str())
            .collect()
    }

    #[test]
    fn a_bot_run_says_so_in_its_line() {
        let root = sessions_dir("bot", 2);
        write_session(&root, "bot-2026-10-03_10-00-00", &bot_json(3, true));
        let sessions = Sessions::new(no_probe());
        assert_eq!(
            bots(&sessions.rows_read(&root).unwrap()),
            ["bot-2026-10-03_10-00-00"]
        );
        settle(&sessions);
        // Its line says so before its session; the others' say nothing
        let text = std::fs::read_to_string(root.join(INDEX_FILE)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[1].starts_with(r#"{"name":"bot-2026-10-03_10-00-00","#),
            "{}",
            lines[1]
        );
        assert!(
            lines[1].contains(r#","bot":true,"session":{"#),
            "{}",
            lines[1]
        );
        assert!(lines[2..].iter().all(|line| !line.contains("\"bot\"")));

        // The next start has it from the index
        let restarted = Sessions::new(no_probe());
        restarted.open(&root);
        assert_eq!(
            bots(&restarted.rows_read(&root).unwrap()),
            ["bot-2026-10-03_10-00-00"]
        );
        settle(&restarted);
        // The bot plays during a recording: that session is one too, at once
        let dir = write_session(&root, "2026-10-01_10-00-00", &bot_json(0, false));
        restarted.written(&dir);
        let (rows, _) = restarted.rows(&root).unwrap().unwrap();
        let both = ["bot-2026-10-03_10-00-00", "2026-10-01_10-00-00"];
        assert_eq!(bots(&rows), both);
        assert_eq!(bots(&index_at(&root).1), both);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_knowledge_tools_read_this_index() {
        // The cuttlefish crate reads it itself, knowing nothing of the lab:
        // the same file, of the same version
        assert_eq!(cuttlefish::tools::SESSIONS_INDEX, INDEX_FILE);
        assert_eq!(cuttlefish::tools::SESSIONS_INDEX_VERSION, INDEX_VERSION);
    }
}
