<!-- SPDX-License-Identifier: MIT -->
# Provenance

`src/` was pcengine-rust's `src/vdc/` (a line-by-line transcription of pcengine-python's
`vdc/`, made in pcengine-rust's clean re-transcription of 2026-11-19 and audited clean there)
until 2026-12-07, moved here with its history by `git filter-repo` (`mod.rs` became `lib.rs`).
Changes in the move follow the reference's (huc6270-python `bd8ac38`): the line geometry as
`line_clocks`/`hsync_clocks` (`BoardOptions`), the SAT transfer's three lines of `line_clocks`, the
PC-FX's 16-bit port (`read16`, `write16`) and raw pixels (DISP in bit 9); `py_floordiv` came along
from pcengine-rust's `machine.rs`, and the board's Mersenne Twister became a trait (`RandomBits`)
the board implements. `src/bin/huc6270-trace.rs`, `scripts/` and the tests are new. No emulator
source was open while writing them. Comments that name `docs/restart.md` mean pcengine-rust's (or
pcengine-python's) document of that name.

## Author respect

Nothing here comes through a set-aside lineage (huc6270-python docs/provenance.md).
