#!/bin/bash
# A software console: emu_proxy and the patched emulator as units of their own, capped, until told to stop.
# What the Studio's Start console runs ([video] console_command); by hand it stops with Ctrl-C.
#
# usage: console.sh --emulator DIR --data DIR --home DIR --frames SOCKETS [options] -- GAME [emulator args...]
#   --emulator DIR      the patched emulator's folder (holds Ryujinx)
#   --data DIR          its data folder (--root-data-dir), with the keys and firmware a game needs
#   --home DIR          its HOME
#   --frames SOCKETS    RYUJINX_FRAME_SOCKET: the lab's socket and any other reader's, ':' between them
#   --mem SOCKET        RYUJINX_MEM_SOCKET: guest memory, read only unless --mem-write
#   --mem-write         RYUJINX_MEM_WRITE=1: that socket also writes, for RL's job parameters (never into a module's code)
#   --textures SOCKET   RYUJINX_TEXTURE_SOCKET: the GPU's textures by guest address, read only (ryubing-texture-read.patch)
#   --proxy PATH        emu_proxy (default: this repository's target/release/examples/emu_proxy)
#   --port N            emu_proxy's link port, replay on the next (default 7331)
#   --person-from H:P   a procon-proxy's frame stream as the person's controller
#   --person            a person's controller as JSON lines on the port after the replay port
#   --local-controller  the Pro Controller plugged into this machine as the person's controller: procon-proxy reads it
#                       (local-controller.toml) as unit <NAME>-reader, which waits for it and follows a replug;
#                       instead of --person-from
#   --reader PATH       that procon-proxy (default: this repository's target/release/procon-proxy)
#   --no-sound          no sound device: SDL's dummy driver, no sink
#   --memory SIZE       the emulator's MemoryMax (default 9G)
#   --min-free-mb N     refuse with less memory available (default 9000)
#   --icd FILE          the Vulkan driver (default NVIDIA's)
#   --pad ID            the emulator's id of the virtual pad (default the one SDL gives it)
#   --profile NAME      the input profile (default grizzco-lab, written from ryubing-controller.json when missing)
#   --unit NAME         the units' name, <NAME>-proxy and <NAME>-emu (default grizzco-console)
#   --logs DIR          where their logs go (default the home folder)
#   --also COMMAND      a program that comes and goes with the console, unit <NAME>-also, capped; one word per word,
#                       no quoting. It failing stops nothing (the reward's follower, agentzero-session-reward --live)
#   --note TEXT         a last line to say once it runs, which the Studio shows under the panel's head
#
# Its sound goes to a PulseAudio null sink of its own, named as the units (<NAME>), never to the speakers by itself.
# SDL's own PulseAudio driver takes the default sink and ignores PULSE_SINK, so the emulator plays through SDL's ALSA
# driver and ALSA's pulse plugin, told the sink by an .asoundrc in its HOME, which therefore belongs to one console.
# The sink's monitor, <NAME>.monitor, is what the window (frame-viewer --sound) plays while it is open, what the lab's
# [video] audio_input reads for recordings and the Studio's Sound toggle, and what a wall of consoles would pick from.
#
# A physical Pro Controller on this machine belongs to Linux's hid-nintendo and to procon-proxy, never to the emulator:
# through SDL's HIDAPI driver it would send the controller its own setup and rumble, and through evdev it would be a
# second pad. Its SDL is told to leave it alone whichever way the person's controller comes, since it may be plugged
# in while the emulator runs. The virtual pad is neither HID nor those ids, so it stays.
set -u
here=$(dirname "$(realpath "$0")")
emulator='' data='' home='' frames='' mem='' mem_write='' textures='' port=7331 person_from='' person='' sound=1 also='' note=''
local_controller=''
proxy=$here/../../target/release/examples/emu_proxy
reader=$here/../../target/release/procon-proxy
# [stream] port of local-controller.toml
reader_port=7351
# SDL's device buffer: a period of 10 ms instead of its 21 ms, and the plugin's stream asks for two of them
sample_frames=480
memory=9G min_free=9000 icd=/usr/share/vulkan/icd.d/nvidia_icd.json
pad=0-00000006-1209-0000-0100-000001000000 profile=grizzco-lab unit=grizzco-console logs=''
while [ $# -gt 0 ]; do
  case "$1" in
    --emulator) emulator=$2; shift 2 ;;
    --data) data=$2; shift 2 ;;
    --home) home=$2; shift 2 ;;
    --frames) frames=$2; shift 2 ;;
    --mem) mem=$2; shift 2 ;;
    --mem-write) mem_write=1; shift ;;
    --textures) textures=$2; shift 2 ;;
    --proxy) proxy=$2; shift 2 ;;
    --port) port=$2; shift 2 ;;
    --person-from) person_from=$2; shift 2 ;;
    --person) person=1; shift ;;
    --local-controller) local_controller=1; shift ;;
    --reader) reader=$2; shift 2 ;;
    --no-sound) sound=''; shift ;;
    --memory) memory=$2; shift 2 ;;
    --min-free-mb) min_free=$2; shift 2 ;;
    --icd) icd=$2; shift 2 ;;
    --pad) pad=$2; shift 2 ;;
    --profile) profile=$2; shift 2 ;;
    --unit) unit=$2; shift 2 ;;
    --logs) logs=$2; shift 2 ;;
    --also) also=$2; shift 2 ;;
    --note) note=$2; shift 2 ;;
    --) shift; break ;;
    *) echo "console.sh: unknown option $1" >&2; exit 2 ;;
  esac
