#!/usr/bin/env python3
"""new_job.py against a stand-in game and replay port: python3 -I tools/emulator/test_new_job.py"""
import base64
import contextlib
import importlib.util
import io
import json
import os
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import unittest

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("new_job", os.path.join(HERE, "new_job.py"))
new_job = importlib.util.module_from_spec(spec)
spec.loader.exec_module(new_job)

JOB_AT = 0x20000000
SCENE_AT = 0x30000000
NAME_AT = 0x30001000
SCENES_AT = 0x40000000
PATH_AT = 0x40001000
SETTING_HOLDER_AT = 0x50000000
SETTING_SCENES_AT = 0x50001000
SETTING_CONTEXT_AT = 0x50002000
SETTING_FIRST_AT = 0x60000000
LIVE_AT = 0x70000000
SEED_NOBODY_CHOSE = [1, 0, 0, 0]
MODERATOR_HOLDER_AT = 0x71000000
MODERATOR_AT = 0x71001000
WEAPON_ROWS_ARRAY_AT = 0x71002000
WEAPON_ROW_AT = 0x71003000
WEAPON_CELLS_AT = 0x71004000
WEAPON_CELL_AT = 0x71005000
FLEX_BASE = 0x72000000
FLEX_MENUS_AT = 0x72F00000
FLEX_LINE_AT = 0x72F01000
FLEX_POINTERS_AT = 0x72F02000
FLEX_NAMES_AT = 0x72F03000
FLEX_SCENES = [b"Cop_Shakeup", b"Cop_Temple"]
# The stand-in's tables come with its job: no need to wait for them
new_job.READ_BACK_WAIT_S = 0.02


