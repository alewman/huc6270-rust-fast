#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# The reference, huc6270-python at the commit below, into external/ with a PyPy venv.
# Usage: scripts/fetch_reference.sh [SOURCE]   (a git URL or a local clone; default GitHub)
set -euo pipefail
# 49ea495 (2026-12-24, sprite-fetch-2026-12-23): the CPU waits while the next line's sprites
# are fetched (SPRITE_FETCH_DOTS, HELD_REGISTERS, fetch_sprites/sprite_fetch_end, slot_time and
# Sequencer.line_to_come; pcengine-python docs/sprite-fetch.md: DOC for the slots, OBSERVED on
# Mesen2 for the wait and its start, Beetle PCE against, no console asked), over d2bb35e (a
# display as long as the line), over adadbe0 (the vertical blanking flag hangs from the display
# start and the first display line's scroll is right at every HDS; pcengine-python
# docs/raster-line.md), over ee7c482 (the raster compare hangs from the display's end and the
# scroll is taken in one step), over a7170c4 (which added the vram_words option; not carried
# here, the default 32,768 words is unchanged), over bd8ac38 (the HuC6270 broken out of
# pcengine-python with its history, the line geometry as parameters, the PC-FX's 16-bit port and
# raw pixels).
COMMIT=49ea49561241a43e7fab325c3a76422399b7879f
ROOT=$(cd "$(dirname "$0")/.." && pwd)
DEST="$ROOT/external/huc6270-python"
SOURCE=${1:-https://github.com/alewman/huc6270-python.git}
PYTHON=${PYTHON:-pypy3}
[ -d "$DEST/.git" ] || git clone -q "$SOURCE" "$DEST"
git -C "$DEST" fetch -q "$SOURCE" "$COMMIT" 2>/dev/null || true
git -C "$DEST" checkout -q "$COMMIT"
[ "$(git -C "$DEST" rev-parse HEAD)" = "$COMMIT" ] || { echo "not at $COMMIT" >&2; exit 1; }
[ -x "$DEST/.venv-pypy/bin/python" ] || "$PYTHON" -m venv "$DEST/.venv-pypy"
"$DEST/.venv-pypy/bin/python" -m pip install -q --force-reinstall -e "$DEST"
