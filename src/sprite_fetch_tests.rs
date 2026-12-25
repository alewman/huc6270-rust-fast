// SPDX-License-Identifier: MIT
//! The CPU's wait while the next line's sprite patterns are fetched, in its two halves: when the
//! VRAM is taken, and which accesses are held. Transcribed from huc6270-python
//! `tests/test_sprite_fetch.py` at `49ea495` (23 test functions, 55 with their parameters), with
//! `tests/raster.py`'s sync generator.
//!
//! What the expected values rest on: 4, 4, 8 and 16 dots a pattern and the two characters left free
//! before the display are Hudson's manual (DOC: MWR table (b), 2.4.1 (6)). That the CPU waits, that the
//! fetch begins at the display's end and which bytes are held are Mesen2's (OBSERVED: pcengine-python
//! docs/sprite-fetch.md). Beetle PCE has no such wait, and no console has judged it: a console that
//! disagrees makes these tests wrong, not the console.
//!
//! Times are master clocks from the fall of the sync of the line whose display has just been shown;
//! the line lasts 1365. Worked out by hand: display end = 237 + (HDS + 1 + HDW + 1) * 8 * divider.

use crate::chip::Vdc;
use crate::regs as r;
use crate::sequencer::VBLANK_LEAD;

const FIRST_LINE: i64 = 25; // the frame line of display line 0 (VSW $02, VDS $17)
const END: i64 = 1357; // the display's end in the standard mode (HDS 2, HDW $1F, 5 MHz)
const STEP: i64 = 1365 + 237; // the next line's step

/// The reference's `tests/raster.py`: the board's order of record (row end, line start, chip).
struct Raster {
    vdc: Vdc,
    divider: i64,
    frame_lines: i64,
    mclk: i64,
    line: i64, // the frame line now running
    frame: i64,
    row_end: Option<i64>,
    row_of: Option<(i64, i64)>,
    next_line: i64,
    fail_on_serve: bool,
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
            row_end: None,
            row_of: None,
            next_line,
            fail_on_serve: false,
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
        let _ = self.vdc.pixel_row(dots);
        self.row_end = None;
        self.row_of = Some(of);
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
                if self.vdc.next_event() == Some(vdc_at) {
                    panic!("the VDC's next event did not move past {vdc_at}");
                }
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

    /// `serve(vdc)` of the reference's test: while a word is pending, run the board to the
    /// pending word's commit (or the next line if that comes first), and return the clock then.
    fn serve(&mut self) -> i64 {
        let start = self.mclk;
        let limit = start + 8 * self.frame_lines * self.vdc.line_clocks;
        while self.vdc.bsy() {
            let next_event = self
                .vdc
                .next_event()
                .expect("a pending word has a commit time");
            let target = self.next_line.min(next_event);
            if target <= self.mclk {
                panic!("the board's serve makes no progress at {}", self.mclk);
            }
            self.run_to(target);
            if self.mclk > limit {
                panic!("the board's serve did not end a pending word");
            }
        }
        self.mclk
    }

    fn write(&mut self, held: &mut Vec<i64>, offset: u32, value: u8, at: i64) {
        let mut mclk = at;
        loop {
            self.vdc.serve_wanted = false;
            self.vdc.write(offset, value, mclk);
            if !self.vdc.serve_wanted {
                return;
            }
            self.vdc.serve_wanted = false;
            if self.fail_on_serve {
                panic!("the board was asked to serve a word already stored");
            }
            let served = self.serve();
            if served > mclk {
                held.push(served - mclk);
            }
            mclk = served.max(mclk);
        }
    }

    fn read(&mut self, held: &mut Vec<i64>, offset: u32, at: i64) -> u8 {
        let mut mclk = at;
        loop {
            self.vdc.serve_wanted = false;
            let value = self.vdc.read(offset, mclk);
            if !self.vdc.serve_wanted {
                return value;
            }
            self.vdc.serve_wanted = false;
            if self.fail_on_serve {
                panic!("the board was asked to serve a word already stored");
            }
            let served = self.serve();
            if served > mclk {
                held.push(served - mclk);
            }
            mclk = served.max(mclk);
        }
    }

