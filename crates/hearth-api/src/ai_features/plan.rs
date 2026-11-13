//! Pieces the planning features share (S321 on): school-day labels, a guardian's start time
//! checked against the household's school day, and the `schedule`/`batch` draft that holds a whole
//! plan's blocks (applied all-or-none by `draft.accept`, ADR-119). Models choose from refs and write
//! prose; every date, time and count in a record comes from code here.

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use hearth_core::household::Household;
use hearth_core::scheduler::blocks::{self, NewBlock};
use hearth_core::students::{self, Student};
use hearth_core::terms::{self, SchoolCalendar};
use hearth_core::time::{self, format_iso, parse_hm, parse_iso};
use hearth_core::{CoreError, CoreResult};
use serde_json::{Map, Value, json};

use crate::Ctx;
use crate::commands::proposals::{Proposal, compact};

const DAY_NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// Weekdays as people say them: "Mon–Thu" for a run, "Mon, Wed, Fri" otherwise.
pub fn day_span(days: &[Weekday]) -> String {
    let mut d: Vec<u32> = days.iter().map(|w| w.num_days_from_monday()).collect();
    d.sort_unstable();
    d.dedup();
    let name = |i: u32| DAY_NAMES[i as usize];
    match d.as_slice() {
        [] => String::new(),
        [one] => name(*one).to_string(),
        [a, .., b] if d.len() >= 3 && d.windows(2).all(|w| w[1] == w[0] + 1) => format!("{}–{}", name(*a), name(*b)),
        _ => d.iter().map(|i| name(*i)).collect::<Vec<_>>().join(", "),
    }
}

/// A day as the planner and prompts label it: "Mon Nov 16".
pub fn day_label(d: NaiveDate) -> String {
    d.format("%a %b %-d").to_string()
}

/// The students a plan is for, as asked: one to four, each once, of this household (another
/// household's id is NotFound, `students::get_in`) and not archived.
pub async fn chosen_students(ctx: &Ctx, ids: &[String]) -> CoreResult<Vec<Student>> {
    let actor = ctx.actor()?;
    if ids.is_empty() || ids.len() > 4 {
        return Err(CoreError::invalid("studentIds", "Pick one to four students"));
    }
    let mut out: Vec<Student> = vec![];
    for id in ids {
        let s = students::get_in(ctx.pool(), actor, id).await?;
        if s.archived {
            return Err(CoreError::invalid("studentIds", "That student is archived"));
        }
        if out.iter().any(|o| o.id == s.id) {
            return Err(CoreError::invalid("studentIds", "Each student once"));
        }
        out.push(s);
    }
    Ok(out)
}

/// The last day of the household's last term (`None` with no terms).
pub fn last_term_end(terms: &[terms::TermWithBreaks]) -> Option<NaiveDate> {
    terms.iter().filter_map(|t| time::parse_date(&t.term.end_date).ok()).max()
}

/// Whether `d` is a school day for planning: inside the household's terms (up to the last one's
/// end), a day of its term outside breaks, so a gap between two terms has none; after the last term
/// (or with no terms), Monday to Friday, as `books::projection::finish_date` counts (planning C10).
pub fn school_day(cal: &SchoolCalendar, last_term_end: Option<NaiveDate>, d: NaiveDate) -> bool {
    match last_term_end {
        Some(end) if d <= end => cal.is_school_day(d),
        _ => d.weekday().num_days_from_monday() < 5,
    }
}

/// A local `HH:MM` as people read it ("9:00", "13:30").
pub fn clock(hm: &str) -> String {
    parse_hm(hm).map(|t| t.format("%-H:%M").to_string()).unwrap_or_else(|_| hm.to_string())
}

/// A guardian's (or model's) start time for `minutes`, checked to fall inside the household's
/// school day. Returns the normalized `HH:MM`.
pub fn school_time(h: &Household, field: &str, hm: &str, minutes: i64) -> CoreResult<String> {
    let t = parse_hm(hm.trim()).map_err(|_| CoreError::invalid(field, "Use a time like 09:00"))?;
    let (from, to) = (parse_hm(&h.day_start)?, parse_hm(&h.day_end)?);
    let end = t.overflowing_add_signed(Duration::minutes(minutes));
    if t < from || end.1 != 0 || end.0 > to {
        return Err(CoreError::invalid(
            field,
            format!("Outside the school day ({}–{})", clock(&h.day_start), clock(&h.day_end)),
        ));
    }
    Ok(t.format("%H:%M").to_string())
}

