//! Full-screen scene destinations.
//!
//! A **scene** is an independent, full-screen destination (`Conversation`, `Dashboard`,
//! `Settings`, `Subagent`). Dialogs and sheets float over scenes and
//! never own the full screen.
pub mod settings;

pub use settings::{
    ConfigFocus, ConfigRects, SettingsCategory, SettingsCategoryId, SettingsProps,
    detail_item_count, draw_settings_view, resolve_category, settings_categories,
};
