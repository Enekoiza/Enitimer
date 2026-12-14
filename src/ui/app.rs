//! The windows of the app, and what connects them to the state.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use jiff::tz::TimeZone;
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{
    CloseRequestResponse, ComponentHandle, LogicalPosition, Model, ModelRc, PhysicalPosition,
    Timer, TimerMode, VecModel, Weak,
};

use crate::alarm::{Alarm, Notices};
use crate::domain::countdown::{Now, time_between};
use crate::domain::format::format_elapsed;
use crate::domain::window::{AlarmSound, Position, SnoozeMinutes, Volume};
use crate::platform;
use crate::scheduler::Scheduler;
use crate::storage::Storage;
use crate::ui::form::Form;
use crate::ui::placement;
use crate::ui::settings::{self, Settings};
use crate::ui::settle::Settle;
use crate::ui::state::AppState;
use crate::ui::view_model::{self, Row, RowAction, Tone};
use crate::update::{Status, Updater};

mod generated {
    slint::include_modules!();
}
use generated::{AlertRow, AlertWindow, MainWindow, RowData, Tray};

/// How often the windows are brought up to date.
const REFRESH: Duration = Duration::from_millis(250);
/// The user's own alarm sound, in the data folder.
const CUSTOM_SOUND_FILE: &str = "alarm.wav";
/// The longest name a countdown can have.
const NAME_LIMIT: usize = 60;
/// Room for the buttons the system draws in the corner of the title bar.
const MACOS_BUTTONS: f32 = 64.0;

