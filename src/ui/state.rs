//! What the window can do, independent of how it is drawn.

use std::path::PathBuf;

use jiff::tz::TimeZone;

use crate::domain::countdown::{Countdown, Now};
use crate::domain::draft::{Draft, DraftError};
use crate::domain::list::Countdowns;
use crate::domain::window::{AlarmSound, Preferences, SnoozeMinutes, Volume};
use crate::storage::{LoadWarning, Storage};
use crate::ui::view_model::RowAction;

pub struct AppState {
    countdowns: Countdowns,
    window: Preferences,
    /// `None` when saving would be impossible or would destroy a file.
    storage: Option<Storage>,
    pending_delete: Option<u64>,
    load_message: Option<&'static str>,
    save_message: Option<&'static str>,
}

impl AppState {
    pub fn load(path: Option<PathBuf>, now: Now) -> Self {
        let Some(storage) = path.map(Storage::new) else {
            return Self::new(
                Countdowns::default(),
                Preferences::default(),
                None,
                Some("No se encuentra %APPDATA%: los cambios no se guardarán."),
            );
        };
        let loaded = storage.load(now);
        let message = loaded.warning.map(|warning| match warning {
            LoadWarning::Corrupt => {
                "El archivo de datos estaba dañado. Se ha conservado con otro nombre."
            }
            LoadWarning::UnknownVersion => {
                "El archivo de datos es de otra versión. Se ha conservado con otro nombre."
            }
            LoadWarning::Unreadable => {
                "No se puede leer el archivo de datos: los cambios no se guardarán."
            }
        });
        let storage = (loaded.warning != Some(LoadWarning::Unreadable)).then_some(storage);

        Self::new(loaded.countdowns, loaded.window, storage, message)
    }

    fn new(
        countdowns: Countdowns,
        window: Preferences,
        storage: Option<Storage>,
        load_message: Option<&'static str>,
    ) -> Self {
        Self {
            countdowns,
            window,
            storage,
            pending_delete: None,
            load_message,
            save_message: None,
        }
    }

    pub fn countdowns(&self) -> &Countdowns {
        &self.countdowns
    }

    /// A problem the user should know about.
    pub fn message(&self) -> Option<&str> {
        self.save_message.or(self.load_message)
    }

    pub fn create(&mut self, draft: &Draft, now: Now, zone: &TimeZone) -> Result<(), DraftError> {
        let spec = draft.validate(now.utc, zone, None)?;
        self.countdowns.add(spec, now);
        self.save();
        Ok(())
    }

    pub fn edit(
        &mut self,
        id: u64,
        draft: &Draft,
        now: Now,
        zone: &TimeZone,
    ) -> Result<(), DraftError> {
        let current = self.countdowns.get(id).map(Countdown::target_utc);
        let spec = draft.validate(now.utc, zone, current)?;
        if self.countdowns.edit(id, spec, now, zone) {
            self.save();
        }
        Ok(())
    }

    pub fn request_delete(&mut self, id: u64) {
        self.pending_delete = Some(id);
    }

    pub fn pending_delete(&self) -> Option<&Countdown> {
        self.countdowns.get(self.pending_delete?)
    }

    pub fn confirm_delete(&mut self) {
        if let Some(id) = self.pending_delete.take()
            && self.countdowns.remove(id)
        {
            self.save();
        }
    }

    pub fn cancel_delete(&mut self) {
        self.pending_delete = None;
    }

    pub fn pause(&mut self, id: u64, now: Now) {
        if self.countdowns.pause(id, now) {
            self.save();
        }
    }

    pub fn resume(&mut self, id: u64, now: Now) {
        if self.countdowns.resume(id, now) {
            self.save();
        }
    }

    pub fn restart(&mut self, id: u64, now: Now) {
        if self.countdowns.restart(id, now) {
            self.save();
        }
    }

    /// Does what the button at the end of a row says.
    pub fn apply(&mut self, id: u64, action: RowAction, now: Now) {
        match action {
            RowAction::Pause => self.pause(id, now),
            RowAction::Resume => self.resume(id, now),
            RowAction::Start | RowAction::Restart => self.restart(id, now),
            RowAction::None => {}
        }
    }

