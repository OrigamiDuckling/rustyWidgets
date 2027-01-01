use crate::{library::*, monitor::Data, runtime::*};
use std::path::PathBuf;
#[test]
fn public_skins() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
    let p = PathBuf::from(r"C:\Program Files\Rainmeter\Defaults\Skins");
    if !p.is_dir() {
        eprintln!("illustro unavailable");
        return;
    }
    let items = scan(&p);
    assert!(items.len() >= 8);
    for i in items {
        let mut skin = Skin::open(i).unwrap();
        let scene = skin.render(&Data::default(), &Style::default());
        println!(
            "{} {:?} {} {:?}",
            skin.item.name,
            scene.size,
            scene.ops.len(),
            skin.notes
        );
        assert!(!scene.ops.is_empty());
        if skin.item.name.ends_with("Clock") {
            assert!(scene.size[0] >= 200.);
            assert!(scene.ops.iter().any(|d| matches!(&d.2, Ink::Picture(..))));
            assert!(scene.ops.iter().any(|d| d.0[1] == 40. && d.0[0] == 10.));
        }
    }
}
#[test]
fn expressions() {
    let dir = std::env::temp_dir().join(format!("rw-ini-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("vars.inc"), "[Variables]\nN=6").unwrap();
    std::fs::write(
        dir.join("test.lua"),
        "function Update() return SKIN:GetMeasure('Product'):GetValue()+1 end",
    )
    .unwrap();
    let p = dir.join("skin.ini");
    std::fs::write(&p,"[Rainmeter]\n@include=vars.inc\n[Product]\nMeasure=Calc\nFormula=(#N#*7)\n[Script]\nMeasure=Script\nScriptFile=test.lua\n[M]\nMeter=String\nMeasureName=Script\nText=Score %1").unwrap();
    let mut skin = Skin::open(Item::file(&p, &dir)).unwrap();
    let scene = skin.render(&Data::default(), &Style::default());
    assert!(
        matches!(&scene.ops[0].2,Ink::Text(t,..)if t=="Score 43"),
        "{scene:?} {:?}",
        skin.notes
    );
    skin.bang("[!HideMeter M]");
    assert!(
        skin.render(&Data::default(), &Style::default())
            .ops
            .is_empty()
    );
    skin.bang("[!ShowMeter M][!SetVariable N 4]");
    assert!(
        matches!(&skin.render(&Data::default(),&Style::default()).ops[0].2,Ink::Text(t,..)if t=="Score 29")
    );
    std::fs::remove_dir_all(dir).unwrap()
}
#[test]
fn real_package_roundtrip() -> anyhow::Result<()> {
    use std::{fs, io::Write};
    let root = PathBuf::from(r"C:\Program Files\Rainmeter\Defaults\Skins\illustro");
    if !root.is_dir() {
        return Ok(());
    }
    let dir = std::env::temp_dir().join(format!("rw-real-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let archive = dir.join("Public.rmskin");
    let mut z = zip::ZipWriter::new(fs::File::create(&archive)?);
    z.start_file("RMSKIN.ini", zip::write::SimpleFileOptions::default())?;
    z.write_all(b"[rmskin]\nName=illustro\nAuthor=poiru\n")?;
    for rel in [
        "Clock/Clock.ini",
        "System/System.ini",
        "@Resources/Background.png",
    ] {
        z.start_file(
            format!("Skins/illustro/{rel}"),
            zip::write::SimpleFileOptions::default(),
        )?;
        z.write_all(&fs::read(root.join(rel))?)?;
    }
    let mut f = z.finish()?;
    let len = f.metadata()?.len();
    f.write_all(&len.to_le_bytes())?;
    f.write_all(b"\0RMSKIN\0")?;
    drop(f);
    let (installed, excluded) = install(&archive, &dir.join("Skins"))?;
    assert_eq!(excluded, 0);
    let items = scan(&installed);
    assert_eq!(items.len(), 2);
    for i in items {
        let mut skin = Skin::open(i)?;
        let scene = skin.render(&Data::default(), &Style::default());
        assert!(scene.ops.iter().any(|d| matches!(&d.2, Ink::Picture(..))));
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}
#[test]
fn malformed_input() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("rw-bad-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let p = dir.join("bad.ini");
    std::fs::write(&p, "[Rainmeter]\n@include=bad.ini\n[A]\nMeter=String")?;
    let i = Item::file(&p, &dir);
    assert!(Skin::open(i.clone()).is_err());
    std::fs::write(
        &p,
        "[Bad]\nMeasure=Calc\nFormula=1/0\n[Bad2]\nMeasure=Plugin\nPlugin=unknown.dll\n[B]\nMeter=Shape\nShape=invalid\n[C]\nMeter=String\nFontSize=NaN\nText=works",
    )?;
    let mut skin = Skin::open(i)?;
    let scene = skin.render(&Data::default(), &Style::default());
    assert!(scene.size[0] > 0.);
    assert_eq!(skin.notes.len(), 3);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
#[test]
fn conditional_animation() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("rw-animation-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let path = dir.join("anim.ini");
    std::fs::write(
        &path,
        "[Cycle]\nMeasure=Calc\nFormula=Counter%2\nIfCondition=Cycle=1\nIfTrueAction=[!HideMeter Ring]\nIfFalseAction=[!ShowMeter Ring]\n[Ring]\nMeter=RoundLine\nW=72\nH=72\nMeasureName=Cycle\nSolid=1\nLineStart=20\nLineLength=30",
    )?;
    let mut s = Skin::open(Item::file(&path, &dir))?;
    for n in [1, 0, 1] {
        let scene = s.render(&Data::default(), &Style::default());
        assert_eq!(scene.ops.len(), n);
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
#[test]
fn brew_clock() -> anyhow::Result<()> {
    use crate::{graphics::Graphics, native::Window};
    use chrono::{Local, TimeZone};
    let root = crate::settings::library_path();
    let p = root.join(r"Brew\Clock\Clock.ini");
    if !p.is_file() {
        eprintln!("Brew fixture unavailable");
        return Ok(());
    }
    crate::native::init()?;
    let mut skin = Skin::open(Item::file(&p, &root))?;
    let stamp = Local
        .with_ymd_and_hms(2026, 12, 31, 4, 54, 0)
        .single()
        .unwrap();
    let scene = skin.render_at(&Data::default(), &Style::default(), &stamp);
    let labels = scene
        .ops
        .iter()
        .filter_map(|Draw(r, _, ink)| {
            if let Ink::Text(s, _, _, _, fonts) = ink {
                Some((s.as_str(), *r, fonts.is_some()))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    println!("Brew {:?}, {:?}, {:?}", scene.size, labels, skin.notes);
    let g = Graphics::new()?;
    let mut win = Window::create_surface(false, [0, 0], true)?;
    win.fit(&g, scene.size, 1., false)?;
    let surf = win.surf.as_mut().unwrap();
    surf.start();
    surf.paint(
        &[Draw(
            [0., 0., scene.size[0], scene.size[1]],
            0x262524ff,
            Ink::Box(0.),
        )],
        win.scale,
        0.,
        0.,
        1.,
    )?;
    surf.paint(&scene.ops, win.scale, 0., 0., 1.)?;
    surf.snapshot("target/brew.png")?;
    for opacity in [0.56, 0.57, 0.58, 0.85, 1.0] {
        surf.start();
        surf.paint(&scene.ops, win.scale, 0., 0., opacity)?;
        let pixels = surf.pixels()?;
        let stride = surf.wh.0 as usize * 4;
        // The entire perimeter is empty in this clock. Text must remain visible.
        assert!(
            pixels
                .chunks_exact(stride)
                .all(|row| row[3] == 0 && row[stride - 1] == 0)
        );
        assert!(
            pixels[..stride]
                .iter()
                .chain(&pixels[pixels.len() - stride..])
                .all(|v| *v == 0)
        );
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 125));
    }
    assert_eq!(
        labels.iter().map(|p| p.0).collect::<Vec<_>>(),
        [
            "3", "1", "D", "E", "C", "2", "0", "2", "6", "04:54", "T", "H", "U"
        ]
    );
    for (i, (_, r, private)) in labels.iter().enumerate() {
        assert!(private);
        if i != 9 {
            let center = r[0] + r[2] / 2.;
            assert!((center - if i < 9 { 20. } else { 140. }).abs() < 1.);
        }
    }
    assert_eq!(labels[9].1[0], 54.);
    assert_eq!(labels[9].1[1], 436.);
    assert_eq!(labels[12].1[1], 292.);
    assert!(scene.size[1] > scene.size[0] * 1.6);
    assert!((labels[9].1[2] - 216.).abs() < 2.);
    assert!(
        skin.double_click_file
            .as_ref()
            .is_some_and(|p| p.ends_with("Variables.inc"))
    );
    let may = Local
        .with_ymd_and_hms(2027, 5, 3, 7, 9, 0)
        .single()
        .unwrap();
    let next = skin.render_at(&Data::default(), &Style::default(), &may);
    let next_labels: Vec<_> = next
        .ops
        .iter()
        .filter_map(|Draw(_, _, ink)| match ink {
            Ink::Text(s, ..) => Some(s.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        next_labels,
        [
            "0", "3", "M", "A", "Y", "2", "0", "2", "7", "07:09", "M", "O", "N"
        ]
    );
    Ok(())
}

#[test]
fn squareplayer_variants() -> anyhow::Result<()> {
    use crate::{
        graphics::Graphics,
        native::{self, Window},
    };
    let library = crate::settings::library_path();
    let dir = library.join("SquarePlayer");
    if !dir.is_dir() {
        return Ok(());
    }
    native::init()?;
    let graphics = Graphics::new()?;
    let mut win = Window::create(false, [0, 0])?;
    let mut data = Data {
        track: "A test title".into(),
        artist: "Test artist".into(),
        playing: true,
        shuffled: true,
        position: 72.,
        duration: 180.,
        spectrum: std::array::from_fn(|i| (i % 6 + 1) as f32 / 6.),
        ..Default::default()
    };
    for n in 1..=5 {
        let file = dir.join(format!("SquarePlayerS{n}.ini"));
        if !file.is_file() {
            continue;
        }
        let mut skin = Skin::open(Item::file(&file, &library))?;
        let scene = skin.render(&data, &Style::default());
        let player = skin.player.as_ref().expect("3.4 adapter");
        println!(
            "S{n} {:?} {:?} bands {} {:?}",
            scene.size,
            scene.ops[1].0,
            player.bands.len(),
            skin.notes
        );
        assert_eq!(scene.actions.len(), if n == 5 { 3 } else { 5 });
        assert_eq!(player.bands.len(), [0, 20, 10, 10, 250][n - 1]);
        assert!(
            scene
                .ops
                .iter()
                .any(|d| matches!(&d.2,Ink::PlayerImage(path,_) if path.ends_with("pause.png")))
        );
        for (_, cmd) in &scene.actions {
            assert!(skin.bang(cmd).is_some());
        }
        if n == 3 {
            assert_eq!(scene.ops[1].0, [22.5, 22.5, 135., 135.]);
        }
        win.fit(&graphics, scene.size, 1., false)?;
        let surf = win.surf.as_mut().unwrap();
        surf.start();
        surf.paint(&scene.ops, win.scale, 0., 0., 1.)?;
        surf.snapshot(&format!("target/player{n}.png"))?;
        data.playing = false;
        let paused = skin.render(&data, &Style::default());
        assert!(
            paused
                .ops
                .iter()
                .any(|d| matches!(&d.2,Ink::PlayerImage(path,_) if path.ends_with("play.png")))
        );
        data.playing = true;
    }
    Ok(())
}
#[test]
fn scroll_settles_and_clamps() {
    let mut ui = crate::ui::Ui::new(&crate::settings::Settings::default());
    ui.limit = 5.;
    ui.wheel(-120.);
    assert!(ui.animate(false, 0.016));
    assert!(ui.scroll > 0. && ui.scroll < 3.);
    ui.wheel(-240.);
    for _ in 0..80 {
        ui.animate(false, 0.016);
    }
    assert_eq!(ui.scroll, 5.);
    ui.wheel(480.);
    assert_eq!(ui.target, 0.);
}

#[test]
fn installed_scenes() -> anyhow::Result<()> {
    use crate::{
        graphics::Graphics,
        native::{self, Window},
    };
    native::init()?;
    let root = crate::settings::library_path();
    let g = Graphics::new()?;
    let mut win = Window::create_surface(false, [0, 0], true)?;
    let cover = root.join(r"NebrutalismPlayer\@Resources\cover\Default.png");
    std::fs::create_dir_all("target/checks")?;
    let sample = Data {
        track: "A test title".into(),
        artist: "Test artist".into(),
        playing: true,
        duration: 185.,
        position: 72.,
        art: cover.exists().then_some(cover),
        battery: Some(70.),
        ..Default::default()
    };
    for (n, item) in scan(&root).into_iter().enumerate() {
        let suite = item.name.split(" / ").next().unwrap();
        if !matches!(
            suite,
            "Brew"
                | "Simple Clock 2.0"
                | "Elegant Music Player"
                | "NebrutalismPlayer"
                | "Urban Clock 1"
                | "Frost"
        ) || (suite == "Frost" && item.name != "Frost / Frost")
        {
            continue;
        }
        let mut skin = match Skin::open(item.clone()) {
            Ok(s) => s,
            Err(e) => {
                println!("{n} {}: {e}", item.name);
                continue;
            }
        };
        let scene = skin.render(&sample, &Style::default());
        println!(
            "{n} {} {:?} {} {:?}",
            item.name,
            scene.size,
            scene.ops.len(),
            skin.notes.iter().take(7).collect::<Vec<_>>()
        );
        if scene.ops.is_empty() {
            continue;
        }
        win.fit(&g, scene.size, 1., false)?;
        let surf = win.surf.as_mut().unwrap();
        surf.start();
        surf.paint(&scene.ops, win.scale, 0., 0., 1.)?;
        surf.snapshot(&format!("target/checks/skin{n}.png"))?;
    }
    Ok(())
}
#[test]
fn player_state_and_shape() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("rw-state-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let path = dir.join("player.ini");
    std::fs::write(
        &path,
        r#"[Variables] ; inline comment
Size=120
[Track]
Measure=Plugin
Plugin=NowPlaying.dll
PlayerType=Title
Substitute="":"Unknown"
[Duration]
Measure=NowPlaying
PlayerType=Duration
[Progress]
Measure=NowPlaying
PlayerType=Progress
[State]
Measure=NowPlaying
PlayerType=State
IfCondition=State=1
IfTrueAction=[!HideMeterGroup Play]
IfCondition2=State=2
IfTrueAction2=[!ShowMeterGroup Play]
[Label]
Meter=String
Group=Play
Text=%1 %2
MeasureName=Track
MeasureName2=Duration
[Bar]
Meter=Shape
Shape=Rectangle 0,0,(#Size#*[Progress]/100),8 | StrokeWidth 2 | Stroke Color 10,20,30
Shape2=Ellipse 5,5,3 | StrokeWidth 0
"#,
    )?;
    let mut s = Skin::open(Item::file(&path, &dir))?;
    let mut d = Data {
        duration: 120.,
        position: 60.,
        ..Default::default()
    };
    let draw = |s: &mut Skin, d: &Data| s.render(d, &Style::default());
    let a = draw(&mut s, &d);
    assert!(
        a.ops
            .iter()
            .any(|op| matches!(&op.2,Ink::Text(t,..) if t=="Unknown 2:00"))
    );
    assert!(
        a.ops
            .iter()
            .any(|op| matches!(op, Draw([_, _, 60., 8.], 0x0a141eff, Ink::Outline(_, 2.))))
    );
    assert!(
        a.ops
            .iter()
            .any(|op| matches!(op, Draw([_, _, 6., 6.], _, Ink::Oval)))
    );
    d.track = "Test".into();
    d.playing = true;
    assert_eq!(draw(&mut s, &d).ops.len(), 3);
    d.playing = false;
    assert_eq!(draw(&mut s, &d).ops.len(), 4);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
