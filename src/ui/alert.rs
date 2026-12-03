//! The alarm notice: what expired, how long ago, and a button to stop it.

use eframe::egui::{self, Align, Button, Label, Layout, RichText, ScrollArea, vec2};

use crate::domain::countdown::{Countdown, Now, time_between};
use crate::domain::format::format_elapsed;

/// Returns `true` when the user stops the alarm. Only a click or a deliberate
/// focus does: nothing is focused beforehand, so typing cannot stop it.
pub fn show(ui: &mut egui::Ui, ringing: &[&Countdown], now: Now) -> bool {
    let mut stop = false;
    egui::Frame::central_panel(ui.style()).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            stop = ui
                .add(Button::new(RichText::new("Detener").size(20.0)).min_size(vec2(160.0, 40.0)))
                .clicked();
            ui.add_space(8.0);
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.heading(RichText::new("¡Tiempo!").color(ui.visuals().error_fg_color));
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    for countdown in ringing {
                        let name = RichText::new(countdown.name()).size(18.0).strong();
                        ui.add(Label::new(name).truncate());
                        let elapsed = time_between(countdown.target_utc(), now.utc);
                        ui.label(format_elapsed(elapsed));
                    }
                });
            });
        });
    });
    stop
}