/// `day` at local `hm` as a UTC ISO instant.
pub fn utc_start(day: NaiveDate, hm: &str, h: &Household) -> CoreResult<String> {
    Ok(format_iso(time::local_to_utc(day.and_time(parse_hm(hm)?), h.tz())))
}

/// The last instant of a local day, as an RRULE `UNTIL` (UTC, `YYYYMMDDTHHMMSSZ`).
pub fn until(day: NaiveDate, h: &Household) -> String {
    let end = day.and_hms_opt(23, 59, 59).expect("a valid time");
    time::local_to_utc(end, h.tz()).format("%Y%m%dT%H%M%SZ").to_string()
}

/// A repeating block for a plan, checked now exactly as `schedule.createBlock` will check it on
/// accept (`blocks::validate`, and the repeat rule against the household's time zone). `repeats`
/// is the plain-words rule for the inbox.
pub async fn recurring_create(ctx: &Ctx, nb: NewBlock, h: &Household, repeats: &str) -> CoreResult<Proposal> {
    let hid = ctx.actor()?.household_id.clone();
    blocks::validate(ctx.pool(), &hid, &nb).await?;
    let rrule = nb.rrule.as_deref().map(|r| blocks::normalize_rrule(r, h.tz())).transpose()?;
    let data = compact(json!({
        "title": nb.title,
        "categoryId": nb.category_id,
        "startAt": nb.start_at,
        "durationMin": nb.duration_min,
        "rrule": rrule,
        "studentIds": nb.student_ids,
        "together": nb.together,
    }));
    Ok(Proposal { target_type: "schedule", target_id: None, op: "create", data, meta: json!({ "repeats": repeats }) })
}

