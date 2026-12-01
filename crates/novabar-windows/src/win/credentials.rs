//! Secrets in Windows Credential Manager (per-user, encrypted by the OS with
//! DPAPI). Stored as generic credentials named `NovaBar:<name>`.

use windows::core::PWSTR;
use windows::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME};
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE,
    CRED_TYPE_GENERIC,
};

use super::wide;

fn target(name: &str) -> Vec<u16> {
    wide(&format!("NovaBar:{name}"))
}

pub fn secret_set(name: &str, value: &str) -> std::io::Result<()> {
    let mut target = target(name);
    let mut user = wide("NovaBar");
    let mut blob = value.as_bytes().to_vec();
    let cred = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        Comment: PWSTR::null(),
        LastWritten: FILETIME::default(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: PWSTR::null(),
        UserName: PWSTR(user.as_mut_ptr()),
    };
    // SAFETY: all pointers reference live buffers for the duration of the call.
    let r = unsafe { CredWriteW(&cred, 0) };
    // Best effort: wipe our copy of the plaintext.
    blob.iter_mut().for_each(|b| *b = 0);
    r.map_err(|e| std::io::Error::other(e.to_string()))
}

pub fn secret_get(name: &str) -> Option<String> {
    let target = target(name);
    let mut out: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: on success `out` points to a CREDENTIALW we must free with CredFree.
    unsafe {
        CredReadW(windows::core::PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut out).ok()?;
        let c = &*out;
        let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        let value = String::from_utf8(bytes.to_vec()).ok();
        CredFree(out as *const core::ffi::c_void);
        value
    }
}

pub fn secret_delete(name: &str) -> std::io::Result<()> {
    let target = target(name);
    // SAFETY: valid NUL-terminated target name.
    match unsafe { CredDeleteW(windows::core::PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        Err(e) => Err(std::io::Error::other(e.to_string())),
    }
}
