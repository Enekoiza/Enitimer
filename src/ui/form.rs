//! The "Nuevo" form as the text its fields hold, and how it becomes a draft.

use std::fmt;

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use crate::domain::countdown::{Countdown, Kind};
use crate::domain::draft::Draft;
use crate::domain::repeat::Repeat;

/// The most hours the duration field takes.
const MAX_HOURS: u32 = 999;
const ONE_DAY_SECS: i64 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormError {
    Duration,
    Date,
    Time,
}

impl fmt::Display for FormError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Duration => "La duración no es válida.",
            Self::Date => "La fecha debe tener el formato dd/mm/aaaa.",
            Self::Time => "La hora debe tener el formato hh:mm.",
        })
    }
}

/// What the fields hold, as typed. Both kinds are kept, so that switching
/// between them loses nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Form {
    /// The countdown being edited, or `None` for a new one.
    pub id: Option<u64>,
    pub is_date: bool,
    pub name: String,
    pub hours: String,
    pub minutes: String,
    pub seconds: String,
    /// `dd/mm/yyyy`.
    pub date: String,
    /// `hh:mm`.
    pub time: String,
    pub repeats: bool,
    /// What a repeating date repeats by, kept while editing.
    pub date_repeat: Repeat,
}

impl Form {
    /// A five-minute timer, with the date set to one day from `now`.
    pub fn new(now: Timestamp, zone: &TimeZone) -> Self {
        let tomorrow = Timestamp::from_second(now.as_second() + ONE_DAY_SECS).unwrap_or(now);
        let mut form = Self {
            hours: "0".into(),
            minutes: "5".into(),
            seconds: "0".into(),
            ..Self::default()
        };
        form.set_date(zone.to_datetime(tomorrow));
        form
    }

    /// The fields of an existing countdown, to change it.
    pub fn from_countdown(countdown: &Countdown, zone: &TimeZone) -> Self {
        let mut form = Self::new(countdown.target_utc(), zone);
        form.id = Some(countdown.id());
        form.name = countdown.name().to_owned();
        match countdown.kind() {
            Kind::Timer { duration, .. } => {
                let total = duration.as_secs();
                form.hours = (total / 3_600).to_string();
                form.minutes = (total / 60 % 60).to_string();
                form.seconds = (total % 60).to_string();
                form.repeats = countdown.repeat() == Repeat::Restart;
            }
            Kind::Date => {
                form.is_date = true;
                form.set_date(countdown.written_local(zone));
                form.repeats = countdown.repeat() != Repeat::Never;
                form.date_repeat = countdown.repeat();
            }
        }
        form
    }

    fn set_date(&mut self, local: DateTime) {
        self.date = format!(
            "{:02}/{:02}/{:04}",
            local.day(),
            local.month(),
            local.year()
        );
        self.time = format!("{:02}:{:02}", local.hour(), local.minute());
    }

    /// Only the fields of the chosen kind are read.
    pub fn draft(&self) -> Result<Draft, FormError> {
        let name = self.name.clone();
        if self.is_date {
            let (day, month, year) = parse_date(&self.date).ok_or(FormError::Date)?;
            let (hour, minute) = parse_time(&self.time).ok_or(FormError::Time)?;
            let repeat = match (self.repeats, self.date_repeat.period_days()) {
                (false, _) => Repeat::Never,
                (true, Some(_)) => self.date_repeat,
                (true, None) => Repeat::Daily,
            };
            Ok(Draft::Date {
                name,
                year,
                month,
                day,
                hour,
                minute,
                repeat,
            })
        } else {
            let hours = number(&self.hours, MAX_HOURS).ok_or(FormError::Duration)?;
            let minutes = number(&self.minutes, 59).ok_or(FormError::Duration)?;
            let seconds = number(&self.seconds, 59).ok_or(FormError::Duration)?;
            Ok(Draft::Timer {
                name,
                hours,
                minutes,
                seconds,
                repeat: if self.repeats {
                    Repeat::Restart
                } else {
                    Repeat::Never
                },
            })
        }
    }
}

/// A blank field is zero.
fn number(text: &str, max: u32) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() {
        return Some(0);
    }
    digits(text, 3).filter(|&value| value <= max)
}

fn digits(text: &str, max_len: usize) -> Option<u32> {
    let valid =
        !text.is_empty() && text.len() <= max_len && text.bytes().all(|byte| byte.is_ascii_digit());
    valid.then(|| text.parse().ok()).flatten()
}

fn parse_date(text: &str) -> Option<(i8, i8, i16)> {
    let mut parts = text.trim().split('/');
    let day = digits(parts.next()?, 2)?;
    let month = digits(parts.next()?, 2)?;
    let year_text = parts.next()?;
    if parts.next().is_some() || year_text.len() != 4 {
        return None;
    }
    let year = digits(year_text, 4)?;
    Some((
        i8::try_from(day).ok()?,
        i8::try_from(month).ok()?,
        i16::try_from(year).ok()?,
    ))
}