    fn write16(&mut self, held: &mut Vec<i64>, port: u32, value: u16, at: i64) {
        let mut mclk = at;
        loop {
            self.vdc.serve_wanted = false;
            self.vdc.write16(port, value, mclk);
            if !self.vdc.serve_wanted {
                return;
            }
            self.vdc.serve_wanted = false;
            if self.fail_on_serve {
                panic!("the board was asked to serve a word already stored");
            }
            let served = self.serve();
            if served > mclk {
                held.push(served - mclk);
            }
            mclk = served.max(mclk);
        }
    }
}

fn line_at(line: i64) -> i64 {
    (263 + FIRST_LINE + line) * 1365
}

fn setup_reg(vdc: &mut Vdc, register: usize, value: i64, mclk: i64) {
    vdc.write(0, register as u8, mclk);
    vdc.write(2, (value & 0xFF) as u8, mclk);
    vdc.write(3, ((value >> 8) & 0xFF) as u8, mclk);
}

/// `ST0 #reg; ST1 #lsb; ST2 #msb`: select, then the LSB, then the MSB.
fn reg(raster: &mut Raster, held: &mut Vec<i64>, register: usize, value: i64, mclk: i64) {
    raster.write(held, 0, register as u8, mclk);
    raster.write(held, 2, (value & 0xFF) as u8, mclk);
    raster.write(held, 3, ((value >> 8) & 0xFF) as u8, mclk);
}

/// The 256x224 mode of pcetech 7: HDS 2, HSW 2, HDE 4, HDW $1F, VDS $17, VSW $02, VDW $DF,
/// VCR $0C.
fn setup_standard_display(vdc: &mut Vdc, cr: i64, mclk: i64) {
    setup_reg(vdc, r::HSR, 0x0202, mclk);
    setup_reg(vdc, r::HDR, 0x041F, mclk);
    setup_reg(vdc, r::VPR, 0x1702, mclk);
    setup_reg(vdc, r::VDW, 0x00DF, mclk);
    setup_reg(vdc, r::VCR, 0x000C, mclk);
    setup_reg(vdc, r::CR, cr, mclk);
}

#[derive(Clone, Copy)]
struct Opts {
    patterns: i64,
    wide: bool,
    top: i64,
    hsr: i64,
    hdr: i64,
    divider: i64,
    mwr: i64,
    cr: i64,
    port_width: u8,
}

impl Default for Opts {
    fn default() -> Opts {
        Opts {
            patterns: 16,
            wide: false,
            top: 64,
            hsr: 0x0202,
            hdr: 0x041F,
            divider: 4,
            mwr: 0,
            cr: 0x00C0,
            port_width: 8,
        }
    }
}

/// A display with `patterns` patterns on lines `top` to `top` + 63, one frame run, and a board
/// that keeps the lines coming while the CPU is held. `held` collects the waits.
fn make(opts: Opts) -> (Raster, Vec<i64>) {
    let mut vdc = Vdc::new(None, VBLANK_LEAD, true);
    vdc.serve = true;
    let count = if opts.wide {
        opts.patterns / 2
    } else {
        opts.patterns
    };
    for i in 0..count {
        let i = i as usize;
        vdc.sat[4 * i] = (64 + opts.top) as u16;
        vdc.sat[4 * i + 1] = 32;
        vdc.sat[4 * i + 2] = 0x0200;
        vdc.sat[4 * i + 3] = 0x3000 | if opts.wide { 0x100 } else { 0 };
    }
    setup_standard_display(&mut vdc, opts.cr, 0);
    setup_reg(&mut vdc, r::HSR, opts.hsr, 0);
    setup_reg(&mut vdc, r::HDR, opts.hdr, 0);
    setup_reg(&mut vdc, r::MWR, opts.mwr, 0);
    let mut raster = Raster::new(vdc, opts.divider, 263);
    raster.run_frames(1);
    raster.vdc.port_width = opts.port_width;
    (raster, Vec::new())
}

fn word_written(raster: &mut Raster, held: &mut Vec<i64>, at: i64) {
    raster.run_to(at);
    raster.write(held, 0, r::VRW as u8, at);
    raster.write(held, 2, 0x34, at);
    raster.write(held, 3, 0x12, at);
}

