//! Keep independent DirectComposition windows in a group immediately above the
//! shell. Never reparent into a background WorkerW, move Explorer, or alter the
//! wallpaper process. Both the classic WorkerW layout and raised Progman layout
//! have a top-level host for the desktop view above their wallpaper children.
use windows::{
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
    core::w,
};

fn desktop_host(h: HWND, shell: HWND) -> bool {
    // All handles are borrowed. A concurrent shell restart can invalidate them,
    // in which case the next pass discovers the replacement.
    unsafe {
        if h == shell {
            return true;
        }
        let mut class = [0u16; 32];
        let n = GetClassNameW(h, &mut class).max(0) as usize;
        let name = &class[..n];
        name.iter().copied().eq("Progman".encode_utf16())
            || (name.iter().copied().eq("WorkerW".encode_utf16())
                && FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).is_ok())
    }
}

pub fn pin(group: &[HWND]) -> windows::core::Result<bool> {
    // The shell HWND can change at runtime (Explorer restart, wallpaper change).
    let shell = unsafe { GetShellWindow() };
    arrange(group, |h| desktop_host(h, shell))
}

fn arrange(group: &[HWND], is_base: impl Fn(HWND) -> bool) -> windows::core::Result<bool> {
    if group.is_empty() {
        return Ok(false);
    }
    // Enumerate a bounded snapshot without opening other processes or sending
    // messages to their window procedures. Move only handles supplied by App.
    unsafe {
        let mut anchor = None;
        let mut seen = 0;
        let mut drift = false;
        let mut base = false;
        let mut cursor = GetTopWindow(None);
        for _ in 0..4096 {
            let Ok(h) = cursor else { break };
            cursor = GetWindow(h, GW_HWNDNEXT);
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
                continue;
            }
            let top = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            if group.contains(&h) {
                seen += 1;
                drift |= top;
            } else if is_base(h) {
                base = true;
                break;
            } else if !top {
                drift |= seen != 0;
                anchor = Some(h);
            }
        }
        if !drift && seen == group.len() {
            return Ok(false);
        }
        // A topmost insert-after target would promote a widget. Never use one.
        // If Explorer is absent, use bottom until its desktop view returns.
        let mut after = if base {
            anchor.unwrap_or(HWND_TOP)
        } else {
            HWND_BOTTOM
        };
        let flags =
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING;
        for &h in group.iter().rev() {
            if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
                SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags)?;
            }
            SetWindowPos(h, Some(after), 0, 0, 0, 0, flags)?;
            after = h;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::{Window, init};
    fn above(first: HWND, second: HWND) -> bool {
        let mut cursor = first;
        for _ in 0..4096 {
            let Ok(h) = (unsafe { GetWindow(cursor, GW_HWNDNEXT) }) else {
                return false;
            };
            if h == second {
                return true;
            }
            cursor = h;
        }
        false
    }
    #[test]
    fn desktop_order() -> windows::core::Result<()> {
        init()?;
        let wallpaper = Window::create(false, [0, 0])?;
        let ordinary = Window::create(true, [0, 0])?;
        let widgets = [
            Window::create(false, [0, 0])?,
            Window::create(false, [0, 0])?,
        ];
        let group = [widgets[0].h, widgets[1].h];
        let flags = SWP_NOACTIVATE | SWP_NOSENDCHANGING | SWP_SHOWWINDOW;
        // A separate HWND stands in for a live desktop. Start with a widget
        // above the test app and the second one underneath the wallpaper.
        unsafe {
            for h in [group[0], wallpaper.h, ordinary.h, group[1]] {
                SetWindowPos(h, Some(HWND_TOP), 0, 0, 8, 8, flags)?;
            }
        }
        let base = |h| h == wallpaper.h;
        assert!(arrange(&group, base)?);
        for h in group {
            assert!(above(ordinary.h, h) && above(h, wallpaper.h));
        }
        widgets[0].move_to([10, 10]);
        assert!(!arrange(&group, base)?);
        // Simulate a wallpaper host reset between checks.
        unsafe {
            SetWindowPos(wallpaper.h, Some(ordinary.h), 0, 0, 8, 8, flags)?;
        }
        assert!(arrange(&group, base)?);
        for h in group {
            assert!(above(ordinary.h, h) && above(h, wallpaper.h));
        }
        Ok(())
    }
}
