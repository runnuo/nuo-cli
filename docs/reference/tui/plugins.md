# CLI plugins

CLI plugins extend the interactive terminal on the machine running `nuo`. They work with local and remote servers. Headless prompts and management commands do not load them.

## Install the console example

Run this from the CLI checkout on Linux, then restart the TUI.

```sh
install -Dm600 examples/plugins/console.json "${XDG_CONFIG_HOME:-$HOME/.config}/nuo-cli/plugins/console.json"
```

Open Settings → System & Info to see active CLI IDs. The [example](../../../examples/plugins/console.json) selects ASCII decorations, supplies a compact landing wordmark and adds F6 for Settings and F7 for Notices. Existing user content is preserved. A local `logo.txt` takes precedence over plugin art. The existing theme gallery continues to accept user theme files under `themes/`.

Set `"enabled": false` in the file or remove it and restart. Removing the example restores the terminal's detected character set, the usual landing logo and the original keymap. The server never sees these choices.

## Write a package

Place one JSON object in `plugins/<id>.json` under the CLI configuration directory. For example, `plugins/navigation.json` can contain

```json
{
  "schema_version": 1,
  "host": "cli",
  "id": "navigation",
  "behavior": {
    "shortcuts": [{"key": "f8", "action": "dashboard"}]
  }
}
```

The ID must match the filename stem and `[a-z][a-z0-9-]{0,63}`. The optional boolean `enabled` defaults to true. An enabled plugin must supply at least one contribution.

| Field | Values and behavior |
| --- | --- |
| `renderers.glyphs` | `"ascii"` selects the native ASCII glyph set. Omit to use terminal detection. |
| `renderers.wordmark` | Printable ASCII lines separated by JSON newline escapes, clipped to the landing panel. No escape codes, paths or command substitutions. |
| `behavior.shortcuts` | Array of objects with `key` from `"f5"` through `"f12"` and `action` from `"settings"`, `"dashboard"`, `"palette"`, `"help"` or `"notices"`. Shortcuts add aliases to the existing command router and follow its modal rules. |

Only regular files up to 64 KiB are loaded. Symlinks are rejected. On Unix the files must belong to you and disallow group and other writes. Project files are never discovered. Files load in ascending filename order. A wrong host, unsupported version, unknown field, malformed setting or collision rejects the whole package. Each renderer and each shortcut key has one owner. Existing shortcuts take priority. Check Notices for diagnostics.

## Tool display settings

Use Settings → Components to cycle between automatic, expanded and collapsed for a result type. Under `[default_expanded]` in `terminal.toml`, use `terminal`, `diff`, `code`, `list`, `table`, `tree`, `image`, `markdown` or `other`. Omit a key to use automatic disclosure. The `thinking` setting continues to control reasoning.

Old per-tool keys have no effect. Replace `execute_command` with `terminal`, combine `edit_text` and `write_file` under `diff`, and use `list` for listings, search results and checklists. Mixed content may fall under `other`. Manual toggles on a particular step take priority. The renderer follows the actual result, including when several plugins produce the same type.

## Server packages

Use `nuo-server plugin` on the server for providers, roles and executable tools. The server plugin pages in Settings apply to that server. The CLI never downloads renderers or executes plugin code from a tool result.

## Tool-specific recommendations

Settings → System & Info lists optional companions recommended by the current thread and their local status. A Web search companion selects the terminal's numbered link renderer. Install the JSON file from a local copy of the Web distribution.

```sh
nuo extension install /path/to/web-cli.json
nuo extension list
nuo extension disable web-cli
nuo extension enable web-cli
nuo extension upgrade /path/to/newer/web-cli.json
nuo extension uninstall web-cli
```

Restart the TUI after changes. Upgrade preserves a disabled binding and requires a higher integer version. Commands manage only the CLI configuration directory's `extensions/` files. Standalone `plugins/` settings, Desktop and server packages have independent lifecycles.
