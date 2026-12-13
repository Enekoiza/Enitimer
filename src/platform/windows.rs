//! Windows integration: the registry, toasts, the session lock and the alarm
//! sound.

mod autostart;
mod instance;
mod monitor;
mod notification;
mod registry;
mod session;
mod sound;

pub use autostart::{Autostart, FLAG as AUTOSTART_FLAG, RunKey};
pub use instance::{SingleInstance, WAIT_FOR_WINDOW, listen_for_show, show_running_copy};
pub use monitor::{is_on_screen, work_area};
pub use notification::Toasts;
pub use session::is_session_locked;
pub use sound::{SystemSound, follows_volume, is_playable};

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
