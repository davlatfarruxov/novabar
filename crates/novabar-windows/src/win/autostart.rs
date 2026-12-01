//! "Launch at sign-in" via the per-user Run key (no admin rights needed).

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

use super::wide;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("NovaBar");

/// Command line registered for autostart: the quoted path of this executable.
fn command_line() -> std::io::Result<String> {
    let exe = std::env::current_exe()?;
    Ok(format!("\"{}\"", exe.display()))
}

/// True when the Run entry exists *and* points at this executable.
pub fn autostart_enabled() -> bool {
    let mut buf = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: buffer and size describe a valid writable region.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if rc != ERROR_SUCCESS {
        return false;
    }
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    let current = String::from_utf16_lossy(&buf[..len]);
    command_line().map(|c| c.eq_ignore_ascii_case(&current)).unwrap_or(false)
}

pub fn set_autostart(enabled: bool) -> std::io::Result<()> {
    // SAFETY: all pointers are valid NUL-terminated wide strings / byte buffers.
    let rc = unsafe {
        if enabled {
            let data = wide(&command_line()?);
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                VALUE,
                REG_SZ.0,
                Some(data.as_ptr().cast()),
                (data.len() * 2) as u32,
            )
        } else {
            let rc = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE);
            // Deleting a missing value is fine.
            if rc.0 == 2 { ERROR_SUCCESS } else { rc }
        }
    };
    if rc == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(rc.0 as i32))
    }
}

/// Folder the MSI installed NovaBar into (written by the installer to
/// `HKCU\Software\NovaBar\InstallDir`), if installed.
pub fn installed_dir() -> Option<std::path::PathBuf> {
    let mut buf = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: buffer and size describe a valid writable region.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\NovaBar"),
            w!("InstallDir"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    let dir = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    dir.is_dir().then_some(dir)
}

/// Let a GUI-subsystem process print to the terminal it was started from.
pub fn attach_parent_console() -> bool {
    use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    // SAFETY: plain Win32 call; failure just means there is no parent console.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok()
}

/// Open a folder in File Explorer.
pub fn open_folder(path: &std::path::Path) -> std::io::Result<()> {
    shell_open(&path.to_string_lossy())
}

/// Open an `https://` URL in the default browser (OAuth consent pages).
pub fn open_url(url: &str) -> std::io::Result<()> {
    if !url.starts_with("https://") {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "only https URLs are opened"));
    }
    shell_open(url)
}

fn shell_open(target: &str) -> std::io::Result<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let p = wide(target);
    // SAFETY: valid NUL-terminated strings; returns >32 on success.
    let r = unsafe { ShellExecuteW(None, windows::core::w!("open"), windows::core::PCWSTR(p.as_ptr()), None, None, SW_SHOWNORMAL) };
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("ShellExecute failed ({})", r.0 as isize)))
    }
}