class Stand:
    """A game as the script sees it: memory, and what presses do to it"""

    def __init__(self, job=0, timer=0, running=False, name=b"Lobby", now=b"Scene/LobbyLocal"):
        self.job, self.timer, self.running, self.name, self.now = job, timer, running, name, now
        self.base = new_job.BASE
        self.frame = 100000
        self.presses = []
        self.frame_of_first_press = None
        # After the Scene Jumper's second L: when the job's memory comes, in reads
        self.jump_after = 2
        self.jumps = True
        self._since_jump = None
        # The next scene's job setting, rebuilt on a change of scene: what was written, by address
        self.setting = SETTING_FIRST_AT
        self.written = {}
        self.writes = []
        self.refuses = None
        # Whether a job takes what its setting holds, and when its seed comes after the job's memory, in reads
        self.wave_index = -1
        self.stage_after = 1
        self.seed_taken = True
        self.seed_after = 1
        self.live_seed = list(SEED_NOBODY_CHOSE)
        # The job's tables, read back; None until a test has them
        self.tides = None
        self.weapon_cell = None
        self.job_now = None
        self._job_seed = None
        self._seed_in = None

    def memory(self, address, length):
        if address == new_job.BASE + new_job.JOB:
            return struct.pack("<Q", self.job)
        if address == new_job.BASE + new_job.SCENE_HOLDER:
            return struct.pack("<Q", SCENE_AT)
        if address == SCENE_AT + new_job.SCENE_NAME_AT:
            return struct.pack("<Q", NAME_AT)
        if address == NAME_AT:
            return self.name.ljust(length, b"\0")
        if address == new_job.BASE + new_job.SCENES:
            return struct.pack("<Q", SCENES_AT)
        if address == SCENES_AT + new_job.SCENE_NOW_AT:
            return struct.pack("<Q", PATH_AT)
        if address == PATH_AT:
            return self.now.ljust(length, b"\0")
        if address == new_job.BASE + new_job.SETTING_HOLDER:
            return struct.pack("<Q", SETTING_HOLDER_AT)
        if address == SETTING_HOLDER_AT:
            return struct.pack("<Q", SETTING_SCENES_AT)
        if address == SETTING_SCENES_AT + new_job.SETTING_NEXT:
            return struct.pack("<Q", SETTING_CONTEXT_AT)
        if address == SETTING_CONTEXT_AT + new_job.SETTING_AT:
            return struct.pack("<Q", self.setting)
        if address == new_job.BASE + new_job.LIVE_SEED:
            return struct.pack("<Q", LIVE_AT)
        if address == new_job.BASE + new_job.MODERATOR:
            return struct.pack("<Q", MODERATOR_HOLDER_AT)
        if address == MODERATOR_HOLDER_AT:
            return struct.pack("<Q", MODERATOR_AT)
        if address == MODERATOR_AT + new_job.WAVES_AT and self.tides is not None:
            rows = bytearray(new_job.WAVES * new_job.WAVE_ROW)
            for wave, tide in enumerate(self.tides):
                struct.pack_into("<i", rows, wave * new_job.WAVE_ROW + new_job.WAVE_TIDE, tide)
            return bytes(rows)
        if address == LIVE_AT + new_job.WEAPON_ROWS_AT and self.weapon_cell is not None:
            return struct.pack("<Q", WEAPON_ROWS_ARRAY_AT)
        if address == WEAPON_ROWS_ARRAY_AT:
            return struct.pack("<Q", WEAPON_ROW_AT)
        if address == WEAPON_ROW_AT + 8:
            return struct.pack("<Q", WEAPON_CELLS_AT)
        if address == WEAPON_CELLS_AT:
            return struct.pack("<Q", WEAPON_CELL_AT)
        if address == WEAPON_CELL_AT:
            return struct.pack("<I", self.weapon_cell)
        if address == FLEX_BASE + new_job.FLEX_MENUS:
            return struct.pack("<Q", FLEX_MENUS_AT)
        if address == FLEX_MENUS_AT + new_job.FLEX_COOP_LINE:
            return struct.pack("<Q", FLEX_LINE_AT)
        if address == FLEX_LINE_AT:
            return struct.pack("<Q", FLEX_BASE + new_job.FLEX_COOP_VTABLE)
        if address == FLEX_LINE_AT + new_job.FLEX_SCENES:
            return struct.pack("<Q", FLEX_POINTERS_AT)
        if address == FLEX_LINE_AT + new_job.FLEX_SCENES + 8:
            return struct.pack("<Q", FLEX_POINTERS_AT + 8 * len(FLEX_SCENES))
        if address == FLEX_POINTERS_AT:
            return b"".join(struct.pack("<Q", FLEX_NAMES_AT + i * 64) for i in range(len(FLEX_SCENES)))
        for i, name in enumerate(FLEX_SCENES):
            if address == FLEX_NAMES_AT + i * 64:
                return name.ljust(length, b"\0")
        if address == LIVE_AT + new_job.LIVE_SEED_AT:
            if self._seed_in is not None:
                self._seed_in -= 1
                if self._seed_in <= 0:
                    self.live_seed = self._job_seed
                    self._seed_in = None
            return struct.pack("<4I", *self.live_seed)
        if self.job and address == self.job + new_job.JOB_WAVE:
            self.stage_after -= 1
            if self.stage_after <= 0:
                self.wave_index = 0
            return struct.pack("<i", self.wave_index)
        if self.job and address == self.job + new_job.JOB_TIMER:
            if self.running:
                self.timer -= 1
            return struct.pack("<i", self.timer)
        return None

    def read_job(self):
        if self._since_jump is not None:
            self._since_jump += 1
            if self._since_jump >= self.jump_after:
                self.job = JOB_AT + 0x1000
                self.name = b"CoopFromSceneJumper"
                self._since_jump = None
                self.start_the_job()
        return self.job

    def start_the_job(self):
        """A job reads the setting that was the next scene's, which then goes"""
        words = self.written.get(self.setting + new_job.X_SEED)
        self._job_seed = list(struct.unpack("<4I", words)) if words and self.seed_taken else list(SEED_NOBODY_CHOSE)
        self._seed_in = self.seed_after
        if self.job_now is not None:
            self.now = self.job_now
        self.change_scene()

    def change_scene(self):
        self.setting += 0x1000

    def weapons_of(self, setting):
        return [self.written.get(setting + new_job.X_WEAPONS + i * new_job.WEAPON_ENTRY + new_job.WEAPON_ID_AT) for i in range(new_job.WEAPON_RING)]

    def write(self, ranges):
        if self.refuses:
            raise ValueError(self.refuses)
        self.writes.append((len(pressed(self)), self.setting))
        self.written.update((address, data) for address, data in ranges)

    def line(self, buttons):
        if self.frame_of_first_press is None:
            self.frame_of_first_press = self.frame
        self.presses.append(tuple(buttons))
        pressed = [press for press in self.presses if press]
        if not self.jumps or not buttons or pressed[-1] != ("l",):
            return
        before = pressed[:-1]
        if before[-6:] == list(new_job.TO_SHOAL_LINE):
            self.now = b"Scene/LobbyLocal"
            self.change_scene()
        elif before[-2:] == list(new_job.OPEN_JUMPER) or before[-7:] == list(new_job.OPEN_JUMPER_AFTER_BOOT) or before[-6:] == list(new_job.TO_COOP_LINE):
            self._since_jump = 0


