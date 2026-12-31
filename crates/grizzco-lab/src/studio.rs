//! The Studio app: ties controller recording and video capture into sessions
//!
//! Its parts: [`video`] captures the video (read directly by [`v4l2`] when
//! the card allows) and [`audio`] the sound; [`player`] is the Replay panel;
//! [`parser`] reads each input report into a [`keystate::ControllerState`]
//! for the live view, and [`motion`] follows the controller's pose for
//! Splatoon mode.
//!
//! A session folder holds `controller.bin` (frames streamed from the proxy),
//! `video-01.mkv`, `video-02.mkv`, … (one per stretch between pauses) and
//! `session.json` describing how to line them up, and for each file the
//! capture card's frames while it was recorded, with those skipped or
//! dropped (`capture`, see [`video::CaptureCounts`]).
//!
//! It also holds the replay [`Player`], which plays loaded actions to the
//! Switch, and the [`Bot`], through which the Predictor's AgentZero plays it:
//! the two clients of the proxy's replay port.
//!
//! The controller's link, the replay port and the sound follow the video
//! input ([`route`]): a software console's input has its own, every other
//! input `[proxy]`'s and `[video] audio_input`, so a recording gets the
//! controller and the sound of the console it shows.
//!
//! Settings changed from the dashboard (path prefix, video input, replay file,
//! techniques added to the list, what the bot may press, how AgentZero
//! commits to its plans) are saved to a small JSON state file so they
//! survive restarts.
//!
//! While a session is open, the Techniques panel marks spans of it as what
//! was practised (a technique, a Salmon Run weapon or a special): a span
//! started and stopped by hand, or the last few seconds. They go to
//! `session.json` as `markers` (see [`gameplay_data::session::Marker`]:
//! each with its kind and item id, so examples can be counted per weapon and
//! special), which the Inkspector can edit too, so the file holds the list
//! and each change here reads it first.
//!
//! A run of the bot is recorded too (see [`crate::predictor::online`]): a
//! session of its own, `<prefix>bot-<stamp>/`, from the play to its end, or
//! the session being recorded, which takes it. Either gets `bot` in
//! `session.json` ([`BotRecord`]: each play, and where a person took over)
//! and the policy's actions in `agentzero.jsonl` ([`BOT_LOG_FILE`]).
//!
//! Every `session.json` written here (a recording's, its markers, the bot's
//! record) is told to the Inkspector's sessions listing, which takes it into
//! the listing and its index at once ([`Sessions::written`]).

pub mod audio;
pub mod console;
pub mod frame_socket;
pub mod game_state;
pub mod guest_memory;
pub mod ink_layer;
pub mod job_setup;
pub mod keystate;
pub mod motion;
pub mod orders;
pub mod parser;
pub mod player;
pub mod route;
pub mod stage_pictures;
pub mod v4l2;
pub mod video;
pub mod wake;

use crate::inspect::sessions::Sessions;
use crate::predictor::online::limits::Limits;
use crate::predictor::online::{Bot, Ended, PlanChoice, Takeover};
use crate::studio::game_state::GameState;
use crate::studio::ink_layer::InkLayer;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use anyhow::{Context, Result, bail, ensure};
use console::{Programs, WINDOW_MUTE_ENV, desktop_env};
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use gameplay_data::session::{
    MARKER_KINDS, MARKER_TECHNIQUE, Marker, SessionInfo, write_atomic, write_markers,
};
use job_setup::JobSetup;
use orders::Orders;
use player::Player;
use procon_core::dump::unix_ms;
use procon_core::recorder::{CONTROLLER_FILE, Recorder, RecorderState};
use procon_core::stream::{Address, LinkStats};
use route::Routes;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use video::{CaptureCounts, Video};
use wake::Wake;

/// The policy's actions of a bot run, one JSON line each, in the session
/// folder (see [`BotRecord`])
pub const BOT_LOG_FILE: &str = "agentzero.jsonl";

/// Between the prefix and the stamp of a session the bot's run starts:
/// `<prefix>bot-2026-09-28_21-00-00/`, easy to tell from one's own
pub const BOT_INFIX: &str = "bot-";

/// Session folders read at once when the sessions' sizes are counted: on a
/// network mount each folder not listed lately is a round trip of its own
const COUNT_READERS: usize = 16;

/// The game's controller settings, as set in Splatoon 3's options (TV mode)
///
/// They sit between the controller and the camera: the same turn of the view
/// takes a different gyro or stick input at another sensitivity, so every
/// session records them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameSettings {
    /// Motion (gyro) aiming is on
    pub motion_controls: bool,
    /// Motion sensitivity, -5 to +5 in steps of 0.5
    pub motion_sensitivity: f32,
    /// Right stick sensitivity, -5 to +5 in steps of 0.5
    pub stick_sensitivity: f32,
    pub invert_y: bool,
    pub invert_x: bool,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            motion_controls: true,
            motion_sensitivity: 0.0,
            stick_sensitivity: 0.0,
            invert_y: false,
            invert_x: false,
        }
    }
}

impl GameSettings {
    fn validate(&self) -> Result<()> {
        for value in [self.motion_sensitivity, self.stick_sensitivity] {
            ensure!(
                (-5.0..=5.0).contains(&value) && (value * 2.0).fract() == 0.0,
                "sensitivity goes from -5 to +5 in steps of 0.5, not {value}"
            );
        }
        Ok(())
    }
}

/// Dashboard settings kept across restarts
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct SavedState {
    pub prefix: Option<String>,
    /// Video input id; empty for none
    pub video_input: Option<String>,
    /// Recorded height, 0 for the source size
    pub video_height: Option<u32>,
    /// Recorded frame rate
    pub video_fps: Option<u32>,
    /// The preview follows the recording size and rate
    pub preview_matches_recording: Option<bool>,
    /// Recordings get the sound track
    pub record_audio: Option<bool>,
    /// Last loaded replay file
    pub replay_path: Option<String>,
    /// Replay mixes with the controller
    pub replay_mix: Option<bool>,
    /// The game's controller settings, for the next session
    pub game_settings: Option<GameSettings>,
    /// Techniques added to the Techniques panel's list (the dashboard has
    /// the usual ones)
    pub techniques: Option<Vec<Technique>>,
    /// What the Predictor's bot may press
    pub bot_limits: Option<Limits>,
    /// Record the bot's runs as sessions (on unless turned off)
    pub record_bot_runs: Option<bool>,
    /// How the Predictor's AgentZero commits to its plans, from its next
    /// start on
    pub plan_choice: Option<PlanChoice>,
    /// The next job's setup, the panel beside New job
    pub job_setup: Option<JobSetup>,
    /// A job left Flexlion's Coop line on another stage than a boot does
    pub job_stage_moved: Option<bool>,
    /// A job left the game's setting on another hazard than a boot does
    pub job_hazard_moved: Option<bool>,
}

