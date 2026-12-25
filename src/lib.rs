// SPDX-License-Identifier: MIT
//! The Hudson HuC6270 video display controller, transcribed from huc6270-python: instances, no
//! module state.
//!
//! Broken out of pcengine-rust's `vdc/` module with its history on 2026-12-07, when the reference
//! chip left pcengine-python for its own core (huc6270-python) because a second board (the PC-FX)
//! needs it. Pinned by pcengine-rust (and through it the SuperGrafx and CD add-ons); its fast
//! fork huc6270-rust-fast by pcengine-rust-fast.
//!
//! Differences forced by Rust: the reference's `Vdc`, `Sequencer` and `DmaEngine` are three
//! objects that call each other through references. Here `Sequencer` and `DmaEngine` are the
//! state of each (fields of `Vdc`: `seq`, `dma`) and their methods are `impl Vdc` blocks in
//! `sequencer.rs` and `dma.rs`, with the reference's names behind a `seq_` or `dma_` prefix.
//! The reference's `power_on: random.Random` is any `RandomBits` (the board's own generator).

pub mod background;
pub mod chip;
pub mod dma;
pub mod regs;
pub mod sequencer;
pub mod sprites;

#[cfg(test)]
mod raster_tests;
#[cfg(test)]
mod sprite_fetch_tests;

pub use chip::{Vdc, VdcOptions, DISP, HSYNC_CLOCKS, LINE_CLOCKS, VRAM_WORDS};
pub use regs::VdcRegisters;
pub use sequencer::{VPhase, VBLANK_LEAD};

/// Python's `a // b` (floor division) on integers.
#[inline]
pub fn py_floordiv(a: i64, b: i64) -> i64 {
    a.div_euclid(b) - if b < 0 && a.rem_euclid(b) != 0 { 1 } else { 0 }
}

/// What the reference takes from its `power_on: random.Random`: `getrandbits(k)`.
pub trait RandomBits {
    fn getrandbits(&mut self, k: u32) -> u32;
}

/// The README's example compiles and runs as a doctest.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
