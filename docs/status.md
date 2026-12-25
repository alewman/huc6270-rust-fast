<!-- SPDX-License-Identifier: MIT -->
# Status

The gate is `scripts/ladder.sh [--faults]` (after `scripts/fetch_reference.sh`). This crate is
the speed fork of huc6270-rust: every count here is agreement with huc6270-python, the Python
reference that huc6270-rust transcribes (execution fidelity). Nothing here ran on a real
console, and none of it is evidence about the real chip.

## 2026-12-25: the CPU waits while the next line's sprites are fetched (branch `carry-pce-sprite`, gate at `6524bf7`)

The same carry as huc6270-rust (`a420711`), transcribed from huc6270-python `49ea495`
(pcengine-python `docs/sprite-fetch.md`), with the fork's `chip.rs` kept (`earlier`, `holding`,
`next_event`, `catch_up`, `render_line`/`row_into`, `drawn_row`) and the parent's
`sequencer.rs` and tests taken as they are. No new shortcut: the scan in `sprite_fetch_end`
runs only when a word is written or read in the window. What the rule rests on: DOC for the
slots (Hudson's manual, MWR table (b), 2.4.1 (6)); OBSERVED on Mesen2 for the wait and its
start; Beetle PCE has no such wait; HYPOTHESIS for SB read at the access; no console has judged
it. Gate `scripts/ladder.sh --faults`, run on 2026-12-25 with `JOBS=8`:

| Step | Result |
| --- | --- |
| fmt, clippy `-D warnings` (stable) | clean |
| `cargo test --release` | **47 pass**: 46 unit tests (the 23 before and the 23 tests `49ea495` added, `src/sprite_fetch_tests.rs`, 55 with their parameters) and the README's example |
| Lockstep, `scripts/lockstep.py --cases 80` | **80 of 80 cases identical** to `49ea495` (fresh reference traces; the cases are not the 80 of before: SM 3 in both MWR lists, the sprite layer on at start, a blanking write burst after line 50's display) |
| Seeded faults, `scripts/seeded_faults.py` | **90 of 90 caught and 1 equivalent (not counted)**: huc6270-rust's 88 (the 59 before, the 28 of `49ea495`, and the Rust-only low byte before the stop, equivalent) and the fork's three |

**The hold counts** are the parent's (`scripts/fetch_holds.py` on the same 80 cases): SM 0, 1,
2, 3 give 312, 35, 57, 147 accesses on the 8-bit port and 298, 48, 32, 118 on the 16-bit port;
none is zero. **The fork's test harness** bounds its board-serve and wait loops: the fork's own
fault "the later of two events" makes `next_event` return the last of its candidates and
`catch_up` leave a due event lying, so an unbounded wait would spin forever; with the bound
that fault is caught by `cargo test` (as it was before the sprite tests). No expected number
changed. **No speed claim**: no change was aimed at speed, no profile was taken and `scripts/ab.sh`
was not run; if the scan's cost matters it is a change of its own with its own A/B.

**Saved state.** No field is new; the state shape is unchanged. `scripts/fetch_reference.sh`
pins `49ea495`; `scripts/lockstep.py`, `scripts/seeded_faults.py` and `scripts/fetch_holds.py`
as in the parent. Nothing here ran on a real console.

**Branches.** `main` is `47fd9c8`; `carry-pce-sprite` is this carry (code `0f618bf`, the test
guard `6524bf7`, documents after it). Nothing pushed.

## 2026-12-24: the blanking flag hangs from the display start (branch `carry-pce-line`, gate at `391f805`)

The same carry as huc6270-rust (`9cf60cc`), transcribed from huc6270-python `adadbe0`
(pcengine-python `docs/raster-line.md`: the blanking flag's place and the early latch), with the
fork's `chip.rs` kept (`earlier`, `holding`, `next_event`, `render_line`/`row_into`,
`drawn_row`). Gate `scripts/ladder.sh --faults`, run on 2026-12-24 on two machines, first under
WSL2, then again from the start on a Linux one, with the same counts and each fault caught by
the same check:

| Step | Result |
| --- | --- |
| fmt, clippy `-D warnings` (stable) | clean |
| `cargo test --release` | **24 pass**: the two cropped-row tests, the 17 tests `ee7c482` added or changed, the 4 `adadbe0` added (`src/raster_tests.rs`), and the README's example |
| Lockstep, `scripts/lockstep.py --cases 80` | **80 of 80 cases identical** to `adadbe0` (fresh reference traces) |
| Seeded faults, `scripts/seeded_faults.py` | **62 of 62 caught**: huc6270-rust's 59 and the three on the fork's own code: the bitplane spread, the earlier-of-two fold, and the next event forgetting the sequence's raster |

**The fast paths.** `Vdc::next_event` still folds the three events with `earlier`; the sequence's
next event now includes `Event::EarlyLatch` and the `Event::Vblank` at the flag's new place (the
display start less `vblank_lead` dots), so the board's horizon and wait skip see both; the
fork's own code makes no timing prediction. **No speed claim**: no change was aimed at speed.

**Saved state.** The VDC fields changed shape (`vblank_lead` for `vblank_dots`, `stepped` out,
`EarlyLatch` in); pcengine-rust-fast's state version rises 4 -> 5. The reference pin moves
`ee7c482` -> `adadbe0` (`scripts/fetch_reference.sh`); `vram_words` is still not carried.
Nothing here ran on a real console.

**Branches.** `main` is `bc5b71b`; `carry-pce-line` is this carry (code `391f805`, documents
after it), stacked on `carry-pce-raster` (`f771d50`). Nothing pushed.

## 2026-12-23: the raster compare and the scroll's place (branch `carry-pce-raster`, gate at `64889ab`)

The same carry as huc6270-rust (`f8025cf`), transcribed from huc6270-python `ee7c482`
(pcengine-python `docs/raster-line.md`, "What the Rust versions must carry", items 1-7), with
the fork's `chip.rs` kept (`earlier`, `holding`, `next_event`, `render_line`/`row_into`,
`drawn_row`). Gate `scripts/ladder.sh --faults`, run on 2026-12-23 on two machines, first under
WSL2, then again from the start on a Linux one, with the same counts and each fault caught by
the same check:

