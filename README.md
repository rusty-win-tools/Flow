<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Flow mixer illustration with separate music, call and browser levels on headphones"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Flow</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Flow/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Flow/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Flow/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Flow/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center">Turn down the music, keep the call clear and save that mix for tomorrow.</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#the-mixer">The mixer</a> &middot; <a href="#shortcuts">Shortcuts</a> &middot; <a href="#privacy">Privacy</a> &middot; <a href="#build-from-source">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Flow/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Flow is a native Rust volume mixer for Windows 10 and 11. It uses Windows
Core Audio to show the apps playing on each output. You can inspect a device
without making it the system default. **Playback** controls individual media
sessions independently of volume and device settings.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Flow/releases/latest/download/Flow-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Flow/releases/latest/download/Flow-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Flow/releases/latest/download/Flow-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Flow/releases/latest/download/Flow-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Flow** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Flow.exe`. Keep `rusty-flow-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Flow.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Flow-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Flow/releases/latest/download/SHA256SUMS.txt) from the same release.

## The mixer

Pick **Follow Windows default** or select a specific output. Play something in
the app you want to adjust. Use **Active only** to hide idle sessions. If a
running app is missing, check whether it is playing through another device.

**One row per app, per output.** Flow groups sessions by executable. If they
have different volumes, the row shows the highest one and says **Mixed levels**.
The row is muted only when every session is muted. Moving a slider or muting
the group changes all its current sessions on that output.

**Volume and peak are different.** The slider sets the volume. **Pk** shows
the current signal peak. A quiet recording can have a low peak even at full
volume. Peak and individual channel readings depend on the device driver.

## Control one player

Open **Playback** (Ctrl+Shift+M), then select the session by its number,
title, artist, app ID and playback state. Use **Previous**, **Play** or
**Pause**, **Next** and **Stop** above the list. A player offering only a
toggle gets **Play / Pause**. Unavailable actions are disabled. Flow targets
that exact Windows session, even if two players have the same app and title.
It never sends system-wide media keys or chooses a replacement player.

This view uses Windows Global System Media Transport Controls (GSMTC, Windows
10 version 1809 or later) across all outputs, not the app groups in Mixer.
Start media in a supported player. Some browsers expose only one tab, and
some apps expose no controls. Known communications apps, possible calls and
unidentified sessions are read-only. Windows does not reliably flag calls;
check the player and title before using controls. If a session changes or a
request fails, review the list or **Refresh** and select again. Refresh,
leaving Playback and minimizing Flow clear the selection. Mixer, devices and
profiles do not depend on GSMTC.

## Devices and profiles

| Control | What changes |
| --- | --- |
| **View mix** | Shows sessions on the chosen output without rerouting sound. |
| **Make default** | Changes the Windows console and multimedia roles after confirmation. |
| **Use for calls** | Changes only the communications role after confirmation. |
| **Channels** | Adjusts individual channels when the device exposes them. |
| **Save mix** / **Apply mix** | Saves or restores the original output's level, mute setting and matching open apps. |

A profile does not launch apps, change inputs or switch devices. Connect the
original output if it appears offline. If Windows does not expose the audio
policy interface, use **Sound settings** to change defaults. Some apps keep
their original device until restarted.

## Shortcuts

| Keys | Action |
| --- | --- |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>M</kbd> | Bring back the mixer while Flow is running. |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>M</kbd> | Open Playback in Flow. |
| <kbd>Ctrl</kbd> + <kbd>Space</kbd> | Play or pause the selected session in Playback. |
| <kbd>Ctrl</kbd> + <kbd>Left</kbd> / <kbd>Right</kbd> | Previous / next on the selected session in Playback. |
| <kbd>Ctrl</kbd> + <kbd>F</kbd> | Search the application list. |
| <kbd>Ctrl</kbd> + <kbd>B</kbd> | Expand or collapse the sidebar. |

## Privacy

Flow reads levels, not recordings. It never records audio. Profiles are saved
locally in `%LOCALAPPDATA%\Rusty\Flow.WinUI\profiles.json`. Sampling pauses while the
window is minimized. Playback reads shared media metadata while that page
is open. It does not save or transmit listening history or track details.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Flow.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyFlow.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Flow.exe` in the build output. Keep `rusty-flow-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build from source

Use [stable Rust](https://rustup.rs) with rustfmt and Clippy, Visual Studio C++
desktop tools for the target CPU and the Windows SDK. Run `.\release.ps1` in
PowerShell. It checks formatting, runs tests and Clippy, and verifies
`dist\Flow-windows-<arch>.zip`. Default tests use in-memory fixtures. Live
audio integration checks are ignored by default.

The script defaults to the native architecture. Install the matching Rust
target and MSVC libraries to cross-build with `-Architecture arm64` or
`-Architecture x64`. Cross-builds compile tests without executing them.
GitHub Actions checks pull requests and `main` on both native architectures.
Passing PR merges to `main` publish a versioned GitHub Release.
[Microsoft Store packaging and submission](https://github.com/rusty-win-tools/Flow/blob/main/store/README.md)
are paused.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
