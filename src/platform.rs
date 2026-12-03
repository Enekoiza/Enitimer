//! Windows-specific integration: one running copy per user session, the alarm
//! sound, toasts, the tray icon and the session lock.

mod instance;
mod monitor;
mod notification;
mod session;
mod sound;
mod tray;

pub use instance::{
    SingleInstance, WAIT_FOR_WINDOW, ask_to_show, listen_for_show, show_existing_window,
};
pub use monitor::{is_on_screen, work_area};
pub use notification::Toasts;
pub use session::is_session_locked;
pub use sound::SystemSound;
pub use tray::{ShellEvent, Tray};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_ends_with_nul() {
        assert_eq!(wide("ab"), [97, 98, 0]);
    }
}
