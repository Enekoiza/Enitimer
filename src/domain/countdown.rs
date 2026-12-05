//! A single countdown: a timer or a countdown to a date.

use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use super::repeat::{self, Repeat};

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
    /// Time left while paused. The deadline and `target_utc` are stale then.
    paused: Option<Duration>,
    /// A timer waiting to be started, with its whole duration to run. The
    /// deadline and `target_utc` are stale then.
    stopped: bool,
    finished: bool,
    /// The alarm for this expiry has already been dismissed by the user.
    fired: bool,
    /// When a snoozed alarm rings again, on the system clock.
    snoozed_until: Option<Timestamp>,
    repeat: Repeat,
    /// The local time a repeating date is counted from, once it has moved on.
    anchor: Option<DateTime>,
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
            paused: None,
            stopped: false,
            finished: false,
            fired: false,
            snoozed_until: None,
            repeat: Repeat::Never,
            anchor: None,
        }
    }

    pub fn date(id: u64, name: String, target_utc: Timestamp) -> Self {
        Self {
            id,
            name,
            kind: Kind::Date,
            target_utc,
            paused: None,
            stopped: false,
            finished: false,
            fired: false,
            snoozed_until: None,
            repeat: Repeat::Never,
            anchor: None,
        }
    }

    /// Rebuilds a stored countdown. One that expired in the meantime comes back
    /// finished, so that it is not reported as newly expired, but still ringing.
    pub fn restore(
        id: u64,
        name: String,
        timer_duration: Option<Duration>,
        target_utc: Timestamp,
        finished: bool,
        fired: bool,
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
            paused: None,
            stopped: false,
            finished: finished || left.is_zero(),
            fired: fired && finished,
            snoozed_until: None,
            repeat: Repeat::Never,
            anchor: None,
        }
    }

    /// Turns a restored timer into a paused one with `left` to run, at most its
    /// duration.
    pub fn restore_paused(&mut self, left: Duration) {
        self.paused = Some(match self.kind {
            Kind::Timer { duration, .. } => left.min(duration),
            Kind::Date => left,
        });
        self.finished = false;
        self.fired = false;
    }

    /// Turns a restored timer into a stopped one. A date is left as it is.
    pub fn restore_stopped(&mut self) {
        if matches!(self.kind, Kind::Timer { .. }) {
            self.stopped = true;
            self.paused = None;
            self.finished = false;
            self.fired = false;
        }
    }

    /// Restores a pending snooze. One already over leaves the alarm ringing.
    pub fn restore_snooze(&mut self, until: Timestamp, now: Now) {
        if self.is_ringing() && until > now.utc {
            self.snoozed_until = Some(until);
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

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    /// Sets the repetition of a countdown just built or restored. A repetition
    /// that does not fit the kind means none. A new one is counted from the
    /// current target.
    pub fn set_repeat(&mut self, repeat: Repeat) {
        let fits = match self.kind {
            Kind::Timer { .. } => repeat == Repeat::Restart,
            Kind::Date => repeat.period_days().is_some(),
        };
        let repeat = if fits { repeat } else { Repeat::Never };
        if repeat != self.repeat {
            self.repeat = repeat;
            self.anchor = None;
        }
    }

    /// Changes the repetition of an existing countdown. Moving between daily and
    /// weekly keeps the local time the series is counted from, so a time moved
    /// by a clock change does not become the new one, but on the day of the
    /// current target, which a weekly series then keeps to.
    pub fn change_repeat(&mut self, repeat: Repeat, zone: &TimeZone) {
        let was_dated = self.repeat.period_days().is_some();
        let anchor = self.anchor;
        self.set_repeat(repeat);
        if was_dated && self.repeat.period_days().is_some() && self.anchor.is_none() {
            self.anchor = anchor
                .and_then(|anchor| repeat::local_occurrence(anchor.time(), self.target_utc, zone));
        }
    }

    pub fn anchor(&self) -> Option<DateTime> {
        self.anchor
    }

    pub fn restore_anchor(&mut self, anchor: DateTime) {
        self.anchor = Some(anchor);
    }

    /// Counts a repeating date from `written`, the local time typed for its
    /// current target when a clock change skips it. `None` counts it from the target.
    pub fn count_from(&mut self, written: Option<DateTime>) {
        self.anchor = written.filter(|_| self.repeat.period_days().is_some());
    }

    /// The local date and time the current target was typed as: the series time
    /// when a clock change skips it, or else the time the target is reached.
    pub fn written_local(&self, zone: &TimeZone) -> DateTime {
        self.anchor
            .and_then(|anchor| repeat::local_occurrence(anchor.time(), self.target_utc, zone))
            .filter(|&written| zone.to_timestamp(written).ok() == Some(self.target_utc))
            .unwrap_or_else(|| zone.to_datetime(self.target_utc))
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

    /// Expired, and the user has neither stopped nor snoozed its alarm.
    pub fn is_ringing(&self) -> bool {
        self.finished && !self.fired && self.snoozed_until.is_none()
    }

    pub fn snoozed_until(&self) -> Option<Timestamp> {
        self.snoozed_until
    }

    /// Dismissed by the user, so it will not ring again.
    pub fn is_fired(&self) -> bool {
        self.fired
    }

    /// Silences the alarm for `delay`. Returns `false` if it was not ringing.
    pub fn snooze(&mut self, now: Now, delay: Duration) -> bool {
        let ringing = self.is_ringing();
        if ringing {
            self.snoozed_until = Some(now.utc.checked_add(delay).unwrap_or(Timestamp::MAX));
        }
        ringing
    }

    /// Stops the alarm, and starts the next round of a repeating countdown.
    /// Returns `false` if it was not ringing.
    pub fn dismiss(&mut self, now: Now, zone: &TimeZone) -> bool {
        let was_ringing = self.is_ringing();
        if was_ringing {
            self.fired = true;
            self.rearm(now, zone);
        }
        was_ringing
    }

    /// Starts the next round of a dismissed countdown, if it repeats. One whose
    /// next round cannot be represented stays dismissed.
    pub fn rearm(&mut self, now: Now, zone: &TimeZone) {
        if !self.fired {
            return;
        }
        if self.repeat == Repeat::Restart {
            self.restart(now);
        } else if let Some(period) = self.repeat.period_days() {
            let anchor = self
                .anchor
                .unwrap_or_else(|| zone.to_datetime(self.target_utc));
            // Never the same occurrence again, even if the clock was set back.
            let after = now.utc.max(self.target_utc);
            if let Some(next) = repeat::next_occurrence(anchor, period, after, zone) {
                self.anchor = Some(anchor);
                self.target_utc = next;
                self.finished = false;
                self.fired = false;
            }
        }
    }

    pub fn remaining(&self, now: Now) -> Duration {
        if self.finished {
            return Duration::ZERO;
        }
        if let Some(left) = self.paused {
            return left;
        }
        if let (true, Kind::Timer { duration, .. }) = (self.stopped, self.kind) {
            return duration;
        }
        match self.kind {
            Kind::Timer { deadline, .. } => deadline.saturating_duration_since(now.mono),
            Kind::Date => time_between(now.utc, self.target_utc),
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused.is_some()
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Whether time is running out: not paused, stopped or expired.
    pub fn is_counting(&self) -> bool {
        !self.finished && !self.stopped && self.paused.is_none()
    }

    /// Whether this is a timer that is still going to ring, or ringing, so that
    /// its duration must not change until it is stopped.
    pub fn duration_locked(&self) -> bool {
        matches!(self.kind, Kind::Timer { .. }) && !self.stopped && !self.fired
    }

    /// Gives a stopped or dismissed timer a new duration, leaving it stopped.
    /// Returns `false`, changing nothing, for anything else.
    pub fn set_duration(&mut self, duration: Duration) -> bool {
        let Kind::Timer { deadline, .. } = self.kind else {
            return false;
        };
        if self.duration_locked() {
            return false;
        }
        self.kind = Kind::Timer { duration, deadline };
        self.stopped = true;
        self.finished = false;
        self.fired = false;
        true
    }

    /// Takes a running, paused or snoozed timer back to its whole duration,
    /// without counting. Returns `false` for anything else.
    pub fn stop(&mut self) -> bool {
        let active = !self.stopped && (!self.finished || self.snoozed_until.is_some());
        if !matches!(self.kind, Kind::Timer { .. }) || !active {
            return false;
        }
        self.stopped = true;
        self.paused = None;
        self.finished = false;
        self.fired = false;
        self.snoozed_until = None;
        true
    }

    /// Freezes a running timer. Returns `false` if there is none to freeze.
    pub fn pause(&mut self, now: Now) -> bool {
        let left = self.remaining(now);
        let running =
            matches!(self.kind, Kind::Timer { .. }) && !self.stopped && self.paused.is_none();
        if !running || left.is_zero() {
            return false;
        }
        self.paused = Some(left);
        true
    }

    /// Returns `false` if it was not paused, or if the deadline cannot be
    /// represented.
    pub fn resume(&mut self, now: Now) -> bool {
        let Kind::Timer { duration, .. } = self.kind else {
            return false;
        };
        let Some(left) = self.paused else {
            return false;
        };
        if !self.run_for(duration, left, now) {
            return false;
        }
        self.paused = None;
        true
    }

    /// Runs a timer again for its whole duration. Returns `false` for a date, or
    /// if the deadline cannot be represented.
    pub fn restart(&mut self, now: Now) -> bool {
        let Kind::Timer { duration, .. } = self.kind else {
            return false;
        };
        if !self.run_for(duration, duration, now) {
            return false;
        }
        self.paused = None;
        self.stopped = false;
        self.finished = false;
        self.fired = false;
        self.snoozed_until = None;
        true
    }

    /// Returns `false`, changing nothing, if the deadline is out of range.
    fn run_for(&mut self, duration: Duration, left: Duration, now: Now) -> bool {
        let Some(deadline) = now.mono.checked_add(left) else {
            return false;
        };
        self.kind = Kind::Timer { duration, deadline };
        self.target_utc = now.utc.checked_add(left).unwrap_or(Timestamp::MAX);
        true
    }

    /// Returns `true` only on the call that finds the countdown newly expired,
    /// or its snooze over.
    pub fn poll_expired(&mut self, now: Now) -> bool {
        if self.snoozed_until.is_some_and(|until| until <= now.utc) {
            self.snoozed_until = None;
            return true;
        }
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

    #[test]
    fn expiry_starts_ringing() {
        let start = start();
        let mut timer = Countdown::timer(1, "Pasta".into(), MINUTE, start);
        assert!(!timer.is_ringing());

        timer.poll_expired(later(start, 60, 60));

        assert!(timer.is_ringing());
    }

    #[test]
    fn dismiss_stops_ringing() {
        let start = start();
        let mut timer = Countdown::timer(1, "Pasta".into(), MINUTE, start);
        assert!(
            !timer.dismiss(start, &TimeZone::UTC),
            "nothing to dismiss while running"
        );
        timer.poll_expired(later(start, 60, 60));

        assert!(timer.dismiss(start, &TimeZone::UTC));

        assert!(!timer.is_ringing());
        assert!(timer.is_finished());
        assert!(!timer.dismiss(start, &TimeZone::UTC));
    }

    #[test]
    fn restore_past_due_is_ringing() {
        let start = start();
        let past = start.utc - MINUTE;

        let date = Countdown::restore(1, "Viaje".into(), None, past, false, false, start);

        assert!(date.is_ringing());
    }

    #[test]
    fn restore_dismissed_stays_silent() {
        let start = start();
        let past = start.utc - MINUTE;

        let date = Countdown::restore(1, "Viaje".into(), None, past, true, true, start);

        assert!(date.is_finished());
        assert!(!date.is_ringing());
    }

    #[test]
    fn pause_freezes_remaining() {
        let start = start();
        let mut timer = Countdown::timer(1, "Pasta".into(), MINUTE, start);

        assert!(timer.pause(later(start, 10, 10)));

        assert!(timer.is_paused());
        assert_eq!(
            timer.remaining(later(start, 500, 500)),
            Duration::from_secs(50)
        );
        assert!(!timer.pause(later(start, 20, 20)), "already paused");
    }

    #[test]
    fn resume_continues_from_remaining() {
        let start = start();
        let mut timer = Countdown::timer(1, "Pasta".into(), MINUTE, start);
        assert!(!timer.resume(start), "nothing to resume");
        timer.pause(later(start, 10, 10));

        assert!(timer.resume(later(start, 100, 100)));

        assert!(!timer.is_paused());
        assert_eq!(
            timer.remaining(later(start, 120, 120)),
            Duration::from_secs(30)
        );
        assert_eq!(timer.target_utc(), start.utc + Duration::from_secs(150));
    }

    #[test]
    fn restart_runs_full_duration_and_clears_alarm() {
        let start = start();
        let mut timer = Countdown::timer(1, "Pasta".into(), MINUTE, start);
        timer.poll_expired(later(start, 60, 60));

        assert!(timer.restart(later(start, 70, 70)));

        assert!(!timer.is_finished());
        assert!(!timer.is_ringing());
        assert_eq!(timer.remaining(later(start, 70, 70)), MINUTE);

        timer.pause(later(start, 80, 80));
        assert!(timer.restart(later(start, 90, 90)));
        assert!(!timer.is_paused());
        assert_eq!(timer.remaining(later(start, 90, 90)), MINUTE);
    }

    #[test]
    fn date_cannot_be_paused() {
        let start = start();
        let mut date = Countdown::date(1, "Viaje".into(), start.utc + MINUTE);

        assert!(!date.pause(start));
        assert!(!date.restart(start));
        assert!(!date.is_paused());
    }

    fn expired_timer(start: Now) -> Countdown {
        let mut timer = Countdown::timer(1, "Pasta".into(), MINUTE, start);
        timer.poll_expired(later(start, 60, 60));
        timer
    }

    #[test]
    fn snooze_silences_until_due() {
        let start = start();
        let mut timer = expired_timer(start);

        assert!(timer.snooze(later(start, 70, 70), 5 * MINUTE));

        assert!(!timer.is_ringing());
        assert!(timer.is_finished());
        assert_eq!(
            timer.snoozed_until(),
            Some(start.utc + Duration::from_secs(370))
        );
        assert!(!timer.poll_expired(later(start, 369, 369)));
        assert!(!timer.snooze(later(start, 80, 80), MINUTE), "not ringing");
    }

    #[test]
    fn snooze_expiry_rings_again() {
        let start = start();
        let mut timer = expired_timer(start);
        timer.snooze(later(start, 60, 60), MINUTE);

        assert!(timer.poll_expired(later(start, 120, 120)));

        assert!(timer.is_ringing());
        assert_eq!(timer.snoozed_until(), None);
        assert!(!timer.poll_expired(later(start, 121, 121)));
    }

    #[test]
    fn dismiss_clears_snooze() {
        let start = start();
        let mut timer = expired_timer(start);
        timer.snooze(later(start, 60, 60), MINUTE);
        assert!(
            !timer.dismiss(start, &TimeZone::UTC),
            "silent while snoozed"
        );
        timer.poll_expired(later(start, 120, 120));

        assert!(timer.dismiss(start, &TimeZone::UTC));

        assert_eq!(timer.snoozed_until(), None);
        assert!(!timer.poll_expired(later(start, 600, 600)));
    }

    /// A stored timer, with a duration no `add` form would accept if need be.
    fn stored_timer(duration: Duration, finished: bool, start: Now) -> Countdown {
        Countdown::restore(
            1,
            "Pasta".into(),
            Some(duration),
            start.utc + MINUTE,
            finished,
            false,
            start,
        )
    }

    #[test]
    fn restore_paused_caps_at_duration() {
        let start = start();
        let mut timer = stored_timer(MINUTE, false, start);

        timer.restore_paused(Duration::from_secs(u64::MAX));

        assert_eq!(timer.remaining(start), MINUTE);
        assert!(timer.resume(start));
        assert_eq!(timer.remaining(start), MINUTE);
    }

    #[test]
    fn restart_beyond_clock_range_changes_nothing() {
        let start = start();
        let mut timer = stored_timer(Duration::from_secs(u64::MAX), true, start);

        assert!(!timer.restart(start));

        assert!(timer.is_finished());
        assert!(timer.is_ringing());
    }

    #[test]
    fn resume_beyond_clock_range_stays_paused() {
        let start = start();
        let huge = Duration::from_secs(u64::MAX);
        let mut timer = stored_timer(huge, false, start);
        timer.restore_paused(huge);

        assert!(!timer.resume(start));

        assert!(timer.is_paused());
        assert_eq!(timer.remaining(start), huge);
    }

    #[test]
    fn stop_returns_to_full_duration() {
        let start = start();
        let mut running = Countdown::timer(1, "Pasta".into(), MINUTE, start);
        let mut paused = running.clone();
        paused.pause(later(start, 10, 10));

        for timer in [&mut running, &mut paused] {
            assert!(timer.stop());

            assert!(timer.is_stopped());
            assert!(!timer.is_paused());
            assert_eq!(timer.remaining(later(start, 500, 500)), MINUTE);
            assert!(!timer.stop(), "already stopped");
            assert!(!timer.pause(start));
            assert!(!timer.resume(start));
        }
    }

    #[test]
    fn stop_cancels_a_snooze() {
        let start = start();
        let mut timer = expired_timer(start);
        timer.snooze(later(start, 60, 60), MINUTE);

        assert!(timer.stop());

        assert_eq!(timer.snoozed_until(), None);
        assert!(!timer.is_finished());
        assert!(!timer.poll_expired(later(start, 600, 600)));
        assert!(!timer.is_ringing());
    }

    #[test]
    fn stopped_timer_never_expires() {
        let start = start();
        let mut timer = Countdown::timer(1, "Pasta".into(), MINUTE, start);
        timer.stop();

        assert!(!timer.poll_expired(later(start, 3_600, 3_600)));

        assert!(!timer.is_finished());
        assert!(!timer.is_ringing());
    }

    #[test]
    fn stop_ignores_dates_and_finished() {
        let start = start();
        let mut date = Countdown::date(1, "Viaje".into(), start.utc + MINUTE);
        let mut ringing = expired_timer(start);
        let mut dismissed = expired_timer(start);
        dismissed.dismiss(start, &TimeZone::UTC);

        assert!(!date.stop());
        assert!(!ringing.stop());
        assert!(!dismissed.stop());
        assert!(ringing.is_ringing());
    }

    #[test]
    fn restart_starts_a_stopped_timer() {
        let start = start();
        let mut timer = Countdown::timer(1, "Pasta".into(), MINUTE, start);
        timer.stop();

        assert!(timer.restart(later(start, 100, 100)));

        assert!(!timer.is_stopped());
        assert_eq!(
            timer.remaining(later(start, 120, 120)),
            Duration::from_secs(40)
        );
    }
}
