# A software console

An emulator standing in for the Switch: its picture comes into the lab, the
controller goes out to it, and no capture card or Pi is involved. It goes
through the lab's usual interfaces, so recordings, the Replay panel, the
Predictor's online mode and takeovers work as they do with a console. None of
it knows what runs in the emulator.

- **The controller**: `cargo run -p procon-proxy --example emu_proxy` speaks
  the Pi's link and plays the actions on a uinput gamepad (buttons and sticks)
  and a DSU server (gyro and accelerometer), which an emulator takes as any pad
  of this machine.
- **The picture**: the lab's input `frames:<path>` listens on a Unix socket
  for frames ([`frame_socket.rs`](../../crates/grizzco-lab/src/studio/frame_socket.rs)
  has the format), read like a capture card's and stamped with the time the
  emulator presented them. No kernel module and no window on any display.
  The lab listens only while someone needs the picture (the Studio's preview
  on a page, a recording, the live policy) and until 15 s after; the emulator
  retries a socket nobody listens on every 200 ms.
- **The emulator**: Ryubing with `ryubing-offscreen.patch`, a window without a
  surface that reads each presented frame back and sends it to every reader
  named. NVIDIA's Vulkan driver has no `VK_EXT_headless_surface` and the
  emulator otherwise needs a window on a display. The patch also serves guest
  memory: read only, unless RL's job parameters ask for writes.
- **The script**: `console.sh` brings `emu_proxy` and the emulator up as units
  of their own, capped, until told to stop. The Studio's **Start console** runs
  it.

## Build the emulator

The patch is against Ryubing's `master` at `a61a426` (2026-11-02); tag 1.3.3's
NuGet feeds are gone. It takes the .NET 10 SDK; an SDK older than the one
`global.json` names builds it too once that file is removed.

```sh
tar xzf a61a42681119bf15fe8f3297677ae48bda83e70f.tar.gz     # https://git.ryujinx.app/projects/Ryubing/archive/<that>.tar.gz
cd ryubing
patch -p1 < .../tools/emulator/ryubing-offscreen.patch
dotnet publish -c Release -r linux-x64 -o publish --self-contained src/Ryujinx/Ryujinx.csproj
```

## Run it

From the lab's `config.toml`, which is what the Studio's **Start console** and
**Stop console** run, and what stops with the lab:

```toml
[proxy]
address = "127.0.0.1:7331"
replay_address = "127.0.0.1:7332"

[video]
frame_socket = "/run/user/1000/grizzco-frames.sock"
console_command = ["tools/emulator/console.sh",
  "--emulator", "<the build>", "--data", "<its data folder>", "--home", "<its HOME>",
  "--frames", "/run/user/1000/grizzco-frames.sock",
  "--", "<a game or a homebrew>"]
```

The Studio then offers **Software console** as an input. `console.sh` keeps the
emulator under `MemoryMax=9G`, no swap, CPUs 1 to 15, on NVIDIA's Vulkan driver
(its header lists the options). By hand it runs the same and stops with Ctrl-C.
`/dev/uinput` must be writable by the user (an ACL or the `input` group).

The console also runs `gpu-hold.c` as a unit, `<unit>-gpu`, built at the first
start and stopped with the rest. A game at 60 fps loads a strong GPU so little that
NVIDIA's driver keeps it in a low power state (P5), and a scene with much ink then
takes longer than a frame. A CUDA context at work holds P2, with no root and no X
display. It needs `cc` and the driver's `libcuda.so.1`; without them the console
runs as before and says so.

## The GPU's textures

