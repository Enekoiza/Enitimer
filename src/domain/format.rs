//! Text representation of elapsed times.

use std::time::Duration;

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
