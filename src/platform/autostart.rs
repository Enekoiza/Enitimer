//! Starting the app when the user signs in to Windows.

use std::io;
use std::path::{Component, Path, PathBuf, Prefix};

use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::System::WindowsProgramming::DRIVE_REMOTE;

use super::registry;
use super::wide;

/// Passed to the copy Windows starts, so that it keeps out of the way.
pub const FLAG: &str = "--autostart";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE: &str = "EniTimer";

/// Whether Windows starts the app at sign-in.
pub trait Autostart {
    fn is_enabled(&self) -> bool;
    fn set(&mut self, enabled: bool) -> io::Result<()>;
}

/// The user's `Run` key, and the switch Task Manager keeps for it.
pub struct RunKey {
    key: String,
    /// Where Task Manager records that the user turned the entry off.
    approved: String,
    /// This copy, as Windows reports it.
    exe: PathBuf,
    command: String,
}

impl RunKey {
    /// `None` if the path of the running executable is unknown, or in a
    /// development build, which must not take over the entry.
    pub fn current() -> Option<Self> {
        if cfg!(debug_assertions) {
            return None;
        }
        std::env::current_exe()
            .ok()
            .map(|exe| Self::at(RUN_KEY, APPROVED_KEY, &exe))
    }

    fn at(key: &str, approved: &str, exe: &Path) -> Self {
        Self {
            key: key.to_owned(),
            approved: approved.to_owned(),
            exe: exe.to_path_buf(),
            command: format!("\"{}\" {FLAG}", exe.display()),
        }
    }

    /// A portable executable can be moved, which leaves the old path behind.
    /// The entry follows it only when the registered exe is known to be gone,
    /// so another copy that is merely run does not take it over.
    pub fn refresh(&self) {
        let Some(stored) = registry::get_string(&self.key, VALUE) else {
            return;
        };
        if stored != self.command && registered_exe(&stored).is_some_and(is_gone) {
            // Failing leaves things as they were.
            let _ = registry::set_string(&self.key, VALUE, &self.command);
        }
    }

    /// Whether `stored` starts this copy. Windows paths ignore case, so the
    /// same copy reached through a differently-cased path still counts.
    fn starts_this_copy(&self, stored: &str) -> bool {
        registered_exe(stored).is_some_and(|exe| same_path(exe, &self.exe))
    }

    /// Turned off in Task Manager. The format is undocumented: an odd first
    /// byte means off; anything absent or unexpected counts as on.
    fn disabled_by_windows(&self) -> bool {
        registry::get_binary(&self.approved, VALUE)
            .and_then(|bytes| bytes.first().copied())
            .is_some_and(|flag| flag % 2 == 1)
    }
}

impl Autostart for RunKey {
    fn is_enabled(&self) -> bool {
        registry::get_string(&self.key, VALUE).is_some_and(|stored| self.starts_this_copy(&stored))
            && !self.disabled_by_windows()
    }

    fn set(&mut self, enabled: bool) -> io::Result<()> {
        if enabled {
            registry::set_string(&self.key, VALUE, &self.command)?;
            registry::delete_value(&self.approved, VALUE)
        } else {
            registry::delete_value(&self.key, VALUE)
        }
    }
}

/// The exe a stored command starts, if it is in the format this app writes.
fn registered_exe(stored: &str) -> Option<&Path> {
    let (exe, rest) = stored.strip_prefix('"')?.split_once('"')?;
    let exe = Path::new(exe);
    (rest == format!(" {FLAG}") && exe.is_absolute()).then_some(exe)
}

/// Compared the way Windows names files: ignoring case.
fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Known to be missing. Unknown counts as present, so an unreachable drive, a
/// network path or a permission error never hands the entry over.
fn is_gone(exe: &Path) -> bool {
    // An unplugged drive reads as "not found", so the root has to be there.
    local_root(exe).is_some_and(|root| matches!(root.try_exists(), Ok(true)))
        && matches!(exe.try_exists(), Ok(false))
}

