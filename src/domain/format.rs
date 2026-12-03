//! Text representation of remaining and elapsed times.

use std::time::Duration;

/// Formats as `MM:SS`, `HH:MM:SS` from one hour, or `D d HH:MM:SS` from one day,
/// rounding partial seconds up so that `00:00` is only shown once expired.
pub fn format_remaining(remaining: Duration) -> String {
    let total = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
    let (days, hours) = (total / 86_400, total / 3_600 % 24);
    let (minutes, seconds) = (total / 60 % 60, total % 60);

    if days > 0 {
        format!("{days} d {hours:02}:{minutes:02}:{seconds:02}")
    } else if hours > 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// How long ago a countdown expired, in the two largest units.
pub fn format_elapsed(elapsed: Duration) -> String {
    let total = elapsed.as_secs();
    let (days, hours) = (total / 86_400, total / 3_600 % 24);
    let minutes = total / 60 % 60;

    if days > 0 {
        format!("Venció hace {days} d {hours} h")
    } else if hours > 0 {
        format!("Venció hace {hours} h {minutes} min")
    } else if minutes > 0 {
        format!("Venció hace {minutes} min")
    } else if total > 0 {
        format!("Venció hace {total} s")
    } else {
        "Acaba de vencer".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formatted(seconds: u64) -> String {
        format_remaining(Duration::from_secs(seconds))
    }

    #[test]
    fn formats_days_when_needed() {
        assert_eq!(
            formatted(2 * 86_400 + 3 * 3_600 + 4 * 60 + 5),
            "2 d 03:04:05"
        );
        assert_eq!(formatted(86_400), "1 d 00:00:00");
    }

    #[test]
    fn keeps_short_formats() {
        assert_eq!(formatted(0), "00:00");
        assert_eq!(formatted(65), "01:05");
        assert_eq!(formatted(3_600), "01:00:00");
        assert_eq!(formatted(86_399), "23:59:59");
        assert_eq!(format_remaining(Duration::from_millis(9_001)), "00:10");
    }

    #[test]
    fn formats_time_since_expiry() {
        let since = |seconds| format_elapsed(Duration::from_secs(seconds));

        assert_eq!(since(0), "Acaba de vencer");
        assert_eq!(since(42), "Venció hace 42 s");
        assert_eq!(since(5 * 60 + 30), "Venció hace 5 min");
        assert_eq!(since(2 * 3_600 + 5 * 60), "Venció hace 2 h 5 min");
        assert_eq!(since(3 * 86_400 + 4 * 3_600), "Venció hace 3 d 4 h");
    }
}
