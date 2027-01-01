use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
pub type Map = BTreeMap<String, String>;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    pub root: PathBuf,
    pub name: String,
}
impl Item {
    pub fn file(p: &Path, base: &Path) -> Self {
        let rel = p.strip_prefix(base).unwrap_or(p);
        let root = if rel.components().count() > 1 {
            base.join(rel.components().next().unwrap())
        } else {
            base.into()
        };
        let name = rel
            .with_extension("")
            .to_string_lossy()
            .replace('\\', " / ");
        Self {
            path: p.into(),
            root,
            name,
        }
    }
    pub fn asset(&self, s: &str) -> Result<PathBuf> {
        ensure!(
            !s.starts_with("\\\\") && !s.starts_with("//") && !s.contains('\0'),
            "nonlocal path"
        );
        let path = self.path.parent().context("missing parent")?.join(s);
        let root = self.root.canonicalize()?;
        let file = path
            .canonicalize()
            .with_context(|| format!("Missing resource {s}"))?;
        ensure!(
            file.starts_with(root) && file.is_file(),
            "resource outside skin"
        );
        Ok(file)
    }
}
pub fn scan(base: &Path) -> Vec<Item> {
    fn visit(base: &Path, path: &Path, out: &mut Vec<Item>, depth: u8) {
        if depth > 16 || out.len() >= 5000 {
            return;
        }
        for e in fs::read_dir(path).into_iter().flatten().flatten() {
            let p = e.path();
            if e.file_name().to_string_lossy().starts_with(['@', '.'])
                || e.metadata()
                    .map_or(true, |m| m.file_attributes() & 0x400 != 0)
            {
                continue;
            }
            if out.len() >= 5000 {
                return;
            }
            if p.is_dir() {
                visit(base, &p, out, depth + 1)
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ini")) {
                out.push(Item::file(&p, base))
            }
        }
    }
    let mut v = vec![];
    visit(base, base, &mut v, 0);
    v.sort_by_key(|i| i.name.to_lowercase());
    v
}
pub fn read(p: &Path) -> Result<String> {
    let mut b = Vec::new();
    fs::File::open(p)?.take(2_097_153).read_to_end(&mut b)?;
    ensure!(b.len() <= 2_097_152, "File too large");
    let enc = if b.starts_with(&[255, 254]) {
        encoding_rs::UTF_16LE
    } else if b.starts_with(&[254, 255]) {
        encoding_rs::UTF_16BE
    } else if std::str::from_utf8(&b).is_ok() {
        encoding_rs::UTF_8
    } else {
        encoding_rs::WINDOWS_1252
    };
    Ok(enc.decode(&b).0.into_owned())
}
pub fn expand(s: &str, vars: &Map, start: char, end: char) -> String {
    let mut value = s.to_string();
    for _ in 0..10 {
        let mut res = String::new();
        let mut t = value.as_str();
        while let Some((a, b)) = t.split_once(start) {
            res.push_str(a);
            if let Some((k, c)) = b.split_once(end) {
                if let Some(v) = vars.get(&k.to_lowercase()) {
                    res.push_str(v)
                } else {
                    res.push(start);
                    res.push_str(k);
                    res.push(end)
                }
                t = c;
            } else {
                res.push(start);
                t = b;
                break;
            }
            if res.len() > 8192 {
                return String::from("[expansion limit]");
            }
        }
        res.push_str(t);
        if res == value {
            break;
        }
        value = res;
    }
    value
}
#[derive(Default)]
pub struct Ini {
    pub sections: Vec<(String, Map)>,
    pub vars: Map,
    pub warnings: Vec<String>,
    budget: usize,
}
impl Ini {
    pub fn parse(i: &Item) -> Result<Self> {
        let mut ini = Self {
            budget: 4_194_304,
            ..Default::default()
        };
        for (k, v) in [
            ("@", i.root.join("@Resources")),
            ("currentpath", i.path.parent().context("No folder")?.into()),
            ("rootconfigpath", i.root.clone()),
        ] {
            ini.vars.insert(k.into(), format!("{}\\", v.display()));
        }
        ini.vars.insert(
            "currentfile".into(),
            i.path
                .file_name()
                .context("No filename")?
                .to_string_lossy()
                .to_string(),
        );
        ini.load(i, &i.path, 0, "")?;
        ensure!(
            ini.sections.iter().any(|(_, m)| m.contains_key("meter")),
            "No meters"
        );
        Ok(ini)
    }
    fn load(&mut self, i: &Item, p: &Path, depth: u8, initial: &str) -> Result<()> {
        ensure!(
            depth <= 12 && p.metadata()?.len() <= self.budget as u64,
            "include budget"
        );
        let data = read(p)?;
        self.budget = self
            .budget
            .checked_sub(data.len() + 256)
            .context("oversized skin")?;
        let mut current = initial.to_owned();
        for line in data
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with(';'))
        {
            ensure!(
                line.len() <= 8192 && self.sections.len() < 2048,
                "Skin limit"
            );
            if let Some(k) = line
                .strip_prefix('[')
                .and_then(|s| s.split_once(']'))
                .filter(|(_, tail)| tail.trim().is_empty() || tail.trim_start().starts_with(';'))
                .map(|(name, _)| name)
            {
                current = k.trim().to_lowercase();
                continue;
            }
            let Some((key, val)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim().to_lowercase();
            let val = val.trim();
            let val = if key == "substitute" {
                val
            } else {
                val.strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(val)
            };
            if key.starts_with("@include") {
                let file = expand(val, &self.vars, '#', '#');
                match i.asset(&file) {
                    Ok(q) => self.load(i, &q, depth + 1, &current)?,
                    Err(e) => self.warnings.push(e.to_string()),
                }
                continue;
            }
            if current == "variables" {
                self.vars.insert(key.clone(), val.into());
            }
            let n = if let Some(idx) = self.sections.iter().position(|(k, _)| k == &current) {
                idx
            } else {
                self.sections.push((current.clone(), Map::new()));
                self.sections.len() - 1
            };
            self.sections[n].1.insert(key, val.into());
        }
        Ok(())
    }
    pub fn section(&self, name: &str) -> Map {
        self.sections
            .iter()
            .find(|(k, _)| k == name)
            .map(|p| p.1.clone())
            .unwrap_or_default()
    }
}
fn safe_name(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or("").trim().to_uppercase();
    !s.is_empty()
        && !s.ends_with(['.', ' '])
        && !s.contains([':', '/', '\\', '\0', '*', '?', '<', '>', '|', '"'])
        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(stem.starts_with("COM") || stem.starts_with("LPT"))
        && !s.chars().any(char::is_control)
}
pub fn install(src: &Path, base: &Path) -> Result<(PathBuf, usize)> {
    let f = fs::File::open(src)?;
    ensure!(f.metadata()?.len() <= 256 << 20, "Package too large");
    let mut z = zip::ZipArchive::new(f)?;
    ensure!(z.len() < 10000, "Too many files");
    let mut prefix = None;
    for name in z.file_names() {
        let n = name.replace('\\', "/").to_lowercase();
        for manifest in ["rmskin.ini", "rainstaller.cfg"] {
            if let Some(p) = n.strip_suffix(manifest)
                && (p.is_empty() || p.ends_with('/'))
            {
                prefix = Some(format!("{p}skins/"));
            }
        }
    }
    let prefix = prefix.context("Missing RMSKIN.ini or Rainstaller.cfg")?;
    let name = src.file_stem().context("Missing name")?.to_string_lossy();
    ensure!(safe_name(&name), "Invalid name");
    fs::create_dir_all(base)?;
    let dest = base.join(name.as_ref());
    ensure!(
        !dest.exists(),
        "Already installed. Rename package to keep a second copy."
    );
    let tmp = base.join(format!(".import-{}", std::process::id()));
    fs::create_dir(&tmp)?;
    let res = (|| -> Result<_> {
        let mut left = 512u64 << 20;
        let mut skipped = 0;
        let mut count = 0;
        for j in 0..z.len() {
            let mut entry = z.by_index(j)?;
            if entry.is_dir() {
                continue;
            }
            let path = entry.name().replace('\\', "/");
            ensure!(
                path.split('/').all(safe_name) && !entry.is_symlink(),
                "Unsafe archive entry"
            );
            let lower = path.to_lowercase();
            if !lower.starts_with(&prefix) {
                if lower.ends_with(".dll") || lower.ends_with(".exe") {
                    skipped += 1
                }
                continue;
            }
            let sub = path
                .split('/')
                .skip(prefix.matches('/').count())
                .collect::<PathBuf>();
            let p = tmp.join(sub);
            match p
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "ini" => count += 1,
                "inc" | "png" | "webp" | "jpg" | "jpeg" | "bmp" | "gif" | "ico" | "lua" | "ttf"
                | "otf" | "txt" | "json" | "xml" | "svg" | "wav" | "cfg" => {}
                _ => {
                    skipped += 1;
                    continue;
                }
            }
            let size = entry.size();
            ensure!(size <= 64 << 20 && size <= left, "Extraction limit");
            fs::create_dir_all(p.parent().context("Missing folder")?)?;
            let mut out = fs::File::create_new(&p)?;
            let got = std::io::copy(&mut entry.by_ref().take(size + 1), &mut out)?;
            ensure!(got == size, "Invalid entry size");
            out.flush()?;
            left -= size;
        }
        if count == 0 {
            bail!("No skin INI files")
        }
        fs::rename(&tmp, &dest)?;
        Ok((dest, skipped))
    })();
    if res.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    res
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn traversal() {
        for s in ["..", ".. ", "C:", "a:b", "CON.txt", "\\x", "foo."] {
            assert!(!safe_name(s))
        }
    }
    #[test]
    fn package() {
        let base = std::env::temp_dir().join(format!("rw-test-{}", std::process::id()));
        fs::create_dir(&base).unwrap();
        for bad in [true, false] {
            let p = base.join("Clock.rmskin");
            let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
            for n in [
                "RMSKIN.ini",
                if bad {
                    "Skins/../bad.ini"
                } else {
                    "Skins/Demo/Demo.ini"
                },
                "Plugins/bad.dll",
            ] {
                z.start_file(n, zip::write::SimpleFileOptions::default())
                    .unwrap();
                z.write_all(b"[Meter]\nMeter=String\nText=Hello").unwrap();
            }
            let mut f = z.finish().unwrap();
            let len = f.metadata().unwrap().len();
            f.write_all(&len.to_le_bytes()).unwrap();
            f.write_all(b"\0RMSKIN\0").unwrap();
            drop(f);
            let r = install(&p, &base.join("Packages"));
            assert_eq!(r.is_err(), bad);
            if !bad {
                let (dest, n) = r.unwrap();
                assert_eq!(n, 1);
                assert!(Ini::parse(&scan(&dest)[0]).is_ok());
                assert!(install(&p, &base.join("Packages")).is_err());
            }
        }
        fs::remove_dir_all(&base).unwrap();
    }
}
