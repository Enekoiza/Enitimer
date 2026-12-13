//! Connects the state to the window: which view is shown, the alarm and the
//! normal window with its list, form and delete confirmation.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Button, ComboBox, Id, Key, Layout, Modal, Pos2, Rect, RichText, ScrollArea,
    TextEdit, UserAttentionType, ViewportCommand,
};
use jiff::tz::TimeZone;

use crate::alarm::{Alarm, Notices};
use crate::domain::countdown::{Countdown, Kind, Now};
use crate::domain::repeat::Repeat;
use crate::domain::window::{Mode, SnoozeMinutes};
use crate::platform::{self, ShellEvent, Tray};
use crate::scheduler::Scheduler;
use crate::storage::Storage;
use crate::ui::alert::{self, AlertAction};
use crate::ui::editor::{Editor, Field};
use crate::ui::mode::{self, Settle, View};
use crate::ui::remaining_text;
use crate::ui::settings::{Settings, SettingsAction};
use crate::ui::state::AppState;
use crate::ui::wheel;
use crate::ui::widget::{self, WidgetAction};
use crate::update::{Status, Updater};

/// How often the session lock is checked while an alarm is pending.
const ALARM_POLL: Duration = Duration::from_secs(1);
/// The user's own alarm sound, in the data folder.
const CUSTOM_SOUND_FILE: &str = "alarm.wav";
/// After changing view the window still reports its old shape for a moment.
const RESHAPE_GRACE: Duration = Duration::from_millis(500);

enum Action {
    Pause(u64),
    Resume(u64),
    Stop(u64),
    Restart(u64),
    Edit(u64),
    Delete(u64),
}

pub struct App {
    state: AppState,
    scheduler: Scheduler,
    alarm: Alarm,
    notices: Notices,
    is_locked: Box<dyn Fn() -> bool>,
    zone: TimeZone,
    editor: Option<Editor>,
    settings: Settings,
    /// `None` until the first frame.
    view: Option<View>,
    /// How far the title bar reaches into the window, in points; the system
    /// reports it, and it is zero where the content starts below the bar.
    titlebar_inset: f32,
    /// Placements reported before this belong to the previous view.
    observe_from: Option<Instant>,
    settle: Settle,
    /// Where the window last was while not minimised, in physical pixels; tells
    /// which monitor it is on.
    last_outer_px: Option<[i32; 4]>,
    /// Requests from the tray and from a second copy.
    events: Receiver<ShellEvent>,
    /// Closing only hides the window if there is a way to bring it back.
    has_tray: bool,
    /// Held so that the icon stays.
    tray: Option<Tray>,
    hidden: bool,
    /// The window was only shown for an alarm.
    hide_after_alarm: bool,
    /// Windows started the app, so it should keep out of the way.
    autostarted: bool,
    /// eframe shows the window after the first frame, so it is hidden later.
    hide_on_next_frame: bool,
    quitting: bool,
    /// `None` if this copy cannot update itself.
    updater: Option<Updater>,
    /// Set to the executable to start once this copy has closed.
    restart: Rc<Cell<Option<PathBuf>>>,
    /// For other threads to ask for a repaint.
    repaint: egui::Context,
}

impl App {
    /// `restart` is given the executable to start after an update.
    pub fn new(ctx: &egui::Context, autostarted: bool, restart: Rc<Cell<Option<PathBuf>>>) -> Self {
        ctx.set_theme(egui::Theme::Dark);

        let (sender, events) = mpsc::channel();
        let repaint = ctx.clone();
        let on_event = move |event| {
            // Only fails once the app is gone.
            let _ = sender.send(event);
            repaint.request_repaint();
        };
        let on_show = on_event.clone();
        platform::listen_for_show(move || on_show(ShellEvent::Open));
        let tray = Tray::new(on_event);

        let waker = ctx.clone();
        let custom_sound = custom_sound_path(Storage::default_path());
        let mut app = Self::with(
            AppState::load(Storage::default_path(), Now::read()),
            Scheduler::spawn(move || waker.request_repaint()),
            Alarm::new(Box::new(platform::SystemSound::new(custom_sound.clone()))),
            Notices::new(Box::new(platform::Toasts::new())),
            Box::new(platform::is_session_locked),
            TimeZone::system(),
        );
        app.events = events;
        app.repaint = ctx.clone();
        app.restart = restart;
        app.updater = platform::GitHub::current()
            .map(|github| Updater::new(Arc::new(github), env!("CARGO_PKG_VERSION")));
        app.settings = Settings::new(
            platform::RunKey::current()
                .map(|run_key| Box::new(run_key) as Box<dyn platform::Autostart>),
        );
        app.offer_custom_sound(custom_sound);
        app.autostarted = autostarted;
        app.has_tray = tray.is_some();
        app.tray = tray;
        app
    }

    /// Lets the settings offer the user's own sound, expected at `path`.
    fn offer_custom_sound(&mut self, path: Option<PathBuf>) {
        self.settings.set_custom_sound(path);
    }

    fn with(
        state: AppState,
        scheduler: Scheduler,
        alarm: Alarm,
        notices: Notices,
        is_locked: Box<dyn Fn() -> bool>,
        zone: TimeZone,
    ) -> Self {
        Self {
            state,
            scheduler,
            alarm,
            notices,
            is_locked,
            zone,
            editor: None,
            settings: Settings::default(),
            view: None,
            titlebar_inset: 0.0,
            observe_from: None,
            settle: Settle::default(),
            last_outer_px: None,
            events: mpsc::channel().1,
            has_tray: false,
            tray: None,
            hidden: false,
            hide_after_alarm: false,
            autostarted: false,
            hide_on_next_frame: false,
            quitting: false,
            updater: None,
            restart: Rc::default(),
            repaint: egui::Context::default(),
        }
    }

    fn schedule(&mut self) {
        self.scheduler
            .schedule(self.state.countdowns().next_deadlines());
    }

    fn pin(&mut self) {
        self.state.set_mode(Mode::Widget);
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        self.hidden = false;
    }

