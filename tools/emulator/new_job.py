#!/usr/bin/env python3
"""One press from a game just booted, the Shoal, the result room or an error dialog into a solo job, Flexlion's menu closed.

usage (stdlib only, python3 -I):
  new_job.py --mem PATH --replay HOST:PORT [--frames PATH] [--weapon ID | --game-weapon] [--random-seed | --seed SEED]
             [--stage SCENE] [--tide WISHES] [--difficulty D] [--wait-s S]

What the Studio's New job runs ([video] new_job_command). It is a stopgap: Flexlion's Scene Jumper starts the job until
the game's own way is known, so all it knows of Flexlion and of the game's memory is in the constants below. Nothing
else depends on them.

A job loading or counting down to its wave is left alone, as a running wave is: presses there lost Flexlion's cursor, which
only a reboot gives back. So is a game running below 20 frames a second, given 20 s to pick up; below 40 the waits grow. A console still starting gets --wait-s, 300 s (a boot took about 130 s with the GPU contended),
and says how far it is.

It writes action lines to the replay port with mix, so a person's controller still counts, and reads where the game is
through the emulator's memory socket. Each step it takes is a line on stdout, which the page shows; a line on stderr and
exit 1 say why it gave up. Closing the connection gives the controller back, so being killed at any point presses
nothing further.

--weapon (the same on every wave) and --random-seed write the next job's setting into the game just before the press
that jumps, the only thing it ever writes, which needs the emulator's RYUJINX_MEM_WRITE=1 (console.sh --mem-write). A
refused write stops it before that press. With a seed written, the job's live seed is read back once it starts and the
last line says it matches; if it never does it gives up, so a job on a seed nobody chose never goes unsaid. Without
either option it reads only.

--stage writes the scene into Flexlion's Coop line, its Map, which stays until written again. --tide asks for each wave's
water (any, low, normal, high, five of them with commas): the seed decides it, so it draws seeds until the game's selector,
copied here, gives that. All this is at the lowest hazard, the one a job has when nothing is written, where every wave's
event is none.
Once in the job the last line says what it got, read from the game: stage, weapon, tides. Asked for and not got, it gives up
so that it shows; not asked for, it only says.

--difficulty sets the job's hazard, percent x 5, 0 to 1665, and with it where the game takes the level from. It stays from
job to job; -1 is the game's default, the lowest hazard. Above the lowest the game's selector draws differently from the
copy here, so --tide does not go with it, and from about 20 % waves may have events, which the last line says.

The menu takes the left stick only once the job's stage shows, and how long that takes varies. With --frames, a frame
socket of its own that it listens on (one of console.sh's --frames), it looks at the picture and presses until the menu
has gone, or gives up; without it, or with no picture, the last line says the closing was not seen.
"""
import argparse
import contextlib
import importlib.util
import json
import os
import random
import socket
import struct
import sys
import time

sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location("guest_mem", os.path.join(os.path.dirname(os.path.abspath(__file__)), "guest_mem.py"))
guest_mem = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(guest_mem)

# The game's main module, version 11.3.0 as the emulator loads it: a build elsewhere makes these meaningless
BASE = 0x8506000
# R64(R64(BASE + SCENE_HOLDER) + SCENE_NAME_AT) is the previous scene's name
SCENE_HOLDER = 0x605F358
SCENE_NAME_AT = 0xD8
# R64(BASE + JOB) is not null in a job
JOB = 0x6083A38
# In that job, the wave's timer in frames (i32), which only runs during a wave
JOB_TIMER = 0x5C
# That timer before a wave starts; a defeat stops it lower, and it reads -1 after the last wave and, on wave 0, while
# the stage comes in
WAVE_TIMER_FULL = 6000
# In that job, the wave's index (i32): -1 while the job loads, 0 from the stage's view on
JOB_WAVE = 0x48
# R64(R64(BASE + SCENES) + SCENE_NOW_AT) is the current scene's path
SCENES = 0x61F6878
SCENE_NOW_AT = 0x188

# The next job's setting, X = R64(R64(R64(BASE + SETTING_HOLDER)) + SETTING_NEXT) + SETTING_AT): the next scene's, which
# is rebuilt on a change of scene, so read just before each write. Its seed is four u32, its weapons a ring of entries
# (analysis/seed-map-weapons/FINDINGS.md in the Splatoon 3 notes, way (d))
SETTING_HOLDER = 0x5F351A0
SETTING_NEXT = 0xD8
SETTING_AT = 0x6690
X_DIFFICULTY = 0x2DC
# 71037f4b5c takes the setting's Difficulty only with this field at 11, what it reads from the second job of a boot on
X_LEVEL_FROM = 0x40
X_LEVEL_FROM_SETTING = 11
X_SEED = 0x2E0
X_WEAPONS = 0xC0
WEAPON_ENTRY = 0x78
WEAPON_ID_AT = 0x70
WEAPON_RING = 4
X_RING_HEAD = 0xB4
X_RING_COUNT = 0xB8
# R64(BASE + LIVE_SEED) + LIVE_SEED_AT holds the seed of the job in play until the wave's end, then its state moves on
LIVE_SEED = 0x60487C8
LIVE_SEED_AT = 0x50

