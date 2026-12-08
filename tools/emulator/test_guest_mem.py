#!/usr/bin/env python3
"""guest_mem.py against a small stand-in for the emulator's socket: python3 -I tools/emulator/test_guest_mem.py"""
import base64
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
import unittest

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("guest_mem", os.path.join(os.path.dirname(os.path.abspath(__file__)), "guest_mem.py"))
guest_mem = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guest_mem)

BASE = 0x8506000


def serve(path, modules, memory, writes=True):
    """One client of a stand-in socket, as the emulator answers; `writes` as RYUJINX_MEM_WRITE=1"""
    listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    listener.bind(path)
    listener.listen(1)

    def run():
        client, _ = listener.accept()
        lines = client.makefile("rb")
        for line in lines:
            request = json.loads(line)
            if request["op"] == "info":
                answer = {"title": "Test", "version": "1.0", "modules": modules, "f": 3, "t_ns": 4}
            elif request["op"] == "write":
                answer = write_answer(request["ranges"], modules, memory, writes)
            else:
                data = []
                for address, length in request["ranges"]:
                    assert length <= guest_mem.MAX_RANGE
                    block = memory.get(address, length)
                    data.append(None if block is None else base64.b64encode(block).decode())
                assert sum(r[1] for r in request["ranges"]) <= guest_mem.MAX_REQUEST
                answer = {"f": 3, "t_ns": 4, "read_start_ns": 5, "read_end_ns": 6, "data": data}
            client.sendall(json.dumps(answer).encode() + b"\n")

    threading.Thread(target=run, daemon=True).start()


def write_answer(ranges, modules, memory, writes):
    """What the emulator answers a write: all of the ranges or none, each one's reason"""
    if not writes:
        return {"error": "writes are off"}
    blocks = [(address, base64.b64decode(data)) for address, data in ranges]
    refused = []
    for address, block in blocks:
        code = any(
            address < start + size and start < address + len(block)
            for module in modules
            for start, size in (module["segments"][".text"], module["segments"][".rodata"])
        )
        refused.append("code" if code else None if memory.get(address, len(block)) is not None else "unmapped")
    ok = not any(refused)
    if ok:
        for address, block in blocks:
            memory.put(address, block)
    return {"f": 3, "t_ns": 4, "write_start_ns": 5, "write_end_ns": 6, "written": [ok] * len(blocks), "refused": refused}


class Memory:
    """Guest memory: one mapped range"""

    def __init__(self, address, data):
        self.address = address
        self.data = bytearray(data)

    def get(self, address, length):
        start = address - self.address
        if start < 0 or start + length > len(self.data):
            return None
        return bytes(self.data[start : start + length])

    def put(self, address, block):
        start = address - self.address
        self.data[start : start + len(block)] = block