/// The root of the drive letter `exe` is on, unless it is a network drive.
/// A share can take as long as the network timeout to answer, and this runs
/// before the window is shown.
fn local_root(exe: &Path) -> Option<PathBuf> {
    let Some(Component::Prefix(prefix)) = exe.components().next() else {
        return None;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return None;
    };
    let root = format!("{}:\\", char::from(letter));
    // SAFETY: the path is NUL-terminated and outlives the call.
    let kind = unsafe { GetDriveTypeW(wide(&root).as_ptr()) };
    (kind != DRIVE_REMOTE).then(|| PathBuf::from(root))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A directory of its own for each test, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(test: &str) -> Self {
            let name = format!("EniTimerTest-{test}-{}", std::process::id());
            let dir = Self(std::env::temp_dir().join(name));
            let _ = fs::remove_dir_all(&dir.0);
            fs::create_dir_all(&dir.0).unwrap();
            dir
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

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
            RunKey::at(&self.0, &self.approved(), Path::new(exe))
        }

        /// A subkey of the test's own key, so it is removed along with it.
        fn approved(&self) -> String {
            format!(r"{}\StartupApproved", self.0)
        }

        /// Writes what Task Manager does when the user turns the entry off.
        fn disable_in_windows(&self) {
            let off = [3, 0, 0, 0, 0x89, 0xBE, 0x78, 0x4E, 0x7A, 0xEE, 0xDC, 0x01];
            registry::set_binary(&self.approved(), "EniTimer", &off).unwrap();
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

    #[test]
    fn other_copy_does_not_take_over_a_live_entry() {
        let dir = TempDir::new("live");
        let path = dir.0.join("enitimer.exe");
        fs::write(&path, []).unwrap();
        let key = TestKey::new("live");
        key.run_key(path.to_str().unwrap()).set(true).unwrap();
        let before = key.stored();

        key.run_key(EXE).refresh();

        assert_eq!(key.stored(), before);
        assert_ne!(key.stored(), Some(COMMAND.to_owned()));
    }

    #[test]
    fn local_drive_has_a_root() {
        assert_eq!(local_root(Path::new(EXE)), Some(PathBuf::from(r"C:\")));
    }

    #[test]
    fn network_paths_are_never_known_gone() {
        let paths = [
            r"\\enitimer.invalid\share\enitimer.exe",
            r"\\?\UNC\enitimer.invalid\share\enitimer.exe",
        ];

        for path in paths {
            assert!(!is_gone(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn network_entry_is_left_alone() {
        let key = TestKey::new("network");
        let value = r#""\\enitimer.invalid\share\enitimer.exe" --autostart"#;
        registry::set_string(&key.0, "EniTimer", value).unwrap();

        key.run_key(EXE).refresh();

        assert_eq!(key.stored().as_deref(), Some(value));
    }

    #[test]
    fn foreign_entry_is_left_alone() {
        let key = TestKey::new("foreign");
        let foreign = [
            r"C:\old\enitimer.exe --autostart",
            r#""C:\old\enitimer.exe" --other"#,
        ];

        for value in foreign {
            registry::set_string(&key.0, "EniTimer", value).unwrap();

            key.run_key(EXE).refresh();

            assert_eq!(key.stored().as_deref(), Some(value));
        }
    }

    #[test]
    #[cfg(debug_assertions)]
    fn development_build_cannot_change_the_entry() {
        assert!(RunKey::current().is_none());
    }

    #[test]
    fn entry_disabled_in_windows_reads_as_off() {
        let key = TestKey::new("switched-off");
        let mut autostart = key.run_key(EXE);
        autostart.set(true).unwrap();

        key.disable_in_windows();

        assert!(!autostart.is_enabled());
        assert_eq!(key.stored().as_deref(), Some(COMMAND));
    }

    #[test]
    fn enabling_clears_the_windows_switch() {
        let key = TestKey::new("switched-on");
        let mut autostart = key.run_key(EXE);
        autostart.set(true).unwrap();
        key.disable_in_windows();

        autostart.set(true).unwrap();

        assert!(autostart.is_enabled());
        assert_eq!(registry::get_binary(&key.approved(), "EniTimer"), None);
    }

    #[test]
    fn enabled_switch_and_odd_data_are_read_conservatively() {
        let key = TestKey::new("odd-data");
        let mut autostart = key.run_key(EXE);
        autostart.set(true).unwrap();

        let on = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        registry::set_binary(&key.approved(), "EniTimer", &on).unwrap();
        assert!(autostart.is_enabled());

        registry::set_binary(&key.approved(), "EniTimer", &[]).unwrap();
        assert!(autostart.is_enabled());

        registry::set_string(&key.approved(), "EniTimer", "off").unwrap();
        assert!(autostart.is_enabled());
    }

    #[test]
    fn refresh_does_not_re_enable() {
        let key = TestKey::new("refresh-off");
        key.run_key(r"C:\old\enitimer.exe").set(true).unwrap();
        key.disable_in_windows();

        key.run_key(EXE).refresh();

        assert_eq!(key.stored().as_deref(), Some(COMMAND));
        assert!(!key.run_key(EXE).is_enabled());
        let switch = registry::get_binary(&key.approved(), "EniTimer");
        assert_eq!(switch.and_then(|bytes| bytes.first().copied()), Some(3));
    }

    #[test]
    fn entry_for_another_copy_reads_as_off() {
        let key = TestKey::new("another-copy");
        key.run_key(r"C:\old\enitimer.exe").set(true).unwrap();

        assert!(!key.run_key(EXE).is_enabled());

        let mut autostart = key.run_key(EXE);
        autostart.set(true).unwrap();
        assert!(autostart.is_enabled());
        assert_eq!(key.stored().as_deref(), Some(COMMAND));
    }

    #[test]
    fn same_copy_in_other_case_reads_as_on() {
        let key = TestKey::new("other-case");
        key.run_key(EXE).set(true).unwrap();

        assert!(key.run_key(r"c:\MIS APPS\EniTimer.EXE").is_enabled());
    }

    #[test]
    fn foreign_format_reads_as_off() {
        let key = TestKey::new("foreign-format");
        let value = r"C:\Mis apps\enitimer.exe --autostart";
        registry::set_string(&key.0, "EniTimer", value).unwrap();

        assert!(!key.run_key(EXE).is_enabled());
    }
}
