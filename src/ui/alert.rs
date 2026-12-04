//! The alarm notice: what expired, how long ago, and a button to stop it.

use eframe::egui::{self, Align, Button, DragValue, Label, Layout, RichText, ScrollArea, vec2};

use crate::domain::countdown::{Countdown, Now, time_between};
use crate::domain::format::format_elapsed;
use crate::domain::window::SnoozeMinutes;

/// Widths of the "Posponer" button and its minutes, fixed so that the row can
/// be centred.
const SNOOZE_BUTTON: f32 = 88.0;
const SNOOZE_MINUTES: f32 = 64.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertAction {
    Stop,
    Snooze,
}

/// Returns what the user chose. Only a click or a deliberate focus chooses:
/// nothing is focused beforehand, so typing cannot silence the alarm.
pub fn show(
    ui: &mut egui::Ui,
    ringing: &[&Countdown],
    minutes: &mut u32,
    now: Now,
) -> Option<AlertAction> {
    let mut action = None;
    egui::Frame::central_panel(ui.style()).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            let stop = Button::new(RichText::new("Detener").size(20.0));
            if ui.add(stop.min_size(vec2(160.0, 40.0))).clicked() {
                action = Some(AlertAction::Stop);
            }
            ui.add_space(4.0);
            let height = ui.spacing().interact_size.y;
            let width = SNOOZE_BUTTON + ui.spacing().item_spacing.x + SNOOZE_MINUTES;
            ui.allocate_ui_with_layout(
                vec2(width, height),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let snooze = Button::new("Posponer");
                    if ui.add_sized([SNOOZE_BUTTON, height], snooze).clicked() {
                        action = Some(AlertAction::Snooze);
                    }
                    let delay = DragValue::new(minutes)
                        .range(SnoozeMinutes::MIN..=SnoozeMinutes::MAX)
                        .suffix(" min");
                    ui.add_sized([SNOOZE_MINUTES, height], delay);
                },
            );
            ui.add_space(4.0);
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
    action
}