`ryubing-texture-read.patch`, on top of the offscreen patch, serves what the
guest drew and its memory need not hold: `console.sh --textures SOCKET` sets
`RYUJINX_TEXTURE_SOCKET`, off otherwise. JSON lines, a read's answer followed by
its raw pixels (`TextureReadServer.cs` has the protocol; `guest_mem.py textures`
and `texture`, `GuestTextures` as a module). Read only: nothing goes back to
guest memory. Each present can queue one read. An in-flight staging copy
or an exhausted byte budget returns `busy` with `retry_ms`. Rectangles can
use consecutive presents when the byte budget allows it. Whole reads over
64 KiB keep a 100 ms minimum gap. All reads share a byte budget, with
24,000,000 bytes/s as the default. A 3200×3200 RG8 atlas takes about 0.85 s
to replenish at that rate. Set `RYUJINX_TEXTURE_BYTES_PER_SECOND` on the
emulator to use a measured limit for the host and its frame sinks.

Give `texture` both `--x` and `--y` to read a rectangle in host texels.
`--width` and `--height` then set the rectangle size. Use `--texture-width`
and `--texture-height` to filter by guest dimensions. A whole texture read
still uses `--width` and `--height` as its filters. A region reply echoes
`x` and `y` and reports the rectangle's dimensions, row pitch and byte count.

```sh
python3 tools/emulator/guest_mem.py --textures "$socket" texture "$address" \
  --x 20 --y 30 --width 112 --height 112 --texture-width 3200 --texture-height 3200 \
  --format R8G8Unorm --out region.rg8
```

Repeat `--region X Y W H` to read several rectangles from one texture at
the same present. In the JSON request, `regions` is an array of 1 to 64
objects with `x`, `y`, `width` and `height`. The batch reply shares
`f`, `t_ns`, `record_us`, `gpu_us`, and `copy_us`. The reply's
`regions` array gives each rectangle's geometry, `row_pitch`, `bytes`,
and byte `offset` in the concatenated payload. Entries stay in request
order, with tightly packed rows. Use `texture_width` and `texture_height`
for texture selection with a batch.

On Windows, set `RYUJINX_TEXTURE_SOCKET=tcp,PORT` and restrict the listener to
the bench client with the host firewall. A Linux Unix-to-TCP bridge can serve
the same `guest_mem.py` commands and clients.

## A window on the desktop

The Studio's **Open window** shows the game on this machine's desktop, straight
from a frame socket: no converter, encoder, network or browser. **Close window**
closes it, and the emulator and a job in it never notice.

```toml
[video]
window_command = ["target/release/frame-viewer", "/run/user/1000/grizzco-window.sock"]
# window_display = ":1"
```

The socket joins the emulator's `--frames`, which takes effect when the console
next starts; from then on the window comes and goes freely, since the emulator
reconnects to a reader that appears. `scripts/run.sh` builds `frame-viewer`
(`crates/frame-viewer`) when the config names it. It links the system's SDL2,
which only this machine needs: the Pi's build never sees it.

It takes only the newest frame, uploads it, scales it to the window on the GPU
and swaps without waiting for the screen. F or F11 toggles fullscreen, Esc
leaves it, M mutes, Q or closing the window quits. While it is open the desktop's idle
blank does not run, since the controller is no input to X. With `--sound <source>`
it plays that PulseAudio source on the default output while it is open.

The lab runs as a user unit, so it reads the display when the window opens:
`window_display`, else the session's `DISPLAY` and `XAUTHORITY` as the user
manager has them (`systemctl --user show-environment`), else its own, else the
only X server on the machine.

## Sound

`console.sh` gives each console a PulseAudio null sink named as its units
(`grizzco-console`), and the emulator plays into it through SDL's ALSA driver and
ALSA's pulse plugin (`alsa-plugins`), named by an `.asoundrc` the script writes in
the emulator's `--home` (`--no-sound`: the dummy driver, as before). SDL's own
PulseAudio driver will not do: it takes the default sink and ignores `PULSE_SINK`.
Nothing reaches the speakers by itself. The sink stays loaded when the console
stops, since PulseAudio would move whoever reads its monitor to the default
source, the microphone, with no error. The sink's
monitor is what everything else reads, and nothing reading it can hold the
emulator up, since a null sink waits for no one:

