//! Which part of the screen the window can use.

use objc2::MainThreadMarker;
use objc2_app_kit::{NSScreen, NSView};
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Window;

/// The part of the screen `window` is on that is not taken by the menu bar or
/// the Dock, as `[left, top, right, bottom]` in points, measured from the top
/// left of the primary screen as the rest of the app does. `None` if the
/// system does not say.
pub fn work_area(window: &Window) -> Option<[f32; 4]> {
    let mtm = MainThreadMarker::new()?;
    let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: the handle comes from a live window, whose view is only used
    // here, on the main thread, which `mtm` proves we are on.
    let view: &NSView = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let visible = view.window()?.screen()?.visibleFrame();
    // Cocoa measures upwards from the bottom of the primary screen, the first.
    let primary = NSScreen::screens(mtm).firstObject()?.frame();
    Some(top_left_area(
        [
            visible.origin.x,
            visible.origin.y,
            visible.size.width,
            visible.size.height,
        ],
        primary.size.height,
    ))
}

/// Turns a rectangle `[x, y, width, height]` measured from the bottom left of
/// the primary screen, which is `primary_height` tall, into
/// `[left, top, right, bottom]` measured from its top left.
fn top_left_area([x, y, width, height]: [f64; 4], primary_height: f64) -> [f32; 4] {
    [
        x as f32,
        (primary_height - (y + height)) as f32,
        (x + width) as f32,
        (primary_height - y) as f32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_bar_and_dock_are_excluded() {
        // A 1440 x 900 screen with a 25 point menu bar and a 70 point Dock.
        // Cocoa measures from the bottom, so the visible part starts at 70.
        let visible = [0.0, 70.0, 1440.0, 805.0];

        assert_eq!(top_left_area(visible, 900.0), [0.0, 25.0, 1440.0, 830.0]);
    }

    #[test]
    fn a_screen_above_the_primary_one_has_negative_coordinates() {
        // Cocoa puts it above the primary screen's top edge, at y = 900.
        let visible = [-200.0, 900.0, 1920.0, 1055.0];

        assert_eq!(
            top_left_area(visible, 900.0),
            [-200.0, -1055.0, 1720.0, 0.0]
        );
    }
}
