// SPDX-License-Identifier: MIT
//! The reference's tests of the raster compare and the scroll's place, transcribed from
//! huc6270-python `tests/test_timing.py` and `tests/test_pictures.py` at `ee7c482` (the tests
//! that commit added or changed), with `tests/raster.py`'s sync generator. The crate's other
//! checks are the lockstep (`scripts/lockstep.py`) and the seeded faults.

use std::collections::HashMap;

use crate::chip::{Vdc, HSYNC_CLOCKS, LINE_CLOCKS};
use crate::regs as r;
use crate::sequencer::VBLANK_LEAD;

const FIRST_DOT: usize = 24; // (HDS 2 + 1) * 8 dots after the sync ends
const FIRST_LINE: i64 = 25; // the display period starts at frame line 25 (VSW $02, VDS $17)
const BLANK_TILE: u16 = 0x200; // VRAM $2000: zeros
const COLOURS: [u16; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
/// HDS 2 and HDW $1F at 4 clocks a dot: the end of the display width.
const DISPLAY_END: i64 = HSYNC_CLOCKS + (3 + 32) * 8 * 4;

/// The reference's `tests/raster.py`: the board's order of record (row end, line start, chip).
struct Raster {
    vdc: Vdc,
    divider: i64,
    frame_lines: i64,
    mclk: i64,
    line: i64, // the frame line now running
    frame: i64,
    rows: HashMap<(i64, i64), Vec<u16>>, // (frame, line) -> the line's row
    row_end: Option<i64>,
    row_of: Option<(i64, i64)>,
    next_line: i64,
}

impl Raster {
    fn new(vdc: Vdc, divider: i64, frame_lines: i64) -> Raster {
        let next_line = vdc.line_clocks;
        let mut raster = Raster {
            vdc,
            divider,
            frame_lines,
            mclk: 0,
            line: 0,
            frame: 0,
            rows: HashMap::new(),
            row_end: None,
            row_of: None,
            next_line,
        };
        let divider = raster.divider;
        raster.vdc.hsync(0, divider);
        raster
    }

    fn new_line(&mut self, at: i64) {
        self.vdc.catch_up(at);
        self.row_of = Some((self.frame, self.line));
        self.row_end = Some(at + self.vdc.hsync_clocks);
        self.line += 1;
        if self.line == self.frame_lines {
            self.line = 0;
            self.frame += 1;
        }
        self.next_line = at + self.vdc.line_clocks;
        let divider = self.divider;
        self.vdc.hsync(at, divider);
        if self.line == self.frame_lines - 3 {
            self.vdc.vsync();
        }
    }

    fn end_row(&mut self, at: i64) {
        self.vdc.catch_up(at - 1);
        let of = self.row_of.expect("a row ends after a line began");
        let dots = (self.vdc.line_clocks / self.divider) as usize;
        let row = self.vdc.pixel_row(dots);
        self.rows.insert(of, row);
        self.row_end = None;
    }

    fn run_to(&mut self, target: i64) {
        loop {
            let line_at = self.next_line;
            let row_at = self.row_end;
            let vdc_at = self.vdc.next_event();
            if let Some(row_at) =
                row_at.filter(|&r| r <= target && r <= line_at && vdc_at.is_none_or(|v| r <= v))
            {
                self.end_row(row_at);
            } else if line_at <= target && vdc_at.is_none_or(|v| line_at <= v) {
                self.new_line(line_at);
            } else if let Some(vdc_at) = vdc_at.filter(|&v| v <= target) {
                self.vdc.catch_up(vdc_at);
            } else {
                break;
            }
        }
        self.vdc.catch_up(target);
        self.mclk = self.mclk.max(target);
    }

    fn advance(&mut self, clocks: i64) {
        let target = self.mclk + clocks;
        self.run_to(target);
    }

    fn run_frames(&mut self, frames: i64) {
        let target = self.mclk + frames * self.frame_lines * self.vdc.line_clocks;
        self.run_to(target);
    }

    fn step_until(
        &mut self,
        mut predicate: impl FnMut(&Vdc) -> bool,
        limit: Option<i64>,
        step: i64,
    ) -> i64 {
        let end = self.mclk + limit.unwrap_or(2 * self.frame_lines * self.vdc.line_clocks);
        while self.mclk < end {
            self.advance(step);
            if predicate(&self.vdc) {
                return self.mclk;
            }
        }
        panic!("condition never became true");
    }

    fn line_and_offset(&self, mclk: i64) -> (i64, i64) {
        let absolute = mclk / self.vdc.line_clocks;
        let offset = mclk % self.vdc.line_clocks;
        (absolute % self.frame_lines, offset)
    }

    fn row(&mut self, line: i64, frame: i64) -> Vec<u16> {
        self.run_to((frame * 263 + line + 2) * LINE_CLOCKS);
        self.rows[&(frame, line)].clone()
    }
}

/// `ST0 #reg; ST1 #lsb; ST2 #msb`: select, then the LSB, then the MSB.
fn reg(vdc: &mut Vdc, register: usize, value: i64, mclk: i64) {
    vdc.write(0, register as u8, mclk);
    vdc.write(2, (value & 0xFF) as u8, mclk);
    vdc.write(3, ((value >> 8) & 0xFF) as u8, mclk);
}

/// The 256x224 mode of pcetech 7: HDS 2, HSW 2, HDE 4, HDW $1F, VDS $17, VSW $02, VDW $DF,
/// VCR $0C.
fn standard_display(vdc: &mut Vdc, cr: i64, mclk: i64) {
    reg(vdc, r::HSR, 0x0202, mclk);
    reg(vdc, r::HDR, 0x041F, mclk);
    reg(vdc, r::VPR, 0x1702, mclk);
    reg(vdc, r::VDW, 0x00DF, mclk);
    reg(vdc, r::VCR, 0x000C, mclk);
    reg(vdc, r::CR, cr, mclk);
}

fn make(cr: i64, vblank_lead: i64) -> Raster {
    let mut vdc = Vdc::new(None, vblank_lead, true);
    standard_display(&mut vdc, cr, 0);
    Raster::new(vdc, 4, 263)
}

// -- test_timing.py ----------------------------------------------------------------------------

#[test]
fn raster_compare_counts_from_40_at_the_first_display_line() {
    for offset in [0, 1, 10, 100] {
        let mut raster = make(0x00C0 | 0x0004, VBLANK_LEAD);
        reg(&mut raster.vdc, r::RCR, 0x40 + offset, 0);
        raster.run_frames(1);
        raster.vdc.status = 0;
        let when = raster.step_until(|vdc| vdc.status & r::RR != 0, None, 4);
        // The flag for line 25 rises as the display width of line 24 ends: 68 clocks before the
        // sync that begins line 25 (pcengine-python docs/raster-line.md).
        let (line, at) = raster.line_and_offset(when);
        assert_eq!(line, 25 + offset - 1, "offset {offset}");
        assert!(
            (at - DISPLAY_END + 15 * 4).abs() <= 4,
            "offset {offset}: at {at}"
        );
    }
}

/// Clocks from the start of a line to the raster flag, for the line it is raised in.
fn flag_at(hsr: i64, hdr: i64, divider: i64, cr: i64, rcr: i64) -> (i64, i64) {
    let mut vdc = Vdc::new(None, VBLANK_LEAD, true);
    standard_display(&mut vdc, cr, 0);
    reg(&mut vdc, r::HSR, hsr, 0);
    reg(&mut vdc, r::HDR, hdr, 0);
    reg(&mut vdc, r::RCR, rcr, 0);
    let mut raster = Raster::new(vdc, divider, 263);
    raster.run_frames(1);
    raster.vdc.status = 0;
    let when = raster.step_until(|vdc| vdc.status & r::RR != 0, None, 1);
    raster.line_and_offset(when)
}

#[test]
fn the_raster_flag_rises_15_dots_before_the_display_width_ends() {
    // OBSERVED, pcengine-python docs/raster-line.md: tied to the display's end, in dots.
    for (hsr, hdr, divider) in [
        (0x0202, 0x041F, 4),
        (0x0502, 0x041F, 4), // HDS moves the display, and the flag with it
        (0x0206, 0x141F, 4), // HSW and HDE do not
        (0x0202, 0x0C17, 4),
        (0x0502, 0x0427, 3),
        (0x0B02, 0x043F, 2),
    ] {
        let end = HSYNC_CLOCKS + ((hsr >> 8) + 1 + (hdr & 0x7F) + 1) * 8 * divider;
        // a wide line's end can pass the next sync
        let line = (end - 15 * divider).div_euclid(LINE_CLOCKS);
        let at = (end - 15 * divider).rem_euclid(LINE_CLOCKS);
        assert_eq!(
            flag_at(hsr, hdr, divider, 0x00C4, 0x50),
            (25 + 0x10 - 1 + line, at),
            "hsr {hsr:#06x} hdr {hdr:#06x} divider {divider}"
        );
    }
}

#[test]
fn the_raster_flag_has_the_same_place_in_blanking_and_in_burst_mode() {
    let at = DISPLAY_END - 15 * 4;
    assert_eq!(
        flag_at(0x0202, 0x041F, 4, 0x00C4, 0x40 + 0xE8),
        (25 + 0xE8 - 1, at)
    );
    assert_eq!(
        flag_at(0x0202, 0x041F, 4, 0x0004, 0x50),
        (25 + 0x10 - 1, at)
    );
}

#[test]
fn a_display_that_runs_past_the_next_step_or_never_starts_is_compared_by_that_step() {
    // A choice: one compare a line, whatever the horizontal registers hold.
    for (hsr, hdr) in [(0x0202, 0x042F), (0x7F02, 0x041F)] {
        assert_eq!(
            flag_at(hsr, hdr, 4, 0x00C4, 0x50),
            (25 + 0x10, HSYNC_CLOCKS),
            "hsr {hsr:#06x} hdr {hdr:#06x}"
        );
    }
}

#[test]
fn an_rcr_write_is_compared_only_if_it_lands_before_the_flags_place() {
    for (early, seen) in [(8, true), (-8, false)] {
        let mut raster = make(0x00C4, VBLANK_LEAD);
        reg(&mut raster.vdc, r::RCR, 0x3FF, 0);
        raster.run_to((263 + 60) * LINE_CLOCKS + DISPLAY_END - 15 * 4 - early);
        let now = raster.mclk;
        raster.vdc.read(0, now);
        let now = raster.mclk;
        reg(&mut raster.vdc, r::RCR, 0x40 + 61 - 25, now);
        raster.advance(LINE_CLOCKS * 3);
        assert_eq!(raster.vdc.status & r::RR != 0, seen, "early {early}");
    }
}

#[test]
fn a_read_between_the_raster_and_the_blanking_flag_takes_the_first_alone() {
    // Gradius (PC Engine Mini): RCR names the line on which the vertical blanking begins, and the
    // handler reads the status about 176 clocks after the raster flag. The read must leave the
    // blanking flag for a second interrupt.
    let mut raster = make(0x00C8 | 0x0004, VBLANK_LEAD);
    reg(&mut raster.vdc, r::RCR, 0x40 + 0xE0, 0);
    raster.run_frames(1);
    raster.vdc.status = 0;
    raster.step_until(|vdc| vdc.irq1(), None, 1);
    raster.advance(176);
    let now = raster.mclk;
    assert_eq!(raster.vdc.read(0, now) & r::IRQ_BITS, r::RR);
    raster.advance(200);
    let now = raster.mclk;
    assert_eq!(raster.vdc.read(0, now) & r::IRQ_BITS, r::VD);
}

#[test]
fn a_flag_is_never_lost_to_a_read_near_it() {
    // OBSERVED at every CPU phase on two detectors: a read returns the flag, or leaves it.
    let place = 24 * LINE_CLOCKS + 263 * LINE_CLOCKS + DISPLAY_END - 15 * 4;
    for offset in -3..4 {
        let mut raster = make(0x00C4, VBLANK_LEAD);
        reg(&mut raster.vdc, r::RCR, 0x40, 0);
        raster.run_to(place - 100);
        let now = raster.mclk;
        raster.vdc.read(0, now);
        raster.run_to(place + offset);
        let now = raster.mclk;
        let first = raster.vdc.read(0, now) & r::RR;
        raster.advance(20);
        assert_eq!(first != 0, offset >= 0, "offset {offset}");
        let now = raster.mclk;
        assert_eq!(
            raster.vdc.read(0, now) & r::RR != 0,
            offset < 0,
            "offset {offset}"
        );
    }
}

#[test]
fn raster_146_interrupts_at_line_24_of_the_next_frame() {
    let mut raster = make(0x00C0 | 0x0004, VBLANK_LEAD);
    reg(&mut raster.vdc, r::RCR, 0x146, 0);
    raster.run_frames(1);
    raster.vdc.status = 0;
    let when = raster.step_until(|vdc| vdc.status & r::RR != 0, None, 4);
    let absolute = when / LINE_CLOCKS;
    let at = when % LINE_CLOCKS;
    // for line 24: as the display width of line 23 ends
    assert!(
        absolute - 263 * 2 == 23 && (at - DISPLAY_END + 15 * 4).abs() <= 4,
        "absolute {absolute} at {at}"
    );
}

// -- the vertical blanking flag's place (adadbe0) ---------------------------------------------

/// (line, clocks from the sync's fall) of the vertical blanking flag.
fn vblank_at(hds: i64, divider: i64, vblank_lead: i64) -> (i64, i64) {
    let mut vdc = Vdc::new(None, vblank_lead, true);
    standard_display(&mut vdc, 0x00C8, 0);
    reg(&mut vdc, r::HSR, hds << 8 | 2, 0);
    let mut raster = Raster::new(vdc, divider, 263);
    raster.run_frames(1);
    raster.vdc.status = 0;
    let when = raster.step_until(|vdc| vdc.status & r::VD != 0, None, 1);
    raster.line_and_offset(when)
}

#[test]
fn the_blanking_flag_rises_24_dots_before_the_display_start() {
    // What it hangs from is OBSERVED on two detectors; the 24 is FITTED to Covell's photographs,
    // which have HDS 0 at divider 4: 173 clocks after the sync falls (pcengine-python
    // docs/raster-line.md).
    for divider in [4, 3, 2] {
        for hds in [0, 1, 2, 5, 11] {
            let at = HSYNC_CLOCKS + ((hds + 1) * 8 - 24) * divider;
            assert_eq!(
                vblank_at(hds, divider, VBLANK_LEAD),
                (25 + 0xDF + 1, at),
                "hds {hds} divider {divider}"
            );
            if (hds, divider) == (0, 4) {
                assert_eq!(at, 173);
            }
        }
    }
}

#[test]
fn vblank_lead_counts_dots_back_from_the_display_start() {
    for lead in [0, 1, 26] {
        assert_eq!(
            vblank_at(2, 4, lead),
            (249, HSYNC_CLOCKS + (24 - lead) * 4),
            "lead {lead}"
        );
    }
}

#[test]
fn a_display_that_never_starts_still_has_its_blanking_on_its_line() {
    // A choice, as for the scroll: at the line step.
    let mut raster = make(0x00C8 | 0x0004, VBLANK_LEAD);
    raster.run_to((263 + 249) * LINE_CLOCKS - 300);
    raster.vdc.status = 0;
    let now = raster.mclk;
    reg(&mut raster.vdc, r::HSR, 0x7F02, now);
    let when = raster.step_until(|vdc| vdc.status & r::VD != 0, None, 1);
    assert_eq!(when, (263 + 249) * LINE_CLOCKS + HSYNC_CLOCKS);
}

// -- test_pictures.py --------------------------------------------------------------------------

/// `rows`: 8 lists of 8 pixel values (0-15), planar as pcetech 5.2.
fn put_tile(vdc: &mut Vdc, tile: usize, rows: &[[u16; 8]; 8]) {
    let base = tile * 16;
    for (y, pixels) in rows.iter().enumerate() {
        let mut planes = [0u16; 4];
        for (x, &value) in pixels.iter().enumerate() {
            for (plane, p) in planes.iter_mut().enumerate() {
                if value >> plane & 1 != 0 {
                    *p |= 1 << (7 - x);
                }
            }
        }
        vdc.vram[base + y] = planes[0] | (planes[1] << 8);
        vdc.vram[base + y + 8] = planes[2] | (planes[3] << 8);
    }
}

fn make_pictures(cr: i64) -> Raster {
    let mut vdc = Vdc::new(None, VBLANK_LEAD, true);
    for word in vdc.vram.iter_mut().take(32 * 32) {
        *word = BLANK_TILE;
    }
    vdc.vram[0] = 0x3000 | 0x100; // BAT (0, 0): palette 3, tile $100
    let mut rows = [[0u16; 8]; 8];
    for (y, line) in rows.iter_mut().enumerate() {
        for (c, pixel) in line.iter_mut().enumerate() {
            *pixel = (COLOURS[c] + y as u16) & 15;
        }
    }
    put_tile(&mut vdc, 0x100, &rows);
    standard_display(&mut vdc, cr, 0);
    Raster::new(vdc, 4, 263)
}

/// Clocks from the sync's fall to the moment a line's scroll is taken.
fn scroll_place(hds: i64, divider: i64) -> i64 {
    HSYNC_CLOCKS + ((hds + 1) * 8 - 34) * divider
}

/// The line of the first tile that a row shows (None for the blank tile).
fn tile_line(line: &[u16]) -> Option<i64> {
    let first = line[FIRST_DOT];
    if first == 0 {
        None
    } else {
        Some(((first - 1) & 15) as i64)
    }
}

#[test]
fn a_byr_write_during_the_display_shows_as_byr_plus_one_on_the_next_line() {
    // [mfr: BYR "valid with the next scanning line (BYR+1)"]
    let mut raster = make_pictures(0x00C0);
    raster.run_to((263 + FIRST_LINE + 26) * LINE_CLOCKS + 600); // inside display line 26
    let now = raster.mclk;
    reg(&mut raster.vdc, r::BYR, 4, now);
    let row = raster.row(FIRST_LINE + 27, 1);
    let expected: Vec<u16> = COLOURS.iter().map(|&c| 0x30 | (c + 5) & 15).collect();
    assert_eq!(&row[FIRST_DOT..FIRST_DOT + 8], &expected[..]);
}

#[test]
fn the_two_bytes_of_byr_around_the_line_step_still_show_byr_plus_one() {
    // Pac-Land and Power League II write the low byte before the end of the sync and the high byte
    // after it. The scroll of that line is taken before both here, so the next line shows BYR + 1;
    // the high byte must not take the + 1 away (pcengine-python docs/raster-line.md).
    let mut raster = make_pictures(0x00C0);
    let start = (263 + FIRST_LINE + 26) * LINE_CLOCKS;
    raster.vdc.write(0, r::BYR as u8, 0);
    raster.run_to(start + HSYNC_CLOCKS - 8);
    let now = raster.mclk;
    raster.vdc.write(2, 4, now);
    raster.run_to(start + HSYNC_CLOCKS + 16);
    let now = raster.mclk;
    raster.vdc.write(3, 0, now);
    let row = raster.row(FIRST_LINE + 27, 1);
    assert_eq!(tile_line(&row), Some(5));
}

#[test]
fn every_moment_of_a_byr_write_shows_byr_plus_one_and_one_place_divides_the_lines() {
    // OBSERVED on both detectors: no phase of the line shows BYR without its + 1.
    let point = scroll_place(2, 4);
    let mut points: Vec<i64> = (0..LINE_CLOCKS).step_by(91).collect();
    points.extend([point - 1, point, point + 1]);
    for at in points {
        let mut raster = make_pictures(0x00C0);
        let start = (263 + FIRST_LINE + 26) * LINE_CLOCKS;
        raster.run_to(start + at);
        let now = raster.mclk;
        reg(&mut raster.vdc, r::BYR, 2, now);
        // the write is served after the events of its own clock
        let changed = if at < point { 26 } else { 27 };
        let row = raster.row(FIRST_LINE + changed, 1);
        assert_eq!(tile_line(&row), Some(3), "at {at}");
        let row = raster.row(FIRST_LINE + changed + 1, 1);
        assert_eq!(tile_line(&row), Some(4), "at {at}");
    }
}

#[test]
fn a_half_written_byr_across_the_scrolls_place_shows_its_low_byte_first() {
    // The low byte alone is a write: the line takes it with the old high byte.
    let mut raster = make_pictures(0x00C0);
    reg(&mut raster.vdc, r::BYR, 0x100, 0);
    let start = (263 + FIRST_LINE + 26) * LINE_CLOCKS;
    raster.run_to(start + scroll_place(2, 4) - 20);
    let now = raster.mclk;
    raster.vdc.write(0, r::BYR as u8, now);
    raster.vdc.write(2, 2, now);
    raster.run_to(start + scroll_place(2, 4) + 20);
    let now = raster.mclk;
    raster.vdc.write(3, 0, now);
    raster.run_to(start + LINE_CLOCKS - 100);
    assert_eq!(raster.vdc.bg_y_offset, 0x103);
    raster.run_to(start + 2 * LINE_CLOCKS - 100);
    assert_eq!(raster.vdc.bg_y_offset, 0x003);
}

#[test]
fn byr_written_before_the_display_shows_itself_on_the_first_line() {
    // The + 1 is for a write during the display; the first line starts at BYR [mfr], also when the
    // write lands on that very line, before its scroll is taken.
    for at in [-5 * LINE_CLOCKS, scroll_place(2, 4) - 4] {
        let mut raster = make_pictures(0x00C0);
        raster.run_to((263 + FIRST_LINE) * LINE_CLOCKS + at);
        let now = raster.mclk;
        reg(&mut raster.vdc, r::BYR, 2, now);
        let row = raster.row(FIRST_LINE, 1);
        assert_eq!(tile_line(&row), Some(2), "at {at}");
        let row = raster.row(FIRST_LINE + 1, 1);
        assert_eq!(tile_line(&row), Some(3), "at {at}");
    }
}

#[test]
fn the_first_line_starts_at_byr_whether_its_scroll_comes_before_or_after_the_step() {
    // HDS 2 puts the scroll's place before the end of the sync, HDS 5 after it.
    for hds in [2, 5] {
        let mut raster = make_pictures(0x00C0);
        reg(&mut raster.vdc, r::HSR, (hds << 8) | 2, 0);
        reg(&mut raster.vdc, r::BYR, 2, 0);
        raster.run_to((263 + FIRST_LINE) * LINE_CLOCKS + 700);
        assert_eq!(raster.vdc.bg_y_offset, 2, "hds {hds}");
        raster.advance(LINE_CLOCKS);
        assert_eq!(raster.vdc.bg_y_offset, 3, "hds {hds}");
    }
}

#[test]
fn the_display_starts_at_byr_at_every_hds() {
    // From HDS 39 at 5 MHz the scroll's place is past the next line's sync. No known game sets
    // it; the rule covers it (a review of 2026-12-23 found the first line one BYR late there).
    for hds in [2, 5, 38, 39, 40, 41] {
        let mut vdc = Vdc::new(None, VBLANK_LEAD, true);
        standard_display(&mut vdc, 0x00C8, 0);
        reg(&mut vdc, r::HSR, hds << 8 | 2, 0);
        reg(&mut vdc, r::BYR, 0x55, 0);
        let mut raster = Raster::new(vdc, 4, 263);
        raster.run_frames(1);
        // Each line's scroll is taken before its display start; the offset at the display start
        // is the one that line is drawn with.
        let mut drawn = Vec::new();
        for n in 0..4i64 {
            let line = 263 + FIRST_LINE + n;
            raster.run_to(line * LINE_CLOCKS + HSYNC_CLOCKS + (hds + 1) * 8 * 4);
            drawn.push(raster.vdc.bg_y_offset);
        }
        assert_eq!(drawn, vec![0x55, 0x56, 0x57, 0x58], "hds {hds}");
    }
}

#[test]
fn bxr_and_the_layer_bits_are_taken_with_the_scroll() {
    // OBSERVED: one place for BYR, BXR and CR's layer bits.
    for (early, changed) in [(4, 26), (-4, 27)] {
        for (register, value) in [(r::BXR, 8), (r::CR, 0x0040)] {
            let mut raster = make_pictures(0x00C0);
            for (i, word) in raster.vdc.vram.iter_mut().enumerate().take(32 * 32) {
                *word = if i % 32 == 0 {
                    0x3000 | 0x100
                } else {
                    BLANK_TILE
                };
            }
            raster.run_to((263 + FIRST_LINE + 26) * LINE_CLOCKS + scroll_place(2, 4) - early);
            let now = raster.mclk;
            reg(&mut raster.vdc, register, value, now);
            let row = raster.row(FIRST_LINE + changed - 1, 1);
            assert!(
                tile_line(&row).is_some(),
                "early {early} register {register}"
            );
            let row = raster.row(FIRST_LINE + changed, 1);
            assert!(
                tile_line(&row).is_none(),
                "early {early} register {register}"
            );
        }
    }
}

#[test]
fn the_scrolls_place_follows_hds_in_dots() {
    for (hds, divider) in [(5, 4), (5, 3), (0x0B, 2)] {
        for (early, seen) in [(1, true), (-1, false)] {
            let mut vdc = Vdc::new(None, VBLANK_LEAD, true);
            standard_display(&mut vdc, 0x00C8, 0);
            reg(&mut vdc, r::HSR, (hds << 8) | 2, 0);
            let mut raster = Raster::new(vdc, divider, 263);
            let start = (263 + FIRST_LINE + 26) * LINE_CLOCKS;
            raster.run_to(start + scroll_place(hds, divider) - early);
            let now = raster.mclk;
            reg(&mut raster.vdc, r::BXR, 77, now);
            raster.run_to(start + LINE_CLOCKS - 100);
            assert_eq!(
                raster.vdc.bg_x_offset == 77,
                seen,
                "hds {hds} divider {divider} early {early}"
            );
        }
    }
}

#[test]
fn a_display_that_never_starts_still_counts_its_lines() {
    // A choice: the scroll is taken once a line even when HDS puts the display past the line.
    let mut raster = make_pictures(0x00C0);
    raster.run_to((263 + FIRST_LINE + 5) * LINE_CLOCKS - 300);
    let now = raster.mclk;
    reg(&mut raster.vdc, r::HSR, 0x7F02, now);
    raster.run_to((263 + FIRST_LINE + 8) * LINE_CLOCKS - 300);
    let now = raster.mclk;
    reg(&mut raster.vdc, r::HSR, 0x0202, now);
    let row = raster.row(FIRST_LINE + 32, 1);
    assert!(tile_line(&row).is_none()); // past the tile
    assert_eq!(raster.vdc.bg_y_offset, 33);
}
