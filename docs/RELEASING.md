# Releasing NovaBar

Everything is driven by `cargo xtask` (Rust) plus msitools' `wixl` on Linux,
or WiX on Windows.

## One-time: update signing key

```bash
cargo xtask keygen ~/novabar-release.key
```

Keep the private key offline (it is written with mode 0600; never commit it).
The command prints the public key to bake into release builds.

## Build a release

```bash
export NOVABAR_UPDATE_FEED=https://<your host>/novabar/latest.json
export NOVABAR_UPDATE_PUBKEY=<public key from keygen>
# bump [workspace.package] version in Cargo.toml first
cargo xtask msi                       # → target/dist/NovaBar-<ver>-x64.msi (+ sha256)
```

Without both variables the build has auto-update **disabled** (`novabar
--diagnose` shows `updates: not configured in this build`). The feed must be
https; anything else is ignored.

On Windows with WiX 4+ instead of wixl (includes the `FULLWIX` blocks, e.g.
removing the autostart entry on uninstall):

```bash
wix build wix/novabar.wxs -arch x64 -d Version=0.2.0 -d ExePath=target/release/novabar.exe -d IconPath=target/dist/novabar.ico -o NovaBar-0.2.0-x64.msi
```

## Publish

```bash
cargo xtask sign --key ~/novabar-release.key \
  --msi target/dist/NovaBar-0.2.0-x64.msi \
  --url https://<your host>/novabar/NovaBar-0.2.0-x64.msi \
  --notes "What changed" --out latest.json
cargo xtask verify --pubkey <public key> latest.json target/dist/NovaBar-0.2.0-x64.msi
```

Upload the MSI first, then `latest.json`. Clients check 60 s after start and
daily (if the user keeps "check for updates" on), verify the signature and the
SHA-256, download in the background, and offer **Install update and restart**
in the tray menu. Installing runs `msiexec /passive` from a temporary copy of
the app, then relaunches the installed version.

## Installer facts

* Per-user (`ALLUSERS=2`, `MSIINSTALLPERUSER=1`, summary Word Count 10):
  no administrator prompt.
* Installs to `%LOCALAPPDATA%\Programs\NovaBar`, adds a Start Menu shortcut,
  records `HKCU\Software\NovaBar\InstallDir`.
* Upgrades replace older versions; installing an older version over a newer
  one is refused.
* Uninstall keeps user data (`%LOCALAPPDATA%\NovaBar`: database, logs) and
  credentials in Windows Credential Manager (`NovaBar:*`). A wixl-built MSI
  also leaves the `HKCU\…\Run\NovaBar` value if autostart was on (WiX builds
  remove it); turn autostart off in the tray menu before uninstalling to avoid
  that.

## Checklist

1. `cargo test --workspace` and clippy on both targets (CI does this).
2. CI `windows` job green: Win32 integration tests + smoke launch on real Windows.
3. Install the MSI on a clean Windows 10 and Windows 11 machine: no UAC prompt,
   tray icon, hotkeys, Credential Manager entries, uninstall.
4. Sign and verify `latest.json`; publish.
