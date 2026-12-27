//! Dates, read in the local time zone and stored as seconds since 1970.

use chrono::{
    DateTime, Datelike, Duration, FixedOffset, Local, NaiveDate, NaiveDateTime, TimeZone,
};

/// The ISO forms. `0` stands for a digit and `+` for a sign.
const FORMS: [(&str, &str, Zone); 8] = [
    ("0000-00-00", "%Y-%m-%d", Zone::Local),
    ("0000-00-00T00:00", "%Y-%m-%dT%H:%M", Zone::Local),
    ("0000-00-00T00:00:00", "%Y-%m-%dT%H:%M:%S", Zone::Local),
    ("0000-00-00T00:00Z", "%Y-%m-%dT%H:%MZ", Zone::Utc),
    ("0000-00-00T00:00:00Z", "%Y-%m-%dT%H:%M:%SZ", Zone::Utc),
    ("0000-00-00T00:00+00:00", "%Y-%m-%dT%H:%M%:z", Zone::Given),
    (
        "0000-00-00T00:00:00+00:00",
        "%Y-%m-%dT%H:%M:%S%:z",
        Zone::Given,
    ),
    ("00000000T000000Z", "%Y%m%dT%H%M%SZ", Zone::Utc),
];

#[derive(Clone, Copy)]
enum Zone {
    Local,
    Utc,
    Given,
}

const WEEKDAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// The time that `text` names, or `None` for a form that is not supported.
pub fn parse(text: &str, now: DateTime<Local>) -> Option<i64> {
    let today = now.date_naive();
    let next_day = |days: u32| today.checked_add_signed(Duration::days(days.into()));
    let lower = text.to_ascii_lowercase();
    let weekdays: Vec<usize> = (0..WEEKDAYS.len())
        .filter(|&day| text.len() >= 3 && WEEKDAYS[day].starts_with(&lower))
        .collect();
    let local = match text {
        "now" => return Some(now.timestamp()),
        "today" => midnight(today),
        "tomorrow" => midnight(next_day(1)?),
        "eom" => {
            let next = if today.month() == 12 {
                NaiveDate::from_ymd_opt(today.year() + 1, 1, 1)?
            } else {
                NaiveDate::from_ymd_opt(today.year(), today.month() + 1, 1)?
            };
            midnight(next) - Duration::seconds(1)
        }
        "eoy" => midnight(NaiveDate::from_ymd_opt(today.year() + 1, 1, 1)?) - Duration::seconds(1),
        _ if weekdays.len() == 1 => {
            let from = today.weekday().num_days_from_monday();
            let days = (weekdays[0] as u32 + 7 - from) % 7;
            midnight(next_day(if days == 0 { 7 } else { days })?)
        }
        _ => return offset(text, now).or_else(|| iso(text)),
    };
    Some(to_local(local))
}

/// `3d` or `2w`: elapsed time, not calendar days, as the official program counts it.
fn offset(text: &str, now: DateTime<Local>) -> Option<i64> {
    let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (count, unit) = text.split_at(digits);
    let days = match unit {
        "d" | "day" | "days" => 1,
        "w" | "wk" | "wks" | "week" | "weeks" => 7,
        _ => return None,
    };
    if !(1..=4).contains(&digits) {
        return None;
    }
    Some(now.timestamp() + 86_400 * days * count.parse::<i64>().ok()?)
}

fn iso(text: &str) -> Option<i64> {
    let (_, format, zone) = FORMS.iter().find(|(shape, _, _)| {
        shape.len() == text.len()
            && shape.bytes().zip(text.bytes()).all(|(s, t)| match s {
                b'0' => t.is_ascii_digit(),
                b'+' => t == b'+' || t == b'-',
                _ => t == s,
            })
    })?;
    if let Zone::Given = zone {
        let time: DateTime<FixedOffset> = DateTime::parse_from_str(text, format).ok()?;
        return Some(time.timestamp());
    }
    let time = if text.len() == 10 {
        midnight(NaiveDate::parse_from_str(text, format).ok()?)
    } else {
        NaiveDateTime::parse_from_str(text, format).ok()?
    };
    Some(match zone {
        Zone::Utc => time.and_utc().timestamp(),
        _ => to_local(time),
    })
}

fn midnight(date: NaiveDate) -> NaiveDateTime {
    date.and_time(Default::default())
}

/// Of a time that the clocks show twice, the first. One that they skip is read an hour later.
fn to_local(time: NaiveDateTime) -> i64 {
    Local
        .from_local_datetime(&time)
        .earliest()
        .or_else(|| {
            Local
                .from_local_datetime(&(time + Duration::hours(1)))
                .earliest()
        })
        .map_or_else(|| time.and_utc().timestamp(), |t| t.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Local> {
        Local.timestamp_opt(iso(text).unwrap(), 0).unwrap()
    }

    /// The local time that `text` names on Wednesday 2027-01-06 10:20:30.
    fn read(text: &str) -> Option<String> {
        let time = parse(text, at("2027-01-06T10:20:30"))?;
        let time = Local.timestamp_opt(time, 0).unwrap();
        Some(time.format("%Y-%m-%dT%H:%M:%S").to_string())
    }

    #[test]
    fn names_and_offsets() {
        for (text, time) in [
            ("now", "2027-01-06T10:20:30"),
            ("today", "2027-01-06T00:00:00"),
            ("tomorrow", "2027-01-07T00:00:00"),
            ("eom", "2027-01-31T23:59:59"),
            ("eoy", "2027-12-31T23:59:59"),
            ("thu", "2027-01-07T00:00:00"),
            ("Wednesday", "2027-01-13T00:00:00"),
            ("mon", "2027-01-11T00:00:00"),
            ("3d", "2027-01-09T10:20:30"),
            ("2weeks", "2027-01-20T10:20:30"),
            ("2027-03-04T05:06", "2027-03-04T05:06:00"),
        ] {
            assert_eq!(read(text).as_deref(), Some(time), "{text}");
        }
    }

    #[test]
    fn zones() {
        let utc = 1_804_204_800; // 2027-03-05T00:00:00Z
        for text in [
            "2027-03-05T00:00Z",
            "2027-03-05T09:00+09:00",
            "20270305T000000Z",
        ] {
            assert_eq!(iso(text), Some(utc), "{text}");
        }
    }

    #[test]
    fn refused() {
        for text in [
            "later",
            "2027-1-5",
            "2027-13-01",
            "3D",
            "now+3d",
            "1799074800",
            "12345d",
            "d",
            "t",
            "",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
