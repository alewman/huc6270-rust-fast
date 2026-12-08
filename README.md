<!-- SPDX-License-Identifier: MIT -->
# huc6270-rust

> **Lineage:** huc6270-python → **huc6270-rust** → huc6270-rust-fast · pinned by pcengine-rust
> (and through it supergrafx-rust, pcenginecd-rust) · fixes start in huc6270-python and flow down
> by merges · [family charter](https://github.com/alewman/emulator-lineage/blob/main/docs/charter.md)

Hudson's **HuC6270** video display controller in Rust (crate `huc6270`): a line-by-line
transcription of huc6270-python, tier `x-rust`. It was pcengine-rust's `src/vdc/` until
2026-12-07, when the reference chip became its own core because a second board (the PC-FX) needs
it; it moved here with its history, behaviour unchanged.

```rust
use huc6270::{Vdc, VdcOptions};

let mut vdc = Vdc::new(None, Some(-16), true); // the PC Engine's defaults
let mut fx = Vdc::with_options(
    None,
    Some(-16),
    true,
    VdcOptions { port_width: 16, raw_pixels: true, ..VdcOptions::default() },
);
fx.write16(0, 0x05, 0); // select CR through the word port
vdc.hsync(0, 4); // the board's sync generator drives the line machine
assert_eq!(vdc.pixel_row(1365 / 4).len(), 341);
```

`Vdc::new(power_on, vblank_dots, dma_resumes)` takes the reference's arguments (`power_on` is any
`RandomBits`, the board's generator); `VdcOptions` holds what a board supplies besides (the line
geometry `line_clocks`/`hsync_clocks`, the 8/16 pin as `port_width`, `raw_pixels`), defaulting to
the PC Engine's. The options are configuration, not state: they are kept out of serde, so the PC
Engine's save states keep their bytes, and a board puts its own back after a load.

## How it is proven

`scripts/ladder.sh [--faults]` (after `scripts/fetch_reference.sh`): fmt and clippy from rustup
stable, `cargo test`, the lockstep of 80 generated cases against huc6270-python (each value read
with its time and the CPU's hold, every row's CRC and the IRQ line, the final VRAM, SAT and
registers; every board option and dot clock), and the seeded faults. Counts and commits:
[docs/status.md](docs/status.md). The boards' gates run the chip again inside a whole machine:
pcengine-rust's 277-case lockstep against pcengine-python, and its add-ons'. All of it is
execution fidelity (this crate matches the Python); what the Python knows of the hardware is in
huc6270-python's tagged evidence.

## Licence

MIT (LICENSE); [NOTICE.md](NOTICE.md); [docs/provenance.md](docs/provenance.md).
