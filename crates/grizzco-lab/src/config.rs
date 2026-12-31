//! Configuration of the lab (`config.toml`)

use std::path::PathBuf;

use procon_core::config::LoggingConfig;
use serde::{Deserialize, Serialize};

/// On unless the file says otherwise
fn yes() -> bool {
    true
}

/// Grizzco Lab's configuration (`config.toml`)
#[derive(Debug, Serialize, Deserialize)]
pub struct LabConfig {
    /// Where the proxy streams frames from
    pub proxy: RemoteProxyConfig,
    /// Dashboard server
    pub web: WebConfig,
    /// Session recording defaults
    pub recording: RecordingConfig,
    /// Video capture
    pub video: VideoConfig,
    /// The Studio app
    #[serde(default)]
    pub studio: StudioConfig,
    /// The Inkspector app
    #[serde(default)]
    pub inspect: InspectConfig,
    /// The Cuttlefish app
    #[serde(default)]
    pub cuttlefish: CuttlefishConfig,
    /// The Vision app
    #[serde(default)]
    pub vision: VisionConfig,
    /// The Predictor app
    #[serde(default)]
    pub predictor: PredictorConfig,
    /// The Pipeline app
    #[serde(default)]
    pub pipeline: PipelineConfig,
    /// Logging configuration
    pub logging: LoggingConfig,
}

/// The Studio app
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct StudioConfig {
    /// The file orders to the bot are written to, which a playing
    /// `grizzco-bot` reads before each look (its `GB_ORDERS`), its answers in
    /// `<file>.said` beside it ([`crate::studio::orders`]); relative to this
    /// config's folder; none, and the page offers no orders
    pub orders: Option<PathBuf>,
}

/// The Inkspector app's data
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct InspectConfig {
    /// Folder holding the session folders; by default the recording
    /// prefix's folder
    pub root: Option<String>,
    /// AgentZero's `calibration.json` with each session's video delay,
    /// relative to this config file; by default
    /// `../AgentZero/calibration.json`. A missing file means no calibration.
    /// AgentZero's `sessions.json` next to it gives the sessions' camera
    /// turn fits, which the truth's camera turn comes from.
    pub calibration: Option<String>,
    /// Folder of object labels (`classes.json`, `<session>/<segment
    /// stem>.objects.jsonl`), relative to this config file; by default
    /// `Annotations` next to the root
    pub annotations: Option<String>,
    /// The box tracker behind the labeling mode's Follow (AgentZero's
    /// `agentzero-track-serve`); by default `http://127.0.0.1:7340`
    pub tracker: Option<String>,
    /// Command the page's "Start tracker" runs; by default `uv run
    /// agentzero-track-serve --port <the tracker's port>`
    pub tracker_command: Option<Vec<String>>,
    /// Folder that command runs in, relative to this config file; by
    /// default `../AgentZero`
    pub tracker_dir: Option<String>,
}

/// The Cuttlefish app: video reviews with comments and drawings
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CuttlefishConfig {
    /// Folder of review folders (`<id>/review.json`, and the video when it
    /// lives there), relative to this config file; by
    /// default `Reviews` next to the Inkspector's root
    pub reviews: Option<String>,
    /// The `cuttlefish` crate's data folder (documents, index, glossary,
    /// inbox, assets), relative to this config file; by default `Knowledge`
    /// next to the Inkspector's root. It may be a synced folder; the
    /// embedding model stays in `~/.cache/procon-cuttlefish`. The API key is never
    /// read from the config, only from `ANTHROPIC_API_KEY`.
    pub knowledge: Option<String>,
    /// What answers the chat and the translator: `api` (the Anthropic API
    /// with `ANTHROPIC_API_KEY`), `claude-cli` (the logged-in Claude Code
    /// CLI, on the user's own subscription) or `auto` (the API when the key
    /// is set, else the CLI when `claude` is on PATH); by default `auto`
    pub backend: Option<String>,
    /// Model answering the chat; by default claude-opus-5-5 on either
    /// backend
    pub model: Option<String>,
    /// Effort of the chat, questions and the deep eval: `low`, `medium`,
    /// `high`, `xhigh` or `max`; by default `max`. The translator and the
    /// slang suggestions run at `medium`
    pub effort: Option<String>,
    /// Effort of the scene call, the first look at a video's frames before
    /// an answer about them (`cuttlefish::scene`); by default `xhigh`
    /// (`cuttlefish::llm::SCENE_EFFORT`): at `max` it once thought through
    /// its whole output limit and wrote nothing
    pub scene_effort: Option<String>,
    /// Whether the chat and questions on the API may also search the web
    /// and read pages (Anthropic's web search and web fetch), after the
    /// knowledge store; by default true
    pub web_search: Option<bool>,
    /// Model translating and explaining in the Translate view; by default
    /// `model`
    pub translate_model: Option<String>,
    /// Slang suggestions the model is sure enough of are approved at once
    /// (the user can still undo them); by default true
    pub slang_auto_apply: Option<bool>,
    /// The confidence (0 to 1) from which a suggestion is approved at once;
    /// by default 0.6
    pub slang_threshold: Option<f32>,
    /// The Overfishing Wiki's address for its import (`cuttlefish::overfishing`);
    /// none, and the import is refused
    pub overfishing_site: Option<String>,
}

