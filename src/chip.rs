// SPDX-License-Identifier: MIT
//! The HuC6270 VDC as the CPU sees it: the bus port, VRAM access, status, IRQ1 (`chip.py`).
//!
//! Milestone 1 scope (the reference's docs/handoff-brief.md): timing, status/IRQ and the VRAM port
//! with no tiles. Background and DMA are M2, sprites M3. The registers they will use are stored
//! already.
//!
//! Instances, not module state: a SuperGrafx has two, a PC-FX may one day pin this package.
//!
//! Bus ($FF:0000-03FF, 4-byte mirror) [hw: pcetech 5]:
//!     $0  write: register select (low 5 bits); read: status
//!     $1  unused, reads 0
//!     $2  data LSB     $3  data MSB
//!
//! Provisional (U1, tier 5): the VDC's CPU access schedule in active display. Hudson's table and
//! MacDonald's give the mode-0 slot order (CPU, BAT, CPU, ?, CPU, CG0, CPU, CG1) but not the
//! phase against the line. A VRAM data access made during the display width is *accepted* at once
//! and *committed* at the next CPU slot of an 8-dot cycle counted from the display start; BSY
//! (status bit 6) is set until then; a second data access while one is pending holds the CPU
//! (RDY) until the first commits. Mednafen instead charges a statistical 1-cycle penalty (C4).
//!
//! In the blanking before a display line the sprite pattern fetch takes the VRAM the same way
//! (`Vdc.sprite_fetch_end`). What carries it: DOC for the slots taken from the CPU, OBSERVED on
//! Mesen2 for the wait and its start. Beetle PCE has no such wait; no console has been asked.
//!
//! Rust (issue 0004, the board's wait): the reference's `serve` is a callable that runs the whole
//! board from inside an access. Here it is a flag set by the board; an access that would wait with
//! it set *stops* (`serve_wanted`, answering $FF), the board serves the chip and makes the decode
//! again (sockets.rs, `VdcAccess`). An access stops before it changes anything the board can see:
//! `read` before the buffer is taken; `write` before the register is told apart (MAWR, MARR or
//! VWR, either byte: the byte is stored when the access is made again); `write16` before its low
//! byte. The `hold` callable is an accumulator (`take_hold`).
use serde::{Deserialize, Serialize};

use crate::dma::DmaEngine;
use crate::regs as r;
use crate::sequencer::{Event, Sequencer, VPhase};
use crate::sprites::SPRITE_LIMIT;
use crate::{background, py_floordiv, sprites, RandomBits};

/// [hw: pcetech 5] 64 KiB; the upper half of the 128 KiB space mirrors it
pub const VRAM_WORDS: usize = 0x8000;

/// The line geometry of the PC Engine's sync generator, the defaults of `line_clocks` and
/// `hsync_clocks`. They are the board's values, not the chip's (the VCE drives /HSYN and /VSYN
/// [doc: PCEdev wiki, VDC pinout]); the evidence is pcengine-python's machine.py: [emu: MAME
/// huc6260.cpp (BSD-3-Clause, Wilbert Pol) "A full line lasts 1365 master cycles", "HSync is low
/// for 237 and high for 1128 master cycles"; doc: PCEdev wiki "Timing"]. Emulator tier for the
/// sync's width (U19 there). pcfx-python reads the same two values for the HuC6261 (OBSERVED: MAME).
pub const LINE_CLOCKS: i64 = 1365;
pub const HSYNC_CLOCKS: i64 = 237;

/// DISP (pin 27 [doc: PC-FX_Info, HuC6270-Pinout.png]) in a raw pixel (`raw_pixels`): set on the
/// dots of the display width of a display line. Bits 7-0 are VD7-VD0 and bit 8 SP8G, as in every
/// row.
pub const DISP: u16 = 0x200;

/// What a board supplies besides the wiring (the reference's keyword arguments `line_clocks`,
/// `hsync_clocks`, `port_width`, `raw_pixels`); `Default` is the PC Engine's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VdcOptions {
    pub line_clocks: i64,
    pub hsync_clocks: i64,
    pub port_width: u8,
    pub raw_pixels: bool,
}

impl Default for VdcOptions {
    fn default() -> VdcOptions {
        VdcOptions {
            line_clocks: LINE_CLOCKS,
            hsync_clocks: HSYNC_CLOCKS,
            port_width: 8,
            raw_pixels: false,
        }
    }
}

fn default_line_clocks() -> i64 {
    LINE_CLOCKS
}

fn default_hsync_clocks() -> i64 {
    HSYNC_CLOCKS
}

fn default_port_width() -> u8 {
    8
}

