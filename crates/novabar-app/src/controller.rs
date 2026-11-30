//! UI-thread controller: owns dock state (expanded, pinned, visibility,
//! theme, material, placement) and reacts to UI callbacks and shell events.
// Visibility/edge/theme/autostart are driven by the Windows tray & hotkeys;
// the non-Windows dev preview has no shell, so those paths are unused there.
#![cfg_attr(not(windows), allow(dead_code))]

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use novabar_core::{AppSettings, Backdrop, DockEdge, Theme, ThemeMode};
use novabar_storage::Storage;
use novabar_ui::slint::{self, ComponentHandle, Timer, TimerMode};
use novabar_ui::DockWindow;
use novabar_windows::PhysRect;

use crate::geometry;
use crate::platform::{self, NativeWindow};
use crate::runtime::{Command, RuntimeHandle};

/// Delay before hover-expanding, so passing the cursor over the dock does nothing.
const HOVER_EXPAND_DELAY: Duration = Duration::from_millis(220);
/// Grace period before collapsing after the pointer leaves.
const HOVER_COLLAPSE_DELAY: Duration = Duration::from_millis(380);
/// Spring duration in dock.slint plus a small margin; the OS window shrinks after this.
const COLLAPSE_SETTLE: Duration = Duration::from_millis(520);

pub struct Controller {
    ui: slint::Weak<DockWindow>,
    storage: Arc<Mutex<Storage>>,
    settings: AppSettings,
    native: Option<NativeWindow>,
    runtime: Option<RuntimeHandle>,
    expanded: bool,
    pinned: bool,
    /// The OS window keeps the expanded size until the collapse animation ends.
    window_expanded: bool,
    user_visible: bool,
    fullscreen_hidden: bool,
    hover_timer: Timer,
    settle_timer: Timer,
    current_rect: Option<PhysRect>,
    #[cfg(windows)]
    shell: Option<platform::ShellHandle>,
}

thread_local! {
    static CONTROLLER: RefCell<Option<Rc<RefCell<Controller>>>> = const { RefCell::new(None) };
}

/// Run `f` against the controller on the UI thread. If the controller is
/// already borrowed (re-entrant OS callback), retry on the next loop turn.
pub fn with_controller(f: impl FnOnce(&mut Controller) + 'static) {
    let ctrl = CONTROLLER.with(|c| c.borrow().clone());
    let Some(ctrl) = ctrl else { return };
    match ctrl.try_borrow_mut() {
        Ok(mut c) => f(&mut c),
        Err(_) => Timer::single_shot(Duration::ZERO, move || with_controller(f)),
    };
}

fn weak_self() -> Option<Weak<RefCell<Controller>>> {
    CONTROLLER.with(|c| c.borrow().as_ref().map(Rc::downgrade))
}

impl Controller {
    pub fn install(
        ui: &DockWindow,
        storage: Arc<Mutex<Storage>>,
        settings: AppSettings,
        runtime: RuntimeHandle,
    ) {
        let ctrl = Controller {
            ui: ui.as_weak(),
            storage,
            settings,
            native: None,
            runtime: Some(runtime),
            expanded: false,
            pinned: false,
            window_expanded: false,
            user_visible: true,
            fullscreen_hidden: false,
            hover_timer: Timer::default(),
            settle_timer: Timer::default(),
            current_rect: None,
            #[cfg(windows)]
            shell: None,
        };
        CONTROLLER.with(|c| *c.borrow_mut() = Some(Rc::new(RefCell::new(ctrl))));

        ui.set_hint(platform::hotkey_hint().into());
        ui.on_toggle_expanded(|| with_controller(|c| c.on_click()));
        ui.on_hover_changed(|inside| with_controller(move |c| c.on_hover(inside)));
        ui.on_widget_activated(|row| with_controller(move |c| c.activate(row)));
        ui.on_geometry_changed(|| {
            tracing::trace!("dock content geometry changed");
            with_controller(|c| c.relayout())
        });
        ui.on_menu_requested(|| with_controller(|c| c.show_menu()));
    }

