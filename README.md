# NovaBar

A native, Rust-only floating dock and widget ecosystem for Windows: a glass
capsule at the top or bottom of the screen that springs open into live widget
cards.

* 100 % Rust: Slint UI, `windows-rs` for Win32/DWM, Tokio, SQLite (`rusqlite`),
  `sysinfo`, `tracing`. No web technology.
* Local-first: no telemetry, no network access in the current build.

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the design (framework
choice, threading, widget contract, window management).

## Status: Phase 1 MVP

### Implemented

| Feature | Where | Verification |
|---|---|---|
| Cargo workspace, 8 crates | `crates/` | builds for `x86_64-pc-windows-gnu` and Linux, clippy-clean on both |
| Transparent, frameless, always-on-top dock | `novabar-ui/ui/dock.slint`, `novabar-windows` | run on Linux/X11 with a compositor (screenshots); Win32 path compiled only |
| Compact ⇄ expanded states, spring animation, cross-fade | `dock.slint`, `controller.rs` | xdotool test: hover expands, click pins, click collapses, window resizes 384×68 ⇄ 768×210 |
| Hover-intent expansion, click-to-pin | `controller.rs` | same |
| Widgets: Clock, CPU, RAM, Network | `novabar-widgets` | unit tests + live values in screenshots |
| Clicking the clock card toggles seconds (persisted) | `clock.rs`, `runtime.rs` | end-to-end test reads the new config back from SQLite |
| Pending / Unsupported shown distinctly from zero | `Metric<T>`, widgets | unit tests |
| Dark / light themes from JSON (`assets/themes`), follow Windows theme | `theme.rs`, `controller.rs` | light + bottom-edge run (screenshot) |
| SQLite: migrations, settings, widget layout, per-minute metric history (7-day retention) | `novabar-storage`, `runtime.rs` | unit tests + DB inspected after runs |
| Top / bottom edge, work-area aware, per-monitor DPI, multi-monitor selection | `geometry.rs`, `display.rs` | unit tests (geometry); Win32 calls compiled only |
| Tool window (no taskbar/Alt+Tab), no focus stealing | `dock_window.rs` | compiled only |
| DWM: rounded-corner control, border off, optional Acrylic/Mica with fallback | `dock_window.rs` | compiled only |
| System tray menu (expand, show/hide, edge, theme, material, next display, autostart, quit), re-added if Explorer restarts | `shell.rs` | compiled only |
| Global hotkeys: Ctrl+Alt+N (expand), Ctrl+Alt+H (show/hide) | `shell.rs` | compiled only |
| Hide while a fullscreen app is focused | `display.rs`, `shell.rs` | compiled only |
| Launch at sign-in (HKCU Run key) | `autostart.rs` | compiled only |
| Single instance, file logging, panic logging | `instance.rs`, `logging.rs` | compiled / run on Linux |

**"Compiled only"** means the Win32 code type-checks and links against the
real Windows API (MinGW cross-build) but has not been executed: the
development container could not run Wine. Run it on Windows 10/11 before
relying on those rows.

### Not yet implemented (roadmap)

* **Phase 2:** widget gallery UI (registry search/categories exist in core),
  drag-and-drop reordering, resize UI, Calendar, Notes, To-do.
* **Phase 3:** GPU usage/temperature (PDH GPU Engine counters / vendor
  libraries; reported as *Unsupported* today, never 0 %), CPU temperature,
  battery widget (sampling is done, no widget yet), Windows Media Session
  (GSMTC) media controls.
* **Phase 4:** AI usage (only providers with official usage APIs), GitHub,
  Spotify, weather, credentials in Windows Credential Manager.
* **Phase 5:** installer (MSIX/WiX), auto-update, embedded `.ico` resource,
  configurable hotkeys, performance profiling on real hardware.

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
* Right-click the capsule or the tray icon for the menu.
* **Ctrl+Alt+N** expand/collapse, **Ctrl+Alt+H** show/hide.
* Click the Clock card to toggle seconds.

Data lives in `%LOCALAPPDATA%\NovaBar` (`novabar.db`, `logs\novabar.log`).

Environment variables:

| Variable | Purpose |
|---|---|
| `NOVABAR_LOG` | log filter, e.g. `debug` or `novabar=trace` |
| `NOVABAR_DATA_DIR` | override the data directory |
| `SLINT_BACKEND=winit-software` | CPU renderer: much lower memory (see below); transparency on Windows not yet verified |
| `NOVABAR_EXIT_AFTER_MS`, `NOVABAR_START_EXPANDED` | used by automated smoke tests |

## Measured performance

Release build, Linux/Xvfb, 4 vCPU, 30 s idle in compact state (values update
every 1.5 s):

| Renderer | Idle CPU (one core) | RSS | Threads |
|---|---|---|---|
| FemtoVG / OpenGL (CPU-emulated Mesa llvmpipe here) | 0.63 % | 133 MB | 14 |
| Slint software renderer | 0.20 % | 21 MB | 5 |

Most of the OpenGL RSS is the emulated GL driver. On a real GPU it will differ,
so re-measure on Windows hardware. Windows release binary: 13.9 MB.

## License

MIT OR Apache-2.0 for NovaBar's code. Slint is used under its GPLv3 /
royalty-free terms; review before distributing.
