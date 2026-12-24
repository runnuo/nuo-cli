//! User-installed TUI extensions. Only this shell reads these manifests.
//! A package contributes typed choices to existing native rendering and input
//! paths. It cannot name a tool, run code or add a wire request.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::keymap::{
    CommandId, GlobalOverrides, Key, KeyCode, KeyModifiers, SurfaceOverrides, SurfaceVerb,
};

const MAX_BYTES: u64 = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema_version: u32,
    host: String,
    id: String,
    #[serde(default = "enabled")]
    enabled: bool,
    #[serde(default)]
    renderers: Renderers,
    #[serde(default)]
    behavior: Behavior,
}

fn enabled() -> bool {
    true
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Renderers {
    #[serde(default, deserialize_with = "slot")]
    glyphs: Option<Glyphs>,
    #[serde(default, deserialize_with = "slot")]
    wordmark: Option<String>,
}

fn slot<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Glyphs {
    Ascii,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Behavior {
    #[serde(default)]
    shortcuts: Vec<Shortcut>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shortcut {
    key: String,
    action: Action,
}

/// Only local navigation actions are available to extension packages.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Palette,
    Settings,
    Dashboard,
    Notices,
    Help,
}

impl Action {
    fn command(&self) -> CommandId {
        match self {
            Self::Palette => CommandId::CommandPalette,
            Self::Settings => CommandId::NavigateSettings,
            Self::Dashboard => CommandId::NavigateDashboard,
            Self::Notices => CommandId::OpenNotices,
            Self::Help => CommandId::OpenHelp,
        }
    }
}

#[derive(Default)]
pub(super) struct Plugins {
    pub ids: Vec<String>,
    pub wordmark: Option<Vec<String>>,
    pub warnings: Vec<String>,
    glyphs: Option<Glyphs>,
}

impl Plugins {
    pub fn load(
        dir: &Path,
        profile: &mut graticule::TerminalProfile,
        global: &mut GlobalOverrides,
        surface: &SurfaceOverrides,
    ) -> Self {
        let mut plugins = Self::default();
        match candidates(dir) {
            Ok(paths) => {
                for path in paths {
                    if let Err(reason) = plugins.register(&path, global, surface) {
                        plugins.warnings.push(format!(
                            "CLI plugin {:?} ignored: {reason}",
                            path.file_name().unwrap_or_default()
                        ));
                    }
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => plugins
                .warnings
                .push(format!("Cannot read CLI plugins: {err}")),
        }
        if let Some(Glyphs::Ascii) = plugins.glyphs {
            profile.charset_standard = graticule::CharsetStandard::Ascii;
        }
        plugins
    }

    fn register(
        &mut self,
        path: &Path,
        global: &mut GlobalOverrides,
        surface: &SurfaceOverrides,
    ) -> Result<(), String> {
        let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err("expected a regular file up to 64 KiB".into());
        }
        let bytes = nuo_host::secure_file::read_private(path).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("file exceeds 64 KiB".into());
        }
        // Don't echo arbitrary manifest contents onto the user's terminal.
        let plugin: Manifest = serde_json::from_slice(&bytes).map_err(|e| {
            format!(
                "invalid manifest at line {}, column {}",
                e.line(),
                e.column()
            )
        })?;
        if plugin.host != "cli" || plugin.schema_version != 1 {
            return Err("expected host cli and schema_version 1".into());
        }
        let id = &plugin.id;
        if path.file_stem().and_then(|s| s.to_str()) != Some(id)
            || id.len() > 64
            || !id.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err("invalid id or filename mismatch".into());
        }
        if !plugin.enabled {
            return Ok(());
        }
        if plugin.renderers.glyphs.is_none()
            && plugin.renderers.wordmark.is_none()
            && plugin.behavior.shortcuts.is_empty()
        {
            return Err("no contributions".into());
        }
        if plugin.renderers.glyphs.is_some() && self.glyphs.is_some() {
            return Err("glyph renderer already registered".into());
        }
        let wordmark = match plugin.renderers.wordmark {
            Some(_) if self.wordmark.is_some() => return Err("wordmark already registered".into()),
            Some(text) => {
                if !text
                    .bytes()
                    .all(|b| b == b'\n' || (b' '..=b'~').contains(&b))
                {
                    return Err("wordmark requires printable ASCII and line breaks".into());
                }
                Some(super::render::parse_logo(&text).ok_or("empty wordmark")?)
            }
            None => None,
        };

        // Stage all aliases first. Preserve the user's shortcuts and the
        // terminal's typing, navigation, search, help and diff keys.
        let mut aliases = Vec::new();
        for shortcut in plugin.behavior.shortcuts {
            let Some(n) = shortcut
                .key
                .strip_prefix('f')
                .and_then(|n| n.parse::<u8>().ok())
                .filter(|n| (5..=12).contains(n) && shortcut.key == format!("f{n}"))
            else {
                return Err("shortcut must be f5 through f12".into());
            };
            let key = Key {
                code: KeyCode::F(n),
                modifiers: KeyModifiers::NONE,
            };
            if super::keymap::resolve_global_key_with(key, global).is_some()
                || SurfaceVerb::ALL.iter().any(|v| surface.matches(key, *v))
                || aliases.iter().any(|(k, _)| k == &key)
            {
                return Err(format!("f{n} already bound"));
            }
            aliases.push((key, shortcut.action.command()));
        }
        global.add_plugin_aliases(aliases);
        if plugin.renderers.glyphs.is_some() {
            self.glyphs = plugin.renderers.glyphs;
        }
        if wordmark.is_some() {
            self.wordmark = wordmark;
        }
        self.ids.push(plugin.id);
        Ok(())
    }
}

fn candidates(dir: &Path) -> io::Result<Vec<PathBuf>> {
    if !dir.is_absolute() || !dir.symlink_metadata()?.is_dir() {
        return Err(io::Error::other(
            "expected an absolute, non-symlink directory",
        ));
    }
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "json") {
            paths.push(path);
        }
    }
    paths.sort_unstable();
    Ok(paths)
}

#[cfg(test)]
mod tests;
