//! macOS integration: a lock file and a socket for the single copy, a launch
//! agent for starting at sign-in, `afplay` for the alarm and `osascript` for
//! notifications.

mod autostart;
mod instance;
mod monitor;
mod notification;
mod sound;

pub use autostart::{Autostart, FLAG as AUTOSTART_FLAG, RunKey};
pub use instance::{SingleInstance, WAIT_FOR_WINDOW, listen_for_show, show_running_copy};
pub use monitor::work_area;
pub use notification::Toasts;
pub use sound::{SystemSound, follows_volume, is_playable};

/// Whether a window whose top-left corner is at `left`, `top` could be reached.
/// The system keeps windows within reach, and there is nothing here to ask, so
/// no position is turned down.
pub fn is_on_screen(_left: i32, _top: i32) -> bool {
    true
}

/// Whether the user's session is locked. It cannot be told, so the alarm rings.
pub fn is_session_locked() -> bool {
    false
}
