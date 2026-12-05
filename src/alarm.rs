//! Decides when the alarm sound plays and when it is announced.

use crate::domain::window::{AlarmSound, Volume};

/// A sound that repeats until it is stopped.
pub trait Sound {
    fn start(&mut self, sound: AlarmSound, volume: Volume);
    fn stop(&mut self);
    /// Plays it once, to let the user hear it.
    fn preview(&mut self, sound: AlarmSound, volume: Volume);
}

pub struct Alarm {
    sound: Box<dyn Sound>,
    playing: bool,
    /// The volume the sound is playing at.
    volume: Volume,
}

impl Alarm {
    pub fn new(sound: Box<dyn Sound>) -> Self {
        Self {
            sound,
            playing: false,
            volume: Volume::default(),
        }
    }

    /// Does nothing while the alarm itself is playing.
    pub fn preview(&mut self, sound: AlarmSound, volume: Volume) {
        if !self.playing {
            self.sound.preview(sound, volume);
        }
    }

    /// Plays while something is ringing and the PC is not locked; a new volume
    /// restarts it.
    pub fn update(&mut self, ringing: bool, locked: bool, sound: AlarmSound, volume: Volume) {
        let play = ringing && !locked;
        if play && self.playing && volume != self.volume {
            self.volume = volume;
            self.sound.start(sound, volume);
            return;
        }
        if play == self.playing {
            return;
        }
        self.playing = play;
        if play {
            self.volume = volume;
            self.sound.start(sound, volume);
        } else {
            self.sound.stop();
        }
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        self.update(false, false, AlarmSound::default(), Volume::default());
    }
}

/// A one-off message from the system.
pub trait Notifier {
    fn notify(&mut self, title: &str, body: &str);
}

/// The title and body announcing the expired countdowns, given as `(id, name)`.
/// Unnamed countdowns are left out of the list; if none has a name, the body
/// says how many ended.
fn toast_text(ringing: &[(u64, &str)]) -> (&'static str, String) {
    let names: Vec<&str> = ringing
        .iter()
        .map(|&(_, name)| name.trim())
        .filter(|name| !name.is_empty())
        .collect();
    let body = if names.is_empty() {
        match ringing.len() {
            1 => "Ha terminado una cuenta atrás".to_owned(),
            n => format!("Han terminado {n} cuentas atrás"),
        }
    } else {
        names.join(", ")
    };
    ("¡Tiempo!", body)
}

/// Announces each alarm once, when it starts to ring.
pub struct Notices {
    notifier: Box<dyn Notifier>,
    announced: Vec<u64>,
}

impl Notices {
    pub fn new(notifier: Box<dyn Notifier>) -> Self {
        Self {
            notifier,
            announced: Vec::new(),
        }
    }

