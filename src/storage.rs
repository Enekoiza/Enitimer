//! Persistence of the countdowns in a versioned JSON file.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::DateTime;
use serde::{Deserialize, Serialize};

use crate::domain::countdown::{Countdown, Kind, Now};
use crate::domain::list::Countdowns;
use crate::domain::repeat::Repeat;
use crate::domain::window::{
    AlarmSound, NormalPlacement, Position, Preferences, SnoozeMinutes, Volume,
};

const VERSION: u32 = 1;

#[derive(Deserialize)]
struct Header {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct Document {
    version: u32,
    countdowns: Vec<Record>,
    #[serde(default)]
    window: WindowRecord,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct WindowRecord {
    /// Written by versions with a widget mode, which counts as pinned.
    #[serde(skip_serializing)]
    widget_mode: bool,
    pinned: bool,
    position: Option<[f32; 2]>,
    size: Option<[f32; 2]>,
    maximised: bool,
    position_pixels_per_point: Option<f32>,
    /// Missing in v0.2 files.
    snooze_minutes: Option<u32>,
    /// Missing in v1.0 files.
    alarm_sound: Option<u32>,
    /// Missing in v1.2 files.
    volume: Option<u32>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    id: u64,
    name: String,
    #[serde(flatten)]
    kind: RecordKind,
    state: State,
    target_utc: Timestamp,
    /// Missing in files from before alarms existed.
    #[serde(default)]
    fired: Option<bool>,
    /// Only while paused or stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remaining_secs: Option<u64>,
    /// A stopped timer, stored as paused with its whole duration left so that
    /// older versions can still read the file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    stopped: bool,
    /// Only while snoozed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    snoozed_until: Option<Timestamp>,
    /// Missing if it does not repeat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repeat: Option<RecordRepeat>,
    /// The local time a repeating date is counted from, once it has moved on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repeat_from: Option<DateTime>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RecordRepeat {
    Restart,
    Daily,
    Weekly,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum RecordKind {
    Timer { duration_secs: u64 },
    Date,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Running,
    Paused,
    Finished,
}

/// Why the stored countdowns could not be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadWarning {
    /// The file was not valid and has been set aside.
    Corrupt,
    /// The file comes from another version and has been set aside.
    UnknownVersion,
    /// The file is still in place, so it must not be written over.
    Unreadable,
}

pub struct Loaded {
    pub countdowns: Countdowns,
    pub window: Preferences,
    pub warning: Option<LoadWarning>,
}

pub struct Storage {
    path: PathBuf,
}

impl Storage {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// `%APPDATA%\EniTimer\countdowns.json` on Windows, and
    /// `~/Library/Application Support/EniTimer/countdowns.json` on macOS.
    pub fn default_path() -> Option<PathBuf> {
        let data = if cfg!(windows) {
            PathBuf::from(std::env::var_os("APPDATA")?)
        } else {
            PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
        };
        Some(data.join("EniTimer").join("countdowns.json"))
    }

    pub fn load(&self, now: Now) -> Loaded {
        match fs::read(&self.path) {
            Ok(bytes) => match parse(&bytes, now) {
                Ok(loaded) => loaded,
                Err(warning) => self.set_aside(warning),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => empty(None),
            Err(_) => empty(Some(LoadWarning::Unreadable)),
        }
    }

    /// Writes a temporary file and renames it over the previous one.
    pub fn save(&self, countdowns: &Countdowns, window: &Preferences) -> io::Result<()> {
        let document = Document {
            version: VERSION,
            countdowns: countdowns.items().iter().map(record).collect(),
            window: window_record(window),
        };
        let json = serde_json::to_vec_pretty(&document)?;

        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = with_suffix(&self.path, "tmp");
        let mut file = File::create(&temporary)?;
        file.write_all(&json)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &self.path)
    }