/// A play of the Predictor's bot about to start, for its record
#[derive(Debug, Clone)]
pub struct BotStart {
    pub checkpoint: String,
    pub cpu: bool,
    /// How the policy commits to its plans (see [`Play::plan_choice`])
    pub plan_choice: Option<PlanChoice>,
    /// Seconds confirmed on the page
    pub seconds: f64,
    pub limits: Limits,
}

/// One time the bot played the Switch during the session
#[derive(Debug, Clone, Serialize)]
pub struct Play {
    /// The policy checkpoint, `runs/policy/<checkpoint>` in AgentZero
    pub checkpoint: String,
    /// The policy ran on the CPU
    pub cpu: bool,
    /// How the policy committed to its plans, as `agentzero-play` was told
    /// when it started; none for a policy without plans (or an
    /// `agentzero-play` that could not be told)
    pub plan_choice: Option<PlanChoice>,
    /// What it might press: the masks and the press-rate cap
    pub limits: Limits,
    /// Seconds confirmed on the page
    pub seconds: f64,
    /// Host Unix ms, like the session's markers
    pub start_ms: u64,
    pub end_ms: Option<u64>,
    /// Why it ended
    pub ended: Option<Ended>,
    /// The policy's actions sent to the proxy (not the neutral lines in
    /// their place while a person took over)
    pub sent: u64,
}

/// The Predictor's bot in a session, `bot` in `session.json`: the frames of
/// `controller.bin` and the video hold what reached the Switch (the bot's
/// actions mixed with the person's, theirs alone where they took over),
/// [`BOT_LOG_FILE`] what the policy wanted, action by action, and this what
/// played when and where a person took over
#[derive(Debug, Clone, Serialize)]
pub struct BotRecord {
    /// The session was started for the bot's run and stops with it; else
    /// the bot played during a session recorded from the Studio
    pub own_session: bool,
    /// The policy's actions, one JSON line each: [`BOT_LOG_FILE`]
    pub log: String,
    pub plays: Vec<Play>,
    /// Where a person's input showed over the bot's, which sent the
    /// neutral line meanwhile
    pub takeovers: Vec<Takeover>,
}

/// A technique added to the Techniques panel's list
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Technique {
    /// Its name, as markers get it
    pub label: String,
    /// Its name in Chinese
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zh: Option<String>,
    /// Its Pedia term id
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
    /// The panel's group it is listed in (`movement`, `eggs` or `sub`);
    /// Movement when none
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// Longest "mark the last N seconds", in seconds
const MAX_MARK_LAST_S: f64 = 600.0;

impl SavedState {
    /// Read the state file; a missing or broken file means no saved settings
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }
}

/// Command sent by the dashboard
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Command {
    Start,
    Pause,
    Resume,
    Stop,
    SetPrefix {
        prefix: String,
    },
    /// Start the software console (`[video] console_command`)
    ConsoleStart,
    /// Stop it
    ConsoleStop,
    /// Open the window on the desktop showing its picture (`window_command`)
    WindowOpen,
    /// Close it; the emulator goes on
    WindowClose,
    /// Stop the window's sound reaching the speakers; recordings keep theirs
    WindowMute,
    /// Let it play again
    WindowUnmute,
    /// Get the player into a job (`new_job_command`)
    NewJobStart,
    /// Stop getting there
    NewJobStop,
    /// The next job's setup (the panel beside New job)
    JobSetup {
        setup: JobSetup,
    },
    SetVideoInput {
        input: String,
    },
    /// Look at a resting capture card again (the preview's Look again)
    LookAgain,
    /// Have the proxy wake the sleeping console
    WakeConsole,
    SetVideoQuality {
        height: u32,
        fps: u32,
    },
    SetPreviewMatchesRecording {
        enabled: bool,
    },
    SetRecordAudio {
        enabled: bool,
    },
    SetGameSettings {
        settings: GameSettings,
    },
    LoadReplay {
        path: String,
    },
    PlayReplay,
    PauseReplay,
    ResumeReplay,
    StopReplay,
    SetReplayMix {
        enabled: bool,
    },
    /// Start a span of an item now (ending the open one): a technique, or
    /// with `kind` a weapon or a special ([`Marker::kind`]); `item` is its
    /// id ([`Marker::item`])
    MarkStart {
        label: String,
        term: Option<String>,
        item: Option<String>,
        kind: Option<String>,
    },
    /// End the open span
    MarkStop,
    /// Mark the last `seconds` as an item, named as for
    /// [`Command::MarkStart`]
    MarkLast {
        label: String,
        term: Option<String>,
        item: Option<String>,
        kind: Option<String>,
        seconds: f64,
    },
    /// Remove the last marker of the session (a mistaken key)
    MarkUndo,
    /// The techniques added to the list
    SetTechniques {
        techniques: Vec<Technique>,
    },
}

/// What a marker marks, as checked from a dashboard command ([`marked`])
#[derive(Clone, Debug)]
struct Marked {
    kind: String,
    label: String,
    term: Option<String>,
    item: Option<String>,
}

impl Marked {
    /// Its marker from `t_start_ms` to `t_end_ms`, made at `created_ms`
    fn marker(self, t_start_ms: u64, t_end_ms: u64, created_ms: u64) -> Marker {
        Marker {
            kind: self.kind,
            label: self.label,
            term: self.term,
            item: self.item,
            t_start_ms,
            t_end_ms,
            created_ms,
        }
    }
}

/// A span started but not ended yet
#[derive(Clone)]
struct OpenSpan {
    what: Marked,
    start_ms: u64,
}

/// One recorded video file of the session
#[derive(Serialize)]
struct Segment {
    file: String,
    /// Unix ms of the first frame; frame `n` came `n / fps` seconds later
    start_unix_ms: Option<u64>,
    /// Unix ms of the first sample of the file's sound track, if it has one
    #[serde(skip_serializing_if = "Option::is_none")]
    audio_start_unix_ms: Option<u64>,
    /// The capture card's frames while the file was recorded, and those
    /// skipped or dropped, when the lab read the card itself
    #[serde(skip_serializing_if = "Option::is_none")]
    capture: Option<CaptureCounts>,
    /// Capture slots holding a later frame than their own, the encoder
    /// having fallen behind; left out when none
    #[serde(skip_serializing_if = "Option::is_none")]
    repeated: Option<u64>,
}

