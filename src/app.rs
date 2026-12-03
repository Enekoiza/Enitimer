//! Phase 0 prototype: a pinned widget with a single timer.

use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Button, CornerRadius, Id, Layout, PointerButton, RichText, Sense,
    UserAttentionType, ViewportCommand,
};

use crate::domain::{Countdown, format_remaining};

const TIMER_DURATION: Duration = Duration::from_secs(10);

pub struct PrototypeApp {
    countdown: Countdown,
}

impl PrototypeApp {
    pub fn new(ctx: &egui::Context) -> Self {
        wake_after(ctx, TIMER_DURATION);

        Self {
            countdown: Countdown::new(TIMER_DURATION, Instant::now()),
        }
    }

    fn restart(&mut self, ctx: &egui::Context) {
        self.countdown.restart(Instant::now());
        wake_after(ctx, TIMER_DURATION);
        ctx.request_repaint();
    }
}

impl eframe::App for PrototypeApp {
    /// Also runs while the window is hidden, so expiry is detected here.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.countdown.poll_expired(Instant::now()) {
            bring_to_front(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Registered before the buttons so that they take priority over dragging.
        let background = ui.interact(ui.max_rect(), Id::unique("drag-area"), Sense::drag());
        if background.drag_started_by(PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }

        let remaining = self.countdown.remaining(Instant::now());
        let running = !remaining.is_zero();

        egui::Frame::new()
            .fill(ui.visuals().window_fill())
            .corner_radius(CornerRadius::same(12))
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    ui.label(if running { "Temporizador" } else { "¡Tiempo!" });
                    ui.label(RichText::new(format_remaining(remaining)).size(40.0));

                    ui.horizontal(|ui| {
                        if ui.button("Reiniciar").clicked() {
                            self.restart(&ctx);
                        }
                        if ui.button("Minimizar").clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }
                    });
                    ui.horizontal(|ui| {
                        // A hidden window can only come back by expiring.
                        if ui.add_enabled(running, Button::new("Ocultar")).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                        }
                        if ui.button("Cerrar").clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                    });
                });
            });

        if running {
            ctx.request_repaint_after(until_next_second(remaining));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}

/// Wakes the UI from a background thread, so expiry does not depend on repaints.
fn wake_after(ctx: &egui::Context, delay: Duration) {
    let ctx = ctx.clone();
    thread::spawn(move || {
        thread::sleep(delay);
        ctx.request_repaint();
    });
}

fn bring_to_front(ctx: &egui::Context) {
    for command in [
        ViewportCommand::Visible(true),
        ViewportCommand::Minimized(false),
        ViewportCommand::Focus,
        ViewportCommand::RequestUserAttention(UserAttentionType::Critical),
    ] {
        ctx.send_viewport_cmd(command);
    }
}

/// Time left until the displayed value changes.
fn until_next_second(remaining: Duration) -> Duration {
    match remaining.subsec_nanos() {
        0 => Duration::from_secs(1),
        nanos => Duration::from_nanos(nanos.into()),
    }
}