/// [hw: pcetech 5.1 register $09] CPU slots within the 8-dot cycle, by VRAM access mode
/// (MWR D1-D0): mode 0 "CPU BAT CPU ??? CPU CG0 CPU CG1", modes 1 and 2 "BAT CPU CG0 CG1" over
/// two dots each, mode 3 none for the CPU (four-dot accesses, BAT then CG).
pub const CPU_SLOTS: [&[i64]; 4] = [&[0, 2, 4, 6], &[2], &[2], &[]];

/// [mfr: MWR table (b)] dots of the horizontal blanking that one sprite pattern takes, by sprite
/// access width (MWR D3-D2): four words of one dot; two of two dots (SM 1, half the planes); four of
/// two dots; the same of four dots, over two character cycles.
pub const SPRITE_FETCH_DOTS: [i64; 4] = [4, 4, 8, 16];

/// The registers whose writes wait for a VRAM access still pending, either byte. OBSERVED on
/// Mesen2, byte by byte (pcengine-python docs/sprite-fetch.md); Beetle PCE could not be asked there.
pub const HELD_REGISTERS: [usize; 3] = [r::MAWR, r::MARR, r::VRW];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vdc {
    /// The board's sync generator: master clocks per line, and the width of the horizontal sync
    /// at the start of each line (`LINE_CLOCKS`, `HSYNC_CLOCKS`: the PC Engine's values).
    /// Configuration, not state (Rust: not in a save state, so the PC Engine's states keep their
    /// bytes; a board keeps its own across a load, as with `serve`).
    #[serde(skip, default = "default_line_clocks")]
    pub line_clocks: i64,
    #[serde(skip, default = "default_hsync_clocks")]
    pub hsync_clocks: i64,
    /// The 8/16 pin [doc: PC-FX_Info, HuC6270-Pinout.png, pin 22]: 8 = byte ports (`read`,
    /// `write`, the PC Engine), 16 = word ports (`read16`, `write16`, the PC-FX).
    #[serde(skip, default = "default_port_width")]
    pub port_width: u8,
    /// `pixel_row` with the DISP pin as bit 9 (the PC-FX's HuC6261 is given the pins); false (the
    /// PC Engine) gives the nine bits VD0-VD7 + SP8G alone, as the VCE takes them.
    #[serde(skip)]
    pub raw_pixels: bool,
    pub regs: r::VdcRegisters,
    held: i64,
    pub vram: Vec<u16>,
    pub sat: Vec<u16>,
    pub status: u8,
    /// master-clock time of the sequencer event being handled
    pub now: i64,
    pub seq: Sequencer,
    pub dma: DmaEngine,
    /// The background's scroll [mfr: BXR, BYR], taken once a line (`latch_scroll`).
    pub(crate) bg_x_offset: i64, // the offsets the line being drawn was taken with
    /// also the vertical scroll counter: it counts where it is taken
    pub(crate) bg_y_offset: i64,
    /// since the scroll was last taken
    pub(crate) byr_written: bool,
    /// MWR bits 6-0 as the last vertical blanking took them
    pub(crate) mwr_cache: u16,
    pub(crate) row: Option<Vec<u16>>,
    pub(crate) sprite_entries: Vec<sprites::Entry>,
    /// A pending CPU VRAM write: (address, word)
    pub(crate) pending_write: Option<(u16, u16)>,
    pub(crate) pending_read: Option<u16>,
    pub(crate) commit_at: i64,
    /// The board's wait (issue 0004; the reference's `serve`): set by the board on its VDCs.
    /// Unset (a VDC on its own, with no sync to deliver), a wait runs the chip's own events
    /// (`wait_alone`). Wiring, not state: not in a save state, and a loaded state keeps it.
    #[serde(skip)]
    pub serve: bool,
    /// An access stopped at its wait for the board to serve this chip (see the module's notes).
    #[serde(skip)]
    pub serve_wanted: bool,
}

/// The earlier of two optional times.
#[inline]
fn earlier(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, None) => a,
        (None, b) => b,
    }
}

impl Vdc {
    /// The reference's defaults: `vblank_lead = 24` (`VBLANK_LEAD`), `dma_resumes = true`; the
    /// board options the PC Engine's (`with_options` for others).
    pub fn new(power_on: Option<&mut dyn RandomBits>, vblank_lead: i64, dma_resumes: bool) -> Vdc {
        Vdc::with_options(power_on, vblank_lead, dma_resumes, VdcOptions::default())
    }

