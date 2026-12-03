mod domain;
mod scheduler;
mod storage;
mod ui;

use eframe::egui::ViewportBuilder;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([420.0, 560.0])
            .with_min_inner_size([360.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "EniTimer",
        options,
        Box::new(|cc| Ok(Box::new(ui::app::App::new(&cc.egui_ctx)))),
    )
}
