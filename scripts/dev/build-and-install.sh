#!/usr/bin/env bash
# Build this checkout and install the CLI into the per-user prefix.
#
# Uses the `dev_fast` profile by default (incremental, no LTO, optimized) for
# fast local iteration. Pass `--release` for the shipping profile, or
# `--no-build` to install the already-built binary for that profile.
set -euo pipefail

if [[ -n ${NUO_HOME:-} ]]; then
    echo "Unset NUO_HOME to manage the per-user CLI." >&2
    exit 2
fi

profile=dev_fast
no_build=0
while (( $# )); do
    case "$1" in
        --release)
            profile=release
            shift
            ;;
        --no-build)
            no_build=1
            shift
            ;;
        *)
            echo "Usage: $0 [--release] [--no-build]" >&2
            exit 2
            ;;
    esac
done

repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
prefix="${PREFIX:-$HOME/.local}"
if [[ -e "$prefix/share/nuo-cli/installer/cli.sha256" ]]; then
    echo "This CLI is managed by an external release installer; update it with that installer." >&2
    exit 1
fi
dst="$prefix/bin/nuo"
target="${CARGO_TARGET_DIR:-target}"
[[ $target == /* ]] || target="$repo/$target"
built="$target/$profile/nuo"

if [[ $no_build == 0 ]]; then
    (cd "$repo" && cargo build --locked --profile "$profile" --bin nuo)
fi
[[ -x $built ]] || { echo "missing $profile binary: $built" >&2; exit 1; }

if [[ -L $dst || ( -e $dst && ( ! -f $dst || ! -O $dst ) ) ]]; then
    echo "Refusing to replace a link or a file outside your ownership: $dst" >&2
    exit 1
fi

mkdir -p "$prefix/bin"
tmp="$(mktemp "$prefix/bin/.nuo-install.XXXXXX")"
trap 'rm -f -- "$tmp"' EXIT
install -m 755 "$built" "$tmp"
mv -f -- "$tmp" "$dst"
trap - EXIT
echo "Installed nuo ($profile) -> $dst" >&2
