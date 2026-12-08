<!-- SPDX-License-Identifier: MIT -->
# Status

The gate is `scripts/ladder.sh [--faults]` (after `scripts/fetch_reference.sh`). Tier `x-rust`:
execution fidelity against huc6270-python; nothing here ran on a real console.

## 2026-12-07: the crate, broken out of pcengine-rust's `src/vdc/` (reference huc6270-python `bd8ac38`)

`TMPDIR=<on /data> JOBS=1 nice taskset -c 0-19,21-31 scripts/ladder.sh --faults` (rustc 1.93.1,
fmt and clippy from rustup stable, the reference on PyPy 7.3.23):

| Step | Result |
| --- | --- |
| fmt, clippy `-D warnings` (stable) | clean |
| `cargo test --release` | 3 pass (the cropped row, raw pixels of a cropped row, the README) |
| Lockstep, `scripts/lockstep.py --cases 80` | **80 of 80 cases identical**: every value read with its time and the CPU's hold, every row's CRC-32 and the IRQ line, the final VRAM, SAT and registers; the cases cover both port widths, raw pixels, line lengths 1,364/1,365/1,400 and sync widths 200/237, the three dot clocks, 262/263 lines, every `vblank_dots` choice and both `dma_resumes` readings, a few hundred CPU accesses each over three frames |
| Seeded faults, `scripts/seeded_faults.py` | **36/36 caught** (three were missed by the first case table, which then gained high select bits, the 128 increment and a late display start; recorded here) |

One transcription bug was found by the lockstep before the first commit: the raw-pixel DISP range
panicked when the display width lay all in the pad (the reference's empty `range`); fixed.

The PC Engine boards run the crate again: pcengine-rust's ladder (277 cases against
pcengine-python) with the crate pinned, and the add-ons' (their docs/status.md).
