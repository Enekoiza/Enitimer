//! Starting the app when the user signs in to macOS, with a launch agent.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Passed to the copy the system starts, so that it keeps out of the way.
pub const FLAG: &str = "--autostart";
const LABEL: &str = "Enekoiza.EniTimer";

/// Whether the system starts the app at sign-in.
pub trait Autostart {
    fn is_enabled(&self) -> bool;
    fn set(&mut self, enabled: bool) -> io::Result<()>;
}

/// The user's launch agent for this copy. Named like its Windows counterpart,
/// the `Run` key, which does the same there.
pub struct RunKey {
    /// `~/Library/LaunchAgents/<label>.plist`.
    plist: PathBuf,
    /// This copy.
    exe: PathBuf,
}

impl RunKey {
    /// `None` if the path of the running executable or the home folder is
    /// unknown, or in a development build, which must not take over the entry.
    pub fn current() -> Option<Self> {
        if cfg!(debug_assertions) {
            return None;
        }
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        let exe = std::env::current_exe().ok()?;
        Some(Self::at(
            home.join("Library/LaunchAgents")
                .join(format!("{LABEL}.plist")),
            exe,
        ))
    }

    fn at(plist: PathBuf, exe: PathBuf) -> Self {
        Self { plist, exe }
    }

    /// A portable executable can be moved, which leaves the old path behind.
    /// The agent follows it only when the registered exe is known to be gone,
    /// so another copy that is merely run does not take it over.
    pub fn refresh(&self) {
        let Ok(stored) = fs::read_to_string(&self.plist) else {
            return;
        };
        let moved = registered_exe(&stored).is_some_and(|exe| exe != self.exe && !exe.exists());
        if moved {
            // Failing leaves things as they were.
            let _ = self.write();
        }
    }

    fn write(&self) -> io::Result<()> {
        if let Some(folder) = self.plist.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&self.plist, contents(&self.exe))
    }
}

impl Autostart for RunKey {
    fn is_enabled(&self) -> bool {
        fs::read_to_string(&self.plist)
            .ok()
            .and_then(|stored| registered_exe(&stored))
            .is_some_and(|exe| exe == self.exe)
    }

    fn set(&mut self, enabled: bool) -> io::Result<()> {
        if enabled {
            self.write()
        } else {
            match fs::remove_file(&self.plist) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        }
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The agent's file. Each argument is on a line of its own, which is how
/// `registered_exe` finds the first one.
fn contents(exe: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{exe}</string>
		<string>{FLAG}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
</dict>
</plist>
"#,
        exe = escape(&exe.to_string_lossy())
    )
}

/// The exe a stored agent starts, if it is in the format this app writes.
fn registered_exe(stored: &str) -> Option<PathBuf> {
    let mut lines = stored.lines().map(str::trim);
    lines.find(|line| *line == "<key>ProgramArguments</key>")?;
    lines.next().filter(|line| *line == "<array>")?;
    let line = lines.next()?;
    let exe = line.strip_prefix("<string>")?.strip_suffix("</string>")?;
    Some(PathBuf::from(unescape(exe)))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("enitimer-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_file_names_the_exe_and_the_flag() {
        let text = contents(Path::new("/Apps/A&B/EniTimer"));
        assert!(text.contains("<string>/Apps/A&amp;B/EniTimer</string>"));
        assert!(text.contains(&format!("<string>{FLAG}</string>")));
        assert_eq!(
            registered_exe(&text),
            Some(PathBuf::from("/Apps/A&B/EniTimer"))
        );
    }

    #[test]
    fn unknown_formats_name_no_exe() {
        assert_eq!(registered_exe(""), None);
        assert_eq!(registered_exe("<plist></plist>"), None);
    }

    #[test]
    fn enabling_and_disabling() {
        let folder = Folder::new("autostart");
        let plist = folder.0.join("LaunchAgents").join("agent.plist");
        let mut key = RunKey::at(plist.clone(), PathBuf::from("/Apps/EniTimer"));
        assert!(!key.is_enabled());

        key.set(true).unwrap();
        assert!(key.is_enabled());
        assert!(plist.is_file());

        // Another copy is not the one that starts.
        let other = RunKey::at(plist, PathBuf::from("/Other/EniTimer"));
        assert!(!other.is_enabled());

        key.set(false).unwrap();
        assert!(!key.is_enabled());
        // Already off is not a failure.
        key.set(false).unwrap();
    }

    #[test]
    fn a_moved_copy_takes_the_entry_over_only_when_the_old_one_is_gone() {
        let folder = Folder::new("autostart-moved");
        fs::create_dir_all(&folder.0).unwrap();
        let plist = folder.0.join("agent.plist");
        let old = folder.0.join("Old");
        let new = folder.0.join("New");

        fs::write(&plist, contents(&old)).unwrap();
        fs::write(&old, "").unwrap();
        let key = RunKey::at(plist.clone(), new.clone());
        key.refresh();
        assert!(!key.is_enabled(), "the old exe still exists");

        fs::remove_file(&old).unwrap();
        key.refresh();
        assert!(key.is_enabled());
    }
}
