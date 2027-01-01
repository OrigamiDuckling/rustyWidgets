fn main() {
    let version = env!("CARGO_PKG_VERSION").replace('+', ".");
    println!("cargo:rustc-env=RW_VERSION={version}");
    icon(&version);
    println!("cargo:rerun-if-changed=vendor/lua");
    println!("cargo:rerun-if-changed=src/script.c");
    let mut c = cc::Build::new();
    c.include("vendor/lua").file("src/script.c").warnings(false);
    for f in std::fs::read_dir("vendor/lua").unwrap().flatten() {
        if f.path().extension().is_some_and(|x| x == "c") {
            c.file(f.path());
        }
    }
    c.compile("luaskin");
}
// Multi-resolution application mark, rasterized into an ICO during the build.
fn icon(version: &str) {
    use std::{fs, path::PathBuf};
    let dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut header = vec![0, 0, 1, 0, 4, 0];
    let mut payload = vec![];
    for n in [16u32, 32, 64, 128] {
        let mut bmp = vec![];
        for v in [40, n, 2 * n, 0x00200001, 0, 4 * n * n, 0, 0, 0, 0] {
            bmp.extend(v.to_le_bytes());
        }
        for y in (0..n).rev() {
            for x in 0..n {
                let mut rgba = [0u32; 4];
                for j in 0..4 {
                    for i in 0..4 {
                        let px = (x * 4 + i) as f32 * 16. / n as f32;
                        let py = (y * 4 + j) as f32 * 16. / n as f32;
                        let round = |x: f32, y: f32, w: f32, h: f32, r: f32| {
                            let dx = (px - x - w / 2.).abs() - w / 2. + r;
                            let dy = (py - y - h / 2.).abs() - h / 2. + r;
                            dx.max(0.).hypot(dy.max(0.)) < r
                        };
                        let c = if round(4., 4., 25., 56., 9.) {
                            [255, 218, 156, 255]
                        } else if round(35., 4., 25., 23., 8.) {
                            [232, 248, 255, 255]
                        } else if round(35., 33., 25., 27., 8.) {
                            [255, 160, 91, 255]
                        } else {
                            [0, 0, 0, 0]
                        };
                        for k in 0..4 {
                            rgba[k] += c[k]
                        }
                    }
                }
                let a = rgba[3];
                for c in &rgba[..3] {
                    bmp.push((c * 255 / a.max(1)) as u8)
                }
                bmp.push((a / 16) as u8);
            }
        }
        bmp.resize(bmp.len() + (n.div_ceil(32) * 4 * n) as usize, 0);
        header.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        header.extend((bmp.len() as u32).to_le_bytes());
        header.extend((70u32 + payload.len() as u32).to_le_bytes());
        payload.extend(bmp);
    }
    header.extend(payload);
    let ico = dir.join("widgets.ico");
    fs::write(&ico, header).unwrap();
    // Windows fixed version fields contain four words. Preserve the full
    // release label in the FileVersion and ProductVersion strings.
    let numeric = version.split('.').take(4).collect::<Vec<_>>().join(",");
    let rc = dir.join("application.rc");
    fs::write(
        &rc,
        format!(
            r#"1 ICON "{}"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "FileVersion", "{version}\0"
   VALUE "ProductVersion", "{version}\0"
   VALUE "ProductName", "rustyWidgets\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x0409, 1200
 END
END
"#,
            ico.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
    let kits =
        PathBuf::from(std::env::var_os("ProgramFiles(x86)").unwrap()).join("Windows Kits/10/bin");
    let compiler = fs::read_dir(kits)
        .into_iter()
        .flatten()
        .flatten()
        .map(|d| d.path().join("x64/rc.exe"))
        .filter(|p| p.exists())
        .max()
        .unwrap_or_else(|| "rc.exe".into());
    let res = dir.join("widgets.res");
    let status = std::process::Command::new(compiler)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg(&rc)
        .status()
        .unwrap();
    assert!(status.success());
    println!("cargo:rustc-link-arg={}", res.display());
}
