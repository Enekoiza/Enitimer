//! Which parts of the desktop can be seen.

use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
    MONITORINFO, MonitorFromPoint, MonitorFromRect,
};

/// Enough of a window's top-left corner to grab it, in physical pixels.
const HANDLE_SIZE: (i32, i32) = (100, 30);

/// Whether a window whose top-left corner is at `left`, `top` could be reached.
pub fn is_on_screen(left: i32, top: i32) -> bool {
    let corner = handle(left, top);
    // SAFETY: `corner` is a valid rectangle that outlives the call.
    !unsafe { MonitorFromRect(&corner, MONITOR_DEFAULTTONULL) }.is_null()
}

/// The part of a window at `left`, `top` that has to be on a monitor.
fn handle(left: i32, top: i32) -> RECT {
    RECT {
        left,
        top,
        right: left.saturating_add(HANDLE_SIZE.0),
        bottom: top.saturating_add(HANDLE_SIZE.1),
    }
}

/// Usable part (without the taskbar) of the monitor nearest to `near`, or of
/// the primary monitor when `near` is `None`. `[left, top, right, bottom]`
/// in physical pixels of the virtual desktop.
pub fn work_area(near: Option<[i32; 4]>) -> Option<[i32; 4]> {
    let monitor = match near {
        Some([left, top, right, bottom]) => {
            let rect = RECT {
                left,
                top,
                right,
                bottom,
            };
            // SAFETY: `rect` is a valid rectangle that outlives the call.
            unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) }
        }
        // SAFETY: the point is passed by value.
        None => unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) },
    };
    if monitor.is_null() {
        return None;
    }
    // SAFETY: `MONITORINFO` is plain data, for which all zeroes is valid.
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    // SAFETY: `info` is writable, outlives the call and `cbSize` holds its size.
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return None;
    }
    let work = info.rcWork;
    Some([work.left, work.top, work.right, work.bottom])
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};

    use super::*;

    /// Zero on a machine without a display, such as a headless build agent.
    fn monitor_count() -> i32 {
        // SAFETY: the metric index is passed by value.
        unsafe { GetSystemMetrics(SM_CMONITORS) }
    }

    #[test]
    fn handle_saturates_at_the_coordinate_limit() {
        let near_origin = handle(5, 7);
        assert_eq!(near_origin.left, 5);
        assert_eq!(near_origin.top, 7);
        assert_eq!(near_origin.right, 105);
        assert_eq!(near_origin.bottom, 37);

        let at_limit = handle(i32::MAX - 10, i32::MAX);
        assert_eq!(at_limit.right, i32::MAX);
        assert_eq!(at_limit.bottom, i32::MAX);
    }

    #[test]
    fn detects_positions_outside_every_monitor() {
        assert!(!is_on_screen(-100_000, -100_000));
        // The origin is the primary monitor's top-left corner, when there is one.
        assert!(is_on_screen(0, 0) || monitor_count() == 0);
    }

    #[test]
    fn work_area_of_nearest_monitor() {
        let primary = work_area(None);
        assert!(primary.is_some() || monitor_count() == 0);
        // A monitor is nearest to anywhere exactly when there is a primary one.
        let far = work_area(Some([-100_000, -100_000, -99_900, -99_970]));
        assert_eq!(far.is_some(), primary.is_some());
        if let Some(area @ [left, top, right, bottom]) = primary {
            assert!(left < right && top < bottom);
            assert_eq!(work_area(Some(area)), Some(area));
            assert!(is_on_screen(left, top));
        }
    }
}