thread_local! {
    /// What the background threads ask the interface thread to run.
    static TICK: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Asks the interface thread to bring everything up to date. Callable from any
/// thread.
fn wake() {
    let _ = slint::invoke_from_event_loop(|| {
        TICK.with(|tick| {
            if let Some(tick) = &*tick.borrow() {
                tick();
            }
        });
    });
}

struct Inner {
    state: AppState,
    alarm: Alarm,
    notices: Notices,
    is_locked: Box<dyn Fn() -> bool>,
    zone: TimeZone,
    settings: Settings,
    scheduler: Scheduler,
    /// `None` if this copy cannot update itself.
    updater: Option<Updater>,
    /// Set to the executable to start once this copy has closed.
    restart: Rc<Cell<Option<PathBuf>>>,
    rows: Rc<VecModel<RowData>>,
    alert_rows: Rc<VecModel<AlertRow>>,
    /// The form being filled in, with what it keeps besides its fields.
    form: Option<Form>,
    /// The sounds the settings list, in order.
    sounds: Vec<AlarmSound>,
    settle: Settle,
    /// Closing only hides the window if there is a way to bring it back.
    has_tray: bool,
    alert_shown: bool,
    quitting: bool,
}

/// What the callbacks of the windows share.
#[derive(Clone)]
struct Handle {
    inner: Rc<RefCell<Inner>>,
    main: Weak<MainWindow>,
    alert: Weak<AlertWindow>,
}

impl Handle {
    /// Runs `action` unless the windows are gone or an action is already under
    /// way (a native menu runs its own loop, and ticks can arrive in it).
    fn run<T>(&self, action: impl FnOnce(&mut Inner, &MainWindow, &AlertWindow) -> T) -> Option<T> {
        let (main, alert) = (self.main.upgrade()?, self.alert.upgrade()?);
        let mut inner = self.inner.try_borrow_mut().ok()?;
        Some(action(&mut inner, &main, &alert))
    }
}

/// Connects a callback of `$window` to the method `$method` of `Inner`, which
/// takes both windows first and then what the callback gives.
macro_rules! connect {
    ($handle:expr, $window:ident . $register:ident, || $method:ident) => {{
        let handle = $handle.clone();
        $window.$register(move || {
            handle.run(|inner, main, alert| inner.$method(main, alert));
        });
    }};
    ($handle:expr, $window:ident . $register:ident, |$($arg:ident),+| $method:ident) => {{
        let handle = $handle.clone();
        $window.$register(move |$($arg),+| {
            handle.run(|inner, main, alert| inner.$method(main, alert, $($arg),+));
        });
    }};
}

pub fn run(
    autostarted: bool,
    restart: Rc<Cell<Option<PathBuf>>>,
) -> Result<(), slint::PlatformError> {
    select_backend()?;
    let main = MainWindow::new()?;
    let alert = AlertWindow::new()?;

    let custom_sound = custom_sound_path(Storage::default_path());
    let rows = Rc::new(VecModel::default());
    main.set_rows(ModelRc::from(Rc::clone(&rows)));
    let alert_rows = Rc::new(VecModel::default());
    alert.set_items(ModelRc::from(Rc::clone(&alert_rows)));
    main.set_custom_chrome(cfg!(windows));
    main.set_leading_inset(if cfg!(target_os = "macos") {
        MACOS_BUTTONS
    } else {
        0.0
    });
    main.set_version(env!("CARGO_PKG_VERSION").into());
    main.set_autostart_text(
        if cfg!(windows) {
            "Iniciar con Windows"
        } else {
            "Iniciar al abrir sesión"
        }
        .into(),
    );

    let mut settings = Settings::new(
        platform::RunKey::current()
            .map(|run_key| Box::new(run_key) as Box<dyn platform::Autostart>),
    );
    settings.set_custom_sound(custom_sound.clone());

    let tray = Tray::new().ok().filter(|tray| tray.show().is_ok());
    let inner = Inner {
        state: AppState::load(Storage::default_path(), Now::read()),
        alarm: Alarm::new(Box::new(platform::SystemSound::new(custom_sound))),
        notices: Notices::new(Box::new(platform::Toasts::new())),
        is_locked: Box::new(platform::is_session_locked),
        zone: TimeZone::system(),
        settings,
        scheduler: Scheduler::spawn(wake),
        updater: platform::GitHub::current()
            .map(|github| Updater::new(Arc::new(github), env!("CARGO_PKG_VERSION"))),
        restart,
        rows,
        alert_rows,
        form: None,
        sounds: Vec::new(),
        settle: Settle::default(),
        has_tray: tray.is_some(),
        alert_shown: false,
        quitting: false,
    };
    let handle = Handle {
        inner: Rc::new(RefCell::new(inner)),
        main: main.as_weak(),
        alert: alert.as_weak(),
    };

    wire_main(&main, &handle);
    wire_alert(&alert, &handle);
    if let Some(tray) = &tray {
        let (open, quit) = (handle.clone(), handle.clone());
        tray.on_open(move || {
            open.run(|_, main, _| show_main(main));
        });
        tray.on_quit(move || {
            quit.run(|inner, _, _| inner.quit());
        });
    }

    // Reached from the timer, and from the background threads through `wake`.
    let ticking = handle.clone();
    TICK.with(|tick| {
        *tick.borrow_mut() = Some(Box::new(move || {
            ticking.run(|inner, main, alert| inner.tick(main, alert));
        }));
    });
    let timer = Timer::default();
    let on_timer = handle.clone();
    timer.start(TimerMode::Repeated, REFRESH, move || {
        on_timer.run(|inner, main, alert| inner.tick(main, alert));
    });
    let on_open = handle.clone();
    platform::listen_for_show(move || {
        let on_open = on_open.main.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(main) = on_open.upgrade() {
                show_main(&main);
            }
        });
    });

    handle.run(|inner, main, alert| {
        inner.restore_position(main);
        inner.tick(main, alert);
        // Started with the session: out of the way, unless nothing could bring
        // it back.
        if !(autostarted && inner.has_tray) {
            let _ = main.show();
        }
    });

    let result = slint::run_event_loop_until_quit();
    handle.run(|inner, _, _| inner.state.save_window());
    TICK.with(|tick| tick.borrow_mut().take());
    drop(timer);
    drop(tray);
    result
}

