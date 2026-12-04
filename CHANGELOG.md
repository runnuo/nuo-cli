# Changelog

All notable changes to `nuo-cli` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.0.1] - 2026-12-04

### Added

- Standalone pure-protocol terminal client (`nuo`) with interactive TUI,
  headless one-shot mode, and remote `--remote`/`--token` connections.
- Client-side discovery of the server's command catalog, including the
  two-stage `@file:`/`@skill:` mention completion contract.
- OAuth-first and API-key provider onboarding flows driven by the server's
  connection surface.

### Changed

- The client mirrors the server's built-in command vocabulary exactly; the
  server catalog remains the single owner of the grammar.
- All workspace crates are versioned in lockstep at `0.0.1`.
