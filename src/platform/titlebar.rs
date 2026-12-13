//! The title bar drawn over the window content, on macOS.

use eframe::Frame;

/// Brings back the content under the title bar, and returns how far the bar
/// reaches into the window, in the system's points (egui's only at zoom 1).
/// The system takes the content view back whenever the window changes
/// between decorated and not, and winit does not give it again. Zero where
/// the content starts below the bar.
#[cfg(target_os = "macos")]
pub fn keep_titlebar_transparent(frame: &Frame) -> f32 {
    use objc2_app_kit::{NSView, NSWindowStyleMask};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = frame.window_handle() else {
        return 0.0;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return 0.0;
    };
    // SAFETY: the handle comes from the live window of this frame, whose view
    // is only used here, on the thread that draws it, which is the main one.
    let view: &NSView = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let Some(window) = view.window() else {
        return 0.0;
    };

    let mask = window.styleMask();
    // Without a title bar there is nothing to draw the content behind.
    if !mask.contains(NSWindowStyleMask::Titled) {
        return 0.0;
    }
    if !mask.contains(NSWindowStyleMask::FullSizeContentView) {
        window.setStyleMask(mask | NSWindowStyleMask::FullSizeContentView);
    }
    let inset = window.frame().size.height - window.contentLayoutRect().size.height;
    inset.max(0.0) as f32
}

#[cfg(not(target_os = "macos"))]
pub fn keep_titlebar_transparent(_frame: &Frame) -> f32 {
    0.0
}
