//! Grizzco Lab: dashboard, video capture and session recording
//!
//! Runs on the machine with the capture card. It receives controller frames
//! from `procon-proxy` (on the Raspberry Pi), captures video with ffmpeg and records both
//! into session folders.
//!
//! `grizzco-lab sample` only samples the machine for the Pipeline app, until
//! stopped: the lab starts it when none runs, detached, so the Pipeline's
//! timeline has no hole while the lab is stopped (see
//! [`grizzco_lab::pipeline`]). `grizzco-lab mcp --socket <path>` is the MCP
//! server the Claude CLI starts for Cuttlefish's knowledge tools: it relays
//! to the tools the lab serves on that socket while it asks the model
//! (`cuttlefish::mcp`).
//!
//! Ctrl-C stops it step by step, each logged: AgentZero, the recording
//! (its video file finished), the services the page started, the capture,
//! then the web server's requests, which get [`REQUESTS_PATIENCE`] before
//! they are left unfinished and named (see [`grizzco_lab::exit`]). A second
//! Ctrl-C quits at once (exit code 130), naming what it cut short.

// As in the library: warp's filters nest a type per route, and this crate's checks of them go as deep
#![recursion_limit = "256"]

use alloc::sync::Arc;
use clap::Parser;
use core::time::Duration;
use grizzco_lab::config::LabConfig;
use grizzco_lab::cuttlefish::Cuttlefish;
use grizzco_lab::exit;
use grizzco_lab::inspect::Inspector;
use grizzco_lab::inspect::follow::{self, Follow};
use grizzco_lab::pipeline::{self, Pipeline};
use grizzco_lab::predictor::online::{Bot, Online};
use grizzco_lab::predictor::{self, Predictor};
use grizzco_lab::studio::console::{Program, Programs};
use grizzco_lab::studio::game_state::{self, GameState};
use grizzco_lab::studio::orders::Orders;
use grizzco_lab::studio::orders::model::{Model, Reader};
use grizzco_lab::studio::player::Player;
use grizzco_lab::studio::route::Routes;
use grizzco_lab::studio::video::Video;
use grizzco_lab::studio::{Command, SavedState, Studio};
use grizzco_lab::vision::{self, Vision};
use grizzco_lab::web::{self, LiveFeed};
use procon_core::config;
use procon_core::dump::MultiDumper;
use procon_core::recorder::{Recorder, RecorderState};
use procon_core::stream::{self, Address, LinkStats};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tokio::signal::unix::{SignalKind, signal};

extern crate alloc;

/// How long the exit waits for the requests still under way (a read on a
/// network mount, ffmpeg, the model) before it leaves them unfinished
const REQUESTS_PATIENCE: Duration = Duration::from_secs(2);

/// Grizzco Lab: records Nintendo Switch gameplay with the Pro Controller's input
#[derive(Parser)]
#[command(name = "grizzco-lab")]
#[command(about = "Dashboard, video capture and recording for the Pro Controller proxy")]
struct Args {
    /// Path to configuration file; dashboard settings are saved next to it
    #[arg(short, long, default_value = "config.toml", global = true)]
    config: String,
    #[command(subcommand)]
    mode: Option<Mode>,
}

/// What runs instead of the lab
#[derive(clap::Subcommand)]
enum Mode {
    /// Only sample the machine for the Pipeline app (its timeline and
    /// history), until stopped; one at a time. The lab starts one when none
    /// runs, and it outlives the lab
    Sample,
    /// Relay stdin and stdout to the knowledge tools the lab serves on a
    /// socket while it asks the model: the MCP server the Claude CLI starts
    /// for Cuttlefish (no config is read)
    Mcp {
        /// The socket the lab serves the tools on
        #[arg(long)]
        socket: PathBuf,
    },
    /// Read a software console's game state from its memory socket as a
    /// recording does, say what it costs and what it found, and optionally
    /// write the rows (no config is read)
    GameState {
        /// The memory socket
        #[arg(long)]
        socket: PathBuf,
        /// For how long, in seconds
        #[arg(long, default_value_t = 60)]
        seconds: u64,
        /// Where to write the rows, as a `state.bin`
        #[arg(long)]
        out: Option<PathBuf>,
        /// At least this long between rows, ms; 0 reads every present
        #[arg(long, default_value_t = 0)]
        gap_ms: u64,
        /// Serve a program instead of measuring: a file header on stdout, then a
        /// row for each line on stdin, until stdin closes (`game_state::serve_rows`)
        #[arg(long)]
        serve: bool,
        /// Also read the player's own bomb and shots, new kinds of attack, for measuring how they fly
        #[arg(long)]
        own_shots: bool,
    },
}

