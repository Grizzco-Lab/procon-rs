#!/usr/bin/env python3
"""Read a running emulator's guest memory through the patched emulator's socket, and write it if the emulator allows.

usage (stdlib only, python3 -I):
  guest_mem.py --socket PATH info
  guest_mem.py --socket PATH read ADDR LEN [ADDR LEN ...]
  guest_mem.py --socket PATH verify NSO [--module NAME]
  guest_mem.py --socket PATH write ADDR HEX [ADDR HEX ...]
  guest_mem.py --textures PATH textures ADDR LEN
  guest_mem.py --textures PATH texture ADDR [--width N] [--height N] [--format NAME] [--index N] --out FILE

The socket is RYUJINX_MEM_SOCKET's, the default being that variable. Writing is
off unless the emulator runs with RYUJINX_MEM_WRITE=1 (console.sh --mem-write),
for RL's job parameters; a request is written whole or not at all, and never into
a module's .text or .rodata. A refusal is an error here, with the reasons.

verify decompresses an NSO file and compares guest .text and .rodata with its
segments, listing every range that differs by module, segment and offset, so
relocations and patches show by name instead of failing a check. .data and
.bss are the program's own to change and are never compared.

As a module: GuestMemory(path).info() / .read([[addr, len], ...]) / .read_long(addr, len) / .write([[addr, bytes], ...]).
"""
import argparse
import base64
import json
import os
import socket
import struct
import sys

# The adapter's limits
MAX_RANGE = 64 * 1024
MAX_REQUEST = 1024 * 1024

# What the loader relocates
POINTER = 8


class GuestMemory:
    """One connection to the emulator's memory socket"""

    def __init__(self, path):
        self.socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.socket.connect(path)
        self.lines = self.socket.makefile("rb")

    def ask(self, request):
        """One request, its answer; the adapter's error as an exception"""
        self.socket.sendall(json.dumps(request).encode() + b"\n")
        line = self.lines.readline()
        if not line:
            raise ConnectionError("the emulator closed the socket")
        answer = json.loads(line)
        if "error" in answer:
            raise ValueError(answer["error"])
        return answer

    def info(self):
        """Title, version, modules and the latest f and t_ns"""
        return self.ask({"op": "info"})

    def read(self, ranges):
        """Ranges `[[addr, len], ...]` as the answer's `bytes`, a list of bytes or None when unmapped"""
        answer = self.ask({"op": "read", "ranges": ranges})
        answer["bytes"] = [None if d is None else base64.b64decode(d) for d in answer["data"]]
        return answer

    def read_long(self, address, length):
        """Any length, a request at a time, as (offset, bytes or None) chunks of at most 64 KiB; not one snapshot"""
        offset = 0
        while offset < length:
            ranges = []
            total = 0
            while offset + total < length and total < MAX_REQUEST:
                size = min(MAX_RANGE, length - offset - total, MAX_REQUEST - total)
                ranges.append([address + offset + total, size])
                total += size
            for (start, size), chunk in zip(ranges, self.read(ranges)["bytes"]):
                yield start - address, size, chunk
            offset += total

    def write(self, ranges):
        """Ranges `[[addr, bytes], ...]`, all of them or none; ValueError with the reasons when refused, nothing written"""
        answer = self.ask({"op": "write", "ranges": [[address, base64.b64encode(data).decode()] for address, data in ranges]})
        if not all(answer["written"]):
            reasons = [f"{range[0]:#x}: {reason}" for range, reason in zip(ranges, answer["refused"])]
            raise ValueError("refused, nothing written: " + "; ".join(reasons))
        return answer


