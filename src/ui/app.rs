//! The normal window: list of countdowns, form and delete confirmation.

use std::time::Duration;

use eframe::egui::{
    self, Align, Button, DragValue, Id, Key, Layout, Modal, RichText, ScrollArea, TextEdit,
    UserAttentionType, ViewportCommand,
};
use jiff::tz::TimeZone;

use crate::domain::countdown::{Countdown, Now};
use crate::domain::format::format_remaining;
use crate::scheduler::Scheduler;
use crate::storage::Storage;
use crate::ui::editor::Editor;
use crate::ui::state::AppState;

/// Countdowns with less than this left are highlighted.
const ABOUT_TO_EXPIRE: Duration = Duration::from_secs(60);

enum Action {
    Edit(u64),
    Delete(u64),
}

pub struct App {
    state: AppState,
    scheduler: Scheduler,
    zone: TimeZone,
    editor: Option<Editor>,
}

impl App {
    pub fn new(ctx: &egui::Context) -> Self {
        ctx.set_theme(egui::Theme::Dark);

        let waker = ctx.clone();
        Self {
            state: AppState::load(Storage::default_path(), Now::read()),
            scheduler: Scheduler::spawn(move || waker.request_repaint()),
            zone: TimeZone::system(),
            editor: None,
        }
    }

    fn schedule(&self) {
        self.scheduler
            .schedule(self.state.countdowns().next_deadlines());
    }

    fn list(&mut self, ui: &mut egui::Ui, now: Now) {
        let mut action = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let sorted = self.state.countdowns().sorted(now);
            if sorted.is_empty() {
                ui.label("No hay ninguna cuenta atrás. Pulsa «Nuevo» para crear una.");
            }
            for countdown in sorted {
                ui.push_id(countdown.id(), |ui| row(ui, countdown, now, &mut action));
            }
        });

        match action {
            Some(Action::Edit(id)) => {
                self.editor = self
                    .state
                    .countdowns()
                    .get(id)
                    .map(|countdown| Editor::edit(countdown, &self.zone));
            }
            Some(Action::Delete(id)) => self.state.request_delete(id),
            None => {}
        }
    }

    fn form(&mut self, ctx: &egui::Context) {
        let Some(editor) = &mut self.editor else {
            return;
        };

        let mut accept = false;
        let mut cancel = false;
        let modal = Modal::new(Id::unique("editor")).show(ctx, |ui| {
            ui.set_width(300.0);
            ui.heading(if editor.id.is_some() {
                "Editar"
            } else {
                "Nuevo"
            });

            // The kind of an existing countdown is fixed.
            if editor.id.is_none() {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut editor.is_date, false, "Temporizador");
                    ui.radio_value(&mut editor.is_date, true, "Fecha");
                });
            }

            ui.label("Nombre");
            let name = ui.add(
                TextEdit::singleline(&mut editor.name)
                    .char_limit(60)
                    .desired_width(f32::INFINITY),
            );
            if editor.focus_name {
                name.request_focus();
                editor.focus_name = false;
            }

            if editor.is_date {
                ui.label("Fecha (día / mes / año)");
                ui.horizontal(|ui| {
                    ui.add(DragValue::new(&mut editor.day).range(1..=31));
                    ui.label("/");
                    ui.add(DragValue::new(&mut editor.month).range(1..=12));
                    ui.label("/");
                    ui.add(DragValue::new(&mut editor.year).range(1970..=9999));
                });
                ui.label("Hora");
                ui.horizontal(|ui| {
                    ui.add(DragValue::new(&mut editor.hour).range(0..=23));
                    ui.label(":");
                    ui.add(DragValue::new(&mut editor.minute).range(0..=59));
                });
            } else {
                ui.label("Duración");
                ui.horizontal(|ui| {
                    ui.add(
                        DragValue::new(&mut editor.hours)
                            .range(0..=999)
                            .suffix(" h"),
                    );
                    ui.add(
                        DragValue::new(&mut editor.minutes)
                            .range(0..=59)
                            .suffix(" min"),
                    );
                    ui.add(
                        DragValue::new(&mut editor.seconds)
                            .range(0..=59)
                            .suffix(" s"),
                    );
                });
            }

            if let Some(error) = editor.error {
                ui.colored_label(ui.visuals().error_fg_color, error.to_string());
            }

            ui.separator();
            ui.horizontal(|ui| {
                let label = if editor.id.is_some() {
                    "Guardar"
                } else {
                    "Crear"
                };
                accept = ui.button(label).clicked();
                cancel = ui.button("Cancelar").clicked();
            });
        });

        accept |= ctx.input(|input| input.key_pressed(Key::Enter));

        if cancel || modal.should_close() {
            self.editor = None;
        } else if accept {
            let draft = editor.draft();
            let result = match editor.id {
                Some(id) => self.state.edit(id, &draft, Now::read(), &self.zone),
                None => self.state.create(&draft, Now::read(), &self.zone),
            };
            match result {
                Ok(()) => self.editor = None,
                Err(error) => editor.error = Some(error),
            }
        }
    }

    fn delete_confirmation(&mut self, ctx: &egui::Context) {
        let Some(name) = self
            .state
            .pending_delete()
            .map(|countdown| countdown.name().to_owned())
        else {
            return;
        };

        let mut confirm = false;
        let mut cancel = false;
        let modal = Modal::new(Id::unique("delete")).show(ctx, |ui| {
            ui.set_width(280.0);
            ui.label(format!("¿Borrar «{name}»?"));
            ui.horizontal(|ui| {
                confirm = ui.button("Borrar").clicked();
                cancel = ui.button("Cancelar").clicked();
            });
        });

        if confirm {
            self.state.confirm_delete();
        } else if cancel || modal.should_close() {
            self.state.cancel_delete();
        }
    }
}

