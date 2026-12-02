# NovaBar

A native, Rust-only floating dock and widget ecosystem for Windows: a glass
capsule at the top or bottom of the screen that springs open into live widget
cards.

**Website:** <https://davlatfarruxov.github.io/novabar/> · **Download:** [latest release](https://github.com/davlatfarruxov/novabar/releases/latest) · License: MIT or Apache-2.0 ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE))

* 100 % Rust: Slint UI, `windows-rs` for Win32/DWM, Tokio, SQLite (`rusqlite`),
  `sysinfo`, `tracing`. No web technology.
* Local-first: no telemetry. NovaBar only goes online for integration widgets you add
  (each calls one documented API); with none in your dock it makes no network requests.

Connecting Gmail, Google Calendar or Spotify: [`docs/ACCOUNTS.md`](docs/ACCOUNTS.md).
Writing plugins: [`docs/PLUGINS.md`](docs/PLUGINS.md). Testing on Windows: [`docs/WINDOWS-TEST-CHECKLIST.md`](docs/WINDOWS-TEST-CHECKLIST.md). Translating: [`docs/TRANSLATING.md`](docs/TRANSLATING.md).
See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the design (framework
choice, threading, widget contract, window management).

## Status: Phases 1–5 implemented (Windows runtime verification pending)

### Implemented