/// A word written `at` clocks into display line `line`: when it reaches the VRAM.
fn let_go(raster: &mut Raster, held: &mut Vec<i64>, line: i64, at: i64) -> i64 {
    let zero = line_at(line);
    word_written(raster, held, zero + at);
    let mut steps = 0;
    while raster.vdc.bsy() {
        steps += 1;
        if steps > 100_000 {
            panic!("the word never reached the VRAM");
        }
        if let Some(t) = raster.vdc.next_event() {
            if t <= raster.mclk {
                panic!(
                    "the VDC's next event is due at {t}, not run at {}",
                    raster.mclk
                );
            }
        }
        let next = raster.mclk + 1;
        raster.run_to(next);
    }
    raster.mclk - zero
}

// -- the window -----------------------------------------------------------------------------------

#[test]
fn the_fetch_takes_its_dots_for_each_pattern_from_the_displays_end() {
    #[allow(clippy::type_complexity)]
    let cases: [(i64, bool, i64, i64); 12] = [
        (1, false, 0x0, END + 16),
        (8, false, 0x0, END + 8 * 16),
        (12, false, 0x0, END + 12 * 16),
        (12, true, 0x0, END + 12 * 16),
        (15, false, 0x0, END + 15 * 16),
        (16, false, 0x0, END + 16 * 16),
        (20, false, 0x0, END + 16 * 16), // 16 at most
        (16, false, 0x4, END + 16 * 16),
        (6, false, 0x8, END + 6 * 32),
        (3, false, 0xC, END + 3 * 64),
        // cut two characters before the display: 1365 + 237 + 3 * 32 - 2 * 32
        (16, false, 0x8, 1634),
        (8, false, 0xC, 1634),
    ];
    for (patterns, wide, mwr, end) in cases {
        let (mut raster, mut held) = make(Opts {
            patterns,
            wide,
            mwr,
            ..Opts::default()
        });
        assert_eq!(
            let_go(&mut raster, &mut held, 80, END),
            end,
            "patterns {patterns} wide {wide} mwr {mwr:#x}"
        );
    }
}

#[test]
fn the_fetch_hangs_from_the_displays_end_at_any_geometry() {
    let cases: [(i64, i64, i64, i64, i64); 7] = [
        (0x0002, 0x061F, 4, 1293, 1293 + 256),
        (0x0502, 0x011F, 4, 1453, 1453 + 256),
        (0x0202, 0x0221, 4, 1421, 1634), // cut
        (0x0102, 0x0123, 4, 1453, 1602), // cut: HDS 1, two characters, so to the step
        (0x0002, 0x0124, 4, 1453, 1570), // cut before the step: HDS 0
        (0x0503, 0x0627, 3, 1341, 1341 + 192),
        (0x0B02, 0x043F, 2, 1453, 1453 + 128),
    ];
    for (hsr, hdr, divider, display_end, end) in cases {
        let (mut raster, mut held) = make(Opts {
            hsr,
            hdr,
            divider,
            ..Opts::default()
        });
        assert_eq!(
            let_go(&mut raster, &mut held, 80, display_end + 2),
            end,
            "hsr {hsr:#06x} hdr {hdr:#06x} divider {divider}"
        );
    }
}

#[test]
fn before_and_after_the_fetch_the_blanking_is_the_cpus() {
    let end = END + 8 * 16;
    let (mut raster, mut held) = make(Opts {
        patterns: 8,
        ..Opts::default()
    });
    assert_eq!(let_go(&mut raster, &mut held, 80, end - 1), end);
    assert_eq!(let_go(&mut raster, &mut held, 81, end), end);
    assert_eq!(let_go(&mut raster, &mut held, 82, end + 40), end + 40);
    assert_eq!(let_go(&mut raster, &mut held, 83, 260), 260); // after the step, the fetch over
}

#[test]
fn a_word_from_the_end_of_the_display_waits_through_the_fetch() {
    let (mut raster, mut held) = make(Opts {
        patterns: 8,
        mwr: 1,
        ..Opts::default()
    }); // VM 1: the CPU's last slot is dots 2 and 3 of the cycle
    assert_eq!(let_go(&mut raster, &mut held, 80, END - 8), END + 8 * 16);
}