    /// `new` with the board's options (the reference's `line_clocks`, `hsync_clocks`,
    /// `port_width`, `raw_pixels`).
    pub fn with_options(
        power_on: Option<&mut dyn RandomBits>,
        vblank_lead: i64,
        dma_resumes: bool,
        options: VdcOptions,
    ) -> Vdc {
        assert!(
            options.port_width == 8 || options.port_width == 16,
            "port_width is the 8/16 pin: 8 or 16, not {}",
            options.port_width
        );
        // U7: zeros by default, random on request.
        let (vram, sat) = match power_on {
            None => (vec![0; VRAM_WORDS], vec![0; 256]),
            Some(rng) => {
                let vram = (0..VRAM_WORDS)
                    .map(|_| rng.getrandbits(16) as u16)
                    .collect();
                let sat = (0..256).map(|_| rng.getrandbits(16) as u16).collect();
                (vram, sat)
            }
        };
        Vdc {
            line_clocks: options.line_clocks,
            hsync_clocks: options.hsync_clocks,
            port_width: options.port_width,
            raw_pixels: options.raw_pixels,
            regs: r::VdcRegisters::new(),
            held: 0,
            vram,
            sat,
            status: 0,
            now: 0,
            seq: Sequencer::new(vblank_lead),
            dma: DmaEngine::new(dma_resumes),
            bg_x_offset: 0,
            bg_y_offset: 0,
            byr_written: false,
            mwr_cache: 0,
            row: None,
            sprite_entries: Vec::new(),
            pending_write: None,
            pending_read: None,
            commit_at: 0,
            serve: false,
            serve_wanted: false,
        }
    }

    /// The master clocks the accesses since the last call asked the CPU to wait (the
    /// reference's `hold` callable, summed).
    pub fn take_hold(&mut self) -> i64 {
        std::mem::take(&mut self.held)
    }

    /// The fork: a hold is waiting for `take_hold`.
    #[inline]
    pub fn holding(&self) -> bool {
        self.held != 0
    }

    fn hold(&mut self, clocks: i64) {
        self.held += clocks;
    }

    // -- outputs --------------------------------------------------------------------------------

    /// The /IRQ pin: held until the status port is read.
    #[inline]
    pub fn irq1(&self) -> bool {
        self.status & r::IRQ_BITS != 0
    }

    #[inline]
    pub fn bsy(&self) -> bool {
        self.pending_write.is_some() || self.pending_read.is_some()
    }

    /// The fork: the earliest of the three by hand (the base board folds an array of options
    /// through an iterator, which the compiler does not flatten).
    #[inline]
    pub fn next_event(&self) -> Option<i64> {
        earlier(
            earlier(self.seq_next_event(), self.commit_event()),
            self.dma_next_event(),
        )
    }

    #[inline]
    fn commit_event(&self) -> Option<i64> {
        if self.bsy() {
            Some(self.commit_at)
        } else {
            None
        }
    }

    pub fn catch_up(&mut self, mclk: i64) {
        loop {
            let seq_t = self.seq_next_event();
            let dma_t = self.dma_next_event();
            let commit_t = self.commit_event();
            let due = earlier(earlier(seq_t, dma_t), commit_t).filter(|&t| t <= mclk);
            let Some(t) = due else {
                self.dma_advance(mclk);
                return;
            };
            if dma_t == Some(t) {
                self.dma_advance(t);
            } else if commit_t == Some(t) && seq_t.is_none_or(|seq_t| t <= seq_t) {
                self.commit_pending();
            } else {
                self.dma_advance(t);
                self.seq_run_to(t);
            }
        }
    }

    // -- the sync generator's calls (the VCE's line clock) ----------------------------------------

    pub fn hsync(&mut self, mclk: i64, divider: i64) {
        self.seq_hsync(mclk, divider);
    }

    /// The VCE's vertical sync falls (after this line's `hsync`).
    pub fn vsync(&mut self) {
        self.seq_vsync();
    }

    // -- events from the sequencer ----------------------------------------------------------------

    pub(crate) fn vblank_test(&mut self) {
        if self.regs.cr() & r::CR_VBLANK_IRQ != 0 {
            self.status |= r::VD;
        }
    }

    pub(crate) fn raster_test(&mut self, count: i64) {
        // [hw: pcetech 5.1] RCR is compared with the line counted from $40 at the first active
        // line; values outside $40-$146 never match.
        if count == self.regs.rcr() - 0x40 && self.regs.cr() & r::CR_RASTER_IRQ != 0 {
            self.status |= r::RR;
        }
    }

    /// The line step (the end of the horizontal sync).
    pub(crate) fn line_begins(&mut self) {
        self.row = None; // the last line's row has been taken; this line's is drawn anew
    }

    /// The first line of the display period.
    pub(crate) fn display_period_starts(&mut self) {
        self.display_started();
    }

    /// Once a line, before the display start (sequencer.rs `SCROLL_LATCH_DOTS`): the offsets
    /// this line is drawn with. Across: BXR [mfr: "valid with the next scanning line"]. Down: BYR
    /// on the display's first line; BYR + 1 after a write to either of its bytes [mfr: "valid
    /// with the next scanning line (BYR+1)"]; else one more than the last line. The count and the
    /// taking are one event, so no write can fall between them and lose its + 1 (OBSERVED on two
    /// detectors: pcengine-python docs/raster-line.md). BXR has 10 bits and BYR 9 [mfr: register
    /// figures].
    pub(crate) fn latch_scroll(&mut self, first_line: bool) {
        let byr = self.regs.value[r::BYR] as i64;
        self.bg_x_offset = (self.regs.value[r::BXR] & 0x3FF) as i64;
        if first_line {
            self.bg_y_offset = byr & 0x1FF;
        } else {
            let base = if self.byr_written {
                byr
            } else {
                self.bg_y_offset
            };
            self.bg_y_offset = (base + 1) & 0x1FF;
        }
        self.byr_written = false;
    }

