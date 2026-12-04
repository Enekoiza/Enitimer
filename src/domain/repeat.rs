//! How a countdown starts again once its alarm is stopped.

use jiff::civil::DateTime;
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