#[test]
fn the_line_to_come_counts_and_not_the_line_shown() {
    let (mut raster, mut held) = make(Opts {
        patterns: 16,
        ..Opts::default()
    }); // on display lines 64 to 127
    assert_eq!(let_go(&mut raster, &mut held, 62, END), END);
    assert_eq!(let_go(&mut raster, &mut held, 63, END), END + 256);
    assert_eq!(let_go(&mut raster, &mut held, 126, END), END + 256);
    assert_eq!(let_go(&mut raster, &mut held, 127, END), END);
}

#[test]
fn the_blanking_before_the_first_line_has_a_fetch_and_the_one_after_the_last_has_none() {
    let (mut raster, mut held) = make(Opts {
        top: 0,
        ..Opts::default()
    });
    assert_eq!(let_go(&mut raster, &mut held, -2, END), END);
    assert_eq!(let_go(&mut raster, &mut held, -1, END), END + 256);
    let (mut raster, mut held) = make(Opts {
        top: 192,
        ..Opts::default()
    }); // display lines 192 to 255; the display ends with 223
    assert_eq!(let_go(&mut raster, &mut held, 222, END), END + 256);
    assert_eq!(let_go(&mut raster, &mut held, 223, END), END);
}

#[test]
fn a_fetch_that_runs_past_the_line_step_still_holds_the_vram() {
    let (mut raster, mut held) = make(Opts {
        mwr: 8,
        ..Opts::default()
    });
    assert_eq!(let_go(&mut raster, &mut held, 80, 1365 + 237 + 1), 1634); // display line 81 has had its step
    assert_eq!(let_go(&mut raster, &mut held, 126, 1365 + 237 + 1), 1634); // 127, not yet 128
    assert_eq!(
        let_go(&mut raster, &mut held, 127, 1365 + 237 + 1),
        1365 + 237 + 1
    ); // 128 has no sprites
}

#[test]
fn a_display_as_long_as_the_line_waits_for_the_line_to_come() {
    // VM 3 leaves the CPU no slot in the display, so a word waits to its end, which is the step
    // itself. The fetch then has one character's time: two are left free before the display.
    for hdr in [0x0428, 0x0440] {
        for at in [800, 1365 + 100, STEP - 1, STEP] {
            let (mut raster, mut held) = make(Opts {
                hdr,
                mwr: 3,
                ..Opts::default()
            });
            assert_eq!(
                let_go(&mut raster, &mut held, 62, at),
                STEP,
                "hdr {hdr:#06x} at {at}"
            );
            assert_eq!(
                let_go(&mut raster, &mut held, 63, at),
                STEP + 32,
                "hdr {hdr:#06x} at {at}"
            );
            assert_eq!(
                let_go(&mut raster, &mut held, 126, at),
                STEP + 32,
                "hdr {hdr:#06x} at {at}"
            );
            assert_eq!(
                let_go(&mut raster, &mut held, 127, at),
                STEP,
                "hdr {hdr:#06x} at {at}"
            );
        }
    }
}

#[test]
fn a_display_as_long_as_the_line_before_the_first_line_and_after_the_last() {
    let (mut raster, mut held) = make(Opts {
        top: 0,
        hdr: 0x0428,
        mwr: 3,
        ..Opts::default()
    });
    assert_eq!(let_go(&mut raster, &mut held, -1, STEP - 1), STEP - 1); // no display is on: the VRAM is free
    assert_eq!(let_go(&mut raster, &mut held, -1, STEP), STEP + 32);
    let (mut raster, mut held) = make(Opts {
        top: 192,
        hdr: 0x0428,
        mwr: 3,
        ..Opts::default()
    });
    assert_eq!(let_go(&mut raster, &mut held, 222, 800), STEP + 32);
    assert_eq!(let_go(&mut raster, &mut held, 223, 800), STEP);
}

#[test]
fn the_blanking_before_the_first_line_counts_that_lines_sprites() {
    let (mut raster, mut held) = make(Opts {
        top: 1,
        ..Opts::default()
    }); // on lines 1 to 64
    assert_eq!(let_go(&mut raster, &mut held, -1, END), END);
    assert_eq!(let_go(&mut raster, &mut held, 0, END), END + 256);
}

