//! Shell integration thread: system-tray icon, global hotkeys, fullscreen
//! watcher, and display / theme change notifications.
//!
//! One dedicated thread owns a hidden top-level window (top-level, not
//! message-only, so it receives the `WM_DISPLAYCHANGE` / `WM_SETTINGCHANGE`
//! broadcasts). Events are delivered to the application through a callback;
//! the app forwards them to its UI thread.

use std::cell::RefCell;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, GetSystemMetrics, LoadImageW, IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXSMICON, SM_CYSMICON, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, KillTimer,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    SetTimer, TrackPopupMenu, TranslateMessage, HICON, HMENU, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    MSG, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP,
    WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_DISPLAYCHANGE, WM_HOTKEY, WM_NULL, WM_SETTINGCHANGE,
    WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use super::{display::foreground_is_fullscreen, hwnd, wide};

const WM_TRAY: u32 = WM_APP + 1;
const WM_SET_FS_WATCH: u32 = WM_APP + 2;
const WM_SHOW_MENU: u32 = WM_APP + 3;
const WM_REREGISTER_HOTKEYS: u32 = WM_APP + 4;
const TRAY_ID: u32 = 1;
/// `NIN_KEYSELECT` = `NIN_SELECT | NINF_KEY` (shellapi.h); not exported by windows-rs.
const NIN_KEYSELECT: u32 = NIN_SELECT | 0x1;
const FS_TIMER: usize = 1;
const FS_POLL_MS: u32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    /// Ctrl+Alt+N
    ToggleExpand,
    /// Ctrl+Alt+H
    ToggleVisible,
}

impl Hotkey {
    const ALL: [Hotkey; 2] = [Hotkey::ToggleExpand, Hotkey::ToggleVisible];

    fn id(self) -> i32 {
        match self {
            Hotkey::ToggleExpand => 1,
            Hotkey::ToggleVisible => 2,
        }
    }

    fn index(self) -> usize {
        self.id() as usize - 1
    }

    /// Default shortcut text (used when settings are missing or invalid).
    pub fn default_text(self) -> &'static str {
        match self {
            Hotkey::ToggleExpand => "Ctrl+Alt+N",
            Hotkey::ToggleVisible => "Ctrl+Alt+H",
        }
    }
}

/// The current shortcuts, indexed by `Hotkey::index`.
pub type HotkeyBindings = [crate::KeyCombo; 2];

fn modifiers(c: &crate::KeyCombo) -> HOT_KEY_MODIFIERS {
    let mut m = MOD_NOREPEAT;
    if c.ctrl {
        m |= MOD_CONTROL;
    }
    if c.alt {
        m |= MOD_ALT;
    }
    if c.shift {
        m |= MOD_SHIFT;
    }
    if c.win {
        m |= MOD_WIN;
    }
    m
}

