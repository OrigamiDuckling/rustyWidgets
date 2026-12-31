//! Windows counters. Slow providers are sampled on a worker, shared between all windows.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};
use windows::{
    Media::Control::*,
    Win32::{
        Foundation::*,
        Media::Audio::{Endpoints::*, *},
        NetworkManagement::IpHelper::*,
        Storage::FileSystem::*,
        System::{Com::*, Performance::*, Power::*, SystemInformation::*, Threading::*},
        UI::Shell::*,
    },
    core::*,
};
#[derive(Clone, Default)]
pub struct Data {
    pub weather: String,
    pub cores: Vec<f32>,
    pub temp: Option<u32>,
    pub cpu: f64,
    pub ram: (f64, f64),
    pub swap: (f64, f64),
    pub battery: Option<f64>,
    pub net: (f64, f64),
    pub bin: (f64, f64),
    pub gpu: Option<f64>,
    pub vram: Option<f64>,
    pub disk: Option<f64>,
    pub audio: Option<f64>,
    pub playing: bool,
    pub repeat: i32,
    pub shuffled: bool,
    pub position: f64,
    pub duration: f64,
    pub spectrum: [f32; 25],
    pub track: String,
    pub artist: String,
    pub art: Option<std::path::PathBuf>,
}
pub fn uptime() -> u64 {
    unsafe { GetTickCount64() / 1000 }
}
pub fn drive(s: &str) -> Option<(f64, f64)> {
    let s = s.trim_end_matches(['\\', '/']);
    if s.len() != 2 || !s.as_bytes()[0].is_ascii_alphabetic() || !s.ends_with(':') {
        return None;
    }
    let mut total = 0;
    let mut free = 0;
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(format!("{s}\\")),
            None,
            Some(&mut total),
            Some(&mut free),
        )
        .ok()?;
    }
    Some((free as f64, total as f64))
}
fn times() -> (u64, u64) {
    let (mut a, mut b, mut c) = Default::default();
    let long = |x: FILETIME| ((x.dwHighDateTime as u64) << 32) | x.dwLowDateTime as u64;
    unsafe {
        let _ = GetSystemTimes(Some(&mut a), Some(&mut b), Some(&mut c));
    }
    (long(a), long(b) + long(c))
}
fn network() -> (u64, u64) {
    let mut p = std::ptr::null_mut();
    let mut pair = (0, 0);
    // IP Helper owns this variable-length table until FreeMibTable.
    unsafe {
        if GetIfTable2(&mut p).is_ok() && !p.is_null() {
            for row in std::slice::from_raw_parts((*p).Table.as_ptr(), (*p).NumEntries as usize) {
                if row.OperStatus.0 == 1 && row.Type != 24 && row.Type != 131 {
                    pair.0 += row.InOctets;
                    pair.1 += row.OutOctets;
                }
            }
            FreeMibTable(p.cast());
        }
    }
    pair
}
#[derive(Default)]
struct Counters {
    query: PDH_HQUERY,
    handles: Vec<PDH_HCOUNTER>,
}
impl Drop for Counters {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}
impl Counters {
    fn open() -> Self {
        let mut c = Self::default();
        unsafe {
            if PdhOpenQueryW(None, 0, &mut c.query) == 0 {
                for name in [
                    r"\GPU Engine(*)\Utilization Percentage",
                    r"\GPU Adapter Memory(*)\Dedicated Usage",
                    r"\PhysicalDisk(_Total)\Disk Bytes/sec",
                ] {
                    let mut h = PDH_HCOUNTER::default();
                    PdhAddEnglishCounterW(c.query, &HSTRING::from(name), 0, &mut h);
                    c.handles.push(h);
                }
            }
        }
        c
    }
    fn sample(&self, d: &mut Data) {
        unsafe {
            if self.handles.len() != 3 || PdhCollectQueryData(self.query) != 0 {
                return;
            }
            let mut v = PDH_FMT_COUNTERVALUE::default();
            if PdhGetFormattedCounterValue(self.handles[2], PDH_FMT_DOUBLE, None, &mut v) == 0 {
                d.disk = Some(v.Anonymous.doubleValue)
            }
            for (idx, h) in self.handles.iter().take(2).enumerate() {
                let (mut size, mut n) = (0, 0);
                PdhGetFormattedCounterArrayW(*h, PDH_FMT_DOUBLE, &mut size, &mut n, None);
                if size == 0 || size > 8 << 20 {
                    continue;
                }
                // Allocate an aligned PDH buffer. Counter names point into this same allocation.
                let mut buf = vec![
                    PDH_FMT_COUNTERVALUE_ITEM_W::default();
                    (size as usize)
                        .div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())
                ];
                if PdhGetFormattedCounterArrayW(
                    *h,
                    PDH_FMT_DOUBLE,
                    &mut size,
                    &mut n,
                    Some(buf.as_mut_ptr()),
                ) != 0
                {
                    continue;
                }
                let mut engines = HashMap::<String, f64>::new();
                for row in buf.iter().take(n as usize) {
                    if row.FmtValue.CStatus > 1 {
                        continue;
                    }
                    let name = row.szName.to_string().unwrap_or_default();
                    let group = name.split_once("luid_").map_or(name.as_str(), |x| x.1);
                    *engines.entry(group.to_string()).or_default() +=
                        row.FmtValue.Anonymous.doubleValue;
                }
                if idx == 0 {
                    d.gpu = engines
                        .values()
                        .copied()
                        .reduce(f64::max)
                        .map(|x| x.min(100.))
                } else if !engines.is_empty() {
                    d.vram = Some(engines.values().sum())
                }
            }
        }
    }
}
pub const SPECTRUM: u16 = 256;
pub const TEMP: u16 = 32;
pub const WEATHER: u16 = 64;
pub const SYSTEM: u16 = 128;
pub const NET: u16 = 1;
pub const GPU: u16 = 2;
pub const MEDIA: u16 = 4;
pub const AUDIO: u16 = 8;
pub const BIN: u16 = 16;
pub struct Monitor {
    pub data: Arc<Mutex<Data>>,
    dir: std::path::PathBuf,
    tx: std::sync::OnceLock<mpsc::SyncSender<(u16, String)>>,
}
impl Monitor {
    pub fn start(dir: std::path::PathBuf) -> Self {
        let data = Arc::new(Mutex::new(Data::default()));
        Self {
            data,
            dir,
            tx: Default::default(),
        }
    }
    fn worker(&self) -> mpsc::SyncSender<(u16, String)> {
        let shared = self.data.clone();
        let dir = self.dir.clone();
        let (tx, rx) = mpsc::sync_channel::<(u16, String)>(2);
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let mut d = Data::default();
            let mut cpu = times();
            let mut last = Instant::now();
            let mut net = None;
            let mut nv = None;
            let mut counters = None;
            let mut sound = None;
            let mut spectrum = None;
            let mut retry = Instant::now();
            let mut media = None;
            let mut slow = None;
            loop {
                let (mask, cmd) = match rx.recv_timeout(std::time::Duration::from_millis(750)) {
                    Ok(pair) => pair,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(_) => {
                        spectrum = None;
                        sound = None;
                        media = None;
                        nv = None;
                        counters = None;
                        net = None;
                        let Ok(pair) = rx.recv() else {
                            break;
                        };
                        pair
                    }
                };
                if mask & SPECTRUM != 0 {
                    if spectrum.is_none() && Instant::now() >= retry {
                        spectrum = crate::spectrum::Output::start().ok();
                        retry = Instant::now() + std::time::Duration::from_secs(5);
                    }
                    if let Some(output) = &mut spectrum
                        && output.sample(&mut d.spectrum).is_err()
                    {
                        spectrum = None;
                        d.spectrum.fill(0.);
                    }
                } else if cmd.is_empty() {
                    spectrum = None;
                    d.spectrum.fill(0.);
                }
                unsafe {
                    if mask & AUDIO != 0 {
                        let meter =
                            sound.get_or_insert_with(|| -> Option<IAudioMeterInformation> {
                                let e: IMMDeviceEnumerator =
                                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
                                e.GetDefaultAudioEndpoint(eRender, eMultimedia)
                                    .ok()?
                                    .Activate(CLSCTX_ALL, None)
                                    .ok()
                            });
                        d.audio = meter
                            .as_ref()
                            .and_then(|m| m.GetPeakValue().ok())
                            .map(f64::from);
                        if d.audio.is_none() {
                            sound = None
                        }
                    } else {
                        sound = None
                    }
                    if last.elapsed().as_millis() > 350 || d.ram.1 == 0. || !cmd.is_empty() {
                        let now = times();
                        let dt = now.1.saturating_sub(cpu.1);
                        if dt > 0 {
                            d.cpu = (100. - 100. * now.0.saturating_sub(cpu.0) as f64 / dt as f64)
                                .clamp(0., 100.);
                        }
                        cpu = now;
                        let mut m = MEMORYSTATUSEX {
                            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                            ..Default::default()
                        };
                        if GlobalMemoryStatusEx(&mut m).is_ok() {
                            d.ram = (
                                (m.ullTotalPhys - m.ullAvailPhys) as f64,
                                m.ullTotalPhys as f64,
                            );
                            d.swap = (
                                (m.ullTotalPageFile - m.ullAvailPageFile) as f64,
                                m.ullTotalPageFile as f64,
                            );
                        }
                        let mut b = SYSTEM_POWER_STATUS::default();
                        d.battery = GetSystemPowerStatus(&mut b)
                            .ok()
                            .filter(|_| b.BatteryLifePercent <= 100)
                            .map(|_| b.BatteryLifePercent as f64);
                        if mask & NET != 0 {
                            let now = network();
                            if let Some((a, b)) = net {
                                let t = last.elapsed().as_secs_f64().max(0.001);
                                d.net = (
                                    now.0.saturating_sub(a) as f64 / t,
                                    now.1.saturating_sub(b) as f64 / t,
                                );
                            }
                            net = Some(now)
                        } else {
                            net = None
                        }
                        if mask & TEMP != 0 {
                            d.cores = crate::providers::core_temps();
                        }
                        if mask & (TEMP | GPU) != 0 {
                            d.temp = nv
                                .get_or_insert_with(crate::providers::Nvidia::open)
                                .as_ref()
                                .and_then(|n| n.degrees())
                        } else {
                            nv = None
                        }
                        if mask & GPU != 0 {
                            counters.get_or_insert_with(Counters::open).sample(&mut d);
                            if let Some((gpu, mem)) =
                                nv.as_ref().and_then(|a| a.as_ref()).and_then(|n| n.load())
                            {
                                d.gpu = Some(gpu);
                                d.vram = Some(mem)
                            }
                        } else {
                            counters = None
                        }
                        if mask & BIN != 0
                            && slow.is_none_or(|t: Instant| t.elapsed().as_secs() > 4)
                        {
                            let mut q = SHQUERYRBINFO {
                                cbSize: size_of::<SHQUERYRBINFO>() as u32,
                                ..Default::default()
                            };
                            if SHQueryRecycleBinW(None, &mut q).is_ok() {
                                d.bin = (q.i64NumItems as f64, q.i64Size as f64)
                            }
                            slow = Some(Instant::now());
                        }
                        if mask & MEDIA != 0 || !cmd.is_empty() {
                            let manager = media.get_or_insert_with(|| {
                                GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                                    .and_then(|op| op.join())
                                    .ok()
                            });
                            if let Some(session) =
                                manager.as_ref().and_then(|m| m.GetCurrentSession().ok())
                            {
                                use windows::Media::MediaPlaybackAutoRepeatMode as Repeat;
                                if let Ok(info) = session.GetPlaybackInfo() {
                                    d.playing=info.PlaybackStatus().ok()==Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
                                    d.shuffled = info
                                        .IsShuffleActive()
                                        .and_then(|v| v.Value())
                                        .unwrap_or_default();
                                    d.repeat = info
                                        .AutoRepeatMode()
                                        .and_then(|v| v.Value())
                                        .map_or(0, |v| v.0);
                                }
                                d.duration = 0.;
                                d.position = 0.;
                                if let Ok(t) = session.GetTimelineProperties() {
                                    let seconds =
                                        |v: windows::Foundation::TimeSpan| v.Duration as f64 / 1e7;
                                    let start = t.StartTime().map_or(0., seconds);
                                    d.duration = (t.EndTime().map_or(0., seconds) - start).max(0.);
                                    d.position = (t.Position().map_or(0., seconds) - start)
                                        .clamp(0., d.duration);
                                }
                                match cmd.as_str() {
                                    "shuffle" => {
                                        let _ = session
                                            .TryChangeShuffleActiveAsync(!d.shuffled)
                                            .and_then(|op| op.join());
                                    }
                                    "repeat" => {
                                        let _ = session
                                            .TryChangeAutoRepeatModeAsync(match d.repeat {
                                                0 => Repeat::List,
                                                2 => Repeat::Track,
                                                _ => Repeat::None,
                                            })
                                            .and_then(|op| op.join());
                                    }
                                    "playpause" => {
                                        let _ = session
                                            .TryTogglePlayPauseAsync()
                                            .and_then(|op| op.join());
                                    }
                                    "next" => {
                                        let _ = session.TrySkipNextAsync().and_then(|op| op.join());
                                    }
                                    "previous" => {
                                        let _ =
                                            session.TrySkipPreviousAsync().and_then(|op| op.join());
                                    }
                                    _ => {
                                        let _ = session
                                            .TryGetMediaPropertiesAsync()
                                            .and_then(|op| op.join())
                                            .and_then(|p| {
                                                let title = p.Title()?.to_string();
                                                let artist = p.Artist()?.to_string();
                                                if title != d.track || artist != d.artist {
                                                    let old = d.art.take();
                                                    d.art = artwork(&p, &dir).ok();
                                                    if let Some(prev) = old
                                                        && Some(&prev) != d.art.as_ref()
                                                    {
                                                        let _ = std::fs::remove_file(prev);
                                                    }
                                                    d.artist = artist;
                                                    d.track = title;
                                                }
                                                Ok(())
                                            });
                                    }
                                };
                            } else {
                                d.playing = false;
                                d.duration = 0.;
                                d.position = 0.;
                                d.repeat = 0;
                                d.shuffled = false;
                                d.track = "No media session".into();
                                d.artist.clear();
                                d.art = None;
                            }
                        } else {
                            media = None
                        }
                        last = Instant::now();
                    }
                }
                if let Ok(mut a) = shared.lock() {
                    d.weather.clone_from(&a.weather);
                    *a = d.clone()
                }
            }
        });
        tx
    }
    pub fn weather(&self, coords: String) {
        let shared = self.data.clone();
        std::thread::spawn(move || {
            let msg =
                crate::providers::weather(&coords).unwrap_or_else(|| "Weather unavailable".into());
            if let Ok(mut d) = shared.lock() {
                d.weather = msg
            }
        });
    }
    pub fn request(&self, mask: u16, cmd: &str) {
        let _ = self
            .tx
            .get_or_init(|| self.worker())
            .try_send((mask, cmd.into()));
    }
}
fn artwork(
    p: &GlobalSystemMediaTransportControlsSessionMediaProperties,
    dir: &std::path::Path,
) -> Result<std::path::PathBuf> {
    use windows::Storage::Streams::*;
    let stream = p.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    if size == 0 || size > 5_000_000 {
        return Err(Error::from_hresult(E_FAIL));
    }
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let n = reader.LoadAsync(size as u32)?.join()?;
    let mut buf = vec![0; n as usize];
    reader.ReadBytes(&mut buf)?;
    let file = dir.join(format!("cover-{}.img", uptime()));
    std::fs::write(&file, buf).map_err(|_| Error::from_hresult(E_FAIL))?;
    Ok(file)
}