# What the job got, read back. The moderator is R64(R64(BASE + MODERATOR)), whose table has a row a wave, the water at +4,
# filled as the job starts. The weapons are five rows of four at R64(BASE + LIVE_SEED): a row's cells' low 16 bits, the
# player's the first cell of the row
MODERATOR = 0x5F28CD8
WAVES_AT = 0x5BC
WAVE_ROW = 0x14
WAVE_TIDE = 4
WAVE_EVENT = 0x10
# The game's own names, in the order of its table; 0 is none
EVENTS = ["none", "Rush", "Geyser", "Dozer", "Hakobiya", "Fog", "Missile", "Relay", "Tamaire"]
MODERATOR_LEVEL = 0x588
# R64(BASE + PLAYERS) + PLAYERS_QUOTA is this wave's quota, the HUD's
PLAYERS = 0x607AD98
PLAYERS_QUOTA = 0xEFC
WAVES = 5
WEAPON_ROWS_AT = 0x12C8
# How long a job's tables get to be filled when something was asked of them
READ_BACK_WAIT_S = 20.0

# Flexlion, its module `sdk`: R64(R64(sdk + FLEX_MENUS) + FLEX_COOP_LINE) is the Scene Jumper's Coop line, of that vtable,
# with its scenes' names (a vector of char*) and the index of the one it takes
FLEX_MODULE = "sdk"
FLEX_MENUS = 0xAD0AC0
FLEX_COOP_LINE = 0x380
FLEX_COOP_VTABLE = 0x451350
FLEX_SCENES = 0x60
FLEX_MAP = 0x80

# The game's selector of a wave's water (71037f58b0), which a seed gives, at the lowest hazard: its own generator from one
# step of the seed plus a salt, for each wave one draw for its event and three for its water, of weights 1, 3, 1
TIDE_SALT = 0xF7D5FEBD
TIDE_WEIGHTS = (1, 3, 1)
TIDE_NAMES = ("low", "normal", "high")
# How many seeds are tried for a wish, more than the longest odds (all five high: 1 in 3125) need
TIDE_TRIES = 1_000_000

# The previous scene's name until the game's first change of scene
BOOT_SCENE = "Boot"
# The frames after which a game just booted has Flexlion's menu: its notice comes at about 500, the first scene at 1200,
# and a menu that takes presses later than that (AgentZero's rl/reset.py came to this number over its jobs)
BOOT_FRAMES = 3000
# A job is solo from the Shoal. From the Plaza or the opening it has four players, and three of them stand where they
# spawned; the job ends in the communication error when all are down. From a job's result room it is solo too, but only
# once: its death sets that error, and the next job from a job has the dialog during its stage's view, whatever is
# pressed (AgentZero's rl/reset.py found this, and so goes by the Shoal every time, as this does).
SOLO_FROM = "LobbyLocal"

# Flexlion's keys: R+L opens its menu on the page it was left on, L takes the cursor's line, here the Scene Jumper's
# entry, which puts the cursor where it was left in that section, on Coop (Map Cop_Shakeup, Force Boss disabled)
OPEN_JUMPER = (("r", "l"), ("l",))
TAKE_LINE = ("l",)
# The left stick closes a section, then the menu
CLOSE_ONE = ("l_stick",)
CLOSE_MENU = (CLOSE_ONE, CLOSE_ONE)
# The same from where a boot leaves the cursor, on the menu's first line: the Scene Jumper is its fourth section and
# Coop that one's third line. The menu wraps round, so counting from anywhere else is not possible: a line picked by
# hand before the first job moves it off this path, and a press off the path toggles whatever it lands on.
OPEN_JUMPER_AFTER_BOOT = (("r", "l"), ("down",), ("down",), ("down",), ("l",), ("down",), ("down",))
# From Coop to the Shoal's line, Lobby(Local/Lan), and back: the menu stays open across the jump
TO_SHOAL_LINE = (("down",),) * 6
TO_COOP_LINE = (("up",),) * 6
# Dismisses a dialog; at the Shoal it does nothing
DISMISS = ("a",)

PRESS_S = 0.12
RELEASE_S = 0.25
# A dialog's dismissal may take the game back to the lobby
AFTER_DISMISS_S = 1.5
# From the Scene Jumper's press to the job's memory, per attempt
JUMP_WAIT_S = 40.0
# From the job's memory to its stage's view, where the menu takes the left stick: its wave's index says so
STAGE_WAIT_S = 45.0
# From there to the first press
LOADED_WAIT_S = 1.0
# How long the menu gets to go
CLOSE_WAIT_S = 20.0
# From the Shoal's scene to a Shoal that takes the next jump
SHOAL_WAIT_S = 12.0
ATTEMPTS = 2
POLL_S = 0.25
# How long a console just started gets to open its memory socket and load the game
START_WAIT_S = 300.0
# Frames a second below which it does not press: at 13 and 6 with the GPU contended, a job came after every wait here
# had given up and the cursor wandered off to other scenes. A rate of 0 is a game presenting nothing, a dialog: no measure
MIN_FPS = 20.0
# How long the rate is measured, and how long a low one is given to pick up
FPS_WATCH_S = 1.0
FPS_WAIT_S = 20.0
# Below this rate the waits grow with it; above it they are as written
SLOW_FPS = 40.0
FULL_FPS = 60.0
# How often a console still starting says how far it is
START_SAY_EVERY_S = 10.0
# How long a wave's timer is watched for running
TIMER_WATCH_S = 0.5
# From the job's menu closed to its seed reading what was written: the hand-over comes within about 10 s
SEED_WAIT_S = 30.0


