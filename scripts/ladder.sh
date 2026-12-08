#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# The gate: fmt and clippy (rustup stable), cargo test, the lockstep of 80 generated cases against
# the reference (scripts/lockstep.py, the reference's traces kept in external/refcache, keyed by
# its commit), and with --faults the seeded faults. Stops at the first failure.
#   scripts/fetch_reference.sh [SOURCE]   # once, and after a repin
#   nice taskset -c 0-19,21-31 scripts/ladder.sh [--faults]
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
export PYPY_GC_NURSERY="${PYPY_GC_NURSERY:-1M}"
JOBS=${JOBS:-2}
step() { printf '\n== %s\n' "$*"; }
step "0. format, lint (rustup stable), cargo test --release"
STABLE=$(ls -d "$HOME"/.rustup/toolchains/stable-*/bin 2>/dev/null | head -1 || true)
LINT_CARGO=cargo
[ -n "$STABLE" ] && LINT_CARGO="env PATH=$STABLE:$PATH $STABLE/cargo"
$LINT_CARGO fmt --check
nice $LINT_CARGO clippy --release --all-targets --target-dir external/target-clippy-stable -- -D warnings
TESTS=$(nice cargo test --release 2>&1) || { printf '%s\n' "$TESTS" | tail -30; echo "cargo test: FAILED"; exit 1; }
echo "cargo test: $(printf '%s\n' "$TESTS" | grep -o '[0-9]* passed' | awk '{ n += $1 } END { print n }') tests pass"
step "1. the lockstep: 80 generated cases against huc6270-python"
nice python3 scripts/lockstep.py --cases 80 --jobs "$JOBS" --quiet --reference-cache external/refcache
if [ "${1:-}" = "--faults" ]; then
    step "2. seeded faults (each caught)"
    nice python3 scripts/seeded_faults.py --jobs "$JOBS"
fi
step "ladder passed"
