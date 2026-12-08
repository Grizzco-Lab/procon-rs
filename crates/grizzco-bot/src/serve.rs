//! `grizzco-bot serve`: the bot as a teacher, for a program that has its own loop and its own link to
//! the game, such as AgentZero's RL (`agentzero.rl`). It keeps its mind between rows; the program sends
//! what it reads and takes the bot's line, sending it on or not.
//!
//! On stdin: the 64-byte file header of `grizzco-lab game-state --serve`, then frames. A frame is that
//! reader's own: a u16 `size`, little endian, counting itself, then the row's bytes. Size 0 means a new
//! job: the mind is dropped. It may skip rows; the mind counts by the row's `f`.
//! On stdout: for each row, one line of JSON: `buttons` (the replay port's names), `left_stick` and
//! `gyro` (raw, the replay port's) or `null` outside a job, `task`, `gun`, `fired` and `why`.
//!
//! The moves weigh the ground by who holds it, and a swim goes by the stretch of way ahead, so it plays as the bench's only with the
//! game's map of ink: `--ink <texture socket>` with `--mem <memory socket>` (the emulator's `--textures`). With `--spawn-table`
//! the plan's paint knows how many bosses a wave has (by `JOB_DIFFICULTY`, as `play`); without a job's seed it goes by the wave's
//! anchors for when.
//!
//! `--live <file>` writes what `play --live` writes (build, job, wave, time, the odds, the plan), about 4 times a second, for the
//! overlay.

use crate::brain::Brain;
use crate::job;
use crate::world::{Tracker, is_down};
use anyhow::{Context, Result};
use gameplay_data::state::{FILE_HEADER_BYTES, FileHeader, Row};
use serde_json::json;
use std::io::{Read, Write};
use std::path::PathBuf;

/// What the teacher reads beside the rows
#[derive(Default)]
pub struct Sources {
    /// The emulator's memory and texture sockets, for the game's map of ink
    pub ink: Option<(PathBuf, PathBuf)>,
    /// The local table of a level's spawns
    pub spawn_table: Option<PathBuf>,
    /// Where to write the live file
    pub live: Option<PathBuf>,
}

/// Serve stdin and stdout until stdin closes
pub fn run(grid: &str, sources: &Sources) -> Result<()> {
    let ink = sources
        .ink
        .as_ref()
        .map(|(mem, socket)| ink_map::Reader::start(mem.clone(), socket.clone()));
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let (mut from, mut to) = (stdin.lock(), stdout.lock());
    let mut header = [0; FILE_HEADER_BYTES];
    from.read_exact(&mut header).context("no file header")?;
    let layout = FileHeader::parse(&header)?.layout;
    let mut tracker = Tracker::default();
    let mut brain: Option<Brain> = None;
    let mut buffer = Vec::new();
    let live = sources.live.clone().map(job::LiveFile::start);
    let mut job_number = 1;
    loop {
        let mut head = [0; 2];
        if from.read_exact(&mut head).is_err() {
            return Ok(());
        }
        let size = usize::from(u16::from_le_bytes(head));
        if size == 0 {
            tracker = Tracker::default();
            brain = None;
            job_number += 1;
            continue;
        }
        buffer.clear();
        buffer.extend_from_slice(&head);
        buffer.resize(size, 0);
        from.read_exact(&mut buffer[2..])?;
        let line = match Row::parse(&buffer, &layout) {
            Some((row, _)) => {
                let told = live.as_ref().map(|file| (file, job_number));
                answer(
                    &mut tracker,
                    &mut brain,
                    &row,
                    grid,
                    sources,
                    ink.as_ref(),
                    told,
                )?
            }
            None => json!({"buttons": [], "left_stick": null, "gyro": null, "task": "unreadable"}),
        };
        writeln!(to, "{line}")?;
        to.flush()?;
    }
}

/// The line for a row
fn answer(
    tracker: &mut Tracker,
    brain: &mut Option<Brain>,
    row: &Row,
    grid: &str,
    sources: &Sources,
    ink: Option<&ink_map::Reader>,
    live: Option<(&job::LiveFile, u32)>,
) -> Result<serde_json::Value> {
    let nothing = json!({"buttons": [], "left_stick": null, "gyro": null, "task": "none"});
    let Some(w) = tracker.see(row) else {
        return Ok(nothing);
    };
    if !w.in_job || is_down(&w.me) {
        return Ok(nothing);
    }
    if brain.is_none() {
        let mut b = Brain::new(job::navigator(
            Some(grid.as_ref()),
            job::water_line(w.tide),
        )?);
        b.spawns = job::read_spawns(sources.spawn_table.as_deref(), None);
        *brain = Some(b);
    }
    if let (Some(b), Some(reader)) = (brain.as_mut(), ink) {
        b.paint.set_ink(reader.latest(), true);
        let p = w.pos();
        reader.focus(p[0], p[2], crate::gun::reach());
    }
    let d = brain.as_mut().map(|b| b.decide(&w));
    if let (Some(d), Some(b), Some((file, job_number))) = (&d, brain.as_ref(), live) {
        file.tell(job::LiveLine {
            build: std::env::current_exe()
                .ok()
                .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
                .map_or_else(String::new, |name| {
                    name.strip_prefix("bot-").unwrap_or(&name).to_string()
                }),
            job: job_number,
            wave: i32::from(w.wave) + 1,
            t_s: if w.before_go() {
                0.0
            } else {
                (i32::from(w.wave) * 6000 + 6000 - w.timer) as f32 / 60.0
            },
            odds: d.odds,
            plan: b.schedule_in_words(&w),
        });
    }
    Ok(d.map_or(nothing, |d| {
        json!({
            "buttons": d.action.buttons,
            "left_stick": d.action.left_stick,
            "gyro": d.action.gyro,
            "task": d.feet,
            "gun": d.gun,
            "fired": d.fired,
            "why": d.why,
        })
    }))
}