/// The window keeps the system's buttons over a transparent title bar on macOS.
fn select_backend() -> Result<(), slint::PlatformError> {
    let selector = slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("femtovg".into());
    #[cfg(target_os = "macos")]
    let selector = {
        use winit::platform::macos::WindowAttributesExtMacOS;
        selector.with_winit_window_attributes_hook(|attributes| {
            attributes
                .with_titlebar_transparent(true)
                .with_fullsize_content_view(true)
                .with_title_hidden(true)
        })
    };
    selector.select()
}

fn wire_main(main: &MainWindow, handle: &Handle) {
    connect!(handle, main.on_new_countdown, || new_countdown);
    connect!(handle, main.on_form_accepted, || accept_form);
    connect!(handle, main.on_form_cancelled, || cancel_form);
    connect!(handle, main.on_row_action, |id, action| row_action);
    connect!(handle, main.on_row_restart, |id| row_restart);
    connect!(handle, main.on_row_stop, |id| row_stop);
    connect!(handle, main.on_row_edit, |id| row_edit);
    connect!(handle, main.on_row_delete, |id| row_delete);
    connect!(handle, main.on_delete_confirmed, || confirm_delete);
    connect!(handle, main.on_delete_cancelled, || cancel_delete);
    connect!(handle, main.on_toggle_pin, || toggle_pin);
    connect!(handle, main.on_move_to_corner, || move_to_corner);
    connect!(handle, main.on_open_settings, || open_settings);
    connect!(handle, main.on_close_settings, || close_settings);
    connect!(handle, main.on_autostart_toggled, |enabled| set_autostart);
    connect!(handle, main.on_sound_picked, |index| pick_sound);
    connect!(handle, main.on_preview_sound, || preview_sound);
    connect!(handle, main.on_volume_changed, |volume| change_volume);
    connect!(handle, main.on_volume_released, || save_volume);
    connect!(handle, main.on_check_update, || check_update);
    connect!(handle, main.on_close_window, || close_main);

    let window = main.as_weak();
    main.on_minimise(move || {
        if let Some(main) = window.upgrade() {
            main.window().set_minimized(true);
        }
    });
    let window = main.as_weak();
    main.on_drag(move || {
        if let Some(main) = window.upgrade() {
            main.window().with_winit_window(|window| {
                let _ = window.drag_window();
            });
        }
    });
    let closing = handle.clone();
    main.window().on_close_requested(move || {
        // Hiding without `close_main` could leave the app running with no
        // window and no tray to bring it back.
        if closing
            .run(|inner, main, alert| inner.close_main(main, alert))
            .is_some()
        {
            CloseRequestResponse::HideWindow
        } else {
            CloseRequestResponse::KeepWindowShown
        }
    });
}

fn wire_alert(alert: &AlertWindow, handle: &Handle) {
    connect!(handle, alert.on_stop, || stop_alarm);
    connect!(handle, alert.on_snooze, |minutes| snooze_alarm);
    // A pending alarm is only silenced by stopping or snoozing it.
    alert
        .window()
        .on_close_requested(|| CloseRequestResponse::KeepWindowShown);
}

fn show_main(main: &MainWindow) {
    let _ = main.show();
    main.window().set_minimized(false);
    main.window()
        .with_winit_window(|window| window.focus_window());
}

fn bring_to_front(alert: &AlertWindow) {
    alert.window().set_minimized(false);
    alert.window().with_winit_window(|window| {
        window.focus_window();
        window.request_user_attention(Some(winit::window::UserAttentionType::Critical));
    });
}

/// Puts the alert in the middle of the usable part of its screen, as the
/// system would otherwise leave it near a corner on Windows. `false` if the
/// system did not say where that is.
fn centre(alert: &AlertWindow) -> bool {
    let window = alert.window();
    let at = window
        .with_winit_window(|w| {
            platform::work_area(w).map(|area| placement::centred(area, outer_size(w)))
        })
        .flatten();
    let Some(at) = at else { return false };
    window.set_position(LogicalPosition::new(at[0], at[1]));
    true
}

