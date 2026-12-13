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

use eframe::egui::ViewportBuilder;
use eframe::icon_data::from_png_bytes;

const APP_NAME: &str = "EniTimer";

fn viewport() -> ViewportBuilder {
    // Without it, eframe puts its own icon on the window.
    let icon = from_png_bytes(include_bytes!("../assets/enitimer.png")).unwrap_or_default();

    let viewport = ViewportBuilder::default()
        .with_icon(icon)
        .with_inner_size(ui::mode::NORMAL_SIZE)
        .with_min_inner_size(ui::mode::NORMAL_MIN_SIZE)
        // Needed for the widget's rounded corners; it cannot be changed later.
        .with_transparent(true);

    if cfg!(target_os = "macos") {
        // The content goes behind a transparent title bar, without its text.
        // The system takes the first option back whenever the window changes
        // between decorated and not, which `platform` undoes.
        viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
    } else {
        viewport
    }
}

fn main() -> eframe::Result {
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

    let options = eframe::NativeOptions {
        viewport: viewport(),
        ..Default::default()
    };

    let restart = Rc::new(Cell::new(None));
    let for_app = Rc::clone(&restart);
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            let app = ui::app::App::new(&cc.egui_ctx, autostarted, for_app);
            Ok(Box::new(app))
        }),
    )?;

    // Released first, or the new copy would take this one for a running app and
    // close at once.
    drop(instance);
    if let Some(exe) = restart.take() {
        // This copy has already closed, so there is nowhere to report to.
        let _ = std::process::Command::new(exe).spawn();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_options_follow_the_system() {
        let options = viewport();

        if cfg!(target_os = "macos") {
            // The title bar is drawn over the content, without its text.
            assert_eq!(options.titlebar_shown, Some(false));
            assert_eq!(options.fullsize_content_view, Some(true));
            assert_eq!(options.title_shown, Some(false));
        } else {
            assert_eq!(options.titlebar_shown, None);
            assert_eq!(options.fullsize_content_view, None);
            assert_eq!(options.title_shown, None);
        }
        assert_eq!(options.transparent, Some(true));
    }
}
