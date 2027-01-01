//! SquarePlayer 3.4 adapter. Compile the installed meters and their private
//! resources once. Only Windows session state and spectrum levels change per tick.
use crate::{
    library::{Ini, Item, Map, expand},
    monitor::Data,
    runtime::*,
};
use std::path::PathBuf;
struct Control {
    rect: Rect,
    command: &'static str,
    icon: PathBuf,
    alternate: Option<PathBuf>,
}
struct Label {
    rect: Rect,
    kind: &'static str,
    font: String,
    size: f32,
    flags: u8,
    color: u32,
}
pub struct Player {
    size: [f32; 2],
    corner: f32,
    cover: Rect,
    cover_radius: f32,
    default: Option<PathBuf>,
    controls: Vec<Control>,
    labels: Vec<Label>,
    hover_only: bool,
    color: u32,
    accent: u32,
    muted: u32,
    background: u32,
    progress: Vec<Rect>,
    pub bands: Vec<Rect>,
    blocks: bool,
    pub pointer: Option<[f32; 2]>,
}
pub(crate) fn clock(time: f64) -> String {
    let seconds = time as u64;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}
fn bounds(m: &Map) -> Rect {
    ["x", "y", "w", "h"].map(|k| m.n(k, 0.).clamp(-8192., 8192.) as f32)
}
fn shape(s: &str) -> [f32; 5] {
    let args = s
        .split('|')
        .next()
        .unwrap_or("")
        .trim()
        .split_once(' ')
        .map_or("", |(_, v)| v);
    numbers(args)
}
fn shapes(m: &Map) -> Vec<Rect> {
    let mut list = vec![];
    for i in 1..=512 {
        let key = if i == 1 {
            "shape".into()
        } else {
            format!("shape{i}")
        };
        let Some(v) = m.get(&key) else { break };
        let [x, y, w, h, _] = shape(&v.replace(&format!("[MeasureBand{}]", i - 1), "1"));
        list.push([x, y, w, h]);
    }
    list
}
impl Player {
    pub fn parse(ini: &Ini, item: &Item, notes: &mut Vec<String>) -> Option<Self> {
        let meta = ini.section("metadata");
        if !meta.s("name").starts_with("SquarePlayer")
            || meta.s("version") != "3.4"
            || !ini
                .section("measureplaypause")
                .s("plugin")
                .eq_ignore_ascii_case("WebNowPlaying")
        {
            return None;
        }
        let section = |name: &str| {
            let mut m = ini.section(name);
            for v in m.values_mut() {
                *v = expand(v, &ini.vars, '#', '#')
            }
            m
        };
        let canvas = section("metercanvas");
        let [_, _, width, height, radius] = shape(canvas.s("shape"));
        if !(1.0..=4096.).contains(&width) || !(1.0..=4096.).contains(&height) {
            return None;
        }
        let container = section("metercovercontainer");
        let [x, y, _, _] = bounds(&container);
        let [left, top, w, h, corner] = shape(container.s("shape"));
        let cover = [x + left, y + top, w, h];
        let asset = |file: &str| item.asset(&format!("{}{}", ini.vars.s("@"), file)).ok();
        let mut controls = vec![];
        for (meter, cmd, file, alt) in [
            ("meterplaypause", "PlayPause", "play.png", "pause.png"),
            ("meterprev", "Previous", "previous.png", ""),
            ("meternext", "Next", "next.png", ""),
            ("meterrepeat", "Repeat", "repeat.png", "repeatOne.png"),
            ("metershuffle", "Shuffle", "shuffle.png", ""),
        ] {
            let m = section(meter);
            if m.is_empty() {
                continue;
            }
            if let Some(icon) = asset(file) {
                controls.push(Control {
                    rect: bounds(&m),
                    command: cmd,
                    icon,
                    alternate: asset(alt),
                });
            } else {
                notes.push(format!("Missing {file}"))
            }
        }
        let mut labels = vec![];
        for kind in ["title", "artist", "position", "duration"] {
            let m = section(&format!("meter{kind}"));
            if m.is_empty() {
                continue;
            }
            let align = m.s("stringalign").to_lowercase();
            let size = (m.n("fontsize", 12.) * 4. / 3.).clamp(1., 500.) as f32;
            let mut r = bounds(&m);
            if r[2] <= 0. {
                r[2] = size * 6.
            }
            if r[3] <= 0. {
                r[3] = size * 1.5
            }
            let mut flags = 16;
            if m.n("fontweight", 400.) >= 600. {
                flags |= 4
            }
            if align.starts_with("center") {
                r[0] -= r[2] / 2.;
                flags |= 1
            }
            if align.starts_with("right") {
                r[0] -= r[2];
                flags |= 2
            }
            labels.push(Label {
                kind,
                rect: r,
                font: m.s("fontface").to_owned(),
                size,
                flags,
                color: rgba(m.s("fontcolor"), 0xffffffff),
            });
        }
        let track = section("meterprogresscontainer");
        let progress = section("meterprogress");
        let progress = if !track.is_empty() {
            shapes(&track)
        } else if progress.s("meter").eq_ignore_ascii_case("bar") {
            vec![bounds(&progress)]
        } else {
            shapes(&progress)
        };
        let bands = shapes(&section("meterbands"));
        let blocks = bands.len() > 25;
        notes.push("SquarePlayer 3.4 uses Windows media controls and a tinted backdrop. Player support varies.".into());
        if !bands.is_empty() {
            notes.push(
                "Spectrum uses local Windows playback. Band response differs from AudioLevel."
                    .into(),
            )
        }
        Some(Self {
            size: [width.ceil(), height.ceil()],
            corner: if ini.vars.s("cornertype").eq_ignore_ascii_case("none") {
                0.
            } else {
                radius
            },
            cover,
            cover_radius: corner,
            default: asset("Default.png"),
            controls,
            labels,
            hover_only: section("meterplaypause")
                .s("group")
                .eq_ignore_ascii_case("hover"),
            pointer: None,
            color: rgba(ini.vars.s("color"), 0xffffffff),
            muted: rgba(ini.vars.s("subcolor"), 0xc7c7c7ff),
            accent: rgba(ini.vars.s("highlight"), 0xfe6969ff),
            background: if ini.vars.s("theme").eq_ignore_ascii_case("light") {
                0xf5f5f5ba
            } else {
                0x191a1caa
            },
            progress,
            bands,
            blocks,
        })
    }
    pub fn render(&self, d: &Data) -> Scene {
        let [w, h] = self.size;
        let mut scene = Scene {
            size: self.size,
            ..Default::default()
        };
        let hot = |r: Rect| {
            self.pointer
                .is_some_and(|[x, y]| crate::ui::inside(r, x, y))
        };
        let show = !self.hover_only || self.pointer.is_none() || hot(self.cover);
        scene
            .ops
            .push(Draw([0., 0., w, h], self.background, Ink::Box(self.corner)));
        if let Some(path) = d
            .art
            .as_ref()
            .filter(|p| crate::graphics::dimensions(p).is_some())
            .or(self.default.as_ref())
        {
            scene.ops.push(Draw(
                self.cover,
                if self.hover_only && show {
                    0x515151ff
                } else {
                    0xffffffff
                },
                Ink::PlayerImage(path.clone(), self.cover_radius),
            ));
        }
        if show {
            for label in &self.labels {
                let value = match label.kind {
                    "title" => d.track.clone(),
                    "artist" => d.artist.clone(),
                    "position" => clock(d.position),
                    _ => clock(d.duration),
                };
                scene.ops.push(Draw(
                    label.rect,
                    label.color,
                    Ink::Text(value, label.font.clone(), label.size, label.flags, None),
                ));
            }
            for c in &self.controls {
                let alternate = match c.command {
                    "PlayPause" => d.playing,
                    "Repeat" => d.repeat == 1,
                    _ => false,
                };
                let icon = if alternate {
                    c.alternate.as_ref().unwrap_or(&c.icon)
                } else {
                    &c.icon
                };
                let tint = if c.command == "Repeat" && d.repeat != 0
                    || c.command == "Shuffle" && d.shuffled
                {
                    self.accent
                } else {
                    self.color
                };
                scene.ops.push(Draw(
                    c.rect,
                    if hot(c.rect) {
                        (tint & 0xffffff00) | 150
                    } else {
                        tint
                    },
                    Ink::PlayerImage(icon.clone(), 0.),
                ));
                scene.actions.push((
                    c.rect,
                    format!("[!CommandMeasure MeasurePlayPause {}]", c.command),
                ));
            }
        }
        let fraction = if d.duration > 0. {
            (d.position / d.duration).clamp(0., 1.) as f32
        } else {
            0.
        };
        for (index, r) in self.progress.iter().enumerate() {
            if self.progress.len() > 1 {
                let lit = index < (self.progress.len() as f32 * fraction).round() as usize;
                scene.ops.push(Draw(
                    *r,
                    if lit { self.accent } else { self.muted },
                    Ink::Box(0.),
                ));
            } else {
                scene.ops.push(Draw(*r, self.muted, Ink::Box(r[3] / 2.)));
                let mut fill = *r;
                fill[2] *= fraction;
                scene.ops.push(Draw(fill, self.accent, Ink::Box(r[3] / 2.)));
            }
        }
        for (i, r) in self.bands.iter().enumerate() {
            let mut rect = *r;
            if self.blocks {
                if d.spectrum[(i / 10).min(24)] <= (i % 10) as f32 / 10. {
                    continue;
                }
            } else {
                let start = i * 25 / self.bands.len();
                let end = ((i + 1) * 25 / self.bands.len()).max(start + 1);
                let level = d.spectrum[start..end].iter().copied().fold(0., f32::max);
                rect[3] *= level;
                rect[1] += (r[3] - rect[3]) / 2.;
            }
            if rect[3] > 0. {
                scene.ops.push(Draw(rect, self.color, Ink::Box(1.)))
            }
        }
        scene
    }
}
