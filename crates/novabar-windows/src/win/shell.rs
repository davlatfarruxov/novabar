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
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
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

    fn binding(self) -> (HOT_KEY_MODIFIERS, u32) {
        match self {
            Hotkey::ToggleExpand => (MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'N' as u32),
            Hotkey::ToggleVisible => (MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'H' as u32),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Hotkey::ToggleExpand => "Ctrl+Alt+N",
            Hotkey::ToggleVisible => "Ctrl+Alt+H",
        }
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
    Quit,
}

impl TrayCommand {
    const ALL: [TrayCommand; 14] = [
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellEvent {
    Hotkey(Hotkey),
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
    thread: Option<JoinHandle<()>>,
}

impl ShellHandle {
    pub fn start(
        dock_hwnd: isize,
        watch_fullscreen: bool,
        menu_state: TrayMenuState,
        on_event: impl Fn(ShellEvent) + Send + 'static,
    ) -> std::io::Result<Self> {
        let menu = Arc::new(Mutex::new(menu_state));
        let thread_menu = menu.clone();
        let (tx, rx) = mpsc::channel::<Result<isize, String>>();
        let thread = std::thread::Builder::new().name("novabar-shell".into()).spawn(move || {
            let state = ShellState {
                on_event: Box::new(on_event),
                dock: dock_hwnd,
                menu: thread_menu,
                taskbar_created: 0,
                icon: HICON::default(),
                watch_fullscreen,
                last_fullscreen: false,
            };
            run_shell_thread(state, tx);
        })?;
        match rx.recv() {
            Ok(Ok(hwnd)) => Ok(Self { hwnd, menu, thread: Some(thread) }),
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
        for hk in Hotkey::ALL {
            let (mods, vk) = hk.binding();
            if let Err(e) = RegisterHotKey(Some(h), hk.id(), mods, vk) {
                tracing::warn!(hotkey = hk.label(), error = %e, "global hotkey unavailable (in use by another app?)");
            }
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

/// 32x32 premultiplied-alpha "nova orb" generated procedurally (no binary assets).
fn create_orb_icon() -> HICON {
    const N: usize = 32;
    let mut bgra = vec![0u8; N * N * 4];
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5 - 16.0, y as f32 + 0.5 - 16.0);
            let d = (fx * fx + fy * fy).sqrt();
            let alpha = (14.5 - d).clamp(0.0, 1.0);
            // Diagonal violet -> cyan gradient with a soft top-left highlight.
            let t = ((x + y) as f32 / (2.0 * N as f32)).clamp(0.0, 1.0);
            let hl = (1.0 - ((fx + 6.0).powi(2) + (fy + 6.0).powi(2)).sqrt() / 10.0).clamp(0.0, 1.0) * 0.5;
            let r = (0x8b as f32 * (1.0 - t) + 0x42 as f32 * t) * (1.0 - hl) + 255.0 * hl;
            let g = (0x7b as f32 * (1.0 - t) + 0xd9 as f32 * t) * (1.0 - hl) + 255.0 * hl;
            let b = (0xff as f32 * (1.0 - t) + 0xf4 as f32 * t) * (1.0 - hl) + 255.0 * hl;
            let i = (y * N + x) * 4;
            bgra[i] = (b * alpha) as u8;
            bgra[i + 1] = (g * alpha) as u8;
            bgra[i + 2] = (r * alpha) as u8;
            bgra[i + 3] = (alpha * 255.0) as u8;
        }
    }
    let and_mask = [0u8; N * N / 8];
    // SAFETY: buffers match the documented sizes for a 32x32, 32bpp icon.
    unsafe {
        let hinst = GetModuleHandleW(None).ok().map(Into::into);
        CreateIcon(hinst, N as i32, N as i32, 1, 32, and_mask.as_ptr(), bgra.as_ptr()).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "CreateIcon failed; tray icon will be blank");
            HICON::default()
        })
    }
}

unsafe fn show_tray_menu(h: HWND) {
    let Some(state) = with_state(|s| s.menu.lock().map(|m| *m).unwrap_or_default()) else {
        return;
    };
    // SAFETY: menu handles are created and destroyed here; strings are static.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let item = |menu: HMENU, cmd: TrayCommand, label: PCWSTR, checked: bool| {
            let flags = if checked { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(menu, flags, cmd.id(), label);
        };
        let sep = |menu: HMENU| {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        };
        item(menu, TrayCommand::OpenGallery, w!("Customize widgets…"), false);
        sep(menu);
        item(menu, TrayCommand::ToggleExpand, if state.expanded { w!("Collapse\tCtrl+Alt+N") } else { w!("Expand\tCtrl+Alt+N") }, false);
        item(menu, TrayCommand::ToggleVisible, if state.visible { w!("Hide dock\tCtrl+Alt+H") } else { w!("Show dock\tCtrl+Alt+H") }, false);
        sep(menu);
        item(menu, TrayCommand::EdgeTop, w!("Dock at top"), !state.edge_bottom);
        item(menu, TrayCommand::EdgeBottom, w!("Dock at bottom"), state.edge_bottom);
        sep(menu);
        item(menu, TrayCommand::ThemeSystem, w!("Theme: follow Windows"), state.theme == 0);
        item(menu, TrayCommand::ThemeDark, w!("Theme: dark"), state.theme == 1);
        item(menu, TrayCommand::ThemeLight, w!("Theme: light"), state.theme == 2);
        sep(menu);
        item(menu, TrayCommand::BackdropGlass, w!("Material: NovaBar glass"), state.backdrop == 0);
        item(menu, TrayCommand::BackdropAcrylic, w!("Material: Windows acrylic"), state.backdrop == 1);
        item(menu, TrayCommand::BackdropMica, w!("Material: Windows mica"), state.backdrop == 2);
        if state.monitor_count > 1 {
            sep(menu);
            item(menu, TrayCommand::NextMonitor, w!("Move to next display"), false);
        }
        sep(menu);
        item(menu, TrayCommand::ToggleAutostart, w!("Launch at sign-in"), state.autostart);
        sep(menu);
        item(menu, TrayCommand::Quit, w!("Quit NovaBar"), false);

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
