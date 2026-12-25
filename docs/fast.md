<!-- SPDX-License-Identifier: MIT -->
# The fork: what it changes, and where its speed was measured

> The first section is the README's opening paragraph, moved whole on 2026-12-22 as it stood at
> `4d27218`. The rest was written that day from the code at `4d27218` and from
> pcengine-rust-fast's README. Words used here: the **reference** is huc6270-python, the Python
> core that huc6270-rust transcribes; a **board** is a whole machine built around the chip
> (pcengine-rust-fast); "x1.176" means 1.176 times the speed; "tier `x-rust-fast`" is the
> family's name for a speed fork.

## From the README (2026-12-07)

huc6270-rust's speed fork, tier `x-rust-fast` (crate `huc6270`, the same API plus `holding` and
`drawn_row` for the fast board): a fork of huc6270-rust (remote `upstream`) carrying the VDC
changes pcengine-rust-fast had kept in its own `src/vdc/` (the background drawn a bitplane byte
at a time from a table, straight into the row; the next event folded by hand; the row lent
without a copy). They were measured and kept there (pcengine-rust-fast docs/status.md and
not-kept.md); this repository makes no speed claim of its own. Created 2026-12-07 when the VDC
left the boards for its own core.

## The three changes

| Change | In the code | What a host sees |
| --- | --- | --- |
| A background tile line's eight pixels come from a table indexed by a bitplane byte (four lookups ORed), and are drawn straight into the line's row | `background::row_into`; `row` calls it | nothing: `row` and `pixel_row` return what they did |
| The chip's next event is the earlier of its candidates, worked out by hand and not through an iterator | `earlier` and `next_event` in `chip.rs` | nothing |
| The row can be read where it lies | `Vdc::drawn_row(dots) -> Option<&[u16]>`: the row without a copy, when the line was drawn at that width; `pixel_row` still returns a copy | one added method |

One more method was added for the fast board: `Vdc::holding()`, true while a wait the chip
asked of the processor has not yet been collected with `take_hold`. Nothing else in the public
API differs from huc6270-rust, and saved state is the same.

## Where the speed was measured, and what is not known

Not here. The changes were made, timed and kept inside pcengine-rust-fast while the chip was
still that repository's video module, and its `docs/fast-manual.md` (its README
until 2026-12-22) records each as an A/B (two builds timed in alternation) against the build
before it, on a desktop processor:

| Change | Factor recorded in pcengine-rust-fast's `docs/fast-manual.md` |
| --- | ---: |
| The next event by hand | x1.176 |
| The tile line from a bitplane table, drawn into the row | x1.038 |
| The line path without copies | x1.031 |

Read with these limits. The factors are for the whole emulator, not this chip alone. They were
taken before 2026-12-07, in another repository, on the code as it was there; pcengine-rust-fast's
`docs/not-kept.md` records that part of the third change (reusing the row's buffer) was later
removed, so x1.031 is not the figure for what remains. Nothing was measured in this repository:
it has no benchmark and no `scripts/ab.sh`, so there is no figure for this crate against
huc6270-rust, on several code layouts or on a browser or phone, which is where the fast board
is meant to run. Until such a measurement exists, the honest statement is "carries changes that
paid in the board when they were made", not "is N times faster".

## How identity with huc6270-rust is checked

The fork runs huc6270-rust's own gate on its own code: the same 80 generated cases compared
with huc6270-python, value by value and row by row, and huc6270-rust's 88 seeded faults (the 59
before and the sprite fetch's 28 plus 1 equivalent) plus three on the fork's code (the bitplane
spread, the earlier-of-two fold, the next event forgetting the raster compare): 90 of 90 caught
and 1 equivalent not counted ([status.md](status.md)). The sprite-fetch wait's scan runs only
when a word is written or read in the window; no speed claim was made for it. It is not compared
with huc6270-rust directly; both are compared with the same reference on the same cases.
pcengine-rust-fast then runs the fork inside the whole machine (its own `docs/status.md`).
