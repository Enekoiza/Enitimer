//! Windows toast notifications.

use tauri_winrt_notification::Toast;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};

use super::wide;
use crate::alarm::Notifier;

/// Identifies the app to Windows, which names its toasts after it.
const APP_ID: &str = "Enekoiza.EniTimer";
const DISPLAY_NAME: &str = "EniTimer";

/// Silent toasts: the alarm already makes the noise.
pub struct Toasts;

impl Toasts {
    /// A portable executable has no installer to register it, and Windows
    /// drops the toasts of an unknown app, so it registers itself for the user.
    pub fn new() -> Self {
        register();
        Self
    }
}

impl Notifier for Toasts {
    fn notify(&mut self, title: &str, body: &str) {
        // The alarm does not depend on the toast, so a failure is ignored.
        let _ = Toast::new(APP_ID)
            .title(title)
            .text1(body)
            .sound(None)
            .show();
    }
}

fn register() {
    let key = wide(&format!(r"Software\Classes\AppUserModelId\{APP_ID}"));
    let name = wide("DisplayName");
    let value = wide(DISPLAY_NAME);
    // SAFETY: all three are NUL-terminated and outlive the call, and the size
    // is that of `value` in bytes. A failure only means no toasts.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            size_of_val(value.as_slice()) as u32,
        );
    }
}
