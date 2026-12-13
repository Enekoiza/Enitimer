//! What depends on the operating system: one running copy per user session,
//! the alarm sound, notifications, the tray icon, the session lock, starting
//! with the user's session and updates.
//!
//! Each system has its own module, and this one exposes the one being built
//! for under the same names.

mod titlebar;
mod tray;
mod updater;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
pub use unix::*;

pub use titlebar::keep_titlebar_transparent;
pub use tray::{ShellEvent, Tray};
pub use updater::GitHub;