    /// Renames a file that cannot be used, so that saving does not destroy it.
    fn set_aside(&self, warning: LoadWarning) -> Loaded {
        let label = match warning {
            LoadWarning::UnknownVersion => "unsupported",
            LoadWarning::Corrupt | LoadWarning::Unreadable => "corrupt",
        };
        let renamed = (1..=u32::MAX)
            .map(|number| with_suffix(&self.path, &format!("{label}-{number}")))
            .find(|candidate| !candidate.exists())
            .is_some_and(|backup| fs::rename(&self.path, backup).is_ok());

        empty(Some(if renamed {
            warning
        } else {
            LoadWarning::Unreadable
        }))
    }
}

fn empty(warning: Option<LoadWarning>) -> Loaded {
    Loaded {
        countdowns: Countdowns::default(),
        window: Preferences::default(),
        warning,
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

fn parse(bytes: &[u8], now: Now) -> Result<Loaded, LoadWarning> {
    // The version is read first: another one may have a different shape.
    let header: Header = serde_json::from_slice(bytes).map_err(|_| LoadWarning::Corrupt)?;
    if header.version != VERSION {
        return Err(LoadWarning::UnknownVersion);
    }
    let document: Document = serde_json::from_slice(bytes).map_err(|_| LoadWarning::Corrupt)?;

    let items = document
        .countdowns
        .into_iter()
        .map(|record| countdown(record, now))
        .collect::<Result<_, _>>()?;
    let window = preferences(document.window);

    Ok(Loaded {
        countdowns: Countdowns::from_items(items),
        window,
        warning: None,
    })
}

fn countdown(record: Record, now: Now) -> Result<Countdown, LoadWarning> {
    let duration = match record.kind {
        RecordKind::Timer { duration_secs } => Some(Duration::from_secs(duration_secs)),
        RecordKind::Date => None,
    };
    let finished = matches!(record.state, State::Finished);
    let mut countdown = Countdown::restore(
        record.id,
        record.name,
        duration,
        record.target_utc,
        finished,
        // Without the field, a finished countdown had already notified.
        record.fired.unwrap_or(finished),
        now,
    );
    if matches!(record.state, State::Paused) {
        let (Some(_), Some(left)) = (duration, record.remaining_secs) else {
            return Err(LoadWarning::Corrupt);
        };
        countdown.restore_paused(Duration::from_secs(left));
        if record.stopped {
            countdown.restore_stopped();
        }
    } else if let Some(until) = record.snoozed_until {
        countdown.restore_snooze(until, now);
    }
    countdown.set_repeat(match record.repeat {
        None => Repeat::Never,
        Some(RecordRepeat::Restart) => Repeat::Restart,
        Some(RecordRepeat::Daily) => Repeat::Daily,
        Some(RecordRepeat::Weekly) => Repeat::Weekly,
    });
    if let Some(anchor) = record.repeat_from {
        countdown.restore_anchor(anchor);
    }
    Ok(countdown)
}

fn preferences(record: WindowRecord) -> Preferences {
    Preferences {
        pinned: record.pinned || record.widget_mode,
        normal: NormalPlacement {
            position: record.position.map(|points| Position {
                points,
                pixels_per_point: valid_scale(record.position_pixels_per_point),
            }),
            size: record.size,
            maximised: record.maximised,
        },
        snooze: record
            .snooze_minutes
            .map_or_else(SnoozeMinutes::default, SnoozeMinutes::new),
        sound: record
            .alarm_sound
            .map_or_else(AlarmSound::default, AlarmSound::new),
        volume: record.volume.map_or_else(Volume::default, Volume::new),
    }
}

fn valid_scale(scale: Option<f32>) -> Option<f32> {
    scale.filter(|scale| scale.is_finite() && *scale > 0.0)
}

fn window_record(window: &Preferences) -> WindowRecord {
    let position = window.normal.position;
    WindowRecord {
        widget_mode: false,
        pinned: window.pinned,
        position: position.map(|position| position.points),
        size: window.normal.size,
        maximised: window.normal.maximised,
        position_pixels_per_point: position.and_then(|position| position.pixels_per_point),
        snooze_minutes: Some(window.snooze.get()),
        alarm_sound: Some(window.sound.get().into()),
        volume: Some(window.volume.get().into()),
    }
}

fn record(countdown: &Countdown) -> Record {
    Record {
        id: countdown.id(),
        name: countdown.name().to_owned(),
        kind: match countdown.kind() {
            Kind::Timer { duration, .. } => RecordKind::Timer {
                duration_secs: duration.as_secs(),
            },
            Kind::Date => RecordKind::Date,
        },
        state: if countdown.is_finished() {
            State::Finished
        } else if countdown.is_paused() || countdown.is_stopped() {
            State::Paused
        } else {
            State::Running
        },
        target_utc: countdown.target_utc(),
        fired: Some(countdown.is_fired()),
        remaining_secs: (countdown.is_paused() || countdown.is_stopped()).then(|| {
            // Rounded up, so that a paused timer never comes back at zero.
            let left = countdown.remaining(Now::read());
            left.as_secs() + u64::from(left.subsec_nanos() > 0)
        }),
        stopped: countdown.is_stopped(),
        snoozed_until: countdown.snoozed_until(),
        repeat: match countdown.repeat() {
            Repeat::Never => None,
            Repeat::Restart => Some(RecordRepeat::Restart),
            Repeat::Daily => Some(RecordRepeat::Daily),
            Repeat::Weekly => Some(RecordRepeat::Weekly),
        },
        repeat_from: countdown.anchor(),
    }
}

#[cfg(test)]
pub mod tests {
    use std::time::Instant;

    use super::*;
    use crate::domain::countdown::Countdown;
    use crate::domain::list::Spec;
    use crate::domain::window::{AlarmSound, NormalPlacement, Position, SnoozeMinutes, Volume};

    /// A directory of its own for each test, removed on drop.
    pub struct TempDir(PathBuf);

    impl TempDir {
        pub fn new(test: &str) -> Self {
            let path = std::env::temp_dir().join(format!("enitimer-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub fn file(&self) -> PathBuf {
            self.0.join("countdowns.json")
        }

        fn entries(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn start() -> Now {
        Now {
            mono: Instant::now(),
            utc: "2026-01-01T10:00:00Z".parse().unwrap(),
        }
    }

    fn later(from: Now, seconds: u64) -> Now {
        Now {
            mono: from.mono + Duration::from_secs(seconds),
            utc: from.utc + Duration::from_secs(seconds),
        }
    }

    fn sample(now: Now) -> Countdowns {
        let mut list = Countdowns::default();
        list.add(
            Spec::Timer {
                repeat: Repeat::Never,
                name: "Pasta".into(),
                duration: Duration::from_secs(600),
            },
            now,
        );
        list.add(
            Spec::Date {
                repeat: Repeat::Never,
                name: "Viaje".into(),
                target: now.utc + Duration::from_secs(86_400),
                written: None,
            },
            now,
        );
        list
    }

    fn names(list: &Countdowns) -> Vec<&str> {
        list.items().iter().map(Countdown::name).collect()
    }

    #[test]
    fn round_trips_countdowns() {
        let dir = TempDir::new("round-trip");
        let storage = Storage::new(dir.file());
        let now = start();

        storage.save(&sample(now), &Preferences::default()).unwrap();
        let loaded = storage.load(now);

        assert_eq!(loaded.warning, None);
        assert_eq!(names(&loaded.countdowns), ["Pasta", "Viaje"]);
        let ids: Vec<u64> = loaded
            .countdowns
            .items()
            .iter()
            .map(Countdown::id)
            .collect();
        assert_eq!(ids, [1, 2]);
        assert!(
            fs::read_to_string(dir.file())
                .unwrap()
                .contains("\"version\": 1")
        );
    }

    #[test]
    fn restores_timer_remaining() {
        let dir = TempDir::new("remaining");
        let storage = Storage::new(dir.file());
        let saved_at = start();
        storage
            .save(&sample(saved_at), &Preferences::default())
            .unwrap();

        // The monotonic clock of the new process is unrelated to the old one.
        let reopened = Now {
            mono: Instant::now(),
            utc: saved_at.utc + Duration::from_secs(100),
        };
        let loaded = storage.load(reopened);

        let timer = loaded.countdowns.get(1).unwrap();
        assert_eq!(timer.remaining(reopened), Duration::from_secs(500));
    }

    #[test]
    fn past_due_loads_finished() {
        let dir = TempDir::new("past-due");
        let storage = Storage::new(dir.file());
        let saved_at = start();
        storage
            .save(&sample(saved_at), &Preferences::default())
            .unwrap();

        let mut loaded = storage.load(later(saved_at, 90_000));

        assert!(loaded.countdowns.items().iter().all(Countdown::is_finished));
        assert!(
            loaded
                .countdowns
                .poll_expired(later(saved_at, 90_001))
                .is_empty()
        );
    }

    #[test]
    fn missing_file_is_empty() {
        let dir = TempDir::new("missing");

        let loaded = Storage::new(dir.file()).load(start());

        assert!(loaded.countdowns.items().is_empty());
        assert_eq!(loaded.warning, None);
    }

    #[test]
    fn preserves_corrupt_file() {
        let dir = TempDir::new("corrupt");
        fs::write(dir.file(), "{ not json").unwrap();
        let storage = Storage::new(dir.file());

        let loaded = storage.load(start());
        storage
            .save(&sample(start()), &Preferences::default())
            .unwrap();

        assert_eq!(loaded.warning, Some(LoadWarning::Corrupt));
        assert!(loaded.countdowns.items().is_empty());
        assert_eq!(
            dir.entries(),
            ["countdowns.json", "countdowns.json.corrupt-1"]
        );
        let kept = dir.file().with_file_name("countdowns.json.corrupt-1");
        assert_eq!(fs::read_to_string(kept).unwrap(), "{ not json");
    }

    #[test]
    fn preserves_unknown_version() {
        let dir = TempDir::new("version");
        let newer = r#"{"version": 2, "countdowns": "something else"}"#;
        fs::write(dir.file(), newer).unwrap();

        let loaded = Storage::new(dir.file()).load(start());

        assert_eq!(loaded.warning, Some(LoadWarning::UnknownVersion));
        assert_eq!(dir.entries(), ["countdowns.json.unsupported-1"]);
    }

    #[test]
    fn interrupted_write_keeps_previous() {
        let dir = TempDir::new("interrupted");
        let storage = Storage::new(dir.file());
        let now = start();
        storage.save(&sample(now), &Preferences::default()).unwrap();

        // A directory in place of the temporary file makes the next write fail.
        fs::create_dir(dir.file().with_file_name("countdowns.json.tmp")).unwrap();

        assert!(
            storage
                .save(&Countdowns::default(), &Preferences::default())
                .is_err()
        );
        assert_eq!(names(&storage.load(now).countdowns), ["Pasta", "Viaje"]);
    }

    #[test]
    fn round_trips_fired() {
        let dir = TempDir::new("fired");
        let storage = Storage::new(dir.file());
        let start = start();
        let mut list = sample(start);
        list.poll_expired(later(start, 700));

        storage.save(&list, &Preferences::default()).unwrap();
        let mut loaded = storage.load(later(start, 701)).countdowns;
        assert_eq!(loaded.ringing().len(), 1, "not stopped yet");

        loaded.dismiss_ringing(start, &jiff::tz::TimeZone::UTC);
        storage.save(&loaded, &Preferences::default()).unwrap();

        assert!(
            storage
                .load(later(start, 702))
                .countdowns
                .ringing()
                .is_empty()
        );
    }

    /// Files written before `fired` existed had already notified the user.
    #[test]
    fn finished_without_fired_loads_silent() {
        let dir = TempDir::new("without-fired");
        let old = r#"{"version": 1, "countdowns": [{"id": 1, "name": "Pasta",
            "kind": "date", "state": "finished", "target_utc": "2025-12-31T10:00:00Z"}]}"#;
        fs::write(dir.file(), old).unwrap();

        let loaded = Storage::new(dir.file()).load(start());

        assert_eq!(loaded.warning, None);
        assert!(loaded.countdowns.get(1).unwrap().is_finished());
        assert!(loaded.countdowns.ringing().is_empty());
    }

    #[test]
    fn expired_while_closed_loads_ringing() {
        let dir = TempDir::new("while-closed");
        let storage = Storage::new(dir.file());
        let saved_at = start();
        storage
            .save(&sample(saved_at), &Preferences::default())
            .unwrap();

        let loaded = storage.load(later(saved_at, 90_000));

        assert_eq!(loaded.countdowns.ringing().len(), 2);
    }

    #[test]
    fn round_trips_window_preferences() {
        let dir = TempDir::new("window");
        let storage = Storage::new(dir.file());
        let prefs = Preferences {
            normal: NormalPlacement {
                position: Some(Position::new([100.0, 80.0], 1.5)),
                size: Some([500.0, 600.0]),
                maximised: true,
            },
            pinned: true,
            snooze: SnoozeMinutes::default(),
            sound: AlarmSound::default(),
            volume: Volume::default(),
        };

        storage.save(&sample(start()), &prefs).unwrap();

        assert_eq!(storage.load(start()).window, prefs);
    }

    #[test]
    fn a_widget_saved_by_an_older_version_loads_pinned() {
        let dir = TempDir::new("legacy-pin");
        let old = r#"{"version":1,"countdowns":[],"window":{"widget_mode":true}}"#;
        fs::write(dir.file(), old).unwrap();

        let loaded = Storage::new(dir.file()).load(start());

        assert!(loaded.window.pinned);
    }

    #[test]
    fn unpinned_is_the_default() {
        let dir = TempDir::new("unpinned");
        fs::write(dir.file(), r#"{"version":1,"countdowns":[],"window":{}}"#).unwrap();

        assert!(!Storage::new(dir.file()).load(start()).window.pinned);
    }

    #[test]
    fn missing_preferences_use_defaults() {
        let dir = TempDir::new("no-window");
        fs::write(dir.file(), r#"{"version": 1, "countdowns": []}"#).unwrap();

        let loaded = Storage::new(dir.file()).load(start());

        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.window, Preferences::default());
    }

    #[test]
    fn position_without_scale_loads_unscaled() {
        let dir = TempDir::new("unscaled");
        let old = r#"{"version":1,"countdowns":[],"window":{"position":[100.0,80.0],
            "position_pixels_per_point":0.0}}"#;
        fs::write(dir.file(), old).unwrap();

        let loaded = Storage::new(dir.file()).load(start());

        assert_eq!(loaded.warning, None);
        let unscaled = |points| {
            Some(Position {
                points,
                pixels_per_point: None,
            })
        };
        assert_eq!(loaded.window.normal.position, unscaled([100.0, 80.0]));
    }

    #[test]
    fn round_trips_paused() {
        let dir = TempDir::new("paused");
        let storage = Storage::new(dir.file());
        let start = start();
        let mut list = sample(start);
        list.pause(1, later(start, 100));

        storage.save(&list, &Preferences::default()).unwrap();
        let loaded = storage.load(later(start, 5_000)).countdowns;

        let timer = loaded.get(1).unwrap();
        assert!(timer.is_paused());
        assert!(!timer.is_finished());
        assert_eq!(
            timer.remaining(later(start, 9_000)),
            Duration::from_secs(500)
        );
    }

    #[test]
    fn round_trips_snoozed() {
        let dir = TempDir::new("snoozed");
        let storage = Storage::new(dir.file());
        let start = start();
        let mut list = sample(start);
        list.poll_expired(later(start, 600));
        list.snooze_ringing(later(start, 600), Duration::from_secs(300));

        storage.save(&list, &Preferences::default()).unwrap();
        let mut loaded = storage.load(later(start, 700)).countdowns;

        assert!(loaded.ringing().is_empty());
        assert_eq!(
            loaded.get(1).unwrap().snoozed_until(),
            Some(later(start, 900).utc)
        );
        assert_eq!(loaded.poll_expired(later(start, 900)), [1]);
    }

    #[test]
    fn snooze_expired_while_closed_loads_ringing() {
        let dir = TempDir::new("snooze-closed");
        let storage = Storage::new(dir.file());
        let start = start();
        let mut list = sample(start);
        list.poll_expired(later(start, 600));
        list.snooze_ringing(later(start, 600), Duration::from_secs(300));
        storage.save(&list, &Preferences::default()).unwrap();

        let loaded = storage.load(later(start, 1_000)).countdowns;

        assert_eq!(loaded.ringing().len(), 1);
        assert_eq!(loaded.get(1).unwrap().snoozed_until(), None);
    }

    #[test]
    fn round_trips_snooze_minutes() {
        let dir = TempDir::new("snooze-minutes");
        let storage = Storage::new(dir.file());
        let prefs = Preferences {
            snooze: SnoozeMinutes::new(15),
            ..Default::default()
        };

        storage.save(&sample(start()), &prefs).unwrap();

        let value: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.file()).unwrap()).unwrap();
        assert_eq!(value["window"]["snooze_minutes"], 15);
        assert!(value.get("snooze_minutes").is_none());
        assert_eq!(storage.load(start()).window.snooze.get(), 15);
    }

    #[test]
    fn unreleased_top_level_snooze_minutes_loads() {
        let dir = TempDir::new("top-level-snooze");
        let old = r#"{"version":1,"countdowns":[{"id":1,"name":"Pasta","kind":"timer",
            "duration_secs":600,"state":"running","target_utc":"2026-01-01T10:05:00Z",
            "fired":false}],"window":{"widget_mode":true},"snooze_minutes":15}"#;
        fs::write(dir.file(), old).unwrap();

