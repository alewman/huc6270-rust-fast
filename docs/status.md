<!-- SPDX-License-Identifier: MIT -->
# Status

The gate is `scripts/ladder.sh [--faults]` (after `scripts/fetch_reference.sh`). Tier `x-rust`:
execution fidelity against huc6270-python; nothing here ran on a real console.

## 2026-12-07: the fork, made from huc6270-rust `c9370fc` and pcengine-rust-fast's kept VDC changes

The fork's three changes are pcengine-rust-fast's (its `src/vdc/` at `5e09c4b`), merged by hand
where huc6270-rust's `render_line` had moved (the DISP block after the drawn row): the background
from a table straight into the row (`row_into`), the earliest event folded by hand (`earlier`),
and the row lent without a copy (`drawn_row`; `holding` made public for the board). Speed is
measured at the board (pcengine-rust-fast), not here.

`TMPDIR=<on /data> JOBS=2 nice taskset -c 0-19,21-31 scripts/ladder.sh --faults`: fmt and clippy
(stable) clean; `cargo test` 3 pass; **80 of 80 lockstep cases identical** to huc6270-python;
**38/38 seeded faults caught** (huc6270-rust's 36 and two on the fork's own code: the bitplane
spread, the earlier-of-two fold).

pcengine-rust-fast's ladder (277 cases against pcengine-python, the wait-skip check, its faults
through a staged copy of this crate) runs the fork again inside the board.