    /// The vertical blanking period begins: the VD flag, the MWR fields that change only now
    /// [mfr: MWR VM, SM, SCREEN "valid at the beginning of a vertical blanking period"; CM is
    /// taken at each line], and the sprite-table transfer [mfr: DVSSR note (b)].
    pub(crate) fn vblank_begins(&mut self) {
        self.vblank_test();
        self.mwr_cache = self.regs.mwr() & 0x7F;
        self.display_ended();
    }

    /// The sprites of display line `line`, fetched in the blanking before it [mfr: 2.4.1 (6),
    /// status OR]. The manual's table limits both steps by the horizontal registers:
    ///
    /// - SAT entries searched: all 64 when the display is 32 characters or wider (d = HDW + 1
    ///   >= 32), else 2d + 1 with sprite access width 1 or 2 (SM 0, 1), 2d with SM 2, 3;
    /// - patterns fetched: 2(e - 2) with SM 0 or 1, e - 2 with SM 2, (e - 2) / 2 with SM 3, at
    ///   most 16, where e = HDE + HSW + HDS + 3 is the blanking in characters.
    ///
    /// A sprite that is searched but not fetched sets OR (the manual's second case), as a 17th
    /// does (the first). Counted in 16-dot patterns (a 32-wide sprite is two), as `sprites::scan`
    /// counts them: a reading of "number of sprites", provisional.
    pub(crate) fn fetch_sprites(&mut self, line: i64) {
        let regs = &self.regs;
        let e = regs.hde() + (regs.value[r::HSR] & 0x1F) as i64 + regs.hds() + 3;
        let fetched = [2 * (e - 2), 2 * (e - 2), e - 2, py_floordiv(e - 2, 2)]
            [((self.mwr_cache >> 2) & 3) as usize];
        let fetched = fetched.min(SPRITE_LIMIT as i64).max(0) as usize;
        let (mut entries, mut overflow) = self.scan_sprites(line);
        if entries.len() > fetched {
            entries.truncate(fetched);
            overflow = true;
        }
        self.sprite_entries = entries;
        if overflow && self.regs.cr() & r::CR_OVERFLOW_IRQ != 0 {
            self.status |= r::OR;
        }
    }

    /// The patterns that `line` asks for, 16 at most, among the entries searched, and whether
    /// there were more: before the blanking's length cuts them (`fetch_sprites`).
    fn scan_sprites(&self, line: i64) -> (Vec<sprites::Entry>, bool) {
        let mwr = self.mwr_cache | (self.regs.mwr() & 0x80);
        let d = self.regs.hdw() + 1;
        let searched = if d >= 32 {
            64
        } else if ((mwr >> 2) & 3) < 2 {
            2 * d + 1
        } else {
            2 * d
        };
        sprites::scan(
            &self.vram,
            VRAM_WORDS,
            &self.sat,
            line,
            mwr,
            SPRITE_LIMIT,
            searched as usize,
        )
    }

    pub(crate) fn collision_hit(&mut self) {
        if self.regs.cr() & r::CR_COLLISION_IRQ != 0 {
            self.status |= r::CR_FLAG;
        }
    }

    pub(crate) fn display_started(&mut self) {
        self.dma_display_started(self.now);
    }

    pub(crate) fn display_ended(&mut self) {
        self.dma_display_ended(self.now);
    }

    pub(crate) fn burst_began(&mut self) {
        self.dma_advance(self.now);
    }