# What a frame on a frame socket starts with: magic, format, width, height, number, time presented
FRAME_HEADER = struct.Struct("<4s4sIIQQ")
FRAME_MAGIC = b"PCFR"
FRAME_WIDTH, FRAME_HEIGHT = 1920, 1080
BYTES_PER_PIXEL = 4
# A look is at a frame this many presents after the one that was waiting, so that it shows any press before it
FRAMES_AFTER_A_PRESS = 4
# How long a look waits for a picture
LOOK_WAIT_S = 3.0
# The menu's first column at 1080p: its lines' centres, and the rows above a line's text, free of letters, where a
# highlighted line is a light band against the others (AgentZero's rl/reset.py found these on real frames)
LINES = 9
LINE_Y0, LINE_STEP = 134, 36
BAND_ROWS = (118, 124)
BAND_X = (28, 280)
BAND_MIN = 150.0
BAND_CONTRAST = 60.0
BAND_SD = 40.0
# Every so many pixels across a band: plenty for a mean, and this is plain Python
BAND_STEP_X = 3


class GaveUp(Exception):
    """Why it stopped, for the page"""


def say(text):
    print(text, flush=True)


class Choice:
    """What the next job is to be: its seed (four u32), its weapon on every wave, each None to leave it to the game"""

    def __init__(self, weapon=None, seed=None, stage=None, tides=None, game_weapon=False, difficulty=None):
        self.weapon, self.seed, self.stage, self.game_weapon = weapon, seed, stage, game_weapon
        self.tides = tides or [None] * WAVES
        self.difficulty = difficulty

    def __bool__(self):
        return (
            self.weapon is not None
            or self.seed is not None
            or self.stage is not None
            or self.game_weapon
            or self.difficulty is not None
        )

    def ranges(self, setting):
        """The writes into a setting at that address"""
        ranges = []
        if self.seed is not None:
            ranges.append([setting + X_SEED, struct.pack("<4I", *self.seed)])
        if self.weapon is not None:
            ranges.extend([setting + X_WEAPONS + i * WEAPON_ENTRY + WEAPON_ID_AT, struct.pack("<i", self.weapon)] for i in range(WEAPON_RING))
            ranges.append([setting + X_RING_HEAD, struct.pack("<i", 0)])
            ranges.append([setting + X_RING_COUNT, struct.pack("<i", WEAPON_RING)])
        elif self.game_weapon:
            # A pinned weapon stays from scene to scene until the ring is emptied
            ranges.append([setting + X_RING_COUNT, struct.pack("<i", 0)])
        if self.difficulty is not None:
            ranges.append([setting + X_DIFFICULTY, struct.pack("<i", self.difficulty)])
            if self.difficulty >= 0:
                ranges.append([setting + X_LEVEL_FROM, struct.pack("<i", X_LEVEL_FROM_SETTING)])
        return ranges

    def words(self):
        """What the last line says of it"""
        parts = []
        if self.stage is not None:
            parts.append(self.stage)
        if self.seed is not None:
            parts.append("seed " + show_seed(self.seed))
        if self.weapon is not None:
            parts.append(f"weapon {self.weapon}")
        elif self.game_weapon:
            parts.append("the game's weapon")
        if self.difficulty is not None:
            parts.append(f"difficulty {self.difficulty}")
        return ", ".join(parts)


def tides_of(seed):
    """The water of each wave a seed gives, as the game's selector draws it"""
    mask = 0xFFFFFFFF
    first = seed[0] ^ ((seed[0] << 11) & mask)
    value = (((seed[3] >> 19) ^ (first >> 8) ^ seed[3] ^ first) + TIDE_SALT) & mask
    state = []
    for i in range(4):
        value = (((value ^ (value >> 30)) * 0x6C078965) + i + 1) & mask
        state.append(value)

    def draw():
        a, b, c, d = state
        t = (a ^ (a << 11)) & mask
        r = ((t >> 8) ^ (d >> 19) ^ t ^ d) & mask
        state[:] = [b, c, d, r]
        return r

    tides = []
    for _wave in range(WAVES):
        draw()  # its event
        tide = sum_of = 0
        for index, weight in enumerate(TIDE_WEIGHTS):
            sum_of += weight
            if (sum_of * draw()) >> 32 < weight:
                tide = index
        tides.append(tide)
    return tides


def fits(tides, wishes):
    return all(wish is None or tide == wish for tide, wish in zip(tides, wishes))


def seed_for(wishes):
    """A fresh random seed whose waves are as wished"""
    for _try in range(TIDE_TRIES):
        seed = random_seed()
        if fits(tides_of(seed), wishes):
            return seed
    raise GaveUp("no seed found for those tides")