/// The session being recorded, or the last one
struct Session {
    dir: PathBuf,
    started_at_ms: u64,
    stopped_at_ms: Option<u64>,
    video_input: Option<String>,
    segments: Vec<Segment>,
    /// The game's controller settings during the session
    game_settings: GameSettings,
    /// Link drop counter when the session started
    dropped_before: u64,
    /// The markers as last read from or written to `session.json`
    markers: Vec<Marker>,
    /// The technique span being marked
    open_span: Option<OpenSpan>,
    /// The bot's plays, once it played during the session
    bot: Option<BotRecord>,
}

impl Session {
    /// A session recording into `dir` from now
    fn new(studio: &Studio, dir: PathBuf, bot: Option<BotRecord>) -> Self {
        Self {
            dir,
            started_at_ms: unix_ms(),
            stopped_at_ms: None,
            video_input: studio.video.input(),
            segments: Vec::new(),
            game_settings: studio.game_settings(),
            dropped_before: studio.link.dropped.load(Ordering::Relaxed),
            markers: Vec::new(),
            open_span: None,
            bot,
        }
    }

    /// The folder's name, as the Inkspector lists it
    fn name(&self) -> String {
        self.dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The bot's play under way, if any
    fn open_play(&mut self) -> Option<&mut Play> {
        self.bot
            .as_mut()?
            .plays
            .last_mut()
            .filter(|play| play.end_ms.is_none())
    }

    /// Take the markers from `session.json`, where the Inkspector may have
    /// changed them; keep the known ones when it cannot be read
    fn reload_markers(&mut self) {
        match SessionInfo::read(&self.dir) {
            Ok(info) => self.markers = info.markers,
            Err(e) => log::warn!("Keeping the markers known: {:#}", e),
        }
    }

    /// End the open span at `now`, adding it to the markers
    fn close_span(&mut self, now: u64) -> bool {
        let Some(span) = self.open_span.take() else {
            return false;
        };
        let end = now.max(span.start_ms);
        self.markers.push(span.what.marker(span.start_ms, end, now));
        true
    }
}

/// Text as the dashboard sends it, trimmed; blank is none
fn trimmed(text: Option<String>) -> Option<String> {
    text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

/// A technique's name and term as the dashboard sends them: trimmed, and
/// never empty
fn technique(label: &str, term: Option<String>) -> Result<(String, Option<String>)> {
    let label = label.trim();
    ensure!(!label.is_empty(), "pick a technique first");
    Ok((label.to_string(), trimmed(term)))
}

/// What the dashboard asks to mark: its name and term as [`technique`]
/// checks them, its item id, and its kind, one of [`MARKER_KINDS`] (a
/// technique when none is given)
fn marked(
    label: &str,
    term: Option<String>,
    item: Option<String>,
    kind: Option<String>,
) -> Result<Marked> {
    let (label, term) = technique(label, term)?;
    let kind = trimmed(kind).unwrap_or_else(|| MARKER_TECHNIQUE.into());
    ensure!(
        MARKER_KINDS.contains(&kind.as_str()),
        "no marker kind {kind}"
    );
    Ok(Marked {
        kind,
        label,
        term,
        item: trimmed(item),
    })
}

/// Session coordinator shared by the web server
pub struct Studio {
    pub recorder: Recorder,
    pub video: Video,
    /// The software console, its window and New job, which the page starts
    /// and stops
    pub programs: Programs,
    /// What the software console's game holds, frame by frame
    pub game_state: GameState,
    /// The Game map's ink, when `[video] texture_socket` names the socket
    pub ink: Option<Arc<InkLayer>>,
    /// `[video] rl_live`, the file a running RL job writes its reward to
    pub rl_live: Option<PathBuf>,
    /// `[video] bot_live`, the file a playing bot writes its predictions to
    pub bot_live: Option<PathBuf>,
    /// The way of orders to the bot, when `[studio] orders` names their file
    pub orders: Option<Arc<Orders>>,
    /// `[video] stage_pictures`, the site the Game map's pictures come from
    pub stage_pictures: Option<String>,
    pub player: Player,
    /// AgentZero's hold on the replay port, when it plays
    pub bot: Bot,
    pub link: Arc<LinkStats>,
    /// Waking the console through the input's proxy
    pub wake: Wake,
    /// The controller's link, the replay port and the sound of each input
    routes: Routes,
    /// Where the link reads the controller now, the input's route's
    pub link_address: Address,
    /// The replay port the Replay panel and the bot write to now, the
    /// input's route's
    replay_address: Address,
    state_path: PathBuf,
    session: Mutex<Option<Session>>,
    game_settings: Mutex<GameSettings>,
    /// Techniques added to the Techniques panel's list
    techniques: Mutex<Vec<Technique>>,
    /// The bot's runs are recorded
    record_bot_runs: AtomicBool,
    /// How the Predictor's AgentZero commits to its plans, from its next
    /// start on (kept here, with the dashboard's other settings)
    plan_choice: Mutex<PlanChoice>,
    /// The next job's setup
    job_setup: Mutex<JobSetup>,
    /// A job left Flexlion's Coop line elsewhere: from now on New job writes it
    job_stage_moved: AtomicBool,
    /// A job left the setting's Difficulty elsewhere: from now on New job writes it
    job_hazard_moved: AtomicBool,
    /// [`BOT_LOG_FILE`] of the session recording the bot, open from its
    /// first play to the session's end. Behind a lock of its own: the
    /// policy's actions are logged on their way to the Switch, and must not
    /// wait while the session lock is held for file work (a session started
    /// on a network mount takes most of a second, longer than the bot may
    /// go quiet, [`crate::predictor::online::STALL`])
    bot_log: Mutex<Option<BufWriter<File>>>,
    /// The Inkspector's sessions listing, told of every `session.json`
    /// written here (set once the Inkspector is made)
    sessions: OnceLock<Arc<Sessions>>,
}

impl Studio {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        recorder: Recorder,
        video: Video,
        programs: Programs,
        game_state: GameState,
        ink: Option<Arc<InkLayer>>,
        rl_live: Option<PathBuf>,
        bot_live: Option<PathBuf>,
        orders: Option<Arc<Orders>>,
        stage_pictures: Option<String>,
        player: Player,
        bot: Bot,
        link: Arc<LinkStats>,
        routes: Routes,
        link_address: Address,
        replay_address: Address,
        state_path: PathBuf,
        game_settings: GameSettings,
        techniques: Vec<Technique>,
        record_bot_runs: bool,
        plan_choice: PlanChoice,
        job_setup: JobSetup,
        job_stage_moved: bool,
        job_hazard_moved: bool,
    ) -> Self {
        Self {
            recorder,
            video,
            programs,
            game_state,
            ink,
            rl_live,
            bot_live,
            orders,
            stage_pictures,
            player,
            bot,
            wake: Wake::new(Arc::clone(&link), replay_address.clone()),
            link,
            routes,
            link_address,
            replay_address,
            state_path,
            session: Mutex::new(None),
            game_settings: Mutex::new(game_settings),
            techniques: Mutex::new(techniques),
            record_bot_runs: AtomicBool::new(record_bot_runs),
            plan_choice: Mutex::new(plan_choice),
            job_setup: Mutex::new(job_setup),
            job_stage_moved: AtomicBool::new(job_stage_moved),
            job_hazard_moved: AtomicBool::new(job_hazard_moved),
            bot_log: Mutex::new(None),
            sessions: OnceLock::new(),
        }
    }

    /// Tell `sessions` (the Inkspector's) of every `session.json` written
    /// here from now on
    pub fn set_sessions(&self, sessions: Arc<Sessions>) {
        let _ = self.sessions.set(sessions);
    }

    /// The `session.json` of session folder `dir` was written: the
    /// sessions listing and its index take it at once
    fn written(&self, dir: &Path) {
        if let Some(sessions) = self.sessions.get() {
            sessions.written(dir);
        }
    }

    /// Write the session's markers into its `session.json`, keeping every
    /// other field as it is
    fn save_markers(&self, session: &Session) -> Result<()> {
        write_markers(&session.dir, &session.markers)?;
        self.written(&session.dir);
        Ok(())
    }

    fn lock_session(&self) -> MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_bot_log(&self) -> MutexGuard<'_, Option<BufWriter<File>>> {
        self.bot_log.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Start recording a session (`infix` names it, see
    /// [`Recorder::start`]) with its first video file
    fn start_session(
        &self,
        session: &mut Option<Session>,
        infix: &str,
        bot: Option<BotRecord>,
    ) -> Result<()> {
        let dir = self.recorder.start(infix)?;
        self.game_state.start(&dir);
        // The bot's log of a session that ended without a stop here
        drop(self.lock_bot_log().take());
        let mut new = Session::new(self, dir, bot);
        self.start_segment(&mut new);
        self.write_session(&new)?;
        *session = Some(new);
        Ok(())
    }

    /// Stop the recording: the video file, the controller data, and
    /// `session.json` with the end time
    fn stop_session(&self, session: &mut Option<Session>) -> Result<()> {
        let stopped_at = unix_ms();
        self.recorder.stop()?;
        self.game_state.stop();
        if let Some(current) = session.as_mut() {
            // Stamped before ffmpeg spends a moment finishing the file
            current.stopped_at_ms = Some(stopped_at);
            current.reload_markers();
            current.close_span(stopped_at);
            self.finish_segment(current);
            let log = self.lock_bot_log().take();
            if let Some(mut log) = log
                && let Err(e) = log.flush()
            {
                log::warn!("Cannot finish {BOT_LOG_FILE}: {e}");
            }
            self.write_session(current)?;
        }
        Ok(())
    }

    /// Apply a dashboard command
    pub fn run(&self, command: Command) -> Result<()> {
        // Stopping takes seconds and is nothing to the session
        match command {
            Command::ConsoleStart => return self.programs.console.start(&[]),
            Command::ConsoleStop => {
                self.programs.console.stop();
                return Ok(());
            }
            Command::WindowOpen => {
                let mut env = desktop_env(self.programs.display.as_deref())?;
                env.push((
                    WINDOW_MUTE_ENV.to_string(),
                    self.programs.window_muted.display().to_string(),
                ));
                return self.programs.window.start(&env);
            }
            Command::WindowClose => {
                self.programs.window.stop();
                return Ok(());
            }
            Command::WindowMute => return self.programs.mute_window(true),
            Command::WindowUnmute => return self.programs.mute_window(false),
            Command::NewJobStart => {
                // Its presses would fight whatever else plays to the port
                ensure!(
                    !self.bot.status().playing,
                    "AgentZero is playing; stop the bot first"
                );
                ensure!(
                    !self.player.status().playing,
                    "the Replay panel is playing to the proxy; stop it first"
                );
                let setup = self.job_setup();
                let stage_moved = self.job_stage_moved.load(Ordering::Relaxed);
                let hazard_moved = self.job_hazard_moved.load(Ordering::Relaxed);
                let command =
                    setup.command(self.programs.new_job.command(), stage_moved, hazard_moved);
                self.programs.new_job.start_as(&command, &[])?;
                if (setup.moves_the_stage() && !stage_moved)
                    || (setup.moves_the_hazard() && !hazard_moved)
                {
                    self.job_stage_moved
                        .store(setup.moves_the_stage() || stage_moved, Ordering::Relaxed);
                    self.job_hazard_moved
                        .store(setup.moves_the_hazard() || hazard_moved, Ordering::Relaxed);
                    self.save_state()?;
                }
                return Ok(());
            }
            Command::NewJobStop => {
                self.programs.new_job.stop();
                return Ok(());
            }
            Command::JobSetup { setup } => {
                *self.job_setup.lock().unwrap() = setup.checked()?;
                return self.save_state();
            }
            _ => {}
        }
        let mut session = self.lock_session();
        match command {
            Command::ConsoleStart
            | Command::ConsoleStop
            | Command::WindowOpen
            | Command::WindowClose
            | Command::WindowMute
            | Command::WindowUnmute
            | Command::NewJobStart
            | Command::NewJobStop
            | Command::JobSetup { .. } => {}
            Command::Start => self.start_session(&mut session, "", None)?,
            Command::Pause => {
                let paused_at = unix_ms();
                self.recorder.pause()?;
                self.game_state.pause();
                if let Some(current) = session.as_mut() {
                    // A span ends with the frames
                    current.reload_markers();
                    current.close_span(paused_at);
                    self.finish_segment(current);
                    self.write_session(current)?;
                }
            }
            Command::Resume => {
                self.recorder.resume()?;
                self.game_state.resume();
                if let Some(current) = session.as_mut() {
                    current.reload_markers();
                    self.start_segment(current);
                    self.write_session(current)?;
                }
            }
            Command::Stop => self.stop_session(&mut session)?,
            Command::MarkStart {
                label,
                term,
                item,
                kind,
            } => {
                let what = marked(&label, term, item, kind)?;
                ensure!(
                    self.recorder.status().state == RecorderState::Recording,
                    "start recording to mark a technique"
                );
                let current = session.as_mut().context("no session is open")?;
                let now = unix_ms();
                current.reload_markers();
                // Another item ends the one being marked
                if current.close_span(now) {
                    self.save_markers(current)?;
                }
                current.open_span = Some(OpenSpan {
                    what,
                    start_ms: now,
                });
            }
            Command::MarkStop => {
                let current = session.as_mut().context("no session is open")?;
                ensure!(current.open_span.is_some(), "no technique is being marked");
                current.reload_markers();
                current.close_span(unix_ms());
                self.save_markers(current)?;
            }
            Command::MarkLast {
                label,
                term,
                item,
                kind,
                seconds,
            } => {
                let what = marked(&label, term, item, kind)?;
                ensure!(
                    seconds > 0.0 && seconds <= MAX_MARK_LAST_S,
                    "mark between 0 and {MAX_MARK_LAST_S} seconds, not {seconds}"
                );
                ensure!(
                    self.recorder.status().state != RecorderState::Idle,
                    "start recording to mark a technique"
                );
                let current = session.as_mut().context("no session is open")?;
                let now = unix_ms();
                current.reload_markers();
                let start = now
                    .saturating_sub((seconds * 1000.0) as u64)
                    .max(current.started_at_ms);
                current.markers.push(what.marker(start, now, now));
                self.save_markers(current)?;
            }
            Command::MarkUndo => {
                let current = session.as_mut().context("no session is open")?;
                // The span being marked goes first, else the last marker made
                if current.open_span.take().is_none() {
                    current.reload_markers();
                    let last = current
                        .markers
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, m)| m.created_ms)
                        .map(|(i, _)| i);
                    let Some(last) = last else {
                        bail!("no marker to undo");
                    };
                    current.markers.remove(last);
                    self.save_markers(current)?;
                }
            }
            Command::SetTechniques { techniques } => {
                let mut kept = Vec::new();
                for t in techniques {
                    let (label, term) = technique(&t.label, t.term)?;
                    kept.push(Technique {
                        label,
                        zh: trimmed(t.zh),
                        term,
                        group: trimmed(t.group),
                    });
                }
                *self.techniques.lock().unwrap() = kept;
                self.save_state()?;
            }
            Command::SetPrefix { prefix } => {
                self.recorder.set_prefix(&prefix)?;
                self.save_state()?;
            }
            Command::SetVideoInput { input } => {
                ensure!(
                    self.recorder.status().state == RecorderState::Idle,
                    "stop recording before changing the video input"
                );
                let input = Some(input).filter(|id| !id.is_empty());
                // The controller and the sound go with the input; what
                // plays now stays with the console it plays
                let route = self.routes.of(input.as_deref()).clone();
                ensure!(
                    self.replay_address.get() == route.replay_address
                        || !(self.player.status().playing || self.bot.status().playing),
                    "stop the replay and the bot before changing to an input with another controller"
                );
                self.video.set_input(input)?;
                self.video.set_sound_source(&route.audio_input);
                if self.link_address.set(&route.address) {
                    log::info!(
                        "The controller's link follows the input to {}",
                        route.address
                    );
                }
                if self.replay_address.set(&route.replay_address) {
                    log::info!(
                        "The replay port follows the input to {}",
                        route.replay_address
                    );
                }
                self.save_state()?;
            }
            Command::LookAgain => self.video.look_again(),
            Command::WakeConsole => {
                self.wake.wake()?;
                self.video.look_for_waking();
            }
            Command::SetVideoQuality { height, fps } => {
                self.video.set_quality(height, fps)?;
                self.save_state()?;
            }
            Command::SetPreviewMatchesRecording { enabled } => {
                self.video.set_preview_matches_recording(enabled)?;
                self.save_state()?;
            }
            Command::SetGameSettings { settings } => {
                ensure!(
                    self.recorder.status().state == RecorderState::Idle,
                    "stop recording before changing the game settings"
                );
                settings.validate()?;
                *self.game_settings.lock().unwrap() = settings;
                self.save_state()?;
            }
            Command::SetRecordAudio { enabled } => {
                self.video.set_record_audio(enabled);
                self.save_state()?;
            }
            Command::LoadReplay { path } => {
                self.player.load(&path)?;
                self.save_state()?;
            }
            Command::PlayReplay => {
                ensure!(
                    !self.programs.new_job.running(),
                    "New job is pressing buttons; let it finish first"
                );
                self.player.play()?
            }
            Command::PauseReplay => self.player.set_paused(true)?,
            Command::ResumeReplay => self.player.set_paused(false)?,
            Command::StopReplay => self.player.stop(),
            Command::SetReplayMix { enabled } => {
                self.player.set_mix(enabled);
                self.save_state()?;
            }
        }
        Ok(())
    }

