# Contributing

How to run your own lab, how the code is laid out, how the pieces fit, and
how to work on it. For what the project is, see the [README](README.md) and
the [features page](https://article.cjr.host/grizzco-lab/); every app's panels are in the
[manual](doc/manual.md).

## Run your own lab

There is no package: you build the lab and the proxy from this repository,
on a Linux PC with a capture card and a Raspberry Pi 4 between the
controller and the Switch. The lab has no login, so keep it on your own
network (see [Remote access](#remote-access)); Cuttlefish answers with your
own Anthropic API key.

### How it fits together

```
Pro Controller ──USB──> Raspberry Pi 4 (procon-proxy) ──USB gadget──> Nintendo Switch
                              │ TCP :7331 frames, :7332 replay
                              v
Switch HDMI ──capture card──> Linux PC (grizzco-lab) ──> dashboard :8090
                                              └──> <prefix>YYYY-MM-DD_HH-MM-SS/
```

- **`procon-proxy`** (on the Pi): presents itself to the Switch as a wired Pro
  Controller and forwards reports both ways (input to the Switch; rumble, LEDs
  and subcommands to the controller). Each input report is stamped with the
  Pi's clock and a sequence number and streamed to the lab on
  `[stream] port`, with a heartbeat each second while the controller is quiet.
  Actions sent to its `[replay] port` replace (or mix with) the controller's.
- **`grizzco-lab`** (on the PC): Grizzco Lab. Connects to the proxy,
  captures video and sound with ffmpeg, serves the dashboard and records
  sessions.
- **`crates/procon-core`**: what the two share: the frames, the link between
  them, the replayed actions and the session folders.
- **`crates/gameplay-data`**: the recording format and the per-frame alignment
  of controller input to video, shared with the training code through Python
  bindings.

### Requirements

- Raspberry Pi 4 (or another Linux board with a USB device controller), with
  USB gadget support
- Nintendo Switch or Switch 2, docked, and a wired Pro Controller
- A Linux PC with `ffmpeg` and a capture card (tested with the Elgato 4K X and
  the AVerMedia Live Gamer Ultra 2.1); an
  NVIDIA GPU for the default NVENC encoders, or libx264 (see `config.example.toml`).
  PulseAudio for recording sound
- Rust (stable; `rust-toolchain.toml` adds the `aarch64-unknown-linux-musl`
  target)

### Quick start

Everything runs from the PC.

1. Deploy the proxy. This cross-compiles `procon-proxy` as a static binary,
   copies it with `proxy.toml` to `~/procon` on the Pi and restarts it there
   (it needs `sudo` on the Pi for the USB gadget):

   ```bash
   ./scripts/deploy.sh [ssh-host]   # default host: pi4
   ```

   To build on the Pi instead, run `./scripts/run-proxy.sh` there.

2. Copy `config.example.toml` to `config.toml` (git ignores it), set the
   proxy's address there (`[proxy] address` and `replay_address`), then start
   Grizzco Lab:

   ```bash
   ./scripts/run.sh
   ```

   It builds it first (`cargo build --release -p grizzco-lab`): after an
   update of the code that takes about 15–45 s, after a change of
   dependencies or a toolchain update over a minute; the dashboard answers
   once it is built. Ctrl-C stops it step by step, each step in the log:
   AgentZero, the recording (its file finished), what the page started,
   the capture, then the requests still under way, which get 2 s before
   they are left and named. A second Ctrl-C quits at once (exit code 130),
   naming the step it cut short.

3. Open `http://<pc>:8090`.

Without a Pi, `cargo run -p procon-proxy --example fake_proxy [port]
[--still]` streams a synthetic controller (`--still`: at rest, as if put
down) and takes replayed actions on the next port; point `[proxy] address`
at `localhost:7331` and `replay_address` at `localhost:7332`. Without a
capture card, `[video] input` can be a video file, played in a loop as if
live. With neither, a software console can stand in for the Switch, the picture
coming in through a Unix socket and the controller going out through a
virtual pad and a DSU server, started and stopped from the Studio:
[`tools/emulator`](tools/emulator/README.md). A lab that serves both, a
Switch through the capture card and a software console, gives the console
its own controller link, replay port and sound (`[video] console_address`,
`console_replay_address` and `console_audio_input`: its `emu_proxy`'s ports
and the monitor of its sink): while the Studio's input is the console's
socket the link, the Replay panel, AgentZero and the recordings use those,
any other input `[proxy]` and `audio_input`, switched with the input, no
restart.


### Recordings

A session is a folder named from the path prefix and the start time: prefix
`/data/procon/mk8-` records into `/data/procon/mk8-2026-09-24_21-40-05/`. The
prefix's folder must exist. Before a recording day, go through
[doc/recording-checklist.md](doc/recording-checklist.md).

| File | Contents |
|---|---|
| `controller.bin` | 80-byte frames, little endian: Unix ms on the Pi (u64), report size (u8, 0 for a heartbeat), sequence number (u32), µs from the proxy reading the report to the Switch taking it (u16, 0 if unknown), 1 padding byte, the 64-byte HID report |
| `video-01.mkv`, `video-02.mkv`, … | One file per stretch between pauses: constant-rate H.264 with a keyframe every second, plus an Opus sound track (48 kHz stereo) when "Record sound" is on |
| `session.json` | Start/stop times, the proxy's address and clock offset, frame and dropped-frame counts, the video input, size and frame rate, each file's first-frame time (`start_unix_ms`, and `audio_start_unix_ms` with sound), `game_settings`, each file's `capture` when the lab read the capture card itself (`{frames, corrupted, dropped}`: the frames the card sent while it recorded, the corrupted or short ones skipped and those its driver dropped; the frame before stands in for each) and, if any were marked, `markers`: `[{kind: "technique", label, term?, t_start_ms, t_end_ms, created_ms}]` in PC Unix ms (the controller frames' clock); after a bot run, `bot`: `{own_session, log, plays: [{checkpoint, cpu, limits, seconds, start_ms, end_ms, ended, sent}], takeovers: [{t_start_ms, t_end_ms, channels, buttons}]}` in the same clock |
| `agentzero.jsonl` | Bot runs only: one line per action of the policy, with `t_ms` (PC Unix ms), the frame it saw (`seen`, `captured_ms`), `buttons` and `button_probs`, the sticks and gyro it wanted (`send`), the line `sent` (after the limits; the neutral line while you took over; null while it only watched) and `takeover` (whether you had control) |

To line them up on the PC's clock:

- Frame `n` of a video file was captured at its `start_unix_ms` plus
  `n / video.fps` seconds. `start_unix_ms` is when the capture card delivered
  the first frame to the kernel, not when it reached the lab.
- A controller frame's time is its timestamp plus `proxy.clock_offset_ms`
  (the smallest PC-minus-Pi difference seen over 10 s, so it includes the
  shortest network delay).
- The game itself takes time from input to picture: the frame at video time
  `t` shows the input from `t - video_delay_ms`. That delay differs per setup
  and session; AgentZero measures it into `calibration.json`, and the
  Inkspector shows and edits it.
- The sound track starts with the first frame (shifted by
  `[video] audio_offset_ms`), so both tracks start at 0 in the file.

`gameplay-data` implements all of this (`align::constant_rate_times`,
`align::align`), in Rust and Python.

#### Replaying actions

To see what a model does, play actions to the Switch from the Replay panel:
load a session folder, a `controller.bin` or a `.jsonl`, then Play. The lab
sends them to the proxy's replay port; while it plays, the Switch gets the
replayed input instead of the controller's (and that is what gets recorded),
and the controller takes over again on Stop or at the end. "Mix with the
controller" combines the two instead, so you can correct a replay as it plays:
buttons pressed on either count, each stick is the controller's while you push
it past a deadzone (300 raw units from the centre, beyond where a resting stick
reads) and the gyro while you turn faster than 10 °/s, else the replay's. The
proxy does the mixing: after updating, deploy it again (`./scripts/deploy.sh`).

A `.jsonl` file has one action per line:

```json
{"t_ms": 40, "buttons": ["zr"], "left_stick": [2048, 3500], "right_stick": [1200, 2048], "gyro": [0, -300, 12]}
```

Fields left out keep the controller's own values. Sticks are raw 12-bit
(center ≈ 2048), `gyro`/`accel` raw IMU units; see
`crates/procon-core/src/replay.rs`. A model can also connect to the replay port
itself and stream lines (without `t_ms`) as it predicts them. The line
`{"wake": true}` there wakes a sleeping Switch 2 (see
[Waking a Switch 2](#waking-a-switch-2)).

### Waking a Switch 2

A sleeping Switch 2 wakes for a Bluetooth signal from a controller it has
paired with, so the Pi pairs with it once, for a few seconds a Pro Controller 2
on the console's USB port. With the console awake (for half a minute at least)
and the proxy stopped:

```bash
sudo ./procon-proxy --config proxy.toml --register
```

The log says "Paired", and the proxy goes on as usual. From then on Home on the
controller wakes the console while it sleeps, as do the Studio's Wake console
and `sudo ./procon-proxy --config proxy.toml --wake`. The console's address is
kept in `proxy.toml.console`; register again if the console forgets its
controllers.

### Configuration

Both programs take `--config <path>`.

`config.toml` (Grizzco Lab, on the PC; a copy of `config.example.toml`, which
explains every setting):

| Section | Sets |
|---|---|
| `[proxy]` | `address` (the Pi's stream port) and `replay_address` (its replay port) |
| `[web]` | Dashboard `port`, and `allowed_hosts`: host names besides `localhost` and IP addresses it answers to (see [Remote access](#remote-access)) |
| `[recording]` | Default path `prefix` until one is set on the dashboard |
| `[video]` | First `input` (`"screen"`, `/dev/video0`, a video file played in a loop as if live, `"frames:<path>"` for a software console's Unix socket, or `""`), `frame_socket` (the path of a software console's socket, which the Studio then offers as an input), `console_address`, `console_replay_address` and `console_audio_input` (that console's own controller link, replay port and sound while it is the input, each in place of `[proxy] address`, `replay_address` and `audio_input`, the general one when left out) and `console_command` (what the Studio's Start console runs: [`tools/emulator`](tools/emulator/README.md)), `window_command` and `window_display` (the Studio's Open window, the game on this machine's desktop with no encoder in the way), `new_job_command` (the Studio's New job), capture `fps`, `v4l2_args`, recorded size and rate, ffmpeg `encoder` and `preview_encoder` options, `audio_input` (a PulseAudio source, `pactl list short sources`) `audio_offset_ms`, a software console's `mem_socket` (its memory, read only: the game state a recording writes as `state.bin` and the Studio's Game map) and `texture_socket` (its textures: the Game map's ink layer), `rl_live` and `bot_live` (live files of a running RL job or bot that the Studio draws over the preview), and `stage_pictures` (a site laid out as Salmon Learn NW's, which allows private use only, whose stage maps the Game map and Cuttlefish then show; none by default, and the map stays plain) |
| `[studio]` | Optional: `orders`, the file orders to the bot are written to (its `GB_ORDERS`; its answers in `<file>.said`); none, and the Studio has no Orders |
| `[inspect]` | Optional: the Inkspector's `root` (folder of session folders), `calibration` (default `../AgentZero/calibration.json`; AgentZero's `sessions.json` beside it gives the camera turn fits) `annotations` (object labels, default `Annotations` next to the root), `tracker` (Follow's tracker, default `http://127.0.0.1:7340`), `tracker_command` and `tracker_dir` (what Start tracker runs, default `uv run agentzero-track-serve --port <port>` in `../AgentZero`); relative paths start at the config's folder |
| `[cuttlefish]` | Optional: `reviews` (one folder per review with its video, and the translator's `translations.jsonl`; default `Reviews` next to the root), `knowledge` (the knowledge store with its `inbox/`, default `Knowledge` next to the root), `backend` (`auto`, `api` or `claude-cli`), `model` and `translate_model`, `effort` (the chat's and questions', default `max`), `scene_effort` (the first look at a video's frames before an answer, default `xhigh`) `web_search` (default on) and `overfishing_site` (the Overfishing Wiki's address for its import, which allows private use only; none by default, and nothing is read; the CLI's `cuttlefish ingest overfishing --site <address>` gives one for a run) |
| `[vision]` | Optional: `results` (default `Vision` next to the root), `size` (COCO model first chosen: `n`, `s` or `m`), `weights` + `classes` + `weights_size` (your own model), `confidence` (0.25), `detector` (the Salmon Run detector, default `http://127.0.0.1:7341`), `detector_command` and `detector_dir` (what Start detector runs, default `uv run agentzero-detect-serve --port <port>` in `../AgentZero`) |
| `[predictor]` | Optional: `agentzero` (the AgentZero folder, default `../AgentZero`) and `results` (stored predictions, default `Predictions` next to the root) |
| `[pipeline]` | Optional: `queue` (the experiment queue agents keep, default `runs/queue.json` in `[predictor] agentzero`), `storage_host` (the Proxmox host whose ZFS pools are watched over ssh, `""` for none) and `storage_command` (what runs there, default `zpool list -Hp -o name,size,alloc,free,cap,frag`) |
| `[logging]` | `level`: error, warn, info, debug or trace |

`proxy.toml` (USB proxy, on the Pi):

| Section | Sets |
|---|---|
| `[proxy]` | `hidg_retry_delay_ms`: wait before reopening the HID gadget |
| `[dump]` | `autostart` a local backup session from launch until exit, at `prefix` |
| `[stream]` | `port` the lab connects to for frames (7331) |
| `[replay]` | `port` for JSON-line actions (7332) |
| `[performance]` | `enable_cpu_affinity`: pin the proxy to one CPU core |
| `[logging]` | `level` |

Two environment variables, which may also be set in the env file
`scripts/run.sh` loads:

| Variable | Names |
|---|---|
| `GRIZZCO_DATA` | The local data folder (default `$XDG_DATA_HOME/grizzco-lab`, else `~/.local/share/grizzco-lab`): what is derived from the game and never in the repository, read at run time. It holds the game's tables that a state file's numbers index (`game-tables.json`), the bot's weapons (`weapons.json`), the stages' terrain grids and navigation tables; and `catalog/`, the pages of your own the Catalog app shows. What reads the game's memory or plays the game needs them and says which file is missing; the Game map does without them, its names unknown |
| `GRIZZCO_CONSOLE_DIR` | The folder of the software console's sockets (`mem.sock`, `frames-agent.sock`) for `grizzco-bot`, unless its `--mem` and `--frames` name them |

### Remote access

The dashboard listens on every interface of the PC. To follow it from
elsewhere, reach the PC over a private network such as Tailscale:
`http://<the PC's Tailscale IP>:8090` works as it is, since IP addresses are
always accepted; a name (a MagicDNS name such as `my-pc` or
`my-pc.<tailnet>.ts.net`) must be listed in `[web] allowed_hosts`, which
refuses other names to stop DNS rebinding. The dashboard has no login: keep it
on your own network, never forwarded to the internet or shared publicly (such
as with Tailscale Funnel).

### Troubleshooting

- **"Failed to setup USB gadget"**: run the proxy as root (`sudo`).
- **"No USB device controller found"**: the board's USB port is not in device
  (gadget) mode; check that the kernel supports USB gadgets.
- **"Pro Controller not found"**: check the USB cable and permissions. The proxy
  waits for the controller as long as it takes.
- **"No controller input" although the console responds to the controller**:
  the controller is talking to the console over Bluetooth (it does this once it
  has been plugged into the console itself). The proxy resets it at start to
  force USB; if it happens while running, replug it and restart the proxy.
- **No video**: a capture card can only be opened by one program; close OBS.
- **"No frames from /dev/video0 in 1500 ms, reopening it"** at start: a card
  may give no frame on a start (the Elgato 4K X on every other one, the
  AVerMedia Live Gamer Ultra 2.1 on its first after a while), so the lab
  reopens it. The lab opens the card only while something needs its picture
  (a page showing the preview, a recording, AgentZero's live policy) and lets
  it go 15 s after, so this line comes with every page that starts watching.
- **"No new picture since …: the capture card rests"**: the picture stood
  still for 30 s while only pages watched it (the console asleep, or the card
  showing its own No Signal), so the lab reads neither the card's picture nor
  its sound. Look again, a page that comes to watch, or the lab itself every
  5 minutes looks at it for up to 6 s; a new picture wakes it. A recording or
  AgentZero's live policy reads it whatever it shows.
- **"The capture card lost N frames … skipped"**: the first loss is logged
  at once, then at most a line a minute while it goes on, with the rate
  per 1000 frames. A few at the start are harmless; a steady rate means
  the card's USB link struggles (here: the VM's USB passthrough, which
  suffers when the host is busy). Either way nothing broken reaches a
  recording; each file's count is in `session.json` (`capture`).
- **Ctrl-C takes a while**: the log says which step it is in (see
  [Quick start](#quick-start)); a second Ctrl-C quits at once.
- **Switch asleep**: the proxy logs "Switch stopped taking input" once and
  drops reports until it wakes. Home then wakes a Switch 2 the Pi is
  registered with (see [Waking a Switch 2](#waking-a-switch-2)), over
  Bluetooth. It also signals USB remote wakeup
  (`crates/procon-proxy/src/wake.rs`), which the Switch 2 ignores, as it does
  a Pro Controller plugged in directly; the original Switch may accept it
  (untested).

## Development

```bash
cargo build --release                  # every crate for this machine
cargo test --workspace                 # every crate's unit tests
cargo clippy --workspace --all-targets
cargo fmt

cargo run -p procon-proxy --example fake_proxy [port] [--still]  # synthetic controller, no Pi needed (default port 7331, replay on the next)
cargo run -p procon-proxy --example emu_proxy [port]             # an emulator's controller: a uinput pad and a DSU server (tools/emulator)
./scripts/run.sh                       # Grizzco Lab with config.toml (builds -p grizzco-lab)
./scripts/deploy.sh [ssh-host]         # cross-compile, copy and restart the proxy on the Pi
./scripts/run-proxy.sh                 # build and run the proxy on the Pi itself
```

The proxy is cross-compiled for `aarch64-unknown-linux-musl`: a static binary
linked by Rust's bundled `rust-lld` (`.cargo/config.toml`), so no C cross
toolchain or Pi sysroot is needed. `rust-toolchain.toml` adds the target.
The root `Cargo.toml` is a virtual workspace, every package a crate under
`crates/`, and the proxy is a package of its own (`cargo build -p
procon-proxy`): of ours it builds only `procon-core` and `gameplay-data`, never the
lab's crates (tokio, warp, the model and knowledge crates), which it has no
use for and which need a C compiler for the target.

To work on the lab without hardware, run `fake_proxy` on a free port, point
a copy of `config.example.toml` at it (`[proxy] address`, and `replay_address` at the
next port, a different `[web] port`, `[video] input = "screen"`, `""` or a
recorded video file, which plays in a loop as if live) and run
`target/release/grizzco-lab --config <copy>`. Dashboard settings are saved next to
that copy (`<name>.state.json`). The fake proxy applies replayed actions like
the proxy; `--still` keeps its synthetic controller at rest, so AgentZero's
actions can be sent to it without a "person" taking over.

After changing the page's layout or styles, run the layout check against
such a test lab (Node 22 or later and Chrome; no packages):

```bash
node scripts/layout-check.mjs http://127.0.0.1:<port>   # --only joy,salmon for some themes
```

It opens every app in headless Chrome, in each theme, in English and Chinese,
at 1440 px (apps in the top bar and in the rail) and at phone width (390 px),
and measures the boxes that broke before: the Studio's 3D stage (the SVG view
without WebGL) fills its panel, the top bar is one row at 1440 px, the
Cuttlefish chat bar sits at the bottom of the window, and no app widens the
page sideways. Every view is listed; failures are repeated at the end and the
exit code is 1. `CHROME` names another Chrome binary. The profile lives in a
temporary folder and is removed afterwards.

`scripts/gadget_procon.sh` and `scripts/cleanup_gadget.sh` set up and remove
the USB gadget by hand; the proxy does this itself
(`crates/procon-proxy/src/gadget.rs`).

### Python bindings

`crates/gameplay-data` builds a Python module, `gameplay_data`, with maturin
(`pyproject.toml`, the `python` feature). AgentZero depends on it as an
editable path dependency (`../procon-rs/crates/gameplay-data`, so the crate
stays there), and `uv` rebuilds it when the Rust sources change.

## Conventions

- Comments and docs in English; use `///` and `//!` doc comments.
- Add and remove dependencies with `cargo add` / `cargo rm`, with as few
  features as needed, and no unused packages. Edit `Cargo.toml` by hand only for
  what cargo cannot do; never edit `Cargo.lock` by hand.
- Prefer `core` and `alloc` over `std` where possible.
- Run `cargo fmt` after editing Rust, and `prettier --write` for HTML (the
  dashboard in `crates/grizzco-lab/web/` and the write-up in `doc/`).
- Keep it simple.

## Layout

| Path | What |
|---|---|
| `Cargo.toml` | The workspace (virtual): every package is a crate under `crates/` |
| **`crates/procon-proxy/`** | **The USB proxy on the Pi** |
| `src/main.rs` | Binary `procon-proxy` (`proxy.toml`, read by `src/config.rs`): reset the controller, set up the gadget, stream frames, forward |
| `src/device.rs` | The physical controller through hidapi; `reset()` replugs it through sysfs |
| `src/gadget.rs` | USB gadget with the Pro Controller's IDs (usb-gadget crate) |
| `src/proxy.rs` | Forwarding between controller and Switch, on two threads |
| `src/wake.rs` | USB remote wakeup on Home, through the DWC2 registers |
| `src/link.rs` | Whether the console sleeps, or refused the controller, from its own commands |
| `src/waker.rs` | Waking a registered Switch 2 over Bluetooth: on Home, on the replay port, with `--wake` |
| `src/register.rs` | `--register`: a Pro Controller 2 on the USB port until the console has paired |
| `src/pro2.rs` | What a Pro Controller 2 answers over USB, pairing included |
| `src/bluetooth.rs` | The wake signal, through a raw HCI socket |
| `src/priority.rs` | Real-time priority and optional CPU affinity |
| `examples/fake_proxy.rs` | Streams a synthetic controller like the proxy (or one at rest, `--still`) and applies replayed actions |
| `examples/emu_proxy/` | The proxy's link with an emulator as the console: actions go to a uinput pad (`uinput.rs`) and a DSU server for the gyro (`dsu.rs`), and stream back as frames; a person's real controller from a proxy's stream (`person.rs`) |
| **`crates/procon-core/`** | **What the proxy and the lab share** |
| `src/dump.rs` | `Dumper` trait, `AsyncDumper` (own thread), `FileDumper`, `MultiDumper` |
| `src/stream.rs` | Frame link: `FrameStreamer` on the proxy, `receive_frames` in the lab |
| `src/replay.rs` | Replay `Action`s, loading them, and the proxy's replay port |
| `src/recorder.rs` | Session folders and `controller.bin`: start/pause/resume/stop |
| `src/config.rs` | The TOML loader and the `[logging]` section both config files have |
| **`crates/grizzco-lab/`** | **Grizzco Lab on the PC, one module per app** |
| `src/main.rs` | Binary `grizzco-lab` (`config.toml`, read by `src/config.rs`): frame receiver, video, recorder, replay player, dashboard, and the exit on Ctrl-C |
| `src/exit.rs` | The exit's step under way and the blocking work in flight, named (`exit::blocking` runs every request's file, ffmpeg or model work), so a slow exit says what it waits for |
| `src/web.rs` | Dashboard server (warp): page, WebSocket, command API, and every app's routes under its prefix |
| `src/studio.rs` | The Studio app's coordinator: sessions, `session.json`, dashboard commands, saved settings, technique markers (open span, mark last N s, undo; each with its kind and item id, a technique or Lean's key of a weapon or special; `web/techniques.js` is their panel, the weapons and specials from `GET /api/cuttlefish/game-items`) |
| `src/studio/wake.rs` | The Studio's Wake the console, through the proxy's replay port |
| `src/studio/player.rs` | The Studio's Replay panel: plays actions to the replay port |
| `src/studio/parser.rs`, `src/studio/keystate.rs` | Input reports parsed into buttons, sticks and IMU samples |
| `src/studio/motion.rs` | Controller orientation from the IMU for Splatoon mode |
| `src/studio/video.rs`, `src/studio/v4l2.rs`, `src/studio/frame_socket.rs`, `src/studio/console.rs` | ffmpeg capture: input list, grabber, preview and recording encoders; a YUYV capture card read directly (`v4l2.rs`), or a software console's frames from a Unix socket (`frame_socket.rs`), started and stopped from the page, with its desktop window and New job (`console.rs`) |
| `src/studio/orders.rs`, `src/studio/orders/` | Orders to the bot in words: the form and its check, the grammar (`grammar.rs`, its words in `words.toml`, its test in `sentences.toml`), the small model for the rest (`model.rs`), the file to the bot and its answers |
| `src/studio/audio.rs` | Capture card sound from PulseAudio, for recordings |
| `src/inspect.rs` | Inkspector backend: sessions, frames, labels, delays, technique markers (read, replace, every session's) |
| `src/inspect/objects.rs` | Object labels of the Inkspector's labeling mode: `classes.json`, `<session>/<segment>.objects.jsonl`, atomic writes, Follow's write rules |
| `src/inspect/follow.rs` | Follow: boxes carried over the next frames by AgentZero's SAM 2 tracker, proxied from a thread; starts the tracker |
| `src/cuttlefish.rs` | Cuttlefish app backend: review folders (`review.json` with the chat, and the video, optional), video bytes with ranges, yt-dlp downloads into new or existing reviews, migration of the older flat layout, the chat endpoint over the shared knowledge store; pictures of other sites fetched once into the local cache (Lean's weapon and special icons) and Lean's Salmon Run weapons and specials for the Techniques panel |
| `src/cuttlefish/knowledge.rs` | Cuttlefish's Knowledge view: the store and embedder loaded once (the chat's retrieval too), search, glossary lookups and `Knowledge::translate` for the Translate view, import jobs, inbox uploads, overview, assets and thumbnails, document deletion |
| `src/cuttlefish/pedia.rs` | Cuttlefish's Overfishing Pedia: the terms in scope with sections, games and facets (`cuttlefish::pedia`), their review-comment mentions searched once and cached until the corpus or the names change, entries with quotes, fact cards, notes and deep questions; `GET source`, the context of a cited source or a quote for the page's source popover (`web/source.js`) |
| `src/vision.rs` | Vision app backend: detection runs on a thread, timings, stored results through our classes, dataset overview, send to labels |
| `src/vision/detector.rs` | The Salmon Run detector's client: AgentZero's `agentzero-detect-serve`, its health, runs streamed as JSON lines, and starting it |
| `src/predictor.rs` | Predictor app backend: `agentzero-predict` runs as a child process, stored predictions, windows of predictions and truth, agreement numbers |
| `src/predictor/online.rs` | The Predictor's online mode: `agentzero-play --json` on a paced video or the live capture's piped frames, the loop's latency, and the bot (`Bot`) that plays the Switch through the replay port with a person's input taking over |
| `src/pipeline.rs` | Pipeline app backend: the experiment queue file (read, reordered under its lock, what each runner takes next), both machines (this host, and the Windows VM's GPU, CPU and memory from its runner's file) sampled on a thread, each entry's processes (with its main one), CPU, progress (ended, stalled) and what its log says it runs, the timeline |
| `src/catalog.rs` | Catalog app backend: the user's own pages in the local data folder's `catalog/`, listed and served read-only and sandboxed |
| `web/` | Dashboard page (`index.html`, `style.css`, `app.js`, `controller3d.js`, `player.js` the video player of the apps, `inspect.js`, `sketch.js` drawing layer, `label.js`, `cuttlefish.js`, `knowledge.js`, `translate.js`, `vision.js`, `predictor.js`, `pipeline.js`, `catalog.js`, `i18n.js` and `i18n-zh.js` for the language, `icons/` icon set and gallery), embedded into the binary |
| **Libraries and CLIs** | |
| `crates/frame-viewer` | The Studio's Open window: a software console's frame socket in a window on the desktop, the newest frame only, scaled by the GPU through SDL2 |
| `crates/gameplay-data` | Recording format, alignment, labels, calibration, the camera turn from AgentZero's fits; Python bindings |
| `crates/gameplay-vision` | Object detection (YOLOv8 in candle) and tracking on session video; object labels and prelabels; CLI `gameplay-vision` (see its README) |
| `crates/cuttlefish` | AI reviewer backend and CLI `cuttlefish`: knowledge store (importers, inbox, name tables, assets, embeddings, search, glossary), `Reviewer` for the Anthropic API or the Claude Code CLI, and the knowledge tools the model looks the store up with on the CLI (`tools`, served as an MCP server by `mcp`; see its README) |
| `doc/` | Setup and dashboard write-up with screenshots (`index.html`), and the project's story (`story.html`; its videos rendered from the page's canvas scenes by `story/render.mjs`), published to GitHub Pages |

## How it works

### Proxy (on the Pi)

`crates/procon-proxy`, with the dumpers, the recorder, the link and the replay
port of `crates/procon-core`:

1. `device::reset()` replugs the controller through sysfs (`authorized` 0/1).
   A controller the console knows over Bluetooth connects to it wirelessly
   when idle, and the USB handshake then stalls; the reset drops that link.
2. `ProConGadget` sets up the USB gadget (Nintendo's vendor and product IDs)
   and returns the `/dev/hidg*` device.
3. `FrameStreamer` listens on `[stream] port`; with `[dump] autostart` a
   `Recorder` also keeps a local session. Both sit behind a `MultiDumper` in an
   `AsyncDumper`, whose thread drops frames rather than block the proxy.
4. `Proxy` forwards input reports (controller → Switch) and output reports
   (Switch → controller: rumble, LEDs, subcommands) on separate threads, since
   a write to the controller blocks for about 9 ms. The proxy raises its
   priority first (nice -10, `SCHED_FIFO` as root), and threads started after
   inherit it. Each frame's `forward_us` is the time from reading a
   report to the Switch taking it; the dashboard shows it as "Proxy +x ms".
5. While a client is connected to the replay port, the latest action replaces
   (or, with `mix`, combines with: buttons on either, each stick and the gyro
   the controller's while a person moves it past a deadzone) each input
   report before it is forwarded and recorded.
6. While the Switch sleeps, reports are dropped and Home wakes it: over
   Bluetooth (`waker.rs`) and by USB remote wakeup (`wake.rs`).

The controller asks to be polled every 8 ms and only sends on that beat; do not
change its polling interval (`usbhid.jspoll`): on the Pi 4 that breaks the
output endpoint and the Switch's handshake.

### Frame link

`crates/procon-core/src/stream.rs`: the proxy sends an 8-byte header, then 80-byte
frames (the `controller.bin` record, `gameplay_data::frame`), and an empty
frame (a heartbeat) after a second without reports. The lab counts sequence
gaps as dropped frames and keeps the smallest `host_now - proxy_timestamp`
over 10 s as the clock offset.

### Grizzco Lab (on the PC)

Paths in this and the following sections are in `crates/grizzco-lab/`.

- Frames from the link go through a `MultiDumper` to the `Recorder` and the
  dashboard's live feed.
- `Video` runs three kinds of ffmpeg: a grabber that owns the input and turns it
  into raw 1080p frames; a preview encoder (low-latency H.264 as fragmented MP4,
  one fragment per frame, played by a `<video>` element); and one recording
  encoder per video file, fed from Record on. The grabber logs each frame's
  kernel capture time (`-ts mono2abs -copyts` + `showinfo`); a recording starts
  at its first frame's capture time, and frames reach it at a constant rate. A
  queue of late frames (over 120 ms for 3 s while idle) restarts the grabber.
  A capture card in YUYV is read by the lab itself instead
  (`src/studio/v4l2.rs`, `[video] v4l2_direct`): memory-mapped, four buffers, each
  frame taken as the kernel has it, with the kernel's timestamp; `pump` in
  `src/studio/video.rs` hands the newest frame to the live policy, then puts every
  frame on the constant rate itself (`ConstantRate`, the fps filter's rule
  without its wait for the next frame) and writes it into a converter
  ffmpeg whose 1080p frames go on as the grabber's. ffmpeg's v4l2 input asks
  for 256 buffers, so frames it falls behind on wait in the kernel, and each
  frame passes four of its threads before a pipe; on the Elgato 4K X at
  1080p60 the policy's hand-off fell from 26.9 ms to 17.8 (median), most of
  what is left being the card's own transfer of a frame over one frame
  period. `pump` also counts the card's frames (`CaptureCounts`): every
  frame, the corrupted or short ones it skips and the ones the driver
  dropped (gaps in its sequence numbers); the frame before stands in for
  either on the constant rate. The status has the counts since the reader
  started and since the file being recorded started (the Studio's chip),
  each file's own go into `session.json` (`capture`), and the log has the
  first loss at once and then, while losses go on, a line a minute with
  their rate (`LossLog`), so a burst at the start reads apart from a
  steady loss. When the device cannot be opened this way, ffmpeg reads it.
  Otherwise the grabber's second output (fd 3) is the live policy's frames
  (see the Predictor below). Every raw output runs `-threads 1`, since
  ffmpeg's rawvideo encoder is frame threaded and held a frame or two back,
  and every pipe of frames is grown to 1 MiB.
- `Audio` reads the input's PulseAudio source (`[video] audio_input`, or a
  software console's `console_audio_input`: `studio::route`, which picks the
  controller's link and replay port the same way) while the picture is read,
  in 10 ms chunks, and keeps the last 2 s; a recording's sound starts at the sample
  that arrived with its first frame and goes to the encoder on fd 3, as an Opus
  track in the same file.
- `Studio` starts and stops the recorder and video together, writes
  `session.json` (including the `GameSettings` set on the dashboard) and saves
  dashboard settings to `<config>.state.json`.

### Dashboard

`src/web.rs` serves the page embedded from `web/`, a WebSocket (`/ws`: a
`state` message per input report, `status` twice a second, preview fMP4
fragments as binary), `POST /api/command` (a `studio::Command` such as
`{"action":"start"}`) and `/api/inspect/...` (see `src/inspect.rs`), `/api/cuttlefish/...` (see
`src/cuttlefish.rs` and `src/cuttlefish/knowledge.rs`), `/api/vision/...` (see
`src/vision.rs`), `/api/predictor/...` (see `src/predictor.rs`),
`/api/pipeline/...` (see `src/pipeline.rs`) and `/api/catalog/...` (see
`src/catalog.rs`). Everything
that reads files, runs ffmpeg or a model is kept off the async workers
(`exit::blocking`, tokio's `spawn_blocking` with the work named, or a
thread of its own for jobs). The status never waits on the sessions'
folder, which may be a network mount where every folder not listed lately
is a round trip: a thread of its own counts the earlier sessions' sizes (16
folders at once, every 10 s) and reads the disk's free space, and each
status tells what it read last. Likewise the Studio's weapons and specials
(`GET /api/cuttlefish/game-items`) come at once from a copy kept in the
local cache, made again on a thread when their files change.

A click never freezes the page. The page shares six connections to the lab
(HTTP/1.1) between every app, so every `fetch` takes its turn in one queue
in `web/app.js`: at most four at a time, changes first, then the open
app's data, then its pictures (frames and thumbnails load through it too,
`imageUrl`, a list's thumbnails as they come into view, `lazyImages`); a
GET belongs to the app open when it was asked, and leaving that app
aborts it, so the next app never waits for the one left (a loader treats
`isAbort(error)` as nothing and runs again when shown). The lab
answers at once: slow data is made on a thread and kept (`Kept` in
`src/cuttlefish/kept.rs` for the glossary and the game items, the Knowledge
view's panels, the reviews list, the Pedia), `refreshing` while made again,
`202` while it never was, which the queue asks again every half second;
every request answered in more than 300 ms is logged at debug level
(`Slow request:`). On the main thread, no long task of ours runs in an app
switch: long lists are built as one HTML string, laid out once they come
into view (`content-visibility: auto`), and the 3D controller builds after
the Studio's first paint, step by step, only while the Studio is open.
`crates/grizzco-lab/web/CLAUDE.md` has the same rules in short.

Ctrl-C stops the lab in steps, each logged (`exit::step`): AgentZero (the
controller first), the recording (ffmpeg finishes the file,
`session.json` gets its end), the tracker, detector and prediction the page
started (SIGTERM to each group, SIGKILL after 5 s: `end_group`), the
capture, then the requests' blocking work, which gets 2 s before the
runtime goes without waiting. A tokio runtime dropped waits for every
blocking task, as long as they take: a read on the Dropbox mount with a
cold cache or an answer from the model can hold the exit for minutes. Tokio's
SIGINT handler replaces the default for the rest of the process, so the
lab listens for a second Ctrl-C itself, which exits at once (code 130),
naming the step and the work it cut short (`exit::doing`).

Startup does nothing slow before the server listens: the last replay file
(`Player::restore`, which keeps naming the file until it is loaded, so saved
settings keep it) and the migration of old reviews run on threads, since both
may sit on a network mount; the knowledge store, detectors and the
`agentzero-predict` options load on first use. Browsers abort requests all the
time (a video's range request when seeking, a frame it no longer needs, a
reload during a slow request); warp reports each as a connection error
(`IncompleteMessage`, connection reset, broken pipe), which the lab's logger
lowers to debug (`is_client_abort` in `src/main.rs`). `scripts/run.sh`
builds first (15–45 s after a code update, over a minute after a dependency
change) and then runs the binary.

The page holds seven apps, each at its own path (`/studio`, `/inspect/...`,
`/cuttlefish/...`, `/vision/...`, `/predictor/...`, `/pipeline`, `/catalog/...`), switched without
reloading. `web/app.js` routes with the History API: `appUrl(app, state)`
builds a path from the keys an app reads (what is open goes in the path, a
frame, a time or an option in the query), `routeOf` reads it back and
`routeApp` shows that app and fires `app-route` with the state; `navigate`
pushes a history entry and `replaceRoute` replaces it for changes as frequent
as a frame while scrubbing. A document-level click handler takes plain left
clicks on links into the apps, so the links are real paths (middle-click and
copying work); back and forward (`popstate`) route again. Old `#app/...` links,
also those kept as an app's last view in `localStorage`, become paths
(`urlOfHash`, `storedView`). The server answers `/` and every app path with the
page (`APPS` in `src/web.rs`) after its own routes, so every asset, icon and
API URL in the page starts with `/`. The app
links are a dock-like left rail (apps centred in the height above the
tools, the language switch and View at its foot) or a segmented switch in the top bar (`data-nav`; other
apps' names become tooltips where the bar runs short), in the order the user
dragged them into (or moved with Alt+arrows; `procon-app-order`, new apps go
last). The rail is compact by default (icons on 50 px tiles, names as
tooltips beside them after a short delay, the open app on a tinted tile with
a mark on the rail's edge, icons lifting on hover, nothing that filters or
blurs over the live video) or expanded to icons with names (`data-rail`,
`procon-rail`; the View menu's Rail row or the chevron at the rail's foot);
each theme sets the rail's surface, tile and mark through `--rail-*` tokens. The top bar keeps three looks apart:
navigation (the switch), status (passive indicators, a dot and a word, the
details in their title; the open app's first, then the lab's) and actions
(buttons: language, View). It stays one row down to about 1060 px of page
width (healthy link indicators drop to their dot first when an app adds its
own status), then the status takes a row of its own. The View menu sets
`data-theme`, `data-layout` (Auto or Phone), `data-nav` and `data-rail`
(Compact or Expanded), remembered in `localStorage`, and the language. `web/i18n.js` is the language layer: a dictionary per language
(English in it, Simplified Chinese in `web/i18n-zh.js`), `t(key, values)`,
and `data-i18n*` attributes on the page's elements; a change fires
`lang-change` for what scripts draw; an entry may be a list (the chat's
example messages). The Cuttlefish app with its Translate and Knowledge views
uses it; other apps can adopt it key by key. The Studio's preview pauses and its views stop
drawing while another app is shown. `web/controller3d.js` loads three.js from
jsdelivr and extrudes the SVG view's outline; the SVG stays as the fallback. The
input overlay (`drawInputHud` in `app.js`) is shared by the Studio's video and
the player's Minimal overlay.

### The player

`web/player.js` is the one video player of the Inkspector, Cuttlefish, Vision
and Predictor, made from the Inkspector's: `new Player({screen, controls,
scrubber, strip, table, ...})` builds the picture, the overlays, the transport
and the scrubber into the app's elements, and `open(source, at)` shows a
source. Two kinds of source sit behind the same interface: exact frames
(`{frames, fps, frame(n)}`, the Inkspector's endpoint; drawn on a canvas,
prefetched, played by a paced loop or by the segment's audio clock) and a
`<video>` (`{video, fps}`; frames followed with `requestVideoFrameCallback`,
a seek lands in the middle of the frame). Either may add `thumb(n)` for the
neighbours strip, `labels(n)` (a promise of `[truth, prediction]`) for the
overlays and the table, `sound` and `title`. The player owns the keys (Space,
arrows, Shift for ten, Home/End, G; only while the app sets `enabled`, never
in inputs, and the events are consumed so the page never scrolls), the marks
on the scrubber (`setMarks`; ticks and ranges by kind, colored by
`--mark-<kind>`; a click snaps to the nearest tick) and the strip (every frame,
or every `seconds` on a grid). Apps draw their own layers by appending to the
screen (the labeling mode's Sketch, Vision's boxes, Cuttlefish's danmaku) and
follow the player through `onFrame`, `onSeek`, `onPlay` and `onMark`.

`web/icons/` is the icon set, embedded whole (include_dir) and served at
`/icons/`: `app-*`, `class-*` (named after `classes.json`) and `ui-*` SVGs,
drawn by hand on a 24×24 grid with 2 px round strokes in `currentColor` and
one ink accent filled with `var(--icon-accent, currentColor)`. Each file's
drawing is `<g id="i">`, so the page uses it as
`<svg class="app-icon" viewBox="0 0 24 24"><use href="/icons/app-studio.svg#i"/></svg>`
and it takes the theme's colours. `/icons/` is a gallery of every icon on each
theme. Our own doodles in the Salmon Run spirit; never Nintendo's artwork.

### Inkspector

`src/inspect.rs` reads sessions under `[inspect] root` with `gameplay-data`.
Frames are decoded by ffmpeg on request (a seek, then a short window at 360p)
and cached; labels come from `gameplay_data::align` at the requested delay,
the truth with its camera turn (`gameplay_data::turn`) when AgentZero's
`sessions.json` next to the calibration file has the session's fit; a
segment's sound is served as WebM with byte ranges. `POST
/api/inspect/delay` sets or removes a delay by hand in the calibration file.
`web/inspect.js` opens the segment in the player and keeps its state in the
URL (`/inspect/<session>?seg=&n=&delay=&pred=`).

The labeling mode (`src/inspect/objects.rs`, `web/label.js`) saves boxes frame by
frame; the scrubber marks labeled frames on one canvas (`drawMarks`). Follow
(`src/inspect/follow.rs`) sends a frame's boxes and the video path to the tracker
(`agentzero-track-serve` in AgentZero: SAM 2.1 tiny through transformers,
streaming, JSON lines per frame) from a thread and writes its boxes every ten
frames under the labeling lock. `follow_span` is the count up to the ends of
the segment; `apply_followed` decides per object: it replaces the model boxes
of the followed track ids and adds a followed box unless a person's box of
the same class overlaps it (`COVERED_IOU`), never touching people's boxes or a
line a person left empty; Accept up to here (Shift+A) saves several frames in
one write (`save_frames`, `frames` in `POST /api/inspect/objects`); `follow_ids` gives boxes
without an id a new one and writes it on the start frame. The page polls
`GET follow/job`; `POST follow/start` runs `[inspect] tracker_command` in its
own process group, stopped with the lab.

### Cuttlefish and its knowledge

`src/cuttlefish.rs` keeps each review as a folder, `<reviews>/<id>/review.json`
plus the video when it lives there (`video.file`): a YouTube range downloads
into a new review folder (or, with `review`, into a chat's review that has no
video yet), a local file can be copied in, and a session review points at its
recording. The file name is checked to be a plain name, so a path never leaves
its folder. `Cuttlefish::migrate` moves reviews of the older flat layout into
folders at startup, with their YouTube videos from the old download cache. A
review may hold `notes` on the whole video and `messages`, its chat with
Cuttlefish (role, text, the moment or range a user message was asked with,
the sources an answer cites, the ids of the comments it added, time); a review
started from the chat has no `video` until one is attached. A YouTube review
without its title gets it (with channel and upload date) from `yt-dlp
--skip-download` on a thread, once per run, when it is listed or opened; a
save keeps those fields when the page's copy lacks them. It also serves videos,
and single thumbnails (`GET thumb`, ffmpeg, cached in memory) for the player's
neighbours strip.

The chat: `POST chat` takes the message, the earlier turns (the page owns the
review and sends its `messages`), the video and the moment or range it is
about. It checks the message and the model backend at once and answers with
a job (`src/cuttlefish/answers.rs`: the work on a thread named for the exit,
`{"job"}`); the page asks `GET answer?job=` until it is made (`202` meanwhile,
which the request queue asks again), so a minute of the model holds none of
the page's connections, and the answer is the page's own request, never
aborted by leaving the app. `Cuttlefish::video_context` extracts the frames
with ffmpeg and picks the review's comments near them, and `add_hints`
(`src/cuttlefish/hints.rs`) asks the Salmon Run detector for its boxes on
those frames (each JPEG posted to `agentzero-detect-serve`'s
`/detect/image`, while it runs and no session is being recorded). Before
the answer, the scene call (`cuttlefish::scene`) writes down what the
frames show as JSON (the HUD with where each value came from, the player,
teammates, every Salmonid by its glossary id with where it is, what it does
and its threat, the terrain, eggs on the ground, what it could not make
out), with the moment block and the detector's boxes as hints; the answer
gets the scene in a `<scene>` block and looks up what it names first. A
`scene` in the request, one the player corrected on the page, goes in
instead and skips the call; the answer carries the `scene` (and
`scene_error` when the call failed), which the page shows folded under it
(`web/scene.js`) and keeps with the message, with the player's later
correction beside it. The model then
looks the knowledge up itself (`cuttlefish::review::chat_with_tools`): no
excerpts go with the message, only the crate's knowledge tools
(`cuttlefish::tools`: `search`, `open`, `pedia`, `thread`, `names`, a
`Session` per answer over the loaded store, read-locked per call, with the
corpus and the sessions' markers kept in `Knowledge`'s `Library`). On the
API they go with each request of the crate's tool loop
(`cuttlefish::llm::Client::send_with_tools`), beside Anthropic's web search
and web fetch, at `max` effort; on the Claude CLI the lab serves them on a
socket in the run's private folder for the length of the answer, and the
CLI starts this binary as `grizzco-lab mcp --socket <path>`
(`cuttlefish::mcp::relay`), their MCP server, with no other tool. The sources the tools show are numbered `S<n>` from the first id the
conversation has not cited, and the answer keeps every call (`lookups`,
shown folded under it, the web's searches and pages read among them), and
what its calls of the API used and cost (`usage`, shown as a line beside
it; every call is also logged to `usage.jsonl` in the local cache, which
`GET knowledge/usage` sums per day). Without the tools (a CLI without the
relay), `cuttlefish::review::chat` retrieves knowledge for the message plus
the last user turns and sends it along. Both send the conversation with
the frames and a JSON schema, and answer text
(citing `[S1]`, naming moments as times), sources and timed comments. The
page appends both turns to the review and saves it (Cuttlefish's turn even
after the review was left), and adds his comments as its own.
`src/cuttlefish/knowledge.rs` holds the `cuttlefish` crate's `Store` and
`E5Embedder`, loaded once on first use and shared by the chat
(`Knowledge::chat` over the borrowed store, embedder and a client made per
request), the Knowledge view's search, and imports; `GET knowledge/model`
tells the page whether the key is set without loading the store. The Translate
view (`web/translate.js`) posts `translate` with `{text, target}` (a job too,
whose answer is the entry written into the history):
`Knowledge::translate` reads the glossary (no store, no model) for the terms
the text uses, or the entry of a bare term with its name in the target
language, and with a client the crate's `review::translate` for a sentence
and `review::explain` for a term; `Cuttlefish::record_translation` appends
the answer, with an id and time, to `<reviews>/translations.jsonl` (the
last 500 kept, rewritten whole through `write_atomic`), which `GET
translations` lists and `DELETE translations` removes. The page shows a bare
term's entry from `GET knowledge/glossary` before the model answers. Slang
(`cuttlefish::slang`): a term has official names (`Term::forms`) and aliases
(`Alias`: text, language, note, source, status); the user's are in
`<knowledge>/glossary-user.toml` (`UserGlossary`, applied last by
`Store::load_glossary`, with its new terms, `UserTerm`), written by `POST
knowledge/slang/add|edit|delete|undo|term|move` under `Knowledge::slang`'s
lock; `GET knowledge/terms?q=` serves the page's term picker. `POST
knowledge/slang/suggest` plans batches of unread community text
(`slang::plan`; `dry_run` answers the counts; `all` reads everything) and
runs them as a job (`Knowledge::start_job`, shared with imports) through the
translator's client, three at once (`slang::run`), each batch's aliases and
new terms (`slang::parse_candidates`) saved as it ends, the sure ones
approved at once with auto-apply (`[cuttlefish] slang_auto_apply`,
`slang_threshold`). `POST knowledge/slang/term-edit` edits a term
(`UserGlossary::edit_term`: a new term in place, a glossary term as an
`[[override]]` of the user file applied on every load; `term-reset` drops
one). Expert notes (`cuttlefish::notes`, `<knowledge>/notes/<id>.md`, source
kind `expert-note`, weight 1.3): `GET knowledge/notes`, `POST
knowledge/notes/save` (the file written first, then indexed at once under the
store lock, or through the same loaded store while a job of the lab holds
it; a step failing after the file only warns; with `eval: {file, id}` the
eval answer it corrects is marked wrong with its id) and `notes/delete`; the
page's editor (`web/knowledge.js`, the dialog `#cf-note-dialog` and its form
`#cf-note-editor`, `window.cuttlefishNotes.edit`) is opened by the chat's
**Correct / add to memory** and by the deep eval's answers, and keeps what
is typed as a draft in localStorage until the note is saved. The deep
question bank (`cuttlefish::questions`, `GET knowledge/questions`) feeds the
chat's chips and the eval (`cuttlefish::deep_eval`: `POST knowledge/eval/deep`
runs it as a job when the player starts it, `GET knowledge/eval[?file=]`
lists and reads `<knowledge>/eval/deep-<date>.jsonl`, each answer with the
backend, model and effort that gave it, what it looked up and, on the
API, what it cost, `POST knowledge/eval/mark` records a
verdict on the first answer or one asked again and the note made, `POST
knowledge/eval/ask` asks a question again over the store as it is now, as a
job the page asks `GET answer?job=` for). Imports use `cuttlefish::ingest`
(the same code as the CLI) with a `Sink` that writes the job's log; one runs
at a time, and the index is written every fifty documents and at the end (it
may live in a synced folder, where each write uploads it whole). The
API key is read only from `ANTHROPIC_API_KEY`; with none, `auto` falls back
to the Claude Code CLI (`cuttlefish::claude_cli`, on the user's subscription);
the page learns only which backend answers.

The knowledge folder defaults to `Knowledge` next to the Inkspector's root and
may be synced: `cuttlefish::store` writes every file through a temporary file
and a rename, takes no locks, skips unreadable or conflict-copy files, drops
index entries of documents that are gone, rebuilds an index that does not read
and embeds documents it lacks (`Store::catch_up`, when the store loads). The
model, thumbnails and unpacked archives live in `cuttlefish::store::cache_dir`
(`~/.cache/procon-cuttlefish`; `~/.cache/cuttlefish` belongs to another
program). The old default `~/.local/share/cuttlefish` (`$XDG_DATA_HOME`) is
that program's folder too: at startup `cuttlefish::store::migrate` touches only
our entries there (`DATA_DIRS`, `DATA_FILES`, `models`), copies their data into
the knowledge folder, checks the copy (every file with its size) and only then
moves them into `procon-migrated-<date>.safe-to-delete/` inside it; the
overview lists such folders. `Store::open` refuses that folder. The CLI resolves
the knowledge folder like the lab from `--config` (default `./config.toml`),
else `$CUTTLEFISH_DATA`, else fails. Structured files without names in several
languages become small text documents (`tables::as_text`, under 1 MB).

The inbox (`cuttlefish::inbox`) is `<knowledge>/inbox/`. `POST
knowledge/upload?path=` streams a file into it (a bounded channel to a blocking
writer, `.name.upload` then renamed; hidden or `..` paths refused, 4 GB at
most); `routes` in `src/cuttlefish/knowledge.rs` serves that and `GET thumb` before the JSON
routes of `src/cuttlefish.rs`. The import walks the inbox (no hidden folders,
no `node_modules`/build output), classifies each file (`inbox::classify`),
unpacks archives with `bsdtar` into the cache, and routes prose to documents
(key `inbox/<path>`, `Document::path`), structured files by family
(`tables::path_language`: `locales/*/x.json`) to `terms/<id>.json`
(`tables::build`), images to `assets.json` (`assets::link` to glossary terms by
file name). `inbox.json` remembers size, time and FNV hash per path for
dedup; `reports/` keeps the last thirty reports. `Store::load_glossary` merges
the tables into `glossary.toml` (or the seed) with `Glossary::merge`, then
adds the user's approved aliases (`glossary-user.toml`).

### Vision

`src/vision.rs` runs `gameplay-vision` on a thread: frames from ffmpeg, the
detector (kept loaded per model and device), the tracker, whose ids are copied
onto the detections they matched, and per-frame timings. The last results of a
segment are two files in `[vision] results`; "Send to labels" renames classes,
drops those not in `classes.json` and merges with the prelabel rule
(`gameplay_vision::labels::merge_model_boxes`) under the labeling mode's write
lock. The results shown go through the same renaming and keep only our classes
(the stock COCO ones behind an "experimental" toggle), and the dataset overview
counts the labeled boxes per class (by people and by models) and the frames
people labeled, against the 200 the Salmon Run detector waits for.

The Salmon Run detector (model `salmon`) runs outside the lab, in
AgentZero's `agentzero-detect-serve`; `src/vision/detector.rs` is its client, like
Follow's for the tracker: `GET /health` (checkpoint, training summary, device,
free GPU memory, busy) for `GET /api/vision/detector`, with the checkpoint's
modification time as `saved_ms`; `POST /api/vision/detector/start` runs
`[vision] detector_command` in its own process group, stopped with the lab.
A run posts `/detect` and reads its JSON lines (`start`, one `frame` per frame
with boxes in the label format and decode/network/total ms, `end` or `error`)
into the same job, tracker and results file as a candle run; Cancel drops the
connection, which stops the service; its 409 (one request at a time) becomes a
"busy" error. Before a run that may use the GPU, the sessions' root is scanned
for a `session.json` without `stopped_at_unix_ms` (a recording under way), as
AgentZero's own commands do.

### Predictor

`src/predictor.rs` runs AgentZero's `agentzero-predict` (`uv run`, in
`[predictor] agentzero`) as a child process, one at a time: sessions in its
session mode, other videos with `--video`, a range with `--start-s/--end-s`
and `--cpu`, each only when the command's `--help` lists it. Its `progress
d/t` lines drive the progress bar, its last output lines stay with the job, and
CUDA running out of memory is told apart. The predictions go to
`[predictor] results/<video>/<checkpoint>/pred.jsonl` (renamed from `.part`
on success) with `run.json`. The command runs in its own process group, since
`uv run` starts Python as its child and a signal to `uv` alone would leave
Python predicting: Cancel sends the group SIGTERM, then SIGKILL after five
seconds, and keeps nothing; a run under way stops with the lab. The page
asks for windows of predictions (and, for sessions, the truth through the
Inkspector's alignment, with the camera turn where AgentZero fitted the
session) and for the agreement over a range; videos play through
Cuttlefish's video endpoint.

The online mode (`src/predictor/online.rs`) runs AgentZero's policy
(`runs/policy/*/best.pt`) with `uv run agentzero-play --dry-run --json`, in
its own process group like a run: on a video with `--realtime` (paced at
30 fps, frames skipped while the model is busy, as live), or on the live
capture with `--shared-frames`. For the latter the lab hands over the
frames the capture card delivers, as it delivers them (YUYV): the newest,
30 a second, split off before the constant rate (which holds every frame
until the next one arrives), from its own V4L2 reader or from ffmpeg's
second output (`src/studio/video.rs`, `pipe:3`), each with its capture time. The
lab writes each into shared memory (`SharedFrames`: a memfd
`agentzero-play` inherits as fd 3, a ring of four slots) and announces it
with a 40-byte notice on its stdin (number, slot, times, size); AgentZero
takes the newest notice's frame whenever the model is free, with no ffmpeg
and no reader thread of its own, copies it into pinned memory and scales it
on its GPU to 640 x 360 RGB as training's frames were (4:2:0 chroma,
anti-aliased bilinear, BT.601 limited range; within 1.6 levels on average
of torchcodec's own frame of a recording). Every JSON line comes back with
the lab's number of the frame seen and the moments the policy took it,
had it on the model's device and had the action, on `CLOCK_MONOTONIC` like
the lab's, so each stage is timed on one clock: the grabber (capture to
the frame in hand), the pipe into the lab (ffmpeg's only), shared
memory, the wait for the model, the upload and scaling, the model and the
send. Where the time went before: ffmpeg's rawvideo encoder is frame
threaded, which held one or two frames back at every raw output (all now
`-threads 1`); pipes stayed at 64 KiB, since asking for more than
`/proc/sys/fs/pipe-max-size` (1 MiB) fails (all now grown to 1 MiB); the
`fps` filter held each frame for the next; and the policy's own ffmpeg
dropped the first piped frame (`-fflags nobuffer`), so every frame it
reported was one later than the one timed. Each action goes to the
dashboard's WebSocket as an `agent` message (the page draws it over the
Studio's live preview, lent to the Predictor by
`lendScreen` in `app.js`); a video's actions are kept as labels (for frame
seen + lead, the frame whose input they predict) and stored as a run
`policy-<checkpoint>` when it ends. `agentzero-play` never sends anything:
the `Bot` does (the `Studio` holds it, beside the Replay panel's `Player`),
only after `POST online/play` (a confirmation on the page each time, for a
set time), writing each action to the replay port with `mix`, so a person
can step in at any moment: the proxy ORs the buttons and takes each stick
and the gyro from the controller while it is pushed past
`STICK_DEADZONE` (300 raw units from 2048, past where a resting stick reads
its calibrated centre) or turned faster than `GYRO_DEADZONE_DPS` (10 °/s),
else from the line (`crates/procon-core/src/replay.rs`; a person's turn replaces the bot's
rather than adding to it, since both raw readings carry the controller's
rest bias and a policy aiming by the picture would double a shared turn).
The bot reads the person's input off the proxy's frames by the same rule
(a takeover: a button no line of the last 300 ms pressed, or a stick
pushed past the deadzone or the gyro turning past its own, equal to no such
line's; `stick_pushed` and `gyro_turning` in `replay.rs`), and while one
lasts it writes the neutral line in place of each action, so none of its
presses land over the person's, until 250 ms pass without their input;
`agentzero.jsonl` keeps the policy's wish beside the line sent, and the
bot's status says `taking_over` for the page's "You have control".
Before a line of its own goes out, a `Limiter` holds its buttons to the
page's `Limits` (`src/predictor/online/limits.rs`, kept in the state file): the
d-pad and the special blocked unless unticked, Home and Capture never, and
each button's presses at least `1 / max_hz` apart and `min_hold_ms` long
(7.7 a second and 40 ms by default: 1.1 times the 7 a second a person keeps
up; the module docs cite the tapping studies, the records and the owner's
sessions); the neutral line (buttons only, so mixed it is the controller
alone: the stop's, and a takeover's) lets go at once. The bot is also a
dumper of the proxy's frames, which measures a person tapping ZR
(`Tapping`: 10 s from the first press, the fastest six in a row, 1.1 times
that offered as the cap). A
watchdog thread ends sending at the time's end, when the policy stalls
(500 ms), when no dashboard page has been connected for 5 s, when the Replay
panel plays and when the proxy's frames stop; the lab's exit and Ctrl-C
stop it first. The bot's status goes out with every `status` message on
`/ws`, so every app shows Stop bot while it plays and Esc stops it anywhere.

### Pipeline

`src/pipeline.rs` follows the machine and the experiment queue, and writes
nothing but the queue's order. The queue is a JSON file the agents keep
(AgentZero's `runs/queue.json`, `[pipeline] queue`), written by AgentZero's
`agentzero-queue`: each entry one step of an experiment with its status,
`priority`, the entries it waits for (`after`), where it can run
(`device`: `cpu`, `gpu:linux`, `gpu:win11` or `gpu`, either), processes
(`pgid`, `pid` or `match`, a piece of its command line), run folder, log,
times, result and next step. It is read again when its size or time
changes, each entry on its own, so an entry that does not read is reported
and kept, never lost. Which entry each runner takes next follows the
helper's rules (`next_for`: the first queued one that fits its device and
waits for nothing; the VM's only with a `command`).

The second GPU is a Windows VM's: AgentZero's `agentzero-win11 run` marks
the entries it takes `host: win11`, copies their logs and metrics into the
same paths here every minute and writes the VM's GPU (with its power limit,
fan, clock and P-state), CPU (`cpu`: `percent`, `cores`) and memory
(`memory`: `used`, `total`) to `win11/gpu.json` beside the queue every 10 s;
a runner of before writes the GPU alone, and the page says its runner does
not read the rest yet. An entry of another machine is never looked for
among this host's processes; it runs while that file, fresh (a minute),
names it as the runner's job. A stale file makes the VM unknown, never 0,
and its entries "no word" rather than "no process".

The sampling runs in a process of its own, `grizzco-lab sample`
(`pipeline::run_sampler`), so the timeline has no hole while the lab is
stopped. One runs at a time: it holds an exclusive flock on
`pipeline-sampler.lock` in the local cache, with its pid in it. The lab
starts one whenever none holds the lock (at most every 30 s), detached in a
session of its own with `setsid`, so the terminal's Ctrl-C and the lab's
exit leave it running; its output goes to `pipeline-sampler.log`. It exits
when its binary is rebuilt (its mtime changes), and the lab starts the new
build. The lab samples nothing itself: it reads the sampler's snapshot,
`pipeline-now.json` (rewritten after every sample: the GPUs, their
processes, CPU, memory, each entry's processes, progress and what its
log says it runs, the disks),
and follows the history file's new lines (by inode and offset; all of it
again once the compaction replaced the file). A snapshot older than 30 s
says nothing of now: the state's GPU and processes are left out and its
`gpu_error` names the sampler's log.

The sampler samples every 5 s: the GPU with `nvidia-smi` (one query for the
GPU, one for its compute processes), the VM's GPU, CPU and memory from
its file, the CPU,
load, memory and every process from `/proc`, which processes belong to
which entry (running entries claim theirs first), each live entry's CPU,
RSS and GPU memory and its main process (the one holding the most GPU
memory, else the busiest, else the newest, by its short name), and when
each was seen running; the lab keeps 12 hours
of samples in memory for the timeline, averaged down to 720 points for a
window, each sample with the entries seen running and the cores each took.
The sampler also watches the disks (`Storage`): the Proxmox host's ZFS pools
(`[pipeline] storage_host`: every VM's disk is a thin zvol
on `rpool`, and a full pool hangs the host and both VMs), read with `ssh
<host> zpool list -Hp ...` once a minute by a `PoolProbe` the sampler looks
at without waiting (given up after 30 s, so a hung host never stalls the
samples), this host's `/` (statvfs) and the VM's `C:` from its runner's
file (`disk`). `pool_level` has AgentZero's storage guard's thresholds
(low under 300 GB free or at 85 % used, critical under 150 GB); a reading
older than 5 minutes, or failing, makes the level unknown. The `state`
answer has the disks and the level; the `/ws` status carries them while
`rpool` is not fine (`Pipeline::storage_alert`), for the top bar's chip in
every app, and the page shows a banner.

Each sample is appended to `pipeline-gpu.jsonl` in the local cache
(`~/.cache/procon-cuttlefish`), which the sampler compacts at its start and
every hour; the log keeps a week, older than 12 hours one row a minute.
Its lines keep the first version's layout (eight numbers, then the running
ids) and add the VM's GPU, the load, each entry's cores and each disk's
free space in GB, and the VM's CPU and memory after it, so every version
reads the others' lines. A live entry's log is read once a sample, for
its progress and for what it does (`log_activity`): the step its job
script started last (the agents' `== start <name> (step N of the job)
<date> <time>`, until its `== end <name>`), whether a counter came after
that start (else the counter is an earlier step's), and its last line.
Progress comes from the run
folder's `metrics.jsonl`, read as it grows (whole lines only, from the
start again when the file shrinks), with the total from `args.json`, else
from the last `N/M` in the log of a live entry; the ETA comes from the
steps the sampler saw over the last ten minutes, else from `s_per_step`. A
run whose trainer wrote its closing rows (the policy's `thresholds`, the
IDM's `val-tuned`) has ended, early when short of its `steps`; a live
entry whose step has not moved for five minutes does something else (an
evaluation after its training, say); neither gets an ETA, and the page
shows what runs instead of a bar. `POST order` rewrites the waiting entries'
priorities (their count down to 1, top first) under the lock the helper
takes (`<queue>.lock`, an exclusive `flock`) and replaces the file
atomically, with the fields in the helper's order, so the two write the same
bytes. `web/pipeline.js` polls `state` (with the samples since the last)
while the app is shown, redraws only what changed (a focused handle, an open
log and a chart keep their place), and reorders by pointer events, so a
touch drags as a mouse does. It draws both machines from one model
(`machinesOf`: title, GPU, CPU, memory and disk readings, their rows in the
samples, the runner of its GPU), so the two panels are alike; their head,
vitals and processes share rows (`grid-template-rows: subgrid`, which a
size container would break: the vitals box is the container instead), and
the running cards come last, where the columns may differ in length. Each
machine's disk tile reads `storage.root` (`/`) or the VM's `disk` (`C:`);
the Proxmox host's pools are a strip of their own under the machines
(`renderHost`, the watched pool first, its tile's edge in its level's
colour), beside main's banner over the page and chip in the top bar. A
card's phase (`phaseOf`) is counting, working (no counter of its own: a
step its script started after the counter's last line, its training over,
or none at all; named by the step or the main process), stalled or ended.
The timeline is a chart per GPU (`drawChart`) with the same lanes' height
on both, so their rows line up, and one crosshair time for both.

### gameplay-data

One definition of a recording for the recorder (Rust) and the training code
(Python), so the two never read a session differently:

- `frame`: the 80-byte record; `controller`: `controller.bin` as columns
  (buttons, sticks, gyro in deg/s, accelerometer in g);
- `session`: the `session.json` model (older sessions lack some fields);
- `align`: on-screen times of video frames and controller actions per frame,
  given `video_delay_ms`;
- `labels`: per-frame labels as JSON lines, shared by ground truth and model
  predictions;
- `calibration`: `calibration.json` entries and the rule for the delay to
  apply: set by hand, else the session's own when its confidence is high or
  medium, else its setup era's;
- `turn`: the camera turn per frame as AgentZero defines it (`x = a * yaw +
  b * (stick_x - 2100)`, `y = c * pitch`, pixels per frame at 640 x 360,
  the gyro's rest bias removed), with each session's `a`, `b`, `c` read
  from AgentZero's `sessions.json`, never fitted here.
