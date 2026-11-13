//! E1 external results (PROGRESS_ANALYTICS §3): scale scores over time, one line per test and
//! subject, from the results a guardian entered.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::Serialize;

use crate::CoreResult;
use crate::db::Pool;

/// One entered result.
#[derive(Debug, Clone, PartialEq)]
pub struct ExternalResult {
    pub test_name: String,
    pub subject: Option<String>,
    pub taken_on: NaiveDate,
    pub scale_score: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    pub taken_on: NaiveDate,
    pub scale_score: f64,
}

/// One line: a test (and subject) over time.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub test_name: String,
    pub subject: Option<String>,
    pub points: Vec<Point>,
}

/// E1: lines of scale scores, sorted by test then subject; results without a scale score are left out.
pub fn lines(results: &[ExternalResult]) -> Vec<Line> {
    let mut by: BTreeMap<(String, Option<String>), Vec<Point>> = BTreeMap::new();
    for r in results {
        if let Some(s) = r.scale_score {
            by.entry((r.test_name.clone(), r.subject.clone()))
                .or_default()
                .push(Point { taken_on: r.taken_on, scale_score: s });
        }
    }
    by.into_iter()
        .map(|((test_name, subject), mut points)| {
            points.sort_by_key(|p| p.taken_on);
            Line { test_name, subject, points }
        })
        .collect()
}

pub async fn load(pool: &Pool, student_id: &str) -> CoreResult<Vec<ExternalResult>> {
    let rows: Vec<(String, Option<String>, String, Option<f64>)> =
        sqlx::query_as("SELECT test_name, subject, taken_on, scale_score FROM external_result WHERE student_id=?")
            .bind(student_id)
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(test_name, subject, on, scale_score)| {
            Some(ExternalResult {
                test_name,
                subject,
                taken_on: NaiveDate::parse_from_str(&on, "%Y-%m-%d").ok()?,
                scale_score,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(test: &str, subject: Option<&str>, on: &str, score: Option<f64>) -> ExternalResult {
        ExternalResult {
            test_name: test.into(),
            subject: subject.map(str::to_string),
            taken_on: NaiveDate::parse_from_str(on, "%Y-%m-%d").unwrap(),
            scale_score: score,
        }
    }

    #[test]
    fn e1_one_line_per_test_and_subject() {
        let l = lines(&[
            r("MAP", Some("Math"), "2026-09-10", Some(212.0)),
            r("MAP", Some("Math"), "2026-05-01", Some(205.0)),
            r("MAP", Some("Reading"), "2026-09-10", Some(220.0)),
            r("Iowa", None, "2026-04-01", None), // no scale score
        ]);
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].test_name.as_str(), l[0].subject.as_deref()), ("MAP", Some("Math")));
        assert_eq!(l[0].points.iter().map(|p| p.scale_score).collect::<Vec<_>>(), [205.0, 212.0], "in date order");
        assert_eq!(l[1].subject.as_deref(), Some("Reading"));
    }
}
