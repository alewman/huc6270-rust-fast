<!-- SPDX-License-Identifier: MIT -->
# Status

The gate is `scripts/ladder.sh [--faults]` (after `scripts/fetch_reference.sh`). This crate is
the speed fork of huc6270-rust: every count here is agreement with huc6270-python, the Python
reference that huc6270-rust transcribes (execution fidelity). Nothing here ran on a real
console, and none of it is evidence about the real chip.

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