    /// The game's controller settings for the next session
    pub fn game_settings(&self) -> GameSettings {
        self.game_settings.lock().unwrap().clone()
    }

    /// What the bot may press, from its next action on; saved
    pub fn set_bot_limits(&self, limits: Limits) -> Result<()> {
        limits.validate()?;
        // One save at a time, as the dashboard's commands do
        let _session = self.lock_session();
        self.bot.set_limits(limits);
        self.save_state()
    }

    /// The bot's runs are recorded (see the module docs)
    pub fn record_bot_runs(&self) -> bool {
        self.record_bot_runs.load(Ordering::Relaxed)
    }

    /// Record the bot's runs from the next play on; saved
    pub fn set_record_bot_runs(&self, enabled: bool) -> Result<()> {
        let _session = self.lock_session();
        self.record_bot_runs.store(enabled, Ordering::Relaxed);
        self.save_state()
    }

    /// How the Predictor's AgentZero commits to its plans when it starts
    pub fn job_setup(&self) -> JobSetup {
        self.job_setup.lock().unwrap().clone()
    }

    /// How the Predictor's AgentZero commits to its plans
    pub fn plan_choice(&self) -> PlanChoice {
        *self.plan_choice.lock().unwrap()
    }

    /// How AgentZero commits to its plans from its next start on; saved
    pub fn set_plan_choice(&self, choice: PlanChoice) -> Result<()> {
        let _session = self.lock_session();
        *self.plan_choice.lock().unwrap() = choice;
        self.save_state()
    }