    /// Called once the window exists (after `show()`), when the HWND is available.
    pub fn attach_native() {
        with_controller(|c| {
            let Some(ui) = c.ui.upgrade() else { return };
            c.native = NativeWindow::attach(&ui);
            if c.native.is_none() {
                tracing::error!("could not attach native window; dock styling unavailable");
            }
            c.apply_theme();
            c.relayout();
            #[cfg(windows)]
            c.start_shell();
        });
    }

    pub fn shutdown() {
        let ctrl = CONTROLLER.with(|c| c.borrow_mut().take());
        if let Some(ctrl) = ctrl {
            let mut c = ctrl.borrow_mut();
            #[cfg(windows)]
            drop(c.shell.take());
            if let Some(rt) = c.runtime.take() {
                rt.shutdown();
            }
            c.save_settings();
        }
    }

    // ---- interaction ----------------------------------------------------

    fn on_click(&mut self) {
        match (self.expanded, self.pinned) {
            (false, _) => self.set_expanded(true, true),
            // Hover-expanded: a click pins it open.
            (true, false) => self.pinned = true,
            (true, true) => self.set_expanded(false, false),
        }
    }

    fn on_hover(&mut self, inside: bool) {
        self.hover_timer.stop();
        let weak = weak_self();
        if inside {
            if self.settings.expand_on_hover && !self.expanded {
                self.hover_timer.start(TimerMode::SingleShot, HOVER_EXPAND_DELAY, move || {
                    if let Some(c) = weak.as_ref().and_then(Weak::upgrade) {
                        if let Ok(mut c) = c.try_borrow_mut() {
                            c.set_expanded(true, false);
                        }
                    }
                });
            }
        } else if self.expanded && !self.pinned {
            self.hover_timer.start(TimerMode::SingleShot, HOVER_COLLAPSE_DELAY, move || {
                if let Some(c) = weak.as_ref().and_then(Weak::upgrade) {
                    if let Ok(mut c) = c.try_borrow_mut() {
                        let still_outside = c.ui.upgrade().map(|u| !u.get_hovered()).unwrap_or(true);
                        if still_outside && !c.pinned {
                            c.set_expanded(false, false);
                        }
                    }
                }
            });
        }
    }

    fn activate(&mut self, row: i32) {
        if let (Ok(row), Some(rt)) = (usize::try_from(row), &self.runtime) {
            rt.send(Command::Activate(row));
        }
    }

    pub fn toggle_expanded(&mut self) {
        let open = !self.expanded;
        self.set_expanded(open, open);
    }

    fn set_expanded(&mut self, open: bool, pinned: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.pinned = open && pinned;
        if open == self.expanded {
            return;
        }
        self.expanded = open;
        self.settle_timer.stop();
        if open {
            // Grow the OS window first, then let the glass spring into it.
            self.window_expanded = true;
            self.relayout();
            ui.set_expanded(true);
        } else {
            // Animate the glass first, shrink the OS window once it settles.
            ui.set_expanded(false);
            let weak = weak_self();
            self.settle_timer.start(TimerMode::SingleShot, COLLAPSE_SETTLE, move || {
                if let Some(c) = weak.as_ref().and_then(Weak::upgrade) {
                    if let Ok(mut c) = c.try_borrow_mut() {
                        if !c.expanded {
                            c.window_expanded = false;
                            c.relayout();
                        }
                    }
                }
            });
        }
        self.sync_menu();
    }

    pub fn toggle_visible(&mut self) {
        self.user_visible = !self.user_visible;
        self.apply_visibility();
    }

    fn set_fullscreen_hidden(&mut self, hidden: bool) {
        self.fullscreen_hidden = hidden;
        self.apply_visibility();
    }