def read_tides(text):
    """--tide's words, a water or None for each wave"""
    words = text.split(",")
    if len(words) != WAVES or any(word not in ("any", *TIDE_NAMES) for word in words):
        raise argparse.ArgumentTypeError(f"{WAVES} of any, low, normal, high, with commas")
    return [None if word == "any" else TIDE_NAMES.index(word) for word in words]


def show_tides(tides):
    return ", ".join("?" if tide is None else TIDE_NAMES[tide] if 0 <= tide < len(TIDE_NAMES) else str(tide) for tide in tides)


def menu_shows(pixels):
    """Whether a 1080p frame (four bytes a pixel, the alpha last) has the menu: one line of its first column is a light,
    even band against the rest. Red and blue may be either way round, as a grey of the three does not care."""
    means, spreads = [], []
    for line in range(LINES):
        top = LINE_STEP * line
        values = []
        for row in range(BAND_ROWS[0] + top, BAND_ROWS[1] + top):
            at = row * FRAME_WIDTH * BYTES_PER_PIXEL
            for x in range(BAND_X[0], BAND_X[1], BAND_STEP_X):
                first = at + x * BYTES_PER_PIXEL
                values.append((pixels[first] + pixels[first + 1] + pixels[first + 2]) / 3)
        mean = sum(values) / len(values)
        means.append(mean)
        spreads.append((sum((value - mean) ** 2 for value in values) / len(values)) ** 0.5)
    best = max(range(LINES), key=means.__getitem__)
    return means[best] >= BAND_MIN and means[best] - sorted(means)[LINES // 2] >= BAND_CONTRAST and spreads[best] <= BAND_SD


class Eyes:
    """The picture, from a frame socket this listens on and the emulator connects to"""

    def __init__(self, path):
        with contextlib.suppress(FileNotFoundError):
            os.unlink(path)
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.server.bind(path)
        self.server.listen(1)
        self.connection = None
        self.pixels = bytearray(FRAME_WIDTH * FRAME_HEIGHT * BYTES_PER_PIXEL)

    def _fill(self, view):
        got = 0
        while got < len(view):
            read = self.connection.recv_into(view[got:])
            if not read:
                raise ConnectionError("the emulator closed its frame socket")
            got += read

    def _frame(self):
        """The next frame's number, its pixels in `self.pixels`"""
        header = bytearray(FRAME_HEADER.size)
        self._fill(memoryview(header))
        magic, _, width, height, number, _ = FRAME_HEADER.unpack(header)
        if magic != FRAME_MAGIC or (width, height) != (FRAME_WIDTH, FRAME_HEIGHT):
            raise ValueError(f"not a frame this reads: {magic} {width}x{height}")
        self._fill(memoryview(self.pixels))
        return number

    def menu_open(self):
        """Whether the menu shows now, None without a picture"""
        try:
            if self.connection is None:
                self.server.settimeout(LOOK_WAIT_S)
                self.connection, _ = self.server.accept()
                self.connection.settimeout(LOOK_WAIT_S)
            first = self._frame()
            while self._frame() < first + FRAMES_AFTER_A_PRESS:
                pass
            return menu_shows(self.pixels)
        except (OSError, ValueError):
            self.connection = None
            return None


def random_seed():
    """Four words, none of them zero, as RL's fresh seeds are"""
    system = random.SystemRandom()
    return [system.randrange(1, 2**32) for _ in range(4)]


def show_seed(words):
    return "-".join(f"{word:08x}" for word in words)


def read_seed(text):
    """A seed as `show_seed` writes it, to play a job's seed again"""
    words = [int(word, 16) for word in text.split("-")]
    if len(words) != 4 or not all(0 <= word < 2**32 for word in words):
        raise argparse.ArgumentTypeError("four hexadecimal words between dashes, as the last line of a job says")
    return words


class Game:
    """Where the game is, by guest memory"""

    def __init__(self, memory):
        self.memory = memory

    def check(self):
        """Whether the game is loaded, refusing a build whose addresses are not ours"""
        modules = self.memory.info()["modules"]
        if modules and not any(module["base"] == BASE for module in modules):
            raise GaveUp(f"no module of the game at {BASE:#x}: another build, whose memory this script does not know")
        return bool(modules)

    def _read(self, address, length):
        return self.memory.read([[address, length]])["bytes"][0]

    def _pointer(self, address):
        data = self._read(address, 8)
        return struct.unpack("<Q", data)[0] if data else 0

    def frame(self):
        """The frames the game has presented, None before the first"""
        return self.memory.read([[BASE, 1]]).get("f")

    def starting(self):
        """It has just started: not loaded, or booted and not yet past Flexlion's start"""
        if not self.check():
            return True
        try:
            scene = self.scene()
            return scene is None or scene == BOOT_SCENE and (self.frame() or 0) < BOOT_FRAMES
        except ValueError:
            # The adapter's answer while it has no guest process yet
            return True

    def scene_now(self):
        """The current scene's path, None while it does not read"""
        scenes = self._pointer(BASE + SCENES)
        path_at = self._pointer(scenes + SCENE_NOW_AT) if scenes else 0
        path = self._read(path_at, 64) if path_at else None
        return (path.split(b"\0")[0].decode(errors="replace") or None) if path else None

    def solo_from_here(self):
        """A job started from this scene has one player"""
        scene = self.scene_now()
        return bool(scene) and SOLO_FROM in scene

    def job(self):
        """The job's address, 0 outside a job"""
        return self._pointer(BASE + JOB)

    def scene(self):
        """The previous scene's name, None before there is one"""
        holder = self._pointer(BASE + SCENE_HOLDER)
        name_at = self._pointer(holder + SCENE_NAME_AT) if holder else 0
        name = self._read(name_at, 32) if name_at else None
        return (name.split(b"\0")[0].decode(errors="replace") or None) if name else None

    def next_setting(self):
        """The address of the next scene's job setting, 0 while there is none"""
        holder = self._pointer(BASE + SETTING_HOLDER)
        scenes = self._pointer(holder) if holder else 0
        context = self._pointer(scenes + SETTING_NEXT) if scenes else 0
        return self._pointer(context + SETTING_AT) if context else 0

    def coop_line(self):
        """Flexlion's Coop line and its scenes' names, or raise GaveUp"""
        modules = {module["name"]: module["base"] for module in self.memory.info()["modules"]}
        base = modules.get(FLEX_MODULE)
        menus = self._pointer(base + FLEX_MENUS) if base else 0
        line = self._pointer(menus + FLEX_COOP_LINE) if menus else 0
        if not line or self._pointer(line) != base + FLEX_COOP_VTABLE:
            raise GaveUp("Flexlion's Coop line was not found: the stage was not set, no job started")
        first = self._pointer(line + FLEX_SCENES)
        end = self._pointer(line + FLEX_SCENES + 8)
        pointers = self._read(first, end - first) if 0 < end - first < 0x1000 else None
        if not pointers:
            raise GaveUp("Flexlion's Coop line has no scenes: the stage was not set, no job started")
        names = []
        for (pointer,) in struct.iter_unpack("<Q", pointers):
            name = self._read(pointer, 64) or b""
            names.append(name.split(b"\0")[0].decode("ascii", "replace"))
        return line, names

    def stage_range(self, stage):
        """The write that makes Flexlion's Coop line take that scene"""
        line, names = self.coop_line()
        if stage not in names:
            raise GaveUp(f"Flexlion's Coop line has no {stage}, no job started")
        return [line + FLEX_MAP, struct.pack("<i", names.index(stage))]

    def wave_tides(self):
        """The job's water by wave, as its table reads now, None while it does not read"""
        holder = self._pointer(BASE + MODERATOR)
        moderator = self._pointer(holder) if holder else 0
        rows = self._read(moderator + WAVES_AT, WAVES * WAVE_ROW) if moderator else None
        if not rows:
            return None
        return [struct.unpack_from("<i", rows, wave * WAVE_ROW + WAVE_TIDE)[0] for wave in range(WAVES)]

    def wave_events(self):
        """The job's event by wave, as its table reads now, None while it does not read"""
        holder = self._pointer(BASE + MODERATOR)
        moderator = self._pointer(holder) if holder else 0
        rows = self._read(moderator + WAVES_AT, WAVES * WAVE_ROW) if moderator else None
        if not rows:
            return None
        events = [struct.unpack_from("<i", rows, wave * WAVE_ROW + WAVE_EVENT)[0] for wave in range(WAVES)]
        return [EVENTS[event] if 0 <= event < len(EVENTS) else str(event) for event in events]

    def level(self):
        """The job's Difficulty as the moderator holds it, None while it does not read"""
        holder = self._pointer(BASE + MODERATOR)
        moderator = self._pointer(holder) if holder else 0
        data = self._read(moderator + MODERATOR_LEVEL, 4) if moderator else None
        return struct.unpack("<i", data)[0] if data else None

    def quota(self):
        """The wave's quota, None while it does not read"""
        players = self._pointer(BASE + PLAYERS)
        data = self._read(players + PLAYERS_QUOTA, 4) if players else None
        return struct.unpack("<i", data)[0] if data else None

    def players_weapon(self):
        """The weapon of the job's first wave for this player, as its table reads now, None while it does not read"""
        holder = self._pointer(BASE + LIVE_SEED)
        rows = self._pointer(holder + WEAPON_ROWS_AT) if holder else 0
        row = self._pointer(rows) if rows else 0
        cells = self._pointer(row + 8) if row else 0
        cell = self._pointer(cells) if cells else 0
        data = self._read(cell, 4) if cell else None
        return struct.unpack("<I", data)[0] & 0xFFFF if data else None

    def write_choice(self, choice):
        """The choice into the next scene's setting and Flexlion's Coop line, or raise GaveUp: nothing else of the game is
        ever written"""
        setting = self.next_setting()
        if not setting:
            raise GaveUp("no next scene's job setting to write: the seed and the weapon were not set, no job started")
        ranges = choice.ranges(setting)
        if choice.stage is not None:
            ranges.append(self.stage_range(choice.stage))
        try:
            self.memory.write(ranges)
        except ValueError as refused:
            raise GaveUp(f"the game's memory refused the seed and the weapon, no job started ({refused}); does the console run with --mem-write?") from refused

    def live_seed(self):
        """The job's seed as it reads now, None while it does not read"""
        holder = self._pointer(BASE + LIVE_SEED)
        data = self._read(holder + LIVE_SEED_AT, 16) if holder else None
        return list(struct.unpack("<4I", data)) if data else None

    def wave(self, job):
        """The wave's index in that job, None while it does not read"""
        data = self._read(job + JOB_WAVE, 4)
        return struct.unpack("<i", data)[0] if data else None

    def timer(self, job):
        """The wave's timer in that job"""
        data = self._read(job + JOB_TIMER, 4)
        return struct.unpack("<i", data)[0] if data else None

    def wave_running(self, watch_s=TIMER_WATCH_S):
        """A job with its timer moving: someone is playing it"""
        job = self.job()
        if not job:
            return False
        before = self.timer(job)
        time.sleep(watch_s)
        return self.job() == job and self.timer(job) != before

    def fps(self, watch_s=FPS_WATCH_S):
        """The game's frames a second, now"""
        before, started = self.frame() or 0, time.monotonic()
        time.sleep(watch_s)
        return ((self.frame() or 0) - before) / (time.monotonic() - started)

    def before_the_wave(self):
        """A job on its way to a wave: loading, or its countdown. Presses here are lost and Flexlion's cursor with them"""
        job = self.job()
        if not job:
            return False
        wave, timer = self.wave(job), self.timer(job)
        return wave == -1 or timer == WAVE_TIMER_FULL or (wave == 0 and timer == -1)


class Hands:
    """Presses on the replay port"""

    def __init__(self, address):
        host, port = address.rsplit(":", 1)
        self.socket = socket.create_connection((host, int(port)), timeout=3)
        self.socket.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)

    def line(self, buttons):
        self.socket.sendall((json.dumps({"mix": True, "buttons": list(buttons)}) + "\n").encode())

    def press(self, buttons, press_s=PRESS_S, release_s=RELEASE_S):
        self.line(buttons)
        time.sleep(press_s)
        self.line(())
        time.sleep(release_s)

    def presses(self, sequence):
        for buttons in sequence:
            self.press(buttons)