| Feature | Where | Verification |
|---|---|---|
| Cargo workspace, 8 crates | `crates/` | builds for `x86_64-pc-windows-gnu` and Linux, clippy-clean on both |
| Transparent, frameless, always-on-top dock | `novabar-ui/ui/dock.slint`, `novabar-windows` | run on Linux/X11 with a compositor (screenshots); **Windows build run under Wine**: dock shown at the top of the work area, live widgets, hover-expand |
| Compact ⇄ expanded states, spring animation, cross-fade | `dock.slint`, `controller.rs` | xdotool test: hover expands, click pins, click collapses, window resizes 384×68 ⇄ 768×210 |
| Hover-intent expansion, click-to-pin | `controller.rs` | same |
| Widgets: Clock, CPU, RAM, Network | `novabar-widgets` | unit tests + live values in screenshots |
| Clicking the clock card toggles seconds (persisted) | `clock.rs`, `runtime.rs` | end-to-end test reads the new config back from SQLite |
| Pending / Unsupported shown distinctly from zero | `Metric<T>`, widgets | unit tests |
| Dark / light themes from JSON (`assets/themes`), follow Windows theme | `theme.rs`, `controller.rs` | light + bottom-edge run (screenshot) |
| SQLite: migrations, settings, widget layout, per-minute metric history (7-day retention) | `novabar-storage`, `runtime.rs` | unit tests + DB inspected after runs |
| Top / bottom edge, work-area aware, per-monitor DPI, multi-monitor selection | `geometry.rs`, `display.rs` | unit tests (geometry); monitor enumeration test passes under Wine |
| Tool window (no taskbar/Alt+Tab), no focus stealing | `dock_window.rs` | compiled only |
| DWM: rounded-corner control, border off, optional Acrylic/Mica with fallback | `dock_window.rs` | compiled only |
| System tray menu (expand, show/hide, edge, theme, material, next display, autostart, quit), re-added if Explorer restarts | `shell.rs` | tray icon created under Wine; menu not exercised |
| Global hotkeys: Ctrl+Alt+N (expand), Ctrl+Alt+H (show/hide) | `shell.rs` | registered under Wine (shortcut hint shown); key presses not exercised |
| Hide while a fullscreen app is focused | `display.rs`, `shell.rs` | compiled only |
| Launch at sign-in (HKCU Run key) | `autostart.rs` | Run-key round-trip test passes under Wine |
| Single instance, file logging, panic logging | `instance.rs`, `logging.rs` | compiled / run on Linux |
| **Phase 2** | | |
| Widget bodies: Metric / Calendar / List / Text; schema-driven settings; per-instance user data | `novabar-core/src/widget.rs` | unit tests |
| Runtime add / remove / reorder / resize / show-hide / configure (validated, rolled back on error) | `host.rs`, `runtime.rs` | unit tests + xdotool session |
| Calendar (month grid, today, paging, Monday/Sunday start) | `calendar.rs` | unit tests + paged in the live dock |
| Notes (saved as you type, 700 ms debounce, 10k-char limit) | `notes.rs` | typed in the live dock; text read back from SQLite |
| To-do (Enter to add, click to tick, remove, hide-completed, 50 items) | `todo.rs` | typed in the live dock; items read back from SQLite |
| Drag-and-drop reordering in the expanded dock (ghost card + insertion marker) | `dock.slint`, `controller.rs`, `drop_row` | unit tests + xdotool drag; order read back from SQLite |
| Widget gallery: categories, search, live previews, add, remove, resize, reorder, show/hide, settings | `gallery.slint`, `controller.rs` | xdotool session (screenshots), DB checked after each edit |
| Docks wider than the screen scroll horizontally (wheel / arrows) | `dock.slint` | compiled; not exercised (test layout fit on screen) |
| Migration 0002 `widget_state` (cascade-deleted with its widget; layout saves no longer delete-and-reinsert) | `migrations/`, `novabar-storage` | unit tests |
| Dock accepts keyboard focus only while a text field is being edited | `dock_window.rs` (`set_keyboard_focusable`) | compiled only |
| **Phase 3** | | |
| Dedicated sampler thread owning all OS handles; widgets request changes via `SystemCommand` | `novabar-monitoring/src/lib.rs` | unit tests (spawn, publish, command, prompt join) |
| GPU usage (PDH `GPU Engine`, Task Manager aggregation), adapter name + VRAM (DXGI) | `win/gpu.rs`, `gpu.rs` | aggregation unit-tested; PDH/DXGI initialise under Wine (no GPU there → Unsupported) |
| GPU temperature: NVIDIA via NVML (loaded from `System32` by absolute path); Linux amdgpu sysfs | `gpu.rs` | sysfs parser tested on fixtures; NVML compiled only |
| CPU temperature (sysinfo sensors, package-sensor selection) | `sensors.rs` | selection unit-tested; no sensors in the test VM (shows n/a) |
| Disk: system-volume free space + live read/write activity | `sensors.rs`, `disk.rs` | **live on Linux** (screenshot) |
| Battery: Windows `GetSystemPowerStatus`, Linux power-supply sysfs | `power.rs`, `battery.rs` | both decoders unit-tested; no battery in the test VM (shows n/a) |
| Now Playing: Windows media session (GSMTC) title/artist/app, prev/play-pause/next | `win/media.rs`, `media.rs` | widget logic unit-tested; layout checked with design fixture; WinRT initialises under Wine (API absent there → Unsupported) |
| Volume: default-device master volume, mute, step (Core Audio) | `win/audio.rs`, `volume.rs` | widget logic unit-tested; layout checked with design fixture; Core Audio initialises under Wine (no device → Unsupported) |
| New widgets: GPU, CPU temp, GPU temp, Disk, Battery, Now Playing, Volume (14 total) | `novabar-widgets` | unit tests; all render in the live dock |
| **Phase 4** | | |
| Widgets declare `DataRequest`s; async scheduler with backoff, rate-limit handling, stale-result discard, panic containment | `novabar-core/src/integration.rs`, `novabar-app/src/integrations.rs` | unit tests |
| HTTPS client: rustls + ring + OS trust store, HTTPS-only, 2 MB response cap, no URLs/keys in errors | `novabar-integrations/src/http.rs` | unit tests + live calls |
| Weather (Open-Meteo, no key) | `providers/weather.rs`, `weather.rs` | mock-server tests + **live** (Berlin) in the running app |
| Currency (ECB rates via Frankfurter, no key) | `providers/currency.rs`, `currency.rs` | mock-server tests + **live** in the running app |
| Uptime / localhost / API monitor (≤6 URLs; plain http only for loopback) | `providers/uptime.rs`, `uptime.rs` | tests vs local server + **live** in the running app |
| Git repository status (local `git`, read-only, no hooks/pager) | `providers/git.rs`, `git.rs` | tests on a real temp repo + **live** on this repo |
| GitHub notifications + review requests (token) | `providers/github.rs`, `github.rs` | mock-server tests (auth headers, 401, rate limit); not called live (no token) |
| Deployment status: latest GitHub Actions run (token optional for public repos) | `providers/github.rs`, `deployment.rs` | mock-server tests; not called live |
| Anthropic API usage: month-to-date cost + tokens (Usage & Cost Analytics API, Admin key) | `providers/ai.rs`, `ai.rs` | mock-server tests to the documented shape; **live** request to api.anthropic.com correctly rejected a fake key (401) |
| OpenAI API usage: month-to-date cost (Costs API, Admin key) | `providers/ai.rs`, `ai.rs` | mock-server tests only; API docs and host were unreachable from the build VM, so the shape follows OpenAI's published format from memory |
| DeepSeek balance (API key) | `providers/ai.rs`, `ai.rs` | mock-server tests only (host unreachable from the build VM) |
| Credentials in Windows Credential Manager; password fields in the gallery; never in config, DB or logs | `credentials.rs`, `gallery.slint`, `controller.rs` | live: fake key saved, refetch triggered, key absent from DB/WAL/log; Credential Manager round-trip test passes under Wine |
| Text settings fields (city, repo, URLs, path) | `gallery.slint` | live in the gallery |
| **Phase 5** | | |
| Icon generated in Rust (tray, .exe, installer); embedded manifest (asInvoker, PerMonitorV2, UTF-8) + VERSIONINFO | `novabar-brand`, `novabar-app/build.rs` | resources listed/extracted from the built .exe |
| Per-user MSI (no admin), Start Menu, upgrades, downgrade block | `wix/novabar.wxs`, `cargo xtask msi` | MSI built with wixl; tables, summary info and payload hash verified; **installed and uninstalled under Wine** (`msiexec /qn`): per-user folder, `InstallDir` key, Start Menu shortcut, installed exe runs; uninstall removes all three. Not yet installed on real Windows |
| Signed auto-update: Ed25519 manifest + SHA-256, background download, tray "Install update and restart", helper applies MSI and relaunches | `novabar-update`, `update.rs` | sign/verify/tamper/download tests, CLI sign+verify; install helper compiled only |
| Release tooling: `keygen`, `sign`, `verify`, `icon`, `msi` | `xtask` | run end to end |
| Displays remembered by stable device id; re-placement after DPI changes | `display.rs`, `geometry.rs`, `controller.rs` | unit tests; Win32 compiled only |
| CLI: `--version`, `--help`, `--diagnose` (no secret values), exit code 2 on bad args | `cli.rs` | run |
| CI: clippy ×2 targets, tests, Linux smoke, MSI artifact; **Windows job runs Win32 integration tests + smoke launch on real Windows** | `.github/workflows/ci.yml` | Linux steps run locally; workflow itself not yet run |
| Soak test: 6 min, 60 expand/collapse cycles, HTTP + git polling every 15 s | — | RSS flat (175–200 MB), threads/fds constant, 0 errors |
| **Completion pass** | | |
| Pomodoro (focus/short/long, rounds, auto-start, sessions today), Countdown (+1 min, label), Stopwatch — wall-clock engines that survive restarts | `timer.rs`, `timers.rs` | unit tests with an injected clock; live: countdown finished + notified, stopwatch kept running across a restart |
| Daily Goals (≤10, reset each day, streak + best) | `goals.rs` | unit tests (streaks, gaps, limits); live in the dock |
| Widget notifications → Windows toast via the tray icon (respects quiet hours) | `widget.rs` (`take_notification`), `shell.rs` (`notify`) | raised and routed live; Windows display compiled only |
| Wi-Fi: network name + signal (WlanAPI); Linux `/proc/net/wireless` | `wifi.rs` (monitoring + widget) | parser and fixture tests; WlanAPI compiled only |
| OAuth 2.0 sign-in (authorization code + PKCE, loopback redirect bound to 127.0.0.1, `state` check, 5-min timeout); user-registered client IDs; only the refresh token is stored (Credential Manager), access tokens in memory; rotated refresh tokens written back; Google tokens revoked on Disconnect | `novabar-integrations/src/oauth.rs`, `accounts.rs` | RFC 7636 test vector, loopback tests (wrong state / other paths ignored, cancel, timeout), full flow + refresh rotation + revoked grant vs. mock provider. **Live** against real Google with a fake client: the app opened the real consent URL, received the loopback redirect, and Google's token endpoint rejected the client (shown as "client ID or secret was rejected"); a fake stored grant was rejected by Google's refresh (card: "Sign-in expired"). A successful sign-in needs a real client and was not done |
| Gmail: unread inbox count + newest unread senders/subjects (`gmail.metadata`, no bodies; option to hide subjects) | `providers/google.rs`, `gmail.rs` | mock-server tests (headers, label filters, id validation, 401); connected card checked with the design fixture |
| Calendar Events: upcoming events of the primary Google Calendar (`calendar.events.readonly`); "Now" / next-in-N-min, all-day, location | `providers/google.rs`, `events.rs` | mock-server tests (cancelled/ended filtered, cap); widget tests for labels as time passes; design fixture |
| Spotify: now playing on any device, progress, play/pause/next/previous via the Web API (403 → "needs Premium", 404 → "no active device", 204 → idle) | `providers/spotify.rs`, `spotify.rs` | mock-server tests; widget tests (one command at a time, never retried); design fixture. Spotify's hosts are blocked by the build VM's network proxy, so it was not called live |
| Customize: account rows (Connect / Disconnect) and read-only list cards | `gallery.slint`, `components.slint` | live (screenshots) |
| **Plugins**: sandboxed WebAssembly widgets (wasmi interpreter, no host imports, fuel + memory caps, validated manifest and replies); optional `system` and per-host HTTPS permissions; Rust SDK, example plugin, `cargo xtask plugin` | `novabar-plugins`, `novabar-plugin-sdk`, `plugins/moon-phase` | sandbox tests (WASI import refused, endless loop out of fuel, memory cap, hostile reply pointers, URL permission checks, crash → stopped); end-to-end test builds the example to wasm and drives it as a widget (~0.4 ms per update, debug); **live**: loaded at start-up, card + Settings → Plugins, hemisphere setting reached the plugin and was saved; broken plugin reported, removed plugin kept as an "Unavailable" card with its row intact |
| **Languages**: English, Uzbek (Latin), Russian — Slint `@tr` + one gettext catalog per language shared with Rust (`t!`/`tn!`, Russian plurals, localized dates, units, weather place names); follows Windows, switchable live in Settings | `locales/`, `novabar-core/src/i18n.rs`, `tools/i18n/extract.py` | PO parser + plural rule tests; CI fails if any of the 465 strings is untranslated; **live**: dock, gallery, settings, tray strings switched uz ⇄ ru without restart (screenshots) |
| Brightness: built-in panel via WMI (`WmiMonitorBrightness` / `WmiSetBrightness`), else external monitor via DDC/CI; Linux `/sys/class/backlight` (shown read-only without write permission) | `brightness.rs` (monitoring + widget) | sysfs fixture test (read, step, never fully off); widget tests; WMI/DDC initialise under Wine and report Unsupported; the step command returns an error, not a crash. The build VM has no backlight, so live it reads "Not available" |
| Settings page in Customize: theme, material, position, edge distance, behaviour switches, shortcuts, custom themes, about | `gallery.slint`, `controller.rs` | live (screenshots) |
| Custom themes: JSON files in the themes folder, "Create theme from current", validated and size-capped | `themes.rs` | unit tests; live: custom theme applied to dock + window and persisted |
| Configurable global shortcuts with validation, duplicate check and "taken by another app" feedback; live re-registration | `KeyCombo`, `shell.rs` | parser tests; invalid shortcut rejected live; Win32 re-registration compiled only |

