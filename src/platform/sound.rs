//! The alarm sound.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Media::Audio::{
    PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FILENAME, SND_LOOP, SND_NODEFAULT,
};

use super::wide;
use crate::alarm::Sound;

const ALARM_FILE: &str = "Alarm01.wav";
const FALLBACK_ALIAS: &str = "SystemExclamation";

/// What the alarm plays.
#[derive(Debug, PartialEq, Eq)]
enum Source {
    File(PathBuf),
    SystemAlias,
}

fn alarm_source(windows_dir: Option<&Path>) -> Source {
    windows_dir
        .map(|dir| dir.join("Media").join(ALARM_FILE))
        .filter(|file| file.is_file())
        .map_or(Source::SystemAlias, Source::File)
}

/// Plays `source` in a loop. Returns whether Windows accepted it.
fn play(source: &Source) -> bool {
    let (name, kind) = match source {
        Source::File(path) => (
            path.as_os_str().encode_wide().chain([0]).collect(),
            SND_FILENAME | SND_NODEFAULT,
        ),
        Source::SystemAlias => (wide(FALLBACK_ALIAS), SND_ALIAS),
    };
    // SAFETY: `name` is NUL-terminated and outlives the call, and a module
    // handle is only needed for resources.
    unsafe {
        PlaySoundW(
            name.as_ptr(),
            std::ptr::null_mut(),
            kind | SND_ASYNC | SND_LOOP,
        ) != 0
    }
}

/// The Windows alarm sound, repeated until stopped.
pub struct SystemSound;

impl Sound for SystemSound {
    fn start(&mut self) {
        let windows_dir = std::env::var_os("SystemRoot").map(PathBuf::from);
        let source = alarm_source(windows_dir.as_deref());
        if !play(&source) && source != Source::SystemAlias {
            play(&Source::SystemAlias);
        }
    }

    fn stop(&mut self) {
        // SAFETY: a null name stops whatever this process is playing.
        unsafe { PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_when_alarm_file_is_missing() {
        let windows = std::env::temp_dir().join(format!("enitimer-sound-{}", std::process::id()));
        let media = windows.join("Media");
        std::fs::create_dir_all(&media).unwrap();

        assert_eq!(alarm_source(Some(&windows)), Source::SystemAlias);
        assert_eq!(alarm_source(None), Source::SystemAlias);

        std::fs::write(media.join("Alarm01.wav"), "").unwrap();
        assert_eq!(
            alarm_source(Some(&windows)),
            Source::File(media.join("Alarm01.wav"))
        );

        std::fs::remove_dir_all(&windows).unwrap();
    }
}
