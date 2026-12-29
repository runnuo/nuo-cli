# nuo-cli

Standalone pure-protocol terminal client (CLI + interactive TUI) for [`runnuo/nuo-server`](https://github.com/runnuo/nuo-server).

`nuo-cli` has **zero backend runtime dependencies**: it links Wire contracts and host primitives from `nuo-lib`, and speaks the documented Wire Protocol over local IPC or WebSocket/HTTP. It never spawns or owns the server process.

[Local verification](docs/dev/guides/local-verification.md)

## Agents

Use `/agent` to list definitions, `/agent NAME` to switch in place, or
`/agent NAME --new` to start a fresh thread. The headless form is
`nuo thread open --agent NAME`. Thread filters also accept `--agent`.
Older scripts can keep using `/role` and `--role`.

## Packages

Use `nuo package list` to browse the signed catalog and
`nuo package install ID` to review an installation. For a local skill, run
`nuo package skill install ./my-skill`. Both commands preview changes first.
Review the destination, permissions and files before repeating the same
command with `--apply PLAN`. See [packages and skills](docs/reference/commands.md#packages-and-skills)
for scopes, bundle receipts and removal. Owner operations require a local
Wire 54 daemon.

## Server plugin actions

Use `nuo action list` to discover actions on the local daemon. Run
`nuo action PLAN ACTION [EVENT_ID] [--json]`. Only triggers take an event
ID. For a network connection use `nuo action --remote ADDR list` with
NUO_TOKEN set. The owner chooses which actions to share per schedule.
Local UI extensions remain separate.

## Project setup

Run `nuo init [DIR]` to create missing skills, instructions, an example skill,
`AGENTS.md` and a starter `.gitignore`. Existing files are preserved.
This command runs locally and does not require a daemon.

## Quick Start

1. Start [`nuo-server`](https://github.com/runnuo/nuo-server) (foreground, systemd user service, or socket unit).
2. Run the client:

```bash
cargo run --bin nuo
```

To build and install this checkout into `${PREFIX:-$HOME/.local}/bin/nuo`:

```bash
./scripts/dev/build-and-install.sh            # dev_fast profile: seconds per edit
./scripts/dev/build-and-install.sh --release  # shipping profile
./scripts/dev/build-and-install.sh --no-build # install already-built binary
./scripts/dev/uninstall.sh
```

Remote server:

```bash
# Supply NUO_TOKEN via your secret manager. Plaintext requires a loopback IP.
nuo --remote wss://nuo.example.com
```

The default build runs both `--headless` prompts and the TUI. A build with `--no-default-features` is for management commands only.

## CLI plugins

[Install a local CLI plugin](docs/reference/tui/plugins.md) for ASCII glyphs, landing art and navigation shortcuts. [console.json](examples/plugins/console.json) is a complete example. Server tools, roles and providers remain under `nuo-server plugin`.

## Workspace Layout

- `src/` — `nuo` binary (CLI commands, headless mode, interactive TUI shell)
- `crates/nuo-view` — pure, zero-IO domain presentation views
- `crates/nuo-ui-primitives` — domain-agnostic terminal UI primitives and themes

## Documentation

- [Getting Started](docs/tutorials/getting-started.md)
- [Build and Run](docs/how-to/build-and-run.md)
- [Command Reference](docs/reference/commands.md)
- [Terminal UI Reference](docs/reference/tui/index.md)
- [The Terminal UI](docs/explanation/tui.md)
- [Terminal Shortcuts & Conflicts](docs/explanation/terminal-shortcuts-and-conflicts.md)
- [Architectural Decision Records](docs/adr/README.md)

## Wire integration test

Run from the linked checkout with `../nuo-server-local` alongside it.
The server fixture starts a private daemon and runs this project's assertions.
From a primary checkout or a flat CI checkout, use `../nuo-server` instead.

```sh
cargo build --locked --bin nuo
(cd ../nuo-server-local && cargo build --locked --bin nuo-server)
python3 ../nuo-server-local/scripts/check_wire.py --peer python3 scripts/check_wire.py
```

For the package round trip, use a trusted offline catalog fixture containing
`release-review` and `scout-suite` with its object store. Set the pin to
the reviewed SHA-256 of `catalog.json`. The test injects this fixture only
in the test binary and exercises the local Wire 54 owner channel.

```sh
export NUO_TEST_PACKAGE_CATALOG=/absolute/path/to/catalog-directory
export NUO_TEST_PACKAGE_PIN=REVIEWED_SHA256
python3 ../nuo-server-local/scripts/check_wire.py --peer sh -c \
  'cargo test --locked -p nuo-cli --bin nuo --no-default-features package_owner_round_trip -- --ignored'
```

## Linked development checkout

Use `runnuo/workspace/nuo-cli-local/` on branch `local` for development.
The primary checkout is `runnuo/main/nuo-cli/` on `main`. Keep
`nuo-lib` under `runnuo/workspace/`.

Check `git worktree list` before creating a checkout. For a new branch,
run these commands from `runnuo/main/nuo-cli/`. If `local` already exists
without a checkout, use `git worktree add ../../workspace/nuo-cli-local local`
for the second command.

```sh
python3 scripts/dev.py setup
git worktree add -b local ../../workspace/nuo-cli-local main
```

Skip creation for an existing checkout. From `runnuo/workspace/nuo-cli-local/` run

```sh
git status --short --branch
python3 scripts/dev.py setup
python3 scripts/dev.py doctor
```

Keep the generated lockfile and any local Netune pin adjustment unstaged. Use `python3 scripts/dev.py verify-graph` to verify the locked dependency graph before promotion.

[Project governance](docs/governance.md)
