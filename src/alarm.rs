//! Decides when the alarm sound plays and when it is announced.

/// A sound that repeats until it is stopped.
pub trait Sound {
    fn start(&mut self);
    fn stop(&mut self);
}

pub struct Alarm {
    sound: Box<dyn Sound>,
    playing: bool,
}

impl Alarm {
    pub fn new(sound: Box<dyn Sound>) -> Self {
        Self {
            sound,
            playing: false,
        }
    }

    /// Plays while something is ringing and the PC is not locked.
    pub fn update(&mut self, ringing: bool, locked: bool) {
        let play = ringing && !locked;
        if play == self.playing {
            return;
        }
        self.playing = play;
        if play {
            self.sound.start();
        } else {
            self.sound.stop();
        }
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        self.update(false, false);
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
        fn start(&mut self) {
            self.0.borrow_mut().push("start");
        }

        fn stop(&mut self) {
            self.0.borrow_mut().push("stop");
        }
    }

    fn alarm() -> (Alarm, Calls) {
        let calls = Calls::default();
        (Alarm::new(Box::new(Recorder(Rc::clone(&calls)))), calls)
    }

    #[test]
    fn starts_sound_once_while_ringing() {
        let (mut alarm, calls) = alarm();

        alarm.update(true, false);
        alarm.update(true, false);

        assert_eq!(*calls.borrow(), ["start"]);
    }

    #[test]
    fn stays_silent_while_locked() {
        let (mut alarm, calls) = alarm();

        alarm.update(true, true);
        assert!(calls.borrow().is_empty());

        alarm.update(true, false);
        alarm.update(true, true);
        assert_eq!(*calls.borrow(), ["start", "stop"], "locking silences it");
    }

    #[test]
    fn starts_on_unlock() {
        let (mut alarm, calls) = alarm();
        alarm.update(true, true);

        alarm.update(true, false);

        assert_eq!(*calls.borrow(), ["start"]);
    }

    #[test]
    fn stops_when_nothing_rings() {
        let (mut alarm, calls) = alarm();
        alarm.update(false, false);
        assert!(calls.borrow().is_empty());
        alarm.update(true, false);

        alarm.update(false, false);

        assert_eq!(*calls.borrow(), ["start", "stop"]);
    }

    #[test]
    fn dropping_stops_the_sound() {
        let (mut alarm, calls) = alarm();
        alarm.update(true, false);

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
