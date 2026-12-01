# Windows test checklist

About 15 minutes on Windows 10 or 11. These items could only be checked on
real Windows (see "Under Wine" / "compiled only" in the README). Tick each
one; if something is off, note what you saw. The log file usually explains
why: `%LOCALAPPDATA%\NovaBar\data\logs\novabar.log`
(the exact folder is shown under Customize → Settings → About).

## Install

Get the MSI from the latest CI run (GitHub → Actions → CI → *novabar-msi*),
or build it with `cargo xtask msi`.

- [ ] Double-click the MSI. It installs **without an admin prompt** (SmartScreen
      may warn "unknown publisher" because it is not code-signed yet; choose
      *More info → Run anyway*).
- [ ] *NovaBar* appears in the Start menu and starts from there.
- [ ] Starting it a second time does **not** open a second dock.

## The dock window

- [ ] A small dark pill appears centred at the top of the screen, above other windows.
- [ ] It is **not** in the taskbar and **not** in Alt+Tab.
- [ ] Clicking it does not take focus away from the app you are typing in.
- [ ] Hovering expands it smoothly into cards; moving away collapses it.
- [ ] Clicking the header pins it open; clicking again unpins.
- [ ] Corners are rounded and the background is translucent.
- [ ] Ctrl+Alt+N expands/collapses; Ctrl+Alt+H hides/shows.
- [ ] Start a fullscreen video or game: the dock hides, and comes back after.

## Tray icon (right-click it)

- [ ] *Dock at bottom* / *Dock at top* moves it; it stays above the taskbar.
- [ ] *Theme: light / dark / follow Windows* switch instantly.
- [ ] *Material: Windows acrylic* and *mica* change the background
      (Windows 11 22H2 or later; on older versions it falls back to NovaBar glass).
- [ ] With two monitors: *Move to next display*, and it remembers the display after a restart.
- [ ] *Launch at sign-in* toggles; sign out/in to confirm.
- [ ] *Quit NovaBar* exits cleanly (no leftover process in Task Manager).

## Widgets (Customize → add these)

- [ ] **CPU / RAM / Network / Disk** show values close to Task Manager.
- [ ] **GPU** shows your graphics card's name and a usage that roughly matches
      Task Manager's GPU column (run a video or game to see it move).
- [ ] **CPU temp / GPU temp**: a value, or "not available" (CPU temperature
      often needs admin-level drivers; NVIDIA GPU temperature should work).
- [ ] **Battery** (laptop): percentage and charging state match the tray.
- [ ] **Wi-Fi**: network name and signal.
- [ ] **Volume**: shows the level; buttons change it and the Windows volume flyout agrees; mute works.
- [ ] **Now Playing**: play something in Spotify/YouTube in Edge; title and
      artist appear; previous/play/next work.
- [ ] **Brightness**: laptop screen shows a % and the buttons change it.
      External monitor: works if it supports DDC/CI, otherwise "Not available".
- [ ] A **Countdown** of 1 minute shows a Windows notification when it ends.

## Accounts and keys (optional)

- [ ] Save a GitHub token in a GitHub widget's settings. It appears in Windows
      *Credential Manager → Windows Credentials* as `NovaBar:github_token`.
- [ ] Gmail / Calendar / Spotify: follow `docs/ACCOUNTS.md`, press Connect,
      sign in in the browser, and the card fills in.

## Uninstall

- [ ] *Settings → Apps → NovaBar → Uninstall* removes it; the Start menu entry is gone.
      (Your data in `%LOCALAPPDATA%\NovaBar\data` is kept on purpose.)