def jumped(before, now):
    """The job's memory says a new job came: a job where there was none, or at another address than the result room's"""
    return bool(now) and now != before


def wait_for_speed(game, watch_s, wait_s):
    """How many times longer than written this game's waits are, or raise GaveUp when it is too slow for presses to land"""
    deadline = time.monotonic() + wait_s
    while True:
        fps = game.fps(watch_s)
        if fps == 0 or fps >= SLOW_FPS:
            return 1.0
        if fps >= MIN_FPS:
            return FULL_FPS / fps
        if time.monotonic() >= deadline:
            raise GaveUp(f"the game runs at {fps:.0f} frames a second, too slow for presses to land: nothing pressed. Is something else busy on the GPU?")
        say(f"The game runs at {fps:.0f} frames a second: waiting for it to pick up, up to {deadline - time.monotonic():.0f} s more")


def to_the_shoal(game, hands, jump_wait_s, shoal_wait_s, poll_s):
    """With the Scene Jumper open on Coop, jump to the Shoal and come back to that line, or raise GaveUp"""
    say("To the Shoal first, where a job is solo")
    hands.presses(TO_SHOAL_LINE)
    hands.press(TAKE_LINE)
    deadline = time.monotonic() + jump_wait_s
    while not game.solo_from_here():
        if time.monotonic() >= deadline:
            raise GaveUp(f"no Shoal after {jump_wait_s:.0f} s: is Flexlion's cursor on Coop?")
        time.sleep(poll_s)
    time.sleep(shoal_wait_s)
    hands.presses(TO_COOP_LINE)


