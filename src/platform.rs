//! Windows-specific integration: one running copy per user session, the alarm
//! sound, toasts, the tray icon, the session lock and updates.

mod autostart;
mod instance;
mod monitor;
mod notification;
mod registry;
mod session;
mod sound;
mod tray;
mod updater;

pub use autostart::{Autostart, FLAG as AUTOSTART_FLAG, RunKey};
pub use instance::{SingleInstance, WAIT_FOR_WINDOW, listen_for_show, show_running_copy};
pub use monitor::{is_on_screen, work_area};
pub use notification::Toasts;
pub use session::is_session_locked;
pub use sound::{SystemSound, follows_volume, is_playable};
pub use tray::{ShellEvent, Tray};
pub use updater::GitHub;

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