    /// The bot starts to play: record it in the session being recorded, or
    /// in a session of its own (`<prefix>bot-<stamp>/`), and open the log
    /// of its actions; answers with the session's folder
    pub fn bot_play_started(&self, start: BotStart) -> Result<PathBuf> {
        let mut session = self.lock_session();
        let recording = self.recorder.status().state != RecorderState::Idle;
        if !recording {
            let record = BotRecord {
                own_session: true,
                log: BOT_LOG_FILE.to_string(),
                plays: Vec::new(),
                takeovers: Vec::new(),
            };
            self.start_session(&mut session, BOT_INFIX, Some(record))?;
        }
        let current = session.as_mut().context("no session is open")?;
        let record = current.bot.get_or_insert_with(|| BotRecord {
            own_session: false,
            log: BOT_LOG_FILE.to_string(),
            plays: Vec::new(),
            takeovers: Vec::new(),
        });
        record.plays.push(Play {
            checkpoint: start.checkpoint,
            cpu: start.cpu,
            plan_choice: start.plan_choice,
            limits: start.limits,
            seconds: start.seconds,
            start_ms: unix_ms(),
            end_ms: None,
            ended: None,
            sent: 0,
        });
        // Opened outside the log's lock: the actions go on meanwhile
        if self.lock_bot_log().is_none() {
            let path = current.dir.join(BOT_LOG_FILE);
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .with_context(|| format!("cannot open {}", path.display()))?;
            *self.lock_bot_log() = Some(BufWriter::new(file));
        }
        self.write_session(current)?;
        log::info!("Recording the bot's run in {}", current.dir.display());
        Ok(current.dir.clone())
    }

