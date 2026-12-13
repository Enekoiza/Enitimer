//! The alarm sound, played with the `afplay` that comes with macOS.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::alarm::Sound;
use crate::domain::window::{AlarmSound, Volume};

const SYSTEM_SOUNDS: &str = "/System/Library/Sounds";
/// The sounds of the system that stand for the numbers of `AlarmSound`. The
/// user's own file is the one after them.
const NAMES: [&str; AlarmSound::MAX as usize] = [
    "Glass",
    "Hero",
    "Funk",
    "Sosumi",
    "Ping",
    "Submarine",
    "Basso",
    "Blow",
    "Bottle",
    "Frog",
];
const POLL: Duration = Duration::from_millis(50);

/// Whether `file` can be played. `afplay` says nothing about one it cannot
/// play, which would leave the alarm silent, so only a file is accepted.
pub fn is_playable(file: &Path) -> bool {
    file.is_file()
}

/// Whether `file` can be played below full volume. `afplay` scales anything.
pub fn follows_volume(_file: &Path) -> bool {
    true
}

/// The chosen file, else the first system sound that exists.
fn alarm_file(system: &Path, custom: Option<&Path>, sound: AlarmSound) -> Option<PathBuf> {
    if sound == AlarmSound::CUSTOM
        && let Some(custom) = custom.filter(|file| is_playable(file))
    {
        return Some(custom.to_path_buf());
    }
    [sound, AlarmSound::default()]
        .into_iter()
        .filter(|&sound| sound != AlarmSound::CUSTOM)
        .map(|sound| system.join(format!("{}.aiff", name(sound))))
        .find(|file| file.is_file())
}

fn name(sound: AlarmSound) -> &'static str {
    NAMES[usize::from(sound.get().clamp(AlarmSound::MIN, AlarmSound::MAX) - 1)]
}

/// `afplay`'s volume: 1 is the file as it is.
fn scale(volume: Volume) -> String {
    format!("{:.2}", f32::from(volume.get()) / f32::from(Volume::MAX))
}