```toml
[video]
audio_input = "grizzco-console.monitor"   # recordings, and the Studio's Sound toggle
window_command = ["target/release/frame-viewer", "<its socket>", "--sound", "grizzco-console.monitor"]
```

- **The window** plays it through a `module-loopback` to the default output for as
  long as it is open, and the sound stops as it closes. Its M key and the Studio's
  **Mute** beside Close window end the loopback alone and are one switch (a flag
  file, `window-muted` in the lab's cache), so recordings keep the sound and the
  window opens again as it was left.
- **The Studio's Sound toggle**, off until clicked since a browser needs a gesture,
  plays the lab's 10 ms chunks live (`/ws/sound`, an AudioWorklet with a 30 ms
  ring), and stands aside while the window plays it (not while the window is muted), so it
  never plays twice.
- **Recordings** take their sound track from the same chunks.
- **A wall of consoles**, when there is one: each console's sink is its own, so a
  tile's click only has to choose whose monitor is played.

## Something that goes with the console

`console.sh --also COMMAND` runs a program as a third unit, `<unit>-also`, capped at
400 MB, started with the console and stopped with it; if it fails, nothing else
stops, and it says so in `<logs>/<unit>-also.log`. On this machine it is AgentZero's
`agentzero-session-reward --live`, which writes the `live.json` the Studio's reward
overlay reads (`[video] rl_live`) for as long as the console runs.

## New job