/// The Vision app: object detection and tracking on recorded sessions
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct VisionConfig {
    /// Folder of the last results per segment, relative to this config
    /// file; by default `Vision` next to the Inkspector's root
    pub results: Option<String>,
    /// Size of the pretrained COCO YOLOv8 chosen at first: `n`, `s` or `m`;
    /// by default `n`
    pub size: Option<String>,
    /// Our own weights (safetensors, the `gameplay-vision` crate's tensor
    /// names), relative to this config file; offered as "Custom" next to
    /// the COCO sizes
    pub weights: Option<String>,
    /// Size of the network in `weights` (`n`, `s`, `m`, `l`, `x`); by
    /// default `n`
    pub weights_size: Option<String>,
    /// Class names of `weights`, relative to this config file: a JSON array,
    /// a `classes.json` or one name per line
    pub classes: Option<String>,
    /// Lowest score kept; by default 0.25
    pub confidence: Option<f32>,
    /// The Salmon Run detector (AgentZero's `agentzero-detect-serve`),
    /// offered next to the COCO models; by default `http://127.0.0.1:7341`
    pub detector: Option<String>,
    /// Command the page's "Start detector" runs; by default `uv run
    /// agentzero-detect-serve --port <the detector's port>`
    pub detector_command: Option<Vec<String>>,
    /// Folder that command runs in, relative to this config file; by
    /// default `../AgentZero`
    pub detector_dir: Option<String>,
}

/// The Predictor app: the inverse dynamics model's predictions on any video
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PredictorConfig {
    /// The AgentZero folder, where `uv run agentzero-predict` runs and
    /// `runs/*/best.pt` are the checkpoints, relative to this config file;
    /// by default `../AgentZero`
    pub agentzero: Option<String>,
    /// Folder of stored predictions (`<video>/<checkpoint>/pred.jsonl` and
    /// `run.json`), relative to this config file; by default `Predictions`
    /// next to the Inkspector's root
    pub results: Option<String>,
}

/// The Pipeline app: the GPU and the experiment queue agents keep
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PipelineConfig {
    /// The queue file (AgentZero's `agentzero-queue` writes it), relative
    /// to this config file; by default `runs/queue.json` in the AgentZero
    /// folder (`[predictor] agentzero`)
    pub queue: Option<String>,
    /// The Proxmox host whose ZFS pools hold the VMs' disks, read over ssh
    /// once a minute (its name in the ssh config); none by default
    pub storage_host: Option<String>,
    /// What runs there for the pools; by default `zpool list -Hp -o
    /// name,size,alloc,free,cap,frag`
    pub storage_command: Option<String>,
}

/// The machine running `procon-proxy`
#[derive(Debug, Serialize, Deserialize)]
pub struct RemoteProxyConfig {
    /// `host:port` of the proxy's `[stream]` port
    pub address: String,
    /// `host:port` of the proxy's `[replay]` port
    pub replay_address: String,
}

/// Dashboard server configuration
#[derive(Debug, Serialize, Deserialize)]
pub struct WebConfig {
    /// Port for the dashboard
    pub port: u16,
    /// Host names the dashboard answers to besides `localhost` and IP
    /// addresses (e.g. `studio.example.com` behind a proxy); others are
    /// refused, which stops DNS rebinding
    #[serde(default)]
    pub allowed_hosts: Vec<String>,
}

/// Session recording defaults
#[derive(Debug, Serialize, Deserialize)]
pub struct RecordingConfig {
    /// Path prefix for session folders until one is set from the dashboard
    pub prefix: String,
}

