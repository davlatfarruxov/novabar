//! UI-thread controller: owns dock state (expanded, pinned, visibility,
//! theme, material, placement) and reacts to UI callbacks and shell events.
// Visibility/edge/theme/autostart are driven by the Windows tray & hotkeys;
// the non-Windows dev preview has no shell, so those paths are unused there.
#![cfg_attr(not(windows), allow(dead_code))]

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use std::collections::HashMap;

use novabar_core::host::InstanceInfo;
use novabar_core::t;
use novabar_core::{
    AppSettings, Backdrop, DockEdge, Theme, ThemeMode, WidgetAction, WidgetCategory, WidgetRegistry,
    WidgetView,
};
use novabar_storage::Storage;
use novabar_ui::slint::{self, ComponentHandle, Timer, TimerMode};
use novabar_ui::{DockWindow, GalleryWindow};
use novabar_windows::PhysRect;

use crate::geometry;
use crate::platform::{self, NativeWindow};
use crate::runtime::{Command, GalleryData, RuntimeHandle};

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
    /// A text field in the dock has keyboard focus.
    editing: bool,
    /// Row being dragged and the row it would land on.
    drag: Option<(usize, usize)>,
    registry: Arc<WidgetRegistry>,
    updates_configured: bool,
    data_dir: std::path::PathBuf,
    custom_themes: Vec<Theme>,
    /// Problem with the configured shortcuts, shown on the Settings page.
    hotkey_status: String,
    /// Verified installer waiting to be applied: (version, path).
    update_ready: Option<(String, std::path::PathBuf)>,
    gallery: Option<GalleryWindow>,
    gallery_state: GalleryState,
    #[cfg(windows)]
    shell: Option<platform::ShellHandle>,
}

#[derive(Default)]
struct GalleryState {
    search: String,
    category: Option<WidgetCategory>,
    previews: HashMap<&'static str, WidgetView>,
    instances: Vec<InstanceInfo>,
}