    pub fn stop(&mut self, id: u64) {
        if self.countdowns.stop(id) {
            self.save();
        }
    }

    /// Kept in memory; written with the next change, such as snoozing.
    pub fn set_snooze_minutes(&mut self, minutes: SnoozeMinutes) {
        self.window.snooze = minutes;
    }

    pub fn set_sound(&mut self, sound: AlarmSound) {
        if self.window.sound != sound {
            self.window.sound = sound;
            self.save();
        }
    }

    /// Kept in memory; `save_volume` writes it once the slider is released.
    pub fn set_volume(&mut self, volume: Volume) {
        self.window.volume = volume;
    }

    pub fn save_volume(&mut self) {
        self.save();
    }

    /// Snoozes every pending alarm.
    pub fn snooze_alarm(&mut self, now: Now) {
        let delay = self.window.snooze.duration();
        if self.countdowns.snooze_ringing(now, delay) {
            self.save();
        }
    }

    /// Returns `true` when something has just expired and needs attention.
    pub fn tick(&mut self, now: Now) -> bool {
        let expired = !self.countdowns.poll_expired(now).is_empty();
        if expired {
            self.save();
        }
        expired
    }

    /// Stops every pending alarm.
    pub fn stop_alarm(&mut self, now: Now, zone: &TimeZone) {
        if self.countdowns.dismiss_ringing(now, zone) {
            self.save();
        }
    }

    pub fn window(&self) -> Preferences {
        self.window
    }

    pub fn set_pinned(&mut self, pinned: bool) {
        if self.window.pinned != pinned {
            self.window.pinned = pinned;
            self.save();
        }
    }

    /// Keeps the placement in memory; `save_window` writes it once it settles.
    pub fn set_window(&mut self, window: Preferences) {
        self.window = window;
    }

    pub fn save_window(&mut self) {
        self.save();
    }

