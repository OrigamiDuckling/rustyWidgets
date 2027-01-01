use crate::{graphics::*, library::*, monitor::*, native::*, runtime::*, settings::*, ui::*};
use Cmd::*;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::{
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
    core::HSTRING,
};
struct Widget {
    win: Window,
    skin: Skin,
    scene: Scene,
    style: Style,
    next: Instant,
    shown: bool,
    pointer: Option<[f32; 2]>,
}
impl Widget {
    fn create(p: &Placement) -> Result<Self> {
        let skin = Skin::open(p.item.clone())?;
        let interval = if p.style.rate == 0 {
            skin.rate
        } else {
            p.style.rate
        };
        let mut win = Window::create_surface(false, p.pos, interval >= 250)?;
        win.style(&p.style);
        Ok(Self {
            win,
            skin,
            scene: Scene::default(),
            style: p.style.clone(),
            next: Instant::now(),
            shown: false,
            pointer: None,
        })
    }
    fn placement(&self) -> Placement {
        Placement {
            item: self.skin.item.clone(),
            style: self.style.clone(),
            pos: pos(self.win.h),
        }
    }
    fn hover(&mut self, point: Option<[f32; 2]>) {
        let old = self.pointer;
        if old.is_none() && point.is_some() {
            track_leave(self.win.h);
        }
        self.pointer = point;
        for (r, over, leave) in &self.scene.hover {
            let hit = |pos: Option<[f32; 2]>| pos.is_some_and(|[x, y]| inside(*r, x, y));
            if hit(old) == hit(point) {
                continue;
            }
            let action = if hit(point) { over } else { leave };
            if !action.is_empty() {
                self.skin.bang(action);
                self.next = Instant::now();
            }
        }
    }
    fn draw(&mut self, graphics: &Graphics, data: &Data) -> Result<bool> {
        let now = Instant::now();
        if now < self.next {
            return Ok(false);
        }
        let rate = if self.style.rate == 0 {
            self.skin.rate
        } else {
            self.style.rate
        };
        self.next = now + Duration::from_millis(rate.max(16));
        if self.shown && !self.skin.dirty && self.win.covered() {
            self.next = now + Duration::from_millis(750);
            return Ok(false);
        }
        let force = self.skin.dirty;
        if let Some(player) = &mut self.skin.player {
            let origin = pos(self.win.h);
            let mouse = cursor();
            player.pointer = Some([
                (mouse[0] - origin[0]) as f32 / self.win.scale,
                (mouse[1] - origin[1]) as f32 / self.win.scale,
            ]);
        }
        let scene = self.skin.render(data, &self.style);
        if !force && self.scene == scene {
            return Ok(false);
        }
        self.win.fit(graphics, scene.size, self.style.zoom, false)?;
        let surf = self.win.surf.as_mut().context("No widget surface")?;
        surf.start();
        let draw = surf.paint(&scene.ops, self.win.scale, 0., 0., self.style.opacity);
        surf.finish()?;
        self.scene = scene;
        if !self.shown {
            self.win.show(true, false);
            self.shown = true
        }
        draw?;
        Ok(true)
    }
}
struct Demo {
    skin: Skin,
    next: Instant,
    scene: Scene,
}
struct Drag {
    h: HWND,
    origin: [i32; 2],
    mouse: [i32; 2],
    start: [f32; 2],
    moved: bool,
}
pub struct App {
    win: Window,
    g: Option<Graphics>,
    suspended: bool,
    opening: Option<Instant>,
    layout: crate::layout::Preview,
    ui: Ui,
    items: Vec<Item>,
    sel: usize,
    demo: Option<Demo>,
    widgets: Vec<Widget>,
    s: Settings,
    dir: PathBuf,

