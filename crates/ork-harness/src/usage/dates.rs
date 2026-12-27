//! UTC dates in CLI responses. No locale or time-zone database is involved.

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn leap(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

fn month_days(year: u32, month: u32) -> u32 {
    match month {
        2 => {
            if leap(year) {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn stamp(year: u32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> Option<u64> {
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day == 0
        || day > month_days(year, month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let years = |year: u32| {
        let before = u64::from(year - 1);
        before * 365 + before / 4 - before / 100 + before / 400
    };
    let days = years(year) - years(1970);
    let months: u64 = (1..month)
        .map(|month| u64::from(month_days(year, month)))
        .sum();
    Some(
        (days + months + u64::from(day - 1)) * 86400
            + u64::from(hour) * 3600
            + u64::from(minute) * 60
            + u64::from(second),
    )
}

/// An ISO date, or an ISO UTC timestamp (optionally with fractional seconds).
pub(super) fn iso(text: &str) -> Option<u64> {
    let (date, time) = text
        .split_once('T')
        .map_or((text, None), |(d, t)| (d, Some(t)));
    let mut date = date.split('-');
    let (year, month, day) = (
        date.next()?.parse().ok()?,
        date.next()?.parse().ok()?,
        date.next()?.parse().ok()?,
    );
    if date.next().is_some() {
        return None;
    }
    let (hour, minute, second) = match time {
        None => (0, 0, 0),
        Some(time) => {
            let mut parts = time.strip_suffix('Z')?.split(':');
            let hour = parts.next()?.parse().ok()?;
            let minute = parts.next()?.parse().ok()?;
            let second = parts.next()?.split('.').next()?.parse().ok()?;
            if parts.next().is_some() {
                return None;
            }
            (hour, minute, second)
        }
    };
    stamp(year, month, day, hour, minute, second)
}

/// A reset in the words of Claude Code, such as `Jan 2, 2027 at 1am (UTC)`. It leaves out the year while
/// that is the current one, and not every version writes the "at", or the date of a reset today. What
/// is missing is taken from the occurrence nearest to now.
pub(super) fn claude(text: &str, now: u64) -> Option<u64> {
    let mut words = text
        .split(|it: char| it.is_whitespace() || it == ',')
        .filter(|word| !word.is_empty() && *word != "at")
        .peekable();
    let month = words
        .peek()
        .and_then(|word| MONTHS.iter().position(|name| name == word));
    let Some(month) = month else {
        let (hour, minute) = clock(words.next()?)?;
        let time = u64::from(hour) * 3600 + u64::from(minute) * 60;
        let today = now / 86400;
        return (today.saturating_sub(1)..=today + 1)
            .map(|day| day * 86400 + time)
            .min_by_key(|time| time.abs_diff(now));
    };
    let month = u32::try_from(month).ok()? + 1;
    words.next();
    let day = words.next()?.parse().ok()?;
    let named: Option<u32> = words.peek().and_then(|word| word.parse().ok());
    if named.is_some() {
        words.next();
    }
    let (hour, minute) = clock(words.next()?)?;
    if let Some(year) = named {
        return stamp(year, month, day, hour, minute, 0);
    }
    let year =
        (1970..=9999).find(|year| stamp(year + 1, 1, 1, 0, 0, 0).is_none_or(|end| end > now))?;
    (year.saturating_sub(1)..=year + 1)
        .filter_map(|year| stamp(year, month, day, hour, minute, 0))
        .min_by_key(|time| time.abs_diff(now))
}

/// The hour and minute of a time such as `9pm` or `12:05am`.
fn clock(text: &str) -> Option<(u32, u32)> {
    let pm = text.ends_with("pm");
    let text = text.strip_suffix(if pm { "pm" } else { "am" })?;
    let (hour, minute) = text.split_once(':').unwrap_or((text, "0"));
    let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
    ((1..=12).contains(&hour) && minute < 60)
        .then_some((hour % 12 + if pm { 12 } else { 0 }, minute))
}

#[cfg(test)]
mod tests {
    use super::{claude, iso};

    #[test]
    fn utc_dates_validate_the_calendar() {
        assert_eq!(iso("1970-01-01"), Some(0));
        assert_eq!(iso("2000-02-29T12:34:56.123Z"), Some(951_827_696));
        for date in ["2100-02-29", "2028-04-31", "2028-01-01T24:00:00Z", "bad"] {
            assert_eq!(iso(date), None);
        }
    }

    #[test]
    fn a_missing_year_can_be_before_or_after_now() {
        let now = iso("2028-01-01").unwrap();
        assert_eq!(
            claude("Dec 31 at 9pm (UTC)", now),
            iso("2027-12-31T21:00:00Z")
        );
        let now = iso("2027-12-31").unwrap();
        assert_eq!(
            claude("Jan 1 at 12:05am (UTC)", now),
            iso("2028-01-01T00:05:00Z")
        );
        assert_eq!(
            claude("Jan 1 at 12pm (UTC)", now),
            iso("2028-01-01T12:00:00Z")
        );
        assert_eq!(claude("Jan 1 at 13pm (UTC)", now), None);
    }

    #[test]
    fn a_reset_can_name_its_year_or_leave_out_more_than_that() {
        let now = iso("2027-12-27T20:35:00Z").unwrap();
        for (text, expected) in [
            ("Jan 2, 2028 at 1am (UTC)", "2028-01-02T01:00:00Z"),
            ("Dec 27, 2027 at 8:40pm (UTC)", "2027-12-27T20:40:00Z"),
            ("Dec 29, 9pm (UTC)", "2027-12-29T21:00:00Z"),
            ("8:40pm (UTC)", "2027-12-27T20:40:00Z"),
            ("1:10am (UTC)", "2027-12-28T01:10:00Z"),
        ] {
            assert_eq!(claude(text, now), iso(expected), "{text}");
        }
        for text in [
            "", "soon", "Jan 2, 2028", "Feb 30, 2028 at 1am (UTC)", "8:60pm (UTC)",
        ] {
            assert_eq!(claude(text, now), None, "{text}");
        }
    }
}