    /// The bot's play ended: its end, why, what it sent and the takeovers
    /// seen go to `session.json`; a session of its own stops
    pub fn bot_play_ended(
        &self,
        ended: Option<Ended>,
        sent: u64,
        takeovers: Vec<Takeover>,
    ) -> Result<()> {
        let mut session = self.lock_session();
        let own = {
            let Some(current) = session.as_mut().filter(|s| s.bot.is_some()) else {
                return Ok(());
            };
            let now = unix_ms();
            if let Some(play) = current.open_play() {
                play.end_ms = Some(now);
                play.ended = ended;
                play.sent = sent;
            }
            let record = current.bot.as_mut().context("no bot record")?;
            record.takeovers.extend(takeovers);
            let own = record.own_session
                && current.stopped_at_ms.is_none()
                && self.recorder.status().state != RecorderState::Idle;
            if let Some(log) = self.lock_bot_log().as_mut() {
                log.flush()?;
            }
            if !own {
                self.write_session(current)?;
            }
            own
        };
        if own {
            self.stop_session(&mut session)?;
        }
        Ok(())
    }

    /// A play of the bot is being recorded
    pub fn bot_play_open(&self) -> bool {
        self.lock_session()
            .as_mut()
            .is_some_and(|s| s.open_play().is_some())
    }

    /// The session being recorded is the bot's own
    pub fn recording_bot_run(&self) -> bool {
        self.lock_session().as_ref().is_some_and(|s| {
            s.stopped_at_ms.is_none() && s.bot.as_ref().is_some_and(|bot| bot.own_session)
        })
    }

    /// One of the policy's actions, for the log of the session recording
    /// the bot (`line` is made only then); a failed write ends the log.
    /// Never waits for the session lock (see `bot_log`)
    pub fn bot_action(&self, line: impl FnOnce() -> Value) {
        let mut guard = self.lock_bot_log();
        let Some(log) = guard.as_mut() else {
            return;
        };
        let written = serde_json::to_writer(&mut *log, &line())
            .map_err(std::io::Error::other)
            .and_then(|()| log.write_all(b"\n"));
        if let Err(e) = written {
            log::warn!("Stopped writing {BOT_LOG_FILE}: {e}");
            *guard = None;
        }
    }

    /// For the page: whether runs are recorded, the session recording the
    /// bot (the current or last one with a record) and whether a play is
    /// being recorded in it
    pub fn bot_record_status(&self) -> Value {
        let mut session = self.lock_session();
        let with_bot = session.as_mut().filter(|s| s.bot.is_some());
        json!({
            "enabled": self.record_bot_runs(),
            "session": with_bot.as_ref().map(|s| s.name()),
            "open": with_bot.is_some_and(|s| s.open_play().is_some()),
        })
    }

    /// The Techniques panel's state: the techniques added to the list, the
    /// span being marked (`kind`, `label`, `term`, `item`, `elapsed_ms`) and
    /// the markers of the current or last session (`counts` by label,
    /// `total`)
    pub fn techniques_status(&self) -> Value {
        let added = self.techniques.lock().unwrap().clone();
        let session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        let mut counts = BTreeMap::<&str, usize>::new();
        let (mut open, mut total) = (Value::Null, 0);
        if let Some(session) = session.as_ref() {
            for marker in &session.markers {
                *counts.entry(&marker.label).or_default() += 1;
            }
            total = session.markers.len();
            if let Some(span) = &session.open_span {
                open = json!({
                    "kind": span.what.kind,
                    "label": span.what.label,
                    "term": span.what.term,
                    "item": span.what.item,
                    "elapsed_ms": unix_ms().saturating_sub(span.start_ms),
                });
            }
        }
        json!({ "added": added, "open": open, "counts": counts, "total": total })
    }

    /// Bytes of video in the current or last session
    pub fn video_bytes(&self) -> u64 {
        let session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        let Some(session) = session.as_ref() else {
            return 0;
        };
        session
            .segments
            .iter()
            .filter_map(|segment| std::fs::metadata(session.dir.join(&segment.file)).ok())
            .map(|meta| meta.len())
            .sum()
    }