class StandMemory:
    """GuestMemory's calls over a Stand"""

    def __init__(self, stand):
        self.stand = stand

    def info(self):
        return {"modules": [{"name": "main", "base": self.stand.base}, {"name": "sdk", "base": FLEX_BASE}]}

    def read(self, ranges):
        ((address, length),) = ranges
        if address == new_job.BASE + new_job.JOB:
            self.stand.read_job()
        self.stand.frame += 1
        return {"bytes": [self.stand.memory(address, length)], "f": self.stand.frame}

    def write(self, ranges):
        self.stand.write(ranges)


class StandHands(new_job.Hands):
    """Hands without the socket or the pauses"""

    def __init__(self, stand):
        self.stand = stand

    def line(self, buttons):
        self.stand.line(buttons)

    def press(self, buttons, press_s=0, release_s=0):
        super().press(buttons, press_s, release_s)


def run(stand, jump_wait_s=0.05, start_wait_s=5, shoal_wait_s=0, choice=None, seed_wait_s=1, eyes=None, stage_wait_s=1, close_wait_s=0.05, fps_watch_s=0.001, fps_wait_s=0):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        new_job.new_job(
            new_job.Game(StandMemory(stand)),
            StandHands(stand),
            jump_wait_s=jump_wait_s,
            loaded_wait_s=0,
            after_dismiss_s=0,
            poll_s=0.001,
            start_wait_s=start_wait_s,
            shoal_wait_s=shoal_wait_s,
            choice=choice,
            seed_wait_s=seed_wait_s,
            eyes=eyes,
            fps_watch_s=fps_watch_s,
            fps_wait_s=fps_wait_s,
            stage_wait_s=stage_wait_s,
            close_wait_s=close_wait_s,
        )
    return out.getvalue()


def pressed(stand):
    """The presses, without the releases between them"""
    return [press for press in stand.presses if press]


GOES_IN = [("a",), ("l_stick",), ("l_stick",), ("r", "l"), ("l",), ("l",), ("l_stick",), ("l_stick",)]
CLOSES = [("l_stick",), ("l_stick",)]
BY_THE_SHOAL = [*new_job.TO_SHOAL_LINE, ("l",), *new_job.TO_COOP_LINE, ("l",)]
GOES_IN_FROM_A_BOOT = [*new_job.OPEN_JUMPER_AFTER_BOOT, *BY_THE_SHOAL, *CLOSES]
GOES_IN_BY_THE_SHOAL = [("a",), *CLOSES, *new_job.OPEN_JUMPER, *BY_THE_SHOAL, *CLOSES]


