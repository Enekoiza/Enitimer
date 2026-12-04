//! Raw form input and its validation.

use std::fmt;
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use super::list::Spec;
use super::repeat::Repeat;

/// What the user has typed. Dates are in local time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Draft {
    Timer {
        name: String,
        hours: u32,
        minutes: u32,
        seconds: u32,
        repeat: Repeat,
    },
    Date {
        name: String,
        year: i16,
        month: i8,
        day: i8,
        hour: i8,
        minute: i8,
        repeat: Repeat,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftError {
    ZeroDuration,
    InvalidDate,
    PastDate,
}

impl fmt::Display for DraftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ZeroDuration => "La duración debe ser mayor que cero.",
            Self::InvalidDate => "La fecha u hora no existe.",
            Self::PastDate => "La fecha ya ha pasado.",
        })
    }
}

impl Draft {
    /// `keep` is the target being edited, which is accepted even if already past.
    pub fn validate(
        &self,
        now: Timestamp,
        zone: &TimeZone,
        keep: Option<Timestamp>,
    ) -> Result<Spec, DraftError> {
        match *self {
            Self::Timer {
                ref name,
                hours,
                minutes,
                seconds,
                repeat,
            } => {
                let total = u64::from(hours) * 3_600 + u64::from(minutes) * 60 + u64::from(seconds);
                if total == 0 {
                    return Err(DraftError::ZeroDuration);
                }
                Ok(Spec::Timer {
                    name: name_or(name, "Temporizador"),
                    duration: Duration::from_secs(total),
                    repeat,
                })
            }
            Self::Date {
                ref name,
                year,
                month,
                day,
                hour,
                minute,
                repeat,
            } => {
                let local = DateTime::new(year, month, day, hour, minute, 0, 0)
                    .map_err(|_| DraftError::InvalidDate)?;
                let target = zone
                    .to_timestamp(local)
                    .map_err(|_| DraftError::InvalidDate)?;
                let written = (zone.to_datetime(target) != local).then_some(local);
                if target <= now && keep != Some(target) {
                    return Err(DraftError::PastDate);
                }
                Ok(Spec::Date {
                    name: name_or(name, "Cuenta atrás"),
                    target,
                    written,
                    repeat,
                })
            }
        }
    }
}

fn name_or(name: &str, fallback: &str) -> String {
    match name.trim() {
        "" => fallback.to_owned(),
        trimmed => trimmed.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Timestamp {
        "2026-01-01T10:00:00Z".parse().unwrap()
    }

    fn timer(name: &str, hours: u32, minutes: u32, seconds: u32) -> Draft {
        Draft::Timer {
            repeat: Repeat::Never,
            name: name.into(),
            hours,
            minutes,
            seconds,
        }
    }

    fn date(name: &str, year: i16, month: i8, day: i8, hour: i8) -> Draft {
        Draft::Date {
            repeat: Repeat::Never,
            name: name.into(),
            year,
            month,
            day,
            hour,
            minute: 0,
        }
    }

    fn validate(draft: &Draft) -> Result<Spec, DraftError> {
        draft.validate(now(), &TimeZone::UTC, None)
    }

    #[test]
    fn rejects_zero_duration() {
        assert_eq!(
            validate(&timer("Pasta", 0, 0, 0)),
            Err(DraftError::ZeroDuration)
        );
        assert_eq!(
            validate(&timer("Pasta", 1, 2, 3)),
            Ok(Spec::Timer {
                repeat: Repeat::Never,
                name: "Pasta".into(),
                duration: Duration::from_secs(3_723),
            })
        );
    }

    #[test]
    fn rejects_invalid_date() {
        assert_eq!(
            validate(&date("Viaje", 2027, 2, 31, 0)),
            Err(DraftError::InvalidDate)
        );
        assert_eq!(
            validate(&date("Viaje", 2027, 2, 1, 24)),
            Err(DraftError::InvalidDate)
        );
    }

    #[test]
    fn rejects_past_date() {
        let past = date("Viaje", 2025, 12, 31, 9);

        assert_eq!(validate(&past), Err(DraftError::PastDate));

        // An unchanged date may be saved again, so that it can be renamed.
        let kept = "2025-12-31T09:00:00Z".parse().unwrap();
        assert!(past.validate(now(), &TimeZone::UTC, Some(kept)).is_ok());
    }

    #[test]
    fn defaults_empty_name() {
        let Ok(Spec::Timer { name, .. }) = validate(&timer("  ", 0, 1, 0)) else {
            panic!("expected a timer");
        };
        assert_eq!(name, "Temporizador");

        let Ok(Spec::Date { name, .. }) = validate(&date("", 2027, 1, 1, 0)) else {
            panic!("expected a date");
        };
        assert_eq!(name, "Cuenta atrás");
    }

    #[test]
    fn converts_local_date_to_utc() {
        let plus_two = TimeZone::fixed(jiff::tz::offset(2));

        let spec = date("Viaje", 2027, 6, 15, 12).validate(now(), &plus_two, None);

        assert_eq!(
            spec,
            Ok(Spec::Date {
                repeat: Repeat::Never,
                name: "Viaje".into(),
                target: "2027-06-15T10:00:00Z".parse().unwrap(),
                written: None,
            })
        );
    }

    #[test]
    fn keeps_a_skipped_time_as_written() {
        let madrid = TimeZone::get("Europe/Madrid").unwrap();
        // 02:30 does not exist in Madrid on 29 March 2026.
        let draft = Draft::Date {
            name: "Basura".into(),
            year: 2026,
            month: 3,
            day: 29,
            hour: 2,
            minute: 30,
            repeat: Repeat::Daily,
        };

        let spec = draft.validate(now(), &madrid, None);

        assert_eq!(
            spec,
            Ok(Spec::Date {
                name: "Basura".into(),
                target: "2026-03-29T01:30:00Z".parse().unwrap(),
                written: Some(jiff::civil::date(2026, 3, 29).at(2, 30, 0, 0)),
                repeat: Repeat::Daily,
            })
        );
    }
}
