# NovaBar architecture

## 1. UI framework decision: Slint (not winit + wgpu)

| Concern | Slint | winit + wgpu |
|---|---|---|
| Text shaping, layout, hit-testing | Built in | Must be written (or pull in cosmic-text/taffy and glue them) |
| Animations | Declarative `animate` with cubic-bezier (spring-like overshoot), state transitions | Hand-written animation system + frame scheduling |
| Idle cost | Retained mode: redraws only when a bound property changes | Needs custom damage tracking to avoid a render loop |
| Memory / startup | Software or OpenGL renderer, no GPU device setup | wgpu device + swapchain; tens of MB and slower cold start |
| Native access | Real HWND via `raw-window-handle` → full Win32/DWM control | Same |
| Licensing | GPLv3, or royalty-free license (attribution) for desktop apps | MIT/Apache |

A dock is mostly idle text, small vector icons and short, polished size
transitions. That matches Slint's strengths, and its renderer redraws nothing
while nothing changes. wgpu would buy custom shaders (e.g. refraction for a true
"liquid glass") at the cost of writing a UI toolkit first. If that effect is ever
needed, Slint can host a custom-rendered layer for it.

Window chrome stays native: Slint creates the window through winit, and
`novabar-windows` then takes over the HWND with Win32/DWM calls.

## 2. Crates

```
novabar-app ──► novabar-ui ──► novabar-core
     │       ──► novabar-widgets ──► novabar-core
     │       ──► novabar-monitoring ──► novabar-core (+ windows on Windows)
     │       ──► novabar-storage ──► novabar-core
     │       ──► novabar-windows (Win32/DWM; empty on other OSes)
     └ (Phase 4) novabar-integrations
```

| Crate | Responsibility |
|---|---|
| `novabar-core` | `Widget` trait, `WidgetRegistry`, `WidgetHost` scheduler, `Metric<T>` model, settings, themes. No UI, OS or DB code. |
| `novabar-widgets` | Built-in widgets. Each module exports a `FACTORY`; `register_builtin` is the only entry point. |
| `novabar-monitoring` | `Monitor`: a sampler thread owning sysinfo state and OS handles (PDH, DXGI, NVML, Core Audio, WinRT media), publishing snapshots on a `watch` channel and executing `SystemCommand`s. |
| `novabar-storage` | SQLite (bundled), embedded ordered migrations tracked with `PRAGMA user_version`. |
| `novabar-windows` | Dock window styling, DWM materials, monitors/DPI, fullscreen detection, tray, hotkeys, autostart, single instance. |
| `novabar-ui` | `.slint` design system and dock component; converts `WidgetView` → Slint model rows. |
| `novabar-integrations` | Integration contract + HTTPS-only endpoint validation. Providers are Phase 4. |
| `novabar-app` | Composition root: startup, UI-thread controller, background runtime, platform layer. |

## 3. Threads

| Thread | Owns |
|---|---|
| UI (main) | Slint event loop, `Controller` (expanded/pinned/visible state, placement, theme). |
| `novabar-runtime` | Single-threaded Tokio runtime: `WidgetHost`, persistence queue, metric-history recorder. Pushes only *changed rows* to the UI via `slint::invoke_from_event_loop`. |
| `novabar-sampler` | Owns every OS handle (COM MTA on Windows). Samples every 1.5 s (temps every 4th tick, disk space every 20th), executes media/volume commands and re-samples 150 ms later for snappy feedback. |
| Tokio blocking pool | SQLite writes. |
| `novabar-shell` (Windows) | Hidden top-level window: tray icon, `RegisterHotKey`, 1 s fullscreen poll, `WM_DISPLAYCHANGE`, `WM_SETTINGCHANGE` (light/dark). Events hop to the UI thread. |

## 4. Widget system

