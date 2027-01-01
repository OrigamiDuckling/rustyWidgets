//! Thread-local message queue avoids borrowing the Rust app during re-entrant Windows callbacks.
use crate::{
    graphics::{Graphics, Surface},
    runtime::{Rect, Style},
};
use std::{cell::RefCell, collections::VecDeque, path::PathBuf};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Com::*, LibraryLoader::*},
        UI::{
            Controls::Dialogs::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::*,
};
pub const UI_ZOOM: u32 = WM_APP + 27;
fn zoom_step(key: usize) -> Option<isize> {
    match VIRTUAL_KEY(key as u16) {
        VK_ADD | VK_OEM_PLUS => Some(1),
        VK_SUBTRACT | VK_OEM_MINUS => Some(-1),
        _ => None,
    }
}
thread_local! { static INTERACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
pub const TRAY: u32 = WM_APP + 10;
pub const POINTER_LEAVE: u32 = 0x02A3; // WM_MOUSELEAVE
pub fn track_leave(h: HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    // USER32 copies this request synchronously for our window.
    unsafe {
        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: h,
            dwHoverTime: 0,
        });
    }
}
pub type Event = (HWND, u32, usize, isize);
thread_local! {static EVENTS:RefCell<VecDeque<Event>>=RefCell::default();}
fn manager_scale(width: f32, height: f32, dpi: f32, zoom: f32) -> f32 {
    let base = (width / crate::ui::SIZE[0])
        .min(height / crate::ui::SIZE[1])
        .min(dpi);
    (base * zoom).min(width / 780.).min(height / 448.).max(0.01)
}
fn frame_hit(x: f32, y: f32, width: f32, height: f32, scale: f32, maximized: bool) -> u32 {
    // Keep the entire caption button strip clickable through the resize border.
    if x >= width - 3. * crate::ui::CAP_WIDTH * scale && y < crate::ui::CAP_HEIGHT * scale {
        return HTCLIENT;
    }
    let edge = 6. * scale;
    let corner = 12. * scale;
    if !maximized && (y < edge || y >= height - edge || x < edge || x >= width - edge) {
        return match (
            x < corner,
            x >= width - corner,
            y < corner,
            y >= height - corner,
        ) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            (true, _, _, _) => HTLEFT,
            _ => HTRIGHT,
        };
    }
    if y < 60. * scale && x >= 58. * scale && x < width - 106. * scale {
        HTCAPTION
    } else {
        HTCLIENT
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let manager = GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0;
        match msg {
            // Keep the entire popup client-drawn. DefWindowProc handles native
            // sizing, title drag, snapping and double-click via these hit codes.
            WM_NCCALCSIZE if manager => return LRESULT(0),
            WM_GETMINMAXINFO if manager => {
                // Windows owns this structure for the duration of this message.
                if let Some(info) = (l.0 as *mut MINMAXINFO).as_mut() {
                    let mut monitor = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut monitor)
                        .as_bool()
                    {
                        let work = monitor.rcWork;
                        let screen = monitor.rcMonitor;
                        info.ptMaxPosition = POINT {
                            x: work.left - screen.left,
                            y: work.top - screen.top,
                        };
                        info.ptMaxSize = POINT {
                            x: work.right - work.left,
                            y: work.bottom - work.top,
                        };
                        let dpi = GetDpiForWindow(h).max(96) as f32 / 96.;
                        info.ptMinTrackSize = POINT {
                            x: (((740. * dpi) as i32).min(1280)).min(info.ptMaxSize.x),
                            y: (((504. * dpi) as i32).min(720)).min(info.ptMaxSize.y),
                        };
                    }
                }
                return LRESULT(0);
            }
            WM_NCHITTEST if manager => {
                let mut r = RECT::default();
                if GetWindowRect(h, &mut r).is_ok() {
                    let x = l.0 as i16 as i32 - r.left;
                    let y = (l.0 >> 16) as i16 as i32 - r.top;
                    let width = (r.right - r.left) as f32;
                    let height = (r.bottom - r.top) as f32;
                    let zoom = GetWindowLongPtrW(h, GWLP_USERDATA).max(100) as f32 / 100.;
                    let scale = manager_scale(width, height, GetDpiForWindow(h) as f32 / 96., zoom);
                    return LRESULT(frame_hit(
                        x as f32,
                        y as f32,
                        width,
                        height,
                        scale,
                        IsZoomed(h).as_bool(),
                    ) as isize);
                }
            }
            WM_MOUSEACTIVATE
                if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 =>
            {
                return LRESULT(MA_NOACTIVATE as isize);
            }
            WM_WINDOWPOSCHANGING
                if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 =>
            {
                // Windows lends a writable WINDOWPOS for this synchronous notification.
                // Desktop placement explicitly uses SWP_NOSENDCHANGING.
                if let Some(position) = (l.0 as *mut WINDOWPOS).as_mut() {
                    position.flags |= SWP_NOZORDER | SWP_NOACTIVATE;
                }
                return LRESULT(0);
            }
            WM_ENTERSIZEMOVE if manager => INTERACTIVE.set(true),
            WM_EXITSIZEMOVE if manager => {
                INTERACTIVE.set(false);
                EVENTS.with_borrow_mut(|q| q.push_back((h, WM_SIZE, 0, 0)));
            }
            WM_SIZE
                if manager
                    && w.0 != SIZE_MINIMIZED as usize
                    && INTERACTIVE.get()
                    && crate::app::resize_frame(h) =>
            {
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(h), None);
                return LRESULT(0);
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                EVENTS.with_borrow_mut(|q| q.push_back((h, WM_DISPLAYCHANGE, 0, 0)));
            }
            WM_DPICHANGED => {
                EVENTS.with_borrow_mut(|q| q.push_back((h, WM_DISPLAYCHANGE, 0, 0)));
                let r = *(l.0 as *const RECT);
                let _ = SetWindowPos(
                    h,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            WM_NCHITTEST if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0 => {
                return LRESULT(HTTRANSPARENT as isize);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP | WM_RBUTTONUP | WM_MOUSEMOVE
            | POINTER_LEAVE | WM_MOUSEWHEEL | WM_CHAR | WM_KEYDOWN | WM_CLOSE | WM_DROPFILES
            | WM_SIZE | WM_EXITSIZEMOVE | WM_CAPTURECHANGED | TRAY | WM_APP => {
                EVENTS.with_borrow_mut(|q| {
                    if msg == WM_MOUSEMOVE && q.back().is_some_and(|p| p.1 == msg && p.0 == h) {
                        q.pop_back();
                    }
                    q.push_back((h, msg, w.0, l.0));
                });
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(h, msg, w, l)
    }
}
pub fn next() -> Option<Event> {
    EVENTS.with_borrow_mut(|q| q.pop_front())
}
pub fn pump(wait: u32) {
    unsafe {
        if EVENTS.with_borrow(|q| q.is_empty()) {
            MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
        let mut msg = MSG::default();
        for _ in 0..250 {
            if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                break;
            }
            // Consume the shortcut before TranslateMessage can type into a text field.
            if msg.message == WM_KEYDOWN
                && GetKeyState(VK_CONTROL.0 as i32) < 0
                && GetKeyState(VK_MENU.0 as i32) >= 0
                && let Some(step) = zoom_step(msg.wParam.0)
                && GetWindowLongPtrW(msg.hwnd, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0
            {
                EVENTS.with_borrow_mut(|q| q.push_back((msg.hwnd, UI_ZOOM, 0, step)));
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
pub fn init() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let klass = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: w!("RustyWidgetsSurface"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(GetModuleHandleW(None)?.into()), PCWSTR(1usize as _))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))?,
            ..Default::default()
        };
        if RegisterClassW(&klass) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(Error::from_thread());
        }
        Ok(())
    }
}
// Only the fixed HTTPS destinations in the site directory can be opened.
pub fn open_site(owner: HWND, index: usize) -> anyhow::Result<()> {
    let site = crate::sites::SITES
        .get(index)
        .ok_or_else(|| anyhow::anyhow!("Unknown site"))?;
    let url = HSTRING::from(site.url);
    // ShellExecute borrows these strings during the call. No shell command or download.
    let status = unsafe { ShellExecuteW(Some(owner), w!("open"), &url, None, None, SW_SHOWNORMAL) };
    anyhow::ensure!(
        status.0 as isize > 32,
        "Default browser could not open {}",
        site.name
    );
    Ok(())
}
fn build_tag() -> HSTRING {
    HSTRING::from(concat!("rustyWidgets.build.", env!("RW_VERSION")))
}
pub fn existing() -> bool {
    unsafe {
        if let Ok(h) = FindWindowW(w!("RustyWidgetsSurface"), w!("rustyWidgets")) {
            let _ = PostMessageW(Some(h), WM_APP, WPARAM(0), LPARAM(0));
            if GetPropW(h, &build_tag()).is_invalid() {
                let _ = MessageBoxW(
                    None,
                    w!(
                        "Another version is already running. Choose Exit in its sidebar or tray, then launch this version again."
                    ),
                    w!("rustyWidgets"),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            return true;
        }
        false
    }
}
pub fn tray(h: HWND, add: bool) -> Result<()> {
    unsafe {
        let mut info = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: h,
            uID: 7,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            uCallbackMessage: TRAY,
            hIcon: LoadIconW(Some(GetModuleHandleW(None)?.into()), PCWSTR(1usize as _))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))?,
            ..Default::default()
        };
        for (a, b) in info.szTip.iter_mut().zip("rustyWidgets".encode_utf16()) {
            *a = b
        }
        Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &info).ok()
    }
}
pub fn menu(h: HWND) -> Result<i32> {
    unsafe {
        let m = CreatePopupMenu()?;
        AppendMenuW(m, MF_STRING, 1, w!("Open rustyWidgets"))?;
        AppendMenuW(m, MF_STRING, 2, w!("Exit"))?;
        let p = cursor();
        let _ = SetForegroundWindow(h);
        let choice = TrackPopupMenu(
            m,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            p[0],
            p[1],
            None,
            h,
            None,
        );
        DestroyMenu(m)?;
        Ok(choice.0)
    }
}
pub fn cursor() -> [i32; 2] {
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        [p.x, p.y]
    }
}
pub fn capture(h: HWND, on: bool) {
    unsafe {
        if on {
            let _ = SetCapture(h);
        } else {
            let _ = ReleaseCapture();
        }
    }
}
pub fn pos(h: HWND) -> [i32; 2] {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    [r.left, r.top]
}
pub fn dialog(h: HWND, kind: &str) -> Option<PathBuf> {
    unsafe {
        let mut path = [0u16; 32768];
        let filter = match kind {
            "save" | "load" => "Layout\0*.json\0\0",
            "image" => "Images\0*.png;*.jpg;*.jpeg;*.bmp;*.gif\0\0",
            _ => "Rainmeter\0*.rmskin;*.ini\0\0",
        };
        let list = filter.encode_utf16().collect::<Vec<_>>();
        let save = kind == "save";
        let mut of = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: h,
            lpstrFile: PWSTR(path.as_mut_ptr()),
            nMaxFile: path.len() as u32,
            lpstrFilter: PCWSTR(list.as_ptr()),
            lpstrDefExt: if save { w!("json") } else { PCWSTR::null() },
            Flags: OFN_EXPLORER
                | OFN_NOCHANGEDIR
                | OFN_PATHMUSTEXIST
                | if save {
                    OFN_OVERWRITEPROMPT
                } else {
                    OFN_FILEMUSTEXIST
                },
            ..Default::default()
        };
        let ok = if save {
            GetSaveFileNameW(&mut of)
        } else {
            GetOpenFileNameW(&mut of)
        };
        ok.as_bool().then(|| {
            PathBuf::from(String::from_utf16_lossy(
                &path[..path.iter().position(|v| *v == 0).unwrap_or(0)],
            ))
        })
    }
}
pub fn folder(h: HWND) -> Result<PathBuf> {
    unsafe {
        let picker: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        picker.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        picker.Show(Some(h))?;
        let p = picker.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0.cast()));
        Ok(PathBuf::from(s?))
    }
}
pub fn dropped(l: isize) -> PathBuf {
    unsafe {
        let drop = HDROP(l as _);
        let mut buf = [0u16; 32768];
        let n = DragQueryFileW(drop, 0, Some(&mut buf));
        DragFinish(drop);
        PathBuf::from(String::from_utf16_lossy(&buf[..n as usize]))
    }
}
fn contain(area: RECT, p: [i32; 2], wh: (u32, u32)) -> [i32; 2] {
    [
        p[0].clamp(area.left, (area.right - wh.0 as i32).max(area.left)),
        p[1].clamp(area.top, (area.bottom - wh.1 as i32).max(area.top)),
    ]
}
fn workspace(m: HMONITOR) -> Result<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // User32 fills this caller-owned structure synchronously.
    unsafe { GetMonitorInfoW(m, &mut info).ok()? }
    Ok(info.rcWork)
}
pub struct Window {
    pub h: HWND,
    pub surf: Option<Surface>,
    pub scale: f32,
    pub glass: bool,
    pub layered: bool,
    pub last_radius: f32,
    pub outline: Option<u8>,
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            if self.glass {
                rf_glass::set_opening(self.id(), false);
                rf_glass::detach(self.id());
            }
            self.surf = None;
            let _ = RemovePropW(self.h, &build_tag());
            let _ = DestroyWindow(self.h);
        }
    }
}
pub fn screens() -> i32 {
    unsafe { GetSystemMetrics(SM_CMONITORS) }
}
pub fn desktop() -> [i32; 2] {
    unsafe { [GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)] }
}
impl Window {
    pub fn create(manager: bool, p: [i32; 2]) -> Result<Self> {
        Self::create_surface(manager, p, false)
    }
    pub fn create_surface(manager: bool, p: [i32; 2], layered: bool) -> Result<Self> {
        unsafe {
            let (x, y, w, h) = if manager {
                let area = workspace(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY))?;
                let width = area.right - area.left;
                let height = area.bottom - area.top;
                let w = 1280.min(width);
                let h = 720.min(height);
                (
                    area.left + (width - w) / 2,
                    area.top + (height - h) / 2,
                    w,
                    h,
                )
            } else {
                (p[0], p[1], 32, 32)
            };
            let hw = CreateWindowExW(
                (if layered {
                    WS_EX_LAYERED
                } else {
                    WS_EX_NOREDIRECTIONBITMAP
                }) | if manager {
                    WS_EX_APPWINDOW | WS_EX_ACCEPTFILES
                } else {
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
                },
                w!("RustyWidgetsSurface"),
                if manager {
                    w!("rustyWidgets")
                } else {
                    w!("Desktop widget")
                },
                WS_POPUP
                    | if manager {
                        WS_CAPTION | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME | WS_SYSMENU
                    } else {
                        WINDOW_STYLE(0)
                    },
                x,
                y,
                w,
                h,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            // The foreground and glass shader own all edges. Suppress the
            // automatic Windows 11 border and independent corner mask.
            let border = 0xfffffffeu32;
            let _ =
                DwmSetWindowAttribute(hw, DWMWA_BORDER_COLOR, (&border as *const u32).cast(), 4);
            let _ = DwmSetWindowAttribute(
                hw,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&DWMWCP_DONOTROUND as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
                4,
            );
            if MonitorFromWindow(hw, MONITOR_DEFAULTTONULL).0.is_null() {
                SetWindowPos(
                    hw,
                    None,
                    42,
                    42,
                    0,
                    0,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE,
                )?
            }
            if manager {
                // Use a non-owning marker so launching an upgrade never silently
                // redirects the user into an older manager with different controls.
                let _ = SetPropW(hw, &build_tag(), Some(HANDLE(hw.0)));
            }
            let factor = GetDpiForWindow(hw) as f32 / 96.;
            let scale = manager_scale(w as f32, h as f32, factor, 1.);
            Ok(Self {
                h: hw,
                surf: None,
                scale: if manager { scale } else { factor },
                glass: false,
                layered,
                last_radius: 0.,
                outline: None,
            })
        }
    }
    pub fn viewport(&self) -> [f32; 2] {
        self.surf.as_ref().map_or(crate::ui::SIZE, |s| {
            [s.wh.0 as f32 / self.scale, s.wh.1 as f32 / self.scale]
        })
    }
    pub fn cloak(&self, hide: bool) -> bool {
        // The engine must ignore our own opening cloak while rendering its first frame.
        if hide {
            rf_glass::set_opening(self.id(), true);
        }
        let value = i32::from(hide);
        // DWM copies this BOOL for the current process's manager HWND.
        let ok = unsafe {
            DwmSetWindowAttribute(self.h, DWMWA_CLOAK, (&value as *const i32).cast(), 4).is_ok()
        };
        if !hide || !ok {
            rf_glass::set_opening(self.id(), false);
        }
        ok
    }
    pub fn maximized(&self) -> bool {
        // Query only this live window on its owning thread.
        unsafe { IsZoomed(self.h).as_bool() }
    }
    pub fn radius(&self, requested: f32) -> f32 {
        if self.maximized() { 0. } else { requested }
    }
    pub fn id(&self) -> isize {
        self.h.0 as isize
    }
    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.h).as_bool() && !IsIconic(self.h).as_bool() }
    }
    pub fn show(&self, show: bool, manager: bool) {
        unsafe {
            if show && !manager {
                // Start below applications. App pins the whole group to the desktop
                // immediately after all newly drawn windows have been shown.
                let _ = SetWindowPos(
                    self.h,
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_SHOWWINDOW
                        | SWP_NOACTIVATE
                        | SWP_NOMOVE
                        | SWP_NOSIZE
                        | SWP_NOOWNERZORDER
                        | SWP_NOSENDCHANGING,
                );
                return;
            }
            let _ = ShowWindow(self.h, if !show { SW_HIDE } else { SW_RESTORE });
            if show && manager {
                let _ = SetForegroundWindow(self.h);
            }
        }
    }
    pub fn drag_widget(&self, p: [i32; 2], cursor: [i32; 2]) -> Result<bool> {
        // Select by pointer, so negative origins and crossing a seam work even
        // when the widget is pinned against the previous screen's edge.
        unsafe {
            let target = MonitorFromPoint(
                POINT {
                    x: cursor[0],
                    y: cursor[1],
                },
                MONITOR_DEFAULTTONEAREST,
            );
            let changed = MonitorFromWindow(self.h, MONITOR_DEFAULTTONEAREST) != target;
            let area = workspace(target)?;
            let mut r = RECT::default();
            GetWindowRect(self.h, &mut r)?;
            let wh = (
                (r.right - r.left).min(area.right - area.left) as u32,
                (r.bottom - r.top).min(area.bottom - area.top) as u32,
            );
            let [x, y] = contain(area, p, wh);
            SetWindowPos(
                self.h,
                None,
                x,
                y,
                wh.0 as i32,
                wh.1 as i32,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
            Ok(changed)
        }
    }
    pub fn move_to(&self, p: [i32; 2]) {
        unsafe {
            let _ = SetWindowPos(
                self.h,
                None,
                p[0],
                p[1],
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }
    pub fn effect(&mut self, glass: bool, dark: bool, radius: f32, alpha: f32) {
        self.last_radius = radius;
        if glass {
            let options = rf_glass::GlassOptions {
                cut_corners: true,
                radius_px: Some(radius * self.scale),
                ..rf_glass::GlassOptions::window(dark)
            };
            if !self.glass {
                rf_glass::attach_with(self.id(), options);
            } else {
                rf_glass::set_options(self.id(), options);
            }
            rf_glass::set_effects(
                self.id(),
                rf_glass::GlassEffects {
                    opacity: alpha,
                    outline: self.outline.unwrap_or(0) as f32 / 100.,
                    rim_edges: if self.outline.is_some() {
                        [0.; 4]
                    } else {
                        [1.; 4]
                    },
                    ..Default::default()
                },
            );
        } else if self.glass {
            rf_glass::detach(self.id());
        }
        self.glass = glass;
    }
    pub fn style(&mut self, s: &Style) {
        unsafe {
            let old = GetWindowLongPtrW(self.h, GWL_EXSTYLE);
            let flag = WS_EX_TRANSPARENT.0 as isize;
            SetWindowLongPtrW(
                self.h,
                GWL_EXSTYLE,
                if s.pass { old | flag } else { old & !flag },
            );
            let _ = SetWindowPos(
                self.h,
                None,
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
        }
    }
    pub fn fit(&mut self, g: &Graphics, size: [f32; 2], zoom: f32, manager: bool) -> Result<()> {
        unsafe {
            let dpi = GetDpiForWindow(self.h) as f32 / 96.;
            let wh = if manager {
                let mut r = RECT::default();
                GetClientRect(self.h, &mut r)?;
                // The manager owns GWLP_USERDATA. Keep synchronous caption hit tests
                // in the same logical coordinates as the rendered controls.
                let percent = (zoom * 100.).round() as isize;
                if GetWindowLongPtrW(self.h, GWLP_USERDATA) != percent {
                    SetWindowLongPtrW(self.h, GWLP_USERDATA, percent);
                }
                self.scale = manager_scale(r.right as f32, r.bottom as f32, dpi, zoom);
                (r.right.max(1) as u32, r.bottom.max(1) as u32)
            } else {
                let area = workspace(MonitorFromWindow(self.h, MONITOR_DEFAULTTONEAREST))?;
                let max_w = (area.right - area.left).clamp(1, 4096) as u32;
                let max_h = (area.bottom - area.top).clamp(1, 4096) as u32;
                self.scale = (dpi * zoom)
                    .min(max_w as f32 / size[0].max(1.))
                    .min(max_h as f32 / size[1].max(1.));
                let wh = (
                    ((size[0] * self.scale).ceil() as u32).clamp(1, max_w),
                    ((size[1] * self.scale).ceil() as u32).clamp(1, max_h),
                );
                let mut r = RECT::default();
                GetWindowRect(self.h, &mut r)?;
                let [x, y] = contain(area, [r.left, r.top], wh);
                if (r.left, r.top, r.right - r.left, r.bottom - r.top)
                    != (x, y, wh.0 as i32, wh.1 as i32)
                {
                    SetWindowPos(
                        self.h,
                        None,
                        x,
                        y,
                        wh.0 as i32,
                        wh.1 as i32,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    )?;
                }
                wh
            };
            if manager
                && let Some(s) = self.surf.as_mut()
                && s.wh != wh
                && s.resize(wh).is_ok()
            {
                return Ok(());
            }
            if self.surf.as_ref().is_none_or(|s| s.wh != wh) {
                self.surf = None;
                self.surf = Some(g.surface(self.h, wh, self.layered)?);
            }
        }
        Ok(())
    }
    pub fn lens(&self, slot: u8, key: u64, r: Option<Rect>) {
        if !self.glass {
            return;
        }
        let spec = r.map(|r| rf_glass::LensSpec {
            key,
            rect: r.map(|v| v * self.scale),
            clip: [
                0.,
                0.,
                self.viewport()[0] * self.scale,
                self.viewport()[1] * self.scale,
            ],
            radius: crate::ui::CONTROL_RADIUS * self.scale,
        });
        rf_glass::set_lens(self.id(), slot, spec, true)
    }
    pub fn covered(&self) -> bool {
        unsafe {
            if !self.visible() {
                return true;
            }
            let mut r = RECT::default();
            if GetWindowRect(self.h, &mut r).is_err() {
                return false;
            }
            let mut above = self.h;
            for _ in 0..96 {
                let Ok(next) = GetWindow(above, GW_HWNDPREV) else {
                    break;
                };
                above = next;
                if !IsWindowVisible(above).as_bool()
                    || IsIconic(above).as_bool()
                    || GetWindowLongPtrW(above, GWL_EXSTYLE) as u32
                        & (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP).0
                        != 0
                {
                    continue;
                }
                let mut b = RECT::default();
                if GetWindowRect(above, &mut b).is_ok()
                    && b.left <= r.left
                    && b.top <= r.top
                    && b.right >= r.right
                    && b.bottom >= r.bottom
                {
                    let mut cloaked = 0u32;
                    if DwmGetWindowAttribute(
                        above,
                        DWMWA_CLOAKED,
                        (&mut cloaked as *mut u32).cast(),
                        4,
                    )
                    .is_ok()
                        && cloaked == 0
                    {
                        return true;
                    }
                }
            }
            false
        }
    }
}
pub fn monitor_origins() -> Vec<[i32; 2]> {
    monitor_rects()
        .into_iter()
        .map(|r| [r.left, r.top])
        .collect()
}
pub fn monitor_rects() -> Vec<RECT> {
    unsafe extern "system" fn collect(_: HMONITOR, _: HDC, r: *mut RECT, data: LPARAM) -> BOOL {
        // EnumDisplayMonitors invokes this on the calling thread before returning.
        unsafe {
            let origins = &mut *(data.0 as *mut Vec<RECT>);
            origins.push(*r);
        }
        BOOL(1)
    }
    let mut origins = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM((&mut origins as *mut Vec<RECT>) as isize),
        );
    }
    origins
}

#[test]
fn resize_edges() {
    for (x, y, code) in [
        (0., 0., HTTOPLEFT),
        (500., 1., HTTOP),
        (999., 0., HTCLIENT),
        (905., 0., HTCLIENT),
        (944., 0., HTCLIENT),
        (0., 300., HTLEFT),
        (999., 300., HTRIGHT),
        (0., 699., HTBOTTOMLEFT),
        (500., 699., HTBOTTOM),
        (999., 699., HTBOTTOMRIGHT),
        (500., 22., HTCAPTION),
        (939., 22., HTCLIENT),
    ] {
        assert_eq!(frame_hit(x, y, 1000., 700., 1., false), code)
    }
    assert_eq!(frame_hit(1., 1., 1000., 700., 1., true), HTCLIENT);
}

#[test]
fn monitor_limits() {
    let area = RECT {
        left: -1600,
        top: -90,
        right: 0,
        bottom: 810,
    };
    assert_eq!(contain(area, [-1800, -120], (120, 150)), [-1600, -90]);
    assert_eq!(contain(area, [1000, 800], (200, 100)), [-200, 710]);
    assert_eq!(contain(area, [0, 0], (1600, 900)), [-1600, -90]);
}

#[test]
fn oversized_widget_stays_inside_monitor() -> Result<()> {
    init()?;
    let g = Graphics::new()?;
    let mut win = Window::create(false, [0, 0])?;
    win.fit(&g, [99999., 1000.], 3., false)?;
    for p in [[-50000, -50000], [50000, 50000]] {
        win.drag_widget(p, [1, 1])?;
        // Inspect the bounds of this test's own live HWND.
        unsafe {
            let area = workspace(MonitorFromWindow(win.h, MONITOR_DEFAULTTONEAREST))?;
            let mut r = RECT::default();
            GetWindowRect(win.h, &mut r)?;
            assert!(
                r.left >= area.left
                    && r.top >= area.top
                    && r.right <= area.right
                    && r.bottom <= area.bottom
            );
            assert!(r.right > r.left && r.bottom > r.top);
        }
    }
    Ok(())
}

#[test]
fn manager_zoom_keys_and_limits() {
    for key in [VK_ADD, VK_OEM_PLUS] {
        assert_eq!(zoom_step(key.0 as usize), Some(1));
    }
    for key in [VK_SUBTRACT, VK_OEM_MINUS] {
        assert_eq!(zoom_step(key.0 as usize), Some(-1));
    }
    assert_eq!(zoom_step(VK_F5.0 as usize), None);
    assert_eq!(manager_scale(1920., 1080., 1., 1.2), 1.2);
    assert_eq!(manager_scale(1280., 720., 1., 1.5), 1.5);
}