/// The size of `window` with its frame, in logical points, as `set_position` places the frame.
fn outer_size(window: &winit::window::Window) -> [f32; 2] {
    let size = window.outer_size().to_logical::<f32>(window.scale_factor());
    [size.width, size.height]
}

/// Puts `rows` into `model`, changing only what differs when the length is the
/// same, so that a list keeps its place and its scroll position.
fn update_model<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if rows.len() == model.row_count() {
        for (index, row) in rows.into_iter().enumerate() {
            if model.row_data(index).as_ref() != Some(&row) {
                model.set_row_data(index, row);
            }
        }
    } else {
        model.set_vec(rows);
    }
}

impl Inner {
    /// Everything that happens with time: expiry, the alarm, the windows.
    fn tick(&mut self, main: &MainWindow, alert: &AlertWindow) {
        let now = Now::read();
        let expired = self.state.tick(now);
        let ringing = !self.state.countdowns().ringing().is_empty();
        self.apply_update(ringing);

        self.sync_alert(alert, now, ringing, expired);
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

        self.refresh(main, now);
        self.track_placement(main, now);
        self.schedule();
    }

    fn schedule(&mut self) {
        self.scheduler
            .schedule(self.state.countdowns().next_deadlines());
    }

    /// Installs a downloaded update and closes, so that it can start. Neither
    /// an alarm nor a form being filled in is cut off by it.
    fn apply_update(&mut self, ringing: bool) {
        let Some(updater) = &mut self.updater else {
            return;
        };
        if updater.poll() != Status::Ready || ringing || self.form.is_some() {
            return;
        }
        if let Some(exe) = updater.install() {
            self.state.save_window();
            self.restart.set(Some(exe));
            self.quit();
        }
    }

    fn quit(&mut self) {
        self.quitting = true;
        let _ = slint::quit_event_loop();
    }

    fn sync_alert(&mut self, alert: &AlertWindow, now: Now, ringing: bool, expired: bool) {
        if !ringing {
            if std::mem::take(&mut self.alert_shown) {
                let _ = alert.hide();
            }
            return;
        }
        let items: Vec<AlertRow> = self
            .state
            .countdowns()
            .ringing()
            .into_iter()
            .map(|countdown| AlertRow {
                name: countdown.name().into(),
                elapsed: format_elapsed(time_between(countdown.target_utc(), now.utc)).into(),
            })
            .collect();
        update_model(&self.alert_rows, items);
        if !self.alert_shown {
            self.alert_shown = true;
            alert.set_snooze_minutes(self.state.window().snooze.get() as i32);
            // Placed while hidden, so it never shows first where the system put it.
            let placed = centre(alert);
            let _ = alert.show();
            if !placed {
                centre(alert);
            }
            bring_to_front(alert);
        } else if expired {
            bring_to_front(alert);
        }
    }

    /// Writes the state into the main window.
    fn refresh(&mut self, main: &MainWindow, now: Now) {
        let rows: Vec<RowData> = self
            .state
            .countdowns()
            .sorted(now)
            .into_iter()
            .map(|countdown| row_data(&view_model::row(countdown, now, &self.zone)))
            .collect();
        update_model(&self.rows, rows);

        main.set_message(self.state.message().unwrap_or_default().into());
        main.set_pinned(self.state.window().pinned);
        main.set_delete_name(
            self.state
                .pending_delete()
                .map(|countdown| countdown.name().to_owned())
                .unwrap_or_default()
                .into(),
        );
        if main.get_settings_open() {
            self.sync_update(main);
        }
    }

    /// Brings the saved position back, unless it would be out of reach.
    fn restore_position(&mut self, main: &MainWindow) {
        let scale = main.window().scale_factor();
        let mut window = self.state.window();
        // Each position is checked at the scale of the monitor it was saved on;
        // whole pixels are all the precision needed here.
        window.discard_offscreen(scale, |[x, y]| {
            platform::is_on_screen(x.round() as i32, y.round() as i32)
        });
        self.state.set_window(window);
        if let Some(position) = window.normal.position {
            let [x, y] = position.pixels(scale);
            main.window()
                .set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
        }
    }