    fn hide_window(&mut self, ctx: &egui::Context) {
        // Placement is not tracked while hidden, so it is written now.
        self.state.save_window();
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        self.hidden = true;
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Requests from outside the window, including the one to close it. Returns
    /// whether the user asked to see the window.
    fn handle_requests(&mut self, ctx: &egui::Context, ringing: bool) -> bool {
        let mut opened = false;
        while let Ok(event) = self.events.try_recv() {
            match event {
                ShellEvent::Open => {
                    opened = true;
                    self.show_window(ctx);
                    self.hide_after_alarm = false;
                    self.hide_on_next_frame = false;
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                ShellEvent::Quit => self.quit(ctx),
            }
        }

        let closing = ctx.input(|input| input.viewport().close_requested());
        if closing && self.has_tray && !self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            // A pending alarm is only silenced by stopping or snoozing it.
            if !ringing {
                self.hide_window(ctx);
            }
        }
        opened
    }

    /// Installs a downloaded update and closes, so that it can start. Neither
    /// an alarm nor a form being filled in is cut off by it. Returns whether
    /// the update is being held back.
    fn apply_update(&mut self, ctx: &egui::Context, ringing: bool) -> bool {
        let Some(updater) = &mut self.updater else {
            return false;
        };
        if updater.poll() != Status::Ready {
            return false;
        }
        if ringing || self.editor.is_some() {
            return true;
        }
        if let Some(exe) = updater.install() {
            self.state.save_window();
            self.restart.set(Some(exe));
            self.quit(ctx);
        }
        false
    }

    /// Everything that does not draw. Returns when it needs to run again.
    fn update(&mut self, ctx: &egui::Context, now: Now) -> Option<Duration> {
        let first_frame = self.view.is_none();
        if first_frame {
            self.discard_offscreen(ctx.pixels_per_point());
        }
        let hide_now = std::mem::take(&mut self.hide_on_next_frame);
        // The widget is small enough to be left on screen.
        if first_frame
            && self.autostarted
            && self.has_tray
            && self.state.window().mode == Mode::Normal
        {
            self.hide_on_next_frame = true;
        }

        let expired = self.state.tick(now);
        let ringing = !self.state.countdowns().ringing().is_empty();
        let update_held = self.apply_update(ctx, ringing);
        let opened = self.handle_requests(ctx, ringing);
        if ringing && self.hidden {
            self.show_window(ctx);
            self.hide_after_alarm = true;
        }
        self.remember_outer(ctx);
        let changed = self.show_view(ctx, mode::view(self.state.window().mode, ringing), now);
        if self.view == Some(View::Alert) && (changed || expired) {
            bring_to_front(ctx);
        }

        let locked = ringing && (self.is_locked)();
        let window = self.state.window();
        self.alarm
            .update(ringing, locked, window.sound, window.volume);
        let pending: Vec<(u64, &str)> = self
            .state
            .countdowns()
            .ringing()
            .into_iter()
            .map(|countdown| (countdown.id(), countdown.name()))
            .collect();
        self.notices.update(&pending, locked);
        // Opening the window by hand outranks hiding it after sign-in.
        if hide_now && !opened {
            if ringing {
                self.hide_after_alarm = true;
            } else {
                self.hide_window(ctx);
            }
        }
        if !ringing && std::mem::take(&mut self.hide_after_alarm) {
            self.hide_window(ctx);
        }
        if !self.hidden {
            self.track_placement(ctx, now);
        }
        self.schedule();

        (ringing || update_held)
            .then_some(ALARM_POLL)
            .into_iter()
            .chain(self.hide_on_next_frame.then_some(Duration::ZERO))
            .chain(self.settle.wait(now.mono))
            .min()
    }

    fn discard_offscreen(&mut self, pixels_per_point: f32) {
        let mut window = self.state.window();
        // Each position is checked at the scale of the monitor it was saved on;
        // whole pixels are all the precision needed here.
        window.discard_offscreen(pixels_per_point, |[x, y]| {
            platform::is_on_screen(x.round() as i32, y.round() as i32)
        });
        self.state.set_window(window);
    }

    fn remember_outer(&mut self, ctx: &egui::Context) {
        let ppp = ctx.pixels_per_point();
        // There is no rectangle while minimised, so the last known one is kept.
        if let Some(rect) = ctx.input(|input| input.viewport().outer_rect) {
            let px = rect * ppp;
            self.last_outer_px = Some([
                px.min.x.round() as i32,
                px.min.y.round() as i32,
                px.max.x.round() as i32,
                px.max.y.round() as i32,
            ]);
        }
    }

    /// Reshapes the window if `target` is not what it shows. Returns whether it
    /// did.
    fn show_view(&mut self, ctx: &egui::Context, target: View, now: Now) -> bool {
        if self.view == Some(target) {
            return false;
        }
        let ppp = ctx.pixels_per_point();
        let area = platform::work_area(self.last_outer_px)
            .map(|px| mode::area_in_points(px, ppp))
            .or_else(|| {
                ctx.input(|input| input.viewport().monitor_size)
                    .map(|size| Rect::from_min_size(Pos2::ZERO, size))
            });
        let height = mode::widget_height(self.state.countdowns().items().len(), area);
        for command in mode::commands(self.view, target, &self.state.window(), area, height, ppp) {
            ctx.send_viewport_cmd(command);
        }
        self.view = Some(target);
        self.observe_from = Some(now.mono + RESHAPE_GRACE);
        true
    }

    fn track_placement(&mut self, ctx: &egui::Context, now: Now) {
        let Some(view) = self.view else {
            return;
        };
        if self.observe_from.is_none_or(|from| now.mono >= from) {
            let mut window = self.state.window();
            ctx.input(|input| {
                mode::observe(&mut window, view, input.viewport(), input.pixels_per_point)
            });
            if window != self.state.window() {
                self.state.set_window(window);
                self.settle.changed(now.mono);
            }
        }
        if self.settle.is_due(now.mono) {
            self.state.save_window();
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui, now: Now) {
        match self.view.unwrap_or(View::Normal) {
            View::Normal => self.normal(ui, now),
            View::Widget => self.widget(ui, now),
            View::Alert => self.alert(ui, now),
        }
    }

    fn alert(&mut self, ui: &mut egui::Ui, now: Now) {
        let mut minutes = self.state.window().snooze.get();
        let ringing = self.state.countdowns().ringing();
        let action = alert::show(ui, &ringing, &mut minutes, now);
        self.state.set_snooze_minutes(SnoozeMinutes::new(minutes));
        if let Some(action) = action {
            self.on_alert(action, minutes, now);
            ui.ctx().request_repaint();
        }
    }

    fn on_alert(&mut self, action: AlertAction, minutes: u32, now: Now) {
        match action {
            AlertAction::Stop => self.state.stop_alarm(now, &self.zone),
            AlertAction::Snooze => {
                self.state.set_snooze_minutes(SnoozeMinutes::new(minutes));
                self.state.snooze_alarm(now);
            }
        }
    }

    /// Time until a displayed countdown changes, if any is running.
    fn next_change(&self, now: Now) -> Option<Duration> {
        self.state
            .countdowns()
            .items()
            .iter()
            .filter(|countdown| countdown.is_counting())
            .map(|countdown| until_next_second(countdown.remaining(now)))
            .min()
    }

    /// Where the content starts, below the title bar if it is drawn over it.
    fn top_margin(&self) -> f32 {
        self.view
            .map_or(0.0, |view| mode::top_inset(view, self.titlebar_inset))
    }

    fn normal(&mut self, ui: &mut egui::Ui, now: Now) {
        let ctx = ui.ctx().clone();

        let frame = egui::Frame::central_panel(ui.style());
        let mut margin = frame.inner_margin;
        margin.top = margin.top.saturating_add(self.top_margin().round() as i8);
        frame.inner_margin(margin).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.horizontal(|ui| {
                if ui.add(Button::new("Nuevo")).clicked() {
                    self.editor = Some(Editor::new(now.utc, &self.zone));
                }
                if ui.add(Button::new("Fijar")).clicked() {
                    self.pin();
                    ui.ctx().request_repaint();
                }
                if ui.add(Button::new("Ajustes")).clicked() {
                    self.settings.open();
                }
            });
            if let Some(message) = self.state.message() {
                ui.colored_label(ui.visuals().warn_fg_color, message);
            }
            ui.separator();
            self.list(ui, now);
        });

        self.form(&ctx);
        self.delete_confirmation(&ctx);
        let window = self.state.window();
        let status = self.update_status();
        if let Some(action) = self
            .settings
            .show(&ctx, window.sound, window.volume, status)
        {
            self.on_settings(action);
            ctx.request_repaint();
        }
    }