#[test]
fn a_narrow_display_counts_only_the_sprites_it_searches() {
    // 16 characters: 2 * 16 + 1 = 33 entries of the table at SM 0 [mfr: 2.4.1 (6)]
    let end = 237 + (3 + 16) * 32;
    let (mut raster, mut held) = make(Opts {
        patterns: 0,
        hdr: 0x040F,
        ..Opts::default()
    });
    for entry in 30..40usize {
        for (i, word) in [64 + 64, 32, 0x0200, 0x3000].into_iter().enumerate() {
            raster.vdc.sat[4 * entry + i] = word;
        }
    }
    assert_eq!(let_go(&mut raster, &mut held, 80, end), end + 3 * 16); // 30, 31 and 32
}

#[test]
fn the_access_width_counts_as_the_vertical_blanking_took_it() {
    let (mut raster, mut held) = make(Opts {
        patterns: 8,
        ..Opts::default()
    });
    raster.run_to(line_at(70));
    let at = raster.mclk;
    reg(&mut raster, &mut held, r::MWR, 0x0C, at); // SM 3 [mfr: MWR: valid at the vertical blanking]
    assert_eq!(let_go(&mut raster, &mut held, 80, END), END + 8 * 16);
}

#[test]
fn a_word_late_in_a_long_fetch_still_waits() {
    let (mut raster, mut held) = make(Opts::default());
    assert_eq!(let_go(&mut raster, &mut held, 80, END + 200), END + 256);
    assert_eq!(let_go(&mut raster, &mut held, 81, END + 255), END + 256);
}

#[test]
fn the_sprite_layers_bit_counts_as_it_is_when_the_word_comes() {
    // HYPOTHESIS: where the chip takes it for the fetch is not known (sprite_fetch_end)
    for (before, after, end) in [(0xC0, 0x80, END), (0x80, 0xC0, END + 256)] {
        let (mut raster, mut held) = make(Opts {
            cr: before,
            ..Opts::default()
        });
        raster.run_to(line_at(80) + 700); // in the display of the line before the fetch
        let at = raster.mclk;
        reg(&mut raster, &mut held, r::CR, after, at);
        assert_eq!(
            let_go(&mut raster, &mut held, 80, END),
            end,
            "before {before:#x} after {after:#x}"
        );
    }
}

#[test]
fn the_fetch_needs_the_sprite_layer_and_not_the_background() {
    for (cr, end) in [(0x0040, END + 256), (0x0080, END), (0x0000, END)] {
        let (mut raster, mut held) = make(Opts {
            cr,
            ..Opts::default()
        });
        assert_eq!(let_go(&mut raster, &mut held, 80, END), end, "cr {cr:#x}");
    }
}

#[test]
fn burst_mode_fetches_nothing_even_if_the_sprites_are_enabled_in_it() {
    let (mut raster, mut held) = make(Opts {
        cr: 0,
        ..Opts::default()
    }); // the frame began with both layers off
    raster.run_frames(1);
    raster.run_to(line_at(263 + 70));
    let at = raster.mclk;
    reg(&mut raster, &mut held, r::CR, 0x00C0, at);
    assert_eq!(let_go(&mut raster, &mut held, 263 + 80, END), END);
}

// -- which accesses are held ----------------------------------------------------------------------

#[test]
fn either_byte_of_the_vram_registers_waits_for_the_pending_word() {
    for register in [r::VRW, r::MAWR, r::MARR] {
        for port in [2u32, 3u32] {
            let (mut raster, mut held) = make(Opts {
                patterns: 8,
                ..Opts::default()
            });
            let zero = line_at(80);
            word_written(&mut raster, &mut held, zero + END);
            assert!(held.is_empty(), "the first word is taken at once"); // the first word is taken at once
            raster.run_to(zero + END + 20);
            let at = raster.mclk;
            raster.write(&mut held, 0, register as u8, at);
            assert!(
                held.is_empty() && raster.vdc.bsy(),
                "register {register} port {port}"
            ); // selecting a register does not wait
            raster.write(&mut held, port, 0x05, at);
            assert_eq!(held, vec![8 * 16 - 20], "register {register} port {port}");
        }
    }
}

