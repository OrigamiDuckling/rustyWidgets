use crate::{
    library::*,
    monitor::*,
    script::{Script, quote},
};
use anyhow::{Result, bail, ensure};
use chrono::{Datelike, Local};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    fmt::Write,
    path::PathBuf,
};
pub type Rect = [f32; 4];
pub type Color = u32; // RRGGBBAA
#[derive(Clone, Debug, PartialEq)]
pub enum Ink {
    Outline(f32, f32),
    Clip,
    EndClip,
    Box(f32),
    Oval,
    OvalOutline(f32),
    Text(String, String, f32, u8, crate::graphics::Fonts),
    PlayerImage(PathBuf, f32),
    Filtered(PathBuf, Option<PathBuf>),
    Picture(PathBuf, [f32; 4]),
    Line(Vec<[f32; 2]>, f32),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Draw(pub Rect, pub Color, pub Ink);
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Scene {
    pub size: [f32; 2],
    pub ops: Vec<Draw>,
    pub actions: Vec<(Rect, String)>,
    pub hover: Vec<(Rect, String, String)>,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Style {
    pub zoom: f32,
    pub opacity: f32,
    pub locked: bool,
    pub pass: bool,
    pub rate: u64,
    pub image: String,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            zoom: 1.,
            opacity: 1.,
            locked: false,
            pass: false,
            rate: 0,
            image: String::new(),
        }
    }
}
pub(crate) trait Opt {
    fn s(&self, k: &str) -> &str;
    fn n(&self, k: &str, def: f64) -> f64;
    fn yes(&self, k: &str) -> bool;
}
impl Opt for Map {
    fn s(&self, k: &str) -> &str {
        self.get(k).map_or("", String::as_str)
    }
    fn n(&self, k: &str, def: f64) -> f64 {
        num(self.s(k)).unwrap_or(def)
    }
    fn yes(&self, k: &str) -> bool {
        self.n(k, 0.) != 0.
    }
}
fn num(s: &str) -> Option<f64> {
    if s.is_empty() || s.len() > 512 {
        return None;
    }
    s.parse::<f64>()
        .ok()
        .or_else(|| crate::formula::eval(s, |_| None))
        .filter(|n| n.is_finite())
        .map(|x| x.clamp(-1e24, 1e24))
}
pub fn rgba(s: &str, def: Color) -> Color {
    let s = s.trim().trim_start_matches('#');
    if s.contains(',') {
        let mut a = [255; 4];
        for (v, t) in a.iter_mut().zip(s.split(',')) {
            let Some(n) = num(t.trim()) else { return def };
            *v = n.clamp(0., 255.) as u8
        }
        return u32::from_be_bytes(a);
    }
    match (s.len(), u32::from_str_radix(s, 16)) {
        (6, Ok(n)) => n << 8 | 255,
        (8, Ok(n)) => n,
        _ => def,
    }
}
#[derive(Clone, Default)]
struct Value {
    sub: crate::substitution::Substitutions,
    n: f64,
    max: f64,
    text: Option<String>,
}
impl Value {
    fn ratio(&self) -> f64 {
        if self.max <= 0. {
            0.
        } else {
            (self.n / self.max).clamp(0., 1.)
        }
    }
    fn format(&self, m: &Map) -> String {
        if let Some(t) = &self.text {
            return self.sub.apply(t.clone());
        }
        let mut x = if m.yes("percentual") {
            100. * self.ratio()
        } else {
            self.n
        };
        let scale = m.n("scale", 1.);
        if scale != 0. {
            x /= scale
        }
        let dp = m.n("numofdecimals", 0.).clamp(0., 8.) as usize;
        let mode = m.n("autoscale", 0.) as i32;
        let base = if mode > 1 { 1000. } else { 1024. };
        let mut unit = "";
        if mode != 0 {
            for u in [" k", " M", " G", " T", " P"] {
                if x.abs() < base {
                    break;
                }
                x /= base;
                unit = u;
            }
        }
        self.sub.apply(format!("{x:.dp$}{unit}"))
    }
}
pub struct Skin {
    conditions: HashMap<String, bool>,
    geometry: HashMap<String, Rect>,
    text_bounds: HashMap<(String, String, u32, bool, bool), [f32; 2]>,
    fonts: crate::graphics::Fonts,
    pub item: Item,
    pub double_click_file: Option<PathBuf>,
    pub ini: Ini,
    pub rate: u64,
    pub mask: u16,
    pub notes: Vec<String>,
    pub tick: u64,
    values: HashMap<String, Value>,
    scripts: HashMap<String, Script>,
    history: HashMap<String, VecDeque<f32>>,
    disabled: Vec<String>,
    pub player: Option<crate::player::Player>,
    pub dirty: bool,
}
impl Skin {
    pub fn open(item: Item) -> Result<Self> {
        let mut ini = Ini::parse(&item)?;
        let mut notes = std::mem::take(&mut ini.warnings);
        let mut mask = 0;
        let config = ini.section("rainmeter");
        let raw = config.n("update", 1000.);
        // Only a document in the skin tree may be opened in a fixed editor.
        // Never run skin-provided programs, arguments or shell commands.
        let double_click_file = if config.s("leftmousedoubleclickaction").is_empty() {
            None
        } else {
            let file = expand(config.s("leftmousedoubleclickaction"), &ini.vars, '#', '#');
            item.asset(&file).ok().filter(|path| {
                path.extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("ini") || ext.eq_ignore_ascii_case("inc")
                })
            })
        };
        let rate = if raw < 0. {
            86_400_000
        } else {
            raw.clamp(16., 86_400_000.) as u64
        };
        let [sw, sh] = crate::native::desktop();
        for (key, v) in [
            ("screenareawidth", sw),
            ("screenareaheight", sh),
            ("workareawidth", sw),
            ("workareaheight", sh),
        ] {
            ini.vars.insert(key.into(), v.to_string());
        }
        ini.vars.insert("crlf".into(), "\n".into());
        let player = crate::player::Player::parse(&ini, &item, &mut notes);
        if let Some(player) = &player {
            mask = MEDIA | if player.bands.is_empty() { 0 } else { SPECTRUM };
        } else {
            for (section, m) in &ini.sections {
                let typ = kind(m);
                mask |= match typ.as_str() {
                    "cpu" | "physicalmemory" | "swapmemory" | "battery" | "powerplugin" => SYSTEM,
                    "temperature" | "coretemp" => TEMP,
                    "weather" => WEATHER,
                    "netin" | "netout" | "nettotal" => NET,
                    "gpu" | "vram" | "diskrate" => GPU,
                    "audiolevel" => AUDIO,
                    "nowplaying" | "webnowplaying" => MEDIA,
                    "recyclemanager" => BIN,
                    _ => 0,
                };
                if section == "metadata" || section == "variables" {
                    continue;
                }
                for k in m.keys() {
                    if section == "rainmeter"
                        && k == "leftmousedoubleclickaction"
                        && double_click_file.is_some()
                    {
                        continue;
                    }
                    if !known_option(k) && notes.len() < 80 {
                        notes.push(format!("Option not implemented · {k}"));
                    }
                    if (k.ends_with("action")
                        && !matches!(
                            k.as_str(),
                            "leftmouseupaction"
                                | "mouseoveraction"
                                | "mouseleaveaction"
                                | "iftrueaction"
                                | "iffalseaction"
                        ))
                        || matches!(
                            k.as_str(),
                            "transformationmatrix"
                                | "container"
                                | "inlinesetting"
                                | "regexp"
                                | "angle"
                                | "rotateright"
                                | "fontfile"
                        )
                    {
                        notes.push(k.clone());
                    }
                }
            }
        }
        notes.sort();
        notes.dedup();
        if ini
            .section("metadata")
            .s("name")
            .eq_ignore_ascii_case("Frost")
            && ["BandMeters.inc", "BandMeasures.inc"].iter().any(|file| {
                item.root
                    .join("@Resources")
                    .join(file)
                    .metadata()
                    .is_ok_and(|m| m.len() == 0)
            })
        {
            notes.insert(
                0,
                "Frost has empty band files. Its Lua generator is unsupported.".into(),
            );
        }
        let mut fontfiles = vec![];
        for dir in [
            item.root.join("@Resources\\Fonts"),
            item.root.join("@Resources"),
        ] {
            if !dir.is_dir() {
                continue;
            }
            for e in std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .take(128)
            {
                let p = e.path();
                if p.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("ttf") || x.eq_ignore_ascii_case("otf"))
                    && let Ok(f) = item.asset(&p.to_string_lossy())
                {
                    fontfiles.push(f)
                }
            }
        }
        for (k, v) in ini.section("rainmeter") {
            if k.starts_with("localfont")
                && let Ok(p) = item.asset(&expand(&v, &ini.vars, '#', '#'))
            {
                fontfiles.push(p)
            }
        }
        fontfiles.sort();
        fontfiles.dedup();
        fontfiles.truncate(32);
        let fonts = crate::graphics::load_fonts(&fontfiles).unwrap_or_else(|e| {
            notes.push(format!("Local font · {e}"));
            None
        });
        Ok(Self {
            player,
            conditions: Default::default(),
            geometry: Default::default(),
            text_bounds: Default::default(),
            fonts,
            double_click_file,
            item,
            ini,
            rate,
            mask,
            notes,
            tick: 0,
            values: Default::default(),
            scripts: Default::default(),
            history: Default::default(),
            disabled: vec![],
            dirty: true,
        })
    }
    fn note(&mut self, s: String) {
        if self.notes.len() < 80 && !self.notes.contains(&s) {
            self.notes.push(s)
        }
    }
    fn resolved(&self, s: &str) -> String {
        let s = expand(s, &self.ini.vars, '#', '#');
        if !s.contains('[') {
            return s;
        }
        // Resolve just the referenced measures, without rebuilding a map per option.
        let mut out = String::with_capacity(s.len());
        let mut rest = s.as_str();
        while let Some((before, after)) = rest.split_once('[') {
            out.push_str(before);
            let Some((key, tail)) = after.split_once(']') else {
                out.push('[');
                rest = after;
                break;
            };
            let lookup = key.to_lowercase();
            if let Some((meter, axis)) = lookup.rsplit_once(':')
                && let Some(rect) = self.geometry.get(meter)
                && let Some(index) = ["x", "y", "w", "h"].iter().position(|a| *a == axis)
            {
                out.push_str(&rect[index].to_string());
            } else if let Some(value) = self.values.get(&lookup) {
                out.push_str(
                    &value
                        .sub
                        .apply(value.text.clone().unwrap_or_else(|| value.n.to_string())),
                );
            } else {
                out.push('[');
                out.push_str(key);
                out.push(']');
            }
            if out.len() > 16384 {
                return "[expansion limit]".into();
            }
            rest = tail;
        }
        out.push_str(rest);
        out
    }
    fn measure(
        &mut self,
        name: &str,
        m: &Map,
        d: &Data,
        now: &chrono::DateTime<Local>,
    ) -> Result<Value> {
        let k = kind(m);
        let mut text = None;
        let (mut n, mut max) = match k.as_str() {
            "temperature" => {
                let cpu = d
                    .cores
                    .iter()
                    .copied()
                    .reduce(f32::max)
                    .map_or_else(|| "—".into(), |v| format!("{v:.0}°"));
                let gpu = d.temp.map_or_else(|| "—".into(), |v| format!("{v}°"));
                text = Some(format!("CPU  {cpu}    GPU  {gpu}"));
                (0., 100.)
            }
            "coretemp" => {
                let t = match m.s("coretemptype").to_lowercase().as_str() {
                    "maxtemperature" => d.cores.iter().copied().reduce(f32::max),
                    "" | "temperature" => d.cores.get(m.n("coretempindex", 0.) as usize).copied(),
                    _ => bail!("CoreTemp type"),
                };
                (
                    t.ok_or_else(|| anyhow::anyhow!("Core Temp not available"))? as f64,
                    100.,
                )
            }
            "weather" => {
                text = Some(if d.weather.is_empty() {
                    "Set coordinates".into()
                } else {
                    d.weather.clone()
                });
                (0., 1.)
            }
            "cpu" => {
                ensure!(!m.yes("processor"), "Per-core CPU");
                (d.cpu, 100.)
            }
            "physicalmemory" => d.ram,
            "swapmemory" => d.swap,
            "netin" | "netout" | "nettotal" => {
                let n = if k == "netin" {
                    d.net.0
                } else if k == "netout" {
                    d.net.1
                } else {
                    d.net.0 + d.net.1
                };
                (n, m.n(&format!("{k}speed"), 8000000.) / 8.)
            }
            "freediskspace" => drive(if m.s("drive").is_empty() {
                "C:"
            } else {
                m.s("drive")
            })
            .ok_or_else(|| anyhow::anyhow!("Drive unavailable"))?,
            "battery" | "powerplugin" => (
                d.battery
                    .ok_or_else(|| anyhow::anyhow!("No battery data"))?,
                100.,
            ),
            "gpu" => (
                d.gpu
                    .ok_or_else(|| anyhow::anyhow!("GPU counter pending"))?,
                100.,
            ),
            "vram" => (
                d.vram
                    .ok_or_else(|| anyhow::anyhow!("VRAM counter pending"))?,
                1.,
            ),
            "diskrate" => (
                d.disk
                    .ok_or_else(|| anyhow::anyhow!("Disk counter pending"))?,
                1.,
            ),
            "audiolevel" => {
                ensure!(
                    matches!(m.s("type").to_lowercase().as_str(), "" | "peak"),
                    "AudioLevel supports peak only"
                );
                (d.audio.unwrap_or(0.), 1.)
            }
            "recyclemanager" => (
                if m.s("recycletype").eq_ignore_ascii_case("size") {
                    d.bin.1
                } else {
                    d.bin.0
                },
                1.,
            ),
            "nowplaying" | "webnowplaying" => {
                let typ = m.s("playertype").to_ascii_lowercase();
                match typ.as_str() {
                    "state" => (
                        if d.playing {
                            1.
                        } else if d.track.is_empty() || d.track == "No media session" {
                            0.
                        } else {
                            2.
                        },
                        2.,
                    ),
                    "progress" => (
                        if d.duration > 0. {
                            100. * (d.position / d.duration).clamp(0., 1.)
                        } else {
                            0.
                        },
                        100.,
                    ),
                    "duration" | "position" => {
                        let time = if typ == "duration" {
                            d.duration
                        } else {
                            d.position
                        };
                        text = Some(crate::player::clock(time));
                        (time.floor(), d.duration.max(1.))
                    }
                    "shuffle" => (u8::from(d.shuffled) as f64, 1.),
                    "repeat" => (d.repeat as f64, 2.),
                    _ => {
                        text = Some(match typ.as_str() {
                            "artist" => d.artist.clone(),
                            "title" | "" if d.track == "No media session" => String::new(),
                            "title" | "" => d.track.clone(),
                            "cover" => d
                                .art
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| m.s("defaultpath").to_owned()),
                            _ => bail!("PlayerType {typ}"),
                        });
                        (0., 1.)
                    }
                }
            }
            "time" => {
                let fmt = if m.s("format").is_empty() {
                    "%H:%M:%S"
                } else {
                    m.s("format")
                };
                let fmt = fmt.replace("%#", "%-");
                ensure!(
                    !chrono::format::StrftimeItems::new(&fmt)
                        .any(|x| matches!(x, chrono::format::Item::Error)),
                    "Invalid time format"
                );
                let mut str = String::new();
                write!(&mut str, "{}", now.format(&fmt))?;
                text = Some(str);
                (now.timestamp() as f64 + 11644473600., 1.)
            }
            "calendar" => {
                let today = now.date_naive();
                let first = today.with_day(1).unwrap();
                let mut result = "Mo Tu We Th Fr Sa Su\n".to_string();
                result.push_str(&"   ".repeat(first.weekday().num_days_from_monday() as usize));
                for i in 1..=31 {
                    if let Some(date) = first.with_day(i) {
                        write!(
                            result,
                            "{i:2}{}",
                            if date.weekday().num_days_from_monday() == 6 {
                                "\n"
                            } else {
                                " "
                            }
                        )?;
                    }
                }
                text = Some(result);
                (today.day() as f64, 31.)
            }
            "uptime" => {
                let t = uptime();
                let mut fmt = if m.s("format").is_empty() {
                    "%4!i!d %3!02i!:%2!02i!:%1!02i!".to_string()
                } else {
                    m.s("format").into()
                };
                for (i, v) in [t % 60, t / 60 % 60, t / 3600 % 24, t / 86400]
                    .iter()
                    .enumerate()
                {
                    let key = format!("%{}", i + 1);
                    fmt = fmt
                        .replace(&format!("{key}!02i!"), &format!("{v:02}"))
                        .replace(&format!("{key}!i!"), &v.to_string())
                        .replace(&key, &v.to_string())
                }
                text = Some(fmt);
                (t as f64, 86400.)
            }
            "string" => {
                text = Some(m.s("string").into());
                (num(m.s("string")).unwrap_or(0.), 1.)
            }
            "calc" => {
                let formula = m.s("formula").to_ascii_lowercase();
                ensure!(formula.len() < 512, "Formula limit");
                let val = crate::formula::eval(&formula, |id| {
                    if id == "counter" {
                        Some(self.tick as f64)
                    } else {
                        self.values.get(id).map(|v| v.n)
                    }
                })
                .ok_or_else(|| anyhow::anyhow!("Unsupported formula {formula}"))?;
                ensure!(val.is_finite(), "Invalid result");
                (val, 1.)
            }
            "script" => {
                let mut setup = String::from("_cmd='';_vars={};_opts={};_nums={};_text={};");
                for (obj, map) in [("_vars", &self.ini.vars), ("_opts", m)] {
                    for (k, v) in map {
                        write!(setup, "{obj}[{}]={};", quote(k), quote(v))?
                    }
                }
                for (k, v) in &self.values {
                    write!(
                        setup,
                        "_nums[{}]={};_text[{}]={};",
                        quote(k),
                        v.n,
                        quote(k),
                        quote(&v.format(m))
                    )?
                }
                if !self.scripts.contains_key(name) {
                    let path = self.item.asset(m.s("scriptfile"))?;
                    ensure!(
                        path.extension()
                            .is_some_and(|x| x.eq_ignore_ascii_case("lua")),
                        "Expected .lua"
                    );
                    let mut s = Script::new()?;
                    s.run(&setup)?;
                    s.run(&read(&path)?)?;
                    s.run("if Initialize then Initialize() end")?;
                    self.scripts.insert(name.into(), s);
                } else {
                    self.scripts.get_mut(name).unwrap().run(&setup)?;
                }
                let s = self.scripts.get_mut(name).unwrap();
                let out = s.run("return Update()")?;
                let cmd = s.run("return _cmd")?;
                if !cmd.is_empty() {
                    self.bang(&cmd);
                }
                match out.parse::<f64>() {
                    Ok(x) if x.is_finite() => (x, 1.),
                    _ => {
                        text = Some(out);
                        (0., 1.)
                    }
                }
            }
            _ => bail!("Unsupported measure / plugin {k}"),
        };
        if m.yes("total") {
            n = max
        }
        max = m.n("maxvalue", max);
        if m.yes("invertmeasure") {
            n = max - n
        }
        let cached = self
            .values
            .get(name)
            .map(|v| v.sub.clone())
            .unwrap_or_default();
        let sub = cached.compile(m.s("substitute"), m.yes("regexpsubstitute"))?;
        Ok(Value { n, max, text, sub })
    }
    pub fn bang(&mut self, code: &str) -> Option<String> {
        let mut result = None;
        for s in code
            .split('[')
            .map(|s| s.trim_matches(|c: char| c == ']' || c.is_whitespace()))
            .filter(|s| !s.is_empty())
            .take(32)
        {
            let mut args = vec![];
            let mut a = String::new();
            let mut quoted = false;
            for c in s.chars() {
                if c == '"' {
                    quoted = !quoted
                } else if !quoted && c.is_whitespace() {
                    if !a.is_empty() {
                        args.push(std::mem::take(&mut a))
                    }
                } else {
                    a.push(c)
                }
            }
            args.push(a);
            let cmd = args[0].to_lowercase();
            let id = args.get(1).cloned().unwrap_or_default().to_lowercase();
            match cmd.as_str() {
                "!movemeter" if args.len() >= 4 => {
                    if let Some((_, m)) = self
                        .ini
                        .sections
                        .iter_mut()
                        .find(|(k, _)| *k == args[3].to_lowercase())
                    {
                        m.insert("x".into(), args[1].clone());
                        m.insert("y".into(), args[2].clone());
                    }
                }
                "!setvariable" if args.len() > 2 => {
                    self.ini.vars.insert(id, args[2].clone());
                }
                "!hidemetergroup" | "!showmetergroup" | "!togglemetergroup" => {
                    for (_, m) in &mut self.ini.sections {
                        if m.contains_key("meter")
                            && m.s("group")
                                .split('|')
                                .any(|g| g.trim().eq_ignore_ascii_case(&id))
                        {
                            let hide = cmd == "!hidemetergroup"
                                || cmd == "!togglemetergroup" && !m.yes("hidden");
                            m.insert("hidden".into(), u8::from(hide).to_string());
                        }
                    }
                }
                "!pluginbang" => {
                    if let Some(action) = id.split_whitespace().last().filter(|v| {
                        matches!(*v, "playpause" | "previous" | "next" | "repeat" | "shuffle")
                    }) {
                        result = Some(action.into())
                    } else {
                        self.note("Unsupported PluginBang".into())
                    }
                }
                "!hidemeter" | "!showmeter" | "!togglemeter" | "!setoption" => {
                    if let Some((_, m)) = self.ini.sections.iter_mut().find(|(k, _)| *k == id) {
                        if cmd == "!setoption" && args.len() >= 4 {
                            m.insert(args[2].to_lowercase(), args[3].clone());
                        } else if cmd != "!setoption" {
                            let hide =
                                cmd == "!hidemeter" || cmd == "!togglemeter" && !m.yes("hidden");
                            m.insert("hidden".into(), u8::from(hide).to_string());
                        }
                    }
                }
                "!refresh" | "!deactivateconfig" => result = Some(cmd),
                "!commandmeasure"
                    if args.len() >= 3
                        && matches!(
                            args[2].to_lowercase().as_str(),
                            "playpause" | "previous" | "next" | "repeat" | "shuffle"
                        ) =>
                {
                    result = Some(args[2].to_lowercase())
                }
                "!update" | "!updatemeter" | "!redraw" | "!updatemeasure" => {}
                _ => self.note(format!("Blocked action {cmd}")),
            }
        }
        self.dirty = true;
        result
    }
    pub fn render(&mut self, d: &Data, style: &Style) -> Scene {
        self.render_at(d, style, &Local::now())
    }
    pub fn render_at(&mut self, d: &Data, style: &Style, now: &chrono::DateTime<Local>) -> Scene {
        if let Some(player) = &self.player {
            self.dirty = false;
            return player.render(d);
        }
        let mut scene = Scene::default();
        let config = self.ini.section("rainmeter");
        let gdi = !config.yes("accuratetext") && config.n("syntaxversion", 1.) < 2.;
        let mut prev = [0f32; 4];
        for idx in 0..self.ini.sections.len() {
            let (name, original) = &self.ini.sections[idx];
            let name = name.clone();
            if !original.contains_key("measure") && !original.contains_key("meter") {
                continue;
            }
            let mut m = Map::new();
            for key in original
                .s("meterstyle")
                .split('|')
                .filter(|s| !s.is_empty())
                .take(20)
            {
                m.extend(self.ini.section(&key.trim().to_lowercase()))
            }
            m.extend(original.clone());
            for v in m.values_mut() {
                if v.contains('#') || v.contains('[') {
                    if v.contains("#CURRENTSECTION#") {
                        *v = v.replace("#CURRENTSECTION#", &name);
                    }
                    *v = self.resolved(v);
                }
            }
            if m.contains_key("measure") {
                let div = m.n("updatedivider", 1.) as i64;
                if self.disabled.contains(&name)
                    || m.yes("disabled")
                    || (!self.dirty && (div < 0 || !self.tick.is_multiple_of(div.max(1) as u64)))
                {
                    continue;
                }
                let val = match self.measure(&name, &m, d, now) {
                    Ok(v) => v,
                    Err(e) => {
                        let why = e.to_string();
                        if !why.ends_with("pending") || self.tick > 4 {
                            self.note(format!("{name} · {why}"));
                            if kind(&m) == "script" {
                                self.disabled.push(name.clone())
                            }
                        }
                        Value {
                            text: Some("—".into()),
                            ..Default::default()
                        }
                    }
                };
                self.values.insert(name.clone(), val);
                for idx in 1..=32 {
                    let suffix = if idx == 1 {
                        String::new()
                    } else {
                        idx.to_string()
                    };
                    let Some(expr) = m.get(&format!("ifcondition{suffix}")) else {
                        break;
                    };
                    let expr = self.resolved(expr);
                    if let Some(n) = crate::formula::eval(&expr, |k| {
                        if k == "counter" {
                            Some(self.tick as f64)
                        } else {
                            self.values.get(k).map(|v| v.n)
                        }
                    }) {
                        let yes = n != 0.;
                        if self.conditions.insert(format!("{name}:{idx}"), yes) != Some(yes)
                            || m.yes("ifconditionmode")
                        {
                            let cmd = m.s(&format!(
                                "{}{suffix}",
                                if yes { "iftrueaction" } else { "iffalseaction" }
                            ));
                            if !cmd.is_empty() && self.bang(cmd).is_some() {
                                self.note("Only local meter actions in IfCondition".into())
                            }
                        }
                    } else {
                        self.note(format!("{name} · IfCondition"))
                    }
                }
                continue;
            }

            let typ = m.s("meter").to_lowercase();
            let val = self
                .values
                .get(&m.s("measurename").to_lowercase())
                .cloned()
                .unwrap_or_default();
            let size = (m.n("fontsize", 10.) as f32 * 4. / 3.).clamp(1., 500.);
            if name == "value" && !style.image.is_empty() && self.item.name == "Photo" {
                continue;
            }
            let mut label = m.s("text").to_string();
            if label.is_empty() && m.contains_key("measurename") {
                label = "%1".into()
            }
            if label.contains('%') {
                for j in (1..=16).rev() {
                    let key = if j == 1 {
                        "measurename".into()
                    } else {
                        format!("measurename{j}")
                    };
                    if let Some(v) = self.values.get(&m.s(&key).to_lowercase()) {
                        label = label.replace(&format!("%{j}"), &v.format(&m));
                        if label.len() > 16384 {
                            label = "Text limit".into();
                            break;
                        }
                    }
                }
            }
            label = match m.s("stringcase").to_lowercase().as_str() {
                "upper" => label.to_uppercase(),
                "lower" => label.to_lowercase(),
                _ => label,
            };
            let mut image = None;
            let mut mask = None;
            let mut auto = [
                size * (label.chars().count() as f32 * 0.58 + 1.),
                size * 1.35,
            ];
            if typ == "string" && (!m.contains_key("w") || !m.contains_key("h")) {
                let face = if m.s("fontface").is_empty() {
                    "Arial"
                } else {
                    m.s("fontface")
                };
                let bold = m.s("stringstyle").to_lowercase().contains("bold")
                    || m.n("fontweight", 400.) >= 700.;
                let key = (label.clone(), face.to_owned(), size.to_bits(), bold, gdi);
                if let Some(bounds) = self.text_bounds.get(&key) {
                    auto = *bounds;
                } else if let Some(bounds) =
                    crate::graphics::measure_text(&label, face, size, bold, &self.fonts, gdi)
                {
                    auto = bounds;
                    if label.len() < 256 && face.len() < 128 {
                        if self.text_bounds.len() >= 64 {
                            self.text_bounds.clear();
                        }
                        self.text_bounds.insert(key, bounds);
                    }
                }
            }
            if typ == "image" {
                let file = if !style.image.is_empty() {
                    &style.image
                } else if m.s("imagename").is_empty() {
                    &label
                } else {
                    m.s("imagename")
                };
                if !file.is_empty() {
                    let candidate = PathBuf::from(file);
                    if !style.image.is_empty() || d.art.as_ref() == Some(&candidate) {
                        image = Some(candidate)
                    } else {
                        match self.item.asset(file) {
                            Ok(p) => image = Some(p),
                            Err(e) => self.note(e.to_string()),
                        }
                    }
                }
                if !m.s("maskimagename").is_empty() {
                    match self.item.asset(m.s("maskimagename")) {
                        Ok(p) => mask = Some(p),
                        Err(e) => self.note(e.to_string()),
                    }
                }
                if let Some(p) = mask.as_ref().or(image.as_ref()) {
                    auto = crate::graphics::dimensions(p).unwrap_or([32., 32.]);
                } else if !m.s("maskimagename").is_empty() {
                    auto = [1., 1.];
                }
            }
            let mut w = (m.n("w", auto[0] as f64) as f32).clamp(0., 8192.);
            let mut h = (m.n("h", auto[1] as f64) as f32).clamp(0., 8192.);
            if image.is_some() || !m.s("maskimagename").is_empty() {
                if !m.contains_key("h") {
                    h = w * auto[1] / auto[0].max(1.)
                }
                if !m.contains_key("w") {
                    w = h * auto[0] / auto[1].max(1.)
                }
            }
            if typ == "string" && m.yes("clipstring") {
                if m.contains_key("clipstringw") {
                    w = w.min(m.n("clipstringw", w as f64).max(0.) as f32);
                }
                if m.contains_key("clipstringh") {
                    h = h.min(m.n("clipstringh", h as f64).max(0.) as f32);
                }
            }
            let pos = |s: &str, i: usize| {
                let v = num(s.trim_end_matches(['r', 'R'])).unwrap_or(0.) as f32;
                v + if s.ends_with('R') {
                    prev[i] + prev[i + 2]
                } else if s.ends_with('r') {
                    prev[i]
                } else {
                    0.
                }
            };
            let mut x = pos(m.s("x"), 0);
            let mut y = pos(m.s("y"), 1);
            // r and R are relative to the preceding meter's unaligned anchor.
            prev = [x, y, w, h];
            let align = m
                .s("stringalign")
                .to_lowercase()
                .replace("centre", "center");
            let mut flags = 0;
            if align.starts_with("center") {
                x -= w / 2.;
                flags |= 1
            } else if align.starts_with("right") {
                x -= w;
                flags |= 2
            }
            if align.ends_with("bottom") {
                y -= h
            } else if align.len() > 6 && align.ends_with("center") {
                y -= h / 2.
            }
            let r = [x, y, w, h];
            self.geometry.insert(name.clone(), r);
            if m.yes("hidden") {
                continue;
            }
            if !m.s("mouseoveraction").is_empty() || !m.s("mouseleaveaction").is_empty() {
                scene.hover.push((
                    r,
                    m.s("mouseoveraction").into(),
                    m.s("mouseleaveaction").into(),
                ));
            }
            if !m.s("leftmouseupaction").is_empty() {
                let a = m.s("leftmouseupaction").to_owned();
                if !a.starts_with("[!") && !a.starts_with('!') {
                    self.note("External commands blocked".into())
                }
                scene.actions.push((r, a))
            }
            if m.contains_key("solidcolor") {
                scene.ops.push(Draw(
                    r,
                    rgba(m.s("solidcolor"), 0),
                    Ink::Box(m.n("radius", 0.) as f32),
                ))
            }
            match typ.as_str() {
                "string" => {
                    let face = if m.s("fontface").is_empty() {
                        "Arial"
                    } else {
                        m.s("fontface")
                    };
                    let st = m.s("stringstyle").to_lowercase();
                    if st.contains("bold") || m.n("fontweight", 400.) >= 700. {
                        flags |= 4
                    }
                    if st.contains("italic") {
                        flags |= 8
                    }
                    if m.yes("clipstring") {
                        flags |= 16;
                        if h >= size * 2. {
                            flags |= 64
                        }
                    }
                    if gdi {
                        flags |= 128;
                    }
                    let ink = Ink::Text(label, face.into(), size, flags, self.fonts.clone());
                    if m.s("stringeffect").eq_ignore_ascii_case("shadow") {
                        scene.ops.push(Draw(
                            [x + 1., y + 1., w, h],
                            rgba(m.s("fonteffectcolor"), 0x00000088),
                            ink.clone(),
                        ))
                    }
                    scene
                        .ops
                        .push(Draw(r, rgba(m.s("fontcolor"), 0xffffffff), ink))
                }
                "image" => {
                    if let Some(p) = image {
                        let tint = rgba(m.s("imagetint"), 0xffffffff);
                        let alpha = (m.n("imagealpha", 255.).clamp(0., 255.) * (tint & 255) as f64
                            / 255.)
                            .round() as u32;
                        let mode = m.n("preserveaspectratio", 0.) as u8;
                        let adjust = mask.is_none() && matches!(mode, 1 | 2) && w > 0. && h > 0.;
                        let mut dest = r;
                        if adjust {
                            let sx = w / auto[0];
                            let sy = h / auto[1];
                            let scale = if mode == 1 { sx.min(sy) } else { sx.max(sy) };
                            let (iw, ih) = (scale * auto[0], scale * auto[1]);
                            dest = [x + (w - iw) / 2., y + (h - ih) / 2., iw, ih];
                            if mode == 2 {
                                scene.ops.push(Draw(r, 0, Ink::Clip));
                            }
                        }
                        let ink = if mask.is_some() || tint >> 8 != 0xffffff {
                            Ink::Filtered(p, mask)
                        } else {
                            Ink::Picture(p, [0.; 4])
                        };
                        scene.ops.push(Draw(dest, (tint & 0xffffff00) | alpha, ink));
                        if adjust && mode == 2 {
                            scene.ops.push(Draw([0., 0., 1., 1.], 0, Ink::EndClip));
                        }
                    }
                }
                "bar" => {
                    let t = val.ratio() as f32;
                    let flip = m.yes("flip");
                    let bar = if m.s("barorientation").eq_ignore_ascii_case("horizontal") {
                        [if flip { x + w * (1. - t) } else { x }, y, w * t, h]
                    } else {
                        [x, if flip { y } else { y + h * (1. - t) }, w, h * t]
                    };
                    scene.ops.push(Draw(
                        bar,
                        rgba(m.s("barcolor"), 0xffffffff),
                        Ink::Box(m.n("radius", 0.) as f32),
                    ))
                }
                "roundline" => {
                    let rem = m.n("valueremainder", m.n("valuereminder", 0.));
                    let v = if rem > 0. {
                        val.n.rem_euclid(rem) / rem
                    } else {
                        val.ratio()
                    } as f32;
                    let start = m.n("startangle", 0.) as f32;
                    let angle = (m.n("rotationangle", std::f64::consts::TAU) as f32
                        * if m.n("controlangle", 1.) != 0. { v } else { 1. })
                    .clamp(-std::f32::consts::TAU, std::f32::consts::TAU);
                    let inner = (m.n("linestart", 0.) as f32
                        + if m.yes("controlstart") {
                            v * m.n("startshift", 0.) as f32
                        } else {
                            0.
                        })
                    .max(0.);
                    let outer = m.n("linelength", 20.) as f32
                        + if m.yes("controllength") {
                            v * m.n("lengthshift", 0.) as f32
                        } else {
                            0.
                        };
                    let point = |a: f32, radius: f32| {
                        [x + w / 2. + radius * a.cos(), y + h / 2. + radius * a.sin()]
                    };
                    let ink = if m.yes("solid") {
                        let n = (outer * angle.abs() / 2.).clamp(4., 512.) as usize;
                        Ink::Line(
                            (0..=n)
                                .map(|j| {
                                    point(start + angle * j as f32 / n as f32, (inner + outer) / 2.)
                                })
                                .collect(),
                            (outer - inner).abs(),
                        )
                    } else {
                        Ink::Line(
                            vec![point(start + angle, inner), point(start + angle, outer)],
                            m.n("linewidth", 1.) as f32,
                        )
                    };
                    scene
                        .ops
                        .push(Draw(r, rgba(m.s("linecolor"), 0x000000ff), ink));
                }
                "line" | "histogram" => {
                    let history = self.history.entry(name.clone()).or_default();
                    history.push_back(val.ratio() as f32);
                    while history.len() > w.clamp(1., 2048.) as usize {
                        history.pop_front();
                    }
                    let pts = history
                        .iter()
                        .enumerate()
                        .map(|(i, v)| [x + w - history.len() as f32 + i as f32, y + h * (1. - v)])
                        .collect::<Vec<_>>();
                    if typ == "histogram" {
                        for [px, py] in pts {
                            scene.ops.push(Draw(
                                [px, py, 1., y + h - py],
                                rgba(m.s("primarycolor"), 0xffffffff),
                                Ink::Box(0.),
                            ))
                        }
                    } else {
                        scene.ops.push(Draw(
                            r,
                            rgba(m.s("linecolor"), 0xffffffff),
                            Ink::Line(pts, m.n("linewidth", 1.) as f32),
                        ))
                    }
                }
                "shape" => {
                    let mut shapes = m
                        .iter()
                        .filter_map(|(k, v)| {
                            let suffix = k.strip_prefix("shape")?;
                            Some((
                                if suffix.is_empty() {
                                    1
                                } else {
                                    suffix.parse::<u32>().ok()?
                                },
                                v,
                            ))
                        })
                        .collect::<Vec<_>>();
                    shapes.sort_by_key(|(index, _)| *index);
                    for (_, v) in shapes {
                        let mut parts = v.split('|').map(str::trim);
                        let Some((form, params)) = parts.next().unwrap_or("").split_once(' ')
                        else {
                            self.note("Unsupported shape".into());
                            continue;
                        };
                        let a = numbers(params);
                        let (mut color, mut stroke, mut thickness) = (0xffffffff, 0x000000ff, 1.);
                        for part in parts {
                            let lower = part.to_lowercase();
                            if let Some(c) = lower.strip_prefix("fill color ") {
                                color = rgba(c, 0xffffffff)
                            } else if let Some(c) = lower
                                .strip_prefix("stroke color ")
                                .or_else(|| lower.strip_prefix("strokecolor "))
                            {
                                stroke = rgba(c, 0x000000ff)
                            } else if let Some(t) = lower.strip_prefix("strokewidth ") {
                                thickness = num(t.trim()).unwrap_or(1.).clamp(0., 512.) as f32
                            } else if !part.is_empty() {
                                self.note(format!("Shape modifier {part}"))
                            }
                        }
                        let (rect, ink, border) = match form.to_ascii_lowercase().as_str() {
                            "rectangle" => (
                                [x + a[0], y + a[1], a[2], a[3]],
                                Ink::Box(a[4]),
                                Ink::Outline(a[4], thickness),
                            ),
                            "ellipse" => {
                                let ry = if params.split(',').count() < 4 {
                                    a[2]
                                } else {
                                    a[3]
                                };
                                (
                                    [x + a[0] - a[2], y + a[1] - ry, 2. * a[2], 2. * ry],
                                    Ink::Oval,
                                    Ink::OvalOutline(thickness),
                                )
                            }
                            "line" => {
                                if thickness > 0. {
                                    scene.ops.push(Draw(
                                        [x, y, 1., 1.],
                                        stroke,
                                        Ink::Line(
                                            vec![[x + a[0], y + a[1]], [x + a[2], y + a[3]]],
                                            thickness,
                                        ),
                                    ));
                                    scene.size[0] =
                                        scene.size[0].max(x + a[0].max(a[2]) + thickness / 2.);
                                    scene.size[1] =
                                        scene.size[1].max(y + a[1].max(a[3]) + thickness / 2.);
                                }
                                continue;
                            }
                            _ => {
                                self.note(format!("Shape {form}"));
                                continue;
                            }
                        };
                        scene.ops.push(Draw(rect, color, ink));
                        if thickness > 0. && stroke & 255 != 0 {
                            scene.ops.push(Draw(rect, stroke, border));
                            for i in 0..2 {
                                scene.size[i] =
                                    scene.size[i].max(rect[i] + rect[i + 2] + thickness / 2.);
                            }
                        }
                    }
                }
                _ => self.note(format!("Meter {typ}")),
            }
        }
        self.tick += 1;
        self.dirty = false;
        let rm = self.ini.section("rainmeter");
        let margins = numbers(rm.s("backgroundmargins"));
        let mut clipped = false;
        for Draw([x, y, w, h], _, ink) in &scene.ops {
            if matches!(ink, Ink::EndClip) {
                clipped = false;
                continue;
            }
            if clipped {
                continue;
            }
            clipped = matches!(ink, Ink::Clip);
            scene.size[0] = scene.size[0].max(x + w);
            scene.size[1] = scene.size[1].max(y + h)
        }
        scene.size[0] += margins[2];
        scene.size[1] += margins[3];
        if !rm.s("background").is_empty() {
            match self.item.asset(&self.resolved(rm.s("background"))) {
                Ok(p) => {
                    if let Some([w, h]) = crate::graphics::dimensions(&p) {
                        scene.size[0] = scene.size[0].max(w);
                        if !rm.yes("backgroundmode") {
                            scene.size[1] = scene.size[1].max(h)
                        }
                    }
                    scene.ops.insert(
                        0,
                        Draw(
                            [0., 0., scene.size[0], scene.size[1]],
                            255,
                            Ink::Picture(p, [margins[0], margins[1], margins[2], margins[3]]),
                        ),
                    )
                }
                Err(e) => self.note(e.to_string()),
            }
        }
        // Mode 2 skins use alpha 1 to make empty pixels mouse-sensitive in
        // Rainmeter. Our popup already receives those clicks. Painting that
        // brush into BGRA8 can create a one-step visible rectangle.
        let background = rgba(rm.s("solidcolor"), 0);
        if rm.contains_key("solidcolor")
            && !(rm.n("backgroundmode", 0.) == 2. && background & 255 <= 1)
        {
            scene.ops.insert(
                0,
                Draw(
                    [0., 0., scene.size[0], scene.size[1]],
                    background,
                    Ink::Box(rm.n("radius", 0.) as f32),
                ),
            )
        }
        for x in &mut scene.size {
            *x = x.ceil().clamp(1., 4096.)
        }
        scene
    }
}
fn kind(m: &Map) -> String {
    let k = m.s("measure").to_lowercase();
    if k == "plugin" {
        m.s("plugin")
            .to_lowercase()
            .trim_end_matches(".dll")
            .to_string()
    } else {
        k
    }
}
pub(crate) fn numbers(s: &str) -> [f32; 5] {
    let mut out = [0.; 5];
    for (v, t) in out.iter_mut().zip(s.split(',')) {
        *v = num(t.trim()).unwrap_or(0.) as f32
    }
    out
}
// An explicit list keeps arbitrary INI options from disappearing without a notice.
fn known_option(k: &str) -> bool {
    matches!(
        k,
        "meter"
            | "measure"
            | "x"
            | "y"
            | "w"
            | "h"
            | "meterstyle"
            | "hidden"
            | "disabled"
            | "updatedivider"
            | "update"
            | "background"
            | "accuratetext"
            | "backgroundmode"
            | "backgroundmargins"
            | "radius"
            | "solidcolor"
            | "stringalign"
            | "stringcase"
            | "stringstyle"
            | "stringeffect"
            | "fonteffectcolor"
            | "fontface"
            | "fontsize"
            | "fontcolor"
            | "clipstring"
            | "clipstringw"
            | "clipstringh"
            | "text"
            | "scale"
            | "percentual"
            | "numofdecimals"
            | "autoscale"
            | "imagename"
            | "imagealpha"
            | "preserveaspectratio"
            | "imagetint"
            | "maskimagename"
            | "defaultpath"
            | "group"
            | "barcolor"
            | "barorientation"
            | "flip"
            | "linecolor"
            | "linewidth"
            | "primarycolor"
            | "linelength"
            | "linestart"
            | "startangle"
            | "rotationangle"
            | "valueremainder"
            | "valuereminder"
            | "solid"
            | "controlangle"
            | "controlstart"
            | "controllength"
            | "startshift"
            | "lengthshift"
            | "ifcondition"
            | "ifconditionmode"
            | "iftrueaction"
            | "iffalseaction"
            | "leftmouseupaction"
            | "mouseoveraction"
            | "mouseleaveaction"
            | "formula"
            | "processor"
            | "drive"
            | "total"
            | "maxvalue"
            | "invertmeasure"
            | "netinspeed"
            | "netoutspeed"
            | "nettotalspeed"
            | "string"
            | "format"
            | "substitute"
            | "regexpsubstitute"
            | "dynamicwindowsize"
            | "plugin"
            | "type"
            | "playertype"
            | "recycletype"
            | "coretempindex"
            | "coretemptype"
            | "scriptfile"
            | "dynamicvariables"
            | "antialias"
    ) || [
        "measurename",
        "shape",
        "localfont",
        "ifcondition",
        "iftrueaction",
        "iffalseaction",
    ]
    .iter()
    .any(|prefix| {
        k.strip_prefix(prefix)
            .is_some_and(|s| s.chars().all(|c| c.is_ascii_digit()))
    })
}
