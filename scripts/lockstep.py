#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""The lockstep gate: generated case scripts on huc6270-python and on this crate, traces equal.

    python3 scripts/lockstep.py [--cases 80] [--jobs 2] [--keep DIR] [--only N]
        [--reference-cache external/refcache] [--rust PATH]

Each case (seeded by its number, so the table is fixed) configures the chip as some board might
(the PC Engine's line geometry and port, or other line lengths and sync widths, the 16-bit port,
raw pixels, each vblank_lead and dma_resumes choice, the three dot clocks, 262 or 263 lines),
fills VRAM, sets up a display, and then makes a few hundred CPU accesses at random times over
about three frames: register writes (scroll, raster compare, control, memory width), VRAM writes
and reads through MAWR/VWR and MARR/VRR (slot waits and holds included), status reads, both DMAs.
`scripts/ref_trace.py` runs it on the reference (external/huc6270-python, PyPy) and
`huc6270-trace` on this crate; every line of the two traces (each value read, its time and hold,
each row's CRC and the IRQ line, the final VRAM, SAT and registers) must be equal. The PC Engine
boards' own lockstep (pcengine-rust against pcengine-python) checks the chip again inside a whole
machine.

The cases changed for the sprite fetch (huc6270-python 49ea495): both MWR choice lists include
0x0C (SM 3: the old cases never picked it), the initial CR has the sprite layer on, and every
case begins with a burst of word writes in the blanking after line 50's display; the cases are
not the 80 of before. `scripts/fetch_holds.py` counts the accesses held by the fetch at each SM
for an 8-bit and a 16-bit port.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import random
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PYTHON = ROOT / "external" / "huc6270-python" / ".venv-pypy" / "bin" / "python"
RUST = ROOT / "target" / "release" / "huc6270-trace"
(MAWR, MARR, VRW, CR, RCR, BXR, BYR, MWR, HSR, HDR, VPR, VDW, VCR) = (
    0, 1, 2, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14)
(DCR, SOUR, DESR, LENR, SATB) = (15, 16, 17, 18, 19)


def case(n: int) -> str:
    rng = random.Random(n)
    line_clocks = rng.choice([1365, 1365, 1365, 1364, 1400])
    hsync = rng.choice([237, 237, 237, 200])
    width = 16 if n % 2 else 8
    raw = rng.choice([0, 1])
    vblank = rng.choice(["24", "24", "12", "0", "26", "8"])
    resumes = rng.choice([1, 1, 0])
    divider = rng.choice([4, 4, 3, 2])
    frame_lines = rng.choice([263, 263, 262])
    out = [f"config {line_clocks} {hsync} {width} {raw} {vblank} {resumes} {divider} {frame_lines}"]
    # VRAM: a BAT of tiles $100-$17F with palettes, tile and sprite patterns, the SAT's source
    tiles = rng.randrange(0x100, 0x180)
    for i in range(64 * 64):
        if rng.random() < 0.5:
            out.append(f"v {i} {(rng.getrandbits(4) << 12) | rng.randrange(0x100, tiles + 1)}")
    for i in range(0x1000, 0x1000 + (tiles - 0x100 + 1) * 16):
        out.append(f"v {i} {rng.getrandbits(16)}")
    for i in range(0x4000, 0x5000):
        if rng.random() < 0.7:
            out.append(f"v {i} {rng.getrandbits(16)}")
    for s in range(64):  # the SAT source at $7F00
        y, x = rng.randrange(40, 330), rng.randrange(0, 300)
        cell = rng.randrange(0x100, 0x140)
        flags = rng.getrandbits(16) & 0xB98F
        for k, word in enumerate((y, x, cell << 1, flags)):
            out.append(f"v {0x7F00 + 4 * s + k} {word}")

    def access(kind, port, value=None, dt=0):
        if width == 16:
            if kind == "w":
                if port == 0 and rng.random() < 0.1:
                    value |= rng.choice([0x20, 0xE0, 0xFF00])  # the select keeps five bits
                out.append(f"W {0 if port == 0 else 2} {value} {dt}")
            else:
                out.append(f"R {0 if port == 0 else 2} {dt}")
        elif kind == "w" and port == 0:
            high = rng.choice([0x20, 0x40, 0xE0]) if rng.random() < 0.1 else 0
            out.append(f"w 0 {(value & 0x1F) | high} {dt}")
        elif kind == "w":
            out.append(f"w 2 {value & 0xFF} {dt}")
            out.append(f"w 3 {value >> 8} {rng.choice([0, 0, 1, 6])}")
        elif port == 0:
            out.append(f"r 0 {dt}")
        else:
            out.append(f"r 2 {dt}")
            out.append(f"r 3 {rng.choice([0, 0, 1, 6])}")

    def reg(register, value, dt=0):
        access("w", 0, register, dt)
        access("w", 2, value & 0xFFFF, 0)

    hdw = {4: 0x1F, 3: 0x27, 2: 0x3F}[divider]
    hsr = (rng.randrange(1, 7) << 8) | 2
    hdr = (rng.randrange(2, 6) << 8) | hdw
    reg(HSR, hsr)
    reg(HDR, hdr)
    reg(VPR, (rng.randrange(0x0F, 0x18) << 8) | 2)
    reg(VDW, rng.randrange(0xDF, 0xF0))
    reg(VCR, rng.randrange(3, 0x0D))
    reg(MWR, rng.choice([0x00, 0x10, 0x50, 0x0A, 0x04, 0x03, 0x83, 0x01, 0x0C]))
    reg(CR, rng.choice([0xC0, 0xC8, 0xCC, 0xCF, 0x4F, 0x8F]) | rng.choice([0, 0x800]))
    reg(RCR, rng.randrange(0x40, 0x150))
    reg(BXR, rng.randrange(0, 0x400))
    reg(BYR, rng.randrange(0, 0x200))
    reg(DCR, rng.choice([0x00, 0x01, 0x02, 0x03, 0x13, 0x0E, 0x10]))
    reg(SATB, 0x7F00)
    # A burst of writes that starts in the blanking after line 50's display (frame 1, once the
    # first vertical blanking has taken MWR): display end = step + (HDS + 1 + HDW + 1)
    # characters. The first word is taken at once and commits at the fetch's end; the next waits.
    hds = (hsr >> 8) & 0x7F
    hdw_bits = hdr & 0x7F
    display_end = min(hsync + (hds + hdw_bits + 2) * 8 * divider, line_clocks + hsync)
    total = (frame_lines + 50) * line_clocks + display_end
    out.append(f"run {total}")
    if width == 16:
        out.append(f"W 0 {MAWR} 0")
        out.append(f"W 2 {0x7000} 0")
        out.append(f"W 0 {VRW} 0")
        out.append(f"W 2 {0x1234} 0")
        out.append(f"W 2 {0x5678} 0")
    else:
        out.append(f"w 0 {MAWR} 0")
        out.append(f"w 2 {0x00} 0")
        out.append(f"w 3 {0x70} 0")
        out.append(f"w 0 {VRW} 0")
        out.append(f"w 2 {0x34} 0")
        out.append(f"w 3 {0x12} 0")
        out.append(f"w 2 {0x78} 0")
    limit = 3 * frame_lines * line_clocks
    while total < limit:
        dt = rng.choice([0, 3, 12, 50, 200, 800, 3000, 9000])
        total += dt
        pick = rng.random()
        if pick < 0.20:
            reg(MAWR, rng.randrange(0, 0x10000) if rng.random() < 0.1 else rng.randrange(0, 0x8000), dt)
            access("w", 0, VRW, 0)
            for _ in range(rng.randrange(1, 12)):
                access("w", 2, rng.getrandbits(16), rng.choice([0, 0, 3, 12]))
        elif pick < 0.35:
            reg(MARR, rng.randrange(0, 0x8000), dt)
            access("w", 0, VRW, 0)
            for _ in range(rng.randrange(1, 10)):
                access("r", 2, None, rng.choice([0, 0, 3, 12]))
        elif pick < 0.50:
            access("r", 0, None, dt)
        elif pick < 0.58:
            reg(SOUR, rng.randrange(0, 0x8000), dt)
            reg(DESR, rng.randrange(0, 0x8000))
            reg(LENR, rng.randrange(0, 0x400))
        elif pick < 0.62:
            reg(SATB, 0x7F00, dt)
        elif pick < 0.75:
            reg(rng.choice([BXR, BYR, RCR]), rng.getrandbits(10), dt)
        elif pick < 0.82:
            reg(CR, rng.choice([0xC0, 0xC8, 0xCC, 0xCF, 0x4F, 0x8F, 0x00]) | rng.choice([0, 0x800, 0x1000, 0x1800]), dt)
        elif pick < 0.86:
            reg(MWR, rng.choice([0x00, 0x10, 0x50, 0x0A, 0x04, 0x03, 0x83, 0x0C]), dt)
        elif pick < 0.88:
            reg(rng.choice([HSR, HDR]), rng.getrandbits(15) & 0x3F3F | 0x0102, dt)
        elif pick < 0.89 and line_clocks != 1365:
            # a display start past a 1,365-clock line but inside this one (or the next line's sync)
            reg(HSR, ((line_clocks // (8 * divider)) - 1) << 8 | 2, dt)
        else:
            out.append(f"run {dt}")
    out.append(f"run {line_clocks * 2}")
    return "\n".join(out) + "\n"


def reference_commit() -> str:
    """The reference checkout's commit, part of every cache key (a repin starts a fresh cache)."""
    head = subprocess.run(["git", "-C", str(ROOT / "external" / "huc6270-python"), "rev-parse", "HEAD"],
                          capture_output=True, text=True)
    return head.stdout.strip()[:12] if head.returncode == 0 else "unknown"


def reference(n: int, path: Path, cache: Path | None) -> tuple[str | None, str]:
    """The reference's trace of case `n` (from the cache when it holds it)."""
    digest = hashlib.sha1(path.read_bytes()).hexdigest()[:10]  # the case as generated
    kept = cache / f"case-{n:03d}-{digest}-{reference_commit()}.ref" if cache else None
    if kept is not None and kept.is_file():
        return kept.read_text(), ""
    ref = subprocess.run([str(PYTHON), "-I", str(ROOT / "scripts" / "ref_trace.py"), str(path)],
                         capture_output=True, text=True, env={"PYPY_GC_NURSERY": "1M", "PATH": "/usr/bin:/bin"})
    if ref.returncode:
        return None, ref.stderr.strip().splitlines()[-1]
    if kept is not None:
        kept.write_text(ref.stdout)
    return ref.stdout, ""


def run_one(n: int, work: Path, cache: Path | None = None, rust_bin: Path = RUST) -> tuple[int, str]:
    path = work / f"case-{n:03d}.txt"
    path.write_text(case(n))
    ref_out, error = reference(n, path, cache)
    if ref_out is None:
        return n, "reference failed: " + error
    rust = subprocess.run([str(rust_bin), str(path)], capture_output=True, text=True)
    if rust.returncode:
        return n, "rust failed: " + (rust.stderr.strip().splitlines() or ["?"])[-1]
    a, b = ref_out.splitlines(), rust.stdout.splitlines()
    for i, (x, y) in enumerate(zip(a, b, strict=False)):
        if x != y:
            return n, f"differs at line {i + 1}:\n  reference {x}\n  rust      {y}"
    if len(a) != len(b):
        return n, f"lengths differ: reference {len(a)} lines, rust {len(b)}"
    rows = sum(1 for line in a if line.startswith("row "))
    reads = sum(1 for line in a if line.startswith("read"))
    return n, f"identical ({rows} rows, {reads} reads)"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--cases", type=int, default=80)
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--only", type=int, action="append")
    parser.add_argument("--keep", type=Path, help="keep the case scripts here")
    parser.add_argument("--reference-cache", type=Path, help="keep the reference's traces here")
    parser.add_argument("--rust", type=Path, help="a built huc6270-trace (default: build this tree)")
    parser.add_argument("--quiet", action="store_true")
    args = parser.parse_args()
    if args.rust is None and subprocess.run(
        ["cargo", "build", "--release", "-q", "--manifest-path", str(ROOT / "Cargo.toml")]
    ).returncode:
        return 2
    if args.reference_cache:
        args.reference_cache.mkdir(parents=True, exist_ok=True)
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        work = args.keep or Path(tmp)
        work.mkdir(parents=True, exist_ok=True)
        chosen = args.only or list(range(args.cases))
        with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
            results = sorted(
                pool.map(lambda n: run_one(n, work, args.reference_cache, args.rust or RUST), chosen)
            )
    same = 0
    for n, verdict in results:
        if verdict.startswith("identical"):
            same += 1
            if not args.quiet:
                print(f"case {n}: {verdict}")
        else:
            print(f"case {n}: {verdict}")
    print(f"{same} of {len(results)} cases identical")
    return 0 if same == len(results) else 1


if __name__ == "__main__":
    sys.exit(main())
