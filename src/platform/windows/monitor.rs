//! Which parts of the desktop can be seen.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};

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
}