    /// The 9-bit pixels of this line, drawn as the display width begins (M2: background only;
    /// the sprites are M3). [hw: pcetech 5.2, 6] Backdrop (background colour 0, $000) inside the
    /// width if either layer is on, overscan (sprite colour 0, $100) otherwise and outside.
    ///
    /// The row is the `line_clocks` master clocks from the end of the horizontal sync, one entry
    /// per dot. With `raw_pixels` the dots of the display width also carry DISP (bit 9).
    pub(crate) fn render_line(&mut self) {
        let seq = &self.seq;
        let dots = py_floordiv(self.line_clocks, seq.divider) as usize;
        let row = vec![0x100u16; dots];
        if !seq.display_line {
            self.row = Some(row);
            return;
        }
        let row_start = seq.origin + self.hsync_clocks;
        let first = py_floordiv(seq.active_start - row_start, seq.divider);
        let width = py_floordiv(seq.active_end - seq.active_start, seq.divider);
        let cr = seq.cr_cache;
        let divider = seq.divider;
        // first <= dots: a display start past the row's end is never scheduled (the next line
        // step restarts the horizontal periods first: sequencer.rs). first < 0: the display
        // started before the row (a small HDS puts it inside the sync); its columns before the
        // row are drawn into a pad and dropped, so the sprite engine still sees every display
        // column (collision included) and the row keeps its length. [choice: the row is what the
        // VCE shows; HYPOTHESIS that the early columns are fetched and lost, not delayed]
        let pad = if first < 0 { -first } else { 0 };
        let start = first + pad;
        let end = (start + width).min(dots as i64 + pad);
        if start >= end {
            // An empty width draws nothing, as the reference's empty slices do; kept so the
            // slices below cannot panic.
            self.row = Some(row);
            return;
        }
        // The fork: drawn into the row itself (the base board draws the whole width apart and
        // copies what fits). With a pad (rare) the row is reallocated as the padded work row.
        let pad_len = pad as usize;
        let mut work = if pad_len > 0 {
            vec![0x100u16; dots + pad_len]
        } else {
            row
        };
        let (start_index, end_index) = (start as usize, end as usize);
        let shown = &mut work[start_index..end_index];
        if cr & 0x80 != 0 {
            background::row_into(
                &self.vram,
                VRAM_WORDS,
                self.mwr_cache | (self.regs.mwr() & 0x80), // [mfr: MWR CM "with the next line"]
                self.bg_x_offset,
                self.bg_y_offset,
                shown,
            );
        } else {
            // sprites only, or neither layer inside a non-burst display period: the backdrop.
            // [emu: Mednafen, Mesen2 and Beetle all show colour 0 of the background palette when
            // both layers are off (Space Harrier's last 12 lines); pcetech 5.2 says overscan: C30]
            shown.fill(0x000);
        }
        let mut hit = None;
        if cr & 0x40 != 0 && !self.sprite_entries.is_empty() {
            hit = sprites::draw(&self.sprite_entries, end - start, &mut work, start_index);
        }
        let mut row = if pad_len > 0 {
            work.split_off(pad_len)
        } else {
            work
        };
        if self.raw_pixels {
            // The DISP pin over the display columns the row holds (the pad's are before it).
            // [HYPOTHESIS: DISP is high exactly over the display width, read from the pin's name
            // in PC-FX_Info's pinout; no timing diagram of it is known]
            // (the reference's `range(max(first, 0), end - pad)`, empty when the width lies all
            // in the pad)
            let low = first.max(0);
            for pixel in &mut row[low as usize..(end - pad).max(low) as usize] {
                *pixel |= DISP;
            }
        }
        let mut collision = None;
        if let Some(hit) = hit {
            if self.regs.cr() & r::CR_COLLISION_IRQ != 0 {
                // U3/U26, a choice: the flag rises when the beam reaches the pixel (the emulators
                // observed differ: some raise it as the line is drawn)
                collision = Some(row_start + (first + hit) * divider);
            }
        }
        self.row = Some(row);
        if let Some(when) = collision {
            self.seq_schedule(when.max(self.now), Event::Collision);
        }
    }

    pub(crate) fn commit_pending(&mut self) {
        if let Some((address, word)) = self.pending_write.take() {
            if (address as usize) < VRAM_WORDS {
                // [hw] writes to the mirrored half are ignored
                self.vram[address as usize] = word;
            }
        }
        if let Some(address) = self.pending_read.take() {
            // Mirrored reads "sometimes return corrupted data" [hw]; U23: this model reads 0.
            self.regs.read_buffer = if (address as usize) < VRAM_WORDS {
                self.vram[address as usize]
            } else {
                0
            };
        }
    }

    // -- the CPU's port ---------------------------------------------------------------------------

    pub fn read(&mut self, offset: u32, mut mclk: i64) -> u8 {
        self.catch_up(mclk);
        let port = offset & 3;
        if port == 0 {
            let value = self.status | if self.bsy() { r::BSY } else { 0 };
            self.status &= !r::IRQ_BITS;
            return value;
        }
        if port == 1 {
            return 0;
        }
        let msb = port == 3;
        if self.serve
            && (self.pending_read.is_some()
                || (msb && self.regs.select as usize == r::VRW && self.bsy()))
        {
            // one of the two `data_access` calls below would wait: the board serves it first
            self.serve_wanted = true;
            return 0xFF;
        }
        if self.pending_read.is_some() {
            // The word the last MARR write or VRR read asked for is not in the buffer yet (it
            // waits for a CPU slot or a DMA): the CPU waits for it rather than reading the old
            // word [mfr: the read sequence MARR, then VRR]; the model's slot wait made the case
            // possible (observed: Mednafen and Mesen2 wait too; D&D Order of the Griffon needs it).
            mclk = self.data_access(mclk);
        }
        let value = if msb {
            (self.regs.read_buffer >> 8) as u8
        } else {
            (self.regs.read_buffer & 0xFF) as u8
        };
        if msb && self.regs.select as usize == r::VRW {
            // [hw: pcetech 5.1 $02] after the MSB read MARR advances and the next word is read
            mclk = self.data_access(mclk);
            self.regs.value[r::MARR] = self.regs.value[r::MARR].wrapping_add(self.regs.increment());
            self.pending_read = Some(self.regs.value[r::MARR]);
            self.schedule_commit(mclk);
        }
        value
    }