```rust
pub trait Widget: Send {
    fn descriptor(&self) -> &'static WidgetDescriptor;   // kind, name, category, icon, default size
    fn id(&self) -> &str;  fn name(&self) -> &str;  fn category(&self) -> WidgetCategory;
    fn update_trigger(&self) -> UpdateTrigger;            // Interval(d) | SystemSample
    fn update(&mut self, ctx: &UpdateContext<'_>);        // cheap, non-blocking
    fn view(&self) -> WidgetView;                         // the retained-mode "render"
    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError>;
    fn config(&self) -> serde_json::Value;
    fn config_schema(&self) -> Vec<ConfigField>;          // Bool | Choice | Number -> gallery UI
    fn state(&self) -> Option<serde_json::Value>;         // user data (notes, tasks)
    fn restore_state(&mut self, s: &serde_json::Value) -> Result<(), ConfigError>;
    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome; // what to re-render / persist
}
```

* **`render()` adapted to retained mode.** Widgets never draw. They return a
  `WidgetView` (compact text, title, value, detail, progress, health, sparkline
  history). The host compares it with the previous view and sends only real
  changes, so an idle clock without seconds touches the UI once a minute.
* **Unsupported ≠ zero.** `Metric<T>` is `Pending | Unsupported | Value(T)`,
  and widgets map these to `Health::Pending/Unsupported`, never to `0%`.
* **Config is untrusted input.** Configs come from disk, so they are
  deserialized with `deny_unknown_fields` and validated (e.g. thresholds
  `0 ≤ warn ≤ critical ≤ 100`). A bad config skips that widget instead of
  aborting startup.
* **Card bodies.** `WidgetView::body` is one of a fixed vocabulary:
  `Metric` (value, detail, sparkline, bar), `Calendar` (42-cell month grid),
  `List` (checkable items + add field) or `Text` (editable). The UI knows how
  to draw each body, so a new widget, including a future plugin, never needs
  UI code. Actions (`Navigate`, `AddItem`, `ToggleItem`, `RemoveItem`,
  `SetText`) flow back the same generic way.
* **Widgets never do I/O.** An action that should change the system (play/pause,
  volume) returns `ActionOutcome::command(SystemCommand::…)`; the runtime hands
  it to the sampler thread, which owns the OS handles. Widgets stay pure and
  unit-testable.
* **Config vs state.** Config holds user *settings* (validated, edited through
  the gallery from `config_schema`). State holds user *data* (note text,
  tasks), lives in its own table, is repaired rather than trusted on load,
  and is cascade-deleted with its widget.
* **Plugin-ready.** The dock only sees the registry. Adding a widget means
  adding a module and one `register` call; no dock code changes. A future
  dynamic-plugin loader (e.g. WASM components) would register factories the
  same way.

## 5. Dock window management

* **Shell surface.** `WS_EX_TOOLWINDOW` (no taskbar button or Alt+Tab entry),
  `WS_EX_NOACTIVATE` (never steals focus), `HWND_TOPMOST`. Topmost is
  re-asserted whenever the dock is shown.
* **Transparency and glass.** The Slint window background is transparent. By
  default NovaBar draws its own glass (any radius, specular sheen, soft
  shadow) and DWM rounding and border are disabled. Optionally DWM Acrylic or
  Mica (`DWMWA_SYSTEMBACKDROP_TYPE`, Windows 11 22H2+) can be used; when the OS
  refuses, NovaBar falls back to its own glass.
* **Window hugs the glass.** The OS window is sized from Slint's computed
  `compact-*`/`expanded-*` sizes plus the shadow margin, so the transparent
  area that intercepts clicks is only the 14 px shadow margin. On expand, the
  window grows first (one atomic `SetWindowPos`) and the glass springs into
  it. On collapse, the glass animates first and the window shrinks after it
  settles.
* **Jitter control.** Window widths snap to 24 px buckets, and chip widths use
  hysteresis (grow immediately, shrink only by ≥ 2 grid steps). Changing
  values therefore don't resize the window or restart the spring animation.
  This took measured idle CPU from 9.2 % to 0.6 % of a core in the
  CPU-emulated GL test environment.
