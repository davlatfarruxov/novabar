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
* Uninstall keeps user data (`%LOCALAPPDATA%\NovaBar\data`: database, logs) and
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

## Publishing a GitHub Release

1. Bump `version` in the workspace `Cargo.toml` (e.g. `0.2.0`), commit, push.
2. Either tag and push (`git tag v0.2.0 && git push origin v0.2.0`), or on
   GitHub open **Actions → Release → Run workflow** (branch `main`), which
   creates the `v<version>` tag itself.
3. `.github/workflows/release.yml` checks that the tag matches the version,
   runs the tests, builds the MSI and the example plugin, and publishes a
   Release with `NovaBar-<version>-x64.msi`, `plugin-examples.moon-phase.zip`
   and `SHA256SUMS.txt`.

The MSI's UpgradeCode is fixed, so installing a newer release upgrades in
place. For signed auto-update, also create `latest.json` with
`cargo xtask sign` (see above) and attach it to the release.

## Testing the Windows build under Wine

The cross-compiled test binaries and the app run under Wine 9 on Linux.
That catches crashes and API misuse in Win32 code without a Windows machine;
it does not replace the CI job on real Windows.

```bash
cargo test --no-run --target x86_64-pc-windows-gnu -p novabar-windows -p novabar-monitoring -p novabar-core -p novabar-storage
# Run each test .exe printed above. Use a minimal environment: some
# container environment variables crash Wine 9's loader ("free(): invalid pointer").
env -i HOME=$HOME PATH=/usr/bin:/bin WINEPREFIX=$HOME/.wine-nb WINEDEBUG=-all \
  wine target/x86_64-pc-windows-gnu/debug/deps/windows_integration-*.exe
```

Known Wine gaps: `sysinfo`'s CPU sampler calls `PdhEnumObjectsW`, which Wine
does not implement. The sampler tests that use it, and the full app, abort
there. For a GUI run, locally disable `with_usage()`/`refresh_cpu_usage()` in
`novabar-monitoring` (do not commit that). Wine also has no DWM
backdrops, GPU engine counters, media session or WMI brightness, so those
report "Unsupported". That is the intended degradation.