    fn apply_visibility(&mut self) {
        let visible = self.user_visible && !self.fullscreen_hidden;
        if !visible && self.expanded {
            self.set_expanded(false, false);
        }
        if let (Some(ui), Some(native)) = (self.ui.upgrade(), &self.native) {
            native.set_visible(&ui, visible);
        }
        if let Some(rt) = &self.runtime {
            rt.send(Command::SetPaused(!visible));
        }
        self.sync_menu();
    }

    // ---- placement ------------------------------------------------------

    /// Size and place the OS window for the current state. Cheap no-op when
    /// nothing changed.
    pub fn relayout(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let monitors = platform::monitors();
        let Some(monitor) = geometry::choose_monitor(&monitors, self.settings.monitor) else {
            tracing::warn!("no monitors reported; leaving window where it is");
            return;
        };
        let g = novabar_ui::dock_geometry(&ui, self.window_expanded);
        let rect = geometry::dock_rect(
            &monitor,
            g.width,
            g.height,
            ui.get_margin(),
            self.settings.edge,
            self.settings.edge_offset,
        );
        if self.current_rect == Some(rect) {
            return;
        }
        tracing::debug!(?rect, expanded = self.window_expanded, "dock window rect");
        self.current_rect = Some(rect);
        if let Some(native) = &self.native {
            native.set_rect(&ui, rect);
        }
    }

