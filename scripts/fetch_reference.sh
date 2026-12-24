#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# The reference, huc6270-python at the commit below, into external/ with a PyPy venv.
# Usage: scripts/fetch_reference.sh [SOURCE]   (a git URL or a local clone; default GitHub)
set -euo pipefail
# adadbe0 (2026-12-23): the vertical blanking flag hangs from the display start (vblank_lead,
# 24 dots before it) and the first display line's scroll is right at every HDS (early latch and
# latch in place of _stepped), over ee7c482, the raster compare hanging from the display's end
# and the scroll taken in one step (pcengine-python docs/raster-line.md); over a7170c4, which
# added the vram_words option (a7170c4's option is not carried here; the default, 32,768 words,
# is unchanged), over bd8ac38 (the HuC6270 broken out of pcengine-python with its history, the
# line geometry as parameters, the PC-FX's 16-bit port and raw pixels).
COMMIT=adadbe02de4c243449b8a18246da96a4c0730b60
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
