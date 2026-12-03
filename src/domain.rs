//! Time logic, independent of the user interface.

pub mod countdown;
pub mod draft;
pub mod format;
pub mod list;

use std::time::{Duration, Instant};

/// A countdown towards a target instant on the monotonic clock.
pub struct Countdown {
    duration: Duration,
    target: Instant,
    fired: bool,
}

impl Countdown {
    pub fn new(duration: Duration, now: Instant) -> Self {
        Self {
            duration,
            target: now + duration,
            fired: false,
        }
    }

    pub fn target(&self) -> Instant {
        self.target
    }

    pub fn remaining(&self, now: Instant) -> Duration {
        self.target.saturating_duration_since(now)
    }

    /// Returns `true` only on the first call made once the target has been reached.
    pub fn poll_expired(&mut self, now: Instant) -> bool {
        let expired_now = !self.fired && now >= self.target;
        self.fired |= expired_now;
        expired_now
    }

    pub fn restart(&mut self, now: Instant) {
        *self = Self::new(self.duration, now);
    }
}

/// Formats as `MM:SS`, or `HH:MM:SS` from one hour, rounding partial seconds up
/// so that `00:00` is only shown once the countdown has expired.
pub fn format_remaining(remaining: Duration) -> String {
    let total = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
    let (hours, minutes, seconds) = (total / 3_600, total / 60 % 60, total % 60);

    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEN_SECONDS: Duration = Duration::from_secs(10);

    #[test]
    fn target_is_start_plus_duration() {
        let start = Instant::now();
        let countdown = Countdown::new(TEN_SECONDS, start);

        assert_eq!(countdown.target(), start + TEN_SECONDS);
    }

    #[test]
    fn remaining_counts_down_to_target() {
        let start = Instant::now();
        let countdown = Countdown::new(TEN_SECONDS, start);

        let remaining = countdown.remaining(start + Duration::from_secs(4));

        assert_eq!(remaining, Duration::from_secs(6));
    }

    #[test]
    fn remaining_is_zero_after_target() {
        let start = Instant::now();
        let countdown = Countdown::new(TEN_SECONDS, start);

        let remaining = countdown.remaining(start + Duration::from_secs(25));

        assert_eq!(remaining, Duration::ZERO);
    }

    #[test]
    fn does_not_fire_before_target() {
        let start = Instant::now();
        let mut countdown = Countdown::new(TEN_SECONDS, start);

        assert!(!countdown.poll_expired(start + Duration::from_secs(9)));
    }

    #[test]
    fn fires_only_once() {
        let start = Instant::now();
        let mut countdown = Countdown::new(TEN_SECONDS, start);

        assert!(countdown.poll_expired(start + TEN_SECONDS));
        assert!(!countdown.poll_expired(start + Duration::from_secs(11)));
    }

    #[test]
    fn restart_arms_it_again() {
        let start = Instant::now();
        let mut countdown = Countdown::new(TEN_SECONDS, start);
        assert!(countdown.poll_expired(start + TEN_SECONDS));

        let restarted_at = start + Duration::from_secs(20);
        countdown.restart(restarted_at);

        assert_eq!(countdown.remaining(restarted_at), TEN_SECONDS);
        assert!(countdown.poll_expired(restarted_at + TEN_SECONDS));
    }

    #[test]
    fn formats_minutes_and_seconds() {
        assert_eq!(format_remaining(Duration::from_secs(65)), "01:05");
        assert_eq!(format_remaining(Duration::ZERO), "00:00");
    }

    #[test]
    fn formats_hours_when_needed() {
        assert_eq!(format_remaining(Duration::from_secs(3_600)), "01:00:00");
        assert_eq!(format_remaining(Duration::from_secs(3_599)), "59:59");
    }

    #[test]
    fn rounds_partial_seconds_up() {
        assert_eq!(format_remaining(Duration::from_millis(9_001)), "00:10");
        assert_eq!(format_remaining(Duration::from_millis(1)), "00:01");
    }
}