def wait_for_the_stage(game, job, stage_wait_s, poll_s):
    """Until the job's stage shows, or raise GaveUp: before that the menu takes no press, and no sign of it"""
    deadline = time.monotonic() + stage_wait_s
    while True:
        wave = game.wave(job)
        if wave is not None and wave >= 0:
            return
        if time.monotonic() >= deadline:
            raise GaveUp(f"the job's stage did not come in {stage_wait_s:.0f} s")
        time.sleep(poll_s)


def close_menu(hands, eyes, close_wait_s):
    """Press until the menu has gone by the picture; whether that was seen. Raises GaveUp if it stays."""
    if eyes is None:
        hands.presses(CLOSE_MENU)
        return False
    deadline = time.monotonic() + close_wait_s
    looked = False
    while True:
        shows = eyes.menu_open()
        if shows is None:
            # No picture: the presses at least, and the last line says it was not seen
            if not looked:
                hands.presses(CLOSE_MENU)
            return False
        looked = True
        if not shows and not eyes.menu_open():
            return True
        if time.monotonic() >= deadline:
            raise GaveUp(f"Flexlion's menu is still open after {close_wait_s:.0f} s: press L3 on the controller to close it")
        hands.press(CLOSE_ONE)


def checked_seed(game, seed, seed_wait_s, poll_s):
    """Wait for the job's live seed to read what was written, or raise GaveUp"""
    deadline = time.monotonic() + seed_wait_s
    live = game.live_seed()
    while live != seed:
        if time.monotonic() >= deadline:
            shown = show_seed(live) if live else "nothing readable"
            raise GaveUp(f"WRONG SEED: the job runs on {shown}, {show_seed(seed)} was written. Press New job again")
        time.sleep(poll_s)
        live = game.live_seed()


