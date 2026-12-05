//! The alarm sound.

use std::fs::File;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Media::Audio::{
    PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FILENAME, SND_LOOP, SND_MEMORY, SND_NODEFAULT,
};

use super::wide;
use crate::alarm::Sound;
use crate::domain::window::{AlarmSound, Volume};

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
    File::open(file)
        .and_then(samples_of)
        .is_ok_and(|samples| samples.is_some())
}

/// Where the samples of a PCM WAV file are.
struct Samples {
    bits: u16,
    start: u64,
    length: u32,
}

/// `None` if `wav` is not a whole PCM WAV file.
fn samples_of(mut wav: impl Read + Seek) -> io::Result<Option<Samples>> {
    const PCM: u16 = 1;

    let end = wav.seek(SeekFrom::End(0))?;
    wav.rewind()?;
    let mut header = [0; 12];
    wav.read_exact(&mut header)?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Ok(None);
    }

    // Chunks follow, each padded to an even size. Running out of them is an error.
    let mut bits = None;
    loop {
        let mut chunk = [0; 8];
        wav.read_exact(&mut chunk)?;
        let [a, b, c, d, size @ ..] = chunk;
        let size = u32::from_le_bytes(size);
        let mut skip = i64::from(size) + i64::from(size % 2);
        match &[a, b, c, d] {
            b"fmt " => {
                // PlaySound needs at least the common PCM format: tag, channels, rate,
                // byte rate, block align and sample size. A shorter chunk, or one with
                // fields Windows rejects, leaves nothing that can be played.
                bits = None;
                if size >= 16 {
                    let mut format = [0; 16];
                    wav.read_exact(&mut format)?;
                    skip -= 16;
                    let kind = u16::from_le_bytes([format[0], format[1]]);
                    let channels = u16::from_le_bytes([format[2], format[3]]);
                    let rate = u32::from_le_bytes([format[4], format[5], format[6], format[7]]);
                    let block_align = u16::from_le_bytes([format[12], format[13]]);
                    let size_of_sample = u16::from_le_bytes([format[14], format[15]]);
                    bits = (kind == PCM
                        && channels > 0
                        && rate > 0
                        && block_align > 0
                        && matches!(size_of_sample, 8 | 16 | 24 | 32))
                    .then_some(size_of_sample);
                }
            }
            b"data" => {
                let start = wav.stream_position()?;
                let whole = size > 0 && start + u64::from(size) <= end;
                return Ok(bits.filter(|_| whole).map(|bits| Samples {
                    bits,
                    start,
                    length: size,
                }));
            }
            _ => {}
        }
        wav.seek(SeekFrom::Current(skip))?;
    }
}

/// `wav` with its samples brought down to `volume`. `None` if it is not 16-bit
/// PCM, so that it has to be played as it is.
fn scaled(wav: &[u8], volume: Volume) -> Option<Vec<u8>> {
    let samples = samples_of(Cursor::new(wav)).ok().flatten()?;
    if samples.bits != 16 {
        return None;
    }
    let start = usize::try_from(samples.start).ok()?;
    let length = usize::try_from(samples.length).ok()?;
    let mut quiet = wav.to_vec();
    let data = quiet.get_mut(start..start.checked_add(length)?)?;
    for sample in data.as_chunks_mut::<2>().0 {
        let value = i32::from(i16::from_le_bytes(*sample));
        // Never louder than the original, so it still fits.
        let value = (value * i32::from(volume.get()) / i32::from(Volume::MAX)) as i16;
        *sample = value.to_le_bytes();
    }
    Some(quiet)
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

/// What to play from memory instead of `source` to be heard at `volume`.
/// `None` to play `source` as it is: at full volume, or when it cannot be
/// brought down, as a loud alarm is better than none.
fn attenuated(source: &Source, volume: Volume) -> Option<Vec<u8>> {
    match source {
        Source::File(path) if volume.get() < Volume::MAX => {
            scaled(&std::fs::read(path).ok()?, volume)
        }
        _ => None,
    }
}

/// Stops whatever this process is playing.
fn silence() {
    // SAFETY: a null name needs no memory.
    unsafe { PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0) };
}

/// The alarm sound, repeated until stopped.
pub struct SystemSound {
    /// Where the user's own file would be.
    custom: Option<PathBuf>,
    /// The sound being played from memory, which Windows reads until it is
    /// stopped. Never changed without silencing first.
    buffer: Vec<u8>,
}

impl SystemSound {
    pub fn new(custom: Option<PathBuf>) -> Self {
        Self {
            custom,
            buffer: Vec::new(),
        }
    }

    fn play_choice(&mut self, sound: AlarmSound, volume: Volume, mode: u32) {
        let windows_dir = std::env::var_os("SystemRoot").map(PathBuf::from);
        let source = alarm_source(windows_dir.as_deref(), self.custom.as_deref(), sound);
        if let Some(quiet) = attenuated(&source, volume) {
            silence();
            self.buffer = quiet;
            if self.play_buffer(mode) {
                return;
            }
        }
        if !play(&source, mode) && source != Source::SystemAlias {
            play(&Source::SystemAlias, mode);
        }
    }

