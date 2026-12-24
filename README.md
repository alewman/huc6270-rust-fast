<!-- SPDX-License-Identifier: MIT -->
# huc6270-rust-fast

> **Lineage:** huc6270-python → huc6270-rust → **huc6270-rust-fast** · pinned by
> pcengine-rust-fast (and through it play-pce) · fixes start in huc6270-python and flow down
> by merges · [family charter](https://github.com/alewman/emulator-lineage/blob/main/docs/charter.md)

The Hudson HuC6270 is the video chip of NEC's PC Engine (1987, the TurboGrafx-16 abroad): it
owns the video memory, draws a scrolling background of tiles and the sprites over it, and tells
the processor when things happen on the screen. This repository is the speed fork of
[huc6270-rust](https://github.com/alewman/huc6270-rust), the family's Rust HuC6270: the same
code with three changes made for speed and two added methods, checked to give the same results.
It keeps huc6270-rust's library name and API, so a program switches to it with one line in
`Cargo.toml`.

**Choose this repository** only if you are building on
[pcengine-rust-fast](https://github.com/alewman/pcengine-rust-fast), the faster PC Engine
emulator it was made for, or have measured that the video chip limits your program. Otherwise
use huc6270-rust, which gives the same results and is simpler to depend on. To learn the chip,
read [huc6270-python](https://github.com/alewman/huc6270-python), the Python reference where its
behaviour is defined; its README says what the chip does in a console.

## What works, and what does not

**Works.** Everything huc6270-rust does, with the same results: the processor's port and its
waits, line and frame timing (the raster compare 15 dots before the display width's end, the
scroll taken once a line 34 dots before the display start, the vertical blanking flag
`vblank_lead` = 24 dots before the display start that the line's HDS gives), background, sprites, both block
copies, the interrupt flags, the two PC-FX options, and the same saved state. The three changes:
a background tile line's eight pixels come from a table and are drawn straight into the line's
row; the chip's next event is worked out by hand; and a host can read the finished row in place
(`drawn_row`) without a copy.

**How much faster: not measured here.** The changes were timed and kept inside
pcengine-rust-fast before the chip became a repository of its own (2026-12-07). Its
`docs/fast-manual.md` records, for the whole emulator on a desktop processor, 1.176 times for
the next-event change,
1.038 for the tile table and 1.031 for the copy-free line path, part of which was later
removed. This repository has no benchmark: there is no figure for this crate against
huc6270-rust, none on several code layouts, and none on a browser or phone.

**Not here.** What huc6270-rust lacks too: the reference's option for 65,536 words of video
memory (`vram_words`, its commit `a7170c4`, which `adadbe0` includes; the crate fits 32,768
words, the reference's default, which the checks run it at), colours and sync generation (the
HuC6260 chip), the rest of the console.

**Not known.** Like huc6270-rust, this adds no evidence about the real chip: it is checked
against huc6270-python only, and is as right as that reference and no more (the 15 and 34 dots
above are fitted to another emulator's behaviour and the 24 of the blanking flag to
photographs, not measured on a console). Whether the three
changes still pay, and by how much, is not known. Version 0.1.0, not on crates.io.

## A short example

```toml
[dependencies]
huc6270 = { package = "huc6270-rust-fast", git = "https://github.com/alewman/huc6270-rust-fast" }
```

```rust
use huc6270::{regs as r, Vdc};

// What a game does: select a register, then send the low byte and the high byte.
fn register(vdc: &mut Vdc, number: usize, value: u16) {
    vdc.write(0, number as u8, 0); // the last argument is the time, in master-clock ticks
    vdc.write(2, value as u8, 0);
    vdc.write(3, (value >> 8) as u8, 0);
}

fn main() {
    let mut vdc = Vdc::new(None, 24, true); // the PC Engine's defaults (vblank_lead 24)
    register(&mut vdc, r::MAWR, 0x0100); // the video-memory address to write at
    register(&mut vdc, r::VRW, 0x1234); // the word; stored when its high byte arrives
    assert_eq!(vdc.vram[0x100], 0x1234);
    assert_eq!(vdc.regs.value[r::MAWR], 0x0101); // the address has stepped on by one
    vdc.hsync(0, 4); // a host starts each line; here 4 master clocks a dot
    assert_eq!(vdc.pixel_row(1365 / 4).len(), 341); // one line's row, a value a dot
    assert!(!vdc.holding()); // the fork's addition: no wait is owed to the processor
}
```

The source is huc6270-rust's example plus its last line; only the `Cargo.toml` line differs
(the package is `huc6270-rust-fast`, the library inside it is still `huc6270`). `cargo test`
compiles and runs this example. Rust 1.85 or newer.

## How it is tested, and what each test proves

A speed fork has two things to prove: that it behaves exactly as its parent, and that it is
faster where that matters. Only the first is shown in this repository.

| Check | What runs | Passing shows |
| --- | --- | --- |
| huc6270-rust's side-by-side check, run on this code (`scripts/lockstep.py`) | 80 generated cases against huc6270-python: every value read with its time and the processor's wait, a checksum of every row, the interrupt line, the final memory and registers | 80 of 80 identical: the fork agrees with the reference wherever huc6270-rust was shown to |
| Seeded faults (`scripts/seeded_faults.py`) | 62 one-line faults put in one at a time: huc6270-rust's 59 and three on the fork's own code (the bitplane spread, the earlier-of-two fold, and the next event forgetting the sequence's raster) | 62 of 62 caught: the checks can fail |
| `cargo test` | 23 unit tests (two of a cropped row, the 17 that huc6270-python `ee7c482` added or changed, and the 4 `adadbe0` added: the blanking flag's place, `vblank_lead`, a display that never starts, the first display line at BYR at every HDS) and this README's example | 24 pass |
| pcengine-rust-fast's own checks | the fork inside a whole console, against pcengine-python | recorded in that repository |
| Speed | nothing in this repository | nothing; see "How much faster" above |

The first three rows were last run on 2026-12-24 at `391f805` (`scripts/ladder.sh --faults`,
branch `carry-pce-line`): 80 of 80 cases identical to huc6270-python `adadbe0` (fresh
reference traces), 62 of 62 faults caught, `cargo test --release` 24 passed.
[docs/status.md](docs/status.md) has each command, count, commit and date.

```console
cargo test --release                     # seconds, needs nothing else
PYTHON=pypy3 scripts/fetch_reference.sh  # huc6270-python at its pinned commit, into external/
scripts/ladder.sh [--faults]             # format, lints, tests, the 80 cases [and the 62 faults]
```

## Where it sits in the family

This is one of a family of emulators that keeps three versions of each part. The Python one is
the specification, where hardware behaviour is defined and corrected; the Rust one transcribes
it line by line and must match it on every value and every row; the fast one (this) makes that
faster without changing a result (for this crate the gain is not measured: above). A wrong
behaviour found here is reported to huc6270-python, fixed there, and arrives here by merging
huc6270-rust. This fork was made from huc6270-rust `c9370fc`; it now carries up to `391f805` on
branch `carry-pce-line` (stacked on `carry-pce-raster`; the parent's `adadbe0` carry: the
blanking flag hanging from the display start and the early latch; `vram_words` of `a7170c4`
still not carried). [pcengine-rust-fast](https://github.com/alewman/pcengine-rust-fast) depends
on it at `4d27218` on `main`, and at `391f805` on its `carry-pce-line` branch pending merge;
play-pce, a site that runs that emulator in a browser, is built on it.

## More to read

- [docs/fast.md](docs/fast.md): the three changes in the code, the added methods, the
  measurements recorded in pcengine-rust-fast and their limits.
- [docs/status.md](docs/status.md): the checks, with commands, counts, commits and dates.
- [docs/provenance.md](docs/provenance.md): where the code came from.
- The chip itself: huc6270-python's README and pcengine-python's `docs/vdc.md`.

## Licence and credits

MIT ([LICENSE](LICENSE)); [NOTICE.md](NOTICE.md); [docs/provenance.md](docs/provenance.md).

The behaviour is huc6270-python's, by way of huc6270-rust, and so are its sources: Hudson
Soft's HuC6270 manual, Charles MacDonald's pcetech.txt, the PCEdev wiki, PC-FX_Info's HuC6270
pinout and trap15's PC-FX pages, and MAME's `huc6270.cpp` and `huc6260.cpp` (BSD-3-Clause,
copyright Wilbert Pol), read by the reference as a description, no code transcribed; the
BSD-3-Clause notice in huc6270-python's NOTICE.md applies to anything taken from MAME's files.
No GPL or LGPL source was read for this crate.
