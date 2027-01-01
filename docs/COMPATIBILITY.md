# Rainmeter compatibility in 0.1.9

**Partial compatibility.** This is an independent reader and renderer, not a fully compatible host. Keep Rainmeter available for unsupported suites. No native Rainmeter DLL is packaged, launched or installed. Liquid Glass is available only on the manager.

## 0.1.9 changes

The independent renderer now handles trailing section comments, X/Y/W/H references to previously laid-out meters, image tint, masks with centered cropping, aspect-preserving image layout, basic shape outlines, numbered conditions and group visibility. Local mouse enter and leave actions can change visibility. Media values include state, elapsed time, duration and progress through the current Windows media session. Targeting a specific player, mouse-driven seeking and full WebNowPlaying behavior remain unsupported.

The local render check used installed Brew, Elegant Music Player, NebrutalismPlayer, Simple Clock and Urban Clock INIs with synthetic media data. It tests drawing, not equivalence to Rainmeter. Simple Clock weather and Brew weather still need WebParser. Urban Clock inline gradients and shadows are incomplete. Frost's local BandMeasures.inc and BandMeters.inc were both empty. The generator and its Lua meter API are unsupported. No external skin assets or test screenshots are included.

## What was exercised on Windows

Eight original INIs in the publicly distributed illustro suite by poiru were parsed from the local Rainmeter Defaults folder, converted to drawing lists and painted to the application's Direct2D composition surface. The manager workflow test reads its own drawing target back for review. The runtime smoke tests also open the Clock and System variants in independent windows. Original skins and their screenshots are excluded from the distribution. Tests do not establish pixel equivalence. The following sizes are logical units before DPI scaling.

| Skin | Size | What was observed | Missing or different behavior |
| --- | --- | --- | --- |
| Clock | 210 × 69 | Clock, day and date, background margins, inherited typography, line and relative Y | Chrono locale and Windows text shaping can differ. |
| Disk, 1 Disk | 210 × 69 | Drive label, used/total numbers and bar | External drive-opening command blocked. |
| Disk, 2 Disks | 210 × 89 | Both drive rows and bars | Requires the named drives. External command blocked. |
| System | 210 × 109 | CPU, RAM and swap rows, percentage bars | Swap uses Windows commit accounting. Task Manager link and tooltips unavailable. |
| Network | 210 × 109 | Upload and download rows and bars | IP requires WebParser. Network aggregation differs by adapter type. |
| Recycle Bin | 210 × 69 | Count and size rows | No empty-bin action or original context actions. |
| Google | 210 × 67 | Header, frame and separator | TextEdit and submit action are missing. Search is unusable. |
| Welcome | 500 × 282 | Background, instructions, links as text and multiple columns | Link execution blocked. Wrapping can differ. |

The tests also generate a temporary ZIP with an RMSKIN.ini manifest and RMSKIN footer containing the original Clock and System files and background, install it, load both variants and check for picture operations. This is a reconstructed test package, not an independently downloaded release package. Separate tests cover an unsafe path, package collisions, untrusted binary exclusion, a circular include, an invalid formula, an unknown plugin, limited Lua, conditional visibility, preset round-tripping, shader behavior and the CPU sensor byte layout.

### Brew Clock regression

Version 0.1.6 skips the near-transparent hit area used by BackgroundMode=2 with alpha 0 or 1. The native popup receives clicks without painting this rectangle. Higher alpha backgrounds are preserved. The Brew test reads the full perimeter of the Direct2D foreground at 56%, 57%, 58%, 85% and 100% opacity. This checks the source pixels before the Windows compositor and any optional glass effects.

The Windows test reads an installed Brew/Clock/Clock.ini, includes and private fonts in place. At the tested 2x skin scale on 31 December 2026 at 04:54, the scene measured 270 by 503 logical pixels. The two vertical columns read 31 DEC 2026 and THU. The time used Metropolis Medium. The test verifies strings, anchors, width, the local settings document and a transition to 03 MAY 2027 at 07:09. The test writes its own drawing target to target/brew.png. It skips if the fixture is absent. Different settings, fonts or translations can change the reference values. The test does not launch an external editor.

## Supported subset

- Literal Substitute pairs and RegExpSubstitute capture references are supported on formatted values. The Rust regex engine does not cover every PCRE pattern. Unsupported expressions emit notices. Relative coordinates use the previous unaligned origin. The AccurateText=0 path applies GDI-style horizontal bearings and character tracking. Exact vertical metrics still vary.
- A skin-level LeftMouseDoubleClickAction naming an existing local .inc or .ini file in the skin tree opens it in Notepad. Other double-click targets remain unsupported. In Brew this opens the original Variables.inc. Reload after editing.