    fn track_placement(&mut self, main: &MainWindow, now: Now) {
        let window = main.window();
        // There is no position to learn while hidden, and a minimised window
        // reports a place far away.
        if window.is_visible() && !window.is_minimized() {
            let scale = window.scale_factor();
            let at = window.position();
            let current = Position::new([at.x as f32 / scale, at.y as f32 / scale], scale);
            let mut preferences = self.state.window();
            if preferences.normal.position != Some(current) {
                preferences.normal.position = Some(current);
                self.state.set_window(preferences);
                self.settle.changed(now.mono);
            }
        }
        if self.settle.is_due(now.mono) {
            self.state.save_window();
        }
    }

    fn close_main(&mut self, main: &MainWindow, _alert: &AlertWindow) {
        if self.has_tray && !self.quitting {
            // Placement is not tracked while hidden, so it is written now.
            self.state.save_window();
            let _ = main.hide();
        } else {
            self.quit();
        }
    }

    fn changed(&mut self, main: &MainWindow) {
        self.refresh(main, Now::read());
        self.schedule();
    }

    // The list.

    fn row_action(
        &mut self,
        main: &MainWindow,
        _: &AlertWindow,
        id: i32,
        action: generated::RowAction,
    ) {
        let action = match action {
            generated::RowAction::Pause => RowAction::Pause,
            generated::RowAction::Resume => RowAction::Resume,
            generated::RowAction::Start => RowAction::Start,
            generated::RowAction::Restart => RowAction::Restart,
            generated::RowAction::None => RowAction::None,
        };
        self.state.apply(id as u64, action, Now::read());
        self.changed(main);
    }

    fn row_restart(&mut self, main: &MainWindow, _: &AlertWindow, id: i32) {
        self.state.restart(id as u64, Now::read());
        self.changed(main);
    }

    fn row_stop(&mut self, main: &MainWindow, _: &AlertWindow, id: i32) {
        self.state.stop(id as u64);
        self.changed(main);
    }

    fn row_delete(&mut self, main: &MainWindow, _: &AlertWindow, id: i32) {
        self.state.request_delete(id as u64);
        self.changed(main);
    }

    fn confirm_delete(&mut self, main: &MainWindow, _: &AlertWindow) {
        self.state.confirm_delete();
        self.changed(main);
    }

    fn cancel_delete(&mut self, main: &MainWindow, _: &AlertWindow) {
        self.state.cancel_delete();
        self.changed(main);
    }

    fn toggle_pin(&mut self, main: &MainWindow, _: &AlertWindow) {
        let pinned = self.state.window().pinned;
        self.state.set_pinned(!pinned);
        self.changed(main);
    }

    /// Puts the window against the top right of the usable part of its screen.
    fn move_to_corner(&mut self, main: &MainWindow, _: &AlertWindow) {
        let window = main.window();
        let at = window
            .with_winit_window(|w| {
                platform::work_area(w)
                    .map(|area| placement::top_right(area, outer_size(w), placement::MARGIN))
            })
            .flatten();
        let Some(at) = at else { return };
        window.set_position(LogicalPosition::new(at[0], at[1]));
    }

    // The form.

    fn new_countdown(&mut self, main: &MainWindow, _: &AlertWindow) {
        let form = Form::new(Now::read().utc, &self.zone);
        self.show_form(main, form, false);
    }

    fn row_edit(&mut self, main: &MainWindow, _: &AlertWindow, id: i32) {
        let Some(countdown) = self.state.countdowns().get(id as u64) else {
            return;
        };
        let form = Form::from_countdown(countdown, &self.zone);
        let locked = countdown.duration_locked();
        self.show_form(main, form, locked);
    }

