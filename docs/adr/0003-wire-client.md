---
id: ADR-0003
title: "Terminal-owned Wire client"
status: accepted
date: 2026-12-20
scope: [nuo-cli]
---

# 0003. Terminal-owned Wire client

Own session discovery, handshakes, transport selection and UI state in the terminal client. Use protocol vocabulary and host primitives directly. Keep execution, model adapters and daemon storage outside the dependency tree. Service lifecycle remains supervisor-owned.

The independent Wire job runs the actual CLI against an isolated daemon. Verify local and authenticated remote status, protocol agreement, endpoint disclosure and token redaction. The server supplies the fixture and the CLI owns the assertions. This replaces the shared client in ADR-0002.

Run `python3 scripts/check_architecture.py` from this workspace to check its dependencies.
