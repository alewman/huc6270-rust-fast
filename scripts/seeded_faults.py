#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Seeded one-line faults in the crate, each run through `cargo test` and the lockstep.

A gate that cannot fail proves nothing (methodology, "Gates"). Each fault replaces one exact
fragment (it must occur once in its file) in a fresh copy of the crate (fresh timestamps, its own
target directory), builds it, runs `cargo test --release`, then the lockstep's cases against the
cached reference traces (`scripts/lockstep.py --reference-cache external/refcache`, which must have
run once). The fault is caught when either fails.

    nice taskset -c 0-19,21-31 python3 scripts/seeded_faults.py [--jobs 2] [--only N] [--cases 80]
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

# (name, file, old, new)
FAULTS = [
    ("register select keeps six bits", "chip.rs", "            self.regs.select = value & 0x1F;", "            self.regs.select = value & 0x3F;"),
    ("MAWR does not advance", "chip.rs", "            self.regs.value[r::MAWR] = address.wrapping_add(self.regs.increment());", "            self.regs.value[r::MAWR] = address;"),
    ("status read does not clear the flags (byte port)", "chip.rs", "            self.status &= !r::IRQ_BITS;\n            return value;\n        }\n        if port == 1 {", "            return value;\n        }\n        if port == 1 {"),
    ("writes to the mirrored half land in VRAM", "chip.rs", "            if (address as usize) < VRAM_WORDS {\n                // [hw] writes to the mirrored half are ignored", "            if true {\n                let address = address & 0x7FFF;"),
    ("increment table wrong", "regs.rs", "pub const INCREMENTS: [u16; 4] = [1, 32, 64, 128];", "pub const INCREMENTS: [u16; 4] = [1, 32, 64, 64];"),
    ("CPU slots every other dot shifted", "chip.rs", "pub const CPU_SLOTS: [&[i64]; 4] = [&[0, 2, 4, 6], &[2], &[2], &[]];", "pub const CPU_SLOTS: [&[i64]; 4] = [&[1, 3, 5, 7], &[2], &[2], &[]];"),
    ("BYR write does not reload the counter", "chip.rs", "            // [emu: MAME huc6270.cpp] either byte reloads the vertical scroll counter\n            self.bg_y_counter = (self.regs.value[r::BYR] & 0x1FF) as i64;", "            // fault"),
    ("line step at the sync's fall", "sequencer.rs", "        let step_at = mclk + self.hsync_clocks;", "        let step_at = mclk;"),
    ("display start one character late", "sequencer.rs", "        let start = now + (self.regs.hds() + 1) * CHARACTER_DOTS * self.seq.divider;", "        let start = now + (self.regs.hds() + 2) * CHARACTER_DOTS * self.seq.divider;"),
    ("display one character narrower", "sequencer.rs", "        let width = (self.regs.hdw() + 1) * CHARACTER_DOTS * self.seq.divider;", "        let width = self.regs.hdw() * CHARACTER_DOTS * self.seq.divider;"),
    ("VDS counts one line fewer", "sequencer.rs", "                self.seq.lines_left = self.regs.vds() + 2; // [mfr: VPR \"N-2\"]", "                self.seq.lines_left = self.regs.vds() + 1;"),
    ("VDW counts one line more", "sequencer.rs", "                self.seq.lines_left = self.regs.vdw() + 1; // [mfr: VDW \"N-1\"]", "                self.seq.lines_left = self.regs.vdw() + 2;"),
    ("raster counter not reset before the display", "sequencer.rs", "            self.seq.rcr_count = 0; // [mfr: RCR] 64 on the line before the display period", "            // fault"),
    ("raster compare off by one", "chip.rs", "        if count == self.regs.rcr() - 0x40 && self.regs.cr() & r::CR_RASTER_IRQ != 0 {", "        if count == self.regs.rcr() - 0x41 && self.regs.cr() & r::CR_RASTER_IRQ != 0 {"),
    ("vblank ignores its enable", "chip.rs", "        if self.regs.cr() & r::CR_VBLANK_IRQ != 0 {", "        if true {"),
    ("vblank_dots taken as characters", "sequencer.rs", "                Some(vblank_dots) => step_at + vblank_dots * divider,", "                Some(vblank_dots) => step_at + vblank_dots * 8 * divider,"),
    ("a cut display period has no vertical blanking", "sequencer.rs", "            self.seq.vblank_owed = true; // cut short", "            self.seq.vblank_owed = false; // cut short"),
    ("burst mode never taken", "sequencer.rs", "                let burst = self.regs.cr() & (r::CR_SPRITES | r::CR_BACKGROUND) == 0;", "                let burst = false;"),
    ("line_clocks ignored in the display end", "sequencer.rs", "        if start < self.seq.origin + self.line_clocks + self.hsync_clocks {", "        if start < self.seq.origin + 1365 + self.hsync_clocks {"),
    ("row length ignores line_clocks", "chip.rs", "        let dots = py_floordiv(self.line_clocks, seq.divider) as usize;", "        let dots = py_floordiv(1365, seq.divider) as usize;"),
    ("BAT palette nibble lost", "background.rs", "        let palette = (bat >> 8) & 0xF0;", "        let palette = 0;"),
    ("BXR fine scroll ignored", "background.rs", "    let mut skip = (x_offset & 7) as u32;", "    let mut skip = 0u32;"),
    ("sprite Y origin 63", "sprites.rs", "        let y = (w0 & 0x3FF) as i64 - 64;", "        let y = (w0 & 0x3FF) as i64 - 63;"),
    ("sprite X origin 33", "sprites.rs", "        let base_x = (w1 & 0x3FF) as i64 - 32;", "        let base_x = (w1 & 0x3FF) as i64 - 33;"),
    ("sprite priority ignored", "sprites.rs", "            if row[target] & 0x0F == 0 || value & 0x200 != 0 {", "            if row[target] & 0x0F == 0 {"),
    ("last sprite in the table wins", "sprites.rs", "    for entry in entries.iter().rev() {", "    for entry in entries.iter() {"),
    ("sprite limit 17", "sprites.rs", "pub const SPRITE_LIMIT: usize = 16;", "pub const SPRITE_LIMIT: usize = 17;"),
    ("VRAM DMA one word short", "dma.rs", "            if self.regs.value[r::LENR] == 0xFFFF {", "            if self.regs.value[r::LENR] == 0 {"),
    ("VRAM DMA done flag ignores DCR", "dma.rs", "                if dcr & 0x02 != 0 {", "                if true {"),
    ("SAT DMA done one line early", "dma.rs", "pub const SAT_LINES: i64 = 3;", "pub const SAT_LINES: i64 = 2;"),
    ("SAT DMA copies 255 words", "dma.rs", "        for i in 0..256u16 {", "        for i in 0..255u16 {"),
    ("word write is the MSB only", "chip.rs", "        self.write(2, (value & 0xFF) as u8, mclk);\n", ""),
    ("word read of VRR does not advance MARR", "chip.rs", "            self.regs.value[r::MARR] = self.regs.value[r::MARR].wrapping_add(self.regs.increment());\n            self.pending_read = Some(self.regs.value[r::MARR]);\n            self.schedule_commit(mclk);\n        }\n        value\n    }\n\n    /// A 16-bit access, `port_width = 16`: port 0", "            self.pending_read = Some(self.regs.value[r::MARR]);\n            self.schedule_commit(mclk);\n        }\n        value\n    }\n\n    /// A 16-bit access, `port_width = 16`: port 0"),
    ("word status read keeps the flags", "chip.rs", "            self.status &= !r::IRQ_BITS;\n            return value as u16;", "            return value as u16;"),
    ("DISP one dot late", "chip.rs", "            let low = first.max(0);", "            let low = first.max(0) + 1;"),
    ("the fork: bitplane 1 spread one bit too far", "background.rs", "            | (SPREAD[(w0 >> 8) as usize] << 1)", "            | (SPREAD[(w0 >> 8) as usize] << 2)"),
    ("the fork: the later of two events", "chip.rs", "        (Some(a), Some(b)) => Some(a.min(b)),", "        (Some(a), Some(b)) => Some(a.max(b)),"),
    ("DISP set without raw_pixels", "chip.rs", "        if self.raw_pixels {\n            // The DISP pin", "        if true {\n            // The DISP pin"),
]

