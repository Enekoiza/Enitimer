//! Waits for the window to stop moving before its place is written.

use std::time::{Duration, Instant};

/// How long the window has to stay still before its placement is written.
const SETTLE: Duration = Duration::from_millis(500);

/// Delays saving until the window stops moving.
#[derive(Default)]
pub struct Settle(Option<Instant>);

impl Settle {
    pub fn changed(&mut self, now: Instant) {
        self.0 = Some(now);
    }

    /// `true` once per series of changes, when it has been quiet long enough.
    pub fn is_due(&mut self, now: Instant) -> bool {
        let due = self
            .0
            .is_some_and(|changed| now.saturating_duration_since(changed) >= SETTLE);
        if due {
            self.0 = None;
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_once_the_window_settles() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut settle = Settle::default();
        assert!(!settle.is_due(at(0)));

        settle.changed(at(0));
        settle.changed(at(400));

        assert!(!settle.is_due(at(800)), "still moving");
        assert!(settle.is_due(at(900)));
        assert!(!settle.is_due(at(2_000)), "only once");
    }
}