    monitor: Monitor,
    drag: Option<Drag>,
    slide: Option<(Rect, usize)>,
    quit: bool,
    save_due: Option<Instant>,
    stack_due: Instant,
    poll: Instant,
    weather: Instant,
    metrics: [u64; 3],
    has_tray: bool,
    read_only: bool,
}
impl App {
    pub fn new(dir: PathBuf, testing: bool, background: bool) -> Result<Self> {
        fs::create_dir_all(&dir)?;
        let file = dir.join("settings.json");
        let mut status = String::new();
        let mut read_only = false;
        let mut s = if file.exists() && !testing {
            Settings::load(&file).unwrap_or_else(|e| {
                status = format!("Settings preserved · {e}");
                read_only = true;
                Settings::default()
            })
        } else {
            Settings::default()
        };
        if !background && s.liquid {
            rf_glass::warm();
        }
        s.retire_generated(&dir);
        let mut items = if testing {
            scan(Path::new(r"C:\Program Files\Rainmeter\Defaults\Skins"))
        } else {
            s.list(&dir)
        };
        let mut widgets = vec![];
        for p in &s.active {
            if !items.iter().any(|i| i.path == p.item.path) && p.item.path.is_file() {
                items.push(p.item.clone())
            }
            match Widget::create(p) {
                Ok(w) => widgets.push(w),
                Err(e) => {
                    status = format!("{} · {e}", p.item.name);
                    read_only = true;
                }
            }
        }
        s.active = widgets.iter().map(Widget::placement).collect();
        let mut ui = Ui::new(&s);
        ui.status = status;
        let win = Window::create(true, [0, 0])?;
        let has_tray = !testing && tray(win.h, true).is_ok();
        let suspended = background && (testing || has_tray);
        let sel = items.iter().position(|i| i.name == "Clock").unwrap_or(0);
        let monitor = Monitor::start(dir.clone());
        let now = Instant::now();
        let mut app = Self {
            win,
            g: None,
            suspended,
            opening: None,
            layout: Default::default(),
            ui,
            items,
            sel,
            demo: None,
            widgets,
            s,
            dir,

            monitor,
            drag: None,
            slide: None,
            quit: false,
            save_due: None,
            stack_due: now,
            poll: now,
            weather: now,
            metrics: [0; 3],
            has_tray,
            read_only,
        };
        if !suspended {
            app.resume_manager()?;
        }
        app.look();
        Ok(app)
    }
    fn resume_manager(&mut self) -> Result<()> {
        self.win.fit(
            Graphics::ensure(&mut self.g)?,
            SIZE,
            self.s.ui_size as f32 / 100.,
            true,
        )?;
        self.suspended = false;
        if self.ui.page == 2 {
            self.inspect(self.ui.selected_layout);
        }
        if self.demo.is_none()
            && let Err(e) = self.select(self.sel)
        {
            self.ui.status = format!("Preview unavailable - {e}");
        }
        self.ui.refresh = true;
        Ok(())
    }
    fn show_manager(&mut self) -> Result<()> {
        if self.suspended {
            if self.s.liquid {
                rf_glass::warm();
            }
            self.resume_manager()?;
            self.look();
        }
        if self.s.liquid && !self.win.visible() && self.win.cloak(true) {
            self.opening = Some(Instant::now() + Duration::from_millis(850));
        }
        self.win.show(true, true);
        self.ui.refresh = true;
        Ok(())
    }
    fn reveal(&mut self) {
        if self.opening.take().is_some() {
            self.win.cloak(false);
        }
    }
    fn suspend_manager(&mut self) {
        self.reveal();
        self.suspended = true;
        self.layout = Default::default();
        self.win.effect(false, true, WINDOW_RADIUS, 1.);
        self.win.surf = None;
        self.demo = None;
        self.ui.ops = Vec::new();
        self.ui.hits = Vec::new();
        self.ui.hover = None;
        self.ui.preview = None;
        if self.widgets.iter().all(|w| w.win.layered) {
            self.g = None;
        } else if let Some(g) = &self.g {
            g.trim();
        }
    }
    fn look(&mut self) {
        let [frost, tint, refraction, saturation] = self.s.glass;
        rf_glass::set_look(rf_glass::LookParams {
            frost,
            tint,
            refraction,
            saturation,
        });
        self.win.outline = Some(self.s.outline);
        self.win.effect(
            self.s.liquid && !self.suspended,
            !self.s.light,
            self.win.radius(self.s.corner_radius),
            1.,
        );
        self.ui.refresh = true
    }
    fn select(&mut self, id: usize) -> Result<()> {
        if let Some(surf) = &mut self.win.surf {
            surf.discard_preview();
        }
        self.sel = id;
        self.demo = None;
        self.ui.refresh = true;
        self.ui.field = "";
        if let Some(it) = self.items.get(id)
            && !self.widgets.iter().any(|w| w.skin.item.path == it.path)
        {
            let skin = Skin::open(it.clone())?;
            self.demo = Some(Demo {
                skin,
                next: Instant::now(),
                scene: Scene::default(),
            });
        }
        Ok(())
    }
    fn selected_widget(&self) -> Option<usize> {
        let path = &self.items.get(self.sel)?.path;
        self.widgets.iter().position(|w| w.skin.item.path == *path)
    }
    fn visible_style(&self) -> Style {
        self.items
            .get(self.sel)
            .and_then(|i| self.s.saved.get(&i.path))
            .cloned()
            .unwrap_or_default()
    }
    fn update_style(&mut self, style: Style) {
        if let Some(i) = self.items.get(self.sel) {
            self.s.saved.insert(i.path.clone(), style.clone());
            if let Some(w) = self.widgets.iter_mut().find(|w| w.skin.item.path == i.path) {
                w.win.style(&style);
                w.style = style;
                w.skin.dirty = true;
                w.next = Instant::now();
            }
            if let Some(d) = &mut self.demo {
                d.next = Instant::now();
                d.skin.dirty = true;
            }
            self.changed()
        }
    }
    fn changed(&mut self) {
        self.s.active = self.widgets.iter().map(Widget::placement).collect();
        self.save_due = Some(Instant::now() + Duration::from_millis(400));
        self.ui.refresh = true;
    }
    fn save(&mut self) -> Result<()> {
        self.save_due = None;
        if !self.read_only {
            self.s.save(&self.dir.join("settings.json"))?
        }
        Ok(())
    }
    fn toggle(&mut self, n: usize) -> Result<()> {
        let item = self.items.get(n).context("Select a skin")?.clone();
        if let Some(j) = self
            .widgets
            .iter()
            .position(|w| w.skin.item.path == item.path)
        {
            self.widgets.remove(j);
            if n == self.sel && !self.suspended {
                self.select(n)?;
            }
        } else {
            ensure!(self.widgets.len() < 100, "Widget limit");
            let idx = self.widgets.len() as i32;
            let [sw, sh] = desktop();
            let p = Placement {
                style: self.s.saved.get(&item.path).cloned().unwrap_or_default(),
                item,
                pos: [
                    (sw - 320 - (idx / ((sh - 80) / 130).max(1)) * 300).max(10),
                    30 + idx % ((sh - 80) / 130).max(1) * 130,
                ],
            };
            let mut w = Widget::create(&p)?;
            let d = self.monitor.data.lock().unwrap().clone();
            w.draw(Graphics::ensure(&mut self.g)?, &d)?;
            if w.scene.ops.is_empty() {
                anyhow::bail!(
                    "{}",
                    w.skin
                        .notes
                        .first()
                        .map_or("No supported visible meters", String::as_str)
                );
            }
            if self.sel == n {
                self.demo = None;
            }
            self.widgets.push(w);
            self.poll = Instant::now();
        }
        self.changed();
        Ok(())
    }
    fn restore(&mut self, layout: Vec<Placement>) -> Result<()> {
        let mut list = vec![];
        ensure!(layout.len() <= 100, "Layout too large");
        for p in &layout {
            let w = Widget::create(p)?;
            list.push(w)
        }
        for p in &layout {
            self.s.saved.insert(p.item.path.clone(), p.style.clone());
            if !self.items.iter().any(|i| i.path == p.item.path) {
                self.items.push(p.item.clone())
            }
        }
        self.widgets = list;
        if !self.suspended {
            self.select(self.sel)?;
        }
        self.changed();
        Ok(())
    }
    fn import(&mut self, p: &Path) -> Result<()> {
        let ext = p
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        let first = if p.is_dir() {
            let found = scan(p);
            ensure!(!found.is_empty(), "No INI files here");
            if !self.s.roots.contains(&p.to_path_buf()) {
                self.s.roots.push(p.to_owned())
            }
            found[0].clone()
        } else if ext == "rmskin" {
            let (folder, n) = install(p, &self.dir.join("Packages"))?;
            self.ui.status = format!("Installed · {n} excluded files");
            scan(&folder)
                .into_iter()
                .next()
                .context("No loadable skins")?
        } else {
            ensure!(ext == "ini", "Choose a .rmskin, .ini or skin folder");
            let dir = p.parent().context("No directory")?;
            let root = dir
                .ancestors()
                .take(6)
                .find(|a| a.join("@Resources").is_dir())
                .unwrap_or(dir);
            let mut it = Item::file(p, dir);
            it.root = root.into();
            Ini::parse(&it)?;
            if !self.s.roots.contains(&root.to_owned()) {
                self.s.roots.push(root.to_owned())
            }
            it
        };
        self.items = self.s.list(&self.dir);
        let idx = self
            .items
            .iter()
            .position(|it| it.path == first.path)
            .unwrap_or_else(|| {
                self.items.push(first);
                self.items.len() - 1
            });
        self.items[idx].root = if ext == "ini" {
            p.parent()
                .unwrap()
                .ancestors()
                .take(6)
                .find(|d| d.join("@Resources").is_dir())
                .unwrap_or(p.parent().unwrap())
                .into()
        } else {
            self.items[idx].root.clone()
        };
        self.ui.page = 0;
        self.ui.search.clear();
        self.ui.jump(idx.saturating_sub(3));
        self.changed();
        self.select(idx)
    }
    fn refresh(&mut self) -> Result<()> {
        if let Some(i) = self.items.get(self.sel)
            && let Some(w) = self.widgets.iter_mut().find(|w| w.skin.item.path == i.path)
        {
            w.skin = Skin::open(i.clone())?;
            w.next = Instant::now();
            w.win.surf = None;
        }
        self.win.surf = None;
        self.select(self.sel)
    }
    fn delete_layout(&mut self, name: &str) {
        if self.s.presets.remove(name).is_some() {
            if self.ui.preset.trim() == name {
                self.ui.preset.clear();
            }
            self.inspect(self.ui.selected_layout);
            self.ui.status = format!("Deleted layout: {name}");
            self.changed();
        }
    }
    fn inspect(&mut self, n: usize) {
        self.ui.selected_layout = n.min(self.s.presets.len().saturating_sub(1));
        self.layout = Default::default();
        if let Some(surface) = &mut self.win.surf {
            surface.discard_preview();
        }
        if let Some(entries) = self.s.presets.values().nth(self.ui.selected_layout) {
            self.layout.start(entries);
        }
        self.ui.refresh = true;
    }
    fn command(&mut self, cmd: Cmd) -> Result<()> {
        self.ui.refresh = true;
        if self.ui.field == "weather" {
            self.ui.coordinates.clone_from(&self.s.weather);
        }
        self.ui.status.clear();
        self.ui.field = "";
        let mut style = self.visible_style();
        let h = self.win.h;
        match cmd {
            Visit(index) => open_site(h, index)?,
            Inspect(n) => self.inspect(n),
            Nav(n) => {
                if n == 2 {
                    self.inspect(self.ui.selected_layout);
                } else if self.ui.page == 2 {
                    self.layout = Default::default();
                    if let Some(s) = &mut self.win.surf {
                        s.discard_preview();
                    }
                }
                self.ui.page = n;
                self.ui.jump(0);
                self.ui.search.clear();
            }
            Field(field) => self.ui.field = field,
            Select(n) => self.select(n)?,
            Toggle(n) => self.toggle(n)?,
            Preset(n) => {
                if let Some(v) = self.s.presets.values().nth(n) {
                    self.restore(v.clone())?;
                    self.ui.status = "Layout restored".into();
                }
            }
            Click(id) => match id {
                "quit" => self.quit = true,
                "close" => {
                    if self.has_tray {
                        self.win.show(false, true);
                        self.suspend_manager();
                    } else {
                        self.quit = true
                    }
                }
                "maximize" => unsafe {
                    let _ = ShowWindow(
                        h,
                        if self.win.maximized() {
                            SW_RESTORE
                        } else {
                            SW_MAXIMIZE
                        },
                    );
                    self.ui.hover = None;
                    self.ui.refresh = true;
                },
                "min" => unsafe {
                    let _ = ShowWindow(h, SW_MINIMIZE);
                },
                "collapse" => {
                    self.s.collapsed = !self.s.collapsed;
                    self.changed()
                }
                "folder" => {
                    if let Ok(p) = folder(h) {
                        self.import(&p)?
                    }
                }
                "import" => {
                    if let Some(p) = dialog(h, "import") {
                        self.import(&p)?
                    }
                }
                "reload" => self.refresh()?,
                "edit" => {
                    if let Some(i) = self.items.get(self.sel) {
                        std::process::Command::new("notepad.exe")
                            .arg(&i.path)
                            .spawn()?;
                    }
                }
                "notes" => {
                    if let Some(notes) = self
                        .selected_widget()
                        .map(|idx| &self.widgets[idx].skin.notes)
                        .or_else(|| self.demo.as_ref().map(|d| &d.skin.notes))
                    {
                        unsafe {
                            MessageBoxW(
                                Some(h),
                                &HSTRING::from(notes.join("\n")),
                                windows::core::w!("Compatibility"),
                                MB_OK | MB_ICONINFORMATION,
                            );
                        }
                    }
                }
                "deletepreset" => {
                    let name = self
                        .s
                        .presets
                        .keys()
                        .nth(self.ui.selected_layout)
                        .context("Select a layout")?
                        .clone();
                    let prompt = HSTRING::from(format!(
                        "Delete layout “{name}”?\nYour desktop widgets will stay in place."
                    ));
                    // The owner window and both strings remain valid throughout the modal call.
                    if unsafe {
                        MessageBoxW(
                            Some(h),
                            &prompt,
                            &HSTRING::from("rustyWidgets"),
                            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                        )
                    } == IDYES
                    {
                        self.delete_layout(&name);
                    }
                }
                "savepreset" => {
                    let key = self.ui.preset.trim();
                    ensure!(!key.is_empty(), "Enter a layout name");
                    ensure!(
                        self.s.presets.len() < 7 || self.s.presets.contains_key(key),
                        "Seven slots · reuse a name to replace one"
                    );
                    self.s.presets.insert(
                        key.to_owned(),
                        self.widgets.iter().map(Widget::placement).collect(),
                    );
                    let index = self.s.presets.keys().position(|k| k == key).unwrap_or(0);
                    self.inspect(index);
                    self.changed();
                }
                "save" => {
                    if let Some(p) = dialog(h, id) {
                        self.s.save(&p)?;
                        self.ui.status = "Exported settings".into()
                    }
                }
                "load" => {
                    if let Some(p) = dialog(h, id) {
                        let mut s = Settings::load(&p)?;
                        s.weather.clear();
                        self.ui.coordinates.clear();
                        s.retire_generated(&self.dir);
                        let old = std::mem::replace(&mut self.s, s);
                        let file = self.dir.join("settings.json");
                        if let Err(e) = self.restore(self.s.active.clone()) {
                            self.s = old;
                            return Err(e);
                        }
                        if file.exists() {
                            fs::copy(&file, self.dir.join("before-import.json"))?;
                        }
                        self.items = self.s.list(&self.dir);
                        self.read_only = false;
                        self.look();
                        self.select(0)?;
                        if self.ui.page == 2 {
                            self.inspect(0);
                        }
                    }
                }
                "licenses" => {
                    let p = self.dir.join("Third-party licenses.txt");
                    fs::write(&p, include_bytes!("../THIRD_PARTY.txt"))?;
                    std::process::Command::new("notepad.exe").arg(p).spawn()?;
                }
                "boot" => self.ui.boot = startup(true)?,
                "light" | "dark" => {
                    self.s.light = id == "light";
                    self.look();
                    self.changed();
                }
                "liquid" | "reset" => {
                    if id != "reset" {
                        self.s.liquid = !self.s.liquid
                    } else {
                        self.s.glass = Settings::default().glass;
                        self.s.corner_radius = WINDOW_RADIUS;
                        self.s.outline = Settings::default().outline;
                        self.s.wash = Settings::default().wash
                    }
                    self.look();
                    self.changed()
                }
                _ => {
                    match id {
                        "lock" => style.locked = !style.locked,
                        "pass" => style.pass = !style.pass,
                        "rate" => {
                            style.rate = match style.rate {
                                0 => 50,
                                50 => 250,
                                250 => 1000,
                                1000 => 5000,
                                5000 => 60000,
                                _ => 0,
                            }
                        }
                        "image" => {
                            if let Some(p) = dialog(h, id) {
                                style.image = p.display().to_string()
                            }
                        }
                        _ => {}
                    }
                    self.update_style(style)
                }
            },
            Slide(_) => {}
        }
        Ok(())
    }
    fn edit(&mut self, c: char) {
        let f = self.ui.field;
        if c == '\r' || c == '\u{1b}' {
            if f == "weather" && c == '\r' {
                self.s.weather = self.ui.coordinates.trim().to_owned();
                self.weather = Instant::now();
                self.ui.status = "Forecast requested · Open-Meteo".into();
                self.changed()
            }
            self.ui.field = "";
            self.ui.refresh = true;
            return;
        }
        let t = match f {
            "search" => {
                self.ui.jump(0);
                &mut self.ui.search
            }
            "preset" => &mut self.ui.preset,
            "weather" => &mut self.ui.coordinates,
            _ => return,
        };
        if c == '\u{8}' {
            t.pop();
        } else if !c.is_control() && t.len() < 128 {
            t.push(c)
        }
        self.ui.refresh = true;
    }
    fn slider(&mut self, r: Rect, id: usize, x: f32) {
        let v = ((x - r[0]) / r[2]).clamp(0., 1.);
        let mut style = self.visible_style();
        match id {
            0 => style.zoom = 0.4 + v * 2.6,
            9 => {
                let percent = 100 + (v * 5.).round() as u8 * 10;
                if self.s.ui_size != percent {
                    self.s.ui_size = percent;
                    self.changed();
                }
                return;
            }
            8 => {
                self.s.outline = (v * 100.).round() as u8;
                self.look();
                self.changed();
                return;
            }
            1 => style.opacity = 0.1 + v * 0.9,

            _ => {
                if id == 2 {
                    self.s.corner_radius = (v * MAX_RADIUS).round()
                } else if id == 7 {
                    self.s.wash = v.max(0.1)
                } else {
                    self.s.glass[id - 3] = v * 100.
                }
                self.look();
                self.changed();
                return;
            }
        }
        self.update_style(style)
    }
    fn event(&mut self, (h, msg, w, l): Event) -> Result<()> {
        let manager = h == self.win.h;
        let px = l as i16 as f32;
        let py = (l >> 16) as i16 as f32;
        let (x, y) = (px / self.win.scale, py / self.win.scale);
        let index = self.widgets.iter().position(|a| a.win.h == h);
        if !manager && index.is_none() {
            return Ok(());
        }
        match msg {
            TRAY => match l as u32 {
                WM_LBUTTONUP => self.show_manager()?,
                WM_RBUTTONUP => match menu(h)? {
                    1 => self.show_manager()?,
                    2 => self.quit = true,
                    _ => {}
                },
                _ => {}
            },
            WM_APP => self.show_manager()?,
            WM_CLOSE if manager => self.command(Click("close"))?,
            WM_DROPFILES => {
                let path = dropped(l);
                self.import(&path)?
            }
            WM_DISPLAYCHANGE => {
                if manager && self.ui.page == 2 {
                    self.inspect(self.ui.selected_layout);
                }
                if let Some(i) = index {
                    self.widgets[i].skin.dirty = true;
                    self.widgets[i].next = Instant::now();
                }
                self.ui.refresh = true;
            }
            WM_SIZE if manager => self.ui.refresh = true,
            WM_CHAR if manager => {
                if let Some(c) = char::from_u32(w as u32) {
                    self.edit(c)
                }
            }
            UI_ZOOM if manager && self.slide.is_none() => {
                self.s.ui_size = (self.s.ui_size as isize + 10 * l.signum()).clamp(100, 150) as u8;
                self.changed();
            }
            WM_KEYDOWN if manager && w == 116 => self.refresh()?,
            WM_MOUSEWHEEL => {
                let up = (w >> 16) as i16 > 0;
                if let Some(idx) = index {
                    if !self.widgets[idx].style.locked {
                        self.sel = self
                            .items
                            .iter()
                            .position(|it| it.path == self.widgets[idx].skin.item.path)
                            .context("Unknown skin")?;
                        self.select(self.sel)?;
                        let mut st = self.widgets[idx].style.clone();
                        st.zoom = (st.zoom + if up { 0.1 } else { -0.1 }).clamp(0.4, 3.);
                        self.update_style(st)
                    }
                } else {
                    self.ui.wheel((w >> 16) as i16 as f32);
                    self.ui.refresh = true
                }
            }
            WM_RBUTTONUP if !manager => {
                if let Some(idx) = index {
                    let n = self
                        .items
                        .iter()
                        .position(|it| it.path == self.widgets[idx].skin.item.path)
                        .context("Unknown skin")?;
                    self.select(n)?;
                    self.ui.jump(n.saturating_sub(3));
                    self.ui.page = 0;
                    self.ui.search.clear();
                    self.show_manager()?;
                }
            }
            WM_LBUTTONDBLCLK
                if index.is_some_and(|i| self.widgets[i].skin.double_click_file.is_some()) =>
            {
                if let Some(path) =
                    index.and_then(|i| self.widgets[i].skin.double_click_file.as_ref())
                {
                    std::process::Command::new("notepad.exe")
                        .arg(path)
                        .spawn()?;
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if manager && let Some((r, cmd)) = self.ui.hit(x, y) {
                    if let Slide(id) = cmd {
                        capture(h, true);
                        // Capture physical coordinates so the gesture stays stable as
                        // the manager reflows under the pointer during live zoom.
                        let track = r.map(|v| v * self.win.scale);
                        self.slide = Some((track, id));
                        self.slider(track, id, px)
                    } else {
                        self.command(cmd)?
                    }
                    return Ok(());
                }
                if manager {
                    self.ui.field = "";
                    self.ui.refresh = true;
                    if y > 65. {
                        return Ok(());
                    }
                }
                capture(h, true);
                self.drag = Some(Drag {
                    h,
                    origin: pos(h),
                    mouse: cursor(),
                    start: [px, py],
                    moved: false,
                });
            }
            POINTER_LEAVE => {
                if let Some(i) = index {
                    self.widgets[i].hover(None);
                } else {
                    self.ui.hover = None;
                    self.ui.refresh = true;
                }
            }
            WM_MOUSEMOVE => {
                if let Some((r, id)) = self.slide {
                    self.slider(r, id, px)
                } else if let Some(d) = &mut self.drag {
                    let c = cursor();
                    let dx = c[0] - d.mouse[0];
                    let dy = c[1] - d.mouse[1];
                    d.moved |= dx.abs() + dy.abs() > 3;
                    if d.moved && d.h == h {
                        let p = [d.origin[0] + dx, d.origin[1] + dy];
                        if manager {
                            self.win.move_to(p)
                        } else if let Some(i) = index
                            && !self.widgets[i].style.locked
                            && self.widgets[i].win.drag_widget(p, c)?
                        {
                            self.widgets[i].skin.dirty = true;
                            self.widgets[i].next = Instant::now();
                        }
                    }
                } else if manager {
                    let over = self.ui.hit(x, y).map(|p| p.1);
                    if self.ui.hover.is_none() && over.is_some() {
                        track_leave(h);
                    }
                    if over != self.ui.hover {
                        self.ui.hover = over;
                        self.ui.refresh = true
                    }
                    rf_glass::pointer_over(self.win.id());
                } else if let Some(i) = index {
                    let widget = &mut self.widgets[i];
                    let scale = widget.win.scale;
                    widget.hover(Some([px / scale, py / scale]));
                }
            }
            WM_LBUTTONUP => {
                self.slide = None;
                capture(h, false);
                if let Some(d) = self.drag.take()
                    && let Some(i) = index
                {
                    if d.moved {
                        self.widgets[i].skin.dirty = true;
                        self.widgets[i].next = Instant::now();
                        self.changed()
                    } else {
                        let widget = &mut self.widgets[i];
                        let scale = widget.win.scale;
                        let code = widget
                            .scene
                            .actions
                            .iter()
                            .rev()
                            .find(|(r, _)| inside(*r, d.start[0] / scale, d.start[1] / scale))
                            .map(|(_, c)| c.clone());
                        if let Some(code) = code {
                            {
                                let action = widget.skin.bang(&code);
                                widget.next = Instant::now();
                                match action.as_deref() {
                                    Some("!deactivateconfig") => {
                                        let selected = self.selected_widget() == Some(i);
                                        self.widgets.remove(i);
                                        self.changed();
                                        if selected && !self.suspended {
                                            self.select(self.sel)?;
                                        }
                                    }
                                    Some("!refresh") => {
                                        widget.skin = Skin::open(widget.skin.item.clone())?
                                    }
                                    Some(cmd) => self.monitor.request(MEDIA, cmd),
                                    None => {}
                                }
                            }
                        }
                    }
                }
            }
            WM_CAPTURECHANGED => {
                self.slide = None;
                self.drag = None;
            }
            _ => {}
        }
        Ok(())
    }
    fn frame(&mut self, now: Instant, dt: f32) -> Result<u32> {
        let visible = self.win.visible();
        if visible && self.suspended {
            self.resume_manager()?;
            self.look();
        } else if !visible && !self.suspended {
            self.suspend_manager();
        } else if !visible && self.widgets.is_empty() {
            self.g = None;
        }
        let mut wait = 1000u32;
        let mut due =
            |t: Instant| wait = wait.min(t.saturating_duration_since(now).as_millis() as u32 + 1);
        let mut mask = self.widgets.iter().fold(0, |m, w| m | w.skin.mask);
        if visible
            && self.ui.page < 2
            && let Some(d) = &self.demo
        {
            mask |= d.skin.mask
        }
        if mask != 0 {
            if self.poll <= now {
                self.monitor.request(mask, "");
                self.poll = now
                    + Duration::from_millis(if mask & (AUDIO | SPECTRUM) != 0 {
                        50
                    } else {
                        500
                    });
            }
            due(self.poll);
            if mask & WEATHER != 0
                && !self.s.weather.is_empty()
                && self.ui.field != "weather"
                && now >= self.weather
            {
                self.monitor.weather(self.s.weather.clone());
                self.weather = now + Duration::from_secs(900)
            }
        }
        let selected = if visible && self.ui.page < 2 {
            self.selected_widget()
        } else {
            None
        };
        let data = self.monitor.data.lock().unwrap().clone();
        for (index, w) in self.widgets.iter_mut().enumerate() {
            if now >= w.next {
                self.metrics[0] += 1;
                if !w.shown {
                    self.stack_due = now;
                }
                match w.draw(Graphics::ensure(&mut self.g)?, &data) {
                    Ok(true) => {
                        self.metrics[1] += 1;
                        if selected == Some(index) {
                            self.ui.refresh = true;
                        }
                    }
                    Ok(false) => {}
                    Err(e) => {
                        self.ui.status = e.to_string();
                        w.next = now + Duration::from_secs(2);
                        self.ui.refresh = true;
                    }
                }
            }
            due(w.next)
        }
        if !self.widgets.is_empty() {
            if now >= self.stack_due {
                let windows = self
                    .widgets
                    .iter()
                    .filter(|w| w.shown && w.win.visible())
                    .map(|w| w.win.h)
                    .collect::<Vec<_>>();
                if let Err(e) = crate::desktop::pin(&windows) {
                    self.ui.status = format!("Desktop order failed ({e})");
                    self.ui.refresh = true;
                }
                self.stack_due = now + Duration::from_secs(1);
            }
            due(self.stack_due);
        }
        if let Some(t) = self.save_due {
            if now >= t { self.save()? } else { due(t) }
        }
        if visible {
            if self.ui.page == 2
                && let Some(entry) = self.layout.pending.pop_front()
            {
                let active = self
                    .widgets
                    .iter()
                    .find(|w| w.skin.item.path == entry.item.path && w.shown);
                self.layout.add(
                    entry,
                    active.map(|w| (&w.scene, w.win.scale / w.style.zoom)),
                    &data,
                );
                self.ui.refresh = true;
                if !self.layout.pending.is_empty() {
                    due(now + Duration::from_millis(13));
                }
            }
            let motion = self.ui.animate(self.s.collapsed, dt);
            let style = self.visible_style();
            if self.ui.page < 2
                && let Some(d) = &mut self.demo
            {
                if d.next <= now {
                    let scene = d.skin.render(&data, &style);
                    self.ui.refresh |= scene != d.scene;
                    d.scene = scene;
                    d.next = now
                        + Duration::from_millis(
                            if style.rate == 0 {
                                d.skin.rate
                            } else {
                                style.rate
                            }
                            .max(50),
                        );
                }
                due(d.next)
            }
            if self.ui.refresh {
                self.paint_manager(selected, &style)?;
            }
            if motion {
                wait = wait.min(14)
            }
        }
        Ok(wait)
    }
    fn paint_manager(&mut self, selected: Option<usize>, style: &Style) -> Result<()> {
        self.ui.refresh = false;
        let last_scale = self.win.scale;
        self.win.fit(
            Graphics::ensure(&mut self.g)?,
            SIZE,
            self.s.ui_size as f32 / 100.,
            true,
        )?;
        if self.win.scale != last_scale
            || self.win.radius(self.s.corner_radius) != self.win.last_radius
        {
            self.win.effect(
                self.s.liquid,
                !self.s.light,
                self.win.radius(self.s.corner_radius),
                1.,
            );
        }
        self.ui.build(
            &self.win,
            &self.s,
            (&self.items, self.sel),
            style,
            selected
                .map(|i| self.widgets[i].skin.notes.as_slice())
                .or_else(|| self.demo.as_ref().map(|d| d.skin.notes.as_slice()))
                .unwrap_or_default(),
        );
        let scale = self.win.scale;
        let surf = self.win.surf.as_mut().context("Missing foreground")?;
        surf.start();
        let mut result = surf.paint(&self.ui.ops, scale, 0., 0., 1.);
        let preview = selected
            .map(|i| &self.widgets[i].scene)
            .or_else(|| self.demo.as_ref().map(|d| &d.scene));
        if let (Some(scene), Some([x, y, w, h])) = (preview, self.ui.preview) {
            let [a, b] = scene.size;
            let zoom = (w / a).min(h / b).min(style.zoom * 1.25);
            if result.is_ok() {
                result = surf.preview(
                    [x * scale, y * scale, w * scale, h * scale],
                    &scene.ops,
                    scale * zoom,
                    (x + (w - a * zoom) / 2.) * scale,
                    (y + (h - b * zoom) / 2.) * scale,
                    style.opacity,
                );
            }
        }
        if let Some(area) = self.ui.layout_area
            && result.is_ok()
        {
            let clip = [
                0.,
                62. * scale,
                surf.wh.0 as f32,
                surf.wh.1 as f32 - 100. * scale,
            ];
            result = surf.clipped(clip, |surface| self.layout.paint(surface, area, scale));
        }
        surf.finish()?;
        result?;
        self.metrics[2] += 1;
        Ok(())
    }
    pub fn run(mut self: Box<Self>, mode: &str, duration: u64) -> Result<()> {
        let test = duration != 0;
        if !self.suspended {
            self.show_manager()?;
        }
        if test && mode != "idle" {
            for name in ["illustro / Clock / Clock", "illustro / System / System"] {
                if let Some(n) = self.items.iter().position(|it| it.name == name) {
                    self.toggle(n)?;
                }
            }
        }
        if test && mode == "multi" {
            let origins = monitor_origins();
            for (i, w) in self.widgets.iter_mut().enumerate() {
                if !origins.is_empty() {
                    let [x, y] = origins[i % origins.len()];
                    w.win
                        .move_to([x + 48, y + 28 + 165 * (i / origins.len()) as i32]);
                    w.skin.dirty = true;
                }
            }
        }
        let start = Instant::now();
        let mut prev = start;
        let mut state = rf_glass::GlassState::Off;
        while !self.quit {
            while let Some(e) = next() {
                if let Err(err) = self.event(e) {
                    self.ui.status = err.to_string();
                    self.ui.refresh = true;
                }
            }
            let now = Instant::now();
            let dt = (now - prev).as_secs_f32();
            prev = now;
            if self.win.visible() {
                let new = rf_glass::state(self.win.id());
                if new != state {
                    state = new;
                    self.ui.refresh = true
                }
            }
            if test && start.elapsed().as_secs() >= duration {
                break;
            }
            let mut wait = match self.frame(now, dt) {
                Ok(ms) => ms,
                Err(e) => {
                    if test {
                        return Err(e);
                    }
                    self.ui.status = e.to_string();
                    500
                }
            };
            if let Some(deadline) = self.opening {
                let ready = state == rf_glass::GlassState::Running
                    && rf_glass::present_seq(self.win.id()) > 0;
                if ready
                    || !self.s.liquid
                    || matches!(state, rf_glass::GlassState::Failed(_))
                    || Instant::now() >= deadline
                {
                    self.reveal();
                } else {
                    wait = wait.min(12);
                }
            }
            RESIZING_APP.set(Some(self));
            pump(if test { wait.min(200) } else { wait });
            self = RESIZING_APP.take().expect("message pump owns the manager");
        }
        if test {
            let data = self.monitor.data.lock().unwrap();
            fs::write(
                self.dir.join("result.txt"),
                format!(
                    "mode={mode} elapsed={:.2} monitors={} widgets={} attempts={} presents={} manager={} glass={state:?} glass_frames={} RAM_sample={} GPU_counter={} temp_sensor={} audio={} status={}",
                    start.elapsed().as_secs_f32(),
                    screens(),
                    self.widgets.len(),
                    self.metrics[0],
                    self.metrics[1],
                    self.metrics[2],
                    rf_glass::present_seq(self.win.id()),
                    data.ram.1 > 0.,
                    data.gpu.is_some(),
                    data.temp.is_some(),
                    data.audio.is_some(),
                    self.ui.status
                ),
            )?;
        } else if self.save_due.is_some() {
            self.save()?
        }
        Ok(())
    }
}
// USER32 runs a nested message loop during an interactive border drag.
// Park ownership here only while dispatching, without exposing a raw App pointer.
thread_local! {
    static RESIZING_APP: std::cell::RefCell<Option<Box<App>>> = const { std::cell::RefCell::new(None) };
}
pub fn resize_frame(hwnd: HWND) -> bool {
    RESIZING_APP.with(|slot| {
        let Ok(mut guard) = slot.try_borrow_mut() else {
            return false;
        };
        let Some(app) = guard.as_mut() else {
            return false;
        };
        if app.win.h != hwnd || app.suspended {
            return false;
        }
        let selected = if app.ui.page < 2 {
            app.selected_widget()
        } else {
            None
        };
        let style = app.visible_style();
        // Reuse cached scenes. No skin execution or application event processing here.
        if let Err(e) = app.paint_manager(selected, &style) {
            app.ui.status = e.to_string();
            return false;
        }
        true
    })
}
impl Drop for App {
    fn drop(&mut self) {
        if self.has_tray {
            let _ = tray(self.win.h, false);
        }
    }
}
#[cfg(test)]
#[test]
fn manager_workflow() -> Result<()> {
    init()?;
    let dir = std::env::temp_dir().join(format!("rw-ui-{}", std::process::id()));
    let mut app = App::new(dir.clone(), true, false)?;
    assert!(!dir.join("Native").exists());
    if app.items.is_empty() {
        let path = dir.join("test.ini");
        fs::write(&path, "[Label]\nMeter=String\nText=Test")?;
        app.items.push(Item::file(&path, &dir));
        app.select(0)?;
    }
    let sel = app.sel;
    app.command(Toggle(sel))?;
    assert!(app.demo.is_none());
    assert!(!app.widgets[0].win.glass);
    app.command(Click("liquid"))?;
    assert!(!app.win.glass && !app.widgets[0].win.glass);
    app.save()?;
    assert!(!Settings::load(&dir.join("settings.json"))?.liquid);
    app.command(Click("liquid"))?;
    assert!(app.win.glass && !app.widgets[0].win.glass);
    app.command(Click("lock"))?;
    app.command(Click("pass"))?;
    app.slider([0., 0., 100., 20.], 0, 46.);
    app.ui.preset = "Work".into();
    app.command(Click("savepreset"))?;
    app.command(Nav(2))?;
    app.command(Inspect(0))?;
    assert_eq!(app.widgets.len(), 1);
    let p = app.layout.pending.pop_front().unwrap();
    app.layout.add(
        p,
        Some((&app.widgets[0].scene, app.widgets[0].win.scale)),
        &Data::default(),
    );
    app.command(Click("light"))?;
    assert!(app.s.light && app.s.liquid);
    app.command(Click("liquid"))?;
    app.save()?;
    let theme = Settings::load(&dir.join("settings.json"))?;
    assert!(theme.light && !theme.liquid);
    app.command(Click("dark"))?;
    app.command(Click("liquid"))?;
    assert!(!app.s.light && app.s.liquid && !app.widgets[0].win.glass);
    app.command(Toggle(sel))?;
    assert!(app.widgets.is_empty());
    app.command(Preset(0))?;
    assert!(app.widgets[0].style.locked && app.widgets[0].style.pass);
    app.save()?;
    let s = Settings::load(&dir.join("settings.json"))?;
    assert_eq!(s.active.len(), 1);
    app.command(Toggle(sel))?;
    app.command(Click("pass"))?;
    app.command(Click("lock"))?;
    app.update_style(Style::default());
    for (page, name) in [
        (2, "target/layout.png"),
        (0, "target/manager.png"),
        (4, "target/appearance.png"),
        (3, "target/sites.png"),
        (4, "target/lightglass.png"),
        (4, "target/light.png"),
        (4, "target/dark.png"),
    ] {
        match name {
            "target/lightglass.png" => app.command(Click("light"))?,
            "target/light.png" => app.command(Click("liquid"))?,
            "target/dark.png" => app.command(Click("dark"))?,
            _ => {}
        }
        app.ui.page = page;
        let win = &mut app.win;
        let ui = &mut app.ui;
        ui.build(win, &app.s, (&app.items, app.sel), &Style::default(), &[]);
        if page == 2 {
            let rect = |cmd| ui.hits.iter().find(|(_, id)| *id == cmd).unwrap().0;
            let delete = rect(Click("deletepreset"));
            let restore = rect(Preset(0));
            assert_eq!(delete[1..], restore[1..]);
        }
        if page == 3 {
            for i in 0..crate::sites::SITES.len() {
                let (r, _) = ui.hits.iter().find(|(_, cmd)| *cmd == Visit(i)).unwrap();
                assert_eq!(
                    ui.hit(r[0] + r[2] / 2., r[1] + r[3] / 2.).unwrap().1,
                    Visit(i)
                );
            }
        }
        if page == 4 {
            assert!(ui.hits.iter().any(|(_, cmd)| *cmd == Slide(2)));
            assert_eq!(
                ui.hits.iter().any(|(_, cmd)| *cmd == Slide(3)),
                app.s.liquid
            );
        }
        let surf = win.surf.as_mut().unwrap();
        surf.start();
        surf.paint(&ui.ops, win.scale, 0., 0., 1.)?;
        if let Some([x, y, w, h]) = ui.preview {
            let scene = app
                .demo
                .as_mut()
                .unwrap()
                .skin
                .render(&Data::default(), &Style::default());
            let [a, b] = scene.size;
            let zoom = (w / a).min(h / b).min(1.25);
            surf.paint(
                &scene.ops,
                zoom * win.scale,
                (x + (w - a * zoom) / 2.) * win.scale,
                (y + (h - b * zoom) / 2.) * win.scale,
                1.,
            )?;
        }
        if let Some(area) = ui.layout_area {
            app.layout.paint(surf, area, win.scale)?;
        }
        surf.snapshot(name)?;
    }
    let win = &mut app.win;
    let surf = win.surf.as_mut().unwrap();
    surf.start();
    surf.paint(
        &[Draw([0., 0., 988., 672.], 0x526479ff, Ink::Box(0.))],
        win.scale,
        0.,
        0.,
        1.,
    )?;
    for (idx, item) in app
        .items
        .iter()
        .filter(|i| i.name.starts_with("illustro"))
        .enumerate()
    {
        let mut skin = Skin::open(item.clone())?;
        let scene = skin.render(&Data::default(), &Style::default());
        let (x, y) = if idx == 7 {
            (405., 310.)
        } else {
            (35. + (idx % 3) as f32 * 300., 20. + (idx / 3) as f32 * 143.)
        };
        surf.paint(&scene.ops, win.scale, x * win.scale, y * win.scale, 1.)?;
    }
    surf.snapshot("target/skins.png")?;
    app.slider([0., 0., 100., 20.], 2, 50.);
    assert_eq!(app.s.corner_radius, 14.);
    app.slider([0., 0., 100., 20.], 8, 35.);
    app.save()?;
    assert_eq!(Settings::load(&dir.join("settings.json"))?.outline, 35);
    app.save()?;
    assert_eq!(
        Settings::load(&dir.join("settings.json"))?.corner_radius,
        14.
    );
    app.ui.preset = "Second".into();
    app.command(Click("savepreset"))?;
    app.delete_layout("Work");
    assert_eq!(app.s.presets.len(), 1);
    app.delete_layout("Second");
    assert!(app.s.presets.is_empty() && app.layout.pending.is_empty());
    let original = app.visible_style().zoom;
    app.event((app.win.h, UI_ZOOM, 0, 1))?;
    assert_eq!(app.s.ui_size, 110);
    app.slider([0., 0., 100., 20.], 9, 40.);
    assert_eq!(app.s.ui_size, 120);
    let manager_handle = app.win.h;
    let bounds = || -> windows::core::Result<RECT> {
        let mut r = RECT::default();
        // Read our own manager's physical bounds, including the origin.
        unsafe {
            GetWindowRect(manager_handle, &mut r)?;
        }
        Ok(r)
    };
    let original_rect = bounds()?;
    let mut previous = 0.;
    for percent in [100, 110, 120, 130, 140, 150] {
        app.win.fit(
            Graphics::ensure(&mut app.g)?,
            SIZE,
            percent as f32 / 100.,
            true,
        )?;
        assert_eq!(bounds()?, original_rect);
        assert!(app.win.scale > previous);
        previous = app.win.scale;
    }
    app.ui.page = 4;
    app.s.liquid = true;
    app.s.ui_size = 150;
    app.ui.build(
        &app.win,
        &app.s,
        (&app.items, app.sel),
        &Style::default(),
        &[],
    );
    assert!(app.ui.limit > 0.);
    let surf = app.win.surf.as_mut().unwrap();
    surf.start();
    surf.paint(&app.ui.ops, app.win.scale, 0., 0., 1.)?;
    surf.snapshot("target/zoomed.png")?;
    app.ui.wheel(-1200.);
    app.ui.scroll = app.ui.target;
    app.ui.build(
        &app.win,
        &app.s,
        (&app.items, app.sel),
        &Style::default(),
        &[],
    );
    assert!(
        app.ui
            .hits
            .iter()
            .any(|(r, c)| *c == Click("licenses") && r[3] > 30.)
    );
    app.ui.jump(0);
    app.s.ui_size = 120;
    app.s.liquid = false;
    app.save()?;
    let saved = Settings::load(&dir.join("settings.json"))?;
    assert!(saved.presets.is_empty());
    assert_eq!(saved.ui_size, 120);
    for _ in 0..3 {
        app.event((app.win.h, UI_ZOOM, 0, -1))?;
    }
    assert_eq!(app.s.ui_size, 100);
    assert_eq!(app.visible_style().zoom, original);
    let frames = app.metrics[2];
    let hwnd = app.win.h;
    RESIZING_APP.set(Some(Box::new(app)));
    // Simulate the shell's sizing loop on this test's manager only.
    unsafe {
        SendMessageW(hwnd, WM_ENTERSIZEMOVE, None, None);
        for width in [1110, 1150, 1190] {
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                width,
                720,
                SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
            RESIZING_APP.with_borrow(|slot| {
                let app = slot.as_ref().unwrap();
                assert_eq!(app.win.surf.as_ref().unwrap().wh.0, width as u32);
            });
        }
        SendMessageW(hwnd, WM_EXITSIZEMOVE, None, None);
    }
    let mut app = *RESIZING_APP.take().unwrap();
    assert!(app.metrics[2] >= frames + 3);
    // Exercise native client updates at two distinct aspect ratios.
    for (width, height) in [(1320, 720), (920, 940)] {
        unsafe {
            SetWindowPos(
                app.win.h,
                None,
                0,
                0,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE,
            )?;
        }
        app.win.fit(Graphics::ensure(&mut app.g)?, SIZE, 1., true)?;
        assert_eq!(
            app.win.surf.as_ref().unwrap().wh,
            (width as u32, height as u32)
        );
        app.ui.page = 0;
        app.ui.build(
            &app.win,
            &app.s,
            (&app.items, app.sel),
            &Style::default(),
            &[],
        );
        let [vw, vh] = app.win.viewport();
        assert!(
            app.ui
                .hits
                .iter()
                .all(|([x, y, w, h], _)| x + w <= vw + 0.1 && y + h <= vh + 0.1)
        );
        for (x, id) in [(87., "min"), (52., "maximize"), (17., "close")] {
            assert_eq!(app.ui.hit(vw - x, 0.).unwrap().1, Click(id));
        }
        assert_eq!(app.ui.hit(vw - 63., 22.).unwrap().1, Click("maximize"));
    }
    app.command(Click("maximize"))?;
    assert!(app.win.maximized());
    assert_eq!(app.win.radius(14.), 0.);
    app.command(Click("maximize"))?;
    assert!(!app.win.maximized());
    assert_eq!(app.win.radius(14.), 14.);
    app.win.show(false, true);
    app.suspend_manager();
    assert!(app.g.is_none() && app.demo.is_none() && app.win.surf.is_none());
    app.resume_manager()?;
    assert!(app.win.surf.is_some() && app.demo.is_some());
    drop(app);
    fs::remove_dir_all(dir)?;
    Ok(())
}
