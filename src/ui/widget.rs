//! The pinned widget: every countdown, soonest first, in a small window.

use eframe::egui::scroll_area::ScrollSource;
use eframe::egui::{self, CornerRadius, Id, Label, RichText, ScrollArea, Sense, vec2};

use crate::domain::countdown::{Countdown, Now};
use crate::ui::mode::{WIDGET_PADDING, WIDGET_ROW};
use crate::ui::remaining_text;

const CORNER_RADIUS: u8 = 12;

pub enum WidgetAction {
    /// The user started dragging the window.
    Drag,
    ShowNormal,
    Quit,
}

pub fn show(ui: &mut egui::Ui, countdowns: &[&Countdown], now: Now) -> Option<WidgetAction> {
    let mut action = None;
    egui::Frame::new()
        .fill(ui.visuals().window_fill())
        .corner_radius(CornerRadius::same(CORNER_RADIUS))
        .inner_margin(WIDGET_PADDING)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            // Selectable text would swallow the drag.
            ui.style_mut().interaction.selectable_labels = false;
            ui.spacing_mut().item_spacing.y = 0.0;

            // Registered before the content, so the scroll bar stays on top.
            let background =
                ui.interact(ui.max_rect(), Id::unique("widget"), Sense::click_and_drag());
            if background.drag_started_by(egui::PointerButton::Primary) {
                action = Some(WidgetAction::Drag);
            }
            if background.double_clicked() {
                action = Some(WidgetAction::ShowNormal);
            }
            background.context_menu(|ui| {
                if ui.button("Ventana normal").clicked() {
                    action = Some(WidgetAction::ShowNormal);
                }
                if ui.button("Salir").clicked() {
                    action = Some(WidgetAction::Quit);
                }
            });

            ScrollArea::vertical()
                .auto_shrink(false)
                .scroll_source(ScrollSource::SCROLL_BAR | ScrollSource::MOUSE_WHEEL)
                .show(ui, |ui| {
                    if countdowns.is_empty() {
                        ui.label("No hay cuentas atrás");
                    }
                    for countdown in countdowns {
                        row(ui, countdown, now);
                    }
                });
        });
    action
}

fn row(ui: &mut egui::Ui, countdown: &Countdown, now: Now) {
    let size = vec2(ui.available_width(), WIDGET_ROW);
    ui.allocate_ui(size, |ui| {
        ui.set_min_size(size);
        let name = if countdown.is_stopped() {
            format!("{} · parado", countdown.name())
        } else if countdown.is_paused() {
            format!("{} · en pausa", countdown.name())
        } else {
            countdown.name().to_owned()
        };
        ui.add(Label::new(RichText::new(name).size(13.0)).truncate());
        ui.label(remaining_text(ui, countdown, now).size(24.0));
    });
}
