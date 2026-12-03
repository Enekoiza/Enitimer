//! Decides when the alarm sound plays.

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
}