    fn set_edge(&mut self, edge: DockEdge) {
        self.settings.edge = edge;
        if let Some(ui) = self.ui.upgrade() {
            ui.set_edge_bottom(edge == DockEdge::Bottom);
        }
        self.relayout();
        self.save_settings();
        self.sync_menu();
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn next_monitor(&mut self) {
        let n = platform::monitors().len();
        if n > 1 {
            let current = self.settings.monitor.unwrap_or(0).min(n - 1);
            self.settings.monitor = Some((current + 1) % n);
            self.relayout();
            self.save_settings();
        }
    }

    // ---- appearance -----------------------------------------------------

    fn resolve_dark(&self) -> bool {
        match self.settings.theme {
            ThemeMode::System => platform::system_prefers_dark(),
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
        }
    }

    pub fn apply_theme(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let dark = self.resolve_dark();
        novabar_ui::apply_theme(&ui, &Theme::for_dark_mode(dark));
        ui.set_edge_bottom(self.settings.edge == DockEdge::Bottom);
        let mut system_backdrop = self.settings.backdrop != Backdrop::Glass;
        if let Some(native) = &self.native {
            if !native.apply_backdrop(self.settings.backdrop, dark) && system_backdrop {
                tracing::info!(requested = ?self.settings.backdrop, "system backdrop unsupported on this Windows build; using NovaBar glass");
                system_backdrop = false;
            }
        }
        ui.set_system_backdrop(system_backdrop);
        // Margin changes with the material, so the window rect may change.
        self.current_rect = None;
        self.relayout();
    }

    fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.settings.theme = mode;
        self.apply_theme();
        self.save_settings();
        self.sync_menu();
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn set_backdrop(&mut self, backdrop: Backdrop) {
        self.settings.backdrop = backdrop;
        self.apply_theme();
        self.save_settings();
        self.sync_menu();
    }

    // ---- persistence ----------------------------------------------------

    fn save_settings(&self) {
        if let Ok(s) = self.storage.lock() {
            if let Err(e) = s.set_setting(AppSettings::STORAGE_KEY, &self.settings) {
                tracing::warn!(error = %e, "failed to save settings");
            }
        }
    }

    // ---- shell (Windows) ------------------------------------------------

    #[cfg(windows)]
    fn menu_state(&self) -> platform::TrayMenuState {
        platform::TrayMenuState {
            visible: self.user_visible,
            expanded: self.expanded,
            edge_bottom: self.settings.edge == DockEdge::Bottom,
            theme: match self.settings.theme {
                ThemeMode::System => 0,
                ThemeMode::Dark => 1,
                ThemeMode::Light => 2,
            },
            backdrop: match self.settings.backdrop {
                Backdrop::Glass => 0,
                Backdrop::Acrylic => 1,
                Backdrop::Mica => 2,
            },
            monitor_count: platform::monitors().len(),
            autostart: platform::autostart_enabled(),
        }
    }

    fn sync_menu(&self) {
        #[cfg(windows)]
        if let Some(shell) = &self.shell {
            shell.set_menu_state(self.menu_state());
        }
    }

    fn show_menu(&self) {
        #[cfg(windows)]
        if let Some(shell) = &self.shell {
            shell.set_menu_state(self.menu_state());
            shell.show_menu();
        }
    }

    #[cfg(windows)]
    fn start_shell(&mut self) {
        let Some(native) = &self.native else { return };
        let result = platform::ShellHandle::start(
            native.hwnd(),
            self.settings.hide_on_fullscreen,
            self.menu_state(),
            |event| {
                // Runs on the shell thread: hop to the UI thread.
                let _ = slint::invoke_from_event_loop(move || {
                    with_controller(move |c| c.on_shell_event(event));
                });
            },
        );
        match result {
            Ok(shell) => self.shell = Some(shell),
            Err(e) => tracing::error!(error = %e, "shell integration unavailable (tray, hotkeys)"),
        }
    }

    #[cfg(windows)]
    fn on_shell_event(&mut self, event: platform::ShellEvent) {
        use platform::{Hotkey, ShellEvent, TrayCommand};
        tracing::debug!(?event, "shell event");
        match event {
            ShellEvent::Hotkey(Hotkey::ToggleExpand) | ShellEvent::Tray(TrayCommand::ToggleExpand) => {
                if !self.user_visible {
                    self.toggle_visible();
                }
                self.toggle_expanded();
            }
            ShellEvent::Hotkey(Hotkey::ToggleVisible) | ShellEvent::Tray(TrayCommand::ToggleVisible) => {
                self.toggle_visible()
            }
            ShellEvent::TrayActivated => {
                if !self.user_visible {
                    self.toggle_visible();
                } else {
                    self.toggle_expanded();
                }
            }
            ShellEvent::Tray(TrayCommand::EdgeTop) => self.set_edge(DockEdge::Top),
            ShellEvent::Tray(TrayCommand::EdgeBottom) => self.set_edge(DockEdge::Bottom),
            ShellEvent::Tray(TrayCommand::ThemeSystem) => self.set_theme_mode(ThemeMode::System),
            ShellEvent::Tray(TrayCommand::ThemeDark) => self.set_theme_mode(ThemeMode::Dark),
            ShellEvent::Tray(TrayCommand::ThemeLight) => self.set_theme_mode(ThemeMode::Light),
            ShellEvent::Tray(TrayCommand::BackdropGlass) => self.set_backdrop(Backdrop::Glass),
            ShellEvent::Tray(TrayCommand::BackdropAcrylic) => self.set_backdrop(Backdrop::Acrylic),
            ShellEvent::Tray(TrayCommand::BackdropMica) => self.set_backdrop(Backdrop::Mica),
            ShellEvent::Tray(TrayCommand::NextMonitor) => self.next_monitor(),
            ShellEvent::Tray(TrayCommand::ToggleAutostart) => {
                let want = !platform::autostart_enabled();
                if let Err(e) = platform::set_autostart(want) {
                    tracing::warn!(error = %e, "failed to change autostart");
                }
                self.sync_menu();
            }
            ShellEvent::Tray(TrayCommand::Quit) => {
                let _ = slint::quit_event_loop();
            }
            ShellEvent::FullscreenChanged(fs) => self.set_fullscreen_hidden(fs),
            ShellEvent::DisplayChanged => {
                self.current_rect = None;
                self.relayout();
                self.sync_menu();
            }
            ShellEvent::SystemThemeChanged => {
                if self.settings.theme == ThemeMode::System {
                    self.apply_theme();
                }
            }
        }
    }
}
