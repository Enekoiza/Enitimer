//! Contents of the form that creates or edits a countdown.

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};

use crate::domain::countdown::{Countdown, Kind};
use crate::domain::draft::{Draft, DraftError};
use crate::domain::repeat::Repeat;

const ONE_DAY_SECS: i64 = 86_400;
/// The longest duration the form's fields can hold.
const MAX_DURATION_SECS: i64 = 999 * 3_600 + 59 * 60 + 59;
pub const YEARS: std::ops::RangeInclusive<i16> = 1970..=9999;

/// A number of the form that can be stepped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Hours,
    Minutes,
    Seconds,
    Day,
    Month,
    Year,
    Hour,
    Minute,
}

/// Holds the fields of both kinds, so that switching kind loses nothing.
pub struct Editor {
    /// The countdown being edited, or `None` for a new one.
    pub id: Option<u64>,
    pub is_date: bool,
    pub name: String,
    pub hours: u32,
    pub minutes: u32,
    pub seconds: u32,
    pub year: i16,
    pub month: i8,
    pub day: i8,
    pub hour: i8,
    pub minute: i8,
    pub timer_repeats: bool,
    /// Never, daily or weekly.
    pub date_repeat: Repeat,
    pub error: Option<DraftError>,
    /// True until the form is first drawn: the name gets focus then, and Enter
    /// is ignored because it may be the key press that opened the editor.
    pub just_opened: bool,
}

impl Editor {
    /// A five-minute timer, or a date one day from `now`.
    pub fn new(now: Timestamp, zone: &TimeZone) -> Self {
        let tomorrow = Timestamp::from_second(now.as_second() + ONE_DAY_SECS).unwrap_or(now);
        let local = zone.to_datetime(tomorrow);

        Self {
            id: None,
            is_date: false,
            name: String::new(),
            hours: 0,
            minutes: 5,
            seconds: 0,
            year: local.year(),
            month: local.month(),
            day: local.day(),
            hour: local.hour(),
            minute: local.minute(),
            timer_repeats: false,
            date_repeat: Repeat::Never,
            error: None,
            just_opened: true,
        }
    }

    pub fn edit(countdown: &Countdown, zone: &TimeZone) -> Self {
        let mut editor = Self::new(countdown.target_utc(), zone);
        editor.id = Some(countdown.id());
        editor.name = countdown.name().to_owned();
        match countdown.kind() {
            Kind::Timer { .. } => editor.timer_repeats = countdown.repeat() == Repeat::Restart,
            Kind::Date => editor.date_repeat = countdown.repeat(),
        }

        match countdown.kind() {
            Kind::Timer { duration, .. } => {
                let total = duration.as_secs();
                editor.hours = u32::try_from(total / 3_600).unwrap_or(u32::MAX);
                editor.minutes = (total / 60 % 60) as u32;
                editor.seconds = (total % 60) as u32;
            }
            Kind::Date => {
                let local = countdown.written_local(zone);
                editor.is_date = true;
                editor.year = local.year();
                editor.month = local.month();
                editor.day = local.day();
                editor.hour = local.hour();
                editor.minute = local.minute();
            }
        }
        editor
    }

    /// Moves `field` up or down, carrying into the larger fields. A step that
    /// would leave the range of the form changes nothing.
    pub fn step(&mut self, field: Field, steps: i32) {
        let sign = i64::from(steps.signum());
        for _ in 0..steps.unsigned_abs() {
            match field {
                Field::Hours => self.step_duration(sign * 3_600),
                Field::Minutes => self.step_duration(sign * 60),
                Field::Seconds => self.step_duration(sign),
                Field::Day => self.step_date(Span::new().days(sign)),
                Field::Month => self.step_date(Span::new().months(sign)),
                Field::Year => self.step_date(Span::new().years(sign)),
                Field::Hour => self.step_date(Span::new().hours(sign)),
                Field::Minute => self.step_date(Span::new().minutes(sign)),
            }
        }
    }

    fn step_duration(&mut self, seconds: i64) {
        let total = i64::from(self.hours) * 3_600
            + i64::from(self.minutes) * 60
            + i64::from(self.seconds)
            + seconds;
        if (0..=MAX_DURATION_SECS).contains(&total) {
            self.hours = (total / 3_600) as u32;
            self.minutes = (total / 60 % 60) as u32;
            self.seconds = (total % 60) as u32;
        }
    }

    fn step_date(&mut self, span: Span) {
        // A day the month does not have, which can be typed, counts as its last.
        let Ok(first) = Date::new(self.year, self.month, 1) else {
            return;
        };
        let day = self.day.min(first.days_in_month());
        let moved = DateTime::new(self.year, self.month, day, self.hour, self.minute, 0, 0)
            .and_then(|local| local.checked_add(span));
        if let Ok(moved) = moved
            && YEARS.contains(&moved.year())
        {
            self.year = moved.year();
            self.month = moved.month();
            self.day = moved.day();
            self.hour = moved.hour();
            self.minute = moved.minute();
        }
    }

