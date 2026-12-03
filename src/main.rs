mod app;
mod domain;
mod scheduler;
mod storage;

use eframe::egui::ViewportBuilder;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([220.0, 140.0])
            .with_resizable(false)
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top(),
        ..Default::default()
    };

    eframe::run_native(
        "EniTimer",
        options,
        Box::new(|cc| Ok(Box::new(app::PrototypeApp::new(&cc.egui_ctx)))),
    )
}
