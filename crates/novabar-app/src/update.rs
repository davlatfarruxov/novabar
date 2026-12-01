//! Auto-update: background checker (on the runtime) and the install helper.
//!
//! Disabled unless the build embeds a feed URL and public key (see
//! `novabar-update`). Checks 60 s after start and then daily, only while the
//! user's "check for updates" setting is on. A found update is verified
//! (signature + SHA-256) and downloaded *before* the user is offered it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use novabar_update::{UpdateConfig, UpdateError};
use tokio::sync::Notify;

use crate::controller;

const FIRST_CHECK: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 3600);

pub fn updates_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("updates")
}

/// Runs on the runtime's executor until the process exits.
pub async fn checker(cfg: UpdateConfig, dir: PathBuf, now: Arc<Notify>) {
    let http = match novabar_integrations::Http::new() {
        Ok(h) => h,
        Err(e) => {
            tracing::warn!(error = %e, "update checker disabled: no HTTP client");
            return;
        }
    };
    let mut wait = FIRST_CHECK;
    loop {
        let manual = tokio::select! {
            _ = tokio::time::sleep(wait) => false,
            _ = now.notified() => true,
        };
        wait = CHECK_EVERY;
        let status = match check_and_download(&http, &cfg, &dir).await {
            Ok(Some((version, path))) => {
                tracing::info!(%version, path = %path.display(), "verified update ready");
                let _ = novabar_ui::slint::invoke_from_event_loop(move || {
                    controller::with_controller(move |c| c.on_update_ready(version, path));
                });
                continue;
            }
            Ok(None) => "NovaBar is up to date".to_owned(),
            Err(e) => {
                tracing::info!(error = %e, "update check failed");
                format!("Update check failed: {e}")
            }
        };
        if manual {
            tracing::info!("{status}");
        }
    }
}

async fn check_and_download(
    http: &novabar_integrations::Http,
    cfg: &UpdateConfig,
    dir: &Path,
) -> Result<Option<(String, PathBuf)>, UpdateError> {
    let Some(m) = novabar_update::check(http, cfg, env!("CARGO_PKG_VERSION")).await? else {
        return Ok(None);
    };
    let path = novabar_update::download(http, &m, dir).await?;
    Ok(Some((m.version, path)))
}

/// Start the install helper and return; the caller then quits so the MSI can
/// replace the executable. The helper is a copy of this exe in %TEMP%, because
/// Windows cannot overwrite a running binary.
#[cfg(windows)]
pub fn launch_installer(msi: &Path) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let helper = std::env::temp_dir().join("novabar-update-helper.exe");
    std::fs::copy(&exe, &helper)?;
    std::process::Command::new(&helper).arg("--apply-update").arg(msi).spawn()?;
    Ok(())
}

#[cfg(not(windows))]
pub fn launch_installer(_msi: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "installing updates is Windows-only"))
}

/// `novabar --apply-update <msi>`: wait for the running NovaBar to exit, run
/// the MSI with progress UI, then start the newly installed NovaBar.
#[cfg(windows)]
pub fn apply_update(msi: &Path) -> Result<(), String> {
    use std::time::Instant;
    if msi.extension().and_then(|e| e.to_str()) != Some("msi") || !msi.is_file() {
        return Err(format!("not an installer: {}", msi.display()));
    }
    // Wait until the old instance released its single-instance lock.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(guard) = novabar_windows::SingleInstance::acquire() {
            drop(guard);
            break;
        }
        if Instant::now() > deadline {
            return Err("NovaBar did not exit; update not applied".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let status = std::process::Command::new("msiexec.exe")
        .arg("/i")
        .arg(msi)
        .args(["/passive", "/norestart"])
        .status()
        .map_err(|e| format!("msiexec: {e}"))?;
    if !status.success() {
        return Err(format!("installer failed: {status}"));
    }
    let _ = std::fs::remove_file(msi);
    if let Some(dir) = novabar_windows::installed_dir() {
        std::process::Command::new(dir.join("novabar.exe")).spawn().map_err(|e| format!("relaunch: {e}"))?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn apply_update(_msi: &Path) -> Result<(), String> {
    Err("installing updates is Windows-only".into())
}
