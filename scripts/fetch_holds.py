#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""How many accesses, over the 80 generated cases, are held by the sprite pattern fetch at each
access width (SM 0-3), for an 8-bit and a 16-bit port.

    external/huc6270-python/.venv-pypy/bin/python -I scripts/fetch_holds.py [--cases 80]

`scripts/lockstep.py`'s `case(n)` is the list of cases. Each is run on the reference
(external/huc6270-python) in the order `scripts/ref_trace.py` runs it; an access counts when it
waited and the wait ended at `sprite_fetch_end(t0)`, the fetch's end strictly after the display
end, with t0 the access's own time. Prints the 4 x 2 table and exits 1 if any count is 0.
"""

from __future__ import annotations

import argparse
import importlib.util
import sys
from pathlib import Path

from huc6270_python import Vdc

ROOT = Path(__file__).resolve().parents[1]


def load_lockstep():
    spec = importlib.util.spec_from_file_location("lockstep", ROOT / "scripts" / "lockstep.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def count_case(lockstep, n: int) -> dict[tuple[int, int], int]:
    lines = [line.split() for line in lockstep.case(n).splitlines() if line.strip()]
    cfg = lines[0]
    assert cfg[0] == "config"
    line_clocks, hsync_clocks, port_width, raw = (int(x) for x in cfg[1:5])
    vblank_lead = int(cfg[5])
    dma_resumes, divider, frame_lines = bool(int(cfg[6])), int(cfg[7]), int(cfg[8])
    held = [0]
    vdc = Vdc(
        hold=lambda clocks: held.__setitem__(0, held[0] + clocks),
        vblank_lead=vblank_lead,
        dma_resumes=dma_resumes,
        line_clocks=line_clocks,
        hsync_clocks=hsync_clocks,
        port_width=port_width,
        raw_pixels=bool(raw),
    )
    for op in lines[1:]:
        if op[0] == "v":
            vdc.vram[int(op[1])] = int(op[2])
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

    counts = {(port_width, sm): 0 for sm in range(4)}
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
        fe = None
        if vdc.bsy:
            end = vdc.sprite_fetch_end(now)
            if end > vdc.seq.active_end:
                fe = end
        port = int(op[1])
        if kind == "w":
            vdc.write(port, int(op[2]), now)
        elif kind == "W":
            vdc.write16(port, int(op[2]), now)
        elif kind == "r":
            vdc.read(port, now)
        elif kind == "R":
            vdc.read16(port, now)
        if held[0] and fe is not None and now + held[0] == fe:
            sm = (vdc._mwr_cache >> 2) & 3
            counts[(port_width, sm)] += 1
        now += held[0]
    return counts


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--cases", type=int, default=80)
    args = parser.parse_args()
    lockstep = load_lockstep()
    table = {(width, sm): 0 for width in (8, 16) for sm in range(4)}
    for n in range(args.cases):
        for key, value in count_case(lockstep, n).items():
            table[key] += value
    print("accesses held by the sprite fetch, over the %d cases:" % args.cases)
    print("SM  8-bit port  16-bit port")
    for sm in range(4):
        print(f"{sm}   {table[(8, sm)]:10d}  {table[(16, sm)]:11d}")
    print(f"all {table[(8, 0)] + table[(8, 1)] + table[(8, 2)] + table[(8, 3)] + table[(16, 0)] + table[(16, 1)] + table[(16, 2)] + table[(16, 3)]}")
    return 0 if all(table.values()) else 1


if __name__ == "__main__":
    sys.exit(main())
