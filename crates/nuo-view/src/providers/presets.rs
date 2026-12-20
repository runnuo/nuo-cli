//! Client-owned custom connection template.
//!
//! Curated vendor templates are projected by the server from installed
//! Provider Plugin specs; only the generic bring-your-own-endpoint template
//! lives in the client.

use super::*;
use std::sync::LazyLock;

/// The `custom` provider's template — the generic bring-your-own-endpoint
/// definition. It is intentionally separate from server-supplied templates:
/// the Connections surface exposes "Add curated connection" and "Add custom
/// connection" as sibling actions.
pub static CUSTOM_TEMPLATE: LazyLock<ConnectionTemplate> =
    LazyLock::new(ConnectionTemplate::custom);