/// Video capture configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoConfig {
    /// Input at first launch: "screen", a device like "/dev/video0",
    /// "frames:<path>" for a software console's Unix socket, or "" for none
    pub input: String,
    /// A software console's Unix socket the dashboard offers as an input
    /// ([`crate::studio::frame_socket`]); an absolute path
    #[serde(default)]
    pub frame_socket: Option<String>,
    /// A software console's memory socket (`RYUJINX_MEM_SOCKET`), read only:
    /// a recording then also writes `state.bin`, and the Studio shows the game's
    /// map ([`crate::studio::game_state`]); an absolute path
    #[serde(default)]
    pub mem_socket: Option<String>,
    /// The same console's texture socket (`RYUJINX_TEXTURE_SOCKET`), read only: the
    /// game's own map of the ink, a layer of the Studio's map
    /// ([`crate::studio::ink_layer`]); an absolute path
    #[serde(default)]
    pub texture_socket: Option<String>,
    /// While the input is a software console's (`frames:<path>`), the
    /// controller's frame stream comes from here (its `emu_proxy`, `host:port`)
    /// instead of `[proxy] address` ([`crate::studio::route`]); none, and
    /// every input uses `[proxy] address`
    #[serde(default)]
    pub console_address: Option<String>,
    /// Likewise the replay port the Replay panel and AgentZero write to, in
    /// place of `[proxy] replay_address`
    #[serde(default)]
    pub console_replay_address: Option<String>,
    /// Likewise the sound source (the monitor of the console's own sink), in
    /// place of `audio_input`; "" for none
    #[serde(default)]
    pub console_audio_input: Option<String>,
    /// The `live.json` a running RL job keeps writing: the Studio draws its
    /// reward over the preview; relative to this config's folder; none, and
    /// the page asks nothing
    #[serde(default)]
    pub rl_live: Option<PathBuf>,
    /// The file `grizzco-bot play --live` keeps writing: the Studio draws its
    /// predictions over the preview; relative to this config's folder; none, and
    /// the page asks nothing
    #[serde(default)]
    pub bot_live: Option<PathBuf>,
    /// What the Studio's Start console runs to bring a software console up,
    /// in this config's folder, until Stop or the lab's end
    /// (`tools/emulator/console.sh`); none, and the page offers nothing
    #[serde(default)]
    pub console_command: Option<Vec<String>>,
    /// What the Studio's Open window runs: a window on the desktop showing
    /// the console's picture from a frame socket of its own (`frame-viewer`),
    /// in this config's folder, until Close or the lab's end; none, and the
    /// page offers nothing
    #[serde(default)]
    pub window_command: Option<Vec<String>>,
    /// The X display of that window; by default the desktop session's, read
    /// when it opens
    #[serde(default)]
    pub window_display: Option<String>,
    /// What the Studio's New job runs, in this config's folder, until it ends
    /// (`tools/emulator/new_job.py`); none, and the page offers nothing
    #[serde(default)]
    pub new_job_command: Option<Vec<String>>,
    /// The site the stage maps and icons of the Studio's Game map and of
    /// Cuttlefish's stage maps are fetched from, each once into the local
    /// cache: one laid out as Salmon Learn NW's, its pictures under
    /// `assets/img/` ([`crate::studio::stage_pictures`]); none, and nothing is
    /// fetched: the Game map stays plain
    #[serde(default)]
    pub stage_pictures: Option<String>,
    /// Capture frame rate
    pub fps: u32,
    /// Extra ffmpeg input options for V4L2 devices, such as format and size
    pub v4l2_args: Vec<String>,
    /// Read a V4L2 device ourselves (memory-mapped, a few buffers, the
    /// kernel's timestamps) when `v4l2_args` ask for no more than YUYV at a
    /// size; ffmpeg reads it otherwise, and when reading it ourselves fails
    #[serde(default = "yes")]
    pub v4l2_direct: bool,
    /// Recorded height in pixels, 0 for the source size; the dashboard can change it
    pub record_height: u32,
    /// Recorded frame rate; the dashboard can change it
    pub record_fps: u32,
    /// ffmpeg encoder options for recordings
    pub encoder: Vec<String>,
    /// Recording file extension
    pub extension: String,
    /// The largest preview height in pixels (1080, 720, 540 or 360), which it
    /// has only when a page shows it that large; unless it follows the recording
    pub preview_height: u32,
    /// Preview frame rate, unless it follows the recording
    pub preview_fps: u32,
    /// ffmpeg encoder options for the live preview; keep them low latency
    pub preview_encoder: Vec<String>,
    /// PulseAudio source recorded as the videos' sound track, such as the
    /// capture card's (`pactl list short sources`); "" for none
    pub audio_input: String,
    /// How much later the source's sound arrives than its picture, in ms
    pub audio_offset_ms: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The template a machine's `config.toml` is made from reads, and names
    /// nothing a fresh machine lacks
    #[test]
    fn the_example_config_reads() {
        let config: LabConfig = procon_core::config::load(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config.example.toml"
        ))
        .unwrap();
        config.logging.validate().unwrap();
        assert!(config.video.mem_socket.is_none() && config.video.console_command.is_none());
        assert!(config.video.stage_pictures.is_none());
        assert!(config.studio.orders.is_none());
        assert!(config.cuttlefish.overfishing_site.is_none());
        assert!(config.pipeline.storage_host.is_none());
    }
}