impl eframe::App for App {
    /// Also runs while the window is minimised, so expiry is detected here.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.state.tick(Now::read()) {
            bring_to_front(ctx);
        }
        self.schedule();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Now::read();

        egui::Frame::central_panel(ui.style()).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            if ui.add(Button::new("Nuevo")).clicked() {
                self.editor = Some(Editor::new(now.utc, &self.zone));
            }
            if let Some(message) = self.state.message() {
                ui.colored_label(ui.visuals().warn_fg_color, message);
            }
            ui.separator();
            self.list(ui, now);
        });

        self.form(&ctx);
        self.delete_confirmation(&ctx);
        // The actions above may have changed what expires next.
        self.schedule();

        let next_change = self
            .state
            .countdowns()
            .items()
            .iter()
            .filter(|countdown| !countdown.is_finished())
            .map(|countdown| until_next_second(countdown.remaining(now)))
            .min();
        if let Some(delay) = next_change {
            ctx.request_repaint_after(delay);
        }
    }
}

fn row(ui: &mut egui::Ui, countdown: &Countdown, now: Now, action: &mut Option<Action>) {
    let remaining = countdown.remaining(now);

    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(countdown.name()).strong()).truncate());
        ui.horizontal(|ui| {
            let text = if countdown.is_finished() {
                RichText::new("¡Tiempo!").color(ui.visuals().error_fg_color)
            } else if remaining < ABOUT_TO_EXPIRE {
                RichText::new(format_remaining(remaining)).color(ui.visuals().warn_fg_color)
            } else {
                RichText::new(format_remaining(remaining))
            };
            ui.label(text.size(30.0));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Borrar").clicked() {
                    *action = Some(Action::Delete(countdown.id()));
                }
                if ui.button("Editar").clicked() {
                    *action = Some(Action::Edit(countdown.id()));
                }
            });
        });
    });
}

fn bring_to_front(ctx: &egui::Context) {
    for command in [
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
