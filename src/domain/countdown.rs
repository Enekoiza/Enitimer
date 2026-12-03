//! A single countdown: a timer or a countdown to a date.

use std::time::{Duration, Instant};

use jiff::Timestamp;

/// The current time on both clocks, passed in so that logic is testable.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub mono: Instant,
    pub utc: Timestamp,
}

impl Now {
    pub fn read() -> Self {
        Self {
            mono: Instant::now(),
            utc: Timestamp::now(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Runs on the monotonic clock, so system clock changes do not affect it.
    Timer {
        duration: Duration,
        deadline: Instant,
    },
    /// Runs on the system clock.
    Date,
}

#[derive(Clone, Debug)]
pub struct Countdown {
    id: u64,
    name: String,
    kind: Kind,
    target_utc: Timestamp,
    finished: bool,
}

impl Countdown {
    pub fn timer(id: u64, name: String, duration: Duration, now: Now) -> Self {
        Self {
            id,
            name,
            kind: Kind::Timer {
                duration,
                deadline: now.mono + duration,
            },
            target_utc: now.utc.checked_add(duration).unwrap_or(Timestamp::MAX),
            finished: false,
        }
    }

    pub fn date(id: u64, name: String, target_utc: Timestamp) -> Self {
        Self {
            id,
            name,
            kind: Kind::Date,
            target_utc,
            finished: false,
        }
    }

    /// Rebuilds a stored countdown. One that expired in the meantime comes back
    /// finished, so that it is not reported as newly expired.
    pub fn restore(
        id: u64,
        name: String,
        timer_duration: Option<Duration>,
        target_utc: Timestamp,
        finished: bool,
        now: Now,
    ) -> Self {
        let left = time_between(now.utc, target_utc);
        let kind = match timer_duration {
            Some(duration) => Kind::Timer {
                duration,
                deadline: now.mono.checked_add(left).unwrap_or(now.mono),
            },
            None => Kind::Date,
        };

        Self {
            id,
            name,
            kind,
            target_utc,
            finished: finished || left.is_zero(),
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn rename(&mut self, name: String) {
        self.name = name;
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn target_utc(&self) -> Timestamp {
        self.target_utc
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn remaining(&self, now: Now) -> Duration {
        if self.finished {
            return Duration::ZERO;
        }
        match self.kind {
            Kind::Timer { deadline, .. } => deadline.saturating_duration_since(now.mono),
            Kind::Date => time_between(now.utc, self.target_utc),
        }
    }

    /// Returns `true` only on the call that finds the countdown newly expired.
    pub fn poll_expired(&mut self, now: Now) -> bool {
        let expired_now = !self.finished && self.remaining(now).is_zero();
        self.finished |= expired_now;
        expired_now
    }
}

/// Time from `from` until `to`, or zero if `to` is not later.
pub fn time_between(from: Timestamp, to: Timestamp) -> Duration {
    Duration::try_from(to.duration_since(from)).unwrap_or(Duration::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    fn start() -> Now {
        Now {
            mono: Instant::now(),
            utc: "2026-01-01T10:00:00Z".parse().unwrap(),
        }
    }

    /// Moves the two clocks independently.
    fn later(from: Now, mono: u64, utc: u64) -> Now {
        Now {
            mono: from.mono + Duration::from_secs(mono),
            utc: from.utc + Duration::from_secs(utc),
        }
    }

    #[test]
    fn timer_uses_monotonic_clock() {
        let start = start();
        let timer = Countdown::timer(1, "Pasta".into(), MINUTE, start);

        let remaining = timer.remaining(later(start, 10, 3_600));

        assert_eq!(remaining, Duration::from_secs(50));
        assert_eq!(timer.target_utc(), start.utc + MINUTE);
    }

    #[test]
    fn date_follows_system_clock() {
        let start = start();
        let date = Countdown::date(1, "Viaje".into(), start.utc + MINUTE);

        let remaining = date.remaining(later(start, 0, 45));

        assert_eq!(remaining, Duration::from_secs(15));
    }

    #[test]
    fn expires_only_once() {
        let start = start();
        let mut timer = Countdown::timer(1, "Pasta".into(), MINUTE, start);

        assert!(!timer.poll_expired(later(start, 59, 59)));
        assert!(timer.poll_expired(later(start, 60, 60)));
        assert!(!timer.poll_expired(later(start, 61, 61)));
        assert!(timer.is_finished());
        assert_eq!(timer.remaining(start), Duration::ZERO);
    }
}
