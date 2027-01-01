# rustyWidgets 0.1.9.2.1

Native Windows x64 preview. It runs without a Rainmeter process. Keep your existing Rainmeter setup until you have checked your skins. See [Compatibility](docs/COMPATIBILITY.md) for missing features.

## Upgrading from 0.1.0 through 0.1.9

Choose **Exit** in the old manager or tray before opening the new executable. The app reads your previous library, layout and appearance settings. The skin INI now controls text, font, color and spacing.

The manager opens centered at 1280 × 720 physical pixels, limited by the available work area. Resize from any edge or corner. Double-click the title bar or click the middle window button to maximize or restore. Under **Appearance > Edge radius**, choose 0 to 28 logical pixels. Appearance > Outline controls the contrast of a two-pixel edge based on the window color in both themes. The default is 18%. Set it to 0% to hide it. Maximized windows have square corners. Reset glass restores 8 px edge radius, 45% frost, 70% tint, 70% refraction, 62% saturation and 10% surface opacity. Imported skins keep their own shapes.

## Run

Double-click **rustyWidgets.exe**. No installer, external Lua runtime, administrator rights or browser engine is required on the tested Windows 11 PC. The build is unsigned. The manager starts in English.

1. Choose **Library**. The app scans the Windows Documents folder under `Rainmeter\Skins` and stores a separate library in `%LOCALAPPDATA%\rustyWidgets`. It never rewrites an existing Rainmeter installation during discovery.
2. Use **Add folder** to point to a different Skins directory. Use **Import skin** or drop a local folder, INI or RMSKIN on the manager. Packages are extracted under `Packages` without executing bundled binaries. Choose an INI variant after import. Only open skins and settings you trust.
3. Select a row to preview it. Click **+** or **Add to desktop**. The checkmark removes that instance from the desktop and keeps its files. Review notices under the settings panel before relying on imported content.
4. Drag a widget to position it. Use the mouse wheel to scale it. The widget stays within the work area of the display under the pointer. Oversized skins scale down to fit. Right-click a widget to open its settings. Turn off click-through from **On desktop** when you need mouse input again. Widgets stay on the desktop below application windows. Older layer preferences are ignored when loading saved layouts. Lock prevents moving or wheel-resizing.
5. Scale, opacity, lock, click-through and refresh settings apply directly. For advanced changes choose **Edit INI**, save in Notepad, then **Reload** or F5. This command opens the actual file, including for a linked Rainmeter skin. Back it up first.
6. **Layouts** saves up to seven named arrangements. Select a name to preview the saved positions across your current monitors, then choose **Restore** to apply them. The preview is static. Unavailable skins and inactive script skins may be omitted. Saving the same name replaces that preset. Choose **Delete** and confirm to remove only the selected layout. Running widgets stay in place. JSON export includes local paths, preferences and weather coordinates, not skin files. Import uses local paths, clears the weather location, and backs up the previous settings if present.
7. **Appearance** controls the glass look, theme and per-user Windows startup. Liquid Glass applies only to the manager. Older widget glass settings are ignored. The manager displays the real engine state. When capture fails, the foreground uses a solid color. The DXGI capture mode may exclude glass windows from screenshots or streaming.
8. With a tray icon, closing the manager keeps desktop widgets running. Reopen from the icon or launch again. Choose **Exit** to stop. If Windows rejects the icon, close exits.

The manager releases its preview and drawing surface when hidden or minimized. Launching with --tray defers manager graphics until first use. Skins opening at intervals of 250 ms or longer use Direct2D software rendering in layered windows. Faster skins and the manager use GPU composition. The choice is made when the widget opens.

## Manager size

Use **Appearance > UI size** or press **Ctrl + Plus** and **Ctrl + Minus** while the manager has focus. Both the main keyboard and the numeric keypad work. The setting is saved in 10% steps from 100% to 150%. The slider updates the manager while dragging. Dragging a window edge also redraws the contents immediately. Zoom leaves the window size and position unchanged. Scroll with the mouse wheel to reach settings in short windows. Very small windows limit the effective zoom to keep controls accessible. Desktop skins keep their own scale.