class Routes(unittest.TestCase):
    def test_from_the_shoal(self):
        stand = Stand()
        said = run(stand)
        self.assertEqual(pressed(stand), GOES_IN)
        self.assertTrue(stand.job)
        self.assertIn("From Scene/LobbyLocal", said)
        self.assertIn("In a job", said)

    def test_from_a_boot_the_cursor_is_walked_to_the_shoal_and_coop(self):
        stand = Stand(name=b"Boot", now=b"Scene/PlayerMake")
        said = run(stand)
        self.assertEqual(pressed(stand), GOES_IN_FROM_A_BOOT)
        self.assertTrue(stand.job)
        self.assertIn("Just booted", said)
        self.assertIn("To the Shoal", said)

    def test_a_boot_into_the_shoal_goes_straight_to_coop(self):
        stand = Stand(name=b"Boot", now=b"Scene/LobbyLocal")
        said = run(stand)
        self.assertEqual(pressed(stand), [*new_job.OPEN_JUMPER_AFTER_BOOT, ("l",), *CLOSES])
        self.assertNotIn("To the Shoal", said)

    def test_from_the_plaza_it_goes_by_the_shoal(self):
        stand = Stand(name=b"LobbyCoop", now=b"Scene/Plaza")
        said = run(stand)
        self.assertEqual(pressed(stand), GOES_IN_BY_THE_SHOAL)
        self.assertIn("To the Shoal", said)
        self.assertTrue(stand.job)

    def test_no_shoal_is_given_up_on_before_any_jump_to_coop(self):
        stand = Stand(name=b"LobbyCoop", now=b"Scene/Plaza")
        stand.jumps = False
        with self.assertRaisesRegex(new_job.GaveUp, "no Shoal"):
            run(stand, jump_wait_s=0.01)
        self.assertEqual(pressed(stand)[-1], ("l",))
        self.assertEqual(pressed(stand).count(("up",)), 0)

    def test_a_game_booting_gets_its_time_before_any_press(self):
        stand = Stand(name=b"Boot", now=b"Scene/PlayerMake")
        stand.frame = new_job.BOOT_FRAMES - 50
        said = run(stand)
        self.assertIn("starting", said)
        self.assertGreaterEqual(stand.frame_of_first_press, new_job.BOOT_FRAMES)
        self.assertEqual(pressed(stand), GOES_IN_FROM_A_BOOT)

    def test_a_game_that_does_not_start_is_given_up_on(self):
        stand = Stand(name=b"Boot")
        stand.frame = -10**9
        with self.assertRaisesRegex(new_job.GaveUp, "did not start"):
            run(stand, start_wait_s=0.01)
        self.assertEqual(stand.presses, [])

    def test_a_scene_name_still_empty_is_a_game_starting(self):
        stand = Stand(name=b"")
        with self.assertRaisesRegex(new_job.GaveUp, "did not start"):
            run(stand, start_wait_s=0.01)
        self.assertEqual(stand.presses, [])

    def test_a_second_try_after_a_boot_goes_from_where_the_first_left_the_cursor(self):
        stand = Stand(name=b"Boot")
        stand.jumps = False
        with self.assertRaises(new_job.GaveUp):
            run(stand, jump_wait_s=0.01)
        self.assertEqual(pressed(stand), [*new_job.OPEN_JUMPER_AFTER_BOOT, ("l",), ("a",), *CLOSES, *new_job.OPEN_JUMPER, ("l",)])

    def test_every_press_is_released(self):
        stand = Stand()
        run(stand)
        self.assertEqual(stand.presses[1], ())
        self.assertEqual(stand.presses[-1], ())
        self.assertEqual(len(stand.presses), 2 * len(GOES_IN))

    def test_from_the_result_room_it_goes_by_the_shoal_and_the_old_jobs_memory_is_no_new_job(self):
        # The result room still has its job, its timer stopped; a job from there would be solo only once
        stand = Stand(job=JOB_AT, timer=0, now=b"Scene/Cop_Shakeup")
        run(stand)
        self.assertEqual(stand.job, JOB_AT + 0x1000)
        self.assertEqual(pressed(stand), GOES_IN_BY_THE_SHOAL)

    def test_a_job_at_the_same_address_counts_once_the_old_one_went(self):
        self.assertTrue(new_job.jumped(0, JOB_AT))
        self.assertFalse(new_job.jumped(JOB_AT, JOB_AT))
        self.assertFalse(new_job.jumped(JOB_AT, 0))
        self.assertTrue(new_job.jumped(JOB_AT, JOB_AT + 8))

    def test_a_running_wave_is_left_alone(self):
        stand = Stand(job=JOB_AT, timer=5000, running=True)
        with self.assertRaisesRegex(new_job.GaveUp, "wave is running"):
            run(stand)
        self.assertEqual(stand.presses, [])

    def test_a_job_before_its_wave_is_left_alone(self):
        stand = Stand(job=JOB_AT, timer=new_job.WAVE_TIMER_FULL, now=b"Scene/Cop_Shakeup")
        with self.assertRaisesRegex(new_job.GaveUp, "has not started yet"):
            run(stand)
        self.assertEqual(stand.presses, [])

    def test_a_game_too_slow_is_not_pressed(self):
        # The stand-in gains one frame a read: over 0.2 s that is 5 a second
        stand = Stand()
        with self.assertRaisesRegex(new_job.GaveUp, "too slow"):
            run(stand, fps_watch_s=0.2)
        self.assertEqual(stand.presses, [])

    def test_another_build_is_refused_before_any_press(self):
        stand = Stand()
        stand.base = 0x1000
        with self.assertRaisesRegex(new_job.GaveUp, "another build"):
            run(stand)
        self.assertEqual(stand.presses, [])

    def test_it_tries_again_then_gives_up(self):
        stand = Stand()
        stand.jumps = False
        out = io.StringIO()
        with self.assertRaisesRegex(new_job.GaveUp, "no job came"), contextlib.redirect_stdout(out):
            new_job.new_job(
                new_job.Game(StandMemory(stand)),
                StandHands(stand),
                jump_wait_s=0.02,
                fps_watch_s=0.001,
                fps_wait_s=0,
                loaded_wait_s=0,
                after_dismiss_s=0,
                poll_s=0.001,
            )
        self.assertEqual(out.getvalue().count("No job after"), new_job.ATTEMPTS)
        self.assertEqual(pressed(stand).count(("r", "l")), new_job.ATTEMPTS)
        # The menu left open by a first try is closed before the second
        second = pressed(stand)[6:]
        self.assertEqual(second[:3], [("a",), ("l_stick",), ("l_stick",)])


SEED = [0x11111111, 0x22222222, 0x33333333, 0x44444444]
CHOICE = new_job.Choice(20040, SEED)


