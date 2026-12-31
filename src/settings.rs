use crate::{library::*, runtime::Style};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
#[derive(Clone, Serialize, Deserialize)]
pub struct Placement {
    pub item: Item,
    pub style: Style,
    pub pos: [i32; 2],
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub roots: Vec<PathBuf>,
    pub active: Vec<Placement>,
    pub saved: BTreeMap<PathBuf, Style>,
    pub liquid: bool,
    #[serde(default)]
    pub glass_revision: u8,
    pub corner_radius: f32,
    pub outline: u8,
    pub wash: f32,
    pub glass: [f32; 4],
    pub collapsed: bool,
    pub presets: BTreeMap<String, Vec<Placement>>,
    pub weather: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            roots: vec![],
            active: vec![],
            saved: BTreeMap::new(),
            liquid: true,
            glass_revision: 2,
            corner_radius: crate::ui::WINDOW_RADIUS,
            outline: 18,
            wash: 0.10,
            glass: [45., 70., 70., 62.],
            collapsed: false,
            presets: BTreeMap::new(),
            weather: String::new(),
        }
    }
}
pub fn home() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("rustyWidgets")
}
pub fn library_path() -> PathBuf {
    use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};
    unsafe {
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None) {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0.cast()));
            return PathBuf::from(s).join("Rainmeter\\Skins");
        }
    }
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
        .join("Documents\\Rainmeter\\Skins")
}
impl Settings {
    pub fn load(p: &Path) -> Result<Self> {
        ensure!(p.metadata()?.len() < 4 << 20, "Layout too large");
        let mut s: Self = serde_json::from_slice(&fs::read(p)?)?;
        ensure!(s.active.len() <= 100 && s.roots.len() < 100, "Layout limit");
        // Update each untouched slider only once. Future choices may reuse the old values.
        if s.glass_revision < 2 {
            let defaults = Self::default();
            if matches!(s.wash, 0.60 | 0.50) {
                s.wash = defaults.wash;
            }
            if s.corner_radius == 4. {
                s.corner_radius = defaults.corner_radius;
            }
            if s.glass[1] == 50. {
                s.glass[1] = 70.;
            }
            if s.glass[2] == 67. {
                s.glass[2] = 70.;
            }
            if matches!(s.glass[0], 52. | 42.) {
                s.glass[0] = defaults.glass[0];
            }
            s.glass_revision = defaults.glass_revision;
        }
        s.corner_radius = s.corner_radius.round().clamp(0., crate::ui::MAX_RADIUS);
        s.outline = s.outline.min(100);
        s.wash = s.wash.clamp(0.1, 1.);
        for v in &mut s.glass {
            *v = v.clamp(0., 100.)
        }
        for style in s
            .active
            .iter_mut()
            .chain(s.presets.values_mut().flatten())
            .map(|a| &mut a.style)
            .chain(s.saved.values_mut())
        {
            style.zoom = style.zoom.clamp(0.3, 4.);
            style.opacity = style.opacity.clamp(0.1, 1.);
            style.rate = style.rate.min(86400000);
        }
        Ok(s)
    }
    pub fn save(&self, p: &Path) -> Result<()> {
        use windows::{Win32::Storage::FileSystem::*, core::HSTRING};
        let tmp = p.with_extension("json.new");
        let mut out = fs::File::create(&tmp)?;
        out.write_all(&serde_json::to_vec_pretty(self)?)?;
        out.sync_all()?;
        drop(out);
        unsafe {
            MoveFileExW(
                &HSTRING::from(tmp.as_os_str()),
                &HSTRING::from(p.as_os_str()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )?
        }
        Ok(())
    }
    // Retire generated entries without deleting any files or unrelated skins.
    pub fn retire_generated(&mut self, dir: &Path) {
        let legacy = dir.join("Native");
        let keep = |p: &Placement| !p.item.path.starts_with(&legacy);
        self.active.retain(keep);
        for entries in self.presets.values_mut() {
            entries.retain(keep);
        }
        self.saved.retain(|p, _| !p.starts_with(&legacy));
        self.roots.retain(|p| !p.starts_with(&legacy));
    }
    pub fn list(&self, dir: &Path) -> Vec<Item> {
        let mut list: Vec<Item> = vec![];
        let mut roots = vec![library_path()];
        roots.extend(self.roots.clone());
        for folder in fs::read_dir(dir.join("Packages"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if !folder.file_name().to_string_lossy().starts_with('.') {
                roots.push(folder.path())
            }
        }
        for base in roots {
            for i in scan(&base) {
                if !list.iter().any(|a| a.path == i.path) {
                    list.push(i)
                }
            }
        }
        list
    }
}
pub fn startup(change: bool) -> Result<bool> {
    use winreg::{RegKey, enums::*};
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        if change {
            KEY_READ | KEY_WRITE
        } else {
            KEY_READ
        },
    )?;
    let set = key.get_value::<String, _>("rustyWidgets").is_ok();
    if change {
        if set {
            key.delete_value("rustyWidgets")?
        } else {
            key.set_value(
                "rustyWidgets",
                &format!("\"{}\" --tray", std::env::current_exe()?.display()),
            )?
        }
    }
    Ok(set ^ change)
}
#[test]
fn glass_upgrade_preserves_adjustments() -> Result<()> {
    let path = std::env::temp_dir().join(format!("rw-glass-{}.json", std::process::id()));
    for (before, after) in [
        ((52., 0.60), (45., 0.10)),
        ((28., 0.60), (28., 0.10)),
        ((52., 0.38), (45., 0.38)),
    ] {
        let profile = serde_json::json!({"glass":[before.0,41,57,65],"wash":before.1});
        fs::write(&path, profile.to_string())?;
        let mut current = Settings::load(&path)?;
        assert_eq!(current.glass, [after.0, 41., 57., 65.]);
        assert_eq!(current.wash, after.1);
        current.glass[0] = 52.;
        current.wash = 0.60;
        fs::write(&path, serde_json::to_vec(&current)?)?;
        let restored = Settings::load(&path)?;
        assert_eq!((restored.glass[0], restored.wash), (52., 0.60));
    }
    fs::remove_file(path)?;
    Ok(())
}

#[test]
fn old_profile_keeps_external_skins() {
    let dir = PathBuf::from("profile");
    let place = |base: &Path| Placement {
        item: Item::file(&base.join("Clock.ini"), base),
        style: Style::default(),
        pos: [0, 0],
    };
    let mut profile = Settings::default();
    profile.active.push(place(&dir.join("Native")));
    profile.active.push(place(Path::new("Brew")));
    profile
        .presets
        .insert("Home".into(), profile.active.clone());
    profile.retire_generated(&dir);
    assert_eq!(profile.active.len(), 1);
    assert_eq!(profile.presets["Home"].len(), 1);
    assert!(profile.active[0].item.path.starts_with("Brew"));
}
