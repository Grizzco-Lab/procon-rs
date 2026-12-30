# CLAUDE.md

- Do not add any unused packages
- Add and remove dependencies with `cargo add` / `cargo rm` (-F for features; no unused features). Editing Cargo.toml by hand is fine for what cargo cannot do (feature groups, workspace settings, cleanup). Never edit Cargo.lock by hand.
- Call `cargo fmt` to format the code after finish editing. Use `prettier` for html.
- All the comments and docs must be in English. Chinese should never appear in the code. (The one exception is the page's Simplified Chinese dictionary, `crates/grizzco-lab/web/i18n-zh.js`, which is data.)
- Keep it simple.
- rust has great inline doc feature (/// to struct, member, functions, and //! to the top of the file). You should leverage it as if you're really writing rust.
- follow what's there in the code; do not hallucinate.
- use core/alloc instead of std whenever possible. (I think this practice is good)

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

Grizzco Lab (until 2026-09-29 ProCon Studio) records Nintendo Switch gameplay for training datasets: Pro Controller input, timestamped, next to the console's video and sound. The README is the short introduction and `doc/manual.md` the user guide; CONTRIBUTING.md has the same architecture in more words and how to run your own lab; `doc/index.html` is the features page and `doc/notes.html` the field notes (what we tried and what we measured), both on `doc/site.css` and `doc/site.js` (screenshots in `doc/images/`); `doc/story.html` is the project's story in English and Chinese (ideas, decisions, dead ends and optimisations, chapter by chapter, with a new chapter after each major milestone: its end says how), its videos `doc/story/<scene>-<lang>.mp4` rendered from the page's own canvas scenes by `node doc/story/render.mjs [scene]` (headless Chrome, ffmpeg).

The details of each part are in a `CLAUDE.md` in its own folder, which loads when you work on the files there. Read it before you change that part, and keep it true when you do. This file goes with every request, so it stays short: what only one part needs goes into that part's file.

The root `Cargo.toml` is a virtual workspace; every package is a crate under `crates/` (the repository keeps the name procon-rs for now):

- `procon-proxy` (`crates/procon-proxy`, config `proxy.toml`): USB proxy on a Raspberry Pi 4 between the Pro Controller and the Switch (USB gadget); streams timestamped frames over TCP (`[stream] port`, 7331) and takes replayed actions (`[replay] port`, 7332); resets the controller at start.
- `procon-core` (`crates/procon-core`): what the proxy and the lab share, so the proxy never builds the lab's crates: frames and dumpers (`dump`), session folders with `controller.bin` (`recorder`), the frame link (`stream`), replayed actions and the replay port (`replay`), and the TOML loader with the `[logging]` section (`config`).
- `grizzco-lab` (`crates/grizzco-lab`, config `config.toml`, a copy of `config.example.toml` that git ignores): Grizzco Lab on the Linux host with the capture card, each app a module of it (`src/studio`, `src/inspect`, `src/cuttlefish`, `src/vision`, `src/predictor`, `src/pipeline.rs`, `src/catalog.rs`; `src/web.rs` serves the page from `web/` and every app's routes). Web dashboard with seven apps: Studio (live preview, controller view incl. 3D, recording with sound and game settings, technique markers, replay, data, motion), Inkspector (recorded sessions frame by frame: labels, delays, sound, overlays, predictions, object labeling), Cuttlefish (a chat with the AI reviewer, saved in reviews; VOD reviews with comments and drawings; a Translate view for jargon over the glossary; a Knowledge view managing the `cuttlefish` store), Vision (detection and tracking with `gameplay-vision` through our classes, dataset overview, send to labels), Predictor (AgentZero's IDM on any video, its predictions against the truth; AgentZero's policy online, on a video or on the live capture, where it can play the Switch), Pipeline (both GPU machines side by side and alike, this host and a Windows VM (`win11` in AgentZero's queue), and the experiment queue, live: what runs on each GPU with its progress and loss, each machine's vitals, what waits in the order the user drags it into, results and history) and Catalog (the user's own HTML pages and their README from the local data folder's `catalog/`, a tab each, sandboxed). Every project is used from the page, not the CLI.
- `crates/frame-viewer`: the Studio's **Open window**: the software console's picture in a window on the desktop, straight from a frame socket of its own (`[video] window_command`), no encoder or browser in the way. The newest frame only (`frames::Newest`, three buffers going round), uploaded and scaled to the window by the GPU through SDL2's GL renderer (the system's `sdl2-compat`; the only crate linking it, so never in the Pi's build), swapped without waiting for the screen, its aspect kept; F or F11 fullscreen, Esc leaves it, Q quits; `--times` logs each frame's times for measuring. `__GL_VRR_ALLOWED=0` unless set (a steady 60 fps gains nothing and some panels black out entering VRR). Listens, and the emulator reconnects, so it comes and goes without touching a job.
- `crates/frame-mosaic`: every player's picture on one for the Studio: `frame-mosaic --out <the lab's socket> <input> <input> [<input> <input>]` listens on the frame sockets of two to four software consoles and connects to the lab's input `frames:` as an emulator does, sending 1920x1080 at most 60 times a second: two side by side, three or four in a grid of 2x2, each at half its size, a console not connected black. Nothing is scaled while the lab is not reading. No dependencies. Started by hand for now; the page has no control for it yet.
- `crates/grizzco-bot`: a hand-written Salmon Run bot in Rust, which plays the emulator from the game's state and the controller alone (`play`, `replay`, `check`, `serve`), and the offline world AgentZero's policy learns in (`gym`). What it reads that comes from the game (the game's tables, `weapons.json`, the terrain) is in the local data folder (`$GRIZZCO_DATA`, by default `~/.local/share/grizzco-lab`), never in a repository. Depends on `gameplay-data` and `ink-map` only. Details in its `CLAUDE.md`.
- `crates/ink-map`: who holds the ink at any place of the stage, from the game's own paint map. Details in its `CLAUDE.md`.
- `crates/gameplay-data`: recording format, per-frame alignment, labels, calibration, the true camera turn (AgentZero's per-session fits), the game state's rows and the game's own tables they index (a local file, `tables`); Python bindings (`python` feature, maturin) used by the AgentZero training project (`../AgentZero`, which builds it from `../procon-rs/crates/gameplay-data`: keep it there).
- `crates/gameplay-vision`: object detection (YOLOv8 in candle, CPU; `cuda` feature) and SORT-like tracking on session video, the object label files shared with the labeling tool (`<annotations>/<session>/<segment>.objects.jsonl`, `classes.json`) and prelabeling; `hud`: the Salmon Run HUD (wave, timer, eggs) read from any video by blobs and template matching (`src/hud/templates.txt`, learned from our sessions' countdowns and, for waves 4 and 5, Eggstra Work in Azu's streams; egg counts of 100 and up stretched before matching), and the timer's physics into a per-video `wave_starts.json` with `to_video_time(wave, timer_s)`; CLI `gameplay-vision` (`detect`, `track`, `prelabel`, `render`, `hud scan|read|time|learn`). Its README has the plan toward Salmon Run detection and 3D placement.
- `crates/cuttlefish`: the AI reviewer's backend and CLI: source importers, the knowledge store with hybrid retrieval, the glossary, the reviewer with its knowledge tools, the scene call and the deep eval. Keys only from the environment; the data folder is outside the repository. Details in its `CLAUDE.md`.
- Names kept from ProCon Studio because existing data lives under them: the `procon-*` localStorage keys, `~/.config/procon/` (the env file, `$PROCON_ENV`), `~/.cache/procon-cuttlefish` (models, frames, the Pipeline sampler's `pipeline-gpu.jsonl`, `pipeline-now.json`, lock and log, the Studio's `game-items.json`, the kept `glossary.json` and `knowledge-panels.json`) and the link's `PROCON` header.
- `cargo run -p procon-proxy --example fake_proxy [port] [--still | --bursts]` stands in for the proxy (replayed actions on the next port, applied to its reports; `--still`: its controller at rest; `--bursts`: at rest but for a second of play in every four, a person taking over now and then).
- `tools/emulator`: a software console, an emulator in place of the Switch: its controller, picture, sound and memory. Details in its `CLAUDE.md`, the commands in its README.

## Common Commands

```bash
cargo build --release                 # every crate: grizzco-lab, procon-proxy and the CLIs
cargo test --workspace                # every crate's unit tests
cargo clippy --workspace --all-targets
cargo fmt                             # Rust; `prettier --write` for crates/grizzco-lab/web/*.html, doc/index.html, doc/notes.html and doc/story.html
node doc/story/render.mjs [scene]     # the story's videos from its canvas scenes (--at 2,6 --out <dir> for stills)
cp config.example.toml config.toml    # once: the lab's own settings, which git ignores
./scripts/run.sh                      # Grizzco Lab with config.toml (cargo build --release -p grizzco-lab)
./scripts/deploy.sh [ssh-host]        # cross-compile procon-proxy (-p procon-proxy, aarch64-unknown-linux-musl, rust-lld), copy to the Pi, restart
./scripts/run-proxy.sh                # build and run procon-proxy on the Pi itself
cargo run -p procon-proxy --example fake_proxy 7397   # synthetic controller for a test lab
python3 -I tools/emulator/test_new_job.py   # New job against a stand-in game
cargo run -p procon-proxy --example emu_proxy 7397    # an emulator's controller, tools/emulator (needs /dev/uinput)
```

Both binaries take `--config <path>`; the lab saves dashboard settings to `<config>.state.json` next to it. The lab's `config.toml` is the machine's own (`/config.toml` in `.gitignore`; `scripts/run.sh` refuses to start without it), made from `config.example.toml`, which has generic examples and everything machine-specific commented out; `proxy.toml` is tracked and drives a console (`[proxy] console = true`), and `scripts/deploy.sh` copies it to the Pi. Log level: `[logging] level` (error, warn, info, debug, trace).

Testing Grizzco Lab: with a scratch config, port and data folder, never the lab the user is running; the recipe and the headless checks are in `crates/grizzco-lab/CLAUDE.md`.

## Target Platform
- Proxy: `aarch64-unknown-linux-musl` (static ARM64 binary, linked by rust-lld; see `.cargo/config.toml`, `scripts/deploy.sh`), built as its own package (`-p procon-proxy`: of ours only `procon-core` and `gameplay-data`, none of the lab's crates), run as root on the Pi.
- Grizzco Lab: a Linux host with ffmpeg (NVENC by default), PulseAudio and a V4L2 capture card; SDL2 for `frame-viewer`, which `scripts/run.sh` builds only when the config names `window_command` (`cargo build`, `test` or `clippy` over the whole workspace need it too).
