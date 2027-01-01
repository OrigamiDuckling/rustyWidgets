# Implementation and source review

## Upstream review

The project uses the behavior of [Rainmeter](https://github.com/rainmeter/rainmeter) as a compatibility target. The following files were inspected directly through the GitHub connector. Paths are relative to the upstream repository. The GPL v2 Rainmeter application, plugins, installers and skins are not bundled. The Rust implementation uses its own control flow and data structures. Tests use the locally installed public skins in place.

| Upstream source | Finding | Implementation decision |
| --- | --- | --- |
| Library/Rainmeter.cpp, SkinRegistry.cpp | Initialization, config lookup, instance checks and the Windows message pump share process state. Configs can have multiple variants. | Own the event queue in Rust and track instances by INI path. Discover variants independently. Do not inherit Rainmeter startup or modify its settings. |
| Library/Skin.cpp, Meter.cpp, MeterImage.cpp, MeterBar.cpp, MeterLine.cpp, MeterRoundLine.cpp, MeterString.cpp | A skin owns its window, update cycle, positioning, canvas and ordered meters. Binding and style lookup affect dimensions and hit rectangles. | Use one popup per widget and a retained drawing list. Use a lazy shared D3D device for GPU surfaces and skip unchanged foreground presentations. Preserve section order and apply style values before local overrides. |
| Library/ConfigParser.cpp, MeasureCalc.cpp, Common/MathParser.cpp | Includes, section variables, substitutions and expression evaluation interact. Numeric grammar includes powers, bitwise operations and conditionals. | Apply include and expansion limits. Keep case-insensitive lookup and a bounded precedence parser with no general code evaluator. |
| Library/CommandHandler.cpp, IfActions.cpp | Bracketed bangs may manipulate state and run commands or affect other configs. | Allow a local subset. No shell dispatch from INIs. Commands affecting arbitrary files and other processes need a trust model. |
| Library/Measure.cpp, MeasureCPU.cpp, MeasurePhysicalMemory.cpp, MeasureVirtualMemory.cpp, MeasureDiskSpace.cpp, MeasureNet.cpp, MeasureTime.cpp, MeasureUptime.cpp, MeasureCoreTemp.cpp, CoreTemp/SharedMem.h | Measures have shared sources, independent divisors, numeric and formatted results. Core Temp uses a packed shared memory contract. | Share sampled data through a bounded queue. Retain measurement state per instance. Use Windows API providers, direct local drive queries and read-only optional sensor access. |
| Library/MeasurePlugin.cpp, Export.cpp, Exports.def | The host selects two distinct plugin APIs. Plugins often import host functions and expect stable skin and measure handles. | Use direct Rust equivalents for specific inputs. Do not load unknown DLLs into the process. See the compatibility report. |
| Library/MeasureScript.cpp, LuaScript.cpp, LuaBindingSkin.cpp | Rainmeter's LuaJIT environment provides lifecycle hooks and rich host objects. | Statically link a limited official Lua 5.4.8 runtime, with a separate state per script measure and a small adapter. This is a different Lua version and API surface. |
| Library/SkinInstaller.cpp, DialogInstall.cpp | The installer distinguishes legacy and current manifests, handles a footer, and can manage plugins, themes and layouts. | Extract a validated subset in a new staging folder and rename on success. Never install machines' fonts, execute plugins or replace a prior library. |

## Composition

The [rustyfiles](https://github.com/gelenmedya/rustyfiles) repository publishes rf-glass as a self-contained MIT crate. The complete module including its build script and tests is under crates/rf-glass. The workspace supplies its Windows and crossbeam dependencies. The GPUI fork pinned upstream was unavailable in the local offline Cargo cache. The foreground is implemented directly with Direct2D, DirectWrite and WIC. No browser, acrylic replacement or CSS layer is present.

- glass.hlsl implements crop, downsample and optical passes, refraction, dispersion, edge light and lenses. build.rs in the crate precompiles the shader programs.
- gpu.rs owns the D3D drawing and blur pyramid. engine.rs schedules capture, per-window work, monitor selection and resource management.
- lib.rs exposes attach, detach, capture state, luma, appearance and lens APIs. The manager uses the same behind-window DirectComposition target as rustyfiles. The Rust foreground uses the upper target on that HWND.
- spring.rs supplies the independent leading and trailing edges of the real selection lenses. The sidebar width uses a separate damped oscillator. theme.rs, glass.rs, motion.rs and tokens.rs in rf-ui informed the foreground typography, selection and fallback decisions. Hover color and window resizing do not reproduce the entire GPUI motion system.
- Window capture uses the engine's session or affinity mode. Capture remains local. The foreground stays opaque on startup and failure. This does not prove live refraction works in the current Windows security context.

## Ownership and performance

| Module | Responsibility |
| --- | --- |
| src/main.rs, app.rs | Process lifetime, UI orchestration, bounded test mode, editor, input routing, scene comparison, scheduling and saved state. |
| src/native.rs | Window classes, HWND lifetime, DPI, monitor enumeration, tray, file dialogs, drag-and-drop and event queue. Native callbacks enqueue messages to avoid re-entrant mutable borrows. |
| src/library.rs, formula.rs, runtime.rs | INI discovery and packages, expression grammar, measures, scripts, visual primitives, hit regions, compatibility notices and update history. |
| src/graphics.rs, ui.rs | Device and per-window surfaces, image and font caches, private DirectWrite font collections, manager scene and clipping. The preview uses the same meter renderer. |
| src/monitor.rs, providers.rs | Win32 time and memory, IP Helper, PDH, media sessions, peak audio, NVML and optional Core Temp memory. WinHTTP runs separately for the configured weather location. |
| src/script.rs, script.c | VM ownership and C boundary. Lua protected calls keep Lua errors in C. The Rust side passes length-delimited input and a fixed output buffer. |
| src/settings.rs | User-local native skins, layout configuration, startup option and atomic replacement of settings. |

The manager blocks on Windows messages with a timeout to the next deadline. A widget with an identical scene skips the foreground swap. A hidden or individually fully covered window can defer rendering. Coverage is a conservative rectangle check against a single eligible window, not a proof of pixel occlusion. Costs remain for polling, expression expansion, drawing-list allocation, image decoding, directory discovery and layout work. Package installation and some disk access are still synchronous. Audio uses peak samples, not FFT bins.

Unsafe Rust is concentrated at the Windows COM, Win32, NVML and Lua boundaries. The application owns the foreground COM objects on the UI thread, not in the monitoring worker. The vendored glass engine retains its own worker. Destruction detaches each glass instance and releases the foreground target before destroying the HWND. Dependencies are pinned by Cargo.lock. Third-party notices and vendored source licenses are included.

## Desktop stacking and text compatibility in 0.1.1

The manager remains an ordinary application window. Each widget starts as a nonactivating popup. Its procedure prevents mouse activation and incidental z-order changes. The desktop module locates Explorer's desktop view in WorkerW or Progman and positions the widget group immediately above the host, after normal application windows. It checks on first presentation and once a second with active widgets. It moves only our windows and skips redundant positioning. When the shell is unavailable, the fallback is the bottom of the window list. There can be a short delay while Explorer changes its window hierarchy.

This accounts for both shell hierarchies described in [Frame Rust's desktop host](https://github.com/aliumutidiz/frame-rust/blob/ddb95334365cadfbd97b0661a19d1704de4434f7/crates/desktop-host/src/embed.rs). The approach assumes the wallpaper is embedded in the shell. A separate wallpaper overlay above Explorer may cover a widget. The Windows test checks a real application HWND, two widget HWNDs and a simulated wallpaper HWND, including a forced reorder. It does not install or control a wallpaper application.

The text implementation follows the behavior reviewed in Rainmeter's Common/Gfx/Canvas_Win.cpp and TextFormat_Win.cpp. Measurement and painting share DirectWrite family resolution and legacy tracking. A per-measure substitution cache avoids recompiling unchanged rules each frame. The runtime samples one timestamp per skin update.

## 0.1.9 rendering lifetime

Only the manager attaches rf-glass. A selected active skin shares its existing scene with the preview. The UI thread caches private font collections by file list and modification time with weak references. Each skin caches up to 64 text measurements. Measure references resolve individually. Hidden manager surfaces and previews are released. With no visible windows or active widgets the graphics device is released as well.

At widget creation an update interval of at least 250 ms selects a software Direct2D DC render target backed by a top-down premultiplied BGRA DIB. UpdateLayeredWindow publishes only changed frames. Faster widgets keep the composition path. Both consume the same drawing commands. With only layered widgets the manager can drop its D3D device when minimized or closed. A new refresh setting takes effect immediately, while changing rendering paths requires reopening the skin. Pixel coverage and hit testing may differ between these paths.

## Manager changes in 0.1.9.1

Windows handles maximize and restore. The manager keeps its composition visual connected while resizing the swap chain. DWM cloaking delays the initial reveal during glass startup for up to 850 ms. The foreground palette and glass tint follow the saved light setting independently of desktop luminance.

The layout preview uses current monitor bounds and saved placements. It prepares one skin per step, reusing active scenes when possible. The preview holds at most 100 scenes and releases them on page exit or manager suspension. Restoring a preset is a separate action.

## Manager resizing in 0.1.9.2.1

Manager zoom updates logical coordinates, hit testing and rendering without calling SetWindowPos. The slider tracks the initial physical pixel range during a drag. Short viewports use a compact library and scrolling for longer pages.

During DispatchMessage the UI thread parks its boxed manager in a thread-local RefCell. Within the native sizing loop, WM_SIZE can then borrow the manager to reflow and present the foreground using cached scenes. Reentrant resize notifications fall back to the event queue. WM_EXITSIZEMOVE queues a final refresh. The Windows test verifies intermediate presentations before the sizing loop exits.

The UI and Windows version strings use 0.1.9.2.1. The fixed Windows version fields support four components and retain 0.1.9.2.
