use std::ffi::c_void;
use windows::{
    Win32::{Foundation::*, Networking::WinHttp::*, System::LibraryLoader::*},
    core::*,
};
struct Http(*mut c_void);
impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_null() {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}
pub fn weather(coords: &str) -> Option<String> {
    let (a, b) = coords.split_once(',')?;
    let a = a.trim().parse::<f64>().ok()?;
    let b = b.trim().parse::<f64>().ok()?;
    if a.abs() > 90. || b.abs() > 180. || !a.is_finite() || !b.is_finite() {
        return None;
    }
    let path = HSTRING::from(format!(
        "/v1/forecast?latitude={a}&longitude={b}&current=temperature_2m,wind_speed_10m"
    ));
    // Fixed HTTPS endpoint, validated numeric input, bounded response. Separate from skin scripting.
    unsafe {
        let session = Http(WinHttpOpen(
            w!("rustyWidgets/0.1"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            None,
            None,
            0,
        ));
        if session.0.is_null() {
            return None;
        }
        WinHttpSetTimeouts(session.0, 3000, 3000, 5000, 5000).ok()?;
        let conn = Http(WinHttpConnect(session.0, w!("api.open-meteo.com"), 443, 0));
        if conn.0.is_null() {
            return None;
        }
        let req = Http(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            &path,
            None,
            None,
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            return None;
        }
        WinHttpSendRequest(req.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).ok()?;
        let mut bytes = vec![];
        let mut tmp = [0u8; 4096];
        let mut n = 0;
        while bytes.len() < 65536 {
            WinHttpReadData(req.0, tmp.as_mut_ptr().cast(), 4096, &mut n).ok()?;
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&tmp[..n as usize]);
        }
        let data: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        let c = &data["current"];
        Some(format!(
            "{:.1} °C   ·   {:.0} km/h",
            c["temperature_2m"].as_f64()?,
            c["wind_speed_10m"].as_f64()?
        ))
    }
}
pub struct Nvidia(
    HMODULE,
    *mut c_void,
    unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32,
    unsafe extern "C" fn() -> i32,
);
impl Nvidia {
    // NVML is optional. Only load the system copy and hold it until shutdown.
    pub fn open() -> Option<Self> {
        unsafe {
            let module = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let load = || {
                let init = std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    unsafe extern "C" fn() -> i32,
                >(GetProcAddress(module, s!("nvmlInit_v2"))?);
                let get = std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    unsafe extern "C" fn(u32, *mut *mut c_void) -> i32,
                >(GetProcAddress(
                    module,
                    s!("nvmlDeviceGetHandleByIndex_v2"),
                )?);
                let temp =
                    std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32,
                    >(GetProcAddress(module, s!("nvmlDeviceGetTemperature"))?);
                let stop = std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    unsafe extern "C" fn() -> i32,
                >(GetProcAddress(module, s!("nvmlShutdown"))?);
                let mut device = std::ptr::null_mut();
                if init() != 0 {
                    return None;
                }
                if get(0, &mut device) != 0 {
                    stop();
                    return None;
                }
                Some(Self(module, device, temp, stop))
            };
            let r = load();
            if r.is_none() {
                let _ = FreeLibrary(module);
            }
            r
        }
    }
    pub fn degrees(&self) -> Option<u32> {
        let mut deg = 0;
        unsafe { ((self.2)(self.1, 0, &mut deg) == 0).then_some(deg) }
    }
}
impl Drop for Nvidia {
    fn drop(&mut self) {
        unsafe {
            (self.3)();
            let _ = FreeLibrary(self.0);
        }
    }
}
impl Nvidia {
    pub fn load(&self) -> Option<(f64, f64)> {
        // NVML v1 memory struct = total, free, used (bytes), utilization = GPU, memory (%).
        unsafe {
            let usage = std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "C" fn(*mut c_void, *mut u32) -> i32,
            >(GetProcAddress(self.0, s!("nvmlDeviceGetUtilizationRates"))?);
            let memory = std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "C" fn(*mut c_void, *mut u64) -> i32,
            >(GetProcAddress(self.0, s!("nvmlDeviceGetMemoryInfo"))?);
            let mut u = [0u32; 2];
            let mut m = [0u64; 3];
            if usage(self.1, u.as_mut_ptr()) == 0 && memory(self.1, m.as_mut_ptr()) == 0 {
                Some((u[0] as f64, m[2] as f64))
            } else {
                None
            }
        }
    }
}
// Read the packed 4-byte prefix of Core Temp's optional read-only shared mapping.
pub fn core_temps() -> Vec<f32> {
    use windows::Win32::System::{Memory::*, Threading::*};
    unsafe {
        let Ok(handle) = OpenFileMappingW(FILE_MAP_READ.0, false, w!("CoreTempMappingObjectEx"))
        else {
            return vec![];
        };
        let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 2688);
        let _ = CloseHandle(handle);
        if view.Value.is_null() {
            return vec![];
        }
        let mut bytes = [0u8; 2688];
        let mut copied = false;
        if let Ok(lock) = CreateMutexW(None, false, w!("CoreTempMutexObject")) {
            if matches!(WaitForSingleObject(lock, 8), WAIT_OBJECT_0 | WAIT_ABANDONED) {
                // The view length is checked by MapViewOfFile. No reference into it outlives the mutex.
                for (i, v) in bytes.iter_mut().enumerate() {
                    *v = view.Value.cast::<u8>().add(i).read_volatile()
                }
                copied = true;
                let _ = ReleaseMutex(lock);
            }
            let _ = CloseHandle(lock);
        }
        let _ = UnmapViewOfFile(view);
        if !copied {
            return vec![];
        }
        parse_temps(&bytes)
    }
}
fn parse_temps(bytes: &[u8; 2688]) -> Vec<f32> {
    let u = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    let count = u(1536).saturating_mul(u(1540));
    if count == 0 || count > 256 || bytes[2685] != 0 {
        return vec![];
    }
    (0..count as usize)
        .map(|i| {
            let v = f32::from_bits(u(1544 + 4 * i));
            if bytes[2684] == 1 { (v - 32.) / 1.8 } else { v }
        })
        .filter(|v| (-60.0..=180.).contains(v))
        .collect()
}
#[test]
fn temp_buffers() {
    let mut raw = [0; 2688];
    raw[1536] = 1;
    raw[1540] = 1;
    raw[1544..1548].copy_from_slice(&104f32.to_le_bytes());
    raw[2684] = 1;
    assert_eq!(parse_temps(&raw), vec![40.]);
    raw[2685] = 1;
    assert!(parse_temps(&raw).is_empty());
}