**"Compiled only"** means the Win32 code type-checks and links against the
real Windows API (MinGW cross-build) but has not been executed. **"Under
Wine"** means the Windows build ran under Wine 9 on Linux (see
[RELEASING.md](docs/RELEASING.md#testing-the-windows-build-under-wine)):
real Win32 calls, but Wine is not Windows. It has no DWM materials, GPU
counters or media session, and the full app needs a local patch there
because `sysinfo` calls a PDH function Wine lacks. Run on Windows 10/11
before relying on either.

### Not yet implemented (roadmap)

* **Remaining from the original brief:** none beyond what's listed below. VS Code status and consumer AI app usage have
  no official API and are deliberately not built.
* **Plugin follow-ups:** a signed plugin catalogue / install-from-file in the
  gallery; hot reload without restarting.
* **Phase 3 follow-ups:** album art; GPU
  temperature for AMD/Intel on Windows (needs vendor SDKs: ADLX / IGCL); Linux
  media (MPRIS over D-Bus) and volume (PipeWire/PulseAudio).
* **Not built, by design:** Claude.ai, ChatGPT and Gemini *consumer app* usage and
  VS Code status have no official API; NovaBar does not scrape web sessions or
  read other apps' private files. Gemini API spend lives in Google Cloud Billing
  (a possible future integration).
* **Phase 4 follow-ups:** multiple GitHub/Google accounts; Microsoft 365
  mail/calendar (Graph API).
* **Still to do:** run CI on real Windows and install the MSI on Windows 10/11;
  code signing (Authenticode) of the .exe and MSI;
  GPU-renderer profiling on real hardware.

## Install & release

See [`docs/RELEASING.md`](docs/RELEASING.md): `cargo xtask msi` builds a
per-user MSI (no admin rights); `cargo xtask keygen/sign/verify` handle signed
auto-update manifests.

## Build

Requires Rust stable (1.85+).

On Windows (MSVC or GNU toolchain):

```bash
cargo run --release
```

Cross-compiling from Linux:

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt-get install mingw-w64
cargo build --release --target x86_64-pc-windows-gnu
```

Tests:

```bash
cargo test --workspace
```

The app also runs on Linux/X11 as a **development preview** (no tray,
hotkeys, fullscreen detection, materials or autostart; those are Windows
features).

## Usage

* Hover the capsule to expand; click to pin it open; click again to close.
* **+** in the expanded header (or the tray menu → *Customize widgets…*) opens the
  widget gallery.
* Drag cards in the expanded dock to reorder them.
* To-do: type in the field and press Enter; click a task to tick it.
  Notes: click and type; it saves automatically.
* Right-click the capsule or the tray icon for the menu.
* **Ctrl+Alt+N** expand/collapse, **Ctrl+Alt+H** show/hide.
* Click the Clock card to toggle seconds.

Data lives in `%LOCALAPPDATA%\NovaBar\data` (`novabar.db`, `logs\novabar.log`).

Environment variables:

| Variable | Purpose |
|---|---|
| `NOVABAR_LOG` | log filter, e.g. `debug` or `novabar=trace` |
| `NOVABAR_DATA_DIR` | override the data directory |
| `SLINT_BACKEND=winit-software` | CPU renderer: much lower memory (see below); transparency on Windows not yet verified |
| `NOVABAR_EXIT_AFTER_MS`, `NOVABAR_START_EXPANDED`, `NOVABAR_OPEN_GALLERY` | used by automated tests |

`cargo run -p novabar-ui --example fixture` renders a **design fixture**: the
real widgets fed a synthetic snapshot, for checking card layouts on machines
without a GPU, sensors or media session. It is not part of the app.

## Measured performance

Release build, Linux/Xvfb, 4 vCPU, 30 s idle in compact state (values update
every 1.5 s):

| Renderer | Idle CPU (one core) | RSS | Threads |
|---|---|---|---|
| FemtoVG / OpenGL (CPU-emulated Mesa llvmpipe here) | 0.67 % | 134 MB | 14 |
| Slint software renderer | 0.23 % | 22 MB | 5 |

Most of the OpenGL RSS is the emulated GL driver; on a real GPU it will differ.
(Measured after Phase 3, which added disk and sensor sampling to every tick.)

**Real Windows** (GitHub Actions `windows-latest` VM, release build, Slint
software renderer because the VM has no GPU, default four widgets, 30 s idle
after a 12 s start-up). This is measured on every CI run; see the run summary:

| Idle CPU (one core) | Working set | Private bytes | Threads | novabar.exe |
|---|---|---|---|---|
| 0.16 % | 39.7 MB | 12 MB | 12 | 20.5 MB |

The GPU (FemtoVG/OpenGL) renderer on a real graphics card is still to be
measured on your machine.

## License

MIT OR Apache-2.0 for NovaBar's code. Slint is used under its GPLv3 /
royalty-free terms; review before distributing.