    fn play_buffer(&self, mode: u32) -> bool {
        let flags = SND_MEMORY | SND_NODEFAULT | SND_ASYNC | mode;
        // SAFETY: with `SND_MEMORY` the pointer is to the bytes of a whole WAV
        // file, checked by `scaled`. They stay untouched until the next
        // `silence`, which comes before any change to them and before the drop.
        unsafe { PlaySoundW(self.buffer.as_ptr().cast(), std::ptr::null_mut(), flags) != 0 }
    }
}

impl Sound for SystemSound {
    fn start(&mut self, sound: AlarmSound, volume: Volume) {
        self.play_choice(sound, volume, SND_LOOP);
    }

    fn preview(&mut self, sound: AlarmSound, volume: Volume) {
        self.play_choice(sound, volume, 0);
    }

    fn stop(&mut self) {
        silence();
    }
}

impl Drop for SystemSound {
    fn drop(&mut self) {
        silence();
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
        bytes.extend(1_u16.to_le_bytes());
        bytes.extend(8_000_u32.to_le_bytes());
        bytes.extend(16_000_u32.to_le_bytes());
        bytes.extend(2_u16.to_le_bytes());
        bytes.extend(16_u16.to_le_bytes());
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

    /// The RIFF header and a PCM `fmt ` chunk with the given fields.
    fn pcm_header(channels: u16, rate: u32, block_align: u16, bits: u16) -> Vec<u8> {
        let mut bytes = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
        bytes.extend(channels.to_le_bytes());
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * u32::from(block_align)).to_le_bytes());
        bytes.extend(block_align.to_le_bytes());
        bytes.extend(bits.to_le_bytes());
        bytes
    }

    /// A mono PCM file holding `data` as samples of the given size.
    fn samples(bits: u16, data: &[u8]) -> Vec<u8> {
        let mut bytes = pcm_header(1, 8_000, bits / 8, bits);
        bytes.extend(b"data");
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend(data);
        bytes
    }

    fn sixteen(values: &[i16]) -> Vec<u8> {
        let data: Vec<u8> = values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        samples(16, &data)
    }

    #[test]
    fn scales_16_bit_samples() {
        let file = sixteen(&[1_000, -1_000, i16::MAX, i16::MIN, 0]);

        assert_eq!(
            scaled(&file, Volume::new(50)),
            Some(sixteen(&[500, -500, 16_383, -16_384, 0]))
        );
        assert_eq!(scaled(&file, Volume::default()), Some(file.clone()));
    }

    #[test]
    fn scaling_keeps_the_headers() {
        let mut file = sixteen(&[1_000]);
        file.extend(b"LIST\x02\0\0\0ab");

        let quiet = scaled(&file, Volume::new(10)).unwrap();

        assert_eq!(quiet[..44], file[..44]);
        assert_eq!(quiet[44..46], 100_i16.to_le_bytes());
        assert_eq!(quiet[46..], file[46..]);
    }

    #[test]
    fn does_not_scale_other_formats() {
        let whole = sixteen(&[1, 2]);
        for file in [
            samples(8, &[1, 2]),
            samples(24, &[1, 2, 3]),
            wav(3),
            whole[..whole.len() - 1].to_vec(),
            b"not a sound at all".to_vec(),
            Vec::new(),
        ] {
            assert_eq!(scaled(&file, Volume::new(50)), None);
        }
    }

    #[test]
    fn only_formats_windows_plays_are_playable() {
        let playable = |bytes: &[u8]| samples_of(Cursor::new(bytes)).ok().flatten().is_some();
        let with_data = |mut bytes: Vec<u8>| {
            bytes.extend(b"data\x02\0\0\0\0\0");
            bytes
        };

        for bits in [8, 16, 24, 32] {
            assert!(
                playable(&with_data(pcm_header(1, 8_000, bits / 8, bits))),
                "{bits} bits"
            );
        }
        assert!(
            !playable(b"RIFF\x26\0\0\0WAVEfmt \x02\0\0\0\x01\0data\x02\0\0\0\0\0"),
            "short format"
        );
        for header in [
            pcm_header(0, 8_000, 2, 16),
            pcm_header(1, 0, 2, 16),
            pcm_header(1, 8_000, 0, 16),
            pcm_header(1, 8_000, 2, 0),
            pcm_header(1, 8_000, 2, 12),
        ] {
            assert!(!playable(&with_data(header)));
        }
    }

    /// A sound file holding `contents`, in a folder of its own.
    fn sound_file(test: &str, contents: &[u8]) -> (PathBuf, Source) {
        let folder = windows_with(test, &[]);
        let file = folder.join("sound.wav");
        std::fs::write(&file, contents).unwrap();
        (folder, Source::File(file))
    }

    #[test]
    fn full_volume_plays_the_file() {
        let (folder, source) = sound_file("volume-full", &sixteen(&[1_000]));

        assert_eq!(attenuated(&source, Volume::default()), None);

        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn lower_volume_plays_from_memory() {
        let (folder, source) = sound_file("volume-low", &sixteen(&[1_000]));

        assert_eq!(attenuated(&source, Volume::new(30)), Some(sixteen(&[300])));

        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn unscalable_file_plays_in_full() {
        let (folder, source) = sound_file("volume-unscalable", &samples(8, &[1, 2]));
        let missing = Source::File(folder.join("missing.wav"));

        for source in [source, missing, Source::SystemAlias] {
            assert_eq!(attenuated(&source, Volume::new(30)), None);
        }

        std::fs::remove_dir_all(&folder).unwrap();
    }
}