class GuestTextures:
    """The GPU's textures by guest address (RYUJINX_TEXTURE_SOCKET, ryubing-texture-read.patch): JSON lines, a read's line followed by its pixels."""

    def __init__(self, path):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(path)
        self.stream = self.socket.makefile("rb")

    def ask(self, request):
        self.socket.sendall(json.dumps(request).encode() + b"\n")
        answer = self.stream.readline()
        if not answer:
            raise ConnectionError("the emulator closed the texture socket")
        return json.loads(answer)

    def textures(self, address, length):
        """The textures overlapping a range: what they are, never their pixels."""
        return self.ask({"op": "list", "address": address, "size": length})

    def read(self, address, width=None, height=None, format=None, index=None,
             *, x=None, y=None, texture_width=None, texture_height=None):
        """Return the header and pixels, or the busy/error header and None.

        With x and y, width and height describe a region in host texels.
        Otherwise width and height filter the whole texture by guest dimensions.
        """
        request = {"op": "read", "address": address}
        if x is not None or y is not None:
            if (x is None or y is None or x < 0 or y < 0
                    or width is None or height is None or width <= 0 or height <= 0):
                raise ValueError("a region needs nonnegative x and y and positive width and height")
            request.update(x=x, y=y)
        elif texture_width is not None or texture_height is not None:
            raise ValueError("texture_width and texture_height are for region reads")
        if index is not None:
            request["index"] = index
        if width:
            request["width"] = width
        if height:
            request["height"] = height
        if format:
            request["format"] = format
        if texture_width is not None:
            request["texture_width"] = texture_width
        if texture_height is not None:
            request["texture_height"] = texture_height
        return self._read_pixels(request)

    def read_regions(self, address, regions, *, texture_width=None, texture_height=None,
                     format=None, index=None):
        """Read (x, y, width, height) rectangles from one texture at the same present."""
        rectangles = [dict(x=x, y=y, width=w, height=h) for x, y, w, h in regions]
        if not 1 <= len(rectangles) <= 64:
            raise ValueError("a batch needs between 1 and 64 rectangles")
        request = {"op": "read", "address": address, "regions": rectangles}
        request.update({
            key: value for key, value in (
                ("texture_width", texture_width), ("texture_height", texture_height),
                ("format", format), ("index", index),
            ) if value is not None
        })
        return self._read_pixels(request)

    def _read_pixels(self, request):
        answer = self.ask(request)
        if "bytes" not in answer:
            return answer, None
        pixels = self.stream.read(answer["bytes"])
        if len(pixels) != answer["bytes"]:
            raise ConnectionError("the emulator closed the texture socket mid-read")
        return answer, pixels


