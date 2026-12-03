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
        let countdown = Countdown::new(TIMER_DURATION, Instant::now());
        wake_at(ctx, countdown.target());

        Self { countdown }
    }

    fn restart(&mut self, ctx: &egui::Context) {
        self.countdown.restart(Instant::now());
        wake_at(ctx, self.countdown.target());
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

/// Wakes the UI from a background thread once `target` has been reached,
/// so expiry does not depend on repaints.
fn wake_at(ctx: &egui::Context, target: Instant) {
    let ctx = ctx.clone();
    thread::spawn(move || {
        sleep_until(target);
        ctx.request_repaint();
    });
}

/// Sleeps until `target`, even if `thread::sleep` returns early.
fn sleep_until(target: Instant) {
    loop {
        let left = target.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        thread::sleep(left);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_until_does_not_return_before_target() {
        let target = Instant::now() + Duration::from_millis(20);

        sleep_until(target);

        assert!(Instant::now() >= target);
    }
}
