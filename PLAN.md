# rustyWidgets implementation plan
1. Inspect upstream code and licenses. Map Rainmeter sections, lifecycle, package boundaries, bangs, plugins and Lua. Preserve existing library paths read-only.
2. Build a bounded native loader, package installer, data sources and per-skin runtime. Test on public illustro skins and malformed inputs before implementing the manager.
3. Render independent desktop windows using Windows composition. Integrate the complete MIT rf-glass behind a transparent foreground. Verify capture state and avoid simulating missing effects. Use Direct2D if the pinned GPUI fork is unavailable.
4. Add a searchable manager with live preview, editor, independent controls, layout persistence, tray and built-ins. Expand measured coverage with scripts and plugin adapters.
5. Exercise the release build on Windows. Measure process cost and rendering, document unsupported features, assemble portable release and source.
6. Gate everyday replacement status on visual parity, interactive skins, trusted plugin compatibility, multi-display verification and long-running resource tests.
