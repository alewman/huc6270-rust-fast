#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""The reference side of the lockstep: run a case script on huc6270-python and print its trace.

    external/huc6270-python/.venv-pypy/bin/python -I scripts/ref_trace.py CASE.txt

The sync generator is huc6270-python's tests/raster.py (pcengine-python's board's order of
record: row end, line start, chip events); src/bin/huc6270-trace.rs is the same in Rust. A case
script (scripts/lockstep.py writes them) is one command per line:

    config LINE_CLOCKS HSYNC_CLOCKS PORT_WIDTH RAW VBLANK_DOTS|none DMA_RESUMES DIVIDER FRAME_LINES
    v ADDRESS WORD        set a VRAM word before the run (power-on contents)
    w PORT BYTE DT        after DT master clocks of CPU time, a byte write (8-bit port)
    r PORT DT             a byte read
    W PORT WORD DT        a word write (16-bit port)
    R PORT DT             a word read
    run DT                let DT master clocks pass

The CPU's time moves by DT before each access and by the clocks the chip held it after. The
trace: every value read with its time and the hold, every row (frame, line, CRC-32 of its
little-endian words), the IRQ line at each row's end, and at the end VRAM, SAT, the registers and
the status.
"""

from __future__ import annotations

import sys
import zlib
from array import array

from huc6270_python import Vdc


def crc(words) -> int:
    return zlib.crc32(array("H", words).tobytes()) & 0xFFFFFFFF


def main(path: str) -> None:
    out = []
    lines = [line.split() for line in open(path) if line.strip()]
    cfg = lines[0]
    assert cfg[0] == "config"
    line_clocks, hsync_clocks, port_width, raw = (int(x) for x in cfg[1:5])
    vblank_dots = None if cfg[5] == "none" else int(cfg[5])
    dma_resumes, divider, frame_lines = bool(int(cfg[6])), int(cfg[7]), int(cfg[8])
    held = [0]
    vdc = Vdc(
        hold=lambda clocks: held.__setitem__(0, held[0] + clocks),
        vblank_dots=vblank_dots,
        dma_resumes=dma_resumes,
        line_clocks=line_clocks,
        hsync_clocks=hsync_clocks,
        port_width=port_width,
        raw_pixels=bool(raw),
    )
    for op in lines[1:]:
        if op[0] == "v":
            vdc.vram[int(op[1])] = int(op[2])
    # the sync generator (huc6270-python tests/raster.py, inlined)
    state = {"line": 0, "frame": 0, "next_line": line_clocks, "row_end": None, "row_of": None}
    vdc.hsync(0, divider)

    def new_line(at):
        vdc.catch_up(at)
        state["row_of"] = (state["frame"], state["line"])
        state["row_end"] = at + hsync_clocks
        state["line"] += 1
        if state["line"] == frame_lines:
            state["line"], state["frame"] = 0, state["frame"] + 1
        state["next_line"] = at + line_clocks
        vdc.hsync(at, divider)
        if state["line"] == frame_lines - 3:
            vdc.vsync()

    def end_row(at):
        vdc.catch_up(at - 1)
        frame, line = state["row_of"]
        row = vdc.pixel_row(line_clocks // divider)
        out.append(f"row {frame} {line} {crc(row):08x} irq={int(vdc.irq1)} st={vdc.status:02x}")
        state["row_end"] = None

    def run_to(target):
        while True:
            line_at, row_at, vdc_at = state["next_line"], state["row_end"], vdc.next_event()
            if (
                row_at is not None
                and row_at <= target
                and row_at <= line_at
                and (vdc_at is None or row_at <= vdc_at)
            ):
                end_row(row_at)
            elif line_at <= target and (vdc_at is None or line_at <= vdc_at):
                new_line(line_at)
            elif vdc_at is not None and vdc_at <= target:
                vdc.catch_up(vdc_at)
            else:
                break
        vdc.catch_up(target)

    now = 0
    for op in lines[1:]:
        kind = op[0]
        if kind == "v":
            continue
        dt = int(op[-1])
        now += dt
        run_to(now)
        held[0] = 0
        if kind == "run":
            continue
        port = int(op[1])
        if kind == "w":
            vdc.write(port, int(op[2]), now)
        elif kind == "W":
            vdc.write16(port, int(op[2]), now)
        elif kind == "r":
            out.append(f"read {port} {vdc.read(port, now):02x} at {now} held {held[0]}")
        elif kind == "R":
            out.append(f"read16 {port} {vdc.read16(port, now):04x} at {now} held {held[0]}")
        if kind in "wW" and held[0]:
            out.append(f"{kind} {port} at {now} held {held[0]}")
        now += held[0]
    out.append(
        f"end vram {crc(vdc.vram):08x} sat {crc(vdc.sat):08x} regs "
        + ",".join(f"{v:04x}" for v in vdc.regs.value)
        + f" sel {vdc.regs.select} buf {vdc.regs.read_buffer:04x} latch {vdc.regs.write_latch:02x}"
        + f" st {vdc.status:02x} bsy {int(vdc.bsy)}"
    )
    sys.stdout.write("\n".join(out) + "\n")


if __name__ == "__main__":
    main(sys.argv[1])