| Step | Result |
| --- | --- |
| fmt, clippy `-D warnings` (stable) | clean |
| `cargo test --release` | **20 pass**: the two cropped-row tests, the 17 tests `ee7c482` added or changed (`src/raster_tests.rs`), and the README's example |
| Lockstep, `scripts/lockstep.py --cases 80` | **80 of 80 cases identical** to `ee7c482` (fresh reference traces): every value read with its time and the CPU's hold, every row's CRC-32 and the IRQ line, the final VRAM, SAT and registers |
| Seeded faults, `scripts/seeded_faults.py` | **57 of 57 caught**: huc6270-rust's 54 (the BYR fault updated, 18 new for the new lines) and three on the fork's own code: the bitplane spread, the earlier-of-two fold, and the new `the next event forgets the sequence's raster` |

**Item 8 (the fast paths).** huc6270-rust-fast has no closed-form prediction of a raster
interrupt: its `Vdc::next_event` (`chip.rs`) folds `seq_next_event`, `commit_event` and
`dma_next_event` with `earlier`, and `Sequencer::next_event` returns the earliest scheduled
event, which now includes the `Event::Raster` scheduled at the display start from HDW and the
dot clock (and the `Event::Latch` scheduled in `hsync` from HDS). Checked: `next_event` (no
cache; the fold picks the minimum, and a new seeded fault drops `Event::Raster` from
`Sequencer::next_event`), and the fork's other own code (`holding`, `render_line`/`row_into`,
`drawn_row`) makes no timing prediction. **No speed claim**: no change was aimed at speed.

**Saved state.** The VDC fields changed shape (`rcr_compared` out, `compare_owed`/`stepped` in;
`bg_y_counter` out, `byr_written` in); pcengine-rust-fast's state version rises 3 -> 4. The
reference pin moves `bd8ac38` -> `ee7c482` (`scripts/fetch_reference.sh`); `a7170c4`'s
`vram_words` option (between them) is still not carried (32,768 words, the reference's default,
is what the lockstep runs). Nothing here ran on a real console.

**Branches.** `main` is `bc5b71b`; `carry-pce-raster` is this carry (code `64889ab` plus this
documentation commit). Nothing pushed.

## 2026-12-22: where `main` stands, and the quick check

| Check | Command | Count | Commit, date |
| --- | --- | --- | --- |
| The tests | `cargo test --release` (rustc 1.93.1, a new target directory) | 3 passed: the cropped row, raw pixels of a cropped row, and the README's example (which changed that day) | the documentation branch on `4d27218`, 2026-12-22 |
| The whole gate with faults | `scripts/ladder.sh --faults` | 80 of 80 cases identical; 38 of 38 faults caught (below) | `4d27218`, 2026-12-07 |
| Speed | none in this repository | no figure | see below |

**Not rerun, and why that is taken as safe.** `4d27218` is the head of `main` and the commit
the ladder ran on: nothing has changed since but documents.

**Speed: nothing is claimed here.** The three changes were timed and kept in pcengine-rust-fast
while the chip was its video module ([fast.md](fast.md) quotes that repository's figures and
their limits). This repository has no benchmark and no `scripts/ab.sh`. **Owed**, if a speed
claim is ever to be made for this crate itself: a three-layout A/B of pcengine-rust-fast built
on this crate against the same board built on huc6270-rust, and a run on the target (a browser
on a phone).

**Upstream.** Made from huc6270-rust `c9370fc`, whose reference is huc6270-python `bd8ac38`
(`scripts/fetch_reference.sh`). Not merged: huc6270-rust's documentation branch of 2026-12-22
(it brings `docs/board.md` and will conflict in `README.md` and `docs/status.md`, where this
fork keeps its own). Not carried anywhere in Rust: the reference's `vram_words` (`a7170c4`);
it must reach huc6270-rust first and arrive here by merge.

**Downstream.** pcengine-rust-fast depends on this crate at `4d27218` (its `Cargo.toml`).

**Branches.** `main`'s code is `4d27218`'s; the documentation pass of 2026-12-22 sits on top
of it and changes documents only.

## 2026-12-07: the fork, made from huc6270-rust `c9370fc` and pcengine-rust-fast's kept VDC changes

The fork's three changes are pcengine-rust-fast's (its `src/vdc/` at `5e09c4b`), merged by hand
where huc6270-rust's `render_line` had moved (the DISP block after the drawn row): the background
from a table straight into the row (`row_into`), the earliest event folded by hand (`earlier`),
and the row lent without a copy (`drawn_row`; `holding` made public for the board). Speed is
measured at the board (pcengine-rust-fast), not here.

`TMPDIR=<a folder with room> JOBS=2 nice taskset -c 0-19,21-31 scripts/ladder.sh --faults`: fmt
and clippy (stable) clean; `cargo test` 3 pass; **80 of 80 lockstep cases identical** to
huc6270-python; **38/38 seeded faults caught** (huc6270-rust's 36 and two on the fork's own
code: the bitplane spread, the earlier-of-two fold).

pcengine-rust-fast's ladder (277 cases against pcengine-python, the wait-skip check, its faults
through a staged copy of this crate) runs the fork again inside the board.
