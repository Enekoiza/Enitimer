// No console window next to the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alarm;
mod domain;
mod platform;
mod scheduler;
mod storage;
mod ui;

use eframe::egui::ViewportBuilder;
use eframe::icon_data::from_png_bytes;

const APP_NAME: &str = "EniTimer";

fn main() -> eframe::Result {
    // A second copy would save over the first one's countdowns.
    let Some(_instance) = platform::SingleInstance::claim() else {
        // The first copy may be hidden, and only it can show itself again; this
        // one, having the user's attention, can then bring it to the front.
        platform::ask_to_show(platform::WAIT_FOR_WINDOW);
        platform::show_existing_window(APP_NAME, platform::WAIT_FOR_WINDOW);
        return Ok(());
    };

    // Without it, eframe puts its own icon on the window.
    let icon = from_png_bytes(include_bytes!("../assets/enitimer.png")).unwrap_or_default();

    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_icon(icon)
            .with_inner_size(ui::mode::NORMAL_SIZE)
            .with_min_inner_size(ui::mode::NORMAL_MIN_SIZE)
            // Needed for the widget's rounded corners; it cannot be changed later.
            .with_transparent(true),
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(ui::app::App::new(&cc.egui_ctx)))),
    )
}