done
if [ -z "$emulator" ] || [ -z "$data" ] || [ -z "$home" ] || [ -z "$frames" ] || [ $# -lt 1 ]; then
  echo "console.sh: --emulator, --data, --home, --frames and a game are needed" >&2
  exit 2
fi
if [ -n "$mem_write" ] && [ -z "$mem" ]; then
  echo "console.sh: --mem-write needs --mem" >&2
  exit 2
fi
if [ -n "$local_controller" ] && [ -n "$person_from" ]; then
  echo "console.sh: --local-controller or --person-from, not both" >&2
  exit 2
fi
if [ -n "$local_controller" ] && [ ! -x "$reader" ]; then
  echo "console.sh: no $reader to read the controller: cargo build --release -p procon-proxy" >&2
  exit 1
fi
game=$1; shift
logs=${logs:-$home}
available=$(awk '/^MemAvailable:/ { print int($2 / 1024) }' /proc/meminfo)
if [ "$available" -lt "$min_free" ]; then
  echo "console.sh: only $available MB of memory available, $min_free wanted" >&2
  exit 1
fi

# The null sink's module numbers, if it is loaded
sink_modules() {
  pactl list short modules 2>/dev/null | awk -v want="sink_name=$unit" '$2 == "module-null-sink" { for (i = 3; i <= NF; i++) if ($i == want) print $1 }'
}

# One at a time: a unit that has gone (the emulator after a crash) keeps the same call from stopping the other
stop() {
  systemctl --user stop "$unit-also.service" 2>/dev/null
  systemctl --user stop "$unit-gpu.service" 2>/dev/null
  systemctl --user stop "$unit-emu.service" 2>/dev/null
  systemctl --user stop "$unit-proxy.service" 2>/dev/null
  systemctl --user stop "$unit-reader.service" 2>/dev/null
}
stop
trap 'stop; exit 0' TERM INT HUP

# The NVIDIA driver keeps its compiled pipelines in .cache only if that folder is there, else each start compiles them again
mkdir -p "$home/.cache" "$logs" "$data/profiles/controller"
[ -e "$data/profiles/controller/$profile.json" ] || cp "$here/ryubing-controller.json" "$data/profiles/controller/$profile.json"

if [ -n "$local_controller" ]; then
  # Restarting is only for a crash: with no controller it waits. Not niced: it is the input path
  systemd-run --user --quiet --unit="$unit-reader" --collect -p MemoryMax=200M -p MemorySwapMax=0 -p CPUAffinity=1-15 -p TimeoutStopSec=2 \
    -p Restart=always -p RestartSec=3 -p StartLimitIntervalSec=0 \
    -p StandardOutput="truncate:$logs/$unit-reader.log" -p StandardError="truncate:$logs/$unit-reader.log" \
    "$(realpath "$reader")" --config "$here/local-controller.toml" || exit 1
  person_from=127.0.0.1:$reader_port
fi

proxy_args=("$port")
[ -n "$person_from" ] && proxy_args+=(--person-from "$person_from")
[ -n "$person" ] && proxy_args+=(--person)
systemd-run --user --quiet --unit="$unit-proxy" --collect -p MemoryMax=200M -p MemorySwapMax=0 -p CPUAffinity=1-15 -p TimeoutStopSec=2 \
  -p StandardOutput="truncate:$logs/$unit-proxy.log" -p StandardError="truncate:$logs/$unit-proxy.log" \
  "$(realpath "$proxy")" "${proxy_args[@]}" || exit 1
# The pad must be there when SDL looks
sleep 1

mem_env=()
[ -n "$mem" ] && mem_env=(--setenv="RYUJINX_MEM_SOCKET=$mem")
[ -n "$mem_write" ] && mem_env+=(--setenv=RYUJINX_MEM_WRITE=1)
[ -n "$textures" ] && mem_env+=(--setenv="RYUJINX_TEXTURE_SOCKET=$textures")
[ -n "$textures" ] && [ -n "${RYUJINX_TEXTURE_BYTES_PER_SECOND:-}" ] &&
  mem_env+=(--setenv="RYUJINX_TEXTURE_BYTES_PER_SECOND=$RYUJINX_TEXTURE_BYTES_PER_SECOND")

# A unit does not have the session's PulseAudio unless told; with none the game plays to the dummy driver
sound_env=(--setenv=SDL_AUDIO_DRIVER=dummy --setenv=SDL_AUDIODRIVER=dummy)
if [ -n "$sound" ]; then
  # It stays loaded when the console stops: when a sink goes, PulseAudio moves whoever reads its monitor to the default
  # source, so the lab's sound would go on silently reading the microphone
  if [ -n "$(sink_modules)" ] || pactl load-module module-null-sink "sink_name=$unit" rate=48000 channels=2 "sink_properties=device.description=$unit" >/dev/null; then
    printf 'pcm.!default { type pulse; device "%s" }\nctl.!default { type pulse }\n' "$unit" > "$home/.asoundrc"
    sound_env=(--setenv=SDL_AUDIO_DRIVER=alsa --setenv=SDL_AUDIODRIVER=alsa --setenv="SDL_AUDIO_DEVICE_SAMPLE_FRAMES=$sample_frames"
      --setenv="XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}")
    [ -n "${PULSE_SERVER:-}" ] && sound_env+=(--setenv="PULSE_SERVER=$PULSE_SERVER")
  else
    echo "console.sh: no PulseAudio, so no sound" >&2
  fi
fi
# The virtual pad's udev class (65-grizzco-virtual-pad.rules) keeps Steam and SDL games off it, and SDL3 asks udev for a
# device's class even with SDL_JOYSTICK_DISABLE_UDEV. So the emulator gets a libudev without its functions, which SDL
# cannot use, and finds the pad by its capabilities (checked against the emulator's own libSDL3 on 11-08)
noudev="$home/noudev"
if [ ! -e "$noudev/libudev.so.1" ]; then
  mkdir -p "$noudev"
  printf 'void grizzco_no_udev(void) {}\n' | cc -shared -fPIC -x c -o "$noudev/libudev.so.1" - ||
    { echo "console.sh: no C compiler for the emulator's empty libudev, so it would not find the virtual pad" >&2; stop; exit 1; }
fi
systemd-run --user --quiet --unit="$unit-emu" --collect -p MemoryMax="$memory" -p MemorySwapMax=0 -p CPUAffinity=1-15 -p Nice=5 -p TimeoutStopSec=3 \
  -p StandardOutput="truncate:$logs/$unit-emu.log" -p StandardError="truncate:$logs/$unit-emu.log" \
  --working-directory="$home" \
  --setenv="HOME=$home" --setenv="XDG_CONFIG_HOME=$home/.config" --setenv="XDG_DATA_HOME=$home/.local/share" --setenv="XDG_CACHE_HOME=$home/.cache" \
  --setenv=DISPLAY= --setenv=SDL_VIDEO_DRIVER=dummy "${sound_env[@]}" \
  --setenv="RYUJINX_FRAME_SOCKET=$frames" "${mem_env[@]}" \
  --setenv="VK_DRIVER_FILES=$icd" --setenv="VK_ICD_FILENAMES=$icd" \
  --setenv=LANG=C.UTF-8 --setenv=DOTNET_EnableAlternateStackCheck=1 \
  --setenv=SDL_JOYSTICK_HIDAPI=0 --setenv=SDL_JOYSTICK_DISABLE_UDEV=1 --setenv=SDL_GAMECONTROLLER_IGNORE_DEVICES=0x057e/0x2009 \
  --setenv="LD_LIBRARY_PATH=$noudev" \
  "$emulator/Ryujinx" --no-gui --root-data-dir "$data" --disable-file-logging --disable-stub-logs \
  --input-id-1 "$pad" --input-profile-1 "$profile" "$@" "$game" || { stop; exit 1; }

# At 60 fps the game loads the GPU so little that the driver keeps it in a low power state, too slow for the scenes
# with much ink: gpu-hold.c keeps it out of there while the console runs. Without it the console only plays slower
hold="$home/gpu-hold"
if { [ "$hold" -nt "$here/gpu-hold.c" ] || cc -O2 -o "$hold" "$here/gpu-hold.c" -l:libcuda.so.1; } 2>/dev/null; then
  systemd-run --user --quiet --unit="$unit-gpu" --collect -p MemoryMax=1G -p MemorySwapMax=0 -p CPUAffinity=1-15 -p TimeoutStopSec=2 \
    -p StandardOutput="truncate:$logs/$unit-gpu.log" -p StandardError="truncate:$logs/$unit-gpu.log" \
    "$hold" || echo "console.sh: the GPU's hold did not start" >&2
else
  echo "console.sh: no C compiler or no CUDA library, so the GPU may stay in a low power state and drop frames" >&2
fi

if [ -n "$also" ]; then
  # shellcheck disable=SC2086 # one word per word, as its comment says
  systemd-run --user --quiet --unit="$unit-also" --collect -p MemoryMax=400M -p MemorySwapMax=0 -p CPUAffinity=1-15 -p Nice=5 -p TimeoutStopSec=2 \
    -p StandardOutput="truncate:$logs/$unit-also.log" -p StandardError="truncate:$logs/$unit-also.log" \
    $also || echo "console.sh: what --also names did not start" >&2
fi

echo "console.sh: running as $unit-emu and $unit-proxy; logs in $logs"
[ -n "$note" ] && echo "$note"
while systemctl --user --quiet is-active "$unit-emu.service" && systemctl --user --quiet is-active "$unit-proxy.service"; do
  sleep 1 &
  wait $!
done
echo "console.sh: a unit ended; stopping" >&2
stop
exit 1