fn spawn(file: &Path, volume: Volume) -> Option<Child> {
    Command::new("afplay")
        .arg("-v")
        .arg(scale(volume))
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// What the playback thread and its owner share.
struct Shared {
    /// Set once the owner lets go; no `afplay` is started after it.
    stopped: bool,
    /// The `afplay` playing now, if any.
    child: Option<Child>,
}

/// A thread that panicked holding the lock must not stop the sound from being silenced.
fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Plays on a thread of its own until told to stop. Dropping it silences the
/// sound at once.
struct Playback(Arc<Mutex<Shared>>);

impl Playback {
    fn start(file: PathBuf, volume: Volume, repeat: bool) -> Self {
        Self::run(repeat, move || spawn(&file, volume))
    }

    fn run(repeat: bool, mut spawn: impl FnMut() -> Option<Child> + Send + 'static) -> Self {
        let shared = Arc::new(Mutex::new(Shared {
            stopped: false,
            child: None,
        }));
        let thread_shared = Arc::clone(&shared);
        thread::spawn(move || {
            loop {
                {
                    // Spawning under the lock means a drop cannot slip in
                    // between the check and the store.
                    let mut guard = lock(&thread_shared);
                    if guard.stopped {
                        return;
                    }
                    let Some(child) = spawn() else {
                        return;
                    };
                    guard.child = Some(child);
                }
                let finished = loop {
                    {
                        let mut guard = lock(&thread_shared);
                        match guard.child.as_mut() {
                            // The owner dropped, killed and reaped it.
                            None => break false,
                            Some(child) => match child.try_wait() {
                                Ok(None) => {}
                                // A file that cannot be played ends at once;
                                // repeating it would only spin.
                                Ok(Some(status)) => {
                                    guard.child = None;
                                    break status.success();
                                }
                                Err(_) => {
                                    if let Some(mut child) = guard.child.take() {
                                        let _ = child.kill();
                                        let _ = child.wait();
                                    }
                                    break false;
                                }
                            },
                        }
                    }
                    thread::sleep(POLL);
                };
                if !finished || !repeat {
                    return;
                }
            }
        });
        Self(shared)
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        let mut shared = lock(&self.0);
        shared.stopped = true;
        if let Some(mut child) = shared.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The alarm sound, repeated until stopped.
pub struct SystemSound {
    /// Where the user's own file would be.
    custom: Option<PathBuf>,
    playing: Option<Playback>,
}

impl SystemSound {
    pub fn new(custom: Option<PathBuf>) -> Self {
        Self {
            custom,
            playing: None,
        }
    }

    fn play(&mut self, sound: AlarmSound, volume: Volume, repeat: bool) {
        // Whatever was playing gives way to this.
        self.playing = None;
        if let Some(file) = alarm_file(Path::new(SYSTEM_SOUNDS), self.custom.as_deref(), sound) {
            self.playing = Some(Playback::start(file, volume, repeat));
        }
    }
}

impl Sound for SystemSound {
    fn start(&mut self, sound: AlarmSound, volume: Volume) {
        self.play(sound, volume, true);
    }

    fn preview(&mut self, sound: AlarmSound, volume: Volume) {
        self.play(sound, volume, false);
    }

    fn stop(&mut self) {
        self.playing = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    #[test]
    fn dropping_stops_the_sound_at_once() {
        let spawned = Arc::new(AtomicUsize::new(0));
        let pid = Arc::new(Mutex::new(None::<u32>));
        let (count, last) = (Arc::clone(&spawned), Arc::clone(&pid));
        let playback = Playback::run(true, move || {
            let child = Command::new("sleep").arg("30").spawn().ok();
            *last.lock().unwrap() = child.as_ref().map(Child::id);
            count.fetch_add(1, Ordering::SeqCst);
            child
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        while spawned.load(Ordering::SeqCst) < 1 {
            assert!(Instant::now() < deadline, "the sound never started");
            thread::sleep(Duration::from_millis(10));
        }
        let pid = pid.lock().unwrap().expect("a child was spawned");

        drop(playback);

        let alive = Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "the child outlived the playback");
        thread::sleep(POLL * 4);
        assert_eq!(spawned.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_failed_start_is_not_retried() {
        let spawned = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&spawned);
        let _playback = Playback::run(true, move || {
            count.fetch_add(1, Ordering::SeqCst);
            None
        });
        thread::sleep(POLL * 2);
        assert_eq!(spawned.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn every_alarm_number_has_a_name() {
        for number in AlarmSound::MIN..=AlarmSound::MAX {
            assert!(!name(AlarmSound::new(number.into())).is_empty());
        }
        // The user's file falls back to the last one rather than panicking.
        assert_eq!(name(AlarmSound::CUSTOM), "Frog");
    }

    #[test]
    fn volume_is_a_fraction_of_full() {
        assert_eq!(scale(Volume::new(100)), "1.00");
        assert_eq!(scale(Volume::new(50)), "0.50");
        assert_eq!(scale(Volume::new(10)), "0.10");
    }

    #[test]
    fn custom_file_is_used_only_when_chosen_and_present() {
        let dir = std::env::temp_dir().join(format!("enitimer-sound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let system = dir.join("system");
        std::fs::create_dir_all(&system).unwrap();
        std::fs::write(system.join("Glass.aiff"), "").unwrap();
        std::fs::write(system.join("Hero.aiff"), "").unwrap();
        let custom = dir.join("alarm.wav");
        std::fs::write(&custom, "").unwrap();

        let chosen = alarm_file(&system, Some(&custom), AlarmSound::CUSTOM);
        assert_eq!(chosen, Some(custom.clone()));
        let hero = alarm_file(&system, Some(&custom), AlarmSound::new(2));
        assert_eq!(hero, Some(system.join("Hero.aiff")));
        // A missing sound falls back to the default one, and no file means none.
        let missing = alarm_file(&system, None, AlarmSound::new(5));
        assert_eq!(missing, Some(system.join("Glass.aiff")));
        assert_eq!(
            alarm_file(&dir.join("none"), None, AlarmSound::new(5)),
            None
        );
        let gone = alarm_file(&system, Some(&dir.join("gone.wav")), AlarmSound::CUSTOM);
        assert_eq!(gone, Some(system.join("Glass.aiff")));

        let _ = std::fs::remove_dir_all(dir);
    }
}