    /// [hw: pcetech 5.1; mfr: Hudson HuC6270 manual, registers AR, VWR, MARR, BYR, LENR,
    /// DVSSR] Port 0 selects the register; ports 2/3 write its low/high byte. VWR's low byte goes
    /// to the write latch only; its high byte writes latch and byte to VRAM at MAWR, which then
    /// advances by CR's increment. MARR's high byte starts the read into the buffer. LENR's
    /// high byte starts the VRAM -> VRAM transfer, DVSSR's arms the sprite-table transfer.
    /// Registers outside the valid set ignore writes.
    pub fn write(&mut self, offset: u32, value: u8, mut mclk: i64) {
        self.catch_up(mclk);
        let port = offset & 3;
        if port == 0 {
            self.regs.select = value & 0x1F;
            return;
        }
        if port == 1 {
            return;
        }
        let msb = port == 3;
        let register = self.regs.select as usize;
        if HELD_REGISTERS.contains(&register) {
            if self.serve && self.bsy() {
                // `data_access` would wait: the board serves it first (module notes); stop before
                // anything changes so the byte is stored only when the access is made again
                self.serve_wanted = true;
                return;
            }
            // while an access is pending, either byte holds the CPU until it commits
            mclk = self.data_access(mclk);
        }
        if register == r::VRW {
            if !msb {
                self.regs.write_latch = value;
                return;
            }
            let address = self.regs.value[r::MAWR];
            self.pending_write = Some((
                address,
                ((value as u16) << 8) | self.regs.write_latch as u16,
            ));
            self.regs.value[r::MAWR] = address.wrapping_add(self.regs.increment());
            self.schedule_commit(mclk);
            return;
        }
        if !r::valid_register(register as u8) {
            return;
        }
        self.regs.set_byte(register, value, msb);
        if register == r::BYR {
            self.byr_written = true; // either byte: the next line takes BYR + 1
        } else if msb && register == r::MARR {
            self.pending_read = Some(self.regs.value[r::MARR]);
            self.schedule_commit(mclk);
        } else if msb && register == r::LENR {
            self.dma_start(mclk);
        } else if msb && register == r::SATB {
            self.dma_arm_satb();
        }
    }

    // -- the 16-bit port (the 8/16 pin for 16-bit access: the PC-FX) -----------------------------

    /// A 16-bit access, `port_width = 16`. Two ports, by the chip's A1 (`port & 2`): 0 the
    /// status, 2 the data word. [doc: PC-FX_Info's HuC6270 pinout: D0-D15, A0-A1, 8/16; T15
    /// "HuC6270": status read at 400h, data (R/W) at 404h, every register "(Half)"; T15: VRR
    /// "reads the data from the address in 0x01 then increases it"]
    ///
    /// U21 (HYPOTHESIS, pcfx-python decision 8): a word access acts as the byte pair LSB then
    /// MSB at the same time, so a VRR read takes the whole buffer and then (as the MSB read
    /// does) advances MARR and asks for the next word; A0 is not decoded; the status reads in
    /// bits 7-0 with bits 15-8 zero.
    ///
    /// Rust: with the board's wait wired (`serve`), an access that would wait stops before it
    /// takes anything (`serve_wanted`, answering $FFFF) and is made again, as `read` does.
    pub fn read16(&mut self, port: u32, mut mclk: i64) -> u16 {
        assert!(
            self.port_width == 16,
            "read16 needs port_width=16 (the 8/16 pin wired for words)"
        );
        self.catch_up(mclk);
        if port & 2 == 0 {
            let value = self.status | if self.bsy() { r::BSY } else { 0 };
            self.status &= !r::IRQ_BITS;
            return value as u16;
        }
        if self.serve
            && (self.pending_read.is_some() || (self.regs.select as usize == r::VRW && self.bsy()))
        {
            // one of the two `data_access` calls below would wait: the board serves it first
            self.serve_wanted = true;
            return 0xFFFF;
        }
        if self.pending_read.is_some() {
            mclk = self.data_access(mclk); // as `read`: the CPU waits for the word
        }
        let value = self.regs.read_buffer;
        if self.regs.select as usize == r::VRW {
            mclk = self.data_access(mclk);
            self.regs.value[r::MARR] = self.regs.value[r::MARR].wrapping_add(self.regs.increment());
            self.pending_read = Some(self.regs.value[r::MARR]);
            self.schedule_commit(mclk);
        }
        value
    }

