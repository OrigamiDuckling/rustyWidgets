//! Manager foreground in logical pixels. The two selection lenses are drawn by rf-glass.
use crate::{library::*, native::Window, runtime::*, settings::*};
// Shared logical radii keep the Direct2D foreground and rf-glass mask aligned.
pub const WINDOW_RADIUS: f32 = 8.;
pub const MAX_RADIUS: f32 = 28.;
pub const CONTROL_RADIUS: f32 = 3.;
pub const CAP_WIDTH: f32 = 35.;
pub const CAP_HEIGHT: f32 = 40.;
pub const SIZE: [f32; 2] = [988., 672.];
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cmd {
    Nav(usize),
    Visit(usize),
    Select(usize),
    Toggle(usize),
    Click(&'static str),
    Field(&'static str),
    Slide(usize),
    Preset(usize),
    Inspect(usize),
}
use Cmd::*;
pub fn inside(r: Rect, x: f32, y: f32) -> bool {
    x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]
}
pub struct Ui {
    pub page: usize,
    pub scroll: f32,
    pub target: f32,
    pub limit: f32,
    pub field: &'static str,
    pub search: String,
    pub preset: String,
    pub selected_layout: usize,
    pub layout_area: Option<Rect>,
    pub coordinates: String,
    pub status: String,
    pub boot: bool,
    pub width: f32,
    velocity: f32,
    pub hits: Vec<(Rect, Cmd)>,
    pub hover: Option<Cmd>,
    pub ops: Vec<Draw>,
    pub preview: Option<Rect>,
    pub refresh: bool,
    fg: u32,
    muted: u32,
    accent: u32,
    tile: u32,
    line: u32,
    shade: u32,
}
impl Ui {
    pub fn new(s: &Settings) -> Self {
        Self {
            page: 0,
            scroll: 0.,
            target: 0.,
            limit: 0.,
            field: "",
            search: String::new(),
            preset: String::new(),
            selected_layout: 0,
            layout_area: None,
            coordinates: s.weather.clone(),
            status: String::new(),
            boot: startup(false).unwrap_or(false),
            width: if s.collapsed { 68. } else { 194. },
            velocity: 0.,
            hits: vec![],
            hover: None,
            ops: vec![],
            preview: None,
            refresh: true,
            fg: 0,
            muted: 0,
            accent: 0,
            tile: 0,
            line: 0,
            shade: 0,
        }
    }
    pub fn jump(&mut self, row: usize) {
        self.target = row as f32;
        self.scroll = self.target;
    }
    pub fn wheel(&mut self, delta: f32) {
        self.target = (self.target - delta / 40.).clamp(0., self.limit);
        self.hover = None;
        self.refresh = true;
    }
    pub fn animate(&mut self, collapsed: bool, dt: f32) -> bool {
        let scrolling = self.scroll != self.target;
        if scrolling {
            self.scroll +=
                (self.target - self.scroll) * (1. - (-19. * dt.clamp(0.001, 0.05)).exp());
            if (self.target - self.scroll).abs() < 0.005 {
                self.scroll = self.target
            }
            self.refresh = true;
        }
        let goal = if collapsed { 68. } else { 194. };
        let e = self.width - goal;
        if e == 0. && self.velocity == 0. {
            return scrolling;
        }
        let w = 20.;
        let t = dt.min(0.05);
        let z = 0.82;
        let freq: f32 = 11.447;
        let (sin, cos) = (freq * t).sin_cos();
        let decay = (-w * z * t).exp();
        self.width = goal + decay * (e * cos + (self.velocity + w * z * e) * sin / freq);
        self.velocity =
            decay * (self.velocity * cos - (w * w * e + w * z * self.velocity) * sin / freq);
        if e.abs() < 0.2 && self.velocity.abs() < 1. {
            self.width = goal;
            self.velocity = 0.
        }
        self.refresh = true;
        true
    }
    pub fn hit(&self, x: f32, y: f32) -> Option<(Rect, Cmd)> {
        self.hits
            .iter()
            .rev()
            .copied()
            .find(|(r, _)| inside(*r, x, y))
    }
    fn fill(&mut self, r: Rect, c: u32, rad: f32) {
        self.ops.push(Draw(r, c, Ink::Box(rad)))
    }
    fn label(&mut self, r: Rect, t: &str, size: f32, c: u32, f: u8) {
        self.ops.push(Draw(
            r,
            c,
            Ink::Text(
                t.into(),
                "Segoe UI Variable Text".into(),
                size,
                48 | f,
                None,
            ),
        ))
    }
    fn icon(&mut self, r: Rect, t: &str, c: u32) {
        self.ops.push(Draw(
            r,
            c,
            Ink::Text(t.into(), "Segoe Fluent Icons".into(), 16., 49, None),
        ))
    }
    fn button(&mut self, r: Rect, t: &str, cmd: Cmd, primary: bool) {
        let color = if primary {
            self.accent
        } else if self.hover == Some(cmd) {
            self.line
        } else {
            self.tile
        };
        self.fill(r, color, CONTROL_RADIUS);
        self.label(r, t, 13., if primary { self.shade } else { self.fg }, 5);
        self.hits.push((r, cmd))
    }
    fn field(&mut self, r: Rect, id: &'static str, empty: &str, v: &str) {
        let focused = self.field == id;
        self.fill(r, self.tile, CONTROL_RADIUS);
        if focused {
            self.fill(
                [r[0] + 9., r[1] + r[3] - 2., r[2] - 18., 2.],
                self.accent,
                1.,
            )
        }
        let t = if focused {
            format!("{v}│")
        } else if v.is_empty() {
            empty.into()
        } else {
            v.into()
        };
        self.label(
            [r[0] + 12., r[1], r[2] - 21., r[3]],
            &t,
            13.,
            if v.is_empty() && !focused {
                self.muted
            } else {
                self.fg
            },
            0,
        );
        self.hits.push((r, Field(id)))
    }
    fn slider(&mut self, [x, y, w]: [f32; 3], id: usize, t: &str, value: f32, display: &str) {
        self.label([x, y, 104., 28.], t, 13., self.fg, 0);
        let width = w - 170.;
        let left = x + 105.;
        let px = left + width * value.clamp(0., 1.);
        self.fill([left, y + 12., width, 4.], self.line, 2.);
        self.fill([left, y + 12., (px - left).max(0.), 4.], self.accent, 2.);
        self.fill([px - 6., y + 8., 12., 12.], self.fg, 6.);
        self.label([x + w - 60., y, 60., 28.], display, 12., self.muted, 2);
        self.hits.push(([left, y, width, 28.], Slide(id)))
    }
    pub fn build(
        &mut self,
        win: &Window,
        s: &Settings,
        (items, sel): (&[Item], usize),
        style: &Style,
        notes: &[String],
    ) {
        self.ops.clear();
        self.hits.clear();
        self.preview = None;
        self.layout_area = None;
        let id = win.id();
        let state = rf_glass::state(id);
        let live = s.liquid && state == rf_glass::GlassState::Running;
        let dark = !s.light;
        [
            self.fg,
            self.muted,
            self.accent,
            self.tile,
            self.line,
            self.shade,
        ] = if dark {
            [
                0xfafafaff, 0xe0e2e8ff, 0xaadaffff, 0xffffff17, 0xffffff32, 0x222326ff,
            ]
        } else {
            [
                0x1c1c1eff, 0x434752ff, 0x005aabff, 0x11151c0d, 0x10152120, 0xffffffff,
            ]
        };
        let [vw, vh] = win.viewport();
        let dx = vw - SIZE[0];
        let dy = vh - SIZE[1];
        let base: u32 = match (dark, live, s.liquid) {
            (true, true, _) => 0x46474900,
            (true, false, true) => 0x37383a00,
            (true, false, false) => 0x1e1f2100,
            (false, true, _) => 0xeff3f800,
            (false, false, true) => 0xe7ebf000,
            (false, false, false) => 0xf3f4f600,
        };
        self.fill(
            [0., 0., vw, vh],
            base | if live { (255. * s.wash) as u32 } else { 255 },
            win.radius(s.corner_radius),
        );
        let side = self.width;
        let x = side + 22.;
        let w = vw - x - 24.;
        self.fill([side, 16., 1., vh - 32.], self.tile, 0.);
        self.icon([14., 15., 40., 38.], "\u{e700}", self.fg);
        self.hits.push(([10., 12., 46., 42.], Click("collapse")));
        if side > 150. {
            self.label([58., 15., side - 62., 38.], "rustyWidgets", 15., self.fg, 4)
        }
        let sections = [
            ("Library", "\u{e8f1}"),
            ("On desktop", "\u{e7f4}"),
            ("Layouts", "\u{e8a9}"),
            ("Skin sites", "\u{e774}"),
            ("Appearance", "\u{e790}"),
        ];
        for (i, (t, glyph)) in sections.iter().enumerate() {
            let y = 70. + (vh - 448.).clamp(0., 12.) + i as f32 * 46.;
            let r = [12., y, side - 24., 39.];
            let active = self.page == i;
            if active {
                win.lens(0, i as u64 + 1, Some(r));
                self.fill(r, self.tile, CONTROL_RADIUS)
            } else if self.hover == Some(Nav(i)) {
                self.fill(r, self.tile, CONTROL_RADIUS)
            }
            self.icon(
                [15., y, 37., 39.],
                glyph,
                if active { self.accent } else { self.fg },
            );
            if side > 114. {
                self.label(
                    [56., y, side - 68., 39.],
                    t,
                    14.,
                    self.fg,
                    if active { 4 } else { 0 },
                )
            }
            self.hits.push((r, Nav(i)));
        }
        for (n, (t, glyph, action)) in [
            ("Import skin", "\u{e8b5}", "import"),
            ("Add folder", "\u{e8da}", "folder"),
            ("Exit", "\u{e8bb}", "quit"),
        ]
        .iter()
        .enumerate()
        {
            let y = (dy + 521.).max(306.) + n as f32 * 42.;
            let r = [12., y, side - 24., 36.];
            if self.hover == Some(Click(action)) {
                self.fill(r, self.tile, CONTROL_RADIUS)
            }
            self.hits.push((r, Click(action)));
            self.icon([14., y, 40., 36.], glyph, self.fg);
            if side > 120. {
                self.label([56., y, side - 66., 36.], t, 13., self.fg, 0)
            }
        }
        self.label([x, 11., 330., 48.], sections[self.page].0, 25., self.fg, 4);
        if vw >= 820. {
            self.label(
                [dx + 640., 6., 210., 36.],
                &format!(
                    "{} active   ·   {} display{}",
                    s.active.len(),
                    crate::native::screens(),
                    if crate::native::screens() == 1 {
                        ""
                    } else {
                        "s"
                    }
                ),
                13.,
                self.muted,
                2,
            );
        }
        let max_icon = if win.maximized() {
            "\u{e923}"
        } else {
            "\u{e922}"
        };
        for (index, (ico, id)) in [
            ("\u{e921}", "min"),
            (max_icon, "maximize"),
            ("\u{e8bb}", "close"),
        ]
        .into_iter()
        .enumerate()
        {
            let r = [
                vw - CAP_WIDTH * (3 - index) as f32,
                0.,
                CAP_WIDTH,
                CAP_HEIGHT,
            ];
            if self.hover == Some(Click(id)) {
                self.fill(r, if id == "close" { 0xc42b1cff } else { self.tile }, 0.);
            }
            let color = if id == "close" && self.hover == Some(Click(id)) {
                0xffffffff
            } else {
                self.fg
            };
            self.ops.push(Draw(
                r,
                color,
                Ink::Text(ico.into(), "Segoe Fluent Icons".into(), 10., 49, None),
            ));
            self.hits.push((r, Click(id)));
        }
        let body_start = self.ops.len();
        let body_hits = self.hits.len();
        let footer = dy;
        let dy = if self.page == 4 && !s.liquid {
            dy.max(-225.)
        } else if self.page >= 2 {
            dy.max(0.)
        } else {
            dy
        };
        if self.page >= 2 {
            self.limit = ((dy - footer) / 50.).max(0.);
            self.target = self.target.min(self.limit);
            self.scroll = self.scroll.min(self.limit);
            win.lens(1, 0, None);
        }
        if self.page < 2 {
            let lw = 266. + (dx * 0.25).min(180.) + (194. - side) * 0.32;
            self.field(
                [x, 78., lw, 37.],
                "search",
                "Search skins",
                &self.search.clone(),
            );
            let query = self.search.to_lowercase();
            let mut rows = vec![];
            for (n, it) in items.iter().enumerate() {
                let on = s.active.iter().any(|a| a.item.path == it.path);
                if (self.page != 1 || on) && it.name.to_lowercase().contains(&query) {
                    rows.push((n, it, on))
                }
            }
            let visible = ((vh - 172.) / 50.).floor() as usize;
            self.limit = rows.len().saturating_sub(visible) as f32;
            self.target = self.target.min(self.limit);
            self.scroll = self.scroll.min(self.limit);
            let top = self.scroll as usize;
            let offset = self.scroll.fract() * 50.;
            let bottom = 126. + visible as f32 * 50.;
            if !rows.iter().skip(top).take(visible + 1).any(|p| p.0 == sel) {
                win.lens(1, 0, None)
            }
            if items.is_empty() {
                self.label([x, 145., w, 42.], "No skins installed", 18., self.fg, 4);
                self.button([x, 199., 150., 36.], "Browse skin sites", Nav(3), true);
                self.button(
                    [x + 162., 199., 126., 36.],
                    "Import skin",
                    Click("import"),
                    false,
                );
            } else if rows.is_empty() {
                self.label([x, 142., lw, 30.], "No matching skins", 14., self.muted, 1);
            }
            let start = self.hits.len();
            self.ops
                .push(Draw([x, 126., lw, bottom - 126.], 0, Ink::Clip));
            for (j, (n, it, on)) in rows.iter().skip(top).take(visible + 1).enumerate() {
                let y = 126. + 50. * j as f32 - offset;
                let r = [x, y, lw - 6., 46.];
                if y + 46. <= 126. || y >= bottom {
                    continue;
                }
                let active = *n == sel;
                if active {
                    win.lens(
                        1,
                        *n as u64 + 1,
                        (y >= 126. && y + 46. <= bottom).then_some(r),
                    );
                    self.fill(r, self.tile, CONTROL_RADIUS)
                } else if self.hover == Some(Select(*n)) {
                    self.fill(r, self.tile, CONTROL_RADIUS)
                }
                let mut parts = it.name.rsplit(" / ");
                let title = parts.next().unwrap_or("");
                let sub = it.name.split(" / ").next().unwrap_or("Rainmeter");
                self.label([x + 14., y + 3., lw - 66., 22.], title, 14., self.fg, 4);
                self.label([x + 14., y + 24., lw - 66., 18.], sub, 11., self.muted, 0);
                self.hits.push((r, Select(*n)));
                self.button(
                    [x + lw - 47., y + 9., 30., 28.],
                    if *on { "✓" } else { "+" },
                    Toggle(*n),
                    *on,
                )
            }
            self.ops.push(Draw([0., 0., 1., 1.], 0, Ink::EndClip));
            for (r, _) in &mut self.hits[start..] {
                let end = (r[1] + r[3]).min(bottom);
                r[1] = r[1].max(126.);
                r[3] = (end - r[1]).max(0.);
            }
            if rows.len() > visible {
                let k = visible as f32 * 50. / rows.len() as f32;
                self.fill(
                    [x + lw - 2., 126. + k * self.scroll, 3., visible as f32 * k],
                    self.line,
                    1.5,
                )
            }
            let a = x + lw + 22.;
            let width = vw - 24. - a;
            if let Some(it) = items.get(sel) {
                let on = s.active.iter().any(|v| v.item.path == it.path);
                let title = it.path.file_stem().unwrap_or_default().to_string_lossy();
                self.label([a, 75., width - 132., 42.], &title, 19., self.fg, 4);
                self.button(
                    [dx + 836., 78., 128., 36.],
                    if on { "Remove" } else { "Add to desktop" },
                    Toggle(sel),
                    !on,
                );
                let compact = ((550. - vh) / 102.).clamp(0., 1.);
                let dy = dy
                    + if notes.is_empty() {
                        52. * compact
                    } else {
                        25. * compact
                    };
                self.fill(
                    [a, 126., width, 261. + dy],
                    if dark { 0x00000026 } else { 0xffffff66 },
                    WINDOW_RADIUS,
                );
                self.preview = Some([a + 12., 135., width - 24., 241. + dy]);
                self.label(
                    [a, dy + 396., width - 144., 35.],
                    "Widget settings",
                    15.,
                    self.fg,
                    4,
                );
                self.button(
                    [dx + 834., dy + 397., 63., 30.],
                    "Edit INI",
                    Click("edit"),
                    false,
                );
                self.button(
                    [dx + 903., dy + 397., 61., 30.],
                    "Reload",
                    Click("reload"),
                    false,
                );
                self.slider(
                    [a, dy + 438. - 9. * compact, width],
                    0,
                    "Scale",
                    (style.zoom - 0.4) / 2.6,
                    &format!("{:.0}%", style.zoom * 100.),
                );
                self.slider(
                    [a, dy + 472. - 13. * compact, width],
                    1,
                    "Opacity",
                    (style.opacity - 0.1) / 0.9,
                    &format!("{:.0}%", style.opacity * 100.),
                );
                let bw = (width - 6.) / 2.;
                for (n, (t, key, on)) in [
                    ("Lock", "lock", style.locked),
                    ("Click-through", "pass", style.pass),
                ]
                .into_iter()
                .enumerate()
                {
                    self.button(
                        [a + n as f32 * (bw + 6.), dy + 511. - 20. * compact, bw, 33.],
                        t,
                        Click(key),
                        on,
                    )
                }
                self.button(
                    [a, dy + 555. - 25. * compact, width, 34.],
                    &if style.rate == 0 {
                        "Refresh · Skin default".into()
                    } else {
                        format!("Refresh · {} ms", style.rate)
                    },
                    Click("rate"),
                    false,
                );
                if !notes.is_empty() {
                    self.button(
                        [a, dy + 598. - 25. * compact, width, 30.],
                        &format!("{} notices    ·    {}", notes.len(), notes[0]),
                        Click("notes"),
                        false,
                    )
                } else if compact == 0. && it.name == "Temperature" {
                    self.label(
                        [a, dy + 599., width, 29.],
                        "CPU needs Core Temp   ·   GPU needs NVIDIA NVML",
                        12.,
                        self.muted,
                        0,
                    )
                } else if compact == 0. && it.name == "Weather" {
                    self.label(
                        [a, dy + 599., width, 29.],
                        "Open-Meteo · Enter sends coordinates for the forecast.",
                        12.,
                        self.muted,
                        0,
                    )
                } else if compact == 0. {
                    self.label(
                        [a, dy + 599., width, 29.],
                        "Drag to move   ·   Scroll over a widget to resize",
                        12.,
                        self.muted,
                        0,
                    )
                }
            }
        } else if self.page == 2 {
            self.label(
                [x, 84., w, 30.],
                "Save the current desktop",
                17.,
                self.fg,
                4,
            );
            self.field(
                [x, 129., w - 140., 39.],
                "preset",
                "Layout name",
                &self.preset.clone(),
            );
            self.button(
                [dx + 835., 129., 129., 39.],
                "Save layout",
                Click("savepreset"),
                true,
            );
            let left = (w * 0.32).min(310.);
            let px = x + left + 18.;
            let pw = w - left - 18.;
            if s.presets.is_empty() {
                self.label(
                    [x, 205., w, 30.],
                    "Save a layout to preview it here.",
                    14.,
                    self.muted,
                    0,
                );
            } else {
                for (i, (k, v)) in s.presets.iter().enumerate().take(7) {
                    let r = [x, 190. + i as f32 * 48., left, 42.];
                    let selected = i == self.selected_layout;
                    if selected || self.hover == Some(Inspect(i)) {
                        self.fill(r, self.tile, CONTROL_RADIUS);
                    }
                    if selected {
                        self.fill([x, r[1] + 10., 3., 22.], self.accent, 1.5);
                    }
                    self.icon(
                        [x + 8., r[1], 32., 42.],
                        "\u{e8a9}",
                        if selected { self.accent } else { self.muted },
                    );
                    self.label(
                        [x + 44., r[1], left - 88., 42.],
                        k,
                        14.,
                        self.fg,
                        if selected { 4 } else { 0 },
                    );
                    self.label(
                        [x + left - 40., r[1], 26., 42.],
                        &v.len().to_string(),
                        13.,
                        self.muted,
                        2,
                    );
                    self.hits.push((r, Inspect(i)));
                }
                if let Some((name, entries)) = s.presets.iter().nth(self.selected_layout) {
                    self.label([px, 190., pw - 222., 39.], name, 17., self.fg, 4);
                    self.button(
                        [px + pw - 214., 190., 103., 36.],
                        "Delete",
                        Click("deletepreset"),
                        false,
                    );
                    self.button(
                        [px + pw - 103., 190., 103., 36.],
                        "Restore",
                        Preset(self.selected_layout),
                        false,
                    );
                    let area = [px, 240., pw, 239. + dy];
                    self.fill(area, 0x151619ee, 7.);
                    self.layout_area = Some([px + 12., 252., pw - 24., 215. + dy]);
                    let names = entries
                        .iter()
                        .map(|p| {
                            p.item
                                .path
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                        })
                        .collect::<Vec<_>>()
                        .join("   ·   ");
                    self.label(
                        [px, 485. + dy, pw, 34.],
                        if entries.is_empty() {
                            "Empty desktop"
                        } else {
                            &names
                        },
                        13.,
                        self.muted,
                        0,
                    );
                }
            }
            self.button(
                [x, 556. + dy, 190., 39.],
                "Import settings",
                Click("load"),
                false,
            );
            self.button(
                [x + 200., 556. + dy, 190., 39.],
                "Export settings",
                Click("save"),
                false,
            );
        } else if self.page == 3 {
            self.label([x, 78., w, 30.], "Find Rainmeter skins", 19., self.fg, 4);
            self.label(
                [x, 109., w, 24.],
                "Open a site in your browser, then drop a downloaded .rmskin file here.",
                13.,
                self.muted,
                0,
            );
            for (index, site) in crate::sites::SITES.iter().enumerate() {
                let y = 152. + index as f32 * 104.;
                self.fill([x, y, w, 91.], self.tile, CONTROL_RADIUS);
                self.label(
                    [x + 18., y + 13., w - 174., 28.],
                    site.name,
                    16.,
                    self.fg,
                    4,
                );
                self.label(
                    [x + 18., y + 44., w - 174., 26.],
                    site.detail,
                    13.,
                    self.muted,
                    0,
                );
                self.button(
                    [x + w - 132., y + 27., 114., 36.],
                    "Open Site",
                    Visit(index),
                    false,
                );
            }
            self.label(
                [x, 578., w, 30.],
                "Community uploads vary. Check the author and file before importing.",
                13.,
                self.muted,
                0,
            );
        } else {
            self.button(
                [x + w - 175., 79., 84., 34.],
                "Light",
                Click("light"),
                s.light,
            );
            self.button([x + w - 88., 79., 88., 34.], "Dark", Click("dark"), dark);
            self.label([x, 79., 140., 36.], "Liquid Glass", 16., self.fg, 4);
            let pill = [x + 150., 85., 46., 24.];
            self.fill(pill, if s.liquid { self.accent } else { self.line }, 12.);
            self.fill(
                [pill[0] + if s.liquid { 25. } else { 3. }, 88., 18., 18.],
                if s.liquid { self.shade } else { self.fg },
                9.,
            );
            self.label(
                [x + 207., 79., 140., 36.],
                if s.liquid { "On" } else { "Off" },
                13.,
                self.fg,
                0,
            );
            self.hits.push(([x, 78., 254., 40.], Click("liquid")));
            self.slider(
                [x, 124., w],
                9,
                "UI size",
                (s.ui_size as f32 - 100.) / 50.,
                &format!("{}%", s.ui_size),
            );
            self.slider(
                [x, 160., w],
                2,
                "Edge radius",
                s.corner_radius / MAX_RADIUS,
                &format!("{:.0} px", s.corner_radius),
            );
            self.slider(
                [x, 196., w],
                8,
                "Outline",
                s.outline as f32 / 100.,
                &format!("{}%", s.outline),
            );
            self.fill([x, 233., w, 1.], self.tile, 0.);
            let mut bottom = 253.;
            if s.liquid {
                self.label(
                    [x, 246., w - 150., 32.],
                    &format!("Glass engine  ·  {state:?}"),
                    13.,
                    self.muted,
                    0,
                );
                self.button(
                    [x + w - 128., 246., 128., 32.],
                    "Reset glass",
                    Click("reset"),
                    false,
                );
                for (i, (t, v)) in [
                    "Frost",
                    "Tint",
                    "Refraction",
                    "Saturation",
                    "Surface opacity",
                ]
                .iter()
                .zip(s.glass.into_iter().chain([s.wash * 100.]))
                .enumerate()
                {
                    self.slider(
                        [x, 286. + i as f32 * 40., w],
                        3 + i,
                        t,
                        v / 100.,
                        &format!("{v:.0}%"),
                    );
                }
                bottom = 500.;
            }
            self.button(
                [x, bottom, 260., 39.],
                if self.boot {
                    "Start with Windows  ·  On"
                } else {
                    "Start with Windows  ·  Off"
                },
                Click("boot"),
                self.boot,
            );
            self.button(
                [x + 275., bottom, 155., 39.],
                "Licenses",
                Click("licenses"),
                false,
            );
            self.label([x,bottom+54.,w,28.],if s.liquid {"Liquid Glass uses local screen capture. Some screenshots may hide glass windows."}else{"Desktop capture is off. Both themes use a solid background with Liquid Glass disabled."},13.,self.muted,0);
            self.label(
                [x, dy + 594., w, 28.],
                concat!("rustyWidgets  ", env!("RW_VERSION")),
                12.,
                self.muted,
                0,
            );
        }
        let dy = footer;
        if self.page >= 2 && self.limit > 0. {
            let top = 62.;
            let bottom = vh - 38.;
            let shift = self.scroll * 50.;
            for Draw(r, _, _) in &mut self.ops[body_start..] {
                r[1] -= shift;
            }
            if let Some(area) = &mut self.layout_area {
                area[1] -= shift;
            }
            for (r, _) in &mut self.hits[body_hits..] {
                let end = (r[1] + r[3] - shift).min(bottom);
                r[1] = (r[1] - shift).max(top);
                r[3] = (end - r[1]).max(0.);
            }
            self.ops.insert(
                body_start,
                Draw([x - 2., top, w + 4., bottom - top], 0, Ink::Clip),
            );
            self.ops.push(Draw([0., 0., 1., 1.], 0, Ink::EndClip));
            let ratio = (bottom - top) / (bottom - top + self.limit * 50.);
            self.fill(
                [vw - 11., top + shift * ratio, 3., (bottom - top) * ratio],
                self.line,
                1.5,
            );
        }
        self.fill([x, dy + 635., w, 1.], self.tile, 0.);
        let status = if !self.status.is_empty() {
            self.status.clone()
        } else if s.liquid && matches!(state, rf_glass::GlassState::Failed(_)) {
            "Glass unavailable · See Appearance".into()
        } else {
            format!(
                "{} skins   ·   Drop a .rmskin, .ini or folder here",
                items.len()
            )
        };
        self.label([x, dy + 638., w, 30.], &status, 12., self.muted, 0);
        if s.outline > 0 {
            // Inset half a physical pixel so the full stroke stays inside the surface.
            let stroke = 2. / win.scale;
            let inset = stroke / 2.;
            // The shader brightens the live backdrop. Tint the solid surface's own share here.
            let weight = if live { s.wash * s.wash } else { 1. };
            let color = (if dark {
                base + 0x2e2e2e00
            } else {
                base - 0x37363500
            }) | (f32::from(s.outline) * 2.55 * weight).round() as u32;
            self.ops.push(Draw(
                [inset, inset, vw - stroke, vh - stroke],
                color,
                Ink::Outline((win.radius(s.corner_radius) - inset).max(0.), stroke),
            ));
        }
    }
}
