#!/usr/bin/env bash
# Build this checkout, install the client into the per-user prefix, then run it.
set -euo pipefail

if [[ -n ${NUO_HOME:-} ]]; then
    echo "Unset NUO_HOME to manage the per-user CLI." >&2
    exit 2
fi

repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
prefix="${PREFIX:-$HOME/.local}"
cli="$prefix/bin/nuo"
target="${CARGO_TARGET_DIR:-target}"
[[ $target == /* ]] || target="$repo/$target"
built="$target/release/nuo"

no_build=0
if [[ ${1:-} == --no-build ]]; then
    no_build=1
    shift
fi
if [[ ${1:-} == -- ]]; then
    shift
fi

if [[ $no_build == 0 ]]; then
    (cd "$repo" && cargo build --locked --release --bin nuo)
fi
[[ -x $built ]] || { echo "missing release binary: $built" >&2; exit 1; }

if [[ -L $cli || ( -e $cli && ( ! -f $cli || ! -O $cli ) ) ]]; then
    echo "Refusing to replace a link or a file outside your ownership: $cli" >&2
    exit 1
fi
mkdir -p "$prefix/bin"
tmp="$(mktemp "$prefix/bin/.nuo-install.XXXXXX")"
trap 'rm -f -- "$tmp"' EXIT
install -m 755 "$built" "$tmp"
mv -f -- "$tmp" "$cli"
trap - EXIT
exec "$cli" "$@"