class Asked(unittest.TestCase):
    """The stage, the tides and the game's weapon, and what the job got"""

    def in_a_job(self, choice, **stand_fields):
        stand = Stand()
        for name, value in stand_fields.items():
            setattr(stand, name, value)
        return stand, run(stand, choice=choice).strip().splitlines()[-1]

    def test_the_game_s_selector_for_a_seed_seen_live(self):
        self.assertEqual(new_job.tides_of(SEED_NOBODY_CHOSE), [1, 1, 1, 1, 1])
        self.assertEqual(new_job.tides_of([0x1ABEF0A4, 0xB3F3CA06, 0xCC9A6261, 0x3D9A4D62]), [2, 1, 0, 0, 0])
        self.assertEqual(new_job.tides_of([0xDBB54F6B, 0x95E5EFF3, 0xA18ED0DE, 0x25D978E7]), [1, 2, 0, 1, 1])

    def test_a_seed_is_searched_for_the_tides_asked(self):
        wishes = [2, None, 0, None, 1]
        self.assertTrue(new_job.fits(new_job.tides_of(new_job.seed_for(wishes)), wishes))
        self.assertEqual(new_job.read_tides("any,low,normal,high,any"), [None, 0, 1, 2, None])
        with self.assertRaises(Exception):
            new_job.read_tides("low,low")

    def test_the_stage_is_written_into_the_coop_line(self):
        stand, last = self.in_a_job(new_job.Choice(stage="Cop_Temple"), job_now=b"Scene/Cop_Temple")
        self.assertEqual(stand.written[FLEX_LINE_AT + new_job.FLEX_MAP], struct.pack("<i", 1))

    def test_a_stage_flexlion_has_not_stops_before_the_jump(self):
        stand = Stand()
        with self.assertRaisesRegex(new_job.GaveUp, "no Cop_Nowhere"), contextlib.redirect_stdout(io.StringIO()):
            run(stand, choice=new_job.Choice(stage="Cop_Nowhere"))
        self.assertEqual(stand.job, 0)
        self.assertEqual(stand.writes, [])

    def test_the_last_line_says_what_the_job_got(self):
        seed = list(SEED)
        tides = new_job.tides_of(seed)
        stand, last = self.in_a_job(new_job.Choice(20040, seed), tides=tides, weapon_cell=0x10000 | 20040)
        self.assertIn("weapon 20040", last.split("read from the game")[1])
        self.assertIn(new_job.show_tides(tides) + " (the seed's as modelled)", last)

    def test_another_weapon_in_the_job_stops_it(self):
        with self.assertRaisesRegex(new_job.GaveUp, "WRONG WEAPON"):
            self.in_a_job(new_job.Choice(20040, list(SEED)), weapon_cell=20010)

    def test_other_tides_than_asked_stop_it(self):
        seed = list(SEED)
        wishes = new_job.tides_of(seed)
        other = [(tide + 1) % 3 for tide in wishes]
        with self.assertRaisesRegex(new_job.GaveUp, "WRONG TIDE"):
            self.in_a_job(new_job.Choice(20040, seed, tides=wishes), tides=other)

    def test_other_tides_than_modelled_only_say_so(self):
        seed = list(SEED)
        other = [(tide + 1) % 3 for tide in new_job.tides_of(seed)]
        stand, last = self.in_a_job(new_job.Choice(20040, seed), tides=other)
        self.assertIn("NOT the seed's as modelled", last)

    def test_the_game_s_own_weapon_empties_the_ring(self):
        stand, last = self.in_a_job(new_job.Choice(game_weapon=True))
        self.assertEqual(stand.written[stand.writes[0][1] + new_job.X_RING_COUNT], struct.pack("<i", 0))
        self.assertIn("the game's weapon", last)

    def test_nothing_read_back_never_stops_a_job(self):
        stand, last = self.in_a_job(new_job.Choice(20040, list(SEED)))
        self.assertIn("weapon not read, tides not read", last)


