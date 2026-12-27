# Flow

Open `Flow.exe` on Windows 10/11 x64. **Ctrl+Alt+M** brings back the mixer, **Ctrl+F** searches apps, **Ctrl+B** toggles the rail. Choose **Follow Windows default** or inspect an output without changing system routing.

The mixer uses Windows Core Audio. It groups sessions for the same executable on each output. When levels differ, Flow shows the highest volume, marks the group mixed, and shows muted only if every session is muted. A change targets all current sessions in that group. Pk is a live signal peak, not the volume setting. Support for peak and channel readings depends on the driver. No audio is recorded.

**Outputs** and **Inputs** provide device volume, mute and supported channel controls. **Make default** switches Windows console and media roles. **Use for calls** changes only communications. Changes require confirmation. If Windows does not expose the audio policy interface, use **Sound settings** instead. Some apps hold a device open until restarted.

**Save mix** stores the selected output's volume, mute and current app levels locally in `%LOCALAPPDATA%\Flow\profiles.json`. Applying a profile targets that same device and matching open apps. It does not start apps, switch devices or change inputs. The audio worker pauses sampling while minimized.

Build with stable Rust MSVC x64, Visual Studio C++ Build Tools and a Windows SDK. From this directory, `.\release.ps1` checks formatting, tests, lints, builds and verifies `dist\Flow-windows-x64.zip`. The native tests query audio without altering the current configuration.
