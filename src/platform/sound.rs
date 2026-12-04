//! The alarm sound.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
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

/// The chosen file, else the first Windows one, else the system alias. `custom`
/// is where the user's own file would be.
fn alarm_source(windows_dir: Option<&Path>, custom: Option<&Path>, sound: AlarmSound) -> Source {
    if sound == AlarmSound::CUSTOM
        && let Some(custom) = custom.filter(|file| is_playable(file))
    {
        return Source::File(custom.to_path_buf());
    }
    windows_dir
        .and_then(|dir| {
            [sound, AlarmSound::default()]
                .into_iter()
                .filter(|&sound| sound != AlarmSound::CUSTOM)
                .map(|sound| dir.join("Media").join(file_name(sound)))
                .find(|file| file.is_file())
        })
        .map_or(Source::SystemAlias, Source::File)
}

/// Whether `file` is a whole PCM WAV file. Windows plays in the background and
/// says nothing about one it cannot play, which would leave the alarm silent.
pub fn is_playable(file: &Path) -> bool {
    is_pcm_wav(file).unwrap_or(false)
}

fn is_pcm_wav(path: &Path) -> io::Result<bool> {
    const PCM: u16 = 1;

    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut header = [0; 12];
    file.read_exact(&mut header)?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Ok(false);
    }

    // Chunks follow, each padded to an even size. Running out of them is an error.
    let mut pcm = false;
    loop {
        let mut chunk = [0; 8];
        file.read_exact(&mut chunk)?;
        let [a, b, c, d, size @ ..] = chunk;
        let size = u32::from_le_bytes(size);
        let mut skip = i64::from(size) + i64::from(size % 2);
        match &[a, b, c, d] {
            b"fmt " => {
                let mut format = [0; 2];
                file.read_exact(&mut format)?;
                pcm = u16::from_le_bytes(format) == PCM;
                skip -= 2;
            }
            b"data" => {
                let end = file.stream_position()? + u64::from(size);
                return Ok(pcm && size > 0 && end <= length);
            }
            _ => {}
        }
        file.seek(SeekFrom::Current(skip))?;
    }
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

fn play_choice(custom: Option<&Path>, sound: AlarmSound, mode: u32) {
    let windows_dir = std::env::var_os("SystemRoot").map(PathBuf::from);
    let source = alarm_source(windows_dir.as_deref(), custom, sound);
    if !play(&source, mode) && source != Source::SystemAlias {
        play(&Source::SystemAlias, mode);
    }
}

/// The alarm sound, repeated until stopped.
pub struct SystemSound {
    /// Where the user's own file would be.
    custom: Option<PathBuf>,
}

impl SystemSound {
    pub fn new(custom: Option<PathBuf>) -> Self {
        Self { custom }
    }
}

impl Sound for SystemSound {
    fn start(&mut self, sound: AlarmSound) {
        play_choice(self.custom.as_deref(), sound, SND_LOOP);
    }

    fn preview(&mut self, sound: AlarmSound) {
        play_choice(self.custom.as_deref(), sound, 0);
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
        assert_eq!(
            alarm_source(Some(&windows), None, first),
            Source::SystemAlias
        );
        assert_eq!(alarm_source(None, None, first), Source::SystemAlias);

        std::fs::write(media.join("Alarm01.wav"), "").unwrap();
        assert_eq!(
            alarm_source(Some(&windows), None, first),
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
            alarm_source(Some(&windows), None, AlarmSound::new(7)),
            Source::File(media.join("Alarm07.wav"))
        );
        assert_eq!(
            alarm_source(Some(&windows), None, AlarmSound::new(10)),
            Source::File(media.join("Alarm10.wav"))
        );

        std::fs::remove_dir_all(&windows).unwrap();
    }

    #[test]
    fn missing_choice_falls_back_to_alarm01() {
        let windows = windows_with("sound-fallback", &["Alarm01.wav"]);

        assert_eq!(
            alarm_source(Some(&windows), None, AlarmSound::new(4)),
            Source::File(windows.join("Media").join("Alarm01.wav"))
        );

        std::fs::remove_dir_all(&windows).unwrap();
    }

    /// A WAV file of the given format, 1 being PCM, with a little data.
    fn wav(format: u16) -> Vec<u8> {
        let mut bytes = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0".to_vec();
        bytes.extend(format.to_le_bytes());
        bytes.extend([0; 14]);
        bytes.extend(b"data\x04\0\0\0\0\0\0\0");
        bytes
    }

    #[test]
    fn chosen_custom_file_is_used() {
        let windows = windows_with("sound-custom", &["Alarm01.wav"]);
        let custom = windows.join("alarm.wav");
        std::fs::write(&custom, wav(1)).unwrap();

        assert_eq!(
            alarm_source(Some(&windows), Some(&custom), AlarmSound::CUSTOM),
            Source::File(custom.clone())
        );
        assert_eq!(
            alarm_source(None, Some(&custom), AlarmSound::CUSTOM),
            Source::File(custom.clone())
        );
        assert_eq!(
            alarm_source(Some(&windows), Some(&custom), AlarmSound::default()),
            Source::File(windows.join("Media").join("Alarm01.wav"))
        );

        std::fs::remove_dir_all(&windows).unwrap();
    }

    #[test]
    fn missing_custom_file_falls_back_to_alarm01() {
        let windows = windows_with("sound-custom-missing", &["Alarm01.wav"]);
        let first = Source::File(windows.join("Media").join("Alarm01.wav"));
        let missing = windows.join("alarm.wav");

        for custom in [None, Some(missing.as_path())] {
            assert_eq!(
                alarm_source(Some(&windows), custom, AlarmSound::CUSTOM),
                first
            );
        }

        std::fs::remove_dir_all(&windows).unwrap();
    }

    #[test]
    fn unplayable_custom_file_falls_back() {
        let windows = windows_with("sound-custom-broken", &["Alarm01.wav"]);
        let first = Source::File(windows.join("Media").join("Alarm01.wav"));
        let custom = windows.join("alarm.wav");
        let truncated = wav(1)[..wav(1).len() - 2].to_vec();

        for bytes in [
            Vec::new(),
            b"not a sound at all".to_vec(),
            wav(3),
            wav(1)[..36].to_vec(),
            truncated,
        ] {
            std::fs::write(&custom, bytes).unwrap();
            assert_eq!(
                alarm_source(Some(&windows), Some(&custom), AlarmSound::CUSTOM),
                first
            );
        }

        std::fs::remove_dir_all(&windows).unwrap();
    }
}