        let loaded = Storage::new(dir.file()).load(start());

        assert_eq!(loaded.warning, None);
        assert!(loaded.countdowns.get(1).is_some());
        assert!(loaded.window.pinned);
        // only unreleased builds wrote it there; not migrated
        assert_eq!(loaded.window.snooze.get(), 5);
    }

    #[test]
    fn v02_file_loads_with_defaults() {
        let dir = TempDir::new("v02");
        let old = r#"{"version":1,"countdowns":[{"id":1,"name":"Pasta","kind":"timer",
            "duration_secs":600,"state":"running","target_utc":"2026-01-01T10:05:00Z",
            "fired":false}],"window":{"widget_mode":true}}"#;
        fs::write(dir.file(), old).unwrap();

        let loaded = Storage::new(dir.file()).load(start());

        assert_eq!(loaded.warning, None);
        assert!(!loaded.countdowns.get(1).unwrap().is_paused());
        assert_eq!(loaded.window.snooze.get(), 5);
    }

    #[test]
    fn paused_beyond_duration_loads_capped() {
        let dir = TempDir::new("paused-capped");
        let edited = r#"{"version":1,"countdowns":[{"id":1,"name":"Pasta","kind":"timer",
            "duration_secs":600,"state":"paused","target_utc":"2026-01-01T10:05:00Z",
            "fired":false,"remaining_secs":18446744073709551615}]}"#;
        fs::write(dir.file(), edited).unwrap();

        let mut loaded = Storage::new(dir.file()).load(start());

        assert_eq!(loaded.warning, None);
        assert_eq!(
            loaded.countdowns.get(1).unwrap().remaining(start()),
            Duration::from_secs(600)
        );
        assert!(loaded.countdowns.resume(1, start()));
    }

    #[test]
    fn huge_duration_restart_is_refused() {
        let dir = TempDir::new("huge-duration");
        let edited = r#"{"version":1,"countdowns":[{"id":1,"name":"Pasta","kind":"timer",
            "duration_secs":18446744073709551615,"state":"finished",
            "target_utc":"2026-01-01T10:05:00Z","fired":false}]}"#;
        fs::write(dir.file(), edited).unwrap();

        let mut loaded = Storage::new(dir.file()).load(start());

        assert_eq!(loaded.warning, None);
        assert!(!loaded.countdowns.restart(1, start()));
        assert!(loaded.countdowns.get(1).unwrap().is_finished());
    }

    /// With the clock set back, a timer can have more left than its duration.
    #[test]
    fn paused_after_clock_set_back_round_trips() {
        let dir = TempDir::new("clock-set-back");
        let storage = Storage::new(dir.file());
        let start = start();
        let mut list = Countdowns::from_items(vec![Countdown::restore(
            1,
            "Pasta".into(),
            Some(Duration::from_secs(600)),
            start.utc + Duration::from_secs(3_600),
            false,
            false,
            start,
        )]);
        list.pause(1, start);

        storage.save(&list, &Preferences::default()).unwrap();
        let loaded = storage.load(start);

        assert_eq!(loaded.warning, None);
        let timer = loaded.countdowns.get(1).unwrap();
        assert!(timer.is_paused());
        assert_eq!(timer.remaining(start), Duration::from_secs(600));
    }

    #[test]
    fn sound_choice_round_trips() {
        let dir = TempDir::new("sound-choice");
        let storage = Storage::new(dir.file());
        let window = Preferences {
            sound: AlarmSound::new(6),
            volume: Volume::default(),
            ..Preferences::default()
        };

        storage.save(&Countdowns::default(), &window).unwrap();

        assert_eq!(storage.load(start()).window.sound, AlarmSound::new(6));
    }

    #[test]
    fn v1_0_file_gets_default_sound() {
        let dir = TempDir::new("sound-default");
        let json = r#"{"version":1,"countdowns":[],"window":{"snooze_minutes":5}}"#;
        fs::write(dir.file(), json).unwrap();

        let loaded = Storage::new(dir.file()).load(start());

        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.window.sound, AlarmSound::default());
    }

    #[test]
    fn repeat_round_trips() {
        let dir = TempDir::new("repeat");
        let storage = Storage::new(dir.file());
        let now = start();
        let zone = jiff::tz::TimeZone::UTC;
        let mut list = Countdowns::default();
        list.add(
            Spec::Timer {
                name: "Pomodoro".into(),
                duration: Duration::from_secs(60),
                repeat: Repeat::Restart,
            },
            now,
        );
        list.add(
            Spec::Date {
                name: "Basura".into(),
                target: now.utc + Duration::from_secs(60),
                written: None,
                repeat: Repeat::Weekly,
            },
            now,
        );
        // Moves the date on, which sets what it is counted from.
        list.poll_expired(later(now, 60));
        list.dismiss_ringing(later(now, 60), &zone);

        storage.save(&list, &Preferences::default()).unwrap();
        let loaded = storage.load(later(now, 61)).countdowns;

        assert_eq!(loaded.get(1).unwrap().repeat(), Repeat::Restart);
        let date = loaded.get(2).unwrap();
        assert_eq!(date.repeat(), Repeat::Weekly);
        assert_eq!(date.anchor(), list.get(2).unwrap().anchor());
        assert!(date.anchor().is_some());
    }

    #[test]
    fn v1_0_record_does_not_repeat() {
        let dir = TempDir::new("no-repeat");
        let json = r#"{"version":1,"countdowns":[{"id":1,"name":"Viaje","kind":"date",
            "state":"running","target_utc":"2027-01-01T00:00:00Z","fired":false}]}"#;
        fs::write(dir.file(), json).unwrap();

        let loaded = Storage::new(dir.file()).load(start());

        assert_eq!(loaded.warning, None);
        let countdown = loaded.countdowns.get(1).unwrap();
        assert_eq!(countdown.repeat(), Repeat::Never);
        assert_eq!(countdown.anchor(), None);
    }

    #[test]
    fn pending_repeating_alarm_rings_once_after_reopen() {
        let dir = TempDir::new("repeat-pending");
        let storage = Storage::new(dir.file());
        let now = start();
        let mut list = Countdowns::default();
        list.add(
            Spec::Date {
                name: "Basura".into(),
                target: now.utc + Duration::from_secs(60),
                written: None,
                repeat: Repeat::Daily,
            },
            now,
        );
        storage.save(&list, &Preferences::default()).unwrap();

        // Opened three days later, with several rounds missed.
        let reopened = later(now, 3 * 86_400 + 120);
        let mut loaded = storage.load(reopened).countdowns;
        assert_eq!(loaded.ringing().len(), 1);

        loaded.dismiss_ringing(reopened, &jiff::tz::TimeZone::UTC);

        assert!(loaded.ringing().is_empty());
        assert_eq!(
            loaded.get(1).unwrap().target_utc(),
            now.utc + Duration::from_secs(4 * 86_400 + 60)
        );
    }

    #[test]
    fn skipped_time_anchor_round_trips() {
        let dir = TempDir::new("skipped-anchor");
        let storage = Storage::new(dir.file());
        let now = start();
        // 02:30 does not exist in Madrid on 29 March 2026.
        let written = jiff::civil::date(2026, 3, 29).at(2, 30, 0, 0);
        let mut list = Countdowns::default();
        list.add(
            Spec::Date {
                name: "Basura".into(),
                target: "2026-03-29T01:30:00Z".parse().unwrap(),
                written: Some(written),
                repeat: Repeat::Daily,
            },
            now,
        );

        storage.save(&list, &Preferences::default()).unwrap();
        let loaded = storage.load(now).countdowns;

        assert_eq!(loaded.get(1).unwrap().anchor(), Some(written));
    }

    fn stopped_list(now: Now) -> Countdowns {
        let mut list = sample(now);
        assert!(list.stop(1));
        list
    }

    #[test]
    fn stopped_timer_round_trips() {
        let dir = TempDir::new("stopped-round-trip");
        let storage = Storage::new(dir.file());
        let start = start();
        storage
            .save(&stopped_list(start), &Preferences::default())
            .unwrap();

        let loaded = storage.load(later(start, 60));

        let timer = loaded.countdowns.get(1).unwrap();
        assert!(timer.is_stopped());
        assert!(!timer.is_paused());
        assert_eq!(timer.remaining(later(start, 60)), Duration::from_secs(600));
    }

    #[test]
    fn stopped_is_written_as_paused() {
        let dir = TempDir::new("stopped-as-paused");
        let storage = Storage::new(dir.file());
        storage
            .save(&stopped_list(start()), &Preferences::default())
            .unwrap();

        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.file()).unwrap()).unwrap();

        // Older versions know nothing of `stopped` and show a paused timer.
        let timer = &json["countdowns"][0];
        assert_eq!(timer["state"], "paused");
        assert_eq!(timer["remaining_secs"], 600);
        assert_eq!(timer["stopped"], true);
        assert!(json["countdowns"][1].get("stopped").is_none());
    }

    #[test]
    fn stopped_with_a_past_target_does_not_ring() {
        let dir = TempDir::new("stopped-past-target");
        let storage = Storage::new(dir.file());
        let start = start();
        storage
            .save(&stopped_list(start), &Preferences::default())
            .unwrap();

        let mut loaded = storage.load(later(start, 7_200));

        assert!(loaded.countdowns.ringing().is_empty());
        let expired = loaded.countdowns.poll_expired(later(start, 7_200));
        assert!(!expired.contains(&1));
        assert!(loaded.countdowns.get(1).unwrap().is_stopped());
    }

    #[test]
    fn custom_sound_round_trips() {
        let dir = TempDir::new("custom-sound");
        let storage = Storage::new(dir.file());
        let window = Preferences {
            sound: AlarmSound::CUSTOM,
            ..Preferences::default()
        };

        storage.save(&Countdowns::default(), &window).unwrap();

        assert_eq!(storage.load(start()).window.sound, AlarmSound::CUSTOM);
    }

    #[test]
    fn volume_round_trips() {
        let dir = TempDir::new("volume");
        let storage = Storage::new(dir.file());
        let window = Preferences {
            volume: Volume::new(40),
            ..Preferences::default()
        };

        storage.save(&Countdowns::default(), &window).unwrap();

        assert_eq!(storage.load(start()).window.volume, Volume::new(40));
    }

    #[test]
    fn missing_volume_loads_full() {
        let dir = TempDir::new("volume-missing");
        fs::write(dir.file(), r#"{"version":1,"countdowns":[],"window":{}}"#).unwrap();

        let loaded = Storage::new(dir.file()).load(start());

        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.window.volume, Volume::default());
    }
}
