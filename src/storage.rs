//! Persistence of the countdowns in a versioned JSON file.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::domain::countdown::{Countdown, Kind, Now};
use crate::domain::list::Countdowns;

const VERSION: u32 = 1;

#[derive(Deserialize)]
struct Header {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct Document {
    version: u32,
    countdowns: Vec<Record>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    id: u64,
    name: String,
    #[serde(flatten)]
    kind: RecordKind,
    state: State,
    target_utc: Timestamp,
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
    pub warning: Option<LoadWarning>,
}

pub struct Storage {
    path: PathBuf,
}

impl Storage {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// `%APPDATA%\EniTimer\countdowns.json`.
    pub fn default_path() -> Option<PathBuf> {
        let app_data = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(app_data)
                .join("EniTimer")
                .join("countdowns.json"),
        )
    }

    pub fn load(&self, now: Now) -> Loaded {
        match fs::read(&self.path) {
            Ok(bytes) => match parse(&bytes, now) {
                Ok(countdowns) => Loaded {
                    countdowns,
                    warning: None,
                },
                Err(warning) => self.set_aside(warning),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => empty(None),
            Err(_) => empty(Some(LoadWarning::Unreadable)),
        }
    }

    /// Writes a temporary file and renames it over the previous one.
    pub fn save(&self, countdowns: &Countdowns) -> io::Result<()> {
        let document = Document {
            version: VERSION,
            countdowns: countdowns.items().iter().map(record).collect(),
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
        warning,
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

fn parse(bytes: &[u8], now: Now) -> Result<Countdowns, LoadWarning> {
    // The version is read first: another one may have a different shape.
    let header: Header = serde_json::from_slice(bytes).map_err(|_| LoadWarning::Corrupt)?;
    if header.version != VERSION {
        return Err(LoadWarning::UnknownVersion);
    }
    let document: Document = serde_json::from_slice(bytes).map_err(|_| LoadWarning::Corrupt)?;

    let items = document
        .countdowns
        .into_iter()
        .map(|record| {
            let duration = match record.kind {
                RecordKind::Timer { duration_secs } => Some(Duration::from_secs(duration_secs)),
                RecordKind::Date => None,
            };
            Countdown::restore(
                record.id,
                record.name,
                duration,
                record.target_utc,
                matches!(record.state, State::Finished),
                now,
            )
        })
        .collect();

    Ok(Countdowns::from_items(items))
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
        } else {
            State::Running
        },
        target_utc: countdown.target_utc(),
    }
}

#[cfg(test)]
pub mod tests {
    use std::time::Instant;

    use super::*;
    use crate::domain::countdown::Countdown;
    use crate::domain::list::Spec;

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
                name: "Pasta".into(),
                duration: Duration::from_secs(600),
            },
            now,
        );
        list.add(
            Spec::Date {
                name: "Viaje".into(),
                target: now.utc + Duration::from_secs(86_400),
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

        storage.save(&sample(now)).unwrap();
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
        storage.save(&sample(saved_at)).unwrap();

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
        storage.save(&sample(saved_at)).unwrap();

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
        storage.save(&sample(start())).unwrap();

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
        storage.save(&sample(now)).unwrap();

        // A directory in place of the temporary file makes the next write fail.
        fs::create_dir(dir.file().with_file_name("countdowns.json.tmp")).unwrap();

        assert!(storage.save(&Countdowns::default()).is_err());
        assert_eq!(names(&storage.load(now).countdowns), ["Pasta", "Viaje"]);
    }
}
