#!/usr/bin/env bash
# Remove the installed client only. A running terminal can finish normally.
set -euo pipefail
if (( $# )); then echo "Usage: $0" >&2; exit 2; fi
if [[ -n ${NUO_HOME:-} ]]; then
    echo "Unset NUO_HOME to remove the per-user CLI." >&2
    exit 2
fi

if [[ -e "${PREFIX:-$HOME/.local}/share/nuo-cli/installer/cli.sha256" ]]; then
    echo "This CLI is managed by an external release installer; remove it with that installer." >&2
    exit 1
fi

cli="${PREFIX:-$HOME/.local}/bin/nuo"
if [[ -L $cli || ( -e $cli && ( ! -f $cli || ! -O $cli ) ) ]]; then
    echo "Refusing to remove a link or a file outside your ownership: $cli" >&2
    exit 1
fi
rm -f -- "$cli"
echo "CLI uninstalled ($cli)." >&2