class Chosen(unittest.TestCase):
    """The seed and the weapon"""

    def test_written_into_the_setting_as_rl_writes_them(self):
        stand = Stand()
        run(stand, choice=CHOICE)
        setting = SETTING_FIRST_AT
        self.assertEqual(struct.unpack("<4I", stand.written[setting + 0x2E0]), tuple(SEED))
        self.assertEqual(stand.weapons_of(setting), [struct.pack("<i", 20040)] * 4)
        self.assertEqual(stand.written[setting + 0xC0 + 3 * 0x78 + 0x70], struct.pack("<i", 20040))
        self.assertEqual(stand.written[setting + 0xB4], struct.pack("<i", 0))
        self.assertEqual(stand.written[setting + 0xB8], struct.pack("<i", 4))

    def test_the_write_is_just_before_the_press_that_jumps(self):
        stand = Stand()
        run(stand, choice=CHOICE)
        (presses, _), = stand.writes
        self.assertEqual(pressed(stand)[presses:], [("l",), *CLOSES])

    def test_by_the_shoal_it_goes_into_the_setting_as_it_is_there_not_the_one_before(self):
        stand = Stand(name=b"LobbyCoop", now=b"Scene/Plaza")
        said = run(stand, choice=CHOICE)
        ((presses, setting),) = stand.writes
        self.assertEqual(setting, SETTING_FIRST_AT + 0x1000)
        self.assertEqual(pressed(stand)[presses:], [("l",), *CLOSES])
        self.assertIn("as written", said)

    def test_a_refused_write_presses_nothing_more_and_starts_no_job(self):
        stand = Stand()
        stand.refuses = "writes are off"
        with self.assertRaisesRegex(new_job.GaveUp, "refused.*writes are off.*mem-write"):
            run(stand, choice=CHOICE)
        self.assertEqual(stand.job, 0)
        self.assertEqual(pressed(stand), GOES_IN[:-3])

    def test_no_setting_to_write_starts_no_job(self):
        stand = Stand()
        stand.setting = 0
        with self.assertRaisesRegex(new_job.GaveUp, "no next scene's job setting"):
            run(stand, choice=CHOICE)
        self.assertEqual(stand.job, 0)

    def test_the_last_line_says_the_live_seed_is_the_one_written(self):
        stand = Stand()
        stand.seed_after = 5
        said = run(stand, choice=CHOICE)
        self.assertEqual(stand.live_seed, SEED)
        last = said.strip().splitlines()[-1]
        self.assertIn("11111111-22222222-33333333-44444444", last)
        self.assertIn("20040", last)
        self.assertIn("as written", last)

    def test_a_job_on_another_seed_is_said_loudly(self):
        stand = Stand()
        stand.seed_taken = False
        with self.assertRaisesRegex(new_job.GaveUp, "WRONG SEED.*00000001-00000000-00000000-00000000.*11111111"):
            run(stand, choice=CHOICE, seed_wait_s=0.01)

    def test_an_old_jobs_seed_is_waited_past(self):
        stand = Stand(job=JOB_AT, timer=0)
        stand.live_seed = [9, 9, 9, 9]
        stand.seed_after = 3
        self.assertIn("as written", run(stand, choice=CHOICE))

    def test_a_second_try_writes_again_into_the_setting_as_it_is(self):
        stand = Stand()
        stand.jumps = False
        with self.assertRaises(new_job.GaveUp):
            run(stand, jump_wait_s=0.01, choice=CHOICE)
        self.assertEqual(len(stand.writes), new_job.ATTEMPTS)

    def test_without_a_choice_it_writes_nothing_and_says_the_seed_is_the_games(self):
        stand = Stand()
        said = run(stand)
        self.assertEqual(stand.writes, [])
        self.assertIn("the game's own", said.strip().splitlines()[-1])

    def test_a_weapon_alone_says_the_seed_is_the_games(self):
        stand = Stand()
        said = run(stand, choice=new_job.Choice(20040))
        self.assertNotIn(SETTING_FIRST_AT + 0x2E0, stand.written)
        self.assertEqual(stand.weapons_of(SETTING_FIRST_AT), [struct.pack("<i", 20040)] * 4)
        self.assertIn("the seed the game's own", said.strip().splitlines()[-1])

    def test_random_seeds_differ_and_have_no_zero_word(self):
        seeds = [new_job.random_seed() for _ in range(20)]
        self.assertEqual(len({tuple(seed) for seed in seeds}), 20)
        self.assertTrue(all(all(0 < word < 2**32 for word in seed) for seed in seeds))


class StandEyes:
    """A menu that goes after some presses of the left stick, and only once the stage shows"""

    def __init__(self, stand, presses=2):
        self.stand, self.left = stand, presses
        self.counted = None
        self.looks = 0

    def menu_open(self):
        self.looks += 1
        if self.counted is None:
            self.counted = len(pressed(self.stand))
        taken = pressed(self.stand)[self.counted :].count(("l_stick",))
        return taken < self.left


class NoPicture:
    def menu_open(self):
        return None