/// Whether a log record is the web server reporting a client that went
/// away mid-request: a browser aborting a video range request when seeking,
/// a frame image it no longer needs, or a slow request cut off by a reload.
/// Those are expected, so they are logged at debug level, not as errors.
fn is_client_abort(target: &str, message: &str) -> bool {
    target.starts_with("warp::server")
        && message.starts_with("server connection error")
        && ["IncompleteMessage", "ConnectionReset", "BrokenPipe"]
            .iter()
            .any(|kind| message.contains(kind))
}

/// env_logger, with [`is_client_abort`] records moved down to debug level
struct Logger(env_logger::Logger);

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        self.0.enabled(metadata)
    }

    fn log(&self, record: &log::Record) {
        if record.level() == log::Level::Error {
            let message = record.args().to_string();
            if is_client_abort(record.target(), &message) {
                let debug = log::Metadata::builder()
                    .level(log::Level::Debug)
                    .target(record.target())
                    .build();
                if self.0.enabled(&debug) {
                    self.0.log(
                        &log::Record::builder()
                            .args(format_args!("{message} (the client closed the connection)"))
                            .metadata(debug)
                            .build(),
                    );
                }
                return;
            }
        }
        self.0.log(record);
    }

    fn flush(&self) {
        self.0.flush();
    }
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    // Started by the Claude CLI in a folder of its own: no config there
    if let Some(Mode::Mcp { socket }) = &args.mode {
        return cuttlefish::mcp::relay(socket);
    }
    if let Some(Mode::GameState {
        socket,
        seconds,
        out,
        gap_ms,
        serve,
        own_shots,
    }) = &args.mode
    {
        game_state::OWN_SHOTS.store(*own_shots, core::sync::atomic::Ordering::Relaxed);
        if *serve {
            return game_state::serve_rows(socket);
        }
        return game_state::measure(socket, *seconds, out.as_deref(), *gap_ms);
    }
    let config: LabConfig = config::load(&args.config)?;
    config.logging.validate()?;
    let logger = env_logger::builder()
        .filter_level(config.logging.level.parse()?)
        .build();
    log::set_max_level(logger.filter());
    log::set_boxed_logger(Box::new(Logger(logger)))?;

    // Relative paths start at the config file's folder
    let config_dir = Path::new(&args.config)
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();
    // The sampler: this binary, reading this config file
    let sampler = std::env::current_exe()
        .ok()
        .zip(std::fs::canonicalize(&args.config).ok());
    if let Some(Mode::Sample) = args.mode {
        let agentzero =
            predictor::Settings::from_config(config.predictor, &config_dir, PathBuf::new())
                .agentzero;
        let mut settings =
            pipeline::Settings::from_config(config.pipeline, &config_dir, &agentzero);
        settings.sampler = sampler;
        return pipeline::run_sampler(settings);
    }

    // Settings chosen on the dashboard win over the config file
    let state_path = Path::new(&args.config).with_extension("state.json");
    let saved = SavedState::load(&state_path);
    let prefix = saved.prefix.unwrap_or(config.recording.prefix);
    let input = saved
        .video_input
        .unwrap_or_else(|| config.video.input.clone());

    let mut video_config = config.video;
    if let Some(height) = saved.video_height {
        video_config.record_height = height;
    }
    if let Some(fps) = saved.video_fps {
        video_config.record_fps = fps;
    }

    let recorder = Recorder::new(&prefix);
    let program = |name, command: &Option<Vec<String>>| {
        Program::new(
            name,
            command.clone().unwrap_or_default(),
            config_dir.clone(),
        )
    };
    let programs = Programs {
        console: program("software console", &video_config.console_command),
        window: program("console's window", &video_config.window_command),
        new_job: program("New job", &video_config.new_job_command),
        display: video_config.window_display.clone(),
        window_muted: ::cuttlefish::store::cache_dir().join("window-muted"),
    };
    let game_state = GameState::new(video_config.mem_socket.clone());
    let ink = video_config
        .mem_socket
        .as_ref()
        .zip(video_config.texture_socket.as_ref())
        .map(|(memory, textures)| {
            grizzco_lab::studio::ink_layer::InkLayer::new(memory.into(), textures.into())
        });
    let rl_live = video_config
        .rl_live
        .as_ref()
        .map(|file| config_dir.join(file));
    let bot_live = video_config
        .bot_live
        .as_ref()
        .map(|file| config_dir.join(file));
    let orders = config.studio.orders.map(|file| {
        let model = Model::from_env();
        if model.is_none() {
            log::info!("No ANTHROPIC_API_KEY: orders are read by the grammar alone");
        }
        Orders::new(
            config_dir.join(file),
            model.map(|model| Box::new(model) as Box<dyn Reader>),
        )
    });
    let stage_pictures = video_config.stage_pictures.clone();
    // The controller's link, the replay port and the sound follow the input
    let input = Some(input).filter(|id| !id.is_empty());
    let routes = Routes::new(&config.proxy, &video_config);
    let route = routes.of(input.as_deref()).clone();
    let link_address = Address::new(route.address);
    let replay_address = Address::new(route.replay_address);
    let video = Video::new(
        video_config,
        input,
        route.audio_input,
        saved.preview_matches_recording.unwrap_or(false),
        saved.record_audio.unwrap_or(true),
    );
    let link = Arc::new(LinkStats::default());
    // The Predictor's online mode plays the Switch through the same port,
    // held to what it may press (a broken saved setting means the defaults)
    let limits = saved
        .bot_limits
        .filter(|limits| limits.validate().is_ok())
        .unwrap_or_default();
    let bot = Bot::new(replay_address.clone(), limits, Arc::clone(&link));
    let player = Player::new(
        replay_address.clone(),
        saved.replay_mix.unwrap_or(false),
        saved.replay_path,
    );
    let feed = LiveFeed::new();

    // Frames from the proxy go to the recorder and the live view, and to the
    // bot, which measures a person's tapping from them
    let mut pipeline = MultiDumper::new();
    pipeline.add_dumper(Box::new(recorder.clone()));
    pipeline.add_dumper(Box::new(feed.clone()));
    pipeline.add_dumper(Box::new(bot.clone()));
    let address = link_address.clone();
    let receiver_link = Arc::clone(&link);
    std::thread::spawn(move || stream::receive_frames(&address, &mut pipeline, &receiver_link));

    let studio = Arc::new(Studio::new(
        recorder,
        video,
        programs,
        game_state,
        ink,
        rl_live,
        bot_live,
        orders,
        stage_pictures.clone(),
        player,
        bot,
        link,
        routes,
        link_address,
        replay_address,
        state_path,
        saved.game_settings.unwrap_or_default(),
        saved.techniques.unwrap_or_default(),
        saved.record_bot_runs.unwrap_or(true),
        saved.plan_choice.unwrap_or_default(),
        saved
            .job_setup
            .and_then(|setup| setup.checked().ok())
            .unwrap_or_default(),
        saved.job_stage_moved.unwrap_or(false),
        saved.job_hazard_moved.unwrap_or(false),
    ));
    // The last replay file may sit on a slow network mount: the dashboard
    // does not wait for it
    let restoring = Arc::clone(&studio);
    std::thread::spawn(move || restoring.player.restore());
    let watching = Arc::clone(&studio);
    std::thread::spawn(move || watching.wake.watch());

    let follow_settings = follow::Settings::from_config(&config.inspect, &config_dir)?;
    let calibration = config
        .inspect
        .calibration
        .as_deref()
        .unwrap_or("../AgentZero/calibration.json");
    let root = config.inspect.root.map(|root| config_dir.join(root));
    // Annotations, reviews, vision results and predictions sit next to the
    // sessions' folder by default
    let sessions = root.clone().unwrap_or_else(|| studio.recorder.prefix_dir());
    let beside = |name: &str| sessions.parent().unwrap_or(Path::new(".")).join(name);
    let annotations = config
        .inspect
        .annotations
        .map_or_else(|| beside("Annotations"), |dir| config_dir.join(dir));
    let inspector = Arc::new(Inspector::new(
        root,
        studio.recorder.clone(),
        config_dir.join(calibration),
        annotations,
        predictor::agentzero_folder(&config.predictor, &config_dir),
    ));
    // The sessions listing and its index take each session.json the Studio
    // writes (a recording, its markers, the bot's record) at once
    studio.set_sessions(inspector.listing());

    let reviews = config
        .cuttlefish
        .reviews
        .map_or_else(|| beside("Reviews"), |dir| config_dir.join(dir));
    let knowledge = config
        .cuttlefish
        .knowledge
        .map_or_else(|| beside("Knowledge"), |dir| config_dir.join(dir));
    // Our entries of the store of before (in ~/.local/share/cuttlefish, a
    // folder another program owns) are copied over once and, when the copy
    // checks out, moved into a procon-migrated-*.safe-to-delete folder there
    if let Err(e) = cuttlefish::store::migrate(&cuttlefish::store::legacy_root(), &knowledge) {
        log::warn!("Could not bring the older knowledge store over: {:#}", e);
    }
    let settings = cuttlefish::llm::Settings {
        model: config.cuttlefish.model,
        effort: config
            .cuttlefish
            .effort
            .unwrap_or_else(|| String::from(cuttlefish::llm::DEFAULT_EFFORT)),
        scene_effort: config
            .cuttlefish
            .scene_effort
            .unwrap_or_else(|| String::from(cuttlefish::llm::SCENE_EFFORT)),
        backend: match config.cuttlefish.backend {
            Some(name) => name
                .parse()
                .map_err(|e| anyhow::anyhow!("[cuttlefish] backend: {e}"))?,
            None => cuttlefish::llm::Backend::Auto,
        },
        // On the Claude CLI the model looks the knowledge up itself: the
        // CLI starts this binary as the tools' MCP server (`mcp --socket`)
        mcp_relay: std::env::current_exe().ok(),
        web: config.cuttlefish.web_search.unwrap_or(true),
        // What each call of the API used and cost, one line each, in the
        // local cache (the Knowledge view's daily totals)
        usage_log: Some(cuttlefish::store::cache_dir().join(cuttlefish::usage::FILE)),
        ..Default::default()
    };
    let predictor_settings =
        predictor::Settings::from_config(config.predictor, &config_dir, beside("Predictions"));
    // The Vision app's Salmon Run detector also gives Cuttlefish's scene
    // call its boxes as hints
    let vision_settings =
        vision::Settings::from_config(config.vision, &config_dir, beside("Vision"))?;
    let cuttlefish = Arc::new(
        Cuttlefish::new(
            Arc::clone(&inspector),
            reviews,
            knowledge,
            predictor_settings.results.clone(),
            cuttlefish::store::cache_dir(),
            settings,
            config.cuttlefish.translate_model,
            grizzco_lab::cuttlefish::knowledge::AutoApply {
                on: config.cuttlefish.slang_auto_apply.unwrap_or(true),
                threshold: config
                    .cuttlefish
                    .slang_threshold
                    .unwrap_or(cuttlefish::slang::DEFAULT_THRESHOLD)
                    .clamp(0.0, 1.0),
            },
            config.cuttlefish.overfishing_site.clone(),
        )
        .with_detector(vision_settings.detector.clone())
        .with_stage_pictures(stage_pictures),
    );
    // Reviews of the older layout move into folders, with their YouTube
    // videos from the download cache of before, then the reviews list is
    // read for the library and the knowledge store opened for the first
    // question; on a thread, since both may sit on a network mount (and a
    // video is moved across)
    let legacy_cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("procon-cuttlefish");
    let migrating = Arc::clone(&cuttlefish);
    std::thread::spawn(move || {
        if let Err(e) = migrating.migrate(&legacy_cache) {
            log::warn!("Could not move reviews into folders: {:#}", e);
        }
        if let Err(e) = migrating.warm() {
            log::warn!("Could not read the reviews: {:#}", e);
        }
        if let Err(e) = migrating.open_knowledge() {
            log::warn!("Could not open the knowledge store: {:#}", e);
        }
    });

    let vision = Arc::new(Vision::new(Arc::clone(&inspector), vision_settings));

    // The Pipeline's queue sits in the AgentZero folder by default
    let agentzero = predictor_settings.agentzero.clone();
    let predictor = Arc::new(Predictor::new(
        Arc::clone(&inspector),
        Arc::clone(&cuttlefish),
        predictor_settings,
    ));
    let online = Online::new(Arc::clone(&predictor), Arc::clone(&studio));
    let follow = Arc::new(Follow::new(Arc::clone(&inspector), follow_settings));
    // The GPU and the experiment queue, as the sampler writes them (one is
    // started when none runs); its Start waits while the Studio records
    let mut pipeline_settings =
        pipeline::Settings::from_config(config.pipeline, &config_dir, &agentzero);
    pipeline_settings.sampler = sampler;
    let sessions = Arc::clone(&inspector);
    let pipeline = Pipeline::start(
        pipeline_settings,
        Box::new(move || sessions.recording_in_progress()),
    );

    let rt = tokio::runtime::Runtime::new()?;
    // Tokio's SIGINT handler replaces the default (exit) for the rest of
    // the process: this listener hears the second Ctrl-C too
    let (mut interrupts, interrupted) = rt.block_on(async {
        let mut interrupts = signal(SignalKind::interrupt())?;
        let interrupted = tokio::select! {
            _ = web::serve(feed, Arc::clone(&studio), inspector, cuttlefish, Arc::clone(&vision), Arc::clone(&predictor), Arc::clone(&online), Arc::clone(&follow), pipeline, &config.web) => false,
            _ = interrupts.recv() => true,
        };
        anyhow::Ok((interrupts, interrupted))
    })?;
    if interrupted {
        log::info!("Ctrl-C: stopping the lab (Ctrl-C again quits at once)");
    } else {
        log::error!("The dashboard's server stopped; stopping the lab");
    }
    // A second Ctrl-C quits at once, naming what it cut short
    rt.spawn(async move {
        interrupts.recv().await;
        log::warn!("Ctrl-C again: quitting at once while {}", exit::doing());
        std::process::exit(130);
    });

    // AgentZero may be playing the Switch: the controller first
    exit::step("stopping AgentZero");
    online.shutdown();
    // Let ffmpeg finish the video file and session.json get its end time
    if studio.recorder.status().state != RecorderState::Idle {
        exit::step("stopping the recording");
        if let Err(e) = studio.run(Command::Stop) {
            log::error!("Failed to stop recording: {:#}", e);
        }
    }
    studio.game_state.end();
    // A tracker, detector or prediction started from the page ends with
    // the lab
    exit::step("stopping the tracker, the detector and the prediction");
    follow.stop_service();
    vision.stop_detector();
    predictor.stop();
    exit::step("stopping the software console");
    studio.programs.stop();
    // Stops ffmpeg even when idle
    exit::step("stopping the video capture and the sound");
    if let Err(e) = studio.video.set_input(None) {
        log::error!("Failed to stop the video capture: {:#}", e);
    }
    studio.video.stop_audio();
    // The requests' blocking work gets a moment, the runtime still up so a
    // second Ctrl-C still quits at once; then the runtime goes without
    // waiting for what is left (dropping it would wait as long as that takes)
    let busy = exit::busy();
    if !busy.is_empty() {
        exit::step(&format!(
            "waiting up to {} s for {}",
            REQUESTS_PATIENCE.as_secs(),
            busy.join(", ")
        ));
        let deadline = Instant::now() + REQUESTS_PATIENCE;
        while !exit::busy().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let left = exit::busy();
    if !left.is_empty() {
        log::warn!("Left unfinished: {}", left.join(", "));
    }
    rt.shutdown_background();
    log::info!("Stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_aborts_are_told_apart() {
        let target = "warp::server::run";
        for message in [
            "server connection error: hyper::Error(IncompleteMessage)",
            "server connection error: hyper::Error(Io, Os { code: 104, kind: ConnectionReset, message: \"Connection reset by peer\" })",
            "server connection error: hyper::Error(Io, Os { code: 32, kind: BrokenPipe, message: \"Broken pipe\" })",
        ] {
            assert!(is_client_abort(target, message), "{message}");
        }
        // Other server errors, and other modules, stay errors
        assert!(!is_client_abort(
            target,
            "server connection error: hyper::Error(HeaderTimeout)"
        ));
        assert!(!is_client_abort(
            "grizzco_lab::web",
            "server connection error: hyper::Error(IncompleteMessage)"
        ));
    }
}