- Discovery scans folders and variants by path. Multiple INIs can be active, including different variants in the same folder. It does not import the current Rainmeter active layout, skin-specific registry state or Rainmeter.ini coordinates. Existing files are read in place. Relative assets are constrained to the skin root. A root chosen too narrowly can break includes. Add the parent Skins directory in that case.
- Packages need RMSKIN.ini or Rainstaller.cfg and a Skins subtree. Stored and deflated entries are supported. Skins install into a new directory. No in-place upgrading, merge instructions, automatic activation, layout restore from packages or old-format plugin installer. Trailing ZIP footer compatibility was tested. Full installer metadata and footer validity are not enforced. Maximum archive size is 256 MiB with fewer than 10,000 entries, 64 MiB per extracted file and 512 MiB extracted in total. Non-skin artifacts and unknown extensions can be omitted. Never treat these limits as a security guarantee.
- The parser supports case-insensitive sections, UTF-8, BOM UTF-16, Windows-1252 fallback, variables, bounded recursive includes, #@#, #CURRENTFILE#, #CURRENTPATH#, #ROOTCONFIGPATH#, #CRLF#, primary screen size and basic section measurements. Work-area dimensions currently approximate screen dimensions. Nested dynamic section syntax, mouse variables, all built-in variables and every encoding are not covered.
- Meters include String, Image, Bar, Line, Histogram, basic RoundLine, basic rectangular and elliptical Shape. Supported parts include MeterStyle inheritance, relative r/R coordinates, text references, shadows, color, simple wrapping, Percentual, AutoScale, background slices, measure history and limited local TTF/OTF loading through a private DirectWrite collection. Animated bitmaps, arbitrary vector paths, containers, complex transforms, inline styles, full text metrics, multi-series graphs, exact tinting and pixel-level hit testing remain incomplete.
- Measures include local Time, aggregate CPU, PhysicalMemory, SwapMemory, FreeDiskSpace, NetIn, NetOut, NetTotal, Uptime, String, Calc, RecycleManager and Script subsets. The runtime also exposes monitoring providers for imported skins. It does not support full WebParser, process monitoring, the complete registry and network stack, per-core CPU utilization or every time/format/substitution option.
- Formulas support arithmetic, ** power, bitwise operators, comparisons, boolean expressions, ternary operators and common math functions. The parser bounds nesting and numeric input. Random selection, multi-stage substitution and full Rainmeter expression equivalence are unverified. Variables are reevaluated broadly. Measure UpdateDivider and per-skin Update are supported, with a 16 ms floor. A negative Update uses a long interval, not exact one-shot behavior.
- Local left-click actions support SetVariable, SetOption, MoveMeter, HideMeter, ShowMeter, ToggleMeter, Refresh, DeactivateConfig and selected media commands. Update requests invalidate the skin. Basic IfCondition, IfTrueAction, IfFalseAction and conditional meter animations work. Group visibility and hover support are partial. Full bang parsing, cross-skin targets, right-click actions, file writes and arbitrary commands are unsupported.
- Script measures run a limited Lua 5.4.8 state with Initialize, Update, SKIN:GetVariable, SKIN:GetMeasure, SKIN:Bang and SELF:GetOption subsets. Source is text only. Each state has a 4 MiB allocation budget, an instruction hook and a limited return buffer. No standard file, OS, debug or package library is opened. LuaJIT extensions, direct native bindings, general command callbacks and many Rainmeter host objects are missing. Resource limits do not provide process isolation. Use trusted skins only.
- Preview notices identify unknown measure and meter types, unrecognized options, missing files and some blocked actions. The checker does not validate every value of every recognized option. An empty notice list does not certify parity.

## Native plugin investigation

The modern interface stores a plugin data pointer per instance and passes a host context through Initialize and Reload, with Update, GetString, ExecuteBang and Finalize on that data. Older plugins use the module handle, INI path, measure name and numeric ID, with a distinct Update or Update2 convention. Library/Export.cpp and Exports.def expose host functions for string and formula reads, variable expansion, path resolution, RmExecute, RmGet, logging, section lookup and PluginBridge. Plugins can import these by name from Rainmeter.dll. ABI width, callback lifetime, string ownership, process globals and third-party runtimes all matter. A generic LoadLibrary call cannot supply those contracts.

This build uses native adapters for common NowPlaying and WebNowPlaying title, artist and cover requests via Windows media sessions, peak AudioLevel, PowerPlugin battery percentage and CoreTemp temperature reads. They do not execute plugin DLL code. A WebNowPlaying browser extension or a specific target player is not emulated. Unsupported names such as RunCommand produce notices. A future host needs separate x86 and x64 processes, narrowly scoped host calls, explicit trust and crash containment before supporting arbitrary native modules.

## Remaining release gates

1. Validate real distributed .rmskin archives of different generations. Compare pixels, action behavior, script lifecycle and timing to controlled Rainmeter reference outputs across more suites.
2. Finish advanced meters, scripting, keyboard input, animations, plugin interface coverage, command permissions and option reporting.
3. Validate a normal interactive desktop with capture allowed. Test the live glass appearance, DPI transitions, click-through across processes, Explorer restart, true wallpaper-layer placement, sleep/wake, hardware removal and prolonged resource use. The native order test uses a stand-in background window. Wallpaper Engine and Frame Rust have not been tested end to end.
4. Test weather networking, varied media sessions, battery hardware and a live Core Temp provider. Expand UI keyboard accessibility and editor controls. The editor offers visual overrides, not a full scene designer. Existing INIs are advanced-editable.
5. The manager saves preferences under the current Windows user. If a settings file or an active skin cannot be loaded during startup, automatic overwriting is inhibited. Export the working settings or restore the missing files before relying on subsequent startup changes.

## SquarePlayer 3.4

The Windows test reads five installed INIs (S1 through S5) and their assets. It uses synthetic media metadata, fallback artwork and spectrum data. It checks control regions, play and pause icons, cover placement and visualizer counts. It skips when the skin directory is absent. Live player commands and loopback audio need a separate interactive test.

A dedicated adapter uses the current Windows media session for artwork, labels, progress, previous, next, play/pause, shuffle and repeat. Players may omit timeline updates or decline commands. S1 shows controls on hover. S2 through S5 analyze the default playback device locally with WASAPI and a 2048-sample FFT. The visualizer can include other applications and stays flat if capture is unavailable. Frequency response differs from AudioLevel. The tinted background approximates the original backdrop. The FrostedGlass DLL is never loaded. Arbitrary edits to meter names, actions or scripts may require changes to the adapter.