    /// Bytes of the other sessions under the path prefix (folders holding a
    /// `session.json`), leaving out the current or last one, which is counted live
    ///
    /// Walks the folder, [`COUNT_READERS`] sessions at once, so call it now
    /// and then, on a thread of its own, rather than on every tick.
    pub fn other_sessions_bytes(&self) -> u64 {
        let current = self
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|session| session.dir.clone());
        let prefix = self.recorder.prefix();
        let name = prefix.rsplit('/').next().unwrap_or_default().to_string();
        let Ok(entries) = std::fs::read_dir(self.recorder.prefix_dir()) else {
            return 0;
        };
        let dirs: Vec<PathBuf> = entries
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(&name))
            .map(|entry| entry.path())
            .filter(|dir| Some(dir) != current.as_ref())
            .collect();
        sessions_bytes(&dirs)
    }

    /// Record the next video file of the session, if there is a video input
    fn start_segment(&self, session: &mut Session) {
        let name = format!(
            "video-{:02}.{}",
            session.segments.len() + 1,
            self.video.extension()
        );
        if self.video.start_recording(&session.dir.join(&name)) {
            session.segments.push(Segment {
                file: name,
                start_unix_ms: None,
                audio_start_unix_ms: None,
                capture: None,
                repeated: None,
            });
        }
    }

    fn finish_segment(&self, session: &mut Session) {
        let times = self.video.stop_recording();
        if let Some(segment) = session.segments.last_mut()
            && segment.start_unix_ms.is_none()
            && let Some(times) = times
        {
            segment.start_unix_ms = times.first_frame_ms;
            segment.audio_start_unix_ms = times.audio_start_ms;
            segment.capture = times.capture;
            segment.repeated = Some(times.repeated).filter(|&n| n > 0);
        }
    }

    /// Describe the session in `session.json`, which the sessions listing
    /// takes at once
    fn write_session(&self, session: &Session) -> Result<()> {
        let recorder = self.recorder.status();
        let (height, fps) = self.video.quality();
        let mut description = json!({
            "started_at_unix_ms": session.started_at_ms,
            "stopped_at_unix_ms": session.stopped_at_ms,
            // Splatoon 3's controller settings: they scale gyro and stick into camera turns
            "game_settings": session.game_settings,
            "proxy": {
                "address": self.link_address.get(),
                // host clock = proxy clock + offset, estimated from the stream
                "clock_offset_ms": self.link.clock_offset_ms.load(Ordering::Relaxed),
            },
            "controller": {
                "file": CONTROLLER_FILE,
                "frame_size": procon_core::dump::FRAME_SIZE,
                "frames": recorder.frames,
                "dropped": self.link.dropped.load(Ordering::Relaxed) - session.dropped_before,
            },
            "video": {
                "input": session.video_input,
                "height": height,
                "fps": fps,
                // Sound track in the video files, where a segment has audio_start_unix_ms
                "audio": { "codec": "opus", "sample_rate": audio::SAMPLE_RATE, "channels": audio::CHANNELS },
                "segments": session.segments,
            },
        });
        if !session.markers.is_empty() {
            // Technique spans marked by hand, in host Unix ms like the frames
            description["markers"] = json!(session.markers);
        }
        if let Some(bot) = &session.bot {
            // The Predictor's bot played: its plays and the takeovers
            description["bot"] = json!(bot);
        }
        write_atomic(
            &session.dir.join("session.json"),
            &serde_json::to_string_pretty(&description)?,
        )?;
        self.written(&session.dir);
        Ok(())
    }

    /// Save dashboard settings next to the config file
    fn save_state(&self) -> Result<()> {
        let (height, fps) = self.video.quality();
        let state = SavedState {
            prefix: Some(self.recorder.prefix()),
            video_input: Some(self.video.input().unwrap_or_default()),
            video_height: Some(height),
            video_fps: Some(fps),
            preview_matches_recording: Some(self.video.preview_matches_recording()),
            record_audio: Some(self.video.record_audio()),
            game_settings: Some(self.game_settings()),
            replay_path: self.player.path(),
            replay_mix: Some(self.player.mix()),
            techniques: Some(self.techniques.lock().unwrap().clone()),
            bot_limits: Some(self.bot.limits()),
            record_bot_runs: Some(self.record_bot_runs()),
            plan_choice: Some(self.plan_choice()),
            job_setup: Some(self.job_setup()),
            job_stage_moved: Some(self.job_stage_moved.load(Ordering::Relaxed)),
            job_hazard_moved: Some(self.job_hazard_moved.load(Ordering::Relaxed)),
        };
        // Write then rename, so a crash never leaves a half-written file
        let temp = self.state_path.with_extension("tmp");
        std::fs::write(&temp, serde_json::to_string_pretty(&state)?)?;
        std::fs::rename(&temp, &self.state_path)
            .with_context(|| format!("cannot save {}", self.state_path.display()))
    }
}

/// Bytes of the session folders among `dirs`, [`COUNT_READERS`] read at once
fn sessions_bytes(dirs: &[PathBuf]) -> u64 {
    let next = AtomicUsize::new(0);
    let total = AtomicU64::new(0);
    std::thread::scope(|scope| {
        for _ in 0..COUNT_READERS.min(dirs.len()) {
            scope.spawn(|| {
                while let Some(dir) = dirs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    total.fetch_add(session_bytes(dir), Ordering::Relaxed);
                }
            });
        }
    });
    total.into_inner()
}

