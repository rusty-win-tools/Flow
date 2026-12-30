<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Flow mixer illustration with separate music, call and browser levels on headphones"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Flow</h1>
<p align="center">Turn down the music, keep the call clear and save that mix for tomorrow.</p>
<p align="center"><a href="https://github.com/rusty-win-tools/Flow/releases/latest">Windows downloads</a> &middot; <a href="#the-mixer">Mixer</a> &middot; <a href="#shortcuts">Shortcuts</a> &middot; <a href="#build-from-source">Build</a></p>

Flow is a native Rust volume mixer for Windows 10 and 11. It uses Windows
Core Audio to show the apps playing on each output. You can inspect a device
without making it the system default. **Playback** controls individual media
sessions independently of volume and device settings.

## Get Flow

Sign in with repository access and download the portable ZIP for
[Intel or AMD (x64)](https://github.com/rusty-win-tools/Flow/releases/latest/download/Flow-windows-x64.zip)
or [Windows on Arm (ARM64)](https://github.com/rusty-win-tools/Flow/releases/latest/download/Flow-windows-arm64.zip).
Extract it and open `Flow.exe`. The [latest release](https://github.com/rusty-win-tools/Flow/releases/latest)
also includes standalone executables and `SHA256SUMS.txt`.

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
locally in `%LOCALAPPDATA%\Flow\profiles.json`. Sampling pauses while the
window is minimized. Playback reads shared media metadata while that page
is open. It does not save or transmit listening history or track details.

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
Passing `main` builds publish a versioned GitHub Release.
[Microsoft Store packaging and submission](https://github.com/rusty-win-tools/Flow/blob/main/store/README.md)
use the same verified binaries.
