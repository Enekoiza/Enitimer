//! Notifications through the system's `osascript`.

use std::process::{Command, Stdio};
use std::thread;

use crate::alarm::Notifier;

/// The title and the body are passed as arguments, never put into the script,
/// so nothing in them can be taken for code.
const SCRIPT: [&str; 4] = [
    "on run argv",
    "display notification (item 2 of argv) with title (item 1 of argv)",
    "end run",
    "--",
];

/// Silent notifications: the alarm already makes the noise.
pub struct Toasts;

impl Toasts {
    pub fn new() -> Self {
        Self
    }
}

impl Notifier for Toasts {
    fn notify(&mut self, title: &str, body: &str) {
        let mut command = Command::new("osascript");
        for line in &SCRIPT[..3] {
            command.args(["-e", line]);
        }
        command
            .args([SCRIPT[3], title, body])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // The alarm does not depend on the notification, so a failure is ignored.
        if let Ok(mut child) = command.spawn() {
            // Waited on elsewhere, so that it does not stay a zombie.
            thread::spawn(move || child.wait());
        }
    }
}
