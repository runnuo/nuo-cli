---
id: ADR-0002
title: "nuo-cli consumes nuo-lib contracts and nuo-client with zero mirrored crates"
status: accepted
date: 2026-12-08
scope: [nuo-cli, nuo-lib, nuo-client, nuo-protocol, nuo-host]
superseded_by: null
negative_knowledge: true
---

# 0002. `nuo-cli` consumes `nuo-lib` contracts and `nuo-client` with zero mirrored crates

> Current workspace and dependency decisions are in [ADR-0003](0003-wire-client.md).

- Status: Accepted
- Date: 2026-12-08
- Builds on: [ADR-0001](0001-server-lifecycle-is-supervisor-owned.md)

## Context

`nuo-cli` previously mirrored protocol/host crates locally and owned its own
discovery, attach, control, monitor, and remote transport. That caused drift
between terminal and server contracts and forced desktop clients to reimplement
transport.

## Decision

1. **Only client-specific crates live in `nuo-cli/crates/`**: `nuo-cli`,
   `nuo-view`, and `nuo-ui-primitives`.
2. **Shared code comes from `../nuo-lib`**: `nuo-client`, `nuo-protocol`,
   `nuo-tool`, `nuo-host`, and test-only `nuo-wire`.
3. `nuo-cli` re-exports `nuo_client::transport` and `nuo_client::dev_env` as
   its transport/dev-environment façade; no transport implementation lives here.
4. `nuo-cli` links no runtime/engine/persistence/provider/sandbox crate; it is a
   Wire 48 client only.

## Invariants

- **[INV-CLI-01]** Zero mirrored protocol/ABI/host crates in `nuo-cli`.
- **[INV-CLI-02]** Zero runtime/engine dependencies in `nuo-cli`.

## Consequences

- One transport implementation serves CLI and desktop.
- Local builds require sibling `../nuo-lib` (standard in the workspace).
- Client transport tests live in `nuo-lib/crates/nuo-client`.
