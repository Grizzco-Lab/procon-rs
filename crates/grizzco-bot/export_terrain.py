#!/usr/bin/env python3
"""A stage's height map (AgentZero's terrain `.npz`) and where kept jobs' players stood, as the bot's
`.grid` file (`src/terrain.rs` has the format). Derived from the game: the file stays local.

A cell whose flat face has one of the shape tags that take no ink (`NO_INK`, the grates) is marked.
Tag 2 is measured: of 1034 rows standing on it 1 % were in own ink, against 38 to 71 % on the other
tags stood on. 3, 5, 6, 7 and 8 share its filter in the Phive header and were not stood on.

usage (AgentZero's environment, for numpy and `agentzero.rl.rows`):
  python export_terrain.py <stage>.npz <stage index> <tide> <out.grid> <terrain tools> <actor> <job folder>...

where <terrain tools> is the folder with the height map's `build.py` and `mesh.py`, and <actor> the
stage's `Fld_` actor.
"""

import struct
import sys
from pathlib import Path

import numpy as np

from agentzero.rl.rows import parse_header, parse_row, row_size


def rows(folder):
    data = (Path(folder) / "state.bin").read_bytes()
    layout = parse_header(data[:64])
    at = layout.file_header
    while at + 2 <= len(data):
        size = row_size(data[at : at + 2])
        if size == 0 or at + size > len(data):
            return
        yield parse_row(data[at : at + size], layout)
        at += size


NO_INK = (2, 3, 5, 6, 7, 8)


def no_ink_cells(tools, actor, nx, nz, ox, oz, cell, heights):
    """Cells whose flat face at their top surface takes no ink."""
    sys.path.insert(0, tools)
    import build  # noqa: PLC0415 (a tool of the terrain's own folder)

    tris, ny, tags = build.faces(actor)
    out = np.zeros((nz, nx), np.uint8)
    rng = np.random.default_rng(0)
    for i in np.where((ny > 0.5) & np.isin(tags, NO_INK))[0]:
        a, b, c = tris[i]
        area = np.linalg.norm(np.cross(b - a, c - a)) / 2
        n = int(min(4000, max(8, area / (cell * cell) * 6)))
        u, v = rng.random(n), rng.random(n)
        flip = u + v > 1
        u[flip], v[flip] = 1 - u[flip], 1 - v[flip]
        p = a + u[:, None] * (b - a) + v[:, None] * (c - a)
        ix, iz = ((p[:, 0] - ox) / cell).astype(int), ((p[:, 2] - oz) / cell).astype(int)
        ok = (ix >= 0) & (ix < nx) & (iz >= 0) & (iz < nz)
        # Only where it is the surface one stands on, within half a unit of the top one
        top = heights[iz[ok], ix[ok], 0]
        near = np.abs(top - p[ok, 1]) < 0.5
        out[iz[ok][near], ix[ok][near]] = 1
    return out


def main(npz, stage, tide, out, tools, actor, *folders):
    d = np.load(npz)
    heights, walls = d["heights"], d["walls"]
    ox, oz = (float(v) for v in d["origin"])
    cell, sl, y_min = float(d["cell"]), float(d["slice"]), float(d["y_min"])
    nz, nx, layers = heights.shape
    visits = np.zeros((nz, nx), np.uint16)
    for folder in folders:
        try:
            for r in rows(folder):
                p = r.player
                if p is None or r.stage != int(stage) or r.tide != int(tide):
                    continue
                # Not the dead, and not in the air
                if p.motion in (0x103, 0x104) or p.under_feet == 5:
                    continue
                ix, iz = int((p.position[0] - ox) / cell), int((p.position[2] - oz) / cell)
                if 0 <= ix < nx and 0 <= iz < nz and visits[iz, ix] < 65535:
                    visits[iz, ix] += 1
        except (OSError, ValueError):
            continue
    with open(out, "wb") as f:
        f.write(b"GBTR" + struct.pack("<IIIffffff", nx, nz, layers, ox, oz, cell, sl, y_min, 0.0))
        f.write(heights.astype("<f4").tobytes())
        f.write(walls.astype("<u8").tobytes())
        f.write(visits.astype("<u2").tobytes())
        no_ink = no_ink_cells(tools, actor, nx, nz, ox, oz, cell, heights)
        f.write(no_ink.tobytes())
    print(f"{out}: {(visits > 0).sum()} cells stood on, {no_ink.sum()} take no ink")


if __name__ == "__main__":
    main(*sys.argv[1:])
