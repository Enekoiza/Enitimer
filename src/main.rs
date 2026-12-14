// No console window next to the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alarm;
mod domain;
mod platform;
mod scheduler;
mod storage;
mod ui;
mod update;

use std::cell::Cell;
use std::rc::Rc;

const APP_NAME: &str = "EniTimer";

fn main() -> Result<(), slint::PlatformError> {
    let autostarted = std::env::args_os().any(|argument| argument == platform::AUTOSTART_FLAG);
    // A second copy would save over the first one's countdowns.
    let Some(instance) = platform::SingleInstance::claim() else {
        // Nobody asked to see the app, so the first copy is left alone.
        if autostarted {
            return Ok(());
        }
        // The first copy may be hidden, and only it can show itself again; on
        // Windows this one, having the user's attention, then brings it to the
        // front.
        platform::show_running_copy(APP_NAME, platform::WAIT_FOR_WINDOW);
        return Ok(());
    };
    // A portable copy may have been moved since the entry was written.
    // Development builds get no key.
    if let Some(run_key) = platform::RunKey::current() {
        run_key.refresh();
    }

    let restart = Rc::new(Cell::new(None));
    ui::app::run(autostarted, Rc::clone(&restart))?;

    // Released first, or the new copy would take this one for a running app and
    // close at once.
    drop(instance);
    if let Some(exe) = restart.take() {
        // This copy has already closed, so there is nowhere to report to.
        let _ = std::process::Command::new(exe).spawn();
    }
    Ok(())
}