    pub fn draft(&self) -> Draft {
        let name = self.name.clone();
        if self.is_date {
            Draft::Date {
                name,
                year: self.year,
                month: self.month,
                day: self.day,
                hour: self.hour,
                minute: self.minute,
                repeat: self.date_repeat,
            }
        } else {
            Draft::Timer {
                name,
                hours: self.hours,
                minutes: self.minutes,
                seconds: self.seconds,
                repeat: if self.timer_repeats {
                    Repeat::Restart
                } else {
                    Repeat::Never
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::domain::countdown::Now;
    use crate::domain::list::Countdowns;

    #[test]
    fn prefills_from_countdown() {
        let now = Now {
            mono: Instant::now(),
            utc: "2026-01-01T10:00:00Z".parse().unwrap(),
        };
        let plus_two = TimeZone::fixed(jiff::tz::offset(2));

        let timer = Countdown::timer(1, "Pasta".into(), Duration::from_secs(3_723), now);
        assert_eq!(
            Editor::edit(&timer, &plus_two).draft(),
            Draft::Timer {
                name: "Pasta".into(),
                hours: 1,
                minutes: 2,
                seconds: 3,
                repeat: Repeat::Never,
            }
        );

        let date = Countdown::date(2, "Viaje".into(), "2027-06-15T10:30:00Z".parse().unwrap());
        assert_eq!(
            Editor::edit(&date, &plus_two).draft(),
            Draft::Date {
                name: "Viaje".into(),
                year: 2027,
                month: 6,
                day: 15,
                hour: 12,
                minute: 30,
                repeat: Repeat::Never,
            }
        );
    }

    #[test]
    fn editing_keeps_repeat() {
        let now = Now {
            mono: Instant::now(),
            utc: "2026-01-01T10:00:00Z".parse().unwrap(),
        };
        let mut timer = Countdown::timer(1, "Pomodoro".into(), Duration::from_secs(60), now);
        timer.set_repeat(Repeat::Restart);
        let mut date = Countdown::date(2, "Basura".into(), now.utc);
        date.set_repeat(Repeat::Weekly);

        let repeat = |countdown| match Editor::edit(countdown, &TimeZone::UTC).draft() {
            Draft::Timer { repeat, .. } | Draft::Date { repeat, .. } => repeat,
        };

        assert_eq!(repeat(&timer), Repeat::Restart);
        assert_eq!(repeat(&date), Repeat::Weekly);
        let fresh = Editor::new(now.utc, &TimeZone::UTC);
        assert!(matches!(
            fresh.draft(),
            Draft::Timer {
                repeat: Repeat::Never,
                ..
            }
        ));
    }

    #[test]
    fn prefills_a_skipped_time_as_written() {
        let at = |utc: &str| Now {
            mono: Instant::now(),
            utc: utc.parse().unwrap(),
        };
        let madrid = TimeZone::get("Europe/Madrid").unwrap();
        let now = at("2026-03-27T10:00:00Z");
        // 02:30 does not exist in Madrid on 29 March 2026.
        let typed = Draft::Date {
            name: "Basura".into(),
            year: 2026,
            month: 3,
            day: 29,
            hour: 2,
            minute: 30,
            repeat: Repeat::Daily,
        };
        let mut list = Countdowns::default();
        let id = list.add(typed.validate(now.utc, &madrid, None).unwrap(), now);

        let mut editor = Editor::edit(list.get(id).unwrap(), &madrid);
        assert_eq!(editor.draft(), typed);

        editor.name = "Reciclaje".into();
        let keep = Some(list.get(id).unwrap().target_utc());
        let spec = editor.draft().validate(now.utc, &madrid, keep).unwrap();
        list.edit(id, spec, now, &madrid);
        let rang = at("2026-03-29T01:30:01Z");
        list.poll_expired(rang);
        assert!(list.dismiss_ringing(rang, &madrid));

        let countdown = list.get(id).unwrap();
        assert_eq!(countdown.target_utc(), at("2026-03-30T00:30:00Z").utc);
        assert_eq!(
            Editor::edit(countdown, &madrid).draft(),
            Draft::Date {
                name: "Reciclaje".into(),
                year: 2026,
                month: 3,
                day: 30,
                hour: 2,
                minute: 30,
                repeat: Repeat::Daily,
            }
        );
    }

    #[test]
    fn switching_a_skipped_series_to_weekly_keeps_its_time() {
        let at = |utc: &str| Now {
            mono: Instant::now(),
            utc: utc.parse().unwrap(),
        };
        let madrid = TimeZone::get("Europe/Madrid").unwrap();
        let now = at("2026-03-27T10:00:00Z");
        let typed = Draft::Date {
            name: "Basura".into(),
            year: 2026,
            month: 3,
            day: 28,
            hour: 2,
            minute: 30,
            repeat: Repeat::Daily,
        };
        let mut list = Countdowns::default();
        let id = list.add(typed.validate(now.utc, &madrid, None).unwrap(), now);
        let rang = at("2026-03-28T01:30:01Z");
        list.poll_expired(rang);
        assert!(list.dismiss_ringing(rang, &madrid));
        let target = list.get(id).unwrap().target_utc();
        assert_eq!(target, at("2026-03-29T01:30:00Z").utc);

        // 02:30 does not exist in Madrid on 29 March 2026.
        let mut editor = Editor::edit(list.get(id).unwrap(), &madrid);
        assert_eq!((editor.day, editor.hour, editor.minute), (29, 2, 30));

        editor.date_repeat = Repeat::Weekly;
        let spec = editor
            .draft()
            .validate(now.utc, &madrid, Some(target))
            .unwrap();
        list.edit(id, spec, now, &madrid);
        let rang = at("2026-03-29T01:30:01Z");
        list.poll_expired(rang);
        assert!(list.dismiss_ringing(rang, &madrid));

        let countdown = list.get(id).unwrap();
        assert_eq!(countdown.target_utc(), at("2026-04-05T00:30:00Z").utc);
    }

    fn blank() -> Editor {
        Editor::new("2026-01-01T10:00:00Z".parse().unwrap(), &TimeZone::UTC)
    }

    fn duration(editor: &Editor) -> (u32, u32, u32) {
        (editor.hours, editor.minutes, editor.seconds)
    }

    /// An editor holding the given date and time.
    fn dated(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> Editor {
        let mut editor = blank();
        (editor.year, editor.month, editor.day) = (year, month, day);
        (editor.hour, editor.minute) = (hour, minute);
        editor
    }

    fn date_of(editor: &Editor) -> (i16, i8, i8, i8, i8) {
        (
            editor.year,
            editor.month,
            editor.day,
            editor.hour,
            editor.minute,
        )
    }

    #[test]
    fn wheel_carries_between_duration_fields() {
        let mut editor = blank();
        (editor.hours, editor.minutes, editor.seconds) = (0, 59, 59);

        editor.step(Field::Seconds, 1);
        assert_eq!(duration(&editor), (1, 0, 0));
        editor.step(Field::Minutes, -1);
        assert_eq!(duration(&editor), (0, 59, 0));
        editor.step(Field::Minutes, 2);
        assert_eq!(duration(&editor), (1, 1, 0));
        editor.step(Field::Hours, -1);
        assert_eq!(duration(&editor), (0, 1, 0));
    }

    #[test]
    fn wheel_stops_at_duration_limits() {
        let mut editor = blank();
        (editor.hours, editor.minutes, editor.seconds) = (0, 0, 30);
        editor.step(Field::Minutes, -1);
        editor.step(Field::Hours, -1);
        assert_eq!(duration(&editor), (0, 0, 30), "no partial step");

        (editor.hours, editor.minutes, editor.seconds) = (999, 59, 58);
        editor.step(Field::Seconds, 5);
        assert_eq!(duration(&editor), (999, 59, 59));
        editor.step(Field::Hours, 1);
        assert_eq!(duration(&editor), (999, 59, 59));
    }

    #[test]
    fn wheel_rolls_date_over() {
        let mut editor = dated(2026, 12, 31, 23, 59);

        editor.step(Field::Minute, 1);
        assert_eq!(date_of(&editor), (2027, 1, 1, 0, 0));
        editor.step(Field::Hour, -1);
        assert_eq!(date_of(&editor), (2026, 12, 31, 23, 0));
        editor.step(Field::Day, 1);
        assert_eq!(date_of(&editor), (2027, 1, 1, 23, 0));
        editor.step(Field::Month, -1);
        assert_eq!(date_of(&editor), (2026, 12, 1, 23, 0));
        editor.step(Field::Year, 1);
        assert_eq!(date_of(&editor), (2027, 12, 1, 23, 0));

        let mut first = dated(1970, 1, 1, 0, 0);
        first.step(Field::Minute, -1);
        assert_eq!(date_of(&first), (1970, 1, 1, 0, 0), "before the range");
        let mut last = dated(9999, 12, 31, 23, 59);
        last.step(Field::Minute, 1);
        assert_eq!(date_of(&last), (9999, 12, 31, 23, 59), "after the range");
    }

    #[test]
    fn month_step_clamps_the_day() {
        let mut editor = dated(2026, 1, 31, 8, 0);
        editor.step(Field::Month, 1);
        assert_eq!(date_of(&editor), (2026, 2, 28, 8, 0));

        let mut leap = dated(2028, 2, 29, 8, 0);
        leap.step(Field::Year, 1);
        assert_eq!(date_of(&leap), (2029, 2, 28, 8, 0));
    }

    #[test]
    fn invalid_date_is_clamped_first() {
        let mut editor = dated(2027, 2, 31, 8, 0);

        editor.step(Field::Day, 1);

        assert_eq!(date_of(&editor), (2027, 3, 1, 8, 0));
    }
}