def nso_file(path, text, rodata, data=b""):
    """A tiny NSO, its text LZ4-compressed as literals only, its build id 0xAB..."""
    token = bytes([15 << 4]) + bytes([0xFF] * ((len(text) - 15) // 255)) + bytes([(len(text) - 15) % 255])
    packed = token + text
    header = bytearray(0x100)
    header[:4] = b"NSO0"
    struct.pack_into("<I", header, 0x0C, 1)  # text compressed
    struct.pack_into("<III", header, 0x10, 0x100, 0, len(text))
    struct.pack_into("<III", header, 0x20, 0x100 + len(packed), 0x1000, len(rodata))
    struct.pack_into("<III", header, 0x30, 0x100 + len(packed) + len(rodata), 0x2000, len(data))
    header[0x40:0x60] = b"\xab" * 32
    struct.pack_into("<III", header, 0x60, len(packed), len(rodata), len(data))
    with open(path, "wb") as file:
        file.write(bytes(header) + packed + rodata + data)


class Tests(unittest.TestCase):
    def test_lz4_block_with_an_overlapping_match(self):
        # "abc", then a match of 8 from 3 back; then the last literal
        block = bytes([3 << 4 | 4]) + b"abc" + bytes([3, 0]) + bytes([1 << 4]) + b"z"
        self.assertEqual(bytes(guest_mem.lz4_block(block, 12)), b"abcabcabcabcz"[:3] + b"abcabcab" + b"z")

    def test_lz4_block_with_long_literals_and_a_long_match(self):
        literals = bytes(range(32))
        block = bytes([15 << 4 | 15]) + bytes([32 - 15]) + literals + bytes([32, 0]) + bytes([40 - 19]) + bytes([1 << 4]) + b"!"
        self.assertEqual(bytes(guest_mem.lz4_block(block, 32 + 40 + 1)), literals + literals + literals[:8] + b"!")

    def test_a_block_of_the_wrong_size_fails(self):
        with self.assertRaises(ValueError):
            guest_mem.lz4_block(bytes([1 << 4]) + b"a", 2)

    def test_verify_names_what_differs(self):
        text = bytes(range(256)) * 300  # over one read's 64 KiB
        rodata = bytes(0x100)
        guest_text = bytearray(text)
        # A patched instruction, in the second 64 KiB chunk
        guest_text[0x10004:0x10008] = b"\x1f\x20\x03\xd5"
        guest_rodata = bytearray(rodata)
        # A pointer the loader relocated: the file's 0x40 plus the base
        rodata = bytearray(rodata)
        rodata[0x18:0x20] = struct.pack("<Q", 0x40)
        guest_rodata[0x18:0x20] = struct.pack("<Q", BASE + 0x40)
        guest = bytearray(0x12000 + 0x100 + 0x10000)
        guest[: len(guest_text)] = guest_text
        rodata_at = 0x20000
        guest[rodata_at : rodata_at + 0x100] = guest_rodata

        with tempfile.TemporaryDirectory() as folder:
            nso_path = os.path.join(folder, "main")
            nso_file(nso_path, text, bytes(rodata))
            nso = guest_mem.Nso(nso_path)
            self.assertEqual(nso.build_id, "ab" * 32)
            self.assertEqual(nso.segments[".text"][1], text)
            nso.segments[".rodata"] = (rodata_at, bytes(rodata))

            modules = [
                {
                    "name": "main",
                    "base": BASE,
                    "build_id": nso.build_id,
                    "sha256": "00",
                    "segments": {
                        ".text": [BASE, len(text)],
                        ".rodata": [BASE + rodata_at, 0x100],
                        ".data": [0, 0],
                        ".bss": [0, 0],
                    },
                }
            ]
            path = os.path.join(folder, "mem.sock")
            serve(path, modules, Memory(BASE, guest))
            out = io.StringIO()
            module, listed = guest_mem.verify(guest_mem.GuestMemory(path), nso, out=out)
        self.assertEqual(module["base"], BASE)
        self.assertEqual([(e["segment"], e["offset"], e["kind"]) for e in listed][:1], [(".text", 0x10004, "patch")])
        self.assertEqual(listed[-1]["segment"], ".rodata")
        self.assertEqual(listed[-1]["kind"], "relocation")
        self.assertIn("main at 0x8506000", out.getvalue())
        self.assertIn(f"main .text+0x10004 ({BASE + 0x10004:#x})", out.getvalue())

    def test_unmapped_ranges_are_none_and_listed(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "mem.sock")
            serve(path, [], Memory(0x1000, b"\x01" * 16))
            memory = guest_mem.GuestMemory(path)
            answer = memory.read([[0x1000, 16], [0x9000, 4]])
        self.assertEqual(answer["bytes"], [b"\x01" * 16, None])
        self.assertEqual((answer["f"], answer["t_ns"]), (3, 4))

    def test_long_reads_stay_within_the_limits(self):
        data = os.urandom(guest_mem.MAX_REQUEST + 5)
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "mem.sock")
            serve(path, [], Memory(0x1000, data))
            memory = guest_mem.GuestMemory(path)
            chunks = list(memory.read_long(0x1000, len(data)))
        self.assertTrue(all(size <= guest_mem.MAX_RANGE for _, size, _ in chunks))
        self.assertEqual(b"".join(chunk for _, _, chunk in chunks), data)

    def test_a_write_reads_back_with_the_frame(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "mem.sock")
            serve(path, [], Memory(0x1000, bytes(16)))
            memory = guest_mem.GuestMemory(path)
            answer = memory.write([[0x1000, b"\x01\x02"], [0x1008, b"\x03"]])
            back = memory.read([[0x1000, 9]])
        self.assertEqual(answer["written"], [True, True])
        self.assertEqual((answer["f"], answer["t_ns"]), (3, 4))
        self.assertEqual(back["bytes"][0], b"\x01\x02" + bytes(6) + b"\x03")

    def test_an_unmapped_range_refuses_the_whole_request(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "mem.sock")
            guest = Memory(0x1000, bytes(16))
            serve(path, [], guest)
            memory = guest_mem.GuestMemory(path)
            with self.assertRaisesRegex(ValueError, "0x100c: unmapped"):
                # The mapped range first, and one that runs past the end
                memory.write([[0x1000, b"\x01"], [0x100C, b"\x02" * 8]])
        self.assertEqual(bytes(guest.data), bytes(16))

    def test_code_is_refused(self):
        modules = [{"segments": {".text": [0x1000, 4], ".rodata": [0x1008, 4]}}]
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "mem.sock")
            guest = Memory(0x1000, bytes(16))
            serve(path, modules, guest)
            memory = guest_mem.GuestMemory(path)
            with self.assertRaisesRegex(ValueError, "0x1003: code"):
                memory.write([[0x1003, b"\x01\x02"]])
            with self.assertRaisesRegex(ValueError, "0x100b: code"):
                memory.write([[0x100B, b"\x01"]])
            self.assertEqual(memory.write([[0x1004, b"\x05" * 4]])["written"], [True])
        self.assertEqual(bytes(guest.data), bytes(4) + b"\x05" * 4 + bytes(8))

    def test_writes_off_is_an_error(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "mem.sock")
            guest = Memory(0x1000, bytes(4))
            serve(path, [], guest, writes=False)
            with self.assertRaisesRegex(ValueError, "writes are off"):
                guest_mem.GuestMemory(path).write([[0x1000, b"\x01"]])
        self.assertEqual(bytes(guest.data), bytes(4))

    def command(self, path, *args):
        script = os.path.join(os.path.dirname(os.path.abspath(__file__)), "guest_mem.py")
        return subprocess.run([sys.executable, "-I", script, "--socket", path, *args], capture_output=True, text=True)

    def test_the_write_command(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "mem.sock")
            guest = Memory(0x1000, bytes(4))
            serve(path, [], guest)
            done = self.command(path, "write", "0x1001", "aabb")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(json.loads(done.stdout)["written"], [True])
        self.assertEqual(bytes(guest.data), b"\x00\xaa\xbb\x00")

    def test_the_write_command_fails_when_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "mem.sock")
            serve(path, [], Memory(0x1000, bytes(4)))
            done = self.command(path, "write", "0x9000", "aa")
        self.assertEqual(done.returncode, 1)
        self.assertIn("0x9000: unmapped", done.stderr)


unittest.main(warnings="ignore")
