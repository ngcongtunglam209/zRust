//! Times and days as shown in the inbox and in conversations.

use chrono::{DateTime, Datelike, Days, TimeZone};

fn at<Tz: TimeZone>(ts_ms: i64, now: &DateTime<Tz>) -> Option<DateTime<Tz>> {
    let time = DateTime::from_timestamp_millis(ts_ms).filter(|_| ts_ms > 0)?;
    Some(time.with_timezone(&now.timezone()))
}

/// Like `09:05`, or empty when the time is unknown.
pub fn clock<Tz: TimeZone>(ts_ms: i64, now: &DateTime<Tz>) -> String {
    at(ts_ms, now)
        .map_or_else(String::new, |time| time.naive_local().format("%H:%M").to_string())
}

/// `Today`, `Yesterday` or the date, or empty when the time is unknown.
// shortcut: `Today` stays until the messages are loaded again, refresh at midnight if that is noticed.
pub fn day<Tz: TimeZone>(ts_ms: i64, now: &DateTime<Tz>) -> String {
    let Some(date) = at(ts_ms, now).map(|time| time.date_naive()) else {
        return String::new();
    };
    let today = now.date_naive();
    if date == today {
        "Today".to_string()
    } else if Some(date) == today.checked_sub_days(Days::new(1)) {
        "Yesterday".to_string()
    } else {
        date.format("%d/%m/%Y").to_string()
    }
}

/// Short form for the inbox: the time today, otherwise the day.
pub fn inbox<Tz: TimeZone>(ts_ms: i64, now: &DateTime<Tz>) -> String {
    let day = day(ts_ms, now);
    if day == "Today" {
        clock(ts_ms, now)
    } else {
        // The year only matters for another year.
        day.strip_suffix(&format!("/{}", now.year())).unwrap_or(&day).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    #[test]
    fn days_follow_the_local_midnight() {
        let zone = FixedOffset::east_opt(7 * 3600).unwrap();
        let ms = |year, month, day, hour, minute| {
            zone.with_ymd_and_hms(year, month, day, hour, minute, 0).unwrap().timestamp_millis()
        };
        let now = zone.with_ymd_and_hms(2027, 1, 1, 6, 30, 0).unwrap();
        // Still the day before in UTC.
        assert_eq!(day(ms(2027, 1, 1, 0, 5), &now), "Today");
        assert_eq!(inbox(ms(2027, 1, 1, 0, 5), &now), "00:05");
        assert_eq!(inbox(ms(2026, 12, 31, 23, 59), &now), "Yesterday");
        assert_eq!(clock(ms(2026, 12, 31, 23, 59), &now), "23:59");
        assert_eq!(day(ms(2026, 12, 30, 9, 0), &now), "30/12/2026");
        assert_eq!(inbox(ms(2026, 12, 30, 9, 0), &now), "30/12/2026");
        let later = zone.with_ymd_and_hms(2027, 3, 1, 8, 0, 0).unwrap();
        assert_eq!(inbox(ms(2027, 1, 5, 9, 0), &later), "05/01");
        assert_eq!((clock(0, &now), day(0, &now), inbox(0, &now)), Default::default());
    }
}
