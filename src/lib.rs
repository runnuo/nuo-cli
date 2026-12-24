//! Standalone terminal client (CLI + interactive TUI) for `nuo-server`.
//!
//! Communicates with `nuo-server` exclusively over the Wire Protocol (`nuo-protocol`).
//! The interactive terminal shell lives in [`shell`] behind the default-on
//! `interactive` feature; the pure presentation substrates it renders through are
//! `nuo-ui-primitives` and `nuo-view`.

// Unit tests assert by panicking: a failed `unwrap`/`expect`/`panic!` *is* the
// test result. `cfg_attr(test, ..)` scopes that exemption to the test build only,
// so the shipped graph stays under the workspace `deny` for these lints.
#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, unsafe_code)
)]

/// Local extension API supported by this client.
pub const EXTENSION_HOST: nuo_host::extensions::Host = nuo_host::extensions::Host {
    name: "cli",
    api: 1,
    renderer: "numbered_links",
};

pub mod build_info;
pub mod continuity;
pub mod dev_env;
pub mod monitor_rows;
pub mod transport;
pub mod update;

#[cfg(feature = "interactive")]
pub mod shell;
#[cfg(feature = "interactive")]
pub use shell::*;