/// Whether a credential exists (never reads it into the UI).
fn secret_exists(name: &str) -> bool {
    platform::secret_get(name).is_some()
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
        registry: Arc<WidgetRegistry>,
        updates_configured: bool,
        data_dir: std::path::PathBuf,
    ) {
        let custom_themes = crate::themes::load(&crate::themes::themes_dir(&data_dir));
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
            editing: false,
            drag: None,
            registry,
            updates_configured,
            data_dir,
            custom_themes,
            hotkey_status: String::new(),
            update_ready: None,
            gallery: None,
            gallery_state: GalleryState::default(),
            #[cfg(windows)]
            shell: None,
        };
        CONTROLLER.with(|c| *c.borrow_mut() = Some(Rc::new(RefCell::new(ctrl))));
        // Select the UI translation now that the Slint component exists.
        with_controller(|c| c.apply_language());

        CONTROLLER.with(|c| {
            if let Some(c) = c.borrow().as_ref() {
                c.borrow().update_hint(ui);
            }
        });
        ui.on_toggle_expanded(|| with_controller(|c| c.on_click()));
        ui.on_hover_changed(|inside| with_controller(move |c| c.on_hover(inside)));
        ui.on_widget_activated(|row| with_controller(move |c| c.activate(row)));
        ui.on_geometry_changed(|| {
            tracing::trace!("dock content geometry changed");
            with_controller(|c| c.relayout())
        });
        ui.on_menu_requested(|| with_controller(|c| c.show_menu()));
        ui.on_open_gallery(|| with_controller(|c| c.open_gallery()));
        ui.on_widget_navigate(|row, d| with_controller(move |c| c.widget_action(row, WidgetAction::Navigate(d))));
        ui.on_item_added(|row, text| {
            with_controller(move |c| c.widget_action(row, WidgetAction::AddItem(text.to_string())))
        });
        ui.on_item_toggled(|row, id| with_controller(move |c| c.widget_action(row, WidgetAction::ToggleItem(id))));
        ui.on_item_removed(|row, id| with_controller(move |c| c.widget_action(row, WidgetAction::RemoveItem(id))));
        ui.on_text_edited(|row, text| {
            with_controller(move |c| c.widget_action(row, WidgetAction::SetText(text.to_string())))
        });
        ui.on_control_clicked(|row, id| {
            with_controller(move |c| c.widget_action(row, WidgetAction::Named(id.to_string())))
        });
        ui.on_editing_changed(|editing| with_controller(move |c| c.set_editing(editing)));
        ui.on_drag_started(|row| with_controller(move |c| c.drag_started(row)));
        ui.on_drag_moved(|row, left| with_controller(move |c| c.drag_moved(row, left)));
        ui.on_drag_ended(|row| with_controller(move |c| c.drag_ended(row)));
    }

    /// Style the native window once it exists. Slint's winit backend creates
    /// the OS window only after the event loop starts, so this runs from the
    /// loop and retries briefly until a handle is available.
    pub fn attach_native() {
        Self::try_attach(0);
    }

    fn try_attach(attempt: u32) {
        const RETRIES: u32 = 40;
        const STEP: Duration = Duration::from_millis(25);
        with_controller(move |c| {
            let Some(ui) = c.ui.upgrade() else { return };
            c.native = NativeWindow::attach(&ui);
            if c.native.is_none() && attempt < RETRIES {
                Timer::single_shot(STEP, move || Self::try_attach(attempt + 1));
                return;
            }
            if c.native.is_none() {
                tracing::error!("could not attach native window; dock styling unavailable");
            } else if attempt > 0 {
                tracing::debug!(attempt, "native window attached");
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
        } else if self.expanded && !self.pinned && !self.editing && self.drag.is_none() {
            self.hover_timer.start(TimerMode::SingleShot, HOVER_COLLAPSE_DELAY, move || {
                if let Some(c) = weak.as_ref().and_then(Weak::upgrade) {
                    if let Ok(mut c) = c.try_borrow_mut() {
                        let still_outside = c.ui.upgrade().map(|u| !u.get_hovered()).unwrap_or(true);
                        if still_outside && !c.pinned && !c.editing && c.drag.is_none() {
                            c.set_expanded(false, false);
                        }
                    }
                }
            });
        }
    }

    fn activate(&mut self, row: i32) {
        self.widget_action(row, WidgetAction::Activate);
    }

    fn widget_action(&mut self, row: i32, action: WidgetAction) {
        if let (Ok(row), Some(rt)) = (usize::try_from(row), &self.runtime) {
            rt.send(Command::Action { row, action });
        }
    }

    fn send(&self, cmd: Command) {
        if let Some(rt) = &self.runtime {
            rt.send(cmd);
        }
    }

    /// A dock text field gained/lost focus. On Windows the dock is normally
    /// non-activating, so it must become focusable to receive keystrokes.
    fn set_editing(&mut self, editing: bool) {
        if self.editing == editing {
            return;
        }
        self.editing = editing;
        if editing {
            self.pinned = true;
            self.hover_timer.stop();
        }
        if let Some(native) = &self.native {
            native.set_keyboard_focusable(editing);
        }
    }

    // ---- drag and drop ----------------------------------------------------

    fn drag_started(&mut self, row: i32) {
        if let Ok(row) = usize::try_from(row) {
            self.hover_timer.stop();
            self.drag = Some((row, row));
        }
    }

    fn drag_moved(&mut self, row: i32, left: f32) {
        let (Ok(from), Some(ui)) = (usize::try_from(row), self.ui.upgrade()) else { return };
        let widths = novabar_ui::card_widths(&ui);
        let to = novabar_ui::drop_row(&widths, novabar_ui::CARD_SPACING, from, left);
        let marker = novabar_ui::drop_marker_x(&widths, novabar_ui::CARD_SPACING, from, to);
        ui.set_show_drop(marker.is_some());
        ui.set_drop_x(marker.unwrap_or(0.0));
        self.drag = Some((from, to));
    }

    fn drag_ended(&mut self, _row: i32) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_show_drop(false);
        }
        if let Some((from, to)) = self.drag.take() {
            if from != to {
                tracing::debug!(from, to, "widget reordered by drag");
                self.send(Command::MoveVisible { from, to });
            }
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
            ui.invoke_release_focus();
            self.set_editing(false);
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
        let Some(monitor) = geometry::choose_monitor(&monitors, self.settings.monitor_id, self.settings.monitor) else {
            tracing::warn!("no monitors reported; leaving window where it is");
            return;
        };
        // Cards beyond the screen width scroll inside the dock.
        let usable = monitor.work_area.width() as f32 / monitor.scale.max(0.5);
        let max_content = (usable - 2.0 * ui.get_margin() - 2.0 * 12.0 - 48.0).max(200.0);
        if (ui.get_max_content_width() - max_content).abs() > 0.5 {
            ui.set_max_content_width(max_content);
        }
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

    /// Switch the interface language: Slint strings, widget views, gallery and tray.
    fn apply_language(&mut self) {
        let lang = self.settings.ui_language();
        novabar_core::i18n::set_lang(lang);
        if let Err(e) = slint::select_bundled_translation(lang.code()) {
            tracing::warn!(lang = lang.code(), error = ?e, "translation not available");
        }
        self.send(Command::RefreshViews);
        if let Some(ui) = self.ui.upgrade() {
            self.update_hint(&ui);
        }
        if self.gallery.is_some() {
            self.refresh_catalog();
            self.refresh_settings_page();
        }
        self.sync_menu();
        tracing::info!(lang = lang.code(), "interface language");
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
        let monitors = platform::monitors();
        if monitors.len() > 1 {
            let current = geometry::choose_monitor(&monitors, self.settings.monitor_id, self.settings.monitor)
                .and_then(|m| monitors.iter().position(|x| x.id == m.id))
                .unwrap_or(0);
            let next = (current + 1) % monitors.len();
            self.settings.monitor = Some(next);
            self.settings.monitor_id = Some(monitors[next].id);
            self.relayout();
            self.relayout_after_dpi_change();
            self.save_settings();
        }
    }

    /// Moving between displays with different scaling makes Windows send
    /// WM_DPICHANGED, and the toolkit then resizes the window to the suggested
    /// rect. Re-apply our placement once that has settled.
    fn relayout_after_dpi_change(&self) {
        Timer::single_shot(Duration::from_millis(200), || {
            with_controller(|c| {
                c.current_rect = None;
                c.relayout();
            })
        });
    }

    // ---- appearance -----------------------------------------------------

    /// The theme to show: a selected custom theme if it still exists,
    /// otherwise the built-in theme for the light/dark mode.
    fn resolve_theme(&self) -> Theme {
        if let Some(name) = &self.settings.custom_theme {
            if let Some(t) = self.custom_themes.iter().find(|t| &t.name == name) {
                return t.clone();
            }
        }
        Theme::for_dark_mode(self.resolve_dark())
    }

    fn update_hint(&self, ui: &DockWindow) {
        let hint = if platform::IS_WINDOWS { self.settings.hotkey_expand.clone() } else { t!("Click to pin / unpin").into() };
        ui.set_hint(hint.into());
    }

    fn resolve_dark(&self) -> bool {
        match self.settings.theme {
            ThemeMode::System => platform::system_prefers_dark(),
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
        }
    }

    pub fn apply_theme(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let theme = self.resolve_theme();
        let dark = theme.dark;
        novabar_ui::apply_theme(&ui, &theme);
        if let Some(g) = &self.gallery {
            novabar_ui::apply_gallery_theme(g, &theme);
        }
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

    // ---- notifications --------------------------------------------------------

    /// Show a widget's alert (timer finished, Pomodoro phase change).
    pub fn notify(&self, title: &str, body: &str) {
        #[cfg(windows)]
        if let Some(shell) = &self.shell {
            shell.notify(title, body);
            return;
        }
        tracing::info!(%title, %body, "notification (no notification surface on this platform)");
    }

    // ---- updates -----------------------------------------------------------

    pub fn on_update_ready(&mut self, version: String, path: std::path::PathBuf) {
        tracing::info!(%version, "update ready to install from the tray menu");
        self.update_ready = Some((version, path));
        self.sync_menu();
    }

    fn install_update(&mut self) {
        let Some((version, path)) = self.update_ready.clone() else { return };
        match crate::update::launch_installer(&path) {
            Ok(()) => {
                tracing::info!(%version, "installing update; exiting");
                let _ = slint::quit_event_loop();
            }
            Err(e) => tracing::error!(error = %e, "could not start the update installer"),
        }
    }

    // ---- settings page ------------------------------------------------------

    fn reload_themes(&mut self) {
        self.custom_themes = crate::themes::load(&crate::themes::themes_dir(&self.data_dir));
    }

    fn settings_data(&self) -> novabar_ui::SettingsData {
        let mut options: Vec<novabar_ui::slint::SharedString> =
            vec![t!("System").into(), t!("Dark").into(), t!("Light").into()];
        options.extend(self.custom_themes.iter().map(|t| t.name.as_str().into()));
        let custom_index = self
            .settings
            .custom_theme
            .as_ref()
            .and_then(|n| self.custom_themes.iter().position(|t| &t.name == n))
            .map(|i| i as i32 + 3);
        novabar_ui::SettingsData {
            language_index: match self.settings.language.as_str() {
                "en" => 1,
                "uz" => 2,
                "ru" => 3,
                _ => 0,
            },
            theme_options: novabar_ui::slint::ModelRc::from(std::rc::Rc::new(novabar_ui::slint::VecModel::from(options))),
            theme_index: custom_index.unwrap_or(match self.settings.theme {
                ThemeMode::System => 0,
                ThemeMode::Dark => 1,
                ThemeMode::Light => 2,
            }),
            material_index: match self.settings.backdrop {
                Backdrop::Glass => 0,
                Backdrop::Acrylic => 1,
                Backdrop::Mica => 2,
            },
            edge_index: (self.settings.edge == DockEdge::Bottom) as i32,
            edge_offset: self.settings.edge_offset,
            expand_on_hover: self.settings.expand_on_hover,
            hide_on_fullscreen: self.settings.hide_on_fullscreen,
            autostart: platform::autostart_enabled(),
            check_updates: self.settings.check_updates,
            updates_configured: self.updates_configured,
            windows: platform::IS_WINDOWS,
            hotkey_expand: self.settings.hotkey_expand.as_str().into(),
            hotkey_visible: self.settings.hotkey_visible.as_str().into(),
            hotkey_status: self.hotkey_status.as_str().into(),
            version: env!("CARGO_PKG_VERSION").into(),
            data_dir: self.data_dir.display().to_string().into(),
            themes_dir: crate::themes::themes_dir(&self.data_dir).display().to_string().into(),
            plugins_dir: crate::plugins_dir(&self.data_dir).display().to_string().into(),
            plugins_status: crate::PLUGIN_STATUS.get().map(String::as_str).unwrap_or("").into(),
        }
    }

    fn refresh_settings_page(&self) {
        if let Some(g) = &self.gallery {
            g.set_settings(self.settings_data());
        }
    }

    fn setting_choice(&mut self, key: &str, i: i32) {
        match key {
            "theme" => {
                let custom = usize::try_from(i - 3).ok().and_then(|i| self.custom_themes.get(i)).map(|t| t.name.clone());
                self.settings.custom_theme = custom.clone();
                if custom.is_none() {
                    self.settings.theme = match i {
                        1 => ThemeMode::Dark,
                        2 => ThemeMode::Light,
                        _ => ThemeMode::System,
                    };
                }
                self.apply_theme();
                self.save_settings();
                self.sync_menu();
            }
            "material" => self.set_backdrop(match i {
                1 => Backdrop::Acrylic,
                2 => Backdrop::Mica,
                _ => Backdrop::Glass,
            }),
            "edge" => self.set_edge(if i == 1 { DockEdge::Bottom } else { DockEdge::Top }),
            "language" => {
                self.settings.language = ["system", "en", "uz", "ru"][i.clamp(0, 3) as usize].into();
                self.save_settings();
                self.apply_language();
            }
            _ => {}
        }
        self.refresh_settings_page();
    }

    fn setting_toggle(&mut self, key: &str, v: bool) {
        match key {
            "expand_on_hover" => self.settings.expand_on_hover = v,
            "hide_on_fullscreen" => {
                self.settings.hide_on_fullscreen = v;
                #[cfg(windows)]
                if let Some(shell) = &self.shell {
                    shell.set_fullscreen_watch(v);
                }
            }
            "autostart" => {
                if let Err(e) = platform::set_autostart(v) {
                    tracing::warn!(error = %e, "failed to change autostart");
                }
                self.sync_menu();
            }
            // Takes effect at the next start (the checker starts with the app).
            "check_updates" => self.settings.check_updates = v,
            _ => return,
        }
        self.save_settings();
        self.refresh_settings_page();
    }

    fn setting_number(&mut self, key: &str, v: f32) {
        if key == "edge_offset" && v.is_finite() {
            self.settings.edge_offset = v.clamp(0.0, 64.0);
            self.current_rect = None;
            self.relayout();
            self.save_settings();
        }
        self.refresh_settings_page();
    }

    fn setting_hotkey(&mut self, which: &str, text: &str) {
        let label = match novabar_windows::KeyCombo::parse(text) {
            Ok(c) => c.label(),
            Err(e) => {
                self.hotkey_status = format!("“{}”: {e}", text.trim());
                self.refresh_settings_page();
                return;
            }
        };
        let other = if which == "expand" { &self.settings.hotkey_visible } else { &self.settings.hotkey_expand };
        if other.eq_ignore_ascii_case(&label) {
            self.hotkey_status = t!("{} is already used for the other shortcut", label);
            self.refresh_settings_page();
            return;
        }
        if which == "expand" {
            self.settings.hotkey_expand = label;
        } else {
            self.settings.hotkey_visible = label;
        }
        self.hotkey_status.clear();
        self.save_settings();
        if let Some(ui) = self.ui.upgrade() {
            self.update_hint(&ui);
        }
        #[cfg(windows)]
        if let Some(shell) = &self.shell {
            shell.set_hotkeys(self.hotkey_bindings());
        }
        self.refresh_settings_page();
    }

    fn open_plugins_folder(&mut self) {
        let dir = crate::plugins_dir(&self.data_dir);
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| platform::open_folder(&dir)) {
            tracing::warn!(error = %e, "could not open plugins folder");
        }
    }

    fn open_themes_folder(&mut self) {
        let dir = crate::themes::themes_dir(&self.data_dir);
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| platform::open_folder(&dir)) {
            tracing::warn!(error = %e, "could not open themes folder");
        }
    }

    fn create_theme(&mut self) {
        let dir = crate::themes::themes_dir(&self.data_dir);
        match crate::themes::create_from(&dir, &self.resolve_theme()) {
            Ok(path) => {
                tracing::info!(file = %path.display(), "theme template created");
                self.reload_themes();
                let _ = platform::open_folder(&dir);
            }
            Err(e) => tracing::warn!(error = %e, "could not create theme"),
        }
        self.refresh_settings_page();
    }

    // ---- widget gallery -------------------------------------------------

    /// Open the Customize window on a page (0 = widgets, 1 = settings).
    pub fn open_gallery_page(&mut self, page: i32) {
        self.open_gallery();
        if let Some(g) = &self.gallery {
            g.set_page(page);
        }
        if page == 1 {
            self.reload_themes();
            self.refresh_settings_page();
        }
    }

    pub fn open_gallery(&mut self) {
        if self.gallery.is_none() {
            match self.create_gallery() {
                Ok(g) => self.gallery = Some(g),
                Err(e) => {
                    tracing::error!(error = %e, "could not create gallery window");
                    return;
                }
            }
        }
        let Some(g) = &self.gallery else { return };
        self.refresh_catalog();
        self.refresh_settings_page();
        if let Err(e) = g.show() {
            tracing::error!(error = %e, "could not show gallery window");
            return;
        }
        self.send(Command::GalleryOpen(true));
    }

    fn create_gallery(&self) -> Result<GalleryWindow, slint::PlatformError> {
        let g = GalleryWindow::new()?;
        g.global::<novabar_ui::GalleryText>().set_secret_store(platform::SECRET_STORE_NAME.into());
        novabar_ui::apply_gallery_theme(&g, &self.resolve_theme());
        g.on_page_changed(|page| {
            with_controller(move |c| {
                if page == 1 {
                    c.reload_themes();
                    c.refresh_settings_page();
                }
            })
        });
        g.on_setting_choice(|key, i| with_controller(move |c| c.setting_choice(key.as_str(), i)));
        g.on_setting_toggle(|key, v| with_controller(move |c| c.setting_toggle(key.as_str(), v)));
        g.on_setting_number(|key, v| with_controller(move |c| c.setting_number(key.as_str(), v)));
        g.on_setting_hotkey(|which, text| with_controller(move |c| c.setting_hotkey(which.as_str(), text.as_str())));
        g.on_open_themes_folder(|| with_controller(|c| c.open_themes_folder()));
        g.on_open_plugins_folder(|| with_controller(|c| c.open_plugins_folder()));
        g.on_create_theme(|| with_controller(|c| c.create_theme()));
        g.on_search_changed(|q| {
            with_controller(move |c| {
                c.gallery_state.search = q.to_string();
                c.refresh_catalog();
            })
        });
        g.on_category_selected(|i| {
            with_controller(move |c| {
                c.gallery_state.category = novabar_ui::category_from_index(i);
                c.refresh_catalog();
            })
        });
        g.on_add_widget(|kind| with_controller(move |c| c.send(Command::Add(kind.to_string()))));
        g.on_remove_widget(|id| with_controller(move |c| c.send(Command::Remove(id.to_string()))));
        g.on_move_widget(|id, delta| with_controller(move |c| c.send(Command::Shift { id: id.to_string(), delta })));
        g.on_set_size(|id, s| {
            with_controller(move |c| c.send(Command::SetSize { id: id.to_string(), size: novabar_ui::size_from_index(s) }))
        });
        g.on_set_visible(|id, v| with_controller(move |c| c.send(Command::SetVisible { id: id.to_string(), visible: v })));
        g.on_set_bool(|id, key, v| {
            with_controller(move |c| {
                c.send(Command::Configure { id: id.to_string(), key: key.to_string(), value: serde_json::Value::Bool(v) })
            })
        });
        g.on_set_choice(|id, key, v| {
            with_controller(move |c| {
                c.send(Command::Configure {
                    id: id.to_string(),
                    key: key.to_string(),
                    value: serde_json::Value::String(v.to_string()),
                })
            })
        });
        g.on_set_number(|id, key, v| {
            let value = serde_json::Number::from_f64(f64::from(v)).map(serde_json::Value::Number);
            with_controller(move |c| {
                if let Some(value) = value {
                    c.send(Command::Configure { id: id.to_string(), key: key.to_string(), value });
                }
            })
        });
        g.on_set_text(|id, key, v| {
            with_controller(move |c| {
                c.send(Command::Configure {
                    id: id.to_string(),
                    key: key.to_string(),
                    value: serde_json::Value::String(v.to_string()),
                })
            })
        });
        g.on_save_secret(|name, value| {
            // `value` is the credential: never log it or keep it beyond this call.
            let (name, value) = (name.to_string(), value.to_string());
            with_controller(move |c| c.save_secret(&name, &value));
        });
        g.on_remove_secret(|name| with_controller(move |c| c.remove_secret(name.as_ref())));
        g.on_account(|name, connect| {
            let Some(spec) = novabar_integrations::oauth::spec(name.as_str()) else { return };
            let action = if connect {
                novabar_core::AccountAction::Connect(spec.account)
            } else {
                novabar_core::AccountAction::Disconnect(spec.account)
            };
            with_controller(move |c| c.send(Command::Account(action)));
        });
        g.window().on_close_requested(|| {
            with_controller(|c| c.send(Command::GalleryOpen(false)));
            slint::CloseRequestResponse::HideWindow
        });
        Ok(g)
    }

    pub fn on_gallery_data(&mut self, data: GalleryData) {
        let Some(g) = &self.gallery else { return };
        if let Some(previews) = data.previews {
            self.gallery_state.previews = previews.into_iter().collect();
        }
        novabar_ui::set_instances(g, &data.instances, &secret_exists);
        g.set_can_add(data.can_add);
        g.set_status(novabar_core::i18n::tr_str(&data.error.unwrap_or_default()).into());
        self.gallery_state.instances = data.instances;
        self.refresh_catalog();
    }

    fn save_secret(&mut self, name: &str, value: &str) {
        let status = if !novabar_integrations::valid_secret_name(name) {
            t!("Unknown credential").to_owned()
        } else {
            match novabar_integrations::validate_secret_value(value) {
                Err(why) => t!("Not saved: {}", novabar_core::i18n::tr_str(why)),
                Ok(clean) => match platform::secret_set(name, &clean) {
                    Ok(()) => {
                        tracing::info!(credential = name, store = platform::SECRET_STORE_NAME, "credential saved");
                        self.send(Command::SecretChanged(name.to_owned()));
                        String::new()
                    }
                    Err(e) => t!("Could not save to {}: {}", platform::SECRET_STORE_NAME, e),
                },
            }
        };
        self.refresh_secret_status(status);
    }

    fn remove_secret(&mut self, name: &str) {
        let status = match platform::secret_delete(name) {
            Ok(()) => {
                tracing::info!(credential = name, "credential removed");
                self.send(Command::SecretChanged(name.to_owned()));
                String::new()
            }
            Err(e) => t!("Could not remove: {}", e),
        };
        self.refresh_secret_status(status);
    }

    fn refresh_secret_status(&self, status: String) {
        if let Some(g) = &self.gallery {
            novabar_ui::set_instances(g, &self.gallery_state.instances, &secret_exists);
            g.set_status(status.into());
        }
    }

    /// Rebuild the catalog tiles and category pills from the registry,
    /// applying the current search and category filter.
    fn refresh_catalog(&self) {
        let Some(g) = &self.gallery else { return };
        let st = &self.gallery_state;
        let matches = self.registry.search(&st.search);
        let mut counts = vec![(-1, "All", matches.len())];
        for c in WidgetCategory::ALL {
            let n = matches.iter().filter(|d| d.category == c).count();
            counts.push((novabar_ui::category_index(c), c.label(), n));
        }
        novabar_ui::set_categories(g, &counts);
        g.set_selected_category(st.category.map_or(-1, novabar_ui::category_index));
        let entries: Vec<novabar_ui::CatalogEntry<'_>> = matches
            .into_iter()
            .filter(|d| st.category.is_none_or(|c| d.category == c))
            .map(|d| novabar_ui::CatalogEntry {
                descriptor: d,
                preview: st.previews.get(d.kind),
                in_dock: st.instances.iter().filter(|i| i.descriptor.kind == d.kind).count(),
            })
            .collect();
        novabar_ui::set_catalog(g, &entries);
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
            updates_configured: self.updates_configured,
            update_ready: self.update_ready.is_some(),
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

    /// Shortcuts from settings; invalid text falls back to the defaults.
    #[cfg(windows)]
    fn hotkey_bindings(&self) -> platform::HotkeyBindings {
        use novabar_windows::KeyCombo;
        let get = |text: &str, hk: platform::Hotkey| {
            KeyCombo::parse(text).unwrap_or_else(|_| KeyCombo::parse(hk.default_text()).expect("default shortcut parses"))
        };
        [
            get(&self.settings.hotkey_expand, platform::Hotkey::ToggleExpand),
            get(&self.settings.hotkey_visible, platform::Hotkey::ToggleVisible),
        ]
    }

    #[cfg(windows)]
    fn start_shell(&mut self) {
        let Some(native) = &self.native else { return };
        let result = platform::ShellHandle::start(
            native.hwnd(),
            self.settings.hide_on_fullscreen,
            self.menu_state(),
            self.hotkey_bindings(),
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
            ShellEvent::HotkeyRegistered { hotkey, ok } => {
                let text = match hotkey {
                    Hotkey::ToggleExpand => &self.settings.hotkey_expand,
                    Hotkey::ToggleVisible => &self.settings.hotkey_visible,
                };
                if !ok {
                    self.hotkey_status = t!("{} is already used by another app — pick a different shortcut", text);
                } else if self.hotkey_status.contains(text.as_str()) {
                    self.hotkey_status.clear();
                }
                self.refresh_settings_page();
            }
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
            ShellEvent::Tray(TrayCommand::OpenGallery) => self.open_gallery(),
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
            ShellEvent::Tray(TrayCommand::CheckUpdates) => self.send(Command::CheckUpdatesNow),
            ShellEvent::Tray(TrayCommand::InstallUpdate) => self.install_update(),
            ShellEvent::Tray(TrayCommand::Quit) => {
                let _ = slint::quit_event_loop();
            }
            ShellEvent::FullscreenChanged(fs) => self.set_fullscreen_hidden(fs),
            ShellEvent::DisplayChanged => {
                self.current_rect = None;
                self.relayout();
                self.relayout_after_dpi_change();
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
