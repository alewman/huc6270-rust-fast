#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# The reference, huc6270-python at the commit below, into external/ with a PyPy venv.
# Usage: scripts/fetch_reference.sh [SOURCE]   (a git URL or a local clone; default GitHub)
set -euo pipefail
# bd8ac38 (2026-12-07): the HuC6270 broken out of pcengine-python with its history, the line
# geometry as parameters, the PC-FX's 16-bit port and raw pixels.
COMMIT=bd8ac388434d3b7a0323fbdafac80233023b4789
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