/// One `schedule`/`batch` draft from checked schedule proposals: `data.changes` is what accept
/// applies (each change's `op` and `data`), and `meta.changes` the inbox's line per change (`after`
/// with title, start, end, lanes and, for a repeating block, `repeats`; `before` when the part has
/// one). `extra_meta` adds fields to `meta` (it never replaces `summary` or `changes`).
pub fn batch(summary: &str, parts: Vec<Proposal>, extra_meta: Value) -> Proposal {
    let mut changes = vec![];
    let mut lines = vec![];
    for p in parts {
        let d = &p.data;
        let start = d["startAt"].as_str().or(d["newStart"].as_str()).unwrap_or_default().to_string();
        let minutes = d["durationMin"].as_i64().or(d["newDuration"].as_i64()).unwrap_or(0);
        let end = parse_iso(&start).map(|s| format_iso(s + Duration::minutes(minutes))).ok();
        let title = d["title"].as_str().or(p.meta["before"]["title"].as_str()).unwrap_or_default();
        let mut after = json!({
            "title": title,
            "start": start,
            "end": end,
            "studentIds": d["studentIds"],
            "together": d["together"].as_bool().unwrap_or(false),
        });
        if let Some(r) = p.meta["repeats"].as_str() {
            after["repeats"] = json!(r);
        }
        let mut line = json!({ "op": p.op, "after": after });
        if !p.meta["before"].is_null() {
            line["before"] = p.meta["before"].clone();
        }
        lines.push(line);
        changes.push(json!({ "op": p.op, "data": p.data }));
    }
    let mut meta: Map<String, Value> = match extra_meta {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    meta.insert("summary".into(), json!(summary));
    meta.insert("changes".into(), json!(lines));
    Proposal {
        target_type: "schedule",
        target_id: None,
        op: "batch",
        data: json!({ "changes": changes }),
        meta: Value::Object(meta),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_times_read_naturally() {
        use Weekday::*;
        assert_eq!(day_span(&[Mon, Tue, Wed, Thu]), "Mon–Thu");
        assert_eq!(day_span(&[Wed, Mon, Fri]), "Mon, Wed, Fri");
        assert_eq!(day_span(&[Mon, Tue]), "Mon, Tue");
        assert_eq!(day_span(&[Fri]), "Fri");
        assert_eq!(clock("09:00"), "9:00");
        assert_eq!(clock("13:30"), "13:30");
    }

    /// Planning C10: a gap between terms has no school days; after the last term, Mon–Fri.
    #[test]
    fn school_days_follow_terms_then_weekdays() {
        let term = |name: &str, a: &str, b: &str, days: &str, breaks: Vec<(&str, &str)>| terms::TermWithBreaks {
            term: terms::Term {
                id: name.into(),
                household_id: "h".into(),
                name: name.into(),
                start_date: a.into(),
                end_date: b.into(),
                school_days: days.into(),
                created_at: String::new(),
                updated_at: String::new(),
            },
            breaks: breaks
                .into_iter()
                .map(|(s, e)| terms::TermBreak {
                    id: "b".into(),
                    term_id: name.into(),
                    name: "Away".into(),
                    start_date: s.into(),
                    end_date: e.into(),
                })
                .collect(),
        };
        let list = vec![
            term("fall", "2026-09-01", "2026-12-18", "MO,TU,WE,TH", vec![("2026-11-23", "2026-11-27")]),
            term("spring", "2027-01-11", "2027-05-07", "MO,TU,WE,TH,FR", vec![]),
        ];
        let cal = SchoolCalendar::from_terms(&list).unwrap();
        let end = last_term_end(&list);
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(end, Some(d("2027-05-07")));
        assert!(school_day(&cal, end, d("2026-11-16")), "a Fall Monday");
        assert!(!school_day(&cal, end, d("2026-11-20")), "Friday isn't a Fall school day");
        assert!(!school_day(&cal, end, d("2026-11-24")), "a break");
        assert!(!school_day(&cal, end, d("2026-12-28")), "between terms");
        assert!(school_day(&cal, end, d("2027-05-14")), "after the last term: weekdays");
        assert!(!school_day(&cal, end, d("2027-05-15")));
        assert!(school_day(&SchoolCalendar::from_terms(&[]).unwrap(), None, d("2026-12-28")), "no terms: weekdays");
        assert_eq!(day_label(d("2026-11-16")), "Mon Nov 16");
    }

    #[test]
    fn a_start_time_must_fit_the_school_day() {
        let h = Household {
            id: "h".into(),
            name: "H".into(),
            jurisdiction_id: "US-TX".into(),
            timezone: "America/Chicago".into(),
            day_start: "08:00".into(),
            day_end: "15:00".into(),
            created_at: String::new(),
            updated_at: String::new(),
        };
        assert_eq!(school_time(&h, "t", "9:00", 45).unwrap(), "09:00");
        assert_eq!(school_time(&h, "t", "14:15", 45).unwrap(), "14:15");
        for (hm, min) in [("07:30", 45), ("14:30", 45), ("23:30", 60)] {
            let e = school_time(&h, "t", hm, min).unwrap_err();
            assert!(
                matches!(&e, CoreError::Invalid { message, .. } if message == "Outside the school day (8:00–15:00)"),
                "{e:?}"
            );
        }
        assert!(school_time(&h, "t", "nine", 45).is_err());
        // Chicago is UTC−6 in December; the UNTIL is the local day's last second.
        let d = NaiveDate::from_ymd_opt(2026, 12, 6).unwrap();
        assert_eq!(utc_start(d, "09:00", &h).unwrap(), "2026-12-06T15:00:00Z");
        assert_eq!(until(d, &h), "20261207T055959Z");
    }

    #[test]
    fn a_batch_lists_each_change_for_the_inbox() {
        let part = Proposal {
            target_type: "schedule",
            target_id: None,
            op: "create",
            data: json!({ "title": "Math 5", "startAt": "2026-11-16T15:00:00Z", "durationMin": 45,
                          "studentIds": ["s1"], "together": false }),
            meta: json!({ "repeats": "Mon–Thu through Dec 4" }),
        };
        let b = batch("Weekly Math 5 blocks", vec![part.clone(), part], json!({ "note": "x", "summary": "no" }));
        assert_eq!((b.target_type, b.op), ("schedule", "batch"));
        assert_eq!(b.data["changes"].as_array().unwrap().len(), 2);
        assert_eq!(b.data["changes"][0]["op"], "create");
        assert_eq!(b.meta["summary"], "Weekly Math 5 blocks");
        assert_eq!(b.meta["note"], "x");
        assert_eq!(
            b.meta["changes"][0],
            json!({ "op": "create", "after": { "title": "Math 5", "start": "2026-11-16T15:00:00Z",
                    "end": "2026-11-16T15:45:00Z", "studentIds": ["s1"], "together": false,
                    "repeats": "Mon–Thu through Dec 4" } })
        );
    }
}