The Studio's **New job** runs `new_job.py`, which writes action lines to the
replay port and reads guest memory: one press from a game just booted (it waits
for a console still starting), the Shoal, the result room or an error dialog into
a solo job with Flexlion's menu closed, going by the Shoal unless it is there,
since a job started from the Plaza or the opening has four players and a second
job started from a job has the communication error's dialog. It refuses while a
wave runs and from when a job loads until its wave starts (presses in that stretch
lost Flexlion's cursor, which only a reboot gives back) and on a game below 20 frames
a second for 20 s (at 13 and 6, with the GPU contended, jobs came after every wait had
given up and the cursor wandered off; below 40 the waits grow instead), and the Studio
refuses it while the bot or the Replay panel plays. A console still starting gets `--wait-s`,
300 s since a contended GPU made a boot about 130 s, and says how far it is.
Without a game or Flexlion it does nothing useful: it is a stopgap until the game's
own way of starting a job is known, so everything it knows of either is in the
constants at its head. `test_new_job.py` runs it against a stand-in.

`--weapon ID` (the same weapon on every wave; 20040 is the Splattershot) and
`--random-seed` write the job's setting into the game just before the press that
jumps, the only thing it ever writes, which needs `console.sh --mem-write`. A
refused write gives up before that press, so no job starts. With a seed, the job's
live seed is read back once the job starts: the last line, which the Studio shows,
says it is the one written, or `WRONG SEED` and a failure. Without a seed the last
line says the seed is the game's own. `--seed` takes a seed as the last line wrote it,
to play that job again.

Flexlion's menu takes the left stick only once the job's stage shows, which is 7 to 12
seconds after the job's memory comes, so the closing waits for the wave's index in the
job's memory. `--frames PATH` names a frame socket of its own, one of `console.sh`'s
`--frames`, where it listens for the picture: it presses until the menu has gone by the
picture, gives up if it stays, and looks again once the seed reads. The last line says
`the menu closed` only if it saw that; without a picture, `the menu's closing NOT SEEN`.

The Studio's **Job setup** panel, under New job, adds to that command what is not the
default (`src/studio/job_setup.rs`); with the defaults it is the command as configured.
What each choice writes, and what the last line reads back:

- `--stage SCENE`: Flexlion's Coop line, its Map, which stays from job to job, so once
  moved the lab writes it every time. Read back from the scene the job loads.
- `--weapon ID`, `--game-weapon`: the ring of the next job's setting. A pin stays until
  the ring is emptied, which `--game-weapon` does. Read back from the job's weapon table.
- `--seed`, `--random-seed`: read back as the live seed, a wrong one a failure.
- `--tide any,low,...` searches seeds with the copy of the game's selector (salt
  `0xf7d5febd`, one event draw then three of the tide's weights 1, 3, 1 per wave), read
  back from the job's table, a wrong one a failure. It holds at the lowest hazard only:
  at 100 % the table differs from the copy, so the lab refuses a tide wish with a hazard.
- `--difficulty D` (percent x 5, 0 to 1665; -1 the game's default): the setting's `+0x2dc`,
  with `+0x40` = 11, which makes the game's own `71037f4b5c` take it; no code patch.
  `+0x40` reads 10 on a boot's first job and 11 later, and with 10 a written Difficulty left
  the game at the Shoal. The moderator's level, the quota and the events are read back, a
  wrong level a failure. Solo quotas of wave 1 seen live: 1 at the lowest, 2 at 20 %,
  4 at 100 % (on the HUD too), 7 at 333 %. It stays too: a job after one writes -1, which
  plays as a job with nothing written.
- Events are not offered: at the lowest hazard they have no weight, so it is always day;
  above it the game draws them (seen at 100 %: none, none, Hakobiya, Geyser, Dozer). The
  last line names them by the order of the game's table, read from its code.

```toml
[video]
new_job_command = ["tools/emulator/new_job.py", "--mem", "<the --mem socket>", "--replay", "127.0.0.1:7332", "--frames", "<one of the --frames sockets>", "--weapon", "20040", "--random-seed"]
```

## Several readers

`RYUJINX_FRAME_SOCKET` (`--frames`) names several sockets, `:` between them.
There is one readback; each socket has a connection, a thread and a newest-frame
slot of its own, so a slow or absent reader loses only its own frames. Numbers
and present times are the same on all of them, so a frame is the same `f`
everywhere.

The render thread never waits for that readback. `Present` records the copy into
one of three staging buffers and returns, and a thread of its own
(`GUI.FrameReadback`) waits for the GPU, reads the buffer and hands the frame to
the sockets' threads. With no staging buffer free the frame is not read back:
numbers count every frame presented, so the gap shows at every reader, and a busy
GPU costs frames at the sockets instead of the game's own rate. Every 600 presents
the log says how many were skipped, how long `Present` took, and how much longer
the GPU took over each copy, which is what the render thread would otherwise have
waited for. A reader listens on its socket and reads what `frame_socket.rs`
describes.

## Guest memory

`RYUJINX_MEM_SOCKET=<path>` (`--mem`) serves guest memory on a Unix socket, as
JSON lines. It reads; it writes only when the emulator also runs with
`RYUJINX_MEM_WRITE=1` (`--mem-write`), which RL's training asks for to set its job
parameters. Off by default, so the lab's ordinary console stays read only.

| Request | Answer |
| --- | --- |
| `{"op":"info"}` | `title`, `version`, `program_id`, `modules` (each `name`, `base`, `segments` (`.text`, `.rodata`, `.data`, `.bss` as `[address, length]`), `build_id`, and `sha256` of the source NSO kept at load time), and the latest `f` and `t_ns` |
| `{"op":"read","ranges":[[address,length],...]}` | `data`: each range as base64, or `null` if any of it is unmapped, with `f` and `t_ns` of the latest present, `read_start_ns` and `read_end_ns` (`CLOCK_MONOTONIC`). At most 64 KiB a range and 1 MiB a request; past that, or for a bad request, `error` |
| `{"op":"write","ranges":[[address,"<base64>"],...]}` | `written`: for each range whether it was written, and `refused`: why not, or `null`, with `f`, `t_ns`, `write_start_ns` and `write_end_ns` as a read has them. The same limits. Past them, for a bad request, or without `RYUJINX_MEM_WRITE=1`, `error` and nothing written |

A read does not pause the guest, so several ranges are not one snapshot; it holds
off the guest's unmapping only for the copy, so an unmapped range is `null`, never
a crash, and tracked memory is not flushed. `f` and `t_ns` are the frame sockets'
numbers and times, `null` before the first present.

A write is all of a request's ranges or none: while the guest's unmapping is held
off every range is checked, and one that is refused leaves the others unwritten.
It refuses a range that touches a loaded module's `.text` or `.rodata`, as the
`info` answer lists them, or memory the guest could not write itself (not writable
to it, or executable), which also covers code loaded later, or any page that is
unmapped. So code is never changed this way; that takes a patch at boot. A write
does not pause the guest, so its ranges do not land at one instant, and it goes
through the emulator's memory tracking as its own services' writes do. Each
accepted range is logged at info level (`--disable-info-logs` turns it off) with
its address, its length and a count since the emulator started, so a run's writes
can be audited from its log; a refused request gets a warning.

`guest_mem.py` (stdlib only, `python3 -I`) is its client, and a module for others
(`test_guest_mem.py` tests it):

```sh
python3 -I tools/emulator/guest_mem.py --socket <path> info
python3 -I tools/emulator/guest_mem.py --socket <path> read 0x8506000 16
python3 -I tools/emulator/guest_mem.py --socket <path> verify <the game's exefs/main>
python3 -I tools/emulator/guest_mem.py --socket <path> write 0x8506000 01020304
```

`verify` finds the module by the NSO's build id, decompresses the file's segments
and compares guest `.text` and `.rodata` with them, listing every range that
differs by module, segment and offset, as a relocation (the file's value plus the
module's base) or a patch. `.data` and `.bss` are the program's own and are never
compared. `write` fails with the reasons when a request is refused, and nothing
was written; as a module, `GuestMemory.write([[address, bytes], ...])` raises the
same `ValueError`.

## Game state

With `[video] mem_socket` naming that socket, the lab reads the game while a session
records, the bot's runs included, and writes `state.bin` beside `controller.bin`, a
row per presented frame (`src/studio/game_state.rs`; `gameplay-data`'s `state` has
the format, every field's status and a reader's example). Each video file gets a
`.frames.bin` with the frame number of each of its frames, so a row joins a video
frame exactly. A row is one request of the socket, a frame's reads never hold the
picture up, and a reader that falls behind skips, so a gap in `f` shows it. The
Studio's **Game map** draws the same rows while it is shown.

A row holds the Salmonids' attacks as well: Drizzler's rain bomb and cloud, Flyfish's
missiles and where they land, Steelhead's bomb, Big Shot's shots, shockwaves and
cannon, a Steel Eel's body, and each Salmonid's forward, state and target. They are
actors of the game's spawner, found by name once a job. What a row read is about 1.5
presents ahead of the picture with the same `f`, not the same moment: `state.rs` has
the measurement.

```sh
grizzco-lab game-state --socket <path> --seconds 60 --out state.bin   # what it costs, and a file to look at
grizzco-lab game-state --socket <path> --seconds 60 --gap-ms 33      # the same, at most a row each 33 ms: a run another program needs left alone
grizzco-lab game-state --socket <path> --serve                        # a program's own rows: a line in, a row out (AgentZero's RL loop)
```

## Testing without a game

`input-tester/` is a small libnx homebrew that shows and logs the pad and the
sixaxis state the guest sees (`svcOutputDebugString`, which the emulator logs).
Build it with devkitPro's toolchain image:

```sh
docker run --rm -u "$(id -u):$(id -g)" -v "$PWD/tools/emulator/input-tester:/src" -w /src \
  devkitpro/devkita64:latest make
```

The emulator runs it with no keys and no firmware.

## What a person's hands do

`emu_proxy --person-from <host:port>` (`console.sh --person-from`) reads a
`procon-proxy`'s frame stream, the same one the lab reads, as the controller in a
person's hands, gyro included, reconnecting when it drops; a stream quiet for
250 ms is a controller put down. A report goes on to the emulator as it arrives,
and the 8 ms ticks follow it, so it waits for no tick. `--person` takes the same state as JSON lines on
the port after the replay port. What a replay line mixes with is that controller,
as it is the physical one on the Pi, and the lab's takeovers read it as they read
a real one.

Only `emu_proxy` needs the Pi's stream, unless the controller is plugged into this
machine.

### The controller plugged into this machine

`console.sh --local-controller`, in place of `--person-from`, runs `procon-proxy`
(`--reader`, default `target/release/procon-proxy`: `cargo build --release -p procon-proxy`,
which `scripts/run.sh` does not do) with `local-controller.toml` as a third unit,
`<unit>-reader`: stream-only, frames on port 7351 for `emu_proxy`, started and stopped
with the console, logging to `<logs>/<unit>-reader.log`. With no controller there it
waits, says why once and picks the controller up when it comes, as after a replug.
It runs as the user: Linux's `hid-nintendo` sets the controller up, the udev rule
of `steam-devices` (`60-steam-input.rules`, `uaccess`) gives the seat's user its hidraw
node, and the replug a root proxy does at its start only warns. The lab's link stays
`emu_proxy`'s.

The emulator must leave that controller alone: through SDL's HIDAPI driver it would send
its own setup and rumble, through evdev it would be a second pad. `console.sh` always
sets `SDL_JOYSTICK_HIDAPI=0` and `SDL_GAMECONTROLLER_IGNORE_DEVICES=0x057e/0x2009` for
it, whichever way the person's controller comes, since it may be plugged in while the
emulator runs. The virtual pad is neither, and keeps its SDL id.

### The virtual pad is the emulator's alone

`emu_proxy`'s uinput gamepad, "Grizzco Lab virtual controller", is a controller to every
program on the desktop that looks for one through udev: Steam took it as a pad in a game
being played, where the bot's input fought the player's. `65-grizzco-virtual-pad.rules`
unsets `ID_INPUT_JOYSTICK` and `ID_INPUT_GAMEPAD` for that device and gives it an
`ID_CLASS` of its own, so Steam, SDL and Godot games leave it alone (and systemd gives it
no `uaccess`). The class matters: SDL guesses a class from the capabilities of an input
device udev gives none, and Steam held the pad open again until it had one; `fuser -v
/dev/input/eventN` shows who holds it, and only the emulator should. The emulator still finds it:
`console.sh` runs it with `SDL_JOYSTICK_DISABLE_UDEV=1` and, since SDL3 asks udev for a
device's class even then, with a libudev it cannot use (`<home>/noudev/libudev.so.1`, an empty
library built once with `cc`), so its SDL reads `/dev/input` by each device's capabilities
instead of udev's word (the `input` group may open it). Install
the rule once:

```sh
sudo install -m 644 tools/emulator/65-grizzco-virtual-pad.rules /etc/udev/rules.d/ && sudo udevadm control --reload-rules
```

`--note TEXT` is a last line for `console.sh` to say once it runs, which the Studio shows
under the panel's head. A machine's own wrapper can choose when the console starts and
say so: `lsusb -d 057e:2009` finds the controller, then `--local-controller`, else
`--person-from`. The choice holds until the next **Start console**.

## Limits

- Frames are 1920x1080: the emulator scales what it presents to that, and the
  socket takes no other size.
- The emulator scales the gyro by 0.0027 turns per degree (1/360 would be
  0.00278) and truncates it to three decimals, so about 3% less than asked,
  in steps of 0.36 °/s. A real console subtracts the controller's rest bias
  and an emulator does not, so `emu_proxy` does: `--gyro-rest` (raw, by default
  21, -28, 4, one controller's as measured), and with `--person-from` what that controller reads
  once it has lain still for a second. Frames keep the raw gyro, as the Pi's do.
- The sticks' rest and full push are the recorded controller's
  (`uinput::STICK_REST`, `STICK_FULL`), not read from any hardware.