* **Placement.** Centred on the chosen monitor's *work area* (respects the
  taskbar), at the chosen edge, using per-monitor DPI (`GetDpiForMonitor`).
  Edge, monitor and offset are persisted. Display changes trigger a relayout.
* **Fullscreen.** `SHQueryUserNotificationState` (D3D exclusive / presentation
  mode) plus a geometry check for borderless-fullscreen windows on the dock's
  monitor. While hidden, widget updates are not pushed to the UI.

## 6. Editing, gallery and drag-and-drop

* All edits (add, remove, move, resize, show/hide, configure, widget
  actions) are commands to the runtime thread, which owns the `WidgetHost`.
  After a structural change it pushes a new dock layout, queues a layout save
  and refreshes the gallery.
* Persistence is a single ordered queue (layout → state → history), so a new
  widget's row always exists before its state is written. Typing is
  debounced (700 ms) and flushed on shutdown.
* The gallery is a second Slint window sharing the same card component, so
  previews are real widgets rendered with current data (refreshed every 3 s
  while open). Its models are updated in place when the row set is
  unchanged, so open settings panels survive refreshes.
* Drag-and-drop: the card's own `TouchArea` starts a drag after 6 px of
  movement. Rust computes the target row from card centres (`drop_row`) and
  the insertion-marker position (`drop_marker_x`), both unit-tested pure
  functions. Hover-collapse is suspended while dragging or editing.
* Text input: the dock is `WS_EX_NOACTIVATE` so it never steals focus. When
  a text field gains focus the style is removed and the dock is brought to
  the foreground, then restored when editing ends or the dock collapses.

## 7. Persistence

`migrations/0001_initial.sql` and `0002_widget_state.sql`: `settings` (JSON documents with
`CHECK(json_valid)`), `widget_instances` (order, size, visibility, config),
`integrations` (non-secret config plus a *reference* to a credential vault
entry), `metric_samples` (per-minute averages, 7-day retention), and
`widget_state` (per-instance user data, foreign key with `ON DELETE CASCADE`).
Layout saves upsert rows and delete only the ones that were removed. Opened with
WAL; every migration runs in its own transaction. A database written by a newer
version is refused rather than corrupted.

## 8. Monitoring sources

| Metric | Windows | Linux |
|---|---|---|
| CPU, RAM, network | sysinfo | sysinfo |
| GPU usage | PDH `\GPU Engine(*)\Utilization Percentage`: sum per (adapter, engine type), max over engine types | amdgpu `gpu_busy_percent`, else NVML |
| GPU name / VRAM | DXGI adapter with the most dedicated memory + PDH `GPU Adapter Memory` | amdgpu `mem_info_vram_*` |
| GPU temperature | NVML (NVIDIA only) | amdgpu hwmon, else NVML |
| CPU temperature | sysinfo components (WMI; often needs admin, so frequently n/a) | hwmon via sysinfo |
| Disk | sysinfo (system drive) | sysinfo (`/`) |
| Battery | `GetSystemPowerStatus` | `/sys/class/power_supply` |
| Media, volume | WinRT GSMTC, Core Audio | not implemented (n/a) |

Every source reports `Unsupported` when unavailable, so nothing is invented.

## 9. Security posture

* No admin rights: per-user data dir, `HKCU\…\Run` for autostart.
* No telemetry and no network access in the current build. Logs stay local.
* Secrets will go to Windows Credential Manager (Phase 4); the schema only has
  a `credential_ref` column, never a secret column.
* Vendor libraries (NVML) are loaded from their absolute system path, never
  through the DLL search path, to avoid DLL planting.
* `novabar_integrations::validate_endpoint` enforces HTTPS, rejects
  `user:pass@` URLs, and permits plain HTTP only for explicit loopback
  developer tooling.
