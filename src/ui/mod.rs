//! The user interface.

pub mod alert;
pub mod app;
pub mod editor;
pub mod mode;
pub mod settings;
pub mod state;
mod wheel;
mod widget;

use std::time::Duration;

use eframe::egui::{self, RichText};

use crate::domain::countdown::{Countdown, Now};
use crate::domain::format::format_remaining;

/// Countdowns with less than this left are highlighted.
const ABOUT_TO_EXPIRE: Duration = Duration::from_secs(60);

/// The time left, coloured by how urgent it is.
fn remaining_text(ui: &egui::Ui, countdown: &Countdown, now: Now) -> RichText {
    let remaining = countdown.remaining(now);
    if countdown.snoozed_until().is_some() {
        RichText::new("Pospuesta").color(ui.visuals().weak_text_color())
    } else if countdown.is_finished() {
        RichText::new("¡Tiempo!").color(ui.visuals().error_fg_color)
    } else if countdown.is_paused() || countdown.is_stopped() {
        RichText::new(format_remaining(remaining)).color(ui.visuals().weak_text_color())
    } else if remaining < ABOUT_TO_EXPIRE {
        RichText::new(format_remaining(remaining)).color(ui.visuals().warn_fg_color)
    } else {
        RichText::new(format_remaining(remaining))
    }
}
