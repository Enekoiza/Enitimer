//! One running copy per user session.

use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

use super::wide;

/// Per session, so two users do not block each other.
const INSTANCE_NAME: &str = "Local\\EniTimer.SingleInstance";
/// Set by a second copy to ask the first one to show itself.
const SHOW_NAME: &str = "Local\\EniTimer.Show";
/// The class winit registers for every window; excludes Explorer and console
/// windows with the same title.
const WINDOW_CLASS: &str = "Window Class";
const POLL: Duration = Duration::from_millis(100);
pub const WAIT_FOR_WINDOW: Duration = Duration::from_secs(5);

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

/// Calls `on_show`, from a thread that lives as long as the process, each time
/// another copy asks this one to show itself. Returns whether it is listening.
pub fn listen_for_show(on_show: impl Fn() + Send + 'static) -> bool {
    listen_named(SHOW_NAME, on_show)
}

/// Asks the running copy to show itself and brings its window to the front,
/// waiting up to `timeout` for it to start listening or to show a window. A
/// copy without the show event (v0.2) is reached through its visible window
/// alone. Returns whether it was reached.
pub fn show_running_copy(title: &str, timeout: Duration) -> bool {
    show_named(SHOW_NAME, title, timeout)
}

fn show_named(show_name: &str, title: &str, timeout: Duration) -> bool {
    let title = wide(title);
    let deadline = Instant::now() + timeout;
    loop {
        if signal_named(show_name) {
            // It shows itself on its next frame; this copy, having the user's
            // attention, then brings it to the front.
            let Some(window) = wait_for_visible(&title, Instant::now() + timeout) else {
                return false;
            };
            bring_to_front(window);
            return true;
        }
        // A copy that is not listening (v0.2, or a v1.0 whose listener
        // failed) can still be brought to the front while it is visible.
        if let Some(window) = find_visible(&title) {
            bring_to_front(window);
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL);
    }
}

fn listen_named(name: &str, on_show: impl Fn() + Send + 'static) -> bool {
    let name = wide(name);
    // SAFETY: `name` is NUL-terminated and outlives the call, and null
    // security attributes are allowed. The event resets itself once waited on.
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) };
    if event.is_null() {
        return false;
    }
    // A handle is a process-wide value, but the pointer type is not `Send`.
    let event = event as usize;
    thread::spawn(move || {
        // SAFETY: the handle is never closed, so it stays valid for the thread.
        while unsafe { WaitForSingleObject(event as HANDLE, INFINITE) } == WAIT_OBJECT_0 {
            on_show();
        }
    });
    true
}

fn signal_named(name: &str) -> bool {
    let name = wide(name);
    // SAFETY: `name` is NUL-terminated and outlives the call; the handle is
    // checked before use and closed once.
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if event.is_null() {
            return false;
        }
        let signalled = SetEvent(event) != 0;
        CloseHandle(event);
        signalled
    }
}

/// The visible window with this NUL-terminated title, if there is one now.
fn find_visible(title: &[u16]) -> Option<HWND> {
    let class = wide(WINDOW_CLASS);
    // SAFETY: both strings are NUL-terminated and outlive the call.
    let window = unsafe { FindWindowW(class.as_ptr(), title.as_ptr()) };
    // SAFETY: `window` is only passed on if it is not null.
    let visible = !window.is_null() && unsafe { IsWindowVisible(window) } != 0;
    visible.then_some(window)
}

/// Looks for the window until `deadline`, at least once.
fn wait_for_visible(title: &[u16], deadline: Instant) -> Option<HWND> {
    loop {
        if let Some(window) = find_visible(title) {
            return Some(window);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(POLL);
    }
}

fn bring_to_front(window: HWND) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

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

        let name = format!("Local\\EniTimer.Test.NoEvent.{}", std::process::id());

        assert!(!show_named(&name, &title, Duration::ZERO));
    }

    #[test]
    fn show_signals_a_listening_copy() {
        let name = format!("Local\\EniTimer.Test.ShowCopy.{}", std::process::id());
        let title = format!("EniTimer.Test.NoWindow.{}", std::process::id());
        let (sender, signals) = std::sync::mpsc::channel();
        assert!(listen_named(&name, move || {
            let _ = sender.send(());
        }));

        let reached = show_named(&name, &title, Duration::ZERO);

        assert!(signals.recv_timeout(Duration::from_secs(5)).is_ok());
        assert!(!reached, "there is no window to bring to the front");
    }

    #[test]
    fn show_gives_up_without_event_or_window() {
        let name = format!("Local\\EniTimer.Test.Unheard.{}", std::process::id());
        let title = format!("EniTimer.Test.Absent.{}", std::process::id());
        let start = Instant::now();

        assert!(!show_named(&name, &title, Duration::from_millis(300)));

        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_millis(300));
        assert!(elapsed < Duration::from_secs(2));
    }

    #[test]
    fn second_copy_signals_the_first() {
        let name = format!("Local\\EniTimer.Test.Show.{}", std::process::id());
        let (sender, signals) = std::sync::mpsc::channel();
        assert!(!signal_named(&name), "nobody listening yet");

        assert!(listen_named(&name, move || {
            let _ = sender.send(());
        }));

        // Every signal is delivered, not just the first.
        for _ in 0..2 {
            assert!(signal_named(&name));
            assert!(signals.recv_timeout(Duration::from_secs(5)).is_ok());
        }
    }

    #[test]
    fn listener_ignores_other_names() {
        let name = format!("Local\\EniTimer.Test.Mine.{}", std::process::id());
        let other = format!("Local\\EniTimer.Test.Other.{}", std::process::id());
        let (sender, signals) = std::sync::mpsc::channel();
        assert!(listen_named(&name, move || {
            let _ = sender.send(());
        }));

        assert!(!signal_named(&other));

        assert!(signals.recv_timeout(Duration::from_millis(100)).is_err());
    }
}
