//! Windows-specific integration: one running copy per user session.

use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

/// Per session, so two users do not block each other.
const INSTANCE_NAME: &str = "Local\\EniTimer.SingleInstance";
/// The class winit registers for every window; excludes Explorer and console
/// windows with the same title.
const WINDOW_CLASS: &str = "Window Class";
const POLL: Duration = Duration::from_millis(100);
pub const WAIT_FOR_WINDOW: Duration = Duration::from_secs(5);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Held while this copy runs. Windows closes the handle when the process ends,
/// even after a crash, which releases the claim.
pub struct SingleInstance(HANDLE);

impl SingleInstance {
    /// `None` if another copy holds the claim.
    pub fn claim() -> Option<Self> {
        Self::claim_named(INSTANCE_NAME)
    }

    fn claim_named(name: &str) -> Option<Self> {
        let name = wide(name);
        // SAFETY: `name` is NUL-terminated and outlives the call, and null
        // security attributes are allowed. `GetLastError` only reads the
        // calling thread's error code.
        let (handle, error) = unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            (handle, GetLastError())
        };

        // Without a handle there is no telling, so the app is let run.
        if handle.is_null() {
            return Some(Self(handle));
        }
        if error == ERROR_ALREADY_EXISTS {
            // SAFETY: `handle` is valid and is not used afterwards.
            unsafe { CloseHandle(handle) };
            return None;
        }
        Some(Self(handle))
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle is valid and owned by this value alone.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// Brings the window with this title to the front, waiting up to `timeout` for
/// it to appear. Returns whether it was found.
pub fn show_existing_window(title: &str, timeout: Duration) -> bool {
    let class = wide(WINDOW_CLASS);
    let title = wide(title);
    let deadline = Instant::now() + timeout;

    let window = loop {
        // SAFETY: both strings are NUL-terminated and outlive the call.
        let window = unsafe { FindWindowW(class.as_ptr(), title.as_ptr()) };
        // SAFETY: `window` is only passed on if it is not null.
        if !window.is_null() && unsafe { IsWindowVisible(window) } != 0 {
            break window;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL);
    };

    // SAFETY: these calls take any window handle and just fail if the window
    // has been closed in the meantime.
    unsafe {
        // Only when minimised, so a maximised window stays maximised.
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        // Windows may deny the focus change; there is nothing else to try.
        SetForegroundWindow(window);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_ends_with_nul() {
        assert_eq!(wide("ab"), [97, 98, 0]);
    }

    #[test]
    fn second_claim_fails_until_first_is_released() {
        let name = format!("Local\\EniTimer.Test.{}", std::process::id());

        let first = SingleInstance::claim_named(&name);
        assert!(first.is_some());
        assert!(SingleInstance::claim_named(&name).is_none());

        drop(first);
        assert!(SingleInstance::claim_named(&name).is_some());
    }

    #[test]
    fn gives_up_when_no_window_matches() {
        let title = format!("EniTimer.Test.{}", std::process::id());

        assert!(!show_existing_window(&title, Duration::ZERO));
    }
}
