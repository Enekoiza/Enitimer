//! Starting the app when the user signs in to Windows.

use std::io;
use std::path::Path;

use super::registry;

/// Passed to the copy Windows starts, so that it keeps out of the way.
pub const FLAG: &str = "--autostart";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "EniTimer";

/// Whether Windows starts the app at sign-in.
pub trait Autostart {
    fn is_enabled(&self) -> bool;
    fn set(&mut self, enabled: bool) -> io::Result<()>;
}

/// The user's `Run` key, which is the only record of the setting.
pub struct RunKey {
    key: String,
    command: String,
}

impl RunKey {
    /// `None` if the path of the running executable is unknown.
    pub fn current() -> Option<Self> {
        std::env::current_exe()
            .ok()
            .map(|exe| Self::at(RUN_KEY, &exe))
    }

    fn at(key: &str, exe: &Path) -> Self {
        Self {
            key: key.to_owned(),
            command: format!("\"{}\" {FLAG}", exe.display()),
        }
    }

    /// A portable executable can be moved, which leaves the old path behind.
    pub fn refresh(&self) {
        let stored = registry::get_string(&self.key, VALUE);
        if stored.is_some_and(|stored| stored != self.command) {
            // Failing leaves things as they were.
            let _ = registry::set_string(&self.key, VALUE, &self.command);
        }
    }
}

impl Autostart for RunKey {
    fn is_enabled(&self) -> bool {
        registry::get_string(&self.key, VALUE).is_some()
    }

    fn set(&mut self, enabled: bool) -> io::Result<()> {
        if enabled {
            registry::set_string(&self.key, VALUE, &self.command)
        } else {
            registry::delete_value(&self.key, VALUE)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key of its own for each test, removed on drop.
    struct TestKey(String);

    impl TestKey {
        fn new(test: &str) -> Self {
            let key = Self(format!(
                r"Software\EniTimerTest-{test}-{}",
                std::process::id()
            ));
            registry::delete_key(&key.0);
            key
        }

        fn run_key(&self, exe: &str) -> RunKey {
            RunKey::at(&self.0, Path::new(exe))
        }

        fn stored(&self) -> Option<String> {
            registry::get_string(&self.0, "EniTimer")
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            registry::delete_key(&self.0);
        }
    }

    const EXE: &str = r"C:\Mis apps\enitimer.exe";
    const COMMAND: &str = r#""C:\Mis apps\enitimer.exe" --autostart"#;

    #[test]
    fn enable_writes_quoted_path_with_flag() {
        let key = TestKey::new("enable");
        let mut autostart = key.run_key(EXE);
        assert!(!autostart.is_enabled());

        autostart.set(true).unwrap();

        assert!(autostart.is_enabled());
        assert_eq!(key.stored().as_deref(), Some(COMMAND));
    }

    #[test]
    fn disable_removes_value() {
        let key = TestKey::new("disable");
        let mut autostart = key.run_key(EXE);
        autostart.set(true).unwrap();

        autostart.set(false).unwrap();

        assert!(!autostart.is_enabled());
        assert_eq!(key.stored(), None);
    }

    #[test]
    fn disable_when_absent_succeeds() {
        let key = TestKey::new("absent");

        assert!(key.run_key(EXE).set(false).is_ok());
    }

    #[test]
    fn stale_path_is_refreshed() {
        let key = TestKey::new("stale");
        key.run_key(r"C:\old\enitimer.exe").set(true).unwrap();

        key.run_key(EXE).refresh();

        assert_eq!(key.stored().as_deref(), Some(COMMAND));

        key.run_key(EXE).set(false).unwrap();
        key.run_key(EXE).refresh();
        assert_eq!(key.stored(), None, "refreshing does not enable it");
    }
}
