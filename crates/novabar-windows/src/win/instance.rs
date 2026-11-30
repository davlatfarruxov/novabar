//! Single-instance guard via a named mutex in the session namespace.

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

pub struct SingleInstance {
    handle: HANDLE,
}

// SAFETY: a mutex HANDLE is a process-wide kernel handle; it is only closed in Drop.
unsafe impl Send for SingleInstance {}

impl SingleInstance {
    /// Returns `None` when another NovaBar is already running for this user session.
    pub fn acquire() -> Option<Self> {
        // SAFETY: creating a named mutex with default security.
        let handle = unsafe { CreateMutexW(None, false, w!("Local\\NovaBar.SingleInstance")) }.ok()?;
        // SAFETY: reads the thread's last-error value set by CreateMutexW.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            // SAFETY: we own this handle.
            unsafe {
                let _ = CloseHandle(handle);
            }
            return None;
        }
        Some(Self { handle })
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: handle was returned by CreateMutexW and not closed elsewhere.
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}