#[test]
fn a_status_read_and_a_register_outside_the_vram_port_do_not_wait() {
    let (mut raster, mut held) = make(Opts {
        patterns: 8,
        ..Opts::default()
    });
    let zero = line_at(80);
    word_written(&mut raster, &mut held, zero + END);
    assert!(raster.read(&mut held, 0, zero + END + 10) & r::BSY != 0);
    reg(&mut raster, &mut held, r::BXR, 0x0123, zero + END + 12);
    reg(&mut raster, &mut held, 0x12, 0x0010 & 0xFF, zero + END + 14);
    assert!(held.is_empty() && raster.vdc.bsy());
}

#[test]
fn a_low_byte_held_leaves_the_words_whole() {
    let (mut raster, mut held) = make(Opts {
        patterns: 8,
        ..Opts::default()
    });
    let zero = line_at(80);
    reg(&mut raster, &mut held, r::MAWR, 0x0700, zero);
    word_written(&mut raster, &mut held, zero + END);
    raster.write(&mut held, 2, 0x78, zero + END + 15);
    assert_eq!(raster.vdc.vram[0x700], 0x1234);
    let at = raster.mclk + 45;
    raster.write(&mut held, 3, 0x56, at);
    raster.advance(4);
    assert_eq!(raster.vdc.vram[0x701], 0x5678);
    assert_eq!(held, vec![8 * 16 - 15]);
}

#[test]
fn a_read_waits_for_the_fetch_to_end() {
    let (mut raster, mut held) = make(Opts {
        patterns: 8,
        ..Opts::default()
    });
    let zero = line_at(80);
    raster.vdc.vram[0x0700] = 0xBEEF;
    raster.run_to(zero + END);
    reg(&mut raster, &mut held, r::MARR, 0x0700, zero + END);
    raster.write(&mut held, 0, r::VRW as u8, zero + END);
    assert_eq!(raster.read(&mut held, 2, zero + END + 30), 0xEF);
    assert_eq!(held, vec![8 * 16 - 30]);
}

#[test]
fn a_data_reads_low_byte_does_not_wait_for_a_pending_write() {
    let (mut raster, mut held) = make(Opts {
        patterns: 8,
        ..Opts::default()
    });
    let zero = line_at(80);
    raster.vdc.vram[0x0700] = 0xBEEF;
    reg(&mut raster, &mut held, r::MARR, 0x0700, zero);
    raster.run_to(zero + END); // the word is in the buffer by now
    word_written(&mut raster, &mut held, zero + END);
    assert_eq!(raster.read(&mut held, 2, zero + END + 30), 0xEF);
    assert!(held.is_empty() && raster.vdc.bsy());
}

#[test]
fn the_16_bit_port_asks_for_no_wait_once_the_word_is_stored() {
    let (mut raster, mut held) = make(Opts {
        patterns: 8,
        port_width: 16,
        ..Opts::default()
    });
    let zero = line_at(80);
    raster.run_to(zero + END);
    raster.write(&mut held, 0, r::VRW as u8, zero + END);
    raster.write16(&mut held, 2, 0x1234, zero + END);
    assert!(raster.vdc.bsy());
    raster.fail_on_serve = true;
    raster.write16(&mut held, 2, 0x5678, zero + END + 8 * 16 + 10); // nothing has run the chip up to here
}

#[test]
fn the_16_bit_port_waits_once_and_stores_after_the_wait() {
    let (mut raster, mut held) = make(Opts {
        patterns: 8,
        port_width: 16,
        ..Opts::default()
    });
    let zero = line_at(80);
    raster.run_to(zero + END);
    raster.write16(&mut held, 0, r::MAWR as u16, zero + END);
    raster.write16(&mut held, 2, 0x0700, zero + END);
    raster.write16(&mut held, 0, r::VRW as u16, zero + END);
    raster.write16(&mut held, 2, 0x1234, zero + END);
    raster.write16(&mut held, 2, 0x5678, zero + END + 10);
    assert!(!raster.vdc.bsy()); // let go with the VRAM free, so the second word is stored at once
    assert_eq!(held, vec![8 * 16 - 10]);
    assert_eq!(
        (raster.vdc.vram[0x700], raster.vdc.vram[0x701]),
        (0x1234, 0x5678)
    );
}