/// (Re)register both shortcuts; reports each result as a shell event.
unsafe fn register_hotkeys(h: HWND, bindings: &HotkeyBindings) {
    for hk in Hotkey::ALL {
        // SAFETY: hotkeys belong to our own window.
        unsafe {
            let _ = UnregisterHotKey(Some(h), hk.id());
        }
        let combo = &bindings[hk.index()];
        // SAFETY: as above.
        let ok = unsafe { RegisterHotKey(Some(h), hk.id(), modifiers(combo), combo.vk) }.is_ok();
        if !ok {
            tracing::warn!(hotkey = %combo.label(), "global hotkey unavailable (in use by another app?)");
        }
        emit(ShellEvent::HotkeyRegistered { hotkey: hk, ok });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenGallery,
    ToggleExpand,
    ToggleVisible,
    EdgeTop,
    EdgeBottom,
    ThemeSystem,
    ThemeDark,
    ThemeLight,
    BackdropGlass,
    BackdropAcrylic,
    BackdropMica,
    NextMonitor,
    ToggleAutostart,
    CheckUpdates,
    InstallUpdate,
    Quit,
}

impl TrayCommand {
    const ALL: [TrayCommand; 16] = [
        Self::OpenGallery,
        Self::ToggleExpand,
        Self::ToggleVisible,
        Self::EdgeTop,
        Self::EdgeBottom,
        Self::ThemeSystem,
        Self::ThemeDark,
        Self::ThemeLight,
        Self::BackdropGlass,
        Self::BackdropAcrylic,
        Self::BackdropMica,
        Self::NextMonitor,
        Self::ToggleAutostart,
        Self::CheckUpdates,
        Self::InstallUpdate,
        Self::Quit,
    ];

    fn id(self) -> usize {
        Self::ALL.iter().position(|c| *c == self).unwrap() + 100
    }

    fn from_id(id: usize) -> Option<Self> {
        id.checked_sub(100).and_then(|i| Self::ALL.get(i).copied())
    }
}

/// State reflected in the tray menu's check marks and labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrayMenuState {
    pub visible: bool,
    pub expanded: bool,
    pub edge_bottom: bool,
    /// 0 = system, 1 = dark, 2 = light
    pub theme: u8,
    /// 0 = NovaBar glass, 1 = acrylic, 2 = mica
    pub backdrop: u8,
    pub monitor_count: usize,
    pub autostart: bool,
    /// This build has a signed update feed configured.
    pub updates_configured: bool,
    /// A verified update has been downloaded and can be installed.
    pub update_ready: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellEvent {
    Hotkey(Hotkey),
    /// Result of registering a shortcut (false = taken by another app).
    HotkeyRegistered { hotkey: Hotkey, ok: bool },
    Tray(TrayCommand),
    /// Left click on the tray icon.
    TrayActivated,
    FullscreenChanged(bool),
    DisplayChanged,
    SystemThemeChanged,
}

type Callback = Box<dyn Fn(ShellEvent) + Send>;

struct ShellState {
    on_event: Callback,
    dock: isize,
    menu: Arc<Mutex<TrayMenuState>>,
    hotkeys: Arc<Mutex<HotkeyBindings>>,
    taskbar_created: u32,
    icon: HICON,
    watch_fullscreen: bool,
    last_fullscreen: bool,
}

thread_local! {
    static STATE: RefCell<Option<ShellState>> = const { RefCell::new(None) };
}

/// Run `f` with a short-lived borrow of the shell state. Never call anything
/// that can re-enter the window procedure (e.g. `TrackPopupMenu`) inside `f`.
fn with_state<R>(f: impl FnOnce(&mut ShellState) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

fn emit(e: ShellEvent) {
    with_state(|s| (s.on_event)(e));
}

/// Handle to the running shell thread. Dropping it removes the tray icon,
/// unregisters hotkeys and joins the thread.
pub struct ShellHandle {
    hwnd: isize,
    menu: Arc<Mutex<TrayMenuState>>,
    hotkeys: Arc<Mutex<HotkeyBindings>>,
    thread: Option<JoinHandle<()>>,
}

impl ShellHandle {
    pub fn start(
        dock_hwnd: isize,
        watch_fullscreen: bool,
        menu_state: TrayMenuState,
        hotkeys: HotkeyBindings,
        on_event: impl Fn(ShellEvent) + Send + 'static,
    ) -> std::io::Result<Self> {
        let menu = Arc::new(Mutex::new(menu_state));
        let thread_menu = menu.clone();
        let hotkeys = Arc::new(Mutex::new(hotkeys));
        let thread_hotkeys = hotkeys.clone();
        let (tx, rx) = mpsc::channel::<Result<isize, String>>();
        let thread = std::thread::Builder::new().name("novabar-shell".into()).spawn(move || {
            let state = ShellState {
                on_event: Box::new(on_event),
                dock: dock_hwnd,
                menu: thread_menu,
                hotkeys: thread_hotkeys,
                taskbar_created: 0,
                icon: HICON::default(),
                watch_fullscreen,
                last_fullscreen: false,
            };
            run_shell_thread(state, tx);
        })?;
        match rx.recv() {
            Ok(Ok(hwnd)) => Ok(Self { hwnd, menu, hotkeys, thread: Some(thread) }),
            Ok(Err(msg)) => {
                let _ = thread.join();
                Err(std::io::Error::other(msg))
            }
            Err(_) => Err(std::io::Error::other("shell thread exited during startup")),
        }
    }

    pub fn set_menu_state(&self, state: TrayMenuState) {
        if let Ok(mut m) = self.menu.lock() {
            *m = state;
        }
    }

    /// Replace the global shortcuts; results arrive as `HotkeyRegistered` events.
    pub fn set_hotkeys(&self, bindings: HotkeyBindings) {
        if let Ok(mut h) = self.hotkeys.lock() {
            *h = bindings;
        }
        // SAFETY: posting to a window owned by our shell thread.
        unsafe {
            let _ = PostMessageW(Some(hwnd(self.hwnd)), WM_REREGISTER_HOTKEYS, WPARAM(0), LPARAM(0));
        }
    }

    /// Show a notification from the tray icon. Windows 10/11 present it as a
    /// toast and honour Focus Assist / quiet hours (NIIF_RESPECT_QUIET_TIME).
    pub fn notify(&self, title: &str, body: &str) {
        let mut nid = tray_data(hwnd(self.hwnd));
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
        copy_wide(&mut nid.szInfoTitle, title);
        copy_wide(&mut nid.szInfo, body);
        // SAFETY: modifies our own icon (hWnd + uID); buffers are NUL-terminated.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    /// Show the NovaBar menu at the cursor (e.g. right-click on the dock).
    pub fn show_menu(&self) {
        // SAFETY: posting to a window owned by our shell thread.
        unsafe {
            let _ = PostMessageW(Some(hwnd(self.hwnd)), WM_SHOW_MENU, WPARAM(0), LPARAM(0));
        }
    }

    pub fn set_fullscreen_watch(&self, enabled: bool) {
        // SAFETY: posting to a window owned by our shell thread.
        unsafe {
            let _ = PostMessageW(Some(hwnd(self.hwnd)), WM_SET_FS_WATCH, WPARAM(enabled as usize), LPARAM(0));
        }
    }
}

impl Drop for ShellHandle {
    fn drop(&mut self) {
        // SAFETY: posting WM_CLOSE to our own hidden window.
        unsafe {
            let _ = PostMessageW(Some(hwnd(self.hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run_shell_thread(state: ShellState, ready: mpsc::Sender<Result<isize, String>>) {
    // SAFETY: standard Win32 window/message-loop setup on this thread.
    unsafe {
        let hinstance = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(e) => {
                let _ = ready.send(Err(e.to_string()));
                return;
            }
        };
        let class_name = w!("NovaBar.Shell");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);
        STATE.with(|s| *s.borrow_mut() = Some(state));

        let h = match CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name,
            w!("NovaBar Shell"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                let _ = ready.send(Err(format!("CreateWindowExW failed: {e}")));
                return;
            }
        };

        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        let icon = create_orb_icon();
        let watch = with_state(|s| {
            s.taskbar_created = taskbar_created;
            s.icon = icon;
            s.watch_fullscreen
        })
        .unwrap_or(false);

        add_tray_icon(h, icon);
        if let Some(b) = with_state(|s| s.hotkeys.lock().map(|b| *b).ok()).flatten() {
            register_hotkeys(h, &b);
        }
        if watch {
            SetTimer(Some(h), FS_TIMER, FS_POLL_MS, None);
        }
        let _ = ready.send(Ok(h.0 as isize));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !icon.is_invalid() {
            let _ = DestroyIcon(icon);
        }
        STATE.with(|s| *s.borrow_mut() = None);
    }
}

/// Copy `text` into a fixed UTF-16 buffer, truncating and NUL-terminating.
fn copy_wide(dst: &mut [u16], text: &str) {
    let max = dst.len().saturating_sub(1);
    let mut n = 0;
    for unit in text.encode_utf16().take(max) {
        dst[n] = unit;
        n += 1;
    }
    dst[n] = 0;
}

fn tray_data(h: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: TRAY_ID,
        ..Default::default()
    }
}

unsafe fn add_tray_icon(h: HWND, icon: HICON) {
    let mut nid = tray_data(h);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon;
    let tip = wide("NovaBar");
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    // SAFETY: nid is fully initialised for NIM_ADD / NIM_SETVERSION.
    unsafe {
        if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            tracing::warn!("failed to add tray icon");
            return;
        }
        nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
    }
}

unsafe fn remove_tray_icon(h: HWND) {
    let nid = tray_data(h);
    // SAFETY: identifies the icon by hWnd + uID.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

/// `MAKEINTRESOURCEW(id)`: a resource ID passed in a string pointer slot.
fn make_int_resource(id: u16) -> PCWSTR {
    PCWSTR(std::ptr::without_provenance(id as usize))
}

/// The tray icon: the executable's embedded icon (resource 1) at the
/// system small-icon size, or the same orb rendered at runtime as a fallback.
fn create_orb_icon() -> HICON {
    // SAFETY: resource lookup in our own module; sizes from GetSystemMetrics.
    unsafe {
        let hinst = GetModuleHandleW(None).ok();
        let cx = GetSystemMetrics(SM_CXSMICON).max(16);
        let cy = GetSystemMetrics(SM_CYSMICON).max(16);
        if let Some(h) = hinst {
            if let Ok(img) = LoadImageW(Some(h.into()), make_int_resource(1), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) {
                return HICON(img.0);
            }
        }
        let n = cx as u32;
        let rgba = novabar_brand::orb_rgba(n);
        // CreateIcon wants premultiplied BGRA rows.
        let mut bgra = Vec::with_capacity(rgba.len());
        for p in rgba.chunks_exact(4) {
            let a = p[3] as u16;
            let pm = |c: u8| ((c as u16 * a) / 255) as u8;
            bgra.extend_from_slice(&[pm(p[2]), pm(p[1]), pm(p[0]), p[3]]);
        }
        let and_mask = vec![0u8; (n.div_ceil(32) * 4 * n) as usize];
        CreateIcon(hinst.map(Into::into), n as i32, n as i32, 1, 32, and_mask.as_ptr(), bgra.as_ptr()).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "CreateIcon failed; tray icon will be blank");
            HICON::default()
        })
    }
}

unsafe fn show_tray_menu(h: HWND) {
    let Some((state, keys)) = with_state(|s| {
        let m = s.menu.lock().map(|m| *m).unwrap_or_default();
        let k = s.hotkeys.lock().map(|k| [k[0].label(), k[1].label()]).unwrap_or_default();
        (m, k)
    }) else {
        return;
    };
    use novabar_core::i18n::tr;
    let expand_label = format!("{}\t{}", tr(if state.expanded { "Collapse" } else { "Expand" }), keys[0]);
    let visible_label = format!("{}\t{}", tr(if state.visible { "Hide dock" } else { "Show dock" }), keys[1]);
    // SAFETY: menu handles are created and destroyed here; strings are static.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        // Labels are translated each time the menu opens, so a language change applies at once.
        let item = |menu: HMENU, cmd: TrayCommand, label: &str, checked: bool| {
            let flags = if checked { MF_STRING | MF_CHECKED } else { MF_STRING };
            let text = wide(label);
            let _ = AppendMenuW(menu, flags, cmd.id(), PCWSTR(text.as_ptr()));
        };
        let sep = |menu: HMENU| {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        };
        item(menu, TrayCommand::OpenGallery, tr("Customize widgets…"), false);
        sep(menu);
        item(menu, TrayCommand::ToggleExpand, &expand_label, false);
        item(menu, TrayCommand::ToggleVisible, &visible_label, false);
        sep(menu);
        item(menu, TrayCommand::EdgeTop, tr("Dock at top"), !state.edge_bottom);
        item(menu, TrayCommand::EdgeBottom, tr("Dock at bottom"), state.edge_bottom);
        sep(menu);
        item(menu, TrayCommand::ThemeSystem, tr("Theme: follow Windows"), state.theme == 0);
        item(menu, TrayCommand::ThemeDark, tr("Theme: dark"), state.theme == 1);
        item(menu, TrayCommand::ThemeLight, tr("Theme: light"), state.theme == 2);
        sep(menu);
        item(menu, TrayCommand::BackdropGlass, tr("Material: NovaBar glass"), state.backdrop == 0);
        item(menu, TrayCommand::BackdropAcrylic, tr("Material: Windows acrylic"), state.backdrop == 1);
        item(menu, TrayCommand::BackdropMica, tr("Material: Windows mica"), state.backdrop == 2);
        if state.monitor_count > 1 {
            sep(menu);
            item(menu, TrayCommand::NextMonitor, tr("Move to next display"), false);
        }
        sep(menu);
        item(menu, TrayCommand::ToggleAutostart, tr("Launch at sign-in"), state.autostart);
        if state.update_ready {
            item(menu, TrayCommand::InstallUpdate, tr("Install update and restart"), false);
        } else if state.updates_configured {
            item(menu, TrayCommand::CheckUpdates, tr("Check for updates"), false);
        }
        sep(menu);
        item(menu, TrayCommand::Quit, tr("Quit NovaBar"), false);

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Documented requirement so the menu closes when clicking elsewhere.
        let _ = SetForegroundWindow(h);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            None,
            h,
            None,
        );
        let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        if let Some(c) = TrayCommand::from_id(cmd.0 as usize) {
            emit(ShellEvent::Tray(c));
        }
    }
}