EQUIVALENT: dict[str, str] = {}


def run_fault(index: int, fault: tuple[str, str, str, str], cases: int, timeout: int):
    name, file, old, new = fault
    with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR")) as work:
        work_path = Path(work)
        for part in ("src", "tests"):
            if (ROOT / part).exists():
                shutil.copytree(ROOT / part, work_path / part, copy_function=shutil.copyfile)
        # README.md: src/lib.rs includes it as a doctest (without it every fault would "fail")
        for part in ("Cargo.toml", "Cargo.lock", "README.md"):
            if (ROOT / part).exists():
                shutil.copyfile(ROOT / part, work_path / part)
        if file:
            target = work_path / "src" / file
            text = target.read_text()
            if text.count(old) != 1:
                return index, name, f"BAD FAULT: fragment found {text.count(old)} times"
            target.write_text(text.replace(old, new))
        env = dict(os.environ, CARGO_TARGET_DIR=str(work_path / "target"))
        try:
            build = subprocess.run(["cargo", "build", "--release", "-q"], cwd=work_path, env=env,
                                   capture_output=True, text=True, timeout=timeout)
            if build.returncode:
                return index, name, "caught: does not build"
            test = subprocess.run(["cargo", "test", "--release", "-q"], cwd=work_path, env=env,
                                  capture_output=True, text=True, timeout=timeout)
            if test.returncode:
                return index, name, "caught: cargo test"
            lock = subprocess.run(
                [sys.executable, str(ROOT / "scripts" / "lockstep.py"), "--cases", str(cases), "--jobs", "1",
                 "--quiet", "--reference-cache", str(ROOT / "external" / "refcache"),
                 "--rust", str(work_path / "target" / "release" / "huc6270-trace")],
                capture_output=True, text=True, timeout=timeout)
        except subprocess.TimeoutExpired:
            return index, name, "caught (timeout)"
        if lock.returncode == 0:
            return index, name, "MISSED"
        return index, name, "caught: lockstep " + lock.stdout.strip().splitlines()[-1]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--cases", type=int, default=80)
    parser.add_argument("--only", type=int, action="append")
    parser.add_argument("--timeout", type=int, default=1200)
    args = parser.parse_args()
    chosen = [(i, f) for i, f in enumerate(FAULTS, 1) if not args.only or i in args.only]
    _, _, baseline = run_fault(0, ("baseline", "", "", ""), args.cases, args.timeout)
    print(f" 0. baseline (no fault): {baseline}")
    if baseline != "MISSED":
        return 2
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        results = sorted(pool.map(lambda item: run_fault(*item, args.cases, args.timeout), chosen))
    caught = missed = equivalent = 0
    for index, name, verdict in results:
        if name in EQUIVALENT and verdict == "MISSED":
            verdict = f"equivalent: {EQUIVALENT[name]}"
            equivalent += 1
        elif verdict.startswith("caught"):
            caught += 1
        else:
            missed += 1
        print(f"{index:2d}. {name}: {verdict}")
    print(f"caught {caught}/{caught + missed}; equivalent (not counted) {equivalent}")
    return 0 if missed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
