# Writing NovaBar plugins

A plugin adds a widget kind to the gallery. It is a folder in
`%LOCALAPPDATA%\NovaBar\data\plugins\` (Settings → Plugins → *Open plugins folder*):

```
plugins/
  examples.moon-phase/
    plugin.json    manifest: name, settings, permissions
    widget.wasm    the widget, compiled to WebAssembly
```

NovaBar loads plugins at start-up. A broken plugin is listed under
Settings → Plugins with the reason and never stops the others. If a plugin
is removed, its cards stay in the dock as "Unavailable" (with their settings
and data kept) until it is reinstalled or the card is removed.

## Sandbox

Plugins run in [wasmi](https://github.com/wasmi-labs/wasmi), a WebAssembly
interpreter written in Rust:

| Rule | Effect |
| --- | --- |
| **No imports.** The host provides no functions; modules that import anything (WASI included) are rejected. | No files, sockets, processes, clock, randomness or UI access. |
| 50 million instructions ("fuel") per call | An endless loop stops the plugin instead of the dock. |
| 64 MB memory, 4 MB module, 256 KB messages | Bounded resource use. |
| Every reply is validated and trimmed (text lengths, ≤ 12 list rows, ≤ 4 buttons, icons must be SVG path data) | A plugin cannot break the dock's layout. |
| A crash shows "Stopped" on the card | Changing the plugin's settings restarts it. |
| Notifications: at most one per minute per card | |

What a plugin *can* get, only if `plugin.json` asks for it (the gallery
shows this in the widget's description):

* `"system": true`: CPU, memory, network, GPU, disk, battery and CPU
  temperature readings with each update (`null` where the machine does not
  expose a reading).
* `"http": ["api.example.com"]`: NovaBar GETs JSON from `https://` URLs on
  those exact hosts on the plugin's behalf (≥ 60 s interval, 200 KB reply
  cap). The plugin cannot set headers or send data in a request body, and it
  never gets your keys.

## plugin.json

```json
{
  "id": "examples.moon-phase",
  "name": "Moon Phase",
  "version": "1.0.0",
  "author": "NovaBar examples",
  "description": "Today's moon phase…",
  "category": "productivity",
  "icon": "M15.5 4.5a8 8 0 1 0 4 12a6.5 6.5 0 0 1-4-12z",
  "default_size": "medium",
  "update_secs": 600,
  "config": [
    { "key": "hemisphere", "label": "Hemisphere", "type": "choice",
      "options": [["north", "Northern"], ["south", "Southern"]], "default": "north" }
  ],
  "permissions": { "system": false, "http": [] }
}
```

* `id`: lowercase `author.name`. The widget kind becomes `plugin.<id>`.
* `category`: `productivity`, `system`, `ai`, `developer`, `media` or `internet`.
* Settings `type`: `bool`, `choice`, `number` (`min`, `max`, `step`) or
  `text` (`max_len`, optional `placeholder`). Each needs a `default`.
  NovaBar validates values against this schema before the plugin sees them.
  Settings appear in Customize like those of built-in widgets.
* Unknown keys are rejected.

## The Rust SDK

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
novabar-plugin-sdk = { path = "…/crates/novabar-plugin-sdk" }
```

```rust
use novabar_plugin_sdk::{export_plugin, Body, Item, Plugin, Update, Value, View};

struct Hello { now_ms: i64 }

impl Plugin for Hello {
    fn init(_config: &Value, _state: Option<&Value>) -> Self { Hello { now_ms: 0 } }
    fn update(&mut self, ctx: &Update) { self.now_ms = ctx.now_ms; }
    fn view(&self) -> View {
        View { compact: "Hi".into(), title: "Hello".into(), value: format!("{}", self.now_ms / 1000), ..Default::default() }
    }
}

export_plugin!(Hello);
```

Other hooks: `configure` (return `Err` to reject a value), `action`
(buttons in a `Body::Controls`), `fetch` + `data` (HTTPS), `state`
(user data NovaBar persists for you, ≤ 64 KB) and `take_notification`.

Build, validate exactly as the app will, and package:

```
cargo xtask plugin plugins/moon-phase                    # → target/plugins/examples.moon-phase/
cargo xtask plugin plugins/moon-phase --install <data dir>
```

## Raw ABI (other languages)

Export `memory`, `nb_alloc(len: i32) -> i32` and
`nb_call(ptr: i32, len: i32) -> i64`. The host writes a JSON message into the
buffer from `nb_alloc` and calls `nb_call`, which returns
`(reply_ptr << 32) | reply_len`. Messages:

| `event` | Fields |
| --- | --- |
| `init` | `config`, `state` (or `null`) |
| `configure` | `config` |
| `update` | `now_ms`, `utc_offset_min`, `system` (or `null`) |
| `action` | `id` |
| `data` | `ok` (the JSON) or `error` (text) |

Reply: `{"view": {...}, "state": …, "fetch": {"url", "interval_secs"} | null,
"notify": {"title", "body"} | null, "error": "…" | null}`. `view` has
`compact`, `title`, `value`, `detail`, `progress` (0–1), `health`
(`normal`/`warning`/`critical`/`pending`/`unsupported`) and `body`:
`{"type": "metric"}`, `{"type": "list", "items": [{"text", "secondary"}],
"placeholder"}` or `{"type": "controls", "headline", "subline", "caption",
"buttons": [{"id", "icon", "label", "primary", "enabled"}], "level"}`.
