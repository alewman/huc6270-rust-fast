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
    ("BYR write does not reload the counter", "chip.rs", "            self.byr_written = true; // either byte: the next line takes BYR + 1", "            // fault"),
    ("only BYR's high byte reloads the counter", "chip.rs", "            self.byr_written = true; // either byte: the next line takes BYR + 1", "            self.byr_written = self.byr_written || msb;"),
    ("a BYR write shows without its + 1", "chip.rs", "            self.bg_y_offset = (base + 1) & 0x1FF;", "            self.bg_y_offset = (if self.byr_written { base } else { base + 1 }) & 0x1FF;"),
    ("a BYR write reloads every line after it", "chip.rs", "        self.byr_written = false;\n", ""),
    ("the first display line takes BYR + 1", "chip.rs", "            self.bg_y_offset = byr & 0x1FF;", "            self.bg_y_offset = (byr + 1) & 0x1FF;"),
    ("line step at the sync's fall", "sequencer.rs", "        let step_at = mclk + self.hsync_clocks;", "        let step_at = mclk;"),
    ("display start one character late", "sequencer.rs", "        let start = now + (self.regs.hds() + 1) * CHARACTER_DOTS * self.seq.divider;", "        let start = now + (self.regs.hds() + 2) * CHARACTER_DOTS * self.seq.divider;"),
    ("display one character narrower", "sequencer.rs", "        let width = (self.regs.hdw() + 1) * CHARACTER_DOTS * self.seq.divider;", "        let width = self.regs.hdw() * CHARACTER_DOTS * self.seq.divider;"),
    ("VDS counts one line fewer", "sequencer.rs", "                self.seq.lines_left = self.regs.vds() + 2; // [mfr: VPR \"N-2\"]", "                self.seq.lines_left = self.regs.vds() + 1;"),
    ("VDW counts one line more", "sequencer.rs", "                self.seq.lines_left = self.regs.vdw() + 1; // [mfr: VDW \"N-1\"]", "                self.seq.lines_left = self.regs.vdw() + 2;"),
    ("raster counter not reset before the display", "sequencer.rs", "            self.seq.rcr_count = 0; // [mfr: RCR] 64 on the line before the display period", "            // fault"),
    ("raster compare off by one", "chip.rs", "        if count == self.regs.rcr() - 0x40 && self.regs.cr() & r::CR_RASTER_IRQ != 0 {", "        if count == self.regs.rcr() - 0x41 && self.regs.cr() & r::CR_RASTER_IRQ != 0 {"),
    ("vblank ignores its enable", "chip.rs", "        if self.regs.cr() & r::CR_VBLANK_IRQ != 0 {", "        if true {"),
    ("vblank_lead taken as clocks", "sequencer.rs", "start - self.seq.vblank_lead * divider", "start - self.seq.vblank_lead"),
    ("vblank_lead in clocks of the 5 MHz dot", "sequencer.rs", "start - self.seq.vblank_lead * divider", "start - self.seq.vblank_lead * 4"),
    ("the blanking flag one dot late", "sequencer.rs", "pub const VBLANK_LEAD: i64 = 24;", "pub const VBLANK_LEAD: i64 = 23;"),
    ("the blanking flag tied to the sync, not to HDS", "sequencer.rs", "start - self.seq.vblank_lead * divider", "step_at - 16 * divider"),
    ("the blanking flag of a display that never starts lands lines later", "sequencer.rs", "            let when = if starts {\n                mclk.max(start - self.seq.vblank_lead * divider)\n            } else {\n                step_at\n            };", "            let when = mclk.max(start - self.seq.vblank_lead * divider);"),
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
    # the raster compare and the scroll's place (pcengine-python docs/raster-line.md)
    ("the scroll taken one dot late", "sequencer.rs", "pub const SCROLL_LATCH_DOTS: i64 = 34;", "pub const SCROLL_LATCH_DOTS: i64 = 33;"),
    ("the scroll's place in clocks, not dots", "sequencer.rs", "start - SCROLL_LATCH_DOTS * divider", "start - SCROLL_LATCH_DOTS * 4"),
    ("the scroll never taken before the line step", "sequencer.rs", "mclk.max(start - SCROLL_LATCH_DOTS * divider)", "step_at.max(start - SCROLL_LATCH_DOTS * divider)"),
    ("no scroll taken on a line whose display never starts", "sequencer.rs", "        self.seq.schedule(\n            latch_at,\n            if latch_at >= step_at {\n                Event::Latch\n            } else {\n                Event::EarlyLatch\n            },\n        );", "        if starts {\n            self.seq.schedule(\n                latch_at,\n                if latch_at >= step_at {\n                    Event::Latch\n                } else {\n                    Event::EarlyLatch\n                },\n            );\n        }"),
    ("the first display line not seen before the step", "sequencer.rs", "self.seq_latch(self.seq.vphase == VPhase::Vds && self.seq.lines_left <= 0);", "self.seq_latch(false);"),
    ("the first display line not seen after the step", "sequencer.rs", "self.seq_latch(self.seq.vphase == VPhase::Vdw && self.seq.display_count == 0);", "self.seq_latch(false);"),
    ("a scroll taken past the next sync asks about the next line", "sequencer.rs", "self.seq_latch(self.seq.vphase == VPhase::Vdw && self.seq.display_count == 0);", "self.seq_latch(if when < self.seq.origin + self.hsync_clocks { self.seq.vphase == VPhase::Vds && self.seq.lines_left <= 0 } else { self.seq.vphase == VPhase::Vdw && self.seq.display_count == 0 });"),
    ("the raster compare one dot late", "sequencer.rs", "pub const RASTER_COMPARE_DOTS: i64 = 15;", "pub const RASTER_COMPARE_DOTS: i64 = 14;"),
    ("the raster compare in clocks, not dots", "sequencer.rs", "now + width - RASTER_COMPARE_DOTS * self.seq.divider", "now + width - RASTER_COMPARE_DOTS * 4"),
    ("the raster compare tied to the sync, not to HDS", "sequencer.rs", "(now + width - RASTER_COMPARE_DOTS * self.seq.divider).max(now)", "(self.seq.origin + self.hsync_clocks + 96 + width - RASTER_COMPARE_DOTS * self.seq.divider).max(now)"),
    ("the raster compare tied to a 256-dot width, not to HDW", "sequencer.rs", "(now + width - RASTER_COMPARE_DOTS * self.seq.divider).max(now)", "(now + 256 * self.seq.divider - RASTER_COMPARE_DOTS * self.seq.divider).max(now)"),
    ("the raster compare as the sync falls", "sequencer.rs", "        self.seq.vsync_this_line = false;\n        let step_at", "        self.seq.vsync_this_line = false;\n        if self.seq.compare_owed {\n            self.seq.drop_events(Event::Raster);\n            self.seq_compare();\n        }\n        let step_at"),
    ("no raster compare on a line whose display never starts", "sequencer.rs", "        if self.seq.compare_owed {\n            // the last line", "        if false {\n            // the last line"),
    ("an overlong display compared twice", "sequencer.rs", "            self.seq.drop_events(Event::Raster);\n", ""),
    ("CR's layer bits taken at the display start", "sequencer.rs", "        self.seq.active_start = now;\n", "        self.seq.active_start = now;\n        self.seq.cr_cache = self.regs.cr();\n"),
    # item 8: the next event, which the board's horizon and wait skip use to park the CPU until a
    # raster interrupt, must not drop the raster event
    ("the next event forgets the sequence's raster", "sequencer.rs", "        self.events.first().map(|e| e.0)", "        self.events.iter().find(|e| e.2 != Event::Raster).map(|e| e.0)"),
    ('sprite fetch: SM 1 takes 8 dots', 'chip.rs', 'pub const SPRITE_FETCH_DOTS: [i64; 4] = [4, 4, 8, 16];', 'pub const SPRITE_FETCH_DOTS: [i64; 4] = [4, 8, 8, 16];'),
    ('sprite fetch: SM 2 takes 4 dots', 'chip.rs', 'pub const SPRITE_FETCH_DOTS: [i64; 4] = [4, 4, 8, 16];', 'pub const SPRITE_FETCH_DOTS: [i64; 4] = [4, 4, 4, 16];'),
    ('sprite fetch: SM 3 takes 8 dots', 'chip.rs', 'pub const SPRITE_FETCH_DOTS: [i64; 4] = [4, 4, 8, 16];', 'pub const SPRITE_FETCH_DOTS: [i64; 4] = [4, 4, 8, 8];'),
    ('sprite fetch: runs up to the display', 'chip.rs', 'let free = step + (self.regs.hds() + 1 - 2) * 8 * seq.divider;', 'let free = step + (self.regs.hds() + 1) * 8 * seq.divider;'),
    ('sprite fetch: always sixteen patterns', 'chip.rs', 'start.max((start + entries.len() as i64 * width).min(free))', 'start.max((start + 16 * width).min(free))'),
    ("sprite fetch: the sprite layer's bit not asked", 'chip.rs', 'if line.is_none() || self.regs.cr() & r::CR_SPRITES == 0 {', 'if line.is_none() {'),
    ('sprite fetch: a word left over by the display stored at its end', 'chip.rs', '            mclk = seq.active_end;\n        }\n        if mclk < seq.active_end {', '            return seq.active_end;\n        }\n        if mclk < seq.active_end {'),
    ('sprite fetch: the line shown, not the line to come', 'sequencer.rs', '            return (Some(self.seq.display_count + 1), step);', '            return (Some(self.seq.display_count), step);'),
    ('sprite fetch: none before display line 0', 'sequencer.rs', '            return (Some(0), step);', '            return (None, step);'),
    ('sprite fetch: one after the last display line', 'sequencer.rs', '        if self.seq.vphase == VPhase::Vdw && self.seq.lines_left > 0 {', '        if self.seq.vphase == VPhase::Vdw {'),
    ('sprite fetch: burst mode fetches', 'sequencer.rs', '        if self.seq.burst_mode {\n            return (None, step);\n        }', '        if false {\n            return (None, step);\n        }'),
    ("sprite fetch: the line's step not noticed", 'sequencer.rs', '            if self.seq.active_end <= step {', '            if false {'),
    ('sprite fetch: the coming step taken a line early', 'sequencer.rs', "            step += self.line_clocks; // the next line's, whose sync has not fallen", "            // the next line's, whose sync has not fallen"),
    ('sprite fetch: a step still to run counts as run', 'sequencer.rs', '        if !self.seq.events.iter().any(|e| e.2 == Event::Step) {', '        if true {'),
    ("sprite fetch: a step at the display's own end counts as still to run", 'sequencer.rs', '            if self.seq.active_end <= step {', '            if self.seq.active_end < step {'),
    ("sprite fetch: the blanking before line 0 counts line 1's sprites", 'sequencer.rs', '            return (Some(0), step);', '            return (Some(1), step);'),
    ("sprite fetch: the sprite layer's bit as the line took it", 'chip.rs', '        if line.is_none() || self.regs.cr() & r::CR_SPRITES == 0 {', '        if line.is_none() || self.seq.cr_cache & r::CR_SPRITES == 0 {'),
    ('sprite fetch: the access width as written, not as taken', 'chip.rs', 'let width = SPRITE_FETCH_DOTS[((self.mwr_cache >> 2) & 3) as usize] * seq.divider;', 'let width = SPRITE_FETCH_DOTS[((self.regs.mwr() >> 2) & 3) as usize] * seq.divider;'),
    ("sprite fetch: over after eight patterns' time", 'chip.rs', 'if (start + SPRITE_LIMIT as i64 * width).min(free) <= mclk {', 'if (start + 8 * width).min(free) <= mclk {'),
    ('sprite fetch: all 64 entries searched on a narrow display', 'chip.rs', 'let (entries, _) = self.scan_sprites(line.unwrap());', 'let (entries, _) = sprites::scan(&self.vram, VRAM_WORDS, &self.sat, line.unwrap(), self.mwr_cache, SPRITE_LIMIT, 64);'),
    ('VWR is not held', 'chip.rs', 'pub const HELD_REGISTERS: [usize; 3] = [r::MAWR, r::MARR, r::VRW];', 'pub const HELD_REGISTERS: [usize; 3] = [r::MAWR, r::MARR, r::MARR];'),
    ('MAWR is not held', 'chip.rs', 'pub const HELD_REGISTERS: [usize; 3] = [r::MAWR, r::MARR, r::VRW];', 'pub const HELD_REGISTERS: [usize; 3] = [r::MARR, r::MARR, r::VRW];'),
    ('MARR is not held', 'chip.rs', 'pub const HELD_REGISTERS: [usize; 3] = [r::MAWR, r::MARR, r::VRW];', 'pub const HELD_REGISTERS: [usize; 3] = [r::MAWR, r::VRW, r::VRW];'),
    ('only the high byte is held', 'chip.rs', '        if HELD_REGISTERS.contains(&register) {\n            if self.serve && self.bsy() {\n                // `data_access` would wait: the board serves it first (module notes); stop before', '        if msb && HELD_REGISTERS.contains(&register) {\n            if self.serve && self.bsy() {\n                // `data_access` would wait: the board serves it first (module notes); stop before'),
    ('every register is held', 'chip.rs', '        if HELD_REGISTERS.contains(&register) {\n            if self.serve && self.bsy() {\n                // `data_access` would wait: the board serves it first (module notes); stop before', '        if r::valid_register(register as u8) {\n            if self.serve && self.bsy() {\n                // `data_access` would wait: the board serves it first (module notes); stop before'),
    ('a word write is stored at the time it was asked for', 'chip.rs', '            mclk = self.data_access(mclk);\n        }\n        self.write(2, (value & 0xFF) as u8, mclk);', '            let _ = self.data_access(mclk);\n        }\n        self.write(2, (value & 0xFF) as u8, mclk);'),
    ('the 16-bit port does not run the chip up to the write first', 'chip.rs', '        self.catch_up(mclk);\n        let register = self.regs.select as usize;\n        if HELD_REGISTERS.contains(&register) {\n            if self.serve && self.bsy() {\n                // `data_access` would wait: the board serves it first; neither byte is written', '        let register = self.regs.select as usize;\n        if HELD_REGISTERS.contains(&register) {\n            if self.serve && self.bsy() {\n                // `data_access` would wait: the board serves it first; neither byte is written'),
    ('a data read waits for a pending write too', 'chip.rs', '        if self.pending_read.is_some() {\n            // The word the last MARR write or VRR read asked for is not in the buffer yet (it', '        if self.bsy() {\n            // The word the last MARR write or VRR read asked for is not in the buffer yet (it'),
    ('a low byte of MAWR or MARR is stored before the stop (Rust only)', 'chip.rs', '        if HELD_REGISTERS.contains(&register) {\n            if self.serve && self.bsy() {\n                // `data_access` would wait: the board serves it first (module notes); stop before\n                // anything changes so the byte is stored only when the access is made again\n                self.serve_wanted = true;\n                return;\n            }', '        if HELD_REGISTERS.contains(&register) {\n            if self.serve && self.bsy() {\n                // fault: the low byte of MAWR or MARR is stored before the stop\n                if !msb && (register == r::MAWR || register == r::MARR) {\n                    self.regs.set_byte(register, value, msb);\n                }\n                self.serve_wanted = true;\n                return;\n            }'),
]

EQUIVALENT: dict[str, str] = {
    "a low byte of MAWR or MARR is stored before the stop (Rust only)": (
        "the byte is stored again when the board makes the access again, and nothing reads "
        "MAWR or MARR while the CPU is held"
    ),
}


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
