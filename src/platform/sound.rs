//! The alarm sound.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Media::Audio::{
    PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FILENAME, SND_LOOP, SND_NODEFAULT,
};

use super::wide;
use crate::alarm::Sound;
use crate::domain::window::AlarmSound;

const FALLBACK_ALIAS: &str = "SystemExclamation";

/// What the alarm plays.
#[derive(Debug, PartialEq, Eq)]
enum Source {
    File(PathBuf),
    SystemAlias,
}

/// The chosen file, else the first one, else the system alias.
fn alarm_source(windows_dir: Option<&Path>, sound: AlarmSound) -> Source {
    windows_dir
        .and_then(|dir| {
            [sound, AlarmSound::default()]
                .into_iter()
                .map(|sound| dir.join("Media").join(file_name(sound)))
                .find(|file| file.is_file())
        })
        .map_or(Source::SystemAlias, Source::File)
}

fn file_name(sound: AlarmSound) -> String {
    format!("Alarm{:02}.wav", sound.get())
}

/// `mode` adds to the flags, such as looping. Returns whether Windows accepted
/// it.
fn play(source: &Source, mode: u32) -> bool {
    let (name, kind) = match source {
        Source::File(path) => (
            path.as_os_str().encode_wide().chain([0]).collect(),
            SND_FILENAME | SND_NODEFAULT,
        ),
        Source::SystemAlias => (wide(FALLBACK_ALIAS), SND_ALIAS),
    };
    // SAFETY: `name` is NUL-terminated and outlives the call, and a module
    // handle is only needed for resources.
    unsafe { PlaySoundW(name.as_ptr(), std::ptr::null_mut(), kind | SND_ASYNC | mode) != 0 }
}

fn play_choice(sound: AlarmSound, mode: u32) {
    let windows_dir = std::env::var_os("SystemRoot").map(PathBuf::from);
    let source = alarm_source(windows_dir.as_deref(), sound);
    if !play(&source, mode) && source != Source::SystemAlias {
        play(&Source::SystemAlias, mode);
    }
}

/// The Windows alarm sound, repeated until stopped.
pub struct SystemSound;

impl Sound for SystemSound {
    fn start(&mut self, sound: AlarmSound) {
        play_choice(sound, SND_LOOP);
    }

    fn preview(&mut self, sound: AlarmSound) {
        play_choice(sound, 0);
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

        let first = AlarmSound::default();
        assert_eq!(alarm_source(Some(&windows), first), Source::SystemAlias);
        assert_eq!(alarm_source(None, first), Source::SystemAlias);

        std::fs::write(media.join("Alarm01.wav"), "").unwrap();
        assert_eq!(
            alarm_source(Some(&windows), first),
            Source::File(media.join("Alarm01.wav"))
        );

        std::fs::remove_dir_all(&windows).unwrap();
    }

    /// A fake Windows folder holding the given sound files.
    fn windows_with(test: &str, files: &[&str]) -> PathBuf {
        let windows = std::env::temp_dir().join(format!("enitimer-{test}-{}", std::process::id()));
        let media = windows.join("Media");
        std::fs::create_dir_all(&media).unwrap();
        for file in files {
            std::fs::write(media.join(file), "").unwrap();
        }
        windows
    }

    #[test]
    fn chosen_file_is_used() {
        let windows = windows_with(
            "sound-chosen",
            &["Alarm01.wav", "Alarm07.wav", "Alarm10.wav"],
        );
        let media = windows.join("Media");

        assert_eq!(
            alarm_source(Some(&windows), AlarmSound::new(7)),
            Source::File(media.join("Alarm07.wav"))
        );
        assert_eq!(
            alarm_source(Some(&windows), AlarmSound::new(10)),
            Source::File(media.join("Alarm10.wav"))
        );

        std::fs::remove_dir_all(&windows).unwrap();
    }

    #[test]
    fn missing_choice_falls_back_to_alarm01() {
        let windows = windows_with("sound-fallback", &["Alarm01.wav"]);

        assert_eq!(
            alarm_source(Some(&windows), AlarmSound::new(4)),
            Source::File(windows.join("Media").join("Alarm01.wav"))
        );

        std::fs::remove_dir_all(&windows).unwrap();
    }
}