/// Bytes of the files in `dir` when it is a session folder (it holds a
/// `session.json`), else 0
fn session_bytes(dir: &Path) -> u64 {
    if !dir.join("session.json").is_file() {
        return 0;
    }
    std::fs::read_dir(dir).map_or(0, |files| {
        files
            .flatten()
            .filter_map(|file| file.metadata().ok())
            .map(|meta| meta.len())
            .sum()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::VideoConfig;
    use crate::studio::console::Program;
    use gameplay_data::session::MARKER_WEAPON;
    use std::net::TcpListener;

    /// A Studio whose New job sleeps, the replay port it and the bot use,
    /// and a software console's own replay port
    fn studio_with_new_job() -> (Studio, TcpListener, TcpListener) {
        let port = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = port.local_addr().unwrap().to_string();
        let console = TcpListener::bind("127.0.0.1:0").unwrap();
        let dir = std::env::temp_dir();
        let video: VideoConfig = toml::from_str(&format!(
            r#"
            input = ""
            console_address = "127.0.0.1:9"
            console_replay_address = "{}"
            console_audio_input = "console.monitor"
            fps = 60
            v4l2_args = []
            record_height = 720
            record_fps = 30
            encoder = []
            extension = "mkv"
            preview_height = 720
            preview_fps = 30
            preview_encoder = []
            audio_input = ""
            audio_offset_ms = 0
            "#,
            console.local_addr().unwrap()
        ))
        .unwrap();
        let routes = Routes::new(
            &crate::config::RemoteProxyConfig {
                address: String::from("127.0.0.1:7"),
                replay_address: address.clone(),
            },
            &video,
        );
        let replay = Address::new(address.clone());
        let none = |name| Program::new(name, Vec::new(), dir.clone());
        let programs = Programs {
            console: none("console"),
            window: none("window"),
            new_job: Program::new(
                "New job",
                // The shell passes over the job's own flags, which sleep would end at
                ["sh", "-c", "sleep 300"].map(String::from).to_vec(),
                dir.clone(),
            ),
            display: None,
            window_muted: dir.join("window-muted"),
        };
        let link = Arc::new(LinkStats::default());
        let studio = Studio::new(
            Recorder::new(dir.to_str().unwrap()),
            Video::new(video, None, String::new(), false, false),
            programs,
            GameState::new(None),
            None,
            None,
            None,
            None,
            None,
            Player::new(replay.clone(), false, None),
            Bot::new(replay.clone(), Limits::default(), Arc::clone(&link)),
            link,
            routes,
            Address::new("127.0.0.1:7"),
            replay,
            dir.join("studio-test-state.json"),
            GameSettings::default(),
            Vec::new(),
            false,
            PlanChoice::default(),
            JobSetup::default(),
            false,
            false,
        );
        (studio, port, console)
    }

    #[test]
    fn the_controller_and_the_sound_follow_the_input() {
        let (studio, _port, console) = studio_with_new_job();
        let card = studio.replay_address.get();
        let input = |input: &str| {
            studio.run(Command::SetVideoInput {
                input: String::from(input),
            })
        };
        input("frames:/nonexistent/console.sock").unwrap();
        assert_eq!(studio.link_address.get(), "127.0.0.1:9");
        assert_eq!(
            studio.replay_address.get(),
            console.local_addr().unwrap().to_string()
        );
        assert_eq!(
            studio.video.status().audio_input.as_deref(),
            Some("console.monitor")
        );
        // What plays stays with its console
        studio.bot.play(30.0).unwrap();
        let error = input("").unwrap_err().to_string();
        assert!(error.contains("stop the replay and the bot"), "{error}");
        assert_eq!(studio.link_address.get(), "127.0.0.1:9");
        // Another console's input is the same controller
        input("frames:/nonexistent/other.sock").unwrap();
        studio.bot.release(Ended::You);
        input("").unwrap();
        assert_eq!(studio.link_address.get(), "127.0.0.1:7");
        assert_eq!(studio.replay_address.get(), card);
        assert_eq!(studio.video.status().audio_input, None);
    }

    #[test]
    fn new_job_waits_for_the_bot() {
        let (studio, _port, _console) = studio_with_new_job();
        studio.bot.play(30.0).unwrap();
        let error = studio.run(Command::NewJobStart).unwrap_err().to_string();
        assert!(error.contains("stop the bot"), "{error}");
        assert!(!studio.programs.new_job.running());
        // The bot gone, it runs; stopping it ends it
        studio.bot.release(Ended::You);
        studio.run(Command::NewJobStart).unwrap();
        assert!(studio.programs.new_job.running());
        studio.run(Command::NewJobStop).unwrap();
        assert!(!studio.programs.new_job.running());
    }

    #[test]
    fn the_replay_panel_waits_for_new_job() {
        let (studio, _port, _console) = studio_with_new_job();
        studio.run(Command::NewJobStart).unwrap();
        let error = studio.run(Command::PlayReplay).unwrap_err().to_string();
        assert!(error.contains("New job"), "{error}");
        studio.run(Command::NewJobStop).unwrap();
    }

    #[test]
    fn marked_items_are_checked() {
        let what = marked(
            " Splattershot ",
            Some(String::from(" splattershot ")),
            Some(String::from("Shooter_Normal_Coop")),
            Some(String::from(MARKER_WEAPON)),
        )
        .unwrap();
        let marker = what.marker(1, 2, 3);
        assert_eq!(marker.kind, MARKER_WEAPON);
        assert_eq!(marker.label, "Splattershot");
        assert_eq!(marker.term.as_deref(), Some("splattershot"));
        assert_eq!(marker.item.as_deref(), Some("Shooter_Normal_Coop"));
        assert_eq!(
            (marker.t_start_ms, marker.t_end_ms, marker.created_ms),
            (1, 2, 3)
        );
        // A technique unless said otherwise; blanks are none
        let roll = marked("Squid roll", None, Some(String::from(" ")), None).unwrap();
        assert_eq!(roll.kind, MARKER_TECHNIQUE);
        assert_eq!(roll.item, None);
        assert!(marked(" ", None, None, None).is_err());
        assert!(marked("Steelhead", None, None, Some(String::from("boss"))).is_err());
    }

    #[test]
    fn a_play_names_how_the_policy_committed_to_its_plans() {
        let play = Play {
            checkpoint: String::from("ev12-motion"),
            cpu: false,
            plan_choice: Some(PlanChoice::Smooth),
            limits: Limits::default(),
            seconds: 60.0,
            start_ms: 1,
            end_ms: None,
            ended: None,
            sent: 0,
        };
        assert_eq!(json!(play)["plan_choice"], "smooth");
        // A policy without plans: there, as null
        let planless = json!(Play {
            plan_choice: None,
            ..play
        });
        assert!(planless["plan_choice"].is_null());
        // The state file keeps the choice; an older one has none
        let saved: SavedState = serde_json::from_str(r#"{"plan_choice": "best"}"#).unwrap();
        assert_eq!(saved.plan_choice, Some(PlanChoice::Best));
        let older: SavedState = serde_json::from_str(r#"{"record_bot_runs": false}"#).unwrap();
        assert_eq!(older.plan_choice, None);
    }

    #[test]
    fn segments_keep_the_capture_counts_as_gameplay_data_reads_them() {
        let segment = |capture: Option<CaptureCounts>| Segment {
            file: String::from("video-01.mkv"),
            start_unix_ms: Some(1790369541479),
            audio_start_unix_ms: None,
            repeated: capture.as_ref().map(|_| 3),
            capture,
        };
        let counts = CaptureCounts {
            frames: 5400,
            corrupted: 2,
            dropped: 1,
        };
        let read: gameplay_data::session::SegmentInfo =
            serde_json::from_value(json!(segment(Some(counts)))).unwrap();
        let capture = read.capture.unwrap();
        assert_eq!(
            (capture.frames, capture.corrupted, capture.dropped),
            (5400, 2, 1)
        );
        assert_eq!(read.repeated, Some(3));
        // Not counted (ffmpeg read the input), and none repeated: left out
        assert!(json!(segment(None)).get("capture").is_none());
        assert!(json!(segment(None)).get("repeated").is_none());
    }

    #[test]
    fn sessions_are_counted_by_their_files() {
        let dir = std::env::temp_dir().join(format!("procon-sizes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // More sessions than readers, each 10 bytes of session.json and n
        // of video; a folder without session.json is no session
        let mut dirs = Vec::new();
        for n in 0..(COUNT_READERS as u64 + 5) {
            let session = dir.join(format!("2026-09-30_12-00-{n:02}"));
            std::fs::create_dir_all(&session).unwrap();
            std::fs::write(session.join("session.json"), "0123456789").unwrap();
            std::fs::write(session.join("video-01.mkv"), vec![0; n as usize]).unwrap();
            dirs.push(session);
        }
        let other = dir.join("notes");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("todo.txt"), "not counted").unwrap();
        dirs.push(other);
        let sessions = COUNT_READERS as u64 + 5;
        assert_eq!(
            sessions_bytes(&dirs),
            10 * sessions + sessions * (sessions - 1) / 2
        );
        assert_eq!(sessions_bytes(&[]), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
