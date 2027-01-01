#![windows_subsystem = "windows"]
mod app;
mod desktop;
mod formula;
mod graphics;
mod layout;
mod library;
mod monitor;
mod native;
mod player;
mod providers;
mod runtime;
mod script;
mod settings;
mod sites;
mod spectrum;
mod substitution;
#[cfg(test)]
mod tests;
mod ui;
fn main() {
    let args = std::env::args().collect::<Vec<_>>();
    let test = args.get(1).is_some_and(|s| s == "--probe");
    let mode = args
        .get(if test { 2 } else { 1 })
        .map_or("", String::as_str);
    let dir = if test {
        std::env::temp_dir().join(format!("rw-probe-{}", std::process::id()))
    } else {
        settings::home()
    };
    let task = || -> anyhow::Result<()> {
        native::init()?;
        if !test && native::existing() {
            return Ok(());
        }
        let app = app::App::new(
            dir.clone(),
            test,
            matches!(mode, "idle" | "active" | "multi" | "--tray"),
        )?;
        Box::new(app).run(
            mode,
            if test {
                args.get(3)
                    .and_then(|n| n.parse::<u64>().ok())
                    .unwrap_or(8)
                    .clamp(2, 180)
            } else {
                0
            },
        )
    };
    if let Err(e) = task() {
        let _ = std::fs::write(dir.join("error.txt"), format!("{e:#}"));
        if !test {
            unsafe {
                use windows::{Win32::UI::WindowsAndMessaging::*, core::*};
                MessageBoxW(
                    None,
                    &HSTRING::from(format!("{e:#}")),
                    w!("rustyWidgets"),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
    }
}
