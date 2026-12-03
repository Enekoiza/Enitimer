//! One background thread that wakes the UI when a countdown expires, so that
//! expiry does not depend on repaints.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use crate::domain::countdown::{Now, time_between};
use crate::domain::list::Deadlines;

/// Longest sleep before the clocks are read again, which covers the PC being
/// suspended and the system clock being changed.
const MAX_WAIT: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Idle,
    Wait(Duration),
    Due,
}

fn step(deadlines: Deadlines, now: Now) -> Step {
    let mono = deadlines
        .mono
        .map(|deadline| deadline.saturating_duration_since(now.mono));
    let utc = deadlines.utc.map(|target| time_between(now.utc, target));

    match mono.into_iter().chain(utc).min() {
        None => Step::Idle,
        Some(Duration::ZERO) => Step::Due,
        Some(left) => Step::Wait(left.min(MAX_WAIT)),
    }
}

/// Handle to the background thread, which ends when this is dropped.
pub struct Scheduler {
    sender: Sender<Deadlines>,
    /// What the thread was last given, as far as this side knows.
    last: Deadlines,
    /// Set by the thread when it fires and drops its deadlines.
    forgotten: Arc<AtomicBool>,
}

impl Scheduler {
    /// `on_due` runs once for each scheduled set of deadlines that is reached.
    pub fn spawn(on_due: impl Fn() + Send + 'static) -> Self {
        let (sender, receiver) = mpsc::channel();
        let forgotten = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&forgotten);

        thread::spawn(move || {
            let mut deadlines = Deadlines::default();
            loop {
                let received = match step(deadlines, Now::read()) {
                    Step::Idle => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Step::Wait(wait) => receiver.recv_timeout(wait),
                    Step::Due => {
                        deadlines = Deadlines::default();
                        flag.store(true, Ordering::SeqCst);
                        on_due();
                        continue;
                    }
                };
                match received {
                    Ok(new) => deadlines = new,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });

        Self {
            sender,
            last: Deadlines::default(),
            forgotten,
        }
    }

    /// Replaces whatever was scheduled before. Unchanged deadlines are not
    /// sent again unless the thread has fired since.
    pub fn schedule(&mut self, deadlines: Deadlines) {
        if self.needs_send(deadlines) {
            // Sending only fails if the thread has panicked, and then there is
            // nothing left to wake.
            let _ = self.sender.send(deadlines);
        }
    }

    /// Whether `deadlines` must be sent: they changed, or the thread fired and
    /// dropped the previous ones (resending is what keeps a wake-up from being
    /// lost when the UI does not yet see the countdown as expired).
    fn needs_send(&mut self, deadlines: Deadlines) -> bool {
        let forgotten = self.forgotten.swap(false, Ordering::SeqCst);
        let changed = deadlines != self.last;
        self.last = deadlines;
        forgotten || changed
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, Receiver};
    use std::time::Instant;

    use super::*;

    fn now() -> Now {
        Now {
            mono: Instant::now(),
            utc: "2026-01-01T10:00:00Z".parse().unwrap(),
        }
    }

    fn in_mono(duration: Duration) -> Deadlines {
        Deadlines {
            mono: Some(Instant::now() + duration),
            utc: None,
        }
    }

    fn spawn() -> (Scheduler, Receiver<()>) {
        let (signal, signals) = mpsc::channel();
        let scheduler = Scheduler::spawn(move || {
            let _ = signal.send(());
        });
        (scheduler, signals)
    }

    #[test]
    fn waits_until_deadline() {
        let now = now();
        let soon = Duration::from_millis(400);
        let sooner = Duration::from_millis(300);
        let mut deadlines = Deadlines {
            mono: Some(now.mono + soon),
            utc: None,
        };

        assert_eq!(step(deadlines, now), Step::Wait(soon));

        deadlines.utc = Some(now.utc + sooner);

        assert_eq!(step(deadlines, now), Step::Wait(sooner));
        assert_eq!(step(Deadlines::default(), now), Step::Idle);
    }

    #[test]
    fn caps_wait_at_one_second() {
        let now = now();
        let deadlines = Deadlines {
            mono: Some(now.mono + Duration::from_secs(3_600)),
            utc: Some(now.utc + Duration::from_secs(3_600)),
        };

        assert_eq!(step(deadlines, now), Step::Wait(Duration::from_secs(1)));
    }

    #[test]
    fn signals_due_deadline() {
        let (mut scheduler, signals) = spawn();
        let deadlines = in_mono(Duration::from_millis(30));

        scheduler.schedule(deadlines);

        assert!(signals.recv_timeout(Duration::from_secs(5)).is_ok());
        assert!(Instant::now() >= deadlines.mono.unwrap());
        // Signalled once, not over and over.
        assert!(signals.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn picks_up_new_deadline() {
        let (mut scheduler, signals) = spawn();
        scheduler.schedule(in_mono(Duration::from_secs(3_600)));

        scheduler.schedule(in_mono(Duration::from_millis(30)));

        assert!(signals.recv_timeout(Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn skips_unchanged_deadlines() {
        let (mut scheduler, _signals) = spawn();
        let far = in_mono(Duration::from_secs(3_600));

        assert!(!scheduler.needs_send(Deadlines::default()));
        assert!(scheduler.needs_send(far));
        assert!(!scheduler.needs_send(far));
        assert!(scheduler.needs_send(Deadlines::default()));
    }

    #[test]
    fn resends_unchanged_deadlines_after_they_fire() {
        let (mut scheduler, signals) = spawn();
        let deadlines = in_mono(Duration::from_millis(30));

        scheduler.schedule(deadlines);
        assert!(signals.recv_timeout(Duration::from_secs(5)).is_ok());

        scheduler.schedule(deadlines);
        assert!(signals.recv_timeout(Duration::from_secs(5)).is_ok());
    }
}
