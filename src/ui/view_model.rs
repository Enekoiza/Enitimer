//! What each countdown looks like in the list, as plain values.

use std::time::Duration;

use jiff::tz::TimeZone;

use crate::domain::countdown::{Countdown, Kind, Now};

/// How the time of a row is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    /// Not running, or snoozed.
    Muted,
    /// Expired.
    Accent,
}

/// The one button at the end of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    None,
    Pause,
    Resume,
    /// Runs a stopped timer.
    Start,
    /// Runs an expired timer again.
    Restart,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: u64,
    pub name: String,
    /// The kind and the length or the date, under the name.
    pub meta: String,
    pub time: String,
    pub tone: Tone,
    pub action: RowAction,
    pub repeats: bool,
    pub is_timer: bool,
    /// A timer that is running, paused or snoozed can be taken back to its start.
    pub can_stop: bool,
    /// The share of a timer already elapsed, from 0 to 1.
    pub progress: Option<f32>,
    /// Whether the progress bar is highlighted: the timer is counting.
    pub progress_active: bool,
}

const MONTHS: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
];

pub fn row(countdown: &Countdown, now: Now, zone: &TimeZone) -> Row {
    let remaining = countdown.remaining(now);
    let is_timer = matches!(countdown.kind(), Kind::Timer { .. });
    let finished = countdown.is_finished();
    let snoozed = countdown.snoozed_until().is_some();

    let (label, detail) = match countdown.kind() {
        Kind::Timer { duration, .. } => ("Temporizador", duration_text(duration)),
        Kind::Date => ("Fecha", date_text(countdown, zone)),
    };
    let label = if finished { "Terminado" } else { label };

    let (time, action, progress) = match countdown.kind() {
        Kind::Timer { duration, .. } => {
            let action = if finished {
                RowAction::Restart
            } else if countdown.is_stopped() {
                RowAction::Start
            } else if countdown.is_paused() {
                RowAction::Resume
            } else {
                RowAction::Pause
            };
            let left = remaining.as_secs_f32() / duration.as_secs_f32().max(f32::EPSILON);
            let progress = if finished { 1.0 } else { 1.0 - left };
            (
                hours_minutes_seconds(remaining),
                action,
                Some(progress.clamp(0.0, 1.0)),
            )
        }
        Kind::Date => (days_hours_minutes(remaining), RowAction::None, None),
    };

    let tone = if snoozed {
        Tone::Muted
    } else if finished {
        Tone::Accent
    } else if countdown.is_paused() || countdown.is_stopped() {
        Tone::Muted
    } else {
        Tone::Normal
    };

    Row {
        id: countdown.id(),
        name: countdown.name().to_owned(),
        meta: format!("{label} · {detail}"),
        time: if snoozed {
            "Pospuesta".to_owned()
        } else {
            time
        },
        tone,
        action,
        repeats: countdown.repeat() != crate::domain::repeat::Repeat::Never,
        is_timer,
        can_stop: is_timer && !countdown.is_stopped() && (!finished || snoozed),
        progress,
        progress_active: countdown.is_counting(),
    }
}

/// `4 min`, `1 h 30 min`: the non-zero units, largest first.
pub fn duration_text(duration: Duration) -> String {
    let total = duration.as_secs();
    let units = [
        (total / 3_600, "h"),
        (total / 60 % 60, "min"),
        (total % 60, "s"),
    ];
    let parts: Vec<String> = units
        .iter()
        .filter(|(amount, _)| *amount > 0)
        .map(|(amount, unit)| format!("{amount} {unit}"))
        .collect();
    parts.join(" ")
}

/// Rounds partial seconds up, so that `00:00:00` is only shown once expired.
fn hours_minutes_seconds(remaining: Duration) -> String {
    let total = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
    format!(
        "{:02}:{:02}:{:02}",
        total / 3_600,
        total / 60 % 60,
        total % 60
    )
}

