//! How long ago something was, and points in UTC.

/// A duration in its largest unit.
pub(crate) fn age(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// How long something takes, with minutes beside hours: 45s, 19m or 1h 04m.
pub(crate) fn span(seconds: u64) -> String {
    match seconds {
        0..3600 => age(seconds),
        3600..86_400 => format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60),
        _ => format!("{}d {:02}h", seconds / 86_400, seconds % 86_400 / 3600),
    }
}

/// How long ago something was. Seconds would change all the time and tell nobody more.
pub(crate) fn ago(seconds: u64) -> String {
    match seconds {
        0..60 => "just now".to_owned(),
        _ => format!("{} ago", age(seconds)),
    }
}

/// Time until a reset, retaining minutes beside hours.
pub(crate) fn until(seconds: u64) -> String {
    match seconds {
        0..3600 => age(seconds),
        3600..86400 => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
        _ => format!("{}d {}h", seconds / 86400, seconds % 86400 / 3600),
    }
}

/// A point in time since 1970, in UTC (`YYYY-MM-DD HH:MM:SS UTC`).
pub(crate) fn utc(seconds: u64) -> String {
    let day_seconds = seconds % 86_400;
    let (hour, minute, second) = (
        day_seconds / 3600,
        day_seconds % 3600 / 60,
        day_seconds % 60,
    );
    let days = seconds / 86_400 + 719_468;
    let era = days / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * march_month + 2) / 5 + 1;
    let month = if march_month < 10 {
        march_month + 3
    } else {
        march_month - 9
    };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

#[cfg(test)]
mod tests {
    use super::{age, ago, span, utc};

    #[test]
    fn a_span_has_two_units_from_an_hour_on() {
        for (seconds, expected) in [
            (45, "45s"),
            (1199, "19m"),
            (3840, "1h 04m"),
            (86_399, "23h 59m"),
            (97_200, "1d 03h"),
        ] {
            assert_eq!(span(seconds), expected);
        }
        assert_eq!((ago(59), ago(60)), ("just now".into(), "1m ago".into()));
    }

    #[test]
    fn utc_formats_epoch_seconds() {
        assert_eq!(utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc(951_827_696), "2000-02-29 12:34:56 UTC");
        assert_eq!(utc(1_798_054_516), "2026-12-23 19:35:16 UTC");
    }

    #[test]
    fn an_age_has_one_unit() {
        for (seconds, expected) in [
            (0, "0s"),
            (59, "59s"),
            (60, "1m"),
            (3599, "59m"),
            (3600, "1h"),
            (86_399, "23h"),
            (86_400, "1d"),
            (604_799, "6d"),
        ] {
            assert_eq!(age(seconds), expected);
        }
    }
}