    /// A 16-bit access, `port_width = 16`: port 0 (A1 low) selects the register, port 2 writes
    /// the whole register. [doc: T15 "HuC6270": register select (W) at 400h, data at 404h; "0x12
    /// ... Setting this starts the DMA transfer"; VWR "writes the data to the address in 0x00
    /// then increases it"] U21 (HYPOTHESIS, pcfx-python decision 8): the word acts as the byte
    /// pair LSB then MSB at the same time; if the LSB waits, the MSB comes when it is let go.
    /// Rust: a stopped low byte (`serve_wanted`) makes the board repeat the whole word at the
    /// time it is let go.
    pub fn write16(&mut self, port: u32, value: u16, mut mclk: i64) {
        assert!(
            self.port_width == 16,
            "write16 needs port_width=16 (the 8/16 pin wired for words)"
        );
        if port & 2 == 0 {
            self.write(0, (value & 0xFF) as u8, mclk);
            return;
        }
        self.catch_up(mclk);
        let register = self.regs.select as usize;
        if HELD_REGISTERS.contains(&register) {
            if self.serve && self.bsy() {
                // `data_access` would wait: the board serves it first; neither byte is written
                self.serve_wanted = true;
                return;
            }
            mclk = self.data_access(mclk);
        }
        self.write(2, (value & 0xFF) as u8, mclk);
        self.write(3, (value >> 8) as u8, mclk);
    }

    // -- VRAM access timing -----------------------------------------------------------------------

    /// A second data-port access while one is pending holds the CPU until it commits; the
    /// time at which the new access is accepted is returned.
    ///
    /// The hold is the /BUSY pin on the CPU's RDY [wiki: VDC pinout]: only the CPU stops. The
    /// VDC's syncs come from the VCE, so the display keeps its lines while the CPU waits, and a
    /// VRAM -> VRAM transfer the CPU waits on meets the display start like any other: paused
    /// (C7, the default) or cancelled (`dma_resumes=false`, which serves the access there).
    /// Issue 0004: the wait used to run this chip alone to the transfer's end, lines ahead of
    /// the board's line clock, so the display never started during it.
    fn data_access(&mut self, mclk: i64) -> i64 {
        if !self.bsy() {
            return mclk;
        }
        // With the board's wait wired the access stopped before this point (`serve_wanted`) and
        // is made again once the board has served it, so nothing is pending here.
        debug_assert!(!self.serve, "the board serves a wired VDC's wait");
        self.wait_alone(mclk)
    }

    /// `data_access` for a VDC with no board: no line clock reaches it during the wait.
    fn wait_alone(&mut self, mclk: i64) -> i64 {
        let mut now = mclk;
        while self.bsy() && self.dma.busy() {
            // the pending access is stuck behind a transfer
            let Some(due) = self.dma_next_event() else {
                // paused behind a display no sync will ever end
                let end = self.dma_finish_without_display(now);
                if end > now {
                    self.hold(end - now);
                    now = end;
                }
                break;
            };
            if due > now {
                self.hold(due - now);
            }
            self.catch_up(due);
            now = now.max(due);
        }
        if self.bsy() {
            let wait = self.commit_at - now;
            if wait > 0 {
                self.hold(wait);
                now = self.commit_at;
            }
            self.commit_pending();
        }
        now
    }

    fn schedule_commit(&mut self, mclk: i64) {
        if self.dma.busy() {
            // waits for the transfer; its end commits (BSY meanwhile)
            self.commit_at = 1 << 62;
            return;
        }
        self.commit_at = self.slot_time(mclk);
        if self.commit_at <= mclk {
            self.commit_pending();
        }
    }

    /// Earliest time at or after `mclk` that the CPU owns a VRAM slot (U1, provisional): in the
    /// display width one of the slots MWR's VM leaves it, in the blanking after it any time that
    /// the next line's sprite fetch does not take.
    pub fn slot_time(&self, mut mclk: i64) -> i64 {
        let seq = &self.seq;
        if seq.active_display && seq.active_start <= mclk && mclk < seq.active_end {
            let div = seq.divider;
            // first dot boundary at or after mclk
            let mut dot = -py_floordiv(-(mclk - seq.active_start), div);
            let slots = CPU_SLOTS[(self.regs.mwr() & 3) as usize];
            let mut when = seq.active_start + dot * div;
            while !slots.is_empty() && when < seq.active_end {
                if slots.contains(&dot.rem_euclid(8)) {
                    return when;
                }
                dot += 1;
                when = seq.active_start + dot * div;
            }
            mclk = seq.active_end;
        }
        if mclk < seq.active_end {
            return mclk;
        }
        mclk.max(self.sprite_fetch_end(mclk))
    }

