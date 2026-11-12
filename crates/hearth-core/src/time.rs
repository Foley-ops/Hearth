//! Time helpers. Storage is UTC (ISO-8601 text); display and recurrence math use the
//! household time zone (IANA name).

use chrono::{
    DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc,
    Weekday,
};
use chrono_tz::Tz;

use crate::{CoreError, CoreResult};

pub type UtcTime = DateTime<Utc>;

/// Current time in UTC.
pub fn now_utc() -> UtcTime {
    Utc::now()
}

/// Current time as stored text.
pub fn now_iso() -> String {
    format_iso(now_utc())
}

/// Format a UTC timestamp as ISO-8601 with `Z` and second precision.
pub fn format_iso(t: UtcTime) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Parse an ISO-8601 / RFC 3339 timestamp into UTC.
pub fn parse_iso(s: &str) -> CoreResult<UtcTime> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|_| CoreError::invalid("timestamp", format!("not an ISO-8601 timestamp: {s}")))
}

/// Parse a `YYYY-MM-DD` date.
pub fn parse_date(s: &str) -> CoreResult<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map_err(|_| CoreError::invalid("date", format!("not a YYYY-MM-DD date: {s}")))
}

pub fn format_date(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Parse `HH:MM`.
pub fn parse_hm(s: &str) -> CoreResult<NaiveTime> {
    NaiveTime::parse_from_str(s, "%H:%M")
        .map_err(|_| CoreError::invalid("time", format!("not an HH:MM time: {s}")))
}

/// Parse an IANA time-zone name.
pub fn parse_tz(name: &str) -> CoreResult<Tz> {
    name.parse::<Tz>()
        .map_err(|_| CoreError::invalid("timezone", format!("unknown time zone: {name}")))
}

/// UTC instant to local wall-clock time in `tz`.
pub fn to_local(t: UtcTime, tz: Tz) -> NaiveDateTime {
    t.with_timezone(&tz).naive_local()
}

/// The household-local calendar date of a UTC instant.
pub fn local_date(t: UtcTime, tz: Tz) -> NaiveDate {
    to_local(t, tz).date()
}

/// Local wall-clock time in `tz` to UTC. Gaps (spring forward) resolve to the next valid
/// instant; ambiguous times (fall back) take the earlier one.
pub fn local_to_utc(local: NaiveDateTime, tz: Tz) -> UtcTime {
    match tz.from_local_datetime(&local) {
        LocalResult::Single(t) => t.with_timezone(&Utc),
        LocalResult::Ambiguous(a, _) => a.with_timezone(&Utc),
        LocalResult::None => {
            let shifted = local + Duration::hours(1);
            match tz.from_local_datetime(&shifted) {
                LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.with_timezone(&Utc),
                LocalResult::None => Utc.from_utc_datetime(&local),
            }
        }
    }
}

/// Today's date in the given time zone.
pub fn today(tz: Tz) -> NaiveDate {
    local_date(now_utc(), tz)
}

/// Two-letter RFC 5545 weekday code.
pub fn weekday_code(w: Weekday) -> &'static str {
    match w {
        Weekday::Mon => "MO",
        Weekday::Tue => "TU",
        Weekday::Wed => "WE",
        Weekday::Thu => "TH",
        Weekday::Fri => "FR",
        Weekday::Sat => "SA",
        Weekday::Sun => "SU",
    }
}

/// Parse a two-letter weekday code.
pub fn parse_weekday_code(s: &str) -> CoreResult<Weekday> {
    Ok(match s.trim().to_ascii_uppercase().as_str() {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        other => {
            return Err(CoreError::invalid(
                "weekday",
                format!("unknown weekday code: {other}"),
            ));
        }
    })
}

/// Advance `n` school days from `from` (exclusive), using `is_school_day`. `n = 0` returns
/// `from` itself. Gives up after ten years of non-school days.
pub fn add_school_days(
    from: NaiveDate,
    n: u32,
    is_school_day: impl Fn(NaiveDate) -> bool,
) -> Option<NaiveDate> {
    let mut d = from;
    let mut left = n;
    let mut guard = 0;
    while left > 0 {
        d = d.succ_opt()?;
        guard += 1;
        if guard > 3660 {
            return None;
        }
        if is_school_day(d) {
            left -= 1;
        }
    }
    Some(d)
}

/// Monday of the week containing `d`.
pub fn week_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_monday() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_round_trip() {
        let t = parse_iso("2026-11-12T14:00:00Z").unwrap();
        assert_eq!(format_iso(t), "2026-11-12T14:00:00Z");
        assert!(parse_iso("yesterday").is_err());
        assert_eq!(format_date(parse_date("2026-02-04").unwrap()), "2026-02-04");
        assert!(parse_date("2026-13-01").is_err());
    }

    #[test]
    fn dst_transition_america_chicago() {
        let tz = parse_tz("America/Chicago").unwrap();
        // 8:00 local before and after the 2026-11-01 fall-back keeps local 8:00 but shifts UTC.
        let before = local_to_utc(
            parse_date("2026-10-30")
                .unwrap()
                .and_hms_opt(8, 0, 0)
                .unwrap(),
            tz,
        );
        let after = local_to_utc(
            parse_date("2026-11-02")
                .unwrap()
                .and_hms_opt(8, 0, 0)
                .unwrap(),
            tz,
        );
        assert_eq!(format_iso(before), "2026-10-30T13:00:00Z");
        assert_eq!(format_iso(after), "2026-11-02T14:00:00Z");
        // Spring-forward gap: 02:30 on 2027-03-14 does not exist; resolves to 03:30 CDT.
        let gap = local_to_utc(
            parse_date("2027-03-14")
                .unwrap()
                .and_hms_opt(2, 30, 0)
                .unwrap(),
            tz,
        );
        assert_eq!(format_iso(gap), "2027-03-14T08:30:00Z");
        // Late evening UTC is still the previous local day.
        let t = parse_iso("2026-11-13T03:00:00Z").unwrap();
        assert_eq!(format_date(local_date(t, tz)), "2026-11-12");
    }

    #[test]
    fn invalid_timezone() {
        assert!(parse_tz("Mars/Olympus").is_err());
    }

    #[test]
    fn school_days() {
        let fri = parse_date("2026-11-13").unwrap();
        let weekdays = |d: NaiveDate| d.weekday().num_days_from_monday() < 5;
        assert_eq!(
            format_date(add_school_days(fri, 1, weekdays).unwrap()),
            "2026-11-16"
        );
        assert_eq!(
            format_date(add_school_days(fri, 0, weekdays).unwrap()),
            "2026-11-13"
        );
        assert_eq!(format_date(week_start(fri)), "2026-11-09");
    }
}
