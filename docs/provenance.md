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

## Note of 2026-12-23 (the raster compare and the scroll's place)

`src/sequencer.rs` and `src/chip.rs` carry the same huc6270-python `ee7c482` transcription as
huc6270-rust (`f8025cf`), keeping the fork's `chip.rs` (`earlier`, `holding`, `next_event`,
`render_line`/`row_into`, `drawn_row`): the raster compare 15 dots before the display width's
end, the scroll taken once a line 34 dots before the display start with BXR, CR's layer bits and
the vertical counter, a compare still owed at the line step. `src/raster_tests.rs` transcribes
the tests `ee7c482` added or changed. `scripts/fetch_reference.sh` pins `ee7c482`;
`a7170c4`'s `vram_words` option is still not carried (the crate fits 32,768 words, the
reference's default).

## Note of 2026-12-24 (the blanking flag's place)

`src/sequencer.rs` and `src/chip.rs` carry the same huc6270-python `adadbe0` transcription as
huc6270-rust (`9cf60cc`), keeping the fork's `chip.rs`: the vertical blanking flag hangs from
the display start, `vblank_lead` = 24 dots before it (`VBLANK_LEAD`), moving with HDS; the
first display line's scroll is an early latch when its place falls before the line step.
`src/raster_tests.rs` transcribes the four tests `adadbe0` added. `scripts/fetch_reference.sh`
pins `adadbe0`; `vram_words` is still not carried.

## Note of 2026-12-25 (the CPU waits while sprites are fetched)

`src/chip.rs` and `src/sequencer.rs` carry huc6270-rust `a420711` (huc6270-python `49ea495`,
pcengine-python `docs/sprite-fetch.md`), the fork's `chip.rs` own code kept (`earlier`,
`holding`, `next_event`, `catch_up`, `render_line`/`row_into`, `drawn_row`). The rule's
evidence is the parent's: DOC for the slots (Hudson's manual, MWR table (b), 2.4.1 (6));
OBSERVED on Mesen2 for the wait and its start; Beetle PCE has no such wait; HYPOTHESIS for SB
read at the access; no console has judged it. `src/sprite_fetch_tests.rs` transcribes
`tests/test_sprite_fetch.py` (23 test functions, 55 with their parameters) with a bound on the
harness's serve and wait loops so a faulty `next_event` cannot spin. `scripts/fetch_reference.sh`
pins `49ea495`; `scripts/lockstep.py` generates changed cases and `scripts/fetch_holds.py`
counts the accesses held at each SM and port. `vram_words` is still not carried.