def frame_with_band(line=None):
    """A dark 1080p picture, with a light line in the menu's first column if asked"""
    pixels = bytearray(b"\x20\x20\x20\xff" * (new_job.FRAME_WIDTH * new_job.FRAME_HEIGHT))
    if line is not None:
        for row in range(new_job.BAND_ROWS[0] + new_job.LINE_STEP * line, new_job.BAND_ROWS[1] + new_job.LINE_STEP * line):
            for x in range(*new_job.BAND_X):
                at = (row * new_job.FRAME_WIDTH + x) * new_job.BYTES_PER_PIXEL
                pixels[at : at + 3] = b"\xf0\xf0\xf0"
    return pixels


class Closing(unittest.TestCase):
    """The menu takes no press until the job's stage shows, so its closing is waited for and looked at"""

    def test_the_closing_presses_wait_for_the_stage(self):
        stand = Stand()
        stand.stage_after = 4
        presses_when_loading = []
        original = stand.memory

        def memory(address, length):
            if stand.job and address == stand.job + new_job.JOB_WAVE and stand.wave_index < 0:
                presses_when_loading.append(pressed(stand).count(("l_stick",)))
            return original(address, length)

        stand.memory = memory
        run(stand)
        # The two before the jump, none more until the stage
        self.assertTrue(presses_when_loading)
        self.assertEqual(set(presses_when_loading), {2})
        self.assertEqual(pressed(stand)[-2:], [("l_stick",), ("l_stick",)])

    def test_a_stage_that_does_not_come_is_given_up_on_without_a_press(self):
        stand = Stand()
        stand.stage_after = 10**9
        with self.assertRaisesRegex(new_job.GaveUp, "stage did not come"):
            run(stand, stage_wait_s=0.01)
        self.assertEqual(pressed(stand)[-1], ("l",))

    def test_it_presses_until_the_picture_says_the_menu_has_gone(self):
        stand = Stand()
        eyes = StandEyes(stand, presses=3)
        said = run(stand, eyes=eyes, close_wait_s=5)
        self.assertEqual(pressed(stand)[-3:], [("l_stick",)] * 3)
        self.assertIn("the menu closed", said.strip().splitlines()[-1])

    def test_a_menu_already_closed_gets_no_press(self):
        stand = Stand()
        said = run(stand, eyes=StandEyes(stand, presses=0), close_wait_s=5)
        self.assertEqual(pressed(stand)[-1], ("l",))
        self.assertIn("the menu closed", said.strip().splitlines()[-1])

    def test_a_menu_that_stays_is_said(self):
        stand = Stand()
        with self.assertRaisesRegex(new_job.GaveUp, "still open.*L3"):
            run(stand, eyes=StandEyes(stand, presses=10**6), close_wait_s=0.01)

    def test_no_picture_presses_blindly_and_says_it_was_not_seen(self):
        stand = Stand()
        said = run(stand, eyes=NoPicture())
        self.assertEqual(pressed(stand)[-2:], [("l_stick",), ("l_stick",)])
        self.assertIn("NOT SEEN", said.strip().splitlines()[-1])
        self.assertNotIn("the menu closed", said.strip().splitlines()[-1])

    def test_no_eyes_says_it_was_not_seen(self):
        self.assertIn("NOT SEEN", run(Stand()).strip().splitlines()[-1])

    def test_a_frame_shows_the_menu_by_its_band(self):
        self.assertTrue(new_job.menu_shows(frame_with_band(3)))
        self.assertTrue(new_job.menu_shows(frame_with_band(0)))
        self.assertFalse(new_job.menu_shows(frame_with_band()))
        self.assertFalse(new_job.menu_shows(bytearray(b"\xf0\xf0\xf0\xff" * (new_job.FRAME_WIDTH * new_job.FRAME_HEIGHT))))

    def test_eyes_read_frames_from_a_socket_the_emulator_connects_to(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "frames.sock")
            eyes = new_job.Eyes(path)
            header = new_job.FRAME_HEADER
            open_frame, closed_frame = frame_with_band(2), frame_with_band()

            def emulator():
                client = socket.socket(socket.AF_UNIX)
                client.connect(path)
                with contextlib.suppress(OSError):
                    for number in range(100, 130):
                        client.sendall(header.pack(new_job.FRAME_MAGIC, b"BGRA", new_job.FRAME_WIDTH, new_job.FRAME_HEIGHT, number, 0))
                        client.sendall(open_frame if number < 105 else closed_frame)
                client.close()

            threading.Thread(target=emulator, daemon=True).start()
            self.assertTrue(eyes.menu_open())
            self.assertFalse(eyes.menu_open())
            # Then the emulator goes: no picture, not a crash
            while eyes.menu_open() is not None:
                pass

    def test_a_seed_reads_back_as_a_job_said_it(self):
        words = new_job.random_seed()
        self.assertEqual(new_job.read_seed(new_job.show_seed(words)), words)