    /// When the VRAM is the CPU's again in the blanking that `mclk` (at or after the last
    /// display width's end) lies in: the end of the sprite pattern fetch for the line to come, or
    /// that display width's end if there is none.
    ///
    /// - The fetch takes every dot, `SPRITE_FETCH_DOTS` a pattern [mfr: MWR table (b), sprite
    ///   access width: a character cycle in the horizontal blanking is all SP0-SP3, no CPU].
    /// - It leaves the last two characters before the display alone [mfr: 2.4.1 (6), e - 2], and
    ///   runs up to them if the line asks for more than fits (OBSERVED on Mesen2, SM 2 and 3).
    /// - It begins where the display width ends, and the CPU waits for it: OBSERVED on Mesen2
    ///   alone (pcengine-python docs/sprite-fetch.md, a probe card). **Beetle PCE shows no wait
    ///   that goes with the sprites**: the two detectors disagree, and no console has judged it.
    /// - SB is read as the access comes (HYPOTHESIS: where the chip takes it is not known).
    pub fn sprite_fetch_end(&self, mclk: i64) -> i64 {
        let seq = &self.seq;
        let start = seq.active_end;
        let (line, step) = self.seq_line_to_come();
        if line.is_none() || self.regs.cr() & r::CR_SPRITES == 0 {
            return start;
        }
        let width = SPRITE_FETCH_DOTS[((self.mwr_cache >> 2) & 3) as usize] * seq.divider;
        let free = step + (self.regs.hds() + 1 - 2) * 8 * seq.divider;
        if (start + SPRITE_LIMIT as i64 * width).min(free) <= mclk {
            return start; // past the longest fetch: no need to count
        }
        let (entries, _) = self.scan_sprites(line.unwrap());
        start.max((start + entries.len() as i64 * width).min(free))
    }

    // -- display ----------------------------------------------------------------------------------

    pub fn vphase(&self) -> VPhase {
        self.seq.vphase
    }

    /// The fork: `pixel_row` without the copy, where the line was drawn at this width.
    #[inline]
    pub fn drawn_row(&self, dots: usize) -> Option<&[u16]> {
        match &self.row {
            Some(row) if row.len() == dots => Some(row),
            _ => None,
        }
    }

    /// The 9-bit VDC output for the line that just ran (drawn by `render_line`).
    pub fn pixel_row(&self, dots: usize) -> Vec<u16> {
        match &self.row {
            Some(row) if row.len() == dots => row.clone(),
            _ => vec![0x100; dots],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequencer::VBLANK_LEAD;

    /// The reference's `tests/test_vdc_timing.py`
    /// `test_a_display_that_starts_before_the_row_is_cropped_and_the_row_keeps_its_length`: a
    /// small HDS can put the display start inside the sync, before the row's first dot
    /// (supergrafx-rust found it on the SuperGrafx probe card in compat mode, 2026-11-19: the
    /// reference's row grew to 682 dots, and this crate panicked). The early columns are dropped.
    #[test]
    fn a_display_that_starts_before_the_row_is_cropped_and_the_row_keeps_its_length() {
        let mut vdc = Vdc::new(None, VBLANK_LEAD, true);
        let seq = &mut vdc.seq;
        seq.divider = 4;
        seq.origin = 0;
        seq.display_line = true;
        seq.cr_cache = 0; // neither layer: the backdrop fills the display width
        seq.active_start = HSYNC_CLOCKS - 14 * 4;
        seq.active_end = seq.active_start + 256 * 4;
        vdc.render_line();
        let row = vdc.row.as_ref().unwrap();
        assert_eq!(row.len(), 1365 / 4);
        assert!(row[0] == 0x000 && row[241] == 0x000); // display columns 14..255
        assert_eq!(row[242], 0x100); // overscan after the display
    }

    /// The reference's `tests/test_board_options.py`
    /// `test_raw_pixels_of_a_display_started_before_the_row`.
    #[test]
    fn raw_pixels_of_a_display_started_before_the_row() {
        let options = VdcOptions {
            raw_pixels: true,
            ..VdcOptions::default()
        };
        let mut vdc = Vdc::with_options(None, VBLANK_LEAD, true, options);
        let seq = &mut vdc.seq;
        seq.divider = 4;
        seq.origin = 0;
        seq.display_line = true;
        seq.cr_cache = 0;
        seq.active_start = HSYNC_CLOCKS - 14 * 4;
        seq.active_end = seq.active_start + 256 * 4;
        vdc.render_line();
        let row = vdc.row.as_ref().unwrap();
        for (x, pixel) in row.iter().enumerate() {
            assert_eq!(pixel & DISP != 0, x < 242, "dot {x}");
        }
    }
}