    fn show_form(&mut self, main: &MainWindow, form: Form, locked: bool) {
        main.set_form_editing(form.id.is_some());
        main.set_form_locked(locked);
        main.set_form_is_date(form.is_date);
        main.set_form_name(form.name.as_str().into());
        main.set_form_hours(form.hours.as_str().into());
        main.set_form_minutes(form.minutes.as_str().into());
        main.set_form_seconds(form.seconds.as_str().into());
        main.set_form_date(form.date.as_str().into());
        main.set_form_time(form.time.as_str().into());
        main.set_form_repeats(form.repeats);
        main.set_form_weekly(form.date_repeat == crate::domain::repeat::Repeat::Weekly);
        main.set_form_error("".into());
        main.set_form_open(true);
        self.form = Some(form);
    }

    fn cancel_form(&mut self, main: &MainWindow, _: &AlertWindow) {
        main.set_form_open(false);
        self.form = None;
    }

    fn accept_form(&mut self, main: &MainWindow, _: &AlertWindow) {
        let Some(mut form) = self.form.take() else {
            return;
        };
        form.is_date = main.get_form_is_date();
        form.name = main.get_form_name().chars().take(NAME_LIMIT).collect();
        form.hours = main.get_form_hours().into();
        form.minutes = main.get_form_minutes().into();
        form.seconds = main.get_form_seconds().into();
        form.date = main.get_form_date().into();
        form.time = main.get_form_time().into();
        form.repeats = main.get_form_repeats();

        let now = Now::read();
        let result = form
            .draft()
            .map_err(|error| error.to_string())
            .and_then(|draft| {
                match form.id {
                    Some(id) => self.state.edit(id, &draft, now, &self.zone),
                    None => self.state.create(&draft, now, &self.zone),
                }
                .map_err(|error| error.to_string())
            });
        match result {
            Ok(()) => main.set_form_open(false),
            Err(error) => {
                main.set_form_error(error.into());
                self.form = Some(form);
            }
        }
        self.changed(main);
    }

    // The alarm.

    fn stop_alarm(&mut self, main: &MainWindow, alert: &AlertWindow) {
        self.state.stop_alarm(Now::read(), &self.zone);
        self.tick(main, alert);
    }

    fn snooze_alarm(&mut self, main: &MainWindow, alert: &AlertWindow, minutes: i32) {
        self.state
            .set_snooze_minutes(SnoozeMinutes::new(minutes.max(0) as u32));
        self.state.snooze_alarm(Now::read());
        self.tick(main, alert);
    }

    // The settings.

    fn open_settings(&mut self, main: &MainWindow, _: &AlertWindow) {
        self.settings.open();
        self.sync_settings(main);
        self.sync_update(main);
        main.set_settings_open(true);
    }

    fn close_settings(&mut self, main: &MainWindow, _: &AlertWindow) {
        self.settings.close();
        main.set_settings_open(false);
    }

    fn sync_settings(&mut self, main: &MainWindow) {
        let Some(panel) = self.settings.panel() else {
            return;
        };
        main.set_autostart_available(panel.autostart.is_some());
        main.set_autostart_on(panel.autostart.unwrap_or(false));
        main.set_autostart_failed(panel.failed);

        let window = self.state.window();
        let mut sounds: Vec<AlarmSound> = settings::sound_options(panel.custom).collect();
        if !sounds.contains(&window.sound) {
            sounds.push(window.sound);
        }
        let labels: Vec<slint::SharedString> = sounds
            .iter()
            .map(|&sound| settings::label(sound, panel.custom).into())
            .collect();
        main.set_sound_index(sounds.iter().position(|&s| s == window.sound).unwrap_or(0) as i32);
        main.set_sounds(ModelRc::new(VecModel::from(labels)));
        main.set_volume(i32::from(window.volume.get()));
        main.set_volume_min(i32::from(Volume::MIN));
        let note = window.sound == AlarmSound::CUSTOM && panel.custom && panel.full_volume;
        main.set_volume_note(
            if note {
                "Este archivo suena siempre al 100 %. El volumen solo se aplica a archivos WAV de 16 bits de hasta 16 MB."
            } else {
                ""
            }
            .into(),
        );
        self.sounds = sounds;
    }

