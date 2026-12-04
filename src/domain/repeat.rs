//! How a countdown starts again once its alarm is stopped.

use jiff::civil::DateTime;
use jiff::civil::Time;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Never,
    /// A timer runs again for its whole duration.
    Restart,
    /// A date comes round again at the same local time.
    Daily,
    Weekly,
}

impl Repeat {
    /// Days between the occurrences of a repeating date.
    pub fn period_days(self) -> Option<i32> {
        match self {
            Self::Never | Self::Restart => None,
            Self::Daily => Some(1),
            Self::Weekly => Some(7),
        }
    }
}

/// The first occurrence later than `after` of the series that starts at
/// `anchor`, in local time, and comes round every `period` days. Counting from
/// the anchor keeps a time skipped by a clock change from shifting the rest of
/// the series. `None` if it cannot be represented.
pub fn next_occurrence(
    anchor: DateTime,
    period: i32,
    after: Timestamp,
    zone: &TimeZone,
) -> Option<Timestamp> {
    let today = zone.to_datetime(after).date();
    let elapsed = anchor.date().until(today).ok()?.get_days();
    // One period early, as the clocks may put an occurrence on either side.
    let first = (elapsed / period - 1).max(0);

    (first..first.saturating_add(4)).find_map(|round| {
        let days = Span::new().try_days(round.checked_mul(period)?).ok()?;
        let local = anchor.checked_add(days).ok()?;
        zone.to_timestamp(local).ok().filter(|&at| at > after)
    })
}

/// The local date and time, written as `time`, of the occurrence reached at
/// `target`. A time skipped by a clock change is reached later than written,
/// never earlier, so the written date is that day or the one before.
pub fn local_occurrence(time: Time, target: Timestamp, zone: &TimeZone) -> Option<DateTime> {
    let reached = zone.to_datetime(target);
    let written = reached.date().to_datetime(time);
    if written > reached {
        written.yesterday().ok()
    } else {
        Some(written)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::{date, time};

    use super::*;

    fn occurrence(at: Time, target: &str, zone: &str) -> Option<DateTime> {
        let zone = TimeZone::get(zone).unwrap();
        local_occurrence(at, target.parse().unwrap(), &zone)
    }

    #[test]
    fn skipped_time_is_written_as_asked() {
        let local = occurrence(time(2, 30, 0, 0), "2026-03-29T01:30:00Z", "Europe/Madrid");

        assert_eq!(local, Some(date(2026, 3, 29).at(2, 30, 0, 0)));
    }

    #[test]
    fn time_reached_as_written_keeps_its_day() {
        let local = occurrence(time(20, 0, 0, 0), "2026-01-03T20:00:00Z", "UTC");

        assert_eq!(local, Some(date(2026, 1, 3).at(20, 0, 0, 0)));
    }

    #[test]
    fn time_reached_after_midnight_belongs_to_the_day_before() {
        let local = occurrence(time(23, 30, 0, 0), "2026-01-04T00:30:00Z", "UTC");

        assert_eq!(local, Some(date(2026, 1, 3).at(23, 30, 0, 0)));
    }
}