/// Rounds partial minutes up, so that `0d 00:00` is only shown once expired.
fn days_hours_minutes(remaining: Duration) -> String {
    let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
    let minutes = seconds.div_ceil(60);
    format!(
        "{}d {:02}:{:02}",
        minutes / 1_440,
        minutes / 60 % 24,
        minutes % 60
    )
}

fn date_text(countdown: &Countdown, zone: &TimeZone) -> String {
    let local = zone.to_datetime(countdown.target_utc());
    let month = MONTHS[usize::from(local.month().unsigned_abs()) - 1];
    format!(
        "{} {month}, {:02}:{:02}",
        local.day(),
        local.hour(),
        local.minute()
    )
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use jiff::tz::TimeZone;

    use super::*;
    use crate::domain::countdown::{Countdown, Now};

    const MINUTE: Duration = Duration::from_secs(60);

    /// The same instant on every call, so that fixtures agree with each other.
    fn start() -> Now {
        static MONO: OnceLock<Instant> = OnceLock::new();
        Now {
            mono: *MONO.get_or_init(Instant::now),
            utc: "2026-12-14T00:11:00Z".parse().unwrap(),
        }
    }

    fn later(from: Now, seconds: u64) -> Now {
        let step = Duration::from_secs(seconds);
        Now {
            mono: from.mono + step,
            utc: from.utc + step,
        }
    }

    fn timer(minutes: u64) -> Countdown {
        Countdown::timer(1, "Té".into(), MINUTE * minutes as u32, start())
    }

    fn row_at(countdown: &Countdown, now: Now) -> Row {
        row(countdown, now, &TimeZone::UTC)
    }

    #[test]
    fn date_rounds_up_to_the_minute_so_zero_means_expired() {
        let start = start();
        let soon = Countdown::date(3, "Ya".into(), "2026-12-14T00:12:00Z".parse().unwrap());
        assert_eq!(row_at(&soon, later(start, 1)).time, "0d 00:01"); // 59 s left
        assert_eq!(row_at(&soon, later(start, 60)).time, "0d 00:00"); // expired
        let tomorrow = Countdown::date(4, "Mañana".into(), "2026-12-15T00:11:00Z".parse().unwrap());
        assert_eq!(row_at(&tomorrow, later(start, 30)).time, "1d 00:00"); // 23:59:30 left
    }

    #[test]
    fn running_timer_shows_hours_minutes_seconds() {
        let start = start();
        let countdown = timer(4);

        let row = row_at(&countdown, later(start, 48));

        assert_eq!(row.name, "Té");
        assert_eq!(row.time, "00:03:12");
        assert_eq!(row.meta, "Temporizador · 4 min");
        assert_eq!(row.tone, Tone::Normal);
        assert_eq!(row.action, RowAction::Pause);
    }

    #[test]
    fn running_timer_reports_elapsed_share() {
        let start = start();
        let countdown = timer(4);

        let row = row_at(&countdown, later(start, 48));

        assert!((row.progress.unwrap() - 0.2).abs() < 1e-6);
        assert!(row.progress_active);
    }

    #[test]
    fn paused_timer_is_muted_and_offers_resume() {
        let start = start();
        let mut countdown = timer(25);
        countdown.pause(later(start, 6 * 60 + 20));

        let row = row_at(&countdown, later(start, 3_600));

        assert_eq!(row.time, "00:18:40");
        assert_eq!(row.tone, Tone::Muted);
        assert_eq!(row.action, RowAction::Resume);
        assert!(!row.progress_active);
        assert!((row.progress.unwrap() - 380.0 / 1_500.0).abs() < 1e-6);
    }

    #[test]
    fn stopped_timer_offers_start_with_no_progress() {
        let start = start();
        let mut countdown = timer(4);
        countdown.stop();

        let row = row_at(&countdown, later(start, 100));

        assert_eq!(row.time, "00:04:00");
        assert_eq!(row.tone, Tone::Muted);
        assert_eq!(row.action, RowAction::Start);
        assert_eq!(row.progress, Some(0.0));
    }

    #[test]
    fn finished_timer_is_accented_and_offers_restart() {
        let start = start();
        let mut countdown = timer(45);
        countdown.poll_expired(later(start, 45 * 60));

        let row = row_at(&countdown, later(start, 45 * 60));

        assert_eq!(row.time, "00:00:00");
        assert_eq!(row.meta, "Terminado · 45 min");
        assert_eq!(row.tone, Tone::Accent);
        assert_eq!(row.action, RowAction::Restart);
        assert_eq!(row.progress, Some(1.0));
    }

    #[test]
    fn snoozed_countdown_says_so_and_is_muted() {
        let start = start();
        let mut countdown = timer(1);
        countdown.poll_expired(later(start, 60));
        countdown.snooze(later(start, 60), MINUTE * 5);

        let row = row_at(&countdown, later(start, 61));

        assert_eq!(row.time, "Pospuesta");
        assert_eq!(row.tone, Tone::Muted);
    }

    #[test]
    fn date_shows_days_and_hours_minutes_without_action_or_progress() {
        let start = start();
        let target = "2026-12-24T20:00:00Z".parse().unwrap();
        let countdown = Countdown::date(2, "Nochebuena".into(), target);

        let row = row_at(&countdown, start);

        assert_eq!(row.time, "10d 19:49");
        assert_eq!(row.meta, "Fecha · 24 dic, 20:00");
        assert_eq!(row.tone, Tone::Normal);
        assert_eq!(row.action, RowAction::None);
        assert_eq!(row.progress, None);
    }

    #[test]
    fn date_uses_the_given_time_zone() {
        let start = start();
        let target = "2026-12-24T20:00:00Z".parse().unwrap();
        let countdown = Countdown::date(2, "Nochebuena".into(), target);
        let madrid = TimeZone::get("Europe/Madrid").unwrap();

        let row = row(&countdown, start, &madrid);

        assert_eq!(row.meta, "Fecha · 24 dic, 21:00");
    }

    #[test]
    fn durations_use_the_two_largest_units() {
        assert_eq!(duration_text(Duration::from_secs(45)), "45 s");
        assert_eq!(duration_text(MINUTE * 25), "25 min");
        assert_eq!(duration_text(MINUTE * 90), "1 h 30 min");
        assert_eq!(duration_text(MINUTE * 120), "2 h");
        assert_eq!(duration_text(Duration::from_secs(90)), "1 min 30 s");
    }

    #[test]
    fn partial_seconds_round_up_so_zero_means_expired() {
        let start = start();
        let countdown = timer(1);

        let almost = Now {
            mono: start.mono + Duration::from_millis(59_001),
            utc: start.utc,
        };

        assert_eq!(row_at(&countdown, almost).time, "00:00:01");
        assert_eq!(row_at(&countdown, later(start, 60)).time, "00:00:00");
    }

    #[test]
    fn only_a_timer_that_is_not_stopped_can_be_stopped() {
        let start = start();
        let mut running = timer(4);
        let mut stopped = timer(4);
        stopped.stop();
        let date = Countdown::date(3, "Viaje".into(), start.utc + MINUTE);

        assert!(row_at(&running, start).is_timer);
        assert!(row_at(&running, start).can_stop);
        assert!(!row_at(&stopped, start).can_stop);
        assert!(!row_at(&date, start).is_timer);
        assert!(!row_at(&date, start).can_stop);

        running.poll_expired(later(start, 4 * 60));
        assert!(
            !row_at(&running, later(start, 4 * 60)).can_stop,
            "expired and dismissed"
        );
    }

    #[test]
    fn repeating_countdown_is_flagged() {
        let start = start();
        let mut countdown = timer(25);
        countdown.set_repeat(crate::domain::repeat::Repeat::Restart);

        assert!(row_at(&countdown, start).repeats);
        assert!(!row_at(&timer(25), start).repeats);
    }
}