    fn sync_update(&self, main: &MainWindow) {
        let status = self.updater.as_ref().map(Updater::status);
        let idle = status.is_some_and(|status| {
            !matches!(
                status,
                Status::Checking | Status::Downloading | Status::Ready
            )
        });
        main.set_update_available(idle);
        let (text, failed) = match status {
            Some(Status::Failed(error)) => (settings::failure(error), true),
            Some(status) => (settings::progress(status).unwrap_or(""), false),
            None => ("", false),
        };
        main.set_update_text(text.into());
        main.set_update_failed(failed);
    }

    fn set_autostart(&mut self, main: &MainWindow, _: &AlertWindow, enabled: bool) {
        self.settings.set_autostart(enabled);
        self.sync_settings(main);
    }

    fn pick_sound(&mut self, main: &MainWindow, _: &AlertWindow, index: i32) {
        if let Some(&sound) = self.sounds.get(index.max(0) as usize) {
            self.state.set_sound(sound);
            self.sync_settings(main);
        }
    }

    fn preview_sound(&mut self, _: &MainWindow, _: &AlertWindow) {
        let window = self.state.window();
        self.alarm.preview(window.sound, window.volume);
    }

    fn change_volume(&mut self, main: &MainWindow, _: &AlertWindow, volume: i32) {
        self.state.set_volume(Volume::new(volume.max(0) as u32));
        main.set_volume(i32::from(self.state.window().volume.get()));
    }

    fn save_volume(&mut self, _: &MainWindow, _: &AlertWindow) {
        self.state.save_volume();
    }

    fn check_update(&mut self, main: &MainWindow, _: &AlertWindow) {
        if let Some(updater) = &mut self.updater {
            updater.start(wake);
        }
        self.sync_update(main);
    }
}

fn row_data(row: &Row) -> RowData {
    RowData {
        id: row.id as i32,
        name: row.name.as_str().into(),
        meta: row.meta.as_str().into(),
        time: row.time.as_str().into(),
        tone: match row.tone {
            Tone::Normal => generated::Tone::Normal,
            Tone::Muted => generated::Tone::Muted,
            Tone::Accent => generated::Tone::Accent,
        },
        action: match row.action {
            RowAction::None => generated::RowAction::None,
            RowAction::Pause => generated::RowAction::Pause,
            RowAction::Resume => generated::RowAction::Resume,
            RowAction::Start => generated::RowAction::Start,
            RowAction::Restart => generated::RowAction::Restart,
        },
        repeats: row.repeats,
        progress: row.progress.unwrap_or(0.0),
        has_progress: row.progress.is_some(),
        progress_active: row.progress_active,
        is_timer: row.is_timer,
        can_stop: row.can_stop,
    }
}

/// Where the user's own alarm sound goes: next to the data file.
fn custom_sound_path(data: Option<PathBuf>) -> Option<PathBuf> {
    data.map(|data| data.with_file_name(CUSTOM_SOUND_FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_sound_sits_next_to_the_data_file() {
        let data = PathBuf::from("/data/enitimer/countdowns.json");

        assert_eq!(
            custom_sound_path(Some(data)),
            Some(PathBuf::from("/data/enitimer/alarm.wav"))
        );
        assert_eq!(custom_sound_path(None), None);
    }

    #[test]
    fn models_update_rows_in_place() {
        let model = VecModel::from(vec![1, 2, 3]);

        update_model(&model, vec![1, 5, 3]);
        assert_eq!(model.iter().collect::<Vec<_>>(), vec![1, 5, 3]);

        update_model(&model, vec![7]);
        assert_eq!(model.iter().collect::<Vec<_>>(), vec![7]);
    }
}