def read_back(game, choice, wait_s, poll_s):
    """What the job got, read from the game, for the last line; GaveUp when it is not what was asked for. Nothing asked for,
    it reads once and never stops the job's start."""
    hazard = choice.difficulty is not None and choice.difficulty >= 0
    # The copy of the game's selector holds at the lowest hazard only
    tides_expected = tides_of(choice.seed) if choice.seed is not None and not hazard else None
    tides_asked = any(wish is not None for wish in choice.tides)
    asked = tides_asked or choice.stage is not None or choice.weapon is not None or hazard
    deadline = time.monotonic() + (wait_s if asked else 0)
    parts = []
    try:
        while True:
            scene = game.scene_now()
            tides = game.wave_tides()
            weapon = game.players_weapon()
            stage_ok = choice.stage is None or (scene or "").endswith(choice.stage)
            tides_ok = tides is not None and (tides_expected is None or tides == tides_expected)
            weapon_ok = weapon not in (None, 0) and (choice.weapon is None or weapon == choice.weapon)
            level = game.level()
            level_ok = not hazard or level == choice.difficulty
            if (stage_ok and tides_ok and weapon_ok and level_ok) or time.monotonic() >= deadline:
                break
            time.sleep(poll_s)
    except (OSError, ValueError) as error:
        return f"; not read back ({error})"
    if not level_ok:
        raise GaveUp(f"WRONG HAZARD: the job's level is {level}, {choice.difficulty} was asked for")
    if not stage_ok:
        raise GaveUp(f"WRONG STAGE: the job runs on {scene}, {choice.stage} was asked for. Press New job again")
    if tides_asked and tides is not None and not fits(tides, choice.tides):
        raise GaveUp(f"WRONG TIDE: the job's waves are {show_tides(tides)}, {show_tides(choice.tides)} was asked for")
    if choice.weapon is not None and weapon not in (None, 0) and weapon != choice.weapon:
        raise GaveUp(f"WRONG WEAPON: the job's table has {weapon}, {choice.weapon} was asked for")
    parts.append(f"stage {(scene or '?').rsplit('/', 1)[-1]}")
    parts.append(f"weapon {weapon if weapon else 'not read'}")
    if tides is None:
        parts.append("tides not read")
    else:
        same = " (the seed's as modelled)" if tides_expected == tides else " (NOT the seed's as modelled)" if tides_expected else ""
        parts.append(f"tides {show_tides(tides)}{same}")
    if hazard or (level not in (None, 0)):
        events = game.wave_events()
        parts.append(f"difficulty {level}, quota {game.quota()}, events {', '.join(events) if events else 'not read'}")
    return "; read from the game: " + ", ".join(parts)