    fn save(&mut self) {
        if let Some(storage) = &self.storage {
            self.save_message = storage
                .save(&self.countdowns, &self.window)
                .err()
                .map(|_| "No se han podido guardar los cambios.");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::domain::countdown::Countdown;
    use crate::domain::repeat::Repeat;
    use crate::domain::window::{Position, SnoozeMinutes};
    use crate::storage::tests::TempDir;

    fn start() -> Now {
        Now {
            mono: Instant::now(),
            utc: "2026-01-01T10:00:00Z".parse().unwrap(),
        }
    }

    fn timer(name: &str, minutes: u32) -> Draft {
        Draft::Timer {
            repeat: Repeat::Never,
            name: name.into(),
            hours: 0,
            minutes,
            seconds: 0,
        }
    }

    fn state_in(dir: &TempDir) -> AppState {
        AppState::load(Some(dir.file()), start())
    }

    fn names(state: &AppState) -> Vec<&str> {
        state
            .countdowns()
            .items()
            .iter()
            .map(Countdown::name)
            .collect()
    }

    fn create(state: &mut AppState, name: &str) {
        state
            .create(&timer(name, 1), start(), &TimeZone::UTC)
            .unwrap();
    }

    #[test]
    fn create_saves() {
        let dir = TempDir::new("create");
        let mut state = state_in(&dir);

        create(&mut state, "Pasta");

        assert_eq!(names(&state_in(&dir)), ["Pasta"]);
        assert_eq!(state.message(), None);
        let rejected = state.create(&timer("Nada", 0), start(), &TimeZone::UTC);
        assert_eq!(rejected, Err(DraftError::ZeroDuration));
        assert_eq!(names(&state), ["Pasta"]);
    }

    #[test]
    fn edit_saves() {
        let dir = TempDir::new("edit");
        let mut state = state_in(&dir);
        create(&mut state, "Pasta");

        state
            .edit(1, &timer("Rice", 1), start(), &TimeZone::UTC)
            .unwrap();

        assert_eq!(names(&state_in(&dir)), ["Rice"]);
    }

    #[test]
    fn pinning_is_saved_and_only_written_when_it_changes() {
        let dir = TempDir::new("pin");
        let mut state = state_in(&dir);
        assert!(!state.window().pinned);

        state.set_pinned(true);
        assert!(state_in(&dir).window().pinned);

        state.set_pinned(false);
        assert!(!state_in(&dir).window().pinned);
    }

    #[test]
    fn row_actions_drive_the_countdown() {
        let dir = TempDir::new("row-actions");
        let mut state = state_in(&dir);
        let now = start();
        state
            .create(&timer("Pasta", 1), now, &TimeZone::UTC)
            .unwrap();
        let paused = |state: &AppState| state.countdowns().get(1).unwrap().is_paused();

        state.apply(1, RowAction::Pause, now);
        assert!(paused(&state));

        state.apply(1, RowAction::Resume, now);
        assert!(!paused(&state));

        state.stop(1);
        assert!(state.countdowns().get(1).unwrap().is_stopped());
        state.apply(1, RowAction::Start, now);
        assert!(state.countdowns().get(1).unwrap().is_counting());

        state.apply(1, RowAction::None, now);
        assert!(state.countdowns().get(1).unwrap().is_counting());
        assert_eq!(names(&state_in(&dir)), ["Pasta"]);
    }

    #[test]
    fn delete_requires_confirmation() {
        let dir = TempDir::new("delete");
        let mut state = state_in(&dir);
        create(&mut state, "Pasta");

        state.request_delete(1);
        assert_eq!(state.pending_delete().map(Countdown::name), Some("Pasta"));
        state.cancel_delete();
        state.confirm_delete();
        assert_eq!(names(&state), ["Pasta"]);

        state.request_delete(1);
        state.confirm_delete();

        assert!(state.pending_delete().is_none());
        assert!(names(&state_in(&dir)).is_empty());
    }

    #[test]
    fn expiry_saves_and_requests_front() {
        let dir = TempDir::new("expiry");
        let mut state = state_in(&dir);
        create(&mut state, "Pasta");
        let expired = Now {
            mono: Instant::now() + Duration::from_secs(120),
            utc: start().utc + Duration::from_secs(120),
        };

        assert!(!state.tick(start()));
        assert!(state.tick(expired));
        assert!(!state.tick(expired));

        let saved = fs::read_to_string(dir.file()).unwrap();
        assert!(saved.contains("\"finished\""));
    }

    #[test]
    fn save_failure_is_reported() {
        let dir = TempDir::new("failure");
        let mut state = state_in(&dir);
        let temporary = dir.file().with_file_name("countdowns.json.tmp");
        fs::create_dir(&temporary).unwrap();

        create(&mut state, "Pasta");

        assert!(state.message().is_some());
        assert_eq!(names(&state), ["Pasta"]);

        fs::remove_dir(&temporary).unwrap();
        create(&mut state, "Rice");

        assert_eq!(state.message(), None);
    }

    #[test]
    fn unreadable_file_is_not_overwritten() {
        let dir = TempDir::new("unreadable");
        // A directory cannot be read as a file.
        fs::create_dir(dir.file()).unwrap();
        let mut state = state_in(&dir);

        create(&mut state, "Pasta");

        assert!(state.message().is_some());
        assert!(dir.file().is_dir());
    }

    #[test]
    fn stop_alarm_saves() {
        let dir = TempDir::new("stop-alarm");
        let mut state = state_in(&dir);
        create(&mut state, "Pasta");
        let expired = Now {
            mono: Instant::now() + Duration::from_secs(120),
            utc: start().utc + Duration::from_secs(120),
        };
        state.tick(expired);
        assert_eq!(state.countdowns().ringing().len(), 1);

        state.stop_alarm(start(), &TimeZone::UTC);

        assert!(state.countdowns().ringing().is_empty());
        assert!(state_in(&dir).countdowns().ringing().is_empty());
    }

    #[test]
    fn window_placement_is_saved_on_request() {
        let dir = TempDir::new("placement");
        let mut state = state_in(&dir);
        let mut window = state.window();
        window.normal.position = Some(Position::new([10.0, 20.0], 1.0));

        state.set_window(window);
        assert_eq!(state_in(&dir).window().normal.position, None);
        state.save_window();

        assert_eq!(
            state_in(&dir).window().normal.position,
            Some(Position::new([10.0, 20.0], 1.0))
        );
    }

    #[test]
    fn pause_resume_restart_and_snooze_save() {
        let dir = TempDir::new("pause-snooze");
        let mut state = state_in(&dir);
        create(&mut state, "Pasta");
        let saved = |dir: &TempDir| fs::read_to_string(dir.file()).unwrap();

        state.pause(1, start());
        assert!(saved(&dir).contains("\"paused\""));
        state.resume(1, start());
        assert!(saved(&dir).contains("\"running\""));

        let expired = Now {
            mono: Instant::now() + Duration::from_secs(120),
            utc: start().utc + Duration::from_secs(120),
        };
        state.tick(expired);
        state.set_snooze_minutes(SnoozeMinutes::new(10));
        state.snooze_alarm(expired);
        assert!(state.countdowns().ringing().is_empty());
        assert!(saved(&dir).contains("\"snoozed_until\""));
        assert_eq!(state_in(&dir).window().snooze.get(), 10);

        state.restart(1, start());
        assert!(!saved(&dir).contains("\"snoozed_until\""));
        assert!(saved(&dir).contains("\"running\""));
    }

    #[test]
    fn changing_sound_saves_it() {
        let dir = TempDir::new("state-sound");
        let mut state = state_in(&dir);

        state.set_sound(AlarmSound::new(4));

        assert_eq!(state_in(&dir).window().sound, AlarmSound::new(4));
    }

    #[test]
    fn stop_alarm_saves_the_next_occurrence() {
        let dir = TempDir::new("state-repeat");
        let mut state = state_in(&dir);
        let draft = Draft::Timer {
            name: "Pomodoro".into(),
            hours: 0,
            minutes: 1,
            seconds: 0,
            repeat: Repeat::Restart,
        };
        state.create(&draft, start(), &TimeZone::UTC).unwrap();
        let expired = Now {
            mono: start().mono + Duration::from_secs(90),
            utc: start().utc + Duration::from_secs(90),
        };
        state.tick(expired);

        state.stop_alarm(expired, &TimeZone::UTC);

        let saved = state_in(&dir);
        let countdown = &saved.countdowns().items()[0];
        assert!(!countdown.is_finished());
        assert_eq!(
            countdown.target_utc(),
            expired.utc + Duration::from_secs(60)
        );
    }

    #[test]
    fn stop_is_saved() {
        let dir = TempDir::new("stop-is-saved");
        let now = Now {
            mono: Instant::now(),
            utc: "2026-01-01T10:00:00Z".parse().unwrap(),
        };
        let mut state = AppState::load(Some(dir.file()), now);
        let draft = Draft::Timer {
            name: "Pasta".into(),
            hours: 0,
            minutes: 1,
            seconds: 0,
            repeat: Repeat::Never,
        };
        state.create(&draft, now, &TimeZone::UTC).unwrap();

        state.stop(1);

        let reloaded = AppState::load(Some(dir.file()), now);
        assert!(reloaded.countdowns().get(1).unwrap().is_stopped());
    }

    #[test]
    fn volume_is_saved_when_released() {
        let dir = TempDir::new("volume-released");
        let now = Now {
            mono: Instant::now(),
            utc: "2026-01-01T10:00:00Z".parse().unwrap(),
        };
        let stored = || AppState::load(Some(dir.file()), now).window().volume.get();
        let mut state = AppState::load(Some(dir.file()), now);
        state.save_window();

        // While the slider is being dragged.
        state.set_volume(crate::domain::window::Volume::new(40));
        assert_eq!(state.window().volume.get(), 40);
        assert_eq!(stored(), 100);

        state.save_volume();
        assert_eq!(stored(), 40);
    }
}