fn parse_time(text: &str) -> Option<(i8, i8)> {
    let mut parts = text.trim().split(':');
    let hour = digits(parts.next()?, 2).filter(|&hour| hour < 24)?;
    let minute = digits(parts.next()?, 2).filter(|&minute| minute < 60)?;
    if parts.next().is_some() {
        return None;
    }
    Some((i8::try_from(hour).ok()?, i8::try_from(minute).ok()?))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use jiff::tz::TimeZone;

    use super::*;
    use crate::domain::countdown::Now;
    use crate::domain::list::Countdowns;

    fn timer_form(hours: &str, minutes: &str, seconds: &str) -> Form {
        Form {
            name: "Pomodoro".into(),
            hours: hours.into(),
            minutes: minutes.into(),
            seconds: seconds.into(),
            ..Form::default()
        }
    }

    fn date_form(date: &str, time: &str) -> Form {
        Form {
            is_date: true,
            name: "Nochebuena".into(),
            date: date.into(),
            time: time.into(),
            ..Form::default()
        }
    }

    #[test]
    fn timer_fields_become_a_timer_draft() {
        let draft = timer_form("1", "30", "05").draft().unwrap();

        assert_eq!(
            draft,
            Draft::Timer {
                name: "Pomodoro".into(),
                hours: 1,
                minutes: 30,
                seconds: 5,
                repeat: Repeat::Never,
            }
        );
    }

    #[test]
    fn blank_duration_fields_count_as_zero() {
        let draft = timer_form("", " ", "20").draft().unwrap();

        assert!(matches!(
            draft,
            Draft::Timer {
                hours: 0,
                minutes: 0,
                seconds: 20,
                ..
            }
        ));
    }

    #[test]
    fn duration_fields_reject_what_is_not_a_number_or_out_of_range() {
        for (hours, minutes, seconds) in [
            ("x", "0", "0"),
            ("0", "60", "0"),
            ("0", "0", "-1"),
            ("1000", "0", "0"),
        ] {
            assert_eq!(
                timer_form(hours, minutes, seconds).draft(),
                Err(FormError::Duration),
                "{hours}:{minutes}:{seconds}"
            );
        }
    }

    #[test]
    fn repeating_timer_restarts() {
        let form = Form {
            repeats: true,
            ..timer_form("0", "25", "0")
        };

        assert!(matches!(
            form.draft().unwrap(),
            Draft::Timer {
                repeat: Repeat::Restart,
                ..
            }
        ));
    }

    #[test]
    fn date_fields_become_a_date_draft() {
        let draft = date_form("24/12/2026", "20:00").draft().unwrap();

        assert_eq!(
            draft,
            Draft::Date {
                name: "Nochebuena".into(),
                year: 2026,
                month: 12,
                day: 24,
                hour: 20,
                minute: 0,
                repeat: Repeat::Never,
            }
        );
    }

    #[test]
    fn date_accepts_one_digit_day_month_and_hour() {
        let draft = date_form("4/1/2027", "7:05").draft().unwrap();

        assert!(matches!(
            draft,
            Draft::Date {
                year: 2027,
                month: 1,
                day: 4,
                hour: 7,
                minute: 5,
                ..
            }
        ));
    }

    #[test]
    fn malformed_date_or_time_is_rejected() {
        for date in ["", "2026-12-24", "24/12", "aa/bb/cccc", "24/12/26"] {
            assert_eq!(
                date_form(date, "20:00").draft(),
                Err(FormError::Date),
                "{date}"
            );
        }
        for time in ["", "2000", "20:", "20:60", "24:00", "ab:cd"] {
            assert_eq!(
                date_form("24/12/2026", time).draft(),
                Err(FormError::Time),
                "{time}"
            );
        }
    }

    #[test]
    fn only_the_fields_of_the_chosen_kind_are_checked() {
        let form = Form {
            date: "nonsense".into(),
            ..timer_form("0", "1", "0")
        };

        assert!(form.draft().is_ok());
    }

    #[test]
    fn repeating_date_is_daily_unless_it_already_repeated_otherwise() {
        let daily = Form {
            repeats: true,
            ..date_form("24/12/2026", "20:00")
        };
        let weekly = Form {
            repeats: true,
            date_repeat: Repeat::Weekly,
            ..date_form("24/12/2026", "20:00")
        };
        let off = Form {
            repeats: false,
            date_repeat: Repeat::Weekly,
            ..date_form("24/12/2026", "20:00")
        };

        let repeat = |form: Form| match form.draft().unwrap() {
            Draft::Date { repeat, .. } => repeat,
            Draft::Timer { .. } => unreachable!(),
        };

        assert_eq!(repeat(daily), Repeat::Daily);
        assert_eq!(repeat(weekly), Repeat::Weekly);
        assert_eq!(repeat(off), Repeat::Never);
    }

    #[test]
    fn a_new_form_starts_as_a_five_minute_timer() {
        let now = "2026-12-14T10:00:00Z".parse().unwrap();

        let form = Form::new(now, &TimeZone::UTC);

        assert!(!form.is_date);
        assert_eq!(
            (
                form.hours.as_str(),
                form.minutes.as_str(),
                form.seconds.as_str()
            ),
            ("0", "5", "0")
        );
        assert_eq!(form.date, "15/12/2026");
        assert_eq!(form.time, "10:00");
        assert_eq!(form.id, None);
    }

    fn at(utc: &str) -> Now {
        Now {
            mono: Instant::now(),
            utc: utc.parse().unwrap(),
        }
    }

    #[test]
    fn editing_prefills_a_timer() {
        let now = at("2026-01-01T10:00:00Z");
        let mut timer = Countdown::timer(7, "Pasta".into(), Duration::from_secs(3_723), now);
        timer.set_repeat(Repeat::Restart);

        let form = Form::from_countdown(&timer, &TimeZone::UTC);

        assert_eq!(form.id, Some(7));
        assert!(!form.is_date);
        assert_eq!(form.name, "Pasta");
        assert_eq!(
            (
                form.hours.as_str(),
                form.minutes.as_str(),
                form.seconds.as_str()
            ),
            ("1", "2", "3")
        );
        assert!(form.repeats);
    }

    #[test]
    fn editing_prefills_a_date_in_local_time() {
        let plus_two = TimeZone::fixed(jiff::tz::offset(2));
        let mut date = Countdown::date(2, "Viaje".into(), "2027-06-15T10:30:00Z".parse().unwrap());
        date.set_repeat(Repeat::Weekly);

        let form = Form::from_countdown(&date, &plus_two);

        assert!(form.is_date);
        assert_eq!(form.date, "15/06/2027");
        assert_eq!(form.time, "12:30");
        assert!(form.repeats);
        assert_eq!(form.date_repeat, Repeat::Weekly);
    }

    #[test]
    fn editing_keeps_the_repeat_of_what_it_edits() {
        let now = at("2026-01-01T10:00:00Z");
        let mut timer = Countdown::timer(1, "Pomodoro".into(), Duration::from_secs(60), now);
        timer.set_repeat(Repeat::Restart);
        let mut date = Countdown::date(2, "Basura".into(), now.utc);
        date.set_repeat(Repeat::Weekly);

        let repeat = |countdown| match Form::from_countdown(countdown, &TimeZone::UTC)
            .draft()
            .unwrap()
        {
            Draft::Timer { repeat, .. } | Draft::Date { repeat, .. } => repeat,
        };

        assert_eq!(repeat(&timer), Repeat::Restart);
        assert_eq!(repeat(&date), Repeat::Weekly);
    }

    #[test]
    fn prefills_a_skipped_time_as_written() {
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

        let mut form = Form::from_countdown(list.get(id).unwrap(), &madrid);
        assert_eq!(form.draft().unwrap(), typed);

        form.name = "Reciclaje".into();
        let keep = Some(list.get(id).unwrap().target_utc());
        let spec = form
            .draft()
            .unwrap()
            .validate(now.utc, &madrid, keep)
            .unwrap();
        list.edit(id, spec, now, &madrid);
        let rang = at("2026-03-29T01:30:01Z");
        list.poll_expired(rang);
        assert!(list.dismiss_ringing(rang, &madrid));

        let countdown = list.get(id).unwrap();
        assert_eq!(countdown.target_utc(), at("2026-03-30T00:30:00Z").utc);
        assert_eq!(
            Form::from_countdown(countdown, &madrid).draft().unwrap(),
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
        let mut form = Form::from_countdown(list.get(id).unwrap(), &madrid);
        assert_eq!(
            (form.date.as_str(), form.time.as_str()),
            ("29/03/2026", "02:30")
        );

        form.date_repeat = Repeat::Weekly;
        let spec = form
            .draft()
            .unwrap()
            .validate(now.utc, &madrid, Some(target))
            .unwrap();
        list.edit(id, spec, now, &madrid);
        let rang = at("2026-03-29T01:30:01Z");
        list.poll_expired(rang);
        assert!(list.dismiss_ringing(rang, &madrid));

        let countdown = list.get(id).unwrap();
        assert_eq!(countdown.target_utc(), at("2026-04-05T00:30:00Z").utc);
    }
}