    /// `ringing` holds `(id, name)` pairs. While the PC is locked, new alarms
    /// wait; one that stops ringing, say snoozed, is announced again later.
    pub fn update(&mut self, ringing: &[(u64, &str)], locked: bool) {
        self.announced
            .retain(|id| ringing.iter().any(|(ringing, _)| ringing == id));
        let new = ringing.iter().any(|(id, _)| !self.announced.contains(id));
        if locked || !new {
            return;
        }
        let (title, body) = toast_text(ringing);
        self.notifier.notify(title, &body);
        self.announced = ringing.iter().map(|&(id, _)| id).collect();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    type Calls = Rc<RefCell<Vec<&'static str>>>;

    struct Recorder(Calls);

    impl Sound for Recorder {
        fn start(&mut self, sound: AlarmSound, volume: Volume) {
            self.0.borrow_mut().push(match (sound.get(), volume.get()) {
                (1, 100) => "start",
                (1, 40) => "start at 40",
                _ => "start other",
            });
        }

        fn stop(&mut self) {
            self.0.borrow_mut().push("stop");
        }

        fn preview(&mut self, _sound: AlarmSound, volume: Volume) {
            self.0.borrow_mut().push(match volume.get() {
                40 => "preview at 40",
                _ => "preview",
            });
        }
    }

    fn alarm() -> (Alarm, Calls) {
        let calls = Calls::default();
        (Alarm::new(Box::new(Recorder(Rc::clone(&calls)))), calls)
    }

    #[test]
    fn starts_sound_once_while_ringing() {
        let (mut alarm, calls) = alarm();

        alarm.update(true, false, AlarmSound::default(), Volume::default());
        alarm.update(true, false, AlarmSound::default(), Volume::default());

        assert_eq!(*calls.borrow(), ["start"]);
    }

    #[test]
    fn stays_silent_while_locked() {
        let (mut alarm, calls) = alarm();

        alarm.update(true, true, AlarmSound::default(), Volume::default());
        assert!(calls.borrow().is_empty());

        alarm.update(true, false, AlarmSound::default(), Volume::default());
        alarm.update(true, true, AlarmSound::default(), Volume::default());
        assert_eq!(*calls.borrow(), ["start", "stop"], "locking silences it");
    }

    #[test]
    fn starts_on_unlock() {
        let (mut alarm, calls) = alarm();
        alarm.update(true, true, AlarmSound::default(), Volume::default());

        alarm.update(true, false, AlarmSound::default(), Volume::default());

        assert_eq!(*calls.borrow(), ["start"]);
    }

    #[test]
    fn stops_when_nothing_rings() {
        let (mut alarm, calls) = alarm();
        alarm.update(false, false, AlarmSound::default(), Volume::default());
        assert!(calls.borrow().is_empty());
        alarm.update(true, false, AlarmSound::default(), Volume::default());

        alarm.update(false, false, AlarmSound::default(), Volume::default());

        assert_eq!(*calls.borrow(), ["start", "stop"]);
    }

    #[test]
    fn starts_with_the_chosen_sound() {
        let (mut alarm, calls) = alarm();

        alarm.update(true, false, AlarmSound::new(3), Volume::default());

        assert_eq!(*calls.borrow(), ["start other"]);
    }

    #[test]
    fn alarm_plays_at_the_chosen_volume() {
        let (mut alarm, calls) = alarm();

        alarm.update(true, false, AlarmSound::default(), Volume::new(40));

        assert_eq!(*calls.borrow(), ["start at 40"]);
    }

    #[test]
    fn volume_change_restarts_the_ringing_sound() {
        let (mut alarm, calls) = alarm();
        alarm.update(true, false, AlarmSound::default(), Volume::default());

        alarm.update(true, false, AlarmSound::default(), Volume::new(40));
        alarm.update(true, false, AlarmSound::default(), Volume::new(40));

        assert_eq!(*calls.borrow(), ["start", "start at 40"]);
    }

    #[test]
    fn volume_change_while_silent_does_nothing() {
        let (mut alarm, calls) = alarm();

        alarm.update(false, false, AlarmSound::default(), Volume::new(40));
        alarm.update(true, true, AlarmSound::default(), Volume::new(40));
        assert!(calls.borrow().is_empty());

        alarm.update(true, false, AlarmSound::default(), Volume::new(40));
        assert_eq!(*calls.borrow(), ["start at 40"]);
    }

    #[test]
    fn preview_uses_the_volume() {
        let (mut alarm, calls) = alarm();

        alarm.preview(AlarmSound::default(), Volume::new(40));

        assert_eq!(*calls.borrow(), ["preview at 40"]);
    }

    #[test]
    fn dropping_stops_the_sound() {
        let (mut alarm, calls) = alarm();
        alarm.update(true, false, AlarmSound::default(), Volume::default());

        drop(alarm);

        assert_eq!(*calls.borrow(), ["start", "stop"]);
    }

    #[derive(Default)]
    struct Toasts(Rc<RefCell<Vec<String>>>);

    impl Notifier for Toasts {
        fn notify(&mut self, _title: &str, body: &str) {
            self.0.borrow_mut().push(body.to_owned());
        }
    }

    fn notices() -> (Notices, Rc<RefCell<Vec<String>>>) {
        let toasts = Toasts::default();
        let sent = Rc::clone(&toasts.0);
        (Notices::new(Box::new(toasts)), sent)
    }

    #[test]
    fn notifies_once_per_ring() {
        let (mut notices, sent) = notices();
        notices.update(&[], false);

        notices.update(&[(1, "Pasta")], false);
        notices.update(&[(1, "Pasta")], false);
        assert_eq!(*sent.borrow(), ["Pasta"]);

        notices.update(&[(1, "Pasta"), (2, "Arroz")], false);
        notices.update(&[(2, "Arroz")], false);

        assert_eq!(*sent.borrow(), ["Pasta", "Pasta, Arroz"]);
    }

    #[test]
    fn waits_for_unlock() {
        let (mut notices, sent) = notices();
        notices.update(&[(1, "Pasta")], true);
        assert!(sent.borrow().is_empty());

        notices.update(&[(1, "Pasta")], false);
        notices.update(&[(1, "Pasta")], true);
        notices.update(&[(1, "Pasta")], false);

        assert_eq!(*sent.borrow(), ["Pasta"], "locking again does not repeat");
    }

    #[test]
    fn notifies_again_after_snooze() {
        let (mut notices, sent) = notices();
        notices.update(&[(1, "Pasta")], false);
        notices.update(&[], false);

        notices.update(&[(1, "Pasta")], false);

        assert_eq!(*sent.borrow(), ["Pasta", "Pasta"]);
    }

    #[test]
    fn toast_text_lists_expired_names() {
        let (title, body) = toast_text(&[(1, "Pasta"), (2, ""), (3, "Viaje")]);

        assert_eq!(title, "¡Tiempo!");
        assert_eq!(body, "Pasta, Viaje");
    }

    #[test]
    fn toast_text_counts_unnamed_alarms() {
        let (title, body) = toast_text(&[(1, "")]);

        assert_eq!(title, "¡Tiempo!");
        assert_eq!(body, "Ha terminado una cuenta atrás");

        let (_, body) = toast_text(&[(1, ""), (2, "  ")]);

        assert_eq!(body, "Han terminado 2 cuentas atrás");
    }

    #[test]
    fn toast_text_skips_unnamed_when_some_are_named() {
        let (_, body) = toast_text(&[(1, " Pasta "), (2, "  ")]);

        assert_eq!(body, "Pasta");
    }
}