def new_job(game, hands, jump_wait_s=JUMP_WAIT_S, loaded_wait_s=LOADED_WAIT_S, after_dismiss_s=AFTER_DISMISS_S, poll_s=POLL_S, start_wait_s=START_WAIT_S, shoal_wait_s=SHOAL_WAIT_S, choice=None, seed_wait_s=SEED_WAIT_S, eyes=None, stage_wait_s=STAGE_WAIT_S, close_wait_s=CLOSE_WAIT_S, fps_watch_s=FPS_WATCH_S, fps_wait_s=FPS_WAIT_S):
    """Get to a solo job with the menu closed, on the choice if there is one, or raise GaveUp"""
    choice = choice or Choice()
    deadline = time.monotonic() + start_wait_s
    if game.starting():
        next_say = 0.0
        while game.starting():
            now = time.monotonic()
            if now >= deadline:
                raise GaveUp(f"the game did not start in {start_wait_s:.0f} s (frame {game.frame()} of {BOOT_FRAMES}): is something else busy on the GPU?")
            if now >= next_say:
                say(f"The game is starting: frame {game.frame() or 0} of {BOOT_FRAMES}, waiting up to {deadline - now:.0f} s more")
                next_say = now + START_SAY_EVERY_S
            time.sleep(poll_s)
    if game.wave_running():
        raise GaveUp("a wave is running, nothing pressed: finish the job first, or leave it by hand. After a wipe its timer runs on for about 25 s: try again then")
    if game.before_the_wave():
        raise GaveUp("this job's wave has not started yet, and a press now would lose Flexlion's cursor: nothing pressed. Play the job out, New job works once it has ended")
    pace = wait_for_speed(game, fps_watch_s, fps_wait_s)
    jump_wait_s, shoal_wait_s, stage_wait_s, close_wait_s = jump_wait_s * pace, shoal_wait_s * pace, stage_wait_s * pace, close_wait_s * pace
    booted = game.scene() == BOOT_SCENE
    for attempt in range(1, ATTEMPTS + 1):
        if booted:
            say("Just booted: opening the Scene Jumper")
            hands.presses(OPEN_JUMPER_AFTER_BOOT)
            booted = False
        else:
            say(f"From {game.scene_now() or 'the start'}: dismissing any dialog, closing any menu")
            hands.press(DISMISS)
            time.sleep(after_dismiss_s)
            hands.presses(CLOSE_MENU)
            hands.presses(OPEN_JUMPER)
        if not game.solo_from_here():
            to_the_shoal(game, hands, jump_wait_s, shoal_wait_s, poll_s)
        before = game.job()
        if choice:
            game.write_choice(choice)
            say(f"Scene Jumper to Coop, {choice.words()} written")
        else:
            say("Scene Jumper to Coop")
        hands.press(TAKE_LINE)
        deadline = time.monotonic() + jump_wait_s
        while time.monotonic() < deadline:
            job = game.job()
            if jumped(before, job):
                say("The job is loading")
                wait_for_the_stage(game, job, stage_wait_s, poll_s)
                time.sleep(loaded_wait_s)
                closed = close_menu(hands, eyes, close_wait_s)
                if choice.seed is not None:
                    checked_seed(game, choice.seed, seed_wait_s, poll_s)
                # The player's first moments must be clean: looked at again, once the seed is known
                closed = closed and close_menu(hands, eyes, close_wait_s)
                menu = "the menu closed" if closed else "the menu's closing NOT SEEN: if it shows, press L3"
                got = read_back(game, choice, READ_BACK_WAIT_S, poll_s)
                if choice.seed is not None:
                    say(f"In a job on {choice.words()}, the live seed as written, {menu}{got}")
                elif choice:
                    say(f"In a job, {choice.words()} written, the seed the game's own, {menu}{got}")
                else:
                    say(f"In a job, {menu}, the seed and weapons the game's own ({game.scene_now() or 'no scene yet'}){got}")
                return
            # The result room's job went: any job from here on is the new one
            if not job:
                before = 0
            time.sleep(poll_s)
        say(f"No job after {jump_wait_s:.0f} s (attempt {attempt} of {ATTEMPTS})")
    raise GaveUp("no job came: is the game at the Shoal, with Flexlion's cursor on Coop?")


def connect(path, wait_s=START_WAIT_S, poll_s=POLL_S):
    """The emulator's memory socket, which a console just started opens after some seconds"""
    deadline = time.monotonic() + wait_s
    while True:
        try:
            return guest_mem.GuestMemory(path)
        except OSError:
            if time.monotonic() >= deadline:
                raise
            time.sleep(poll_s)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--mem", required=True, help="the emulator's memory socket")
    parser.add_argument("--replay", required=True, help="the replay port, HOST:PORT")
    parser.add_argument("--wait-s", type=float, default=START_WAIT_S, help="how long a console just started gets")
    weapon = parser.add_mutually_exclusive_group()
    weapon.add_argument("--weapon", type=int, help="the weapon's id on every wave, 20040 for the Splattershot")
    weapon.add_argument("--game-weapon", action="store_true", help="the weapons the game draws, a weapon pinned before let go")
    parser.add_argument("--difficulty", type=int, help="the job's Difficulty, percent x 5, 0 to 1665; -1 is the game's default")
    parser.add_argument("--stage", help="the stage's scene, Cop_Temple, written into Flexlion's Coop line")
    parser.add_argument("--tide", type=read_tides, help="each wave's water, any,low,normal,high,any: the seed is searched for it")
    seed = parser.add_mutually_exclusive_group()
    seed.add_argument("--random-seed", action="store_true", help="a fresh random seed for this job")
    seed.add_argument("--seed", type=read_seed, help="this seed, as the last line of a job says it")
    parser.add_argument("--frames", help="a frame socket of its own to listen on, to see the menu close")
    args = parser.parse_args()
    wishes = args.tide or [None] * WAVES
    seed = args.seed
    try:
        if seed is None and (args.random_seed or args.tide):
            seed = seed_for(wishes)
        if args.tide and args.difficulty is not None and args.difficulty >= 0:
            raise GaveUp("tides can be asked for at the lowest hazard only: no job started")
        if args.seed is not None and not fits(tides_of(seed), wishes):
            raise GaveUp(f"that seed's waves are {show_tides(tides_of(seed))}, not {show_tides(wishes)}: no job started")
        choice = Choice(args.weapon, seed, args.stage, wishes, args.game_weapon, args.difficulty)
        eyes = Eyes(args.frames) if args.frames else None
        game = Game(connect(args.mem, args.wait_s))
        new_job(game, Hands(args.replay), start_wait_s=args.wait_s, choice=choice, eyes=eyes)
    except GaveUp as reason:
        print(reason, file=sys.stderr, flush=True)
        return 1
    except OSError as error:
        print(f"Cannot reach the console: {error}", file=sys.stderr, flush=True)
        return 1
    except ValueError as error:
        print(f"The console refused a request: {error}", file=sys.stderr, flush=True)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
