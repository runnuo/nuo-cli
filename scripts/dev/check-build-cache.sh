#!/usr/bin/env bash
# Assert that a no-change rebuild is a cache hit.
#
# A build script that mutates one of its own `rerun-if-changed` inputs — for
# example watching `.git/index` and then running `git status`, which refreshes
# the index — makes cargo recompile the package on every build. This guard
# fails when that regresses and prints cargo's `Dirty` reason.
#
# Usage: check-build-cache.sh [cargo build args...], e.g. `--bin nuo`.
set -euo pipefail

repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo"

# First pass absorbs whatever state the cache is in.
cargo build --locked "$@" >/dev/null

log="$(mktemp)"
trap 'rm -f -- "$log"' EXIT
if ! cargo build --locked "$@" -v >"$log" 2>&1; then
    cat "$log"
    exit 1
fi
if grep -qE '^[[:space:]]*Compiling' "$log"; then
    cat "$log"
    echo >&2
    echo "phantom rebuild: the second 'cargo build $*' recompiled with no source" >&2
    echo "changes (see the 'Dirty' line above for the file that triggered it)." >&2
    exit 1
fi
cat "$log"
