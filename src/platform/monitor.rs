//! Which parts of the desktop can be seen.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};

/// Enough of a window's top-left corner to grab it, in physical pixels.
const HANDLE_SIZE: (i32, i32) = (100, 30);

/// Whether a window whose top-left corner is at `left`, `top` could be reached.
pub fn is_on_screen(left: i32, top: i32) -> bool {
    let corner = RECT {
        left,
        top,
        right: left.saturating_add(HANDLE_SIZE.0),
        bottom: top.saturating_add(HANDLE_SIZE.1),
    };
    // SAFETY: `corner` is a valid rectangle that outlives the call.
    !unsafe { MonitorFromRect(&corner, MONITOR_DEFAULTTONULL) }.is_null()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_positions_outside_every_monitor() {
        // The origin is the top-left corner of the primary monitor.
        assert!(is_on_screen(0, 0));
        assert!(!is_on_screen(-100_000, -100_000));
    }
}