fn loword(v: isize) -> u32 {
    (v as usize & 0xFFFF) as u32
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            match loword(lp.0) {
                x if x == WM_CONTEXTMENU => unsafe { show_tray_menu(h) },
                x if x == NIN_SELECT || x == NIN_KEYSELECT => emit(ShellEvent::TrayActivated),
                _ => {}
            }
            LRESULT(0)
        }
        WM_REREGISTER_HOTKEYS => {
            if let Some(b) = with_state(|s| s.hotkeys.lock().map(|b| *b).ok()).flatten() {
                unsafe { register_hotkeys(h, &b) };
            }
            LRESULT(0)
        }
        WM_SHOW_MENU => {
            unsafe { show_tray_menu(h) };
            LRESULT(0)
        }
        WM_HOTKEY => {
            if let Some(hk) = Hotkey::ALL.iter().find(|k| k.id() as usize == wp.0) {
                emit(ShellEvent::Hotkey(*hk));
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == FS_TIMER => {
            let info = with_state(|s| (s.dock, s.last_fullscreen));
            if let Some((dock, last)) = info {
                let now = foreground_is_fullscreen(dock);
                if now != last {
                    with_state(|s| s.last_fullscreen = now);
                    emit(ShellEvent::FullscreenChanged(now));
                }
            }
            LRESULT(0)
        }
        WM_SET_FS_WATCH => {
            let enable = wp.0 != 0;
            let was_fullscreen = with_state(|s| {
                s.watch_fullscreen = enable;
                std::mem::replace(&mut s.last_fullscreen, false)
            });
            // SAFETY: timer on our own window.
            unsafe {
                if enable {
                    SetTimer(Some(h), FS_TIMER, FS_POLL_MS, None);
                } else {
                    let _ = KillTimer(Some(h), FS_TIMER);
                    if was_fullscreen == Some(true) {
                        emit(ShellEvent::FullscreenChanged(false));
                    }
                }
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            emit(ShellEvent::DisplayChanged);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            // lParam names the changed section; "ImmersiveColorSet" = light/dark switch.
            if lp.0 != 0 {
                // SAFETY: for WM_SETTINGCHANGE a non-null lParam is a NUL-terminated wide string.
                let area = unsafe { PCWSTR(lp.0 as *const u16).to_string() }.unwrap_or_default();
                if area == "ImmersiveColorSet" {
                    emit(ShellEvent::SystemThemeChanged);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: destroying our own window.
            unsafe {
                let _ = DestroyWindow(h);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: cleanup of resources registered on this window.
            unsafe {
                remove_tray_icon(h);
                for hk in Hotkey::ALL {
                    let _ = UnregisterHotKey(Some(h), hk.id());
                }
                let _ = KillTimer(Some(h), FS_TIMER);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => {
            let tb = with_state(|s| (s.taskbar_created, s.icon));
            if let Some((tb_msg, icon)) = tb {
                if tb_msg != 0 && msg == tb_msg {
                    // Explorer restarted: the tray icon must be re-added.
                    unsafe { add_tray_icon(h, icon) };
                    return LRESULT(0);
                }
            }
            // SAFETY: default processing.
            unsafe { DefWindowProcW(h, msg, wp, lp) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_command_ids_roundtrip() {
        for c in TrayCommand::ALL {
            assert_eq!(TrayCommand::from_id(c.id()), Some(c));
        }
        assert_eq!(TrayCommand::from_id(0), None);
        assert_eq!(TrayCommand::from_id(9999), None);
    }
}