    fn on_settings(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::Autostart(enabled) => self.settings.set_autostart(enabled),
            SettingsAction::Sound(sound) => self.state.set_sound(sound),
            SettingsAction::Preview => {
                let window = self.state.window();
                self.alarm.preview(window.sound, window.volume);
            }
            SettingsAction::Volume { volume, released } => {
                self.state.set_volume(volume);
                if released {
                    self.state.save_volume();
                }
            }
            SettingsAction::CheckUpdate => {
                if let Some(updater) = &mut self.updater {
                    let repaint = self.repaint.clone();
                    updater.start(move || repaint.request_repaint());
                }
            }
            SettingsAction::Close => self.settings.close(),
        }
    }

    fn update_status(&self) -> Option<Status> {
        self.updater.as_ref().map(Updater::status)
    }

    fn widget(&mut self, ui: &mut egui::Ui, now: Now) {
        let action = widget::show(ui, &self.state.countdowns().sorted(now), now);
        match action {
            Some(WidgetAction::Drag) => ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag),
            Some(WidgetAction::ShowNormal) => {
                self.state.set_mode(Mode::Normal);
                ui.ctx().request_repaint();
            }
            Some(WidgetAction::Quit) => self.quit(ui.ctx()),
            None => {}
        }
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
            Some(Action::Pause(id)) => self.state.pause(id, now),
            Some(Action::Resume(id)) => self.state.resume(id, now),
            Some(Action::Stop(id)) => self.state.stop(id),
            Some(Action::Restart(id)) => self.state.restart(id, now),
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

    /// Whether the form edits a timer whose duration cannot change now.
    fn editor_duration_locked(&self) -> bool {
        self.editor
            .as_ref()
            .and_then(|editor| editor.id)
            .and_then(|id| self.state.countdowns().get(id))
            .is_some_and(Countdown::duration_locked)
    }

    fn form(&mut self, ctx: &egui::Context) {
        let locked = self.editor_duration_locked();
        let Some(editor) = &mut self.editor else {
            return;
        };
        let just_opened = editor.just_opened;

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
            if editor.just_opened {
                name.request_focus();
                editor.just_opened = false;
            }

            if editor.is_date {
                ui.label("Fecha (día / mes / año)");
                ui.horizontal(|ui| {
                    wheel::number(ui, editor, Field::Day);
                    ui.label("/");
                    wheel::number(ui, editor, Field::Month);
                    ui.label("/");
                    wheel::number(ui, editor, Field::Year);
                });
                ui.label("Hora");
                ui.horizontal(|ui| {
                    wheel::number(ui, editor, Field::Hour);
                    ui.label(":");
                    wheel::number(ui, editor, Field::Minute);
                });
                ui.label("Repetición");
                ComboBox::from_id_salt("repeat")
                    .selected_text(repeat_choice(editor.date_repeat))
                    .show_ui(ui, |ui| {
                        for repeat in [Repeat::Never, Repeat::Daily, Repeat::Weekly] {
                            ui.selectable_value(
                                &mut editor.date_repeat,
                                repeat,
                                repeat_choice(repeat),
                            );
                        }
                    });
            } else {
                ui.label("Duración");
                ui.add_enabled_ui(!locked, |ui| {
                    ui.horizontal(|ui| {
                        wheel::number(ui, editor, Field::Hours);
                        wheel::number(ui, editor, Field::Minutes);
                        wheel::number(ui, editor, Field::Seconds);
                    });
                });
                if locked {
                    ui.weak("Pulsa «Parar» para poder cambiar la duración.");
                }
                ui.checkbox(&mut editor.timer_repeats, "Repetir al detener");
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

        // Enter on a focused button that opened the editor must not also accept it.
        accept |= !just_opened && ctx.input(|input| input.key_pressed(Key::Enter));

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
        if let Some(wait) = self.update(ctx, Now::read()) {
            ctx.request_repaint_after(wait);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Now::read();

        // The change of view that needs it takes effect after the frame, so
        // the next one measures it.
        let inset = mode::to_egui_points(
            platform::keep_titlebar_transparent(frame),
            ctx.native_pixels_per_point(),
            ctx.pixels_per_point(),
        );
        if (inset - self.titlebar_inset).abs() > 0.5 {
            self.titlebar_inset = inset;
            ctx.request_repaint();
        }

        self.draw(ui, now);
        // The actions above may have changed what expires next.
        self.schedule();

        if let Some(delay) = self.next_change(now) {
            ctx.request_repaint_after(delay);
        }
    }

    /// Only the widget has see-through corners.
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.view == Some(View::Widget) {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.state.save_window();
    }
}

fn row(ui: &mut egui::Ui, countdown: &Countdown, now: Now, action: &mut Option<Action>) {
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(countdown.name()).strong()).truncate());
        ui.horizontal(|ui| {
            let text = remaining_text(ui, countdown, now);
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
        if matches!(countdown.kind(), Kind::Timer { .. }) {
            timer_controls(ui, countdown, action);
        }
        if let Some(note) = repeat_note(countdown.repeat()) {
            ui.weak(note);
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimerButton {
    Pause,
    Resume,
    /// Runs a stopped timer.
    Start,
    Stop,
    Restart,
}

/// The buttons a timer offers in its current state.
fn timer_buttons(countdown: &Countdown) -> &'static [TimerButton] {
    use TimerButton::{Pause, Restart, Resume, Start, Stop};

    if countdown.is_stopped() {
        &[Start]
    } else if countdown.is_paused() {
        &[Resume, Stop, Restart]
    } else if countdown.snoozed_until().is_some() {
        &[Stop, Restart]
    } else if countdown.is_finished() {
        &[Restart]
    } else {
        &[Pause, Stop, Restart]
    }
}

fn timer_controls(ui: &mut egui::Ui, countdown: &Countdown, action: &mut Option<Action>) {
    let id = countdown.id();
    ui.horizontal(|ui| {
        for &button in timer_buttons(countdown) {
            let (label, chosen) = match button {
                TimerButton::Pause => ("Pausar", Action::Pause(id)),
                TimerButton::Resume => ("Reanudar", Action::Resume(id)),
                TimerButton::Start => ("Iniciar", Action::Restart(id)),
                TimerButton::Stop => ("Parar", Action::Stop(id)),
                TimerButton::Restart => ("Reiniciar", Action::Restart(id)),
            };
            if ui.button(label).clicked() {
                *action = Some(chosen);
            }
        }
        if countdown.is_stopped() {
            ui.weak("Parado");
        } else if countdown.is_paused() {
            ui.weak("En pausa");
        }
    });
}

/// Where the user's own alarm sound goes: next to the data file.
fn custom_sound_path(data: Option<PathBuf>) -> Option<PathBuf> {
    data.map(|data| data.with_file_name(CUSTOM_SOUND_FILE))
}

/// The option offered for a date.
fn repeat_choice(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::Daily => "Cada día",
        Repeat::Weekly => "Cada semana",
        Repeat::Never | Repeat::Restart => "No se repite",
    }
}

/// What the list says under a repeating countdown.
fn repeat_note(repeat: Repeat) -> Option<&'static str> {
    match repeat {
        Repeat::Never => None,
        Repeat::Restart => Some("Se repite al detener"),
        Repeat::Daily => Some("Se repite cada día"),
        Repeat::Weekly => Some("Se repite cada semana"),
    }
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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use std::sync::atomic::Ordering;
    use std::sync::mpsc::Sender;

    use eframe::egui::{Event, Modifiers, RawInput, ViewportEvent, ViewportId};

    use super::*;
    use crate::alarm::{Notifier, Sound};
    use crate::domain::draft::Draft;
    use crate::domain::window::{AlarmSound, Volume};
    use crate::platform::Autostart;
    use crate::update::UpdateError;
    use crate::update::fake::{FakeSource, INSTALLED_AT, NEW_EXE, finish};

    struct Recorder(Rc<RefCell<Vec<&'static str>>>);

    impl Sound for Recorder {
        fn start(&mut self, _sound: AlarmSound, _volume: Volume) {
            self.0.borrow_mut().push("start");
        }

        fn stop(&mut self) {
            self.0.borrow_mut().push("stop");
        }

        fn preview(&mut self, sound: AlarmSound, volume: Volume) {
            self.0.borrow_mut().push(match (sound.get(), volume.get()) {
                (3, 100) => "preview 3",
                (3, 40) => "preview 3 at 40",
                _ => "preview other",
            });
        }
    }

    /// Records what is asked of it; `broken` refuses every change.
    struct FakeAutostart {
        asked: Rc<RefCell<Vec<bool>>>,
        enabled: bool,
        broken: bool,
    }

    impl Autostart for FakeAutostart {
        fn is_enabled(&self) -> bool {
            self.enabled
        }

        fn set(&mut self, enabled: bool) -> std::io::Result<()> {
            self.asked.borrow_mut().push(enabled);
            if self.broken {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            self.enabled = enabled;
            Ok(())
        }
    }

    fn app_with_autostart(broken: bool) -> (App, Rc<RefCell<Vec<bool>>>) {
        let asked = Rc::default();
        let mut app = app();
        app.settings = Settings::new(Some(Box::new(FakeAutostart {
            asked: Rc::clone(&asked),
            enabled: false,
            broken,
        })));
        app.settings.open();
        (app, asked)
    }

    struct Toasts(Rc<RefCell<Vec<String>>>);

    impl Notifier for Toasts {
        fn notify(&mut self, _title: &str, body: &str) {
            self.0.borrow_mut().push(body.to_owned());
        }
    }

    struct Fakes {
        toasts: Rc<RefCell<Vec<String>>>,
        sound: Rc<RefCell<Vec<&'static str>>>,
        locked: Rc<Cell<bool>>,
    }

    /// Without a storage path, nothing is written to disk.
    fn app_with_fakes() -> (App, Fakes) {
        let fakes = Fakes {
            toasts: Rc::default(),
            sound: Rc::default(),
            locked: Rc::default(),
        };
        let locked = Rc::clone(&fakes.locked);
        let app = App::with(
            AppState::load(None, Now::read()),
            Scheduler::spawn(|| {}),
            Alarm::new(Box::new(Recorder(Rc::clone(&fakes.sound)))),
            Notices::new(Box::new(Toasts(Rc::clone(&fakes.toasts)))),
            Box::new(move || locked.get()),
            TimeZone::UTC,
        );
        (app, fakes)
    }

    fn app() -> App {
        app_with_fakes().0
    }

    fn add_minute_timer(app: &mut App, now: Now) {
        let draft = Draft::Timer {
            repeat: Repeat::Never,
            name: "Pasta".into(),
            hours: 0,
            minutes: 1,
            seconds: 0,
        };
        app.state.create(&draft, now, &app.zone).unwrap();
    }

    fn later(from: Now, seconds: u64) -> Now {
        Now {
            mono: from.mono + Duration::from_secs(seconds),
            utc: from.utc + Duration::from_secs(seconds),
        }
    }

    /// Runs the logic of one frame and returns when it asks to run again.
    fn update(ctx: &egui::Context, app: &mut App, now: Now) -> Option<Duration> {
        let mut wake = None;
        ctx.run_ui(RawInput::default(), |ui| wake = app.update(ui.ctx(), now))
            .drop_without_applying_deltas();
        wake
    }

    fn enter() -> RawInput {
        RawInput {
            events: vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        }
    }

    fn frame(ctx: &egui::Context, app: &mut App, input: RawInput) {
        ctx.run_pass(input, |ctx| app.form(ctx))
            .drop_without_applying_deltas();
    }

    fn names(app: &App) -> Vec<&str> {
        app.state
            .countdowns()
            .items()
            .iter()
            .map(Countdown::name)
            .collect()
    }

    #[test]
    fn enter_that_opens_the_editor_does_not_accept_it() {
        let ctx = egui::Context::default();
        let mut app = app();
        app.editor = Some(Editor::new(Now::read().utc, &app.zone));

        frame(&ctx, &mut app, enter());

        assert!(app.editor.is_some());
        assert!(names(&app).is_empty());

        app.editor.as_mut().unwrap().name = "Pasta".into();
        frame(&ctx, &mut app, enter());

        assert!(app.editor.is_none());
        assert_eq!(names(&app), ["Pasta"]);
    }

    #[test]
    fn enter_that_opens_an_existing_countdown_does_not_save_it() {
        let ctx = egui::Context::default();
        let mut app = app();
        let draft = Draft::Timer {
            repeat: Repeat::Never,
            name: "Pasta".into(),
            hours: 0,
            minutes: 1,
            seconds: 0,
        };
        app.state.create(&draft, Now::read(), &app.zone).unwrap();
        let countdown = &app.state.countdowns().items()[0];
        app.editor = Some(Editor::edit(countdown, &app.zone));

        frame(&ctx, &mut app, enter());

        assert!(app.editor.is_some());

        app.editor.as_mut().unwrap().name = "Arroz".into();
        frame(&ctx, &mut app, enter());

        assert!(app.editor.is_none());
        assert_eq!(names(&app), ["Arroz"]);
    }

    #[test]
    fn pin_switches_to_widget() {
        let ctx = egui::Context::default();
        let mut app = app();
        let now = Now::read();
        update(&ctx, &mut app, now);
        assert_eq!(app.view, Some(View::Normal));

        app.pin();
        update(&ctx, &mut app, now);

        assert_eq!(app.view, Some(View::Widget));
        assert_eq!(app.state.window().mode, Mode::Widget);
    }

    #[test]
    fn expiry_while_in_widget_shows_alert() {
        let ctx = egui::Context::default();
        let (mut app, fakes) = app_with_fakes();
        let now = Now::read();
        add_minute_timer(&mut app, now);
        app.pin();
        update(&ctx, &mut app, now);

        update(&ctx, &mut app, later(now, 60));

        assert_eq!(app.view, Some(View::Alert));
        assert_eq!(*fakes.sound.borrow(), ["start"]);

        app.state.stop_alarm(later(now, 60), &app.zone);
        update(&ctx, &mut app, later(now, 61));

        assert_eq!(app.view, Some(View::Widget));
        assert_eq!(*fakes.sound.borrow(), ["start", "stop"]);
    }

    #[test]
    fn locked_pc_keeps_polling() {
        let ctx = egui::Context::default();
        let (mut app, fakes) = app_with_fakes();
        let now = Now::read();
        add_minute_timer(&mut app, now);
        fakes.locked.set(true);
        assert_eq!(update(&ctx, &mut app, now), None);

        let wake = update(&ctx, &mut app, later(now, 60));

        assert!(wake.is_some_and(|wait| wait <= Duration::from_secs(1)));
        assert!(fakes.sound.borrow().is_empty());

        fakes.locked.set(false);
        update(&ctx, &mut app, later(now, 61));
        assert_eq!(*fakes.sound.borrow(), ["start"]);
    }

    #[test]
    fn editor_survives_an_alarm() {
        let ctx = egui::Context::default();
        let mut app = app();
        let now = Now::read();
        add_minute_timer(&mut app, now);
        let mut editor = Editor::new(now.utc, &app.zone);
        editor.name = "Arroz".into();
        editor.just_opened = false;
        app.editor = Some(editor);

        update(&ctx, &mut app, later(now, 60));
        ctx.run_ui(enter(), |ui| app.draw(ui, later(now, 60)))
            .drop_without_applying_deltas();

        assert_eq!(app.view, Some(View::Alert));
        assert_eq!(app.editor.as_ref().map(|e| e.name.as_str()), Some("Arroz"));
        // Neither saved by Enter, nor was the alarm stopped by it.
        assert_eq!(names(&app), ["Pasta"]);
        assert_eq!(app.state.countdowns().ringing().len(), 1);
    }

    #[test]
    fn snoozing_returns_to_previous_view_and_stops_sound() {
        let ctx = egui::Context::default();
        let (mut app, fakes) = app_with_fakes();
        let now = Now::read();
        add_minute_timer(&mut app, now);
        app.pin();
        update(&ctx, &mut app, later(now, 60));

        app.on_alert(AlertAction::Snooze, 5, later(now, 60));
        update(&ctx, &mut app, later(now, 61));

        assert_eq!(app.view, Some(View::Widget));
        assert_eq!(*fakes.sound.borrow(), ["start", "stop"]);
    }

    #[test]
    fn snoozed_alarm_rings_again() {
        let ctx = egui::Context::default();
        let (mut app, fakes) = app_with_fakes();
        let now = Now::read();
        add_minute_timer(&mut app, now);
        update(&ctx, &mut app, later(now, 60));
        app.on_alert(AlertAction::Snooze, 5, later(now, 60));
        update(&ctx, &mut app, later(now, 61));

        update(&ctx, &mut app, later(now, 360));

        assert_eq!(app.view, Some(View::Alert));
        assert_eq!(*fakes.sound.borrow(), ["start", "stop", "start"]);
    }

    #[test]
    fn enter_does_not_snooze() {
        let ctx = egui::Context::default();
        let mut app = app();
        let now = Now::read();
        add_minute_timer(&mut app, now);
        update(&ctx, &mut app, later(now, 60));

        for _ in 0..2 {
            ctx.run_ui(enter(), |ui| app.draw(ui, later(now, 60)))
                .drop_without_applying_deltas();
        }

        assert_eq!(app.state.countdowns().ringing().len(), 1);
    }

    #[test]
    fn paused_countdown_requests_no_repaint() {
        let mut app = app();
        let now = Now::read();
        add_minute_timer(&mut app, now);
        assert_eq!(app.next_change(now), Some(Duration::from_secs(1)));

        app.state.pause(1, now);

        assert_eq!(app.next_change(now), None);
    }

    #[test]
    fn expiry_sends_one_toast() {
        let ctx = egui::Context::default();
        let (mut app, fakes) = app_with_fakes();
        let now = Now::read();
        add_minute_timer(&mut app, now);

        update(&ctx, &mut app, later(now, 60));
        update(&ctx, &mut app, later(now, 61));

        assert_eq!(*fakes.toasts.borrow(), ["Pasta"]);
    }

    /// An app with a tray icon, past its first frame, and the sender that
    /// stands in for the tray.
    fn app_in_tray(ctx: &egui::Context, now: Now) -> (App, Sender<ShellEvent>) {
        let mut app = app();
        let (sender, events) = mpsc::channel();
        app.events = events;
        app.has_tray = true;
        update(ctx, &mut app, now);
        (app, sender)
    }

    /// Runs one frame and returns what was asked of the window.
    fn commands(
        ctx: &egui::Context,
        app: &mut App,
        now: Now,
        input: RawInput,
    ) -> Vec<ViewportCommand> {
        let output = ctx.run_ui(input, |ui| {
            app.update(ui.ctx(), now);
        });
        let commands = output.viewport_output[&ViewportId::ROOT].commands.clone();
        output.drop_without_applying_deltas();
        commands
    }

    fn close_request() -> RawInput {
        let mut input = RawInput::default();
        input
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .events
            .push(ViewportEvent::Close);
        input
    }

    const HIDE: ViewportCommand = ViewportCommand::Visible(false);
    const SHOW: ViewportCommand = ViewportCommand::Visible(true);

    #[test]
    fn close_hides_to_tray() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let (mut app, _tray) = app_in_tray(&ctx, now);

        let sent = commands(&ctx, &mut app, now, close_request());

        assert!(sent.contains(&ViewportCommand::CancelClose));
        assert!(sent.contains(&HIDE));
        assert!(app.hidden);
    }

    #[test]
    fn quit_really_closes() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let (mut app, tray) = app_in_tray(&ctx, now);
        tray.send(ShellEvent::Quit).unwrap();

        let sent = commands(&ctx, &mut app, now, RawInput::default());
        assert!(sent.contains(&ViewportCommand::Close));

        let sent = commands(&ctx, &mut app, now, close_request());
        assert!(!sent.contains(&ViewportCommand::CancelClose));
    }

    #[test]
    fn close_quits_when_there_is_no_tray() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let mut app = app();
        update(&ctx, &mut app, now);

        let sent = commands(&ctx, &mut app, now, close_request());

        assert!(!sent.contains(&ViewportCommand::CancelClose));
        assert!(!sent.contains(&HIDE));
    }

    #[test]
    fn close_cannot_dismiss_a_ringing_alarm() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let (mut app, _tray) = app_in_tray(&ctx, now);
        add_minute_timer(&mut app, now);
        update(&ctx, &mut app, later(now, 60));

        let sent = commands(&ctx, &mut app, later(now, 61), close_request());

        assert!(sent.contains(&ViewportCommand::CancelClose));
        assert!(!sent.contains(&HIDE));
    }

    #[test]
    fn tray_open_shows_window() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let (mut app, tray) = app_in_tray(&ctx, now);
        commands(&ctx, &mut app, now, close_request());
        tray.send(ShellEvent::Open).unwrap();

        let sent = commands(&ctx, &mut app, now, RawInput::default());

        assert!(sent.contains(&SHOW));
        assert!(sent.contains(&ViewportCommand::Focus));
        assert!(!app.hidden);
    }

    #[test]
    fn alarm_shows_hidden_window() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let (mut app, _tray) = app_in_tray(&ctx, now);
        add_minute_timer(&mut app, now);
        commands(&ctx, &mut app, now, close_request());

        let sent = commands(&ctx, &mut app, later(now, 60), RawInput::default());

        assert!(sent.contains(&SHOW));
        assert_eq!(app.view, Some(View::Alert));
        assert!(!app.hidden);
    }

    #[test]
    fn stopping_alarm_hides_it_again() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let (mut app, _tray) = app_in_tray(&ctx, now);
        add_minute_timer(&mut app, now);
        commands(&ctx, &mut app, now, close_request());
        update(&ctx, &mut app, later(now, 60));
        app.on_alert(AlertAction::Stop, 5, later(now, 60));

        let sent = commands(&ctx, &mut app, later(now, 61), RawInput::default());

        assert_eq!(sent.last(), Some(&HIDE), "after reshaping the window");
        assert!(app.hidden);
    }

    /// An app that Windows started, before its first frame.
    fn autostarted(has_tray: bool) -> App {
        let mut app = app();
        app.has_tray = has_tray;
        app.autostarted = true;
        app
    }

    #[test]
    fn autostart_hides_after_first_frame() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let mut app = autostarted(true);

        // eframe shows the window after the first frame, whatever it asks for.
        let first = commands(&ctx, &mut app, now, RawInput::default());
        let second = commands(&ctx, &mut app, now, RawInput::default());

        assert!(!first.contains(&HIDE));
        assert!(second.contains(&HIDE));
        assert!(app.hidden);
    }

    #[test]
    fn autostart_in_widget_mode_stays_visible() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let mut app = autostarted(true);
        app.pin();

        update(&ctx, &mut app, now);
        update(&ctx, &mut app, now);

        assert!(!app.hidden);
        assert_eq!(app.view, Some(View::Widget));
    }

    #[test]
    fn autostart_with_ringing_alarm_shows_alert_then_hides() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let mut app = autostarted(true);
        add_minute_timer(&mut app, now);

        update(&ctx, &mut app, later(now, 60));
        update(&ctx, &mut app, later(now, 60));
        assert_eq!(app.view, Some(View::Alert));
        assert!(!app.hidden);

        app.on_alert(AlertAction::Stop, 5, later(now, 60));
        update(&ctx, &mut app, later(now, 61));

        assert!(app.hidden);
    }

    #[test]
    fn opening_right_after_autostart_keeps_the_window() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let mut app = autostarted(true);
        let (tray, events) = mpsc::channel();
        app.events = events;
        update(&ctx, &mut app, now);
        tray.send(ShellEvent::Open).unwrap();

        let sent = commands(&ctx, &mut app, now, RawInput::default());

        assert!(sent.contains(&SHOW));
        assert!(!sent.contains(&HIDE));
        assert!(!app.hidden);
    }

    #[test]
    fn opening_right_after_autostart_keeps_the_window_after_the_alarm() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let mut app = autostarted(true);
        let (tray, events) = mpsc::channel();
        app.events = events;
        add_minute_timer(&mut app, now);
        update(&ctx, &mut app, now);
        tray.send(ShellEvent::Open).unwrap();
        update(&ctx, &mut app, later(now, 60));
        assert_eq!(app.view, Some(View::Alert));

        app.on_alert(AlertAction::Stop, 5, later(now, 60));
        let sent = commands(&ctx, &mut app, later(now, 61), RawInput::default());

        assert!(!sent.contains(&HIDE));
        assert!(!app.hidden);
    }

    #[test]
    fn autostart_without_tray_stays_visible() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let mut app = autostarted(false);

        update(&ctx, &mut app, now);
        let sent = commands(&ctx, &mut app, now, RawInput::default());

        assert!(!sent.contains(&HIDE));
        assert!(!app.hidden);
    }

    #[test]
    fn manual_start_is_visible() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let (mut app, _tray) = app_in_tray(&ctx, now);

        let sent = commands(&ctx, &mut app, now, RawInput::default());

        assert!(!sent.contains(&HIDE));
        assert!(!app.hidden);
    }

    #[test]
    fn toggling_autostart_calls_the_registry() {
        let (mut app, asked) = app_with_autostart(false);

        app.on_settings(SettingsAction::Autostart(true));

        assert_eq!(*asked.borrow(), [true]);
        let panel = app.settings.panel().unwrap();
        assert_eq!(panel.autostart, Some(true));
        assert!(!panel.failed);
    }

    #[test]
    fn autostart_failure_is_reported() {
        let (mut app, _asked) = app_with_autostart(true);

        app.on_settings(SettingsAction::Autostart(true));

        let panel = app.settings.panel().unwrap();
        assert_eq!(panel.autostart, Some(false));
        assert!(panel.failed);
    }

    #[test]
    fn preview_plays_the_choice_once() {
        let (mut app, fakes) = app_with_fakes();
        app.on_settings(SettingsAction::Sound(AlarmSound::new(3)));

        app.on_settings(SettingsAction::Preview);

        assert_eq!(app.state.window().sound, AlarmSound::new(3));
        assert_eq!(*fakes.sound.borrow(), ["preview 3"]);
    }

    #[test]
    fn stopping_repeating_alarm_reschedules() {
        let ctx = egui::Context::default();
        let (mut app, fakes) = app_with_fakes();
        let now = Now::read();
        let draft = Draft::Timer {
            name: "Pomodoro".into(),
            hours: 0,
            minutes: 1,
            seconds: 0,
            repeat: Repeat::Restart,
        };
        app.state.create(&draft, now, &app.zone).unwrap();
        update(&ctx, &mut app, later(now, 60));

        app.on_alert(AlertAction::Stop, 5, later(now, 60));
        update(&ctx, &mut app, later(now, 61));
        assert_eq!(app.view, Some(View::Normal));

        update(&ctx, &mut app, later(now, 120));

        assert_eq!(app.view, Some(View::Alert), "the next round rings");
        assert_eq!(*fakes.sound.borrow(), ["start", "stop", "start"]);
    }

    fn app_with_updater(source: FakeSource) -> (App, Arc<FakeSource>) {
        let source = Arc::new(source);
        let mut app = app();
        app.updater = Some(Updater::new(source.clone(), "1.2.0"));
        (app, source)
    }

    /// Presses the button and waits for the answer, without a frame in between.
    fn check_for_update(app: &mut App) -> Status {
        app.on_settings(SettingsAction::CheckUpdate);
        finish(app.updater.as_mut().unwrap())
    }

    #[test]
    fn check_button_starts_a_search() {
        let (mut app, source) = app_with_updater(FakeSource::offering("1.2.0"));
        assert_eq!(app.update_status(), Some(Status::Idle));

        assert_eq!(check_for_update(&mut app), Status::UpToDate);

        assert_eq!(source.searches.load(Ordering::SeqCst), 1);
        assert_eq!(app.update_status(), Some(Status::UpToDate));
    }

    #[test]
    fn installs_and_quits_when_ready() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let (mut app, source) = app_with_updater(FakeSource::offering("1.3.0"));
        app.has_tray = true;
        update(&ctx, &mut app, now);
        assert_eq!(check_for_update(&mut app), Status::Ready);

        let sent = commands(&ctx, &mut app, now, RawInput::default());

        assert!(sent.contains(&ViewportCommand::Close));
        assert_eq!(*source.installed.lock().unwrap(), [NEW_EXE.to_vec()]);
        assert_eq!(app.restart.take(), Some(PathBuf::from(INSTALLED_AT)));
        // With a tray, closing would otherwise only hide the window.
        let sent = commands(&ctx, &mut app, now, close_request());
        assert!(!sent.contains(&ViewportCommand::CancelClose));
    }

    #[test]
    fn waits_for_ringing_alarm_before_installing() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let (mut app, source) = app_with_updater(FakeSource::offering("1.3.0"));
        add_minute_timer(&mut app, now);
        assert_eq!(check_for_update(&mut app), Status::Ready);

        let sent = commands(&ctx, &mut app, later(now, 60), RawInput::default());

        assert!(!sent.contains(&ViewportCommand::Close));
        assert!(source.installed.lock().unwrap().is_empty());

        app.on_alert(AlertAction::Stop, 5, later(now, 60));
        let sent = commands(&ctx, &mut app, later(now, 61), RawInput::default());

        assert!(sent.contains(&ViewportCommand::Close));
        assert_eq!(source.installed.lock().unwrap().len(), 1);
    }

    #[test]
    fn waits_for_open_form_before_installing() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let (mut app, source) = app_with_updater(FakeSource::offering("1.3.0"));
        app.editor = Some(Editor::new(now.utc, &app.zone));
        assert_eq!(check_for_update(&mut app), Status::Ready);

        // Closing the form asks for no frame of its own, so one is scheduled.
        assert!(app.update(&ctx, now).is_some());
        assert!(source.installed.lock().unwrap().is_empty());
        assert!(app.editor.is_some());

        app.editor = None;
        let sent = commands(&ctx, &mut app, later(now, 1), RawInput::default());

        assert!(sent.contains(&ViewportCommand::Close));
        assert_eq!(source.installed.lock().unwrap().len(), 1);
    }

    #[test]
    fn failed_install_keeps_running() {
        let ctx = egui::Context::default();
        let now = Now::read();
        let mut broken = FakeSource::offering("1.3.0");
        broken.broken_install = true;
        let (mut app, _source) = app_with_updater(broken);
        assert_eq!(check_for_update(&mut app), Status::Ready);

        let sent = commands(&ctx, &mut app, now, RawInput::default());

        assert!(!sent.contains(&ViewportCommand::Close));
        assert_eq!(app.restart.take(), None);
        assert_eq!(
            app.update_status(),
            Some(Status::Failed(UpdateError::Install))
        );
    }

    #[test]
    fn update_is_unavailable_without_updater() {
        let mut plain = app();
        plain.on_settings(SettingsAction::CheckUpdate);
        assert_eq!(plain.update_status(), None);

        let (able, _source) = app_with_updater(FakeSource::offering("1.2.0"));
        assert_eq!(able.update_status(), Some(Status::Idle));
    }

    #[test]
    fn buttons_match_the_timer_state() {
        use TimerButton::{Pause, Restart, Resume, Start, Stop};

        let now = Now::read();
        let minute = Duration::from_secs(60);
        let running = Countdown::timer(1, "Pasta".into(), minute, now);
        let mut paused = running.clone();
        paused.pause(now);
        let mut stopped = running.clone();
        stopped.stop();
        let mut finished = running.clone();
        finished.poll_expired(later(now, 60));
        let mut snoozed = finished.clone();
        snoozed.snooze(later(now, 60), minute);
        finished.dismiss(later(now, 60), &TimeZone::UTC);

        assert_eq!(timer_buttons(&running), [Pause, Stop, Restart]);
        assert_eq!(timer_buttons(&paused), [Resume, Stop, Restart]);
        assert_eq!(timer_buttons(&snoozed), [Stop, Restart]);
        assert_eq!(timer_buttons(&stopped), [Start]);
        assert_eq!(timer_buttons(&finished), [Restart]);
    }

    #[test]
    fn form_knows_when_the_duration_is_locked() {
        let now = Now::read();
        let mut app = app();
        assert!(!app.editor_duration_locked(), "no form");

        app.editor = Some(Editor::new(now.utc, &app.zone));
        assert!(!app.editor_duration_locked(), "new countdown");

        add_minute_timer(&mut app, now);
        let countdown = app.state.countdowns().get(1).unwrap();
        app.editor = Some(Editor::edit(countdown, &app.zone));
        assert!(app.editor_duration_locked(), "running");

        // The state may change while the form is open.
        app.state.stop(1);
        assert!(!app.editor_duration_locked(), "stopped");
    }

    #[test]
    fn settings_offer_the_sound_in_the_data_folder() {
        let dir = crate::storage::tests::TempDir::new("sound-in-data-folder");
        let sound = dir.file().with_file_name("alarm.wav");
        assert_eq!(custom_sound_path(Some(dir.file())), Some(sound.clone()));
        assert_eq!(custom_sound_path(None), None);
        std::fs::write(
            &sound,
            b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\
              \x02\0\x10\0data\x02\0\0\0\0\0",
        )
        .unwrap();

        let mut app = app();
        app.offer_custom_sound(custom_sound_path(Some(dir.file())));
        app.settings.open();

        assert!(app.settings.panel().unwrap().custom);
    }

    #[test]
    fn chosen_volume_reaches_the_preview() {
        let (mut app, fakes) = app_with_fakes();
        app.on_settings(SettingsAction::Sound(AlarmSound::new(3)));

        app.on_settings(SettingsAction::Volume {
            volume: Volume::new(40),
            released: true,
        });
        app.on_settings(SettingsAction::Preview);

        assert_eq!(app.state.window().volume, Volume::new(40));
        assert_eq!(*fakes.sound.borrow(), ["preview 3 at 40"]);
    }

    #[test]
    fn normal_view_leaves_room_for_the_titlebar() {
        let mut app = app();
        app.titlebar_inset = 28.0;

        // Before the first frame there is no view to ask.
        assert_eq!(app.top_margin(), 0.0);
        app.view = Some(View::Normal);
        assert_eq!(app.top_margin(), 28.0);
        app.view = Some(View::Widget);
        assert_eq!(app.top_margin(), 0.0);
        app.view = Some(View::Alert);
        assert_eq!(app.top_margin(), 0.0);
    }
}
