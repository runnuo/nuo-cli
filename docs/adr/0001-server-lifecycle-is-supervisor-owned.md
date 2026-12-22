---
id: ADR-0001
title: "The CLI never starts a server: lifecycle belongs to a supervisor"
status: accepted
date: 2026-12-04
scope: [nuo-cli, nuo-client, discovery, server-commands, update]
superseded_by: null
negative_knowledge: true
---

# 0001. The CLI never starts a server: lifecycle belongs to a supervisor

- Status: Accepted (updated 2026-12-20: deployment scripts own unit installation; supervisor owns lifecycle verbs)
- Date: 2026-12-04

## Context

Early clients spawned, daemonized, and owned a local `nuo-server`, including
spawn locks, startup polling, idle retirement, executable-image drift detection,
and a client-side respawn update path. That made the client a parent without
supervision and created races with service managers, updates, and multiple
clients.

## Decision

**A supervisor owns the `nuo-server` process. The CLI discovers, connects,
observes, probes, and sends control-plane verbs; it never forks, daemonizes, or
replaces a server.**

- **Deployment and service lifecycle are not the CLI's.** The server repository's
  deployment scripts render and install the shipped systemd templates; the OS
  supervisor owns `start|stop|restart|status`. The `nuo-server` binary has no
  service-management subcommand and the CLI has no `server install/start/restart`
  verbs.
- **Read-only commands never activate.** `nuo status` and its probes,
  `nuo thread ls`, and diagnostics use passive discovery. A missing or stale
  record is reported, not repaired by spawning.
- **Active interactive/headless sessions may wake a supervisor socket.** When no
  discovery record exists, `nuo` may make one connection attempt to the
  well-known local endpoint (or configured port) so socket activation can start
  the service, then wait for the discovery record. It still never spawns a
  process itself.
- **Compatibility is protocol-only.** The client validates the discovered
  protocol number and handshake; it does not compare executable images or
  process parentage. The supervisor owns binary replacement and restart.
- **Client updates are client-only.** `nuo update` replaces only the CLI image;
  server upgrades are installed and restarted through the server repository and
  its supervisor.

## Consequences

- The server survives client exit by construction.
- Two clients cannot race a spawn: the supervisor serializes service startup.
- `nuo status` and passive probes have no lifecycle side effects.
- A foreground `nuo-server` or a systemd user service both work; no hidden
  daemon is created by a client.

## Discarded Alternatives

- **Client-spawned detached server** — retired: ambiguous ownership, spawn
  races, stale-image bookkeeping.
- **In-process server inside the CLI** — violates the zero-backend dependency
  boundary and couples terminal exit to daemon lifetime.
- **Client-installed unit files** — two copies of deployment templates drift;
  the server repository's static templates and deployment scripts are the single
  source.