def lz4_block(source, size):
    """Decompress one LZ4 block into `size` bytes"""
    out = bytearray(size)
    position = 0
    at = 0
    end = len(source)
    while at < end:
        token = source[at]
        at += 1
        literals = token >> 4
        if literals == 15:
            while True:
                extra = source[at]
                at += 1
                literals += extra
                if extra != 255:
                    break
        out[position : position + literals] = source[at : at + literals]
        at += literals
        position += literals
        if at >= end:
            break
        back = source[at] | source[at + 1] << 8
        at += 2
        match = token & 15
        if match == 15:
            while True:
                extra = source[at]
                at += 1
                match += extra
                if extra != 255:
                    break
        match += 4
        start = position - back
        if back >= match:
            out[position : position + match] = out[start : start + match]
        else:
            # The copy overlaps what it writes: a repeating pattern
            pattern = bytes(out[start : position])
            out[position : position + match] = (pattern * (match // back + 1))[:match]
        position += match
    if position != size:
        raise ValueError(f"LZ4 block gave {position} bytes, not {size}")
    return out


class Nso:
    """An NSO file's build id and decompressed segments, by the guest's names"""

    def __init__(self, path):
        with open(path, "rb") as file:
            raw = file.read()
        if raw[:4] != b"NSO0":
            raise ValueError(f"{path} is no NSO")
        flags = struct.unpack_from("<I", raw, 0x0C)[0]
        self.build_id = raw[0x40:0x60].hex()
        self.segments = {}
        for index, (name, at, compressed_at) in enumerate(
            [(".text", 0x10, 0x60), (".rodata", 0x20, 0x64), (".data", 0x30, 0x68)]
        ):
            file_offset, memory_offset, size = struct.unpack_from("<III", raw, at)
            stored = struct.unpack_from("<I", raw, compressed_at)[0]
            data = raw[file_offset : file_offset + stored]
            if flags >> index & 1:
                data = lz4_block(data, size)
            self.segments[name] = (memory_offset, bytes(data))


def differing_runs(guest, wanted):
    """Offsets `(start, end)` of each run of bytes that differ, in two buffers of one length"""
    runs = []
    index = 0
    size = len(guest)
    while index < size:
        if guest[index] != wanted[index]:
            start = index
            while index < size and guest[index] != wanted[index]:
                index += 1
            runs.append((start, index))
        else:
            index += 1
    return runs


def is_relocation(guest, wanted, offset, start, end, base):
    """Whether the pointer-sized words a run covers read the file's value plus the module's base"""
    first = (offset + start) // POINTER * POINTER - offset
    if first < 0:
        return False
    for at in range(first, end, POINTER):
        if at + POINTER > len(guest):
            return False
        file_value = int.from_bytes(wanted[at : at + POINTER], "little")
        if int.from_bytes(guest[at : at + POINTER], "little") != base + file_value:
            return False
    return True


def verify(memory, nso, name=None, out=sys.stdout):
    """Compare a module's .text and .rodata with the NSO's; the ranges that differ as dicts"""
    info = memory.info()
    modules = info["modules"]
    module = next((m for m in modules if m["build_id"] == nso.build_id), None)
    if name is not None:
        module = next((m for m in modules if m["name"] == name), None)
    if module is None:
        known = ", ".join(f"{m['name']} ({m['build_id']})" for m in modules) or "none"
        raise ValueError(f"no module with build id {nso.build_id}; loaded: {known}")
    base = module["base"]
    print(f"{info['title']} {info['version']}: {module['name']} at {base:#x}", file=out)
    print(f"build id {module['build_id']}: {'the NSO file' if module['build_id'] == nso.build_id else 'NOT the NSO file'}", file=out)
    print(f"source NSO sha256 at load {module['sha256']}", file=out)
    listed = []
    for segment in (".text", ".rodata"):
        memory_offset, wanted = nso.segments[segment]
        address, length = module["segments"][segment]
        if address != base + memory_offset or length != len(wanted):
            print(f"{segment}: at {address:#x} for {length:#x} in the guest, +{memory_offset:#x} for {len(wanted):#x} in the file", file=out)
        before = len(listed)
        for offset, size, chunk in memory.read_long(address, min(length, len(wanted))):
            part = wanted[offset : offset + size]
            if chunk is None:
                listed.append({"module": module["name"], "segment": segment, "offset": offset, "length": size, "kind": "unmapped"})
            elif chunk != part:
                listed.extend(
                    {
                        "module": module["name"],
                        "segment": segment,
                        "offset": offset + start,
                        "length": end - start,
                        "guest": chunk[start:end],
                        "file": part[start:end],
                        "kind": "relocation" if is_relocation(chunk, part, offset, start, end, base) else "patch",
                    }
                    for start, end in differing_runs(chunk, part)
                )
        found = listed[before:]
        print(f"{segment}: {length:#x} bytes at {address:#x}, {len(found)} ranges differ", file=out)
        for entry in found:
            place = f"{entry['module']} {entry['segment']}+{entry['offset']:#x} ({address + entry['offset']:#x})"
            if entry["kind"] == "unmapped":
                print(f"  {place} {entry['length']} bytes: unmapped", file=out)
            else:
                print(f"  {place} {entry['length']} bytes: {entry['kind']}, guest {entry['guest'][:16].hex()} file {entry['file'][:16].hex()}", file=out)
    return module, listed


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--textures", default=os.environ.get("RYUJINX_TEXTURE_SOCKET"), help="the emulator's texture socket, RYUJINX_TEXTURE_SOCKET's")
    parser.add_argument("--socket", default=os.environ.get("RYUJINX_MEM_SOCKET"), help="the emulator's memory socket")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("info", help="title, version, modules, latest frame")
    read = commands.add_parser("read", help="ranges as hex, null when unmapped")
    read.add_argument("ranges", nargs="+", help="ADDR LEN pairs; 0x works")
    check = commands.add_parser("verify", help="guest .text and .rodata against an NSO file")
    check.add_argument("nso", help="the NSO file, read only")
    check.add_argument("--module", help="by name, instead of the NSO's build id")
    write = commands.add_parser("write", help="ranges from hex, all or none; needs the emulator's RYUJINX_MEM_WRITE=1")
    write.add_argument("ranges", nargs="+", help="ADDR HEX pairs; 0x works for ADDR")
    listing = commands.add_parser("textures", help="the textures overlapping a guest range")
    listing.add_argument("address", type=lambda value: int(value, 0))
    listing.add_argument("length", type=lambda value: int(value, 0))
    texture = commands.add_parser("texture", help="a texture's raw pixels into a file, its description printed")
    texture.add_argument("address", type=lambda value: int(value, 0))
    texture.add_argument("--x", type=int, help="region's left edge in host texels")
    texture.add_argument("--y", type=int, help="region's top edge in host texels")
    texture.add_argument("--width", type=int, help="region width with x/y, otherwise guest texture filter")
    texture.add_argument("--height", type=int, help="region height with x/y, otherwise guest texture filter")
    texture.add_argument("--texture-width", type=int, help="guest texture width filter for a region read")
    texture.add_argument("--texture-height", type=int, help="guest texture height filter for a region read")
    texture.add_argument("--region", action="append", type=int, nargs=4, metavar=("X", "Y", "W", "H"),
                         help="one rectangle in a batch, repeat for more rectangles")
    texture.add_argument("--format")
    texture.add_argument("--index", type=int)
    texture.add_argument("--out", required=True)
    args = parser.parse_args()
    if args.command in ("textures", "texture"):
        if not args.textures:
            parser.error("--textures or RYUJINX_TEXTURE_SOCKET names the emulator's texture socket")
        textures = GuestTextures(args.textures)
        if args.command == "textures":
            print(json.dumps(textures.textures(args.address, args.length), indent=1))
            return
        try:
            if args.region is not None:
                if any(value is not None for value in (args.x, args.y, args.width, args.height)):
                    texture.error("--region replaces --x, --y, --width and --height")
                answer, pixels = textures.read_regions(
                    args.address, args.region, texture_width=args.texture_width,
                    texture_height=args.texture_height, format=args.format, index=args.index,
                )
            else:
                answer, pixels = textures.read(
                    args.address, args.width, args.height, args.format, args.index,
                    x=args.x, y=args.y, texture_width=args.texture_width, texture_height=args.texture_height,
                )
        except ValueError as error:
            texture.error(str(error))
        print(json.dumps(answer))
        if pixels is None:
            sys.exit(1)
        with open(args.out, "wb") as out:
            out.write(pixels)
        return
    if not args.socket:
        parser.error("--socket or RYUJINX_MEM_SOCKET names the emulator's socket")

    memory = GuestMemory(args.socket)
    if args.command == "info":
        print(json.dumps(memory.info(), indent=1))
    elif args.command == "read":
        numbers = [int(value, 0) for value in args.ranges]
        if len(numbers) % 2:
            parser.error("read takes ADDR LEN pairs")
        answer = memory.read([list(pair) for pair in zip(numbers[::2], numbers[1::2])])
        answer["data"] = [None if chunk is None else chunk.hex() for chunk in answer.pop("bytes")]
        print(json.dumps(answer))
    elif args.command == "write":
        if len(args.ranges) % 2:
            parser.error("write takes ADDR HEX pairs")
        try:
            print(json.dumps(memory.write([[int(address, 0), bytes.fromhex(data)] for address, data in zip(args.ranges[::2], args.ranges[1::2])])))
        except ValueError as error:
            sys.exit(f"guest_mem.py: {error}")
    else:
        _, listed = verify(memory, Nso(args.nso), args.module)
        kinds = {}
        for entry in listed:
            kinds[entry["kind"]] = kinds.get(entry["kind"], 0) + 1
        print(f"differing ranges: {len(listed)} {kinds}")


if __name__ == "__main__":
    main()