class Sockets(unittest.TestCase):
    """The whole script: its memory socket as the emulator's, its lines as the proxy reads them"""

    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.mem = os.path.join(self.folder.name, "mem.sock")
        self.stand = Stand()
        server = socket.socket(socket.AF_UNIX)
        server.bind(self.mem)
        server.listen(1)
        self.addCleanup(server.close)
        threading.Thread(target=self.serve_memory, args=(server,), daemon=True).start()
        self.replay = socket.create_server(("127.0.0.1", 0))
        self.addCleanup(self.replay.close)
        self.lines = []
        threading.Thread(target=self.serve_replay, daemon=True).start()

    def serve_memory(self, server):
        memory = StandMemory(self.stand)
        with contextlib.suppress(OSError):
            connection, _ = server.accept()
            with connection, connection.makefile("rwb") as stream:
                for line in stream:
                    request = json.loads(line)
                    if request["op"] == "info":
                        answer = memory.info()
                    elif request["op"] == "write":
                        if self.stand.refuses:
                            answer = {"error": self.stand.refuses}
                        else:
                            ranges = [[address, base64.b64decode(data)] for address, data in request["ranges"]]
                            memory.write(ranges)
                            answer = {"written": [True] * len(ranges), "refused": [None] * len(ranges)}
                    else:
                        answer = {"data": [None if data is None else base64.b64encode(data).decode() for data in memory.read(request["ranges"])["bytes"]]}
                    stream.write(json.dumps(answer).encode() + b"\n")
                    stream.flush()

    def serve_replay(self):
        with contextlib.suppress(OSError):
            connection, _ = self.replay.accept()
            with connection, connection.makefile("r") as stream:
                for line in stream:
                    action = json.loads(line)
                    self.lines.append(action)
                    self.stand.line(action["buttons"])

    def script(self, *args):
        env = {key: value for key, value in os.environ.items() if key != "PYTHONPATH"}
        return subprocess.run(
            [sys.executable, "-I", os.path.join(HERE, "new_job.py"), *args],
            capture_output=True,
            text=True,
            timeout=60,
            env=env,
        )

    def test_it_runs_end_to_end(self):
        # Its real pauses: only the job's load is shortened by the stand's quick jump
        port = self.replay.getsockname()[1]
        started = time.monotonic()
        done = self.script("--mem", self.mem, "--replay", f"127.0.0.1:{port}")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("In a job", done.stdout)
        self.assertLess(time.monotonic() - started, 30)
        self.assertEqual([tuple(line["buttons"]) for line in self.lines if line["buttons"]], GOES_IN)
        self.assertTrue(all(line["mix"] for line in self.lines))

    def test_it_chooses_end_to_end(self):
        port = self.replay.getsockname()[1]
        done = self.script("--mem", self.mem, "--replay", f"127.0.0.1:{port}", "--weapon", "20040", "--random-seed")
        self.assertEqual(done.returncode, 0, done.stderr)
        last = done.stdout.strip().splitlines()[-1]
        self.assertIn("as written", last)
        self.assertIn(new_job.show_seed(self.stand.live_seed), last)
        self.assertEqual(self.stand.weapons_of(SETTING_FIRST_AT), [struct.pack("<i", 20040)] * 4)

    def test_a_console_that_refuses_writing_says_so_and_no_job_starts(self):
        self.stand.refuses = "writing is off: RYUJINX_MEM_WRITE=1"
        port = self.replay.getsockname()[1]
        done = self.script("--mem", self.mem, "--replay", f"127.0.0.1:{port}", "--weapon", "20040", "--random-seed")
        self.assertEqual(done.returncode, 1)
        self.assertIn("mem-write", done.stderr)
        self.assertEqual(self.stand.job, 0)

    def test_no_console_says_so(self):
        done = self.script("--mem", os.path.join(self.folder.name, "none.sock"), "--replay", "127.0.0.1:1", "--wait-s", "0")
        self.assertEqual(done.returncode, 1)
        self.assertIn("Cannot reach the console", done.stderr)

    def test_a_console_just_started_gets_time_to_open_its_socket(self):
        later = os.path.join(self.folder.name, "later.sock")

        def open_later():
            time.sleep(0.2)
            server = socket.socket(socket.AF_UNIX)
            server.bind(later)
            server.listen(1)
            self.addCleanup(server.close)

        threading.Thread(target=open_later, daemon=True).start()
        self.assertIsInstance(new_job.connect(later, wait_s=5, poll_s=0.01), new_job.guest_mem.GuestMemory)


if __name__ == "__main__":
    unittest.main()