## Themes and skins

Choose **Light** or **Dark** in **Appearance** independently of Liquid Glass. New profiles use Dark with Liquid Glass enabled. Desktop brightness never changes the theme. When possible, Windows keeps the manager hidden until the first glass frame arrives. The startup wait ends after 850 ms or on capture failure.

Turn **Appearance > Liquid Glass** off for a solid manager with desktop capture disabled. Switching back to **Liquid Glass** restores the manager settings. **Edge radius** remains available in either mode and applies to the restored manager. The version appears at the bottom of Appearance.

Open **Skin sites** to browse [Rainmeter Discover](https://www.rainmeter.net/discover/), the [DeviantArt gallery](https://www.deviantart.com/rainmeter/gallery), [Rainmeter Forums](https://forum.rainmeter.net/viewforum.php?f=27) or [r/Rainmeter](https://www.reddit.com/r/Rainmeter/). Open Site passes a fixed HTTPS address to the default Windows browser. Downloads and imports remain manual. Community uploads are not verified individually.

The manager no longer writes or scans the old Native folder. Old generated placements are retired from active and saved layouts. Files on disk are left alone. Library contains imported packages, added folders and the Rainmeter library. The Library and On desktop lists scroll smoothly. Monitoring measures remain available to imported skins.

- Graphics and VRAM use Windows performance counters and optional NVIDIA NVML. Temperature uses Core Temp's optional shared memory for CPU readings and NVIDIA NVML for GPU readings. These providers are not installed by rustyWidgets. Missing readings can show a dash. Battery requires a battery.
- Audio displays recent peak amplitude at the default output. Now playing uses the current Windows media session. Player support, titles, cover art and available commands depend on that session. Album artwork is cached locally. SquarePlayer 3.4 S2–S5 use local playback loopback to visualize the default audio output, including other apps. Samples are processed in memory and discarded.
- Imported skin shell commands stay blocked.
- Weather uses [Open-Meteo](https://open-meteo.com/) with attribution under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Enter latitude and longitude separated by a comma, then Enter. Previewing or activating Weather with configured coordinates sends them to api.open-meteo.com over HTTPS. Refresh is every 15 minutes. No automatic location detection.

## Build and verification

Windows 11 x64, stable Rust MSVC (tested with 1.101.0), Visual Studio C++ Build Tools, MSVC x64 compiler and Windows SDK with rc.exe are needed to build. Use a short local checkout path. From the project root in PowerShell run

```powershell
cargo test --locked --release -p rustyWidgets
cargo test --locked --release -p rf-glass --lib
cargo clippy --locked --release --no-deps --all-targets -- -D warnings
.\scripts\release.ps1
.\scripts\bench.ps1 -Seconds 15
```

The portable binary is written to `dist\rustyWidgets.exe`. The release script links the MSVC runtime statically. A plain Cargo build may depend on the Visual C++ runtime. Cargo fetches dependencies named in Cargo.lock. With the dependency cache populated, set `$env:CARGO_NET_OFFLINE='true'` first. The rf-glass and Lua sources are included. The icon is generated at build time.

Some integration tests use public illustro files if present under the standard Rainmeter program folder. They do not launch Rainmeter. The graphics test requires an interactive Windows graphics session. The benchmark opens temporary widget windows and writes data to temporary directories. Do not compare the short runs to a long-duration battery test.

See [Architecture](docs/ARCHITECTURE.md), [Compatibility](docs/COMPATIBILITY.md), [Measurements](docs/PERFORMANCE.md), [Plan](PLAN.md) and [Third-party notices](THIRD_PARTY.txt). The licenses are also embedded under **Appearance → Licenses**.
