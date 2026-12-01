//! Subject coverage: each student's courses (through their subject's compliance mapping) against
//! the subjects the household's jurisdiction requires. Reports who covers what, and the gaps.

use std::collections::BTreeSet;

use serde::Serialize;

use super::packs::Requirement;
use crate::db::Pool;
use crate::{CoreError, CoreResult, students};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StudentCover {
    pub student_id: String,
    /// Course titles that cover this subject; empty means a gap.
    pub covered_by: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SubjectCoverage {
    pub subject: String,
    pub label: String,
    pub students: Vec<StudentCover>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    pub subject: String,
    pub student_id: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub subjects: Vec<SubjectCoverage>,
    pub gaps: Vec<Gap>,
}

/// `good_citizenship` → "Good citizenship".
pub fn label(subject: &str) -> String {
    let s = subject.replace('_', " ");
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

pub async fn coverage(pool: &Pool, household_id: &str) -> CoreResult<Coverage> {
    let jurisdiction: String = sqlx::query_scalar("SELECT jurisdiction_id FROM household WHERE id=?")
        .bind(household_id)
        .fetch_one(pool)
        .await?;
    // Required subjects, in the order the pack lists them.
    let rules: Vec<String> = sqlx::query_scalar(
        "SELECT rule_json FROM requirement WHERE jurisdiction_id=? AND level='required' ORDER BY key",
    )
    .bind(&jurisdiction)
    .fetch_all(pool)
    .await?;
    let mut required: Vec<String> = Vec::new();
    for r in rules {
        let r: Requirement = serde_json::from_str(&r).map_err(CoreError::internal)?;
        for s in r.subjects {
            if !required.contains(&s) {
                required.push(s);
            }
        }
    }
    let kids = students::list(pool, household_id, false).await?;
    // (student, course title, compliance subjects json) for every enrollment with a mapped subject.
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT e.student_id, c.title, s.compliance_subjects_json FROM enrollment e
         JOIN course c ON c.id = e.course_id JOIN subject s ON s.id = c.subject_id
         WHERE c.household_id = ? ORDER BY c.title",
    )
    .bind(household_id)
    .fetch_all(pool)
    .await?;
    let mut subjects = Vec::new();
    let mut gaps = Vec::new();
    for subject in &required {
        let mut per = Vec::new();
        for k in &kids {
            let covered_by: BTreeSet<String> = rows
                .iter()
                .filter(|(sid, _, json)| {
                    sid == &k.id && serde_json::from_str::<Vec<String>>(json).unwrap_or_default().contains(subject)
                })
                .map(|(_, title, _)| title.clone())
                .collect();
            if covered_by.is_empty() {
                gaps.push(Gap { subject: subject.clone(), student_id: k.id.clone() });
            }
            per.push(StudentCover { student_id: k.id.clone(), covered_by: covered_by.into_iter().collect() });
        }
        subjects.push(SubjectCoverage { subject: subject.clone(), label: label(subject), students: per });
    }
    Ok(Coverage { subjects, gaps })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{self, CourseInput, SubjectInput};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    /// The Compliance mockup: everything covered except Grammar for June.
    #[tokio::test]
    async fn june_has_no_grammar() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        sqlx::query("UPDATE household SET jurisdiction_id='US-TX'").execute(&pool).await.unwrap();
        let subject = |name: &str, maps: &[&str]| SubjectInput {
            name: name.into(),
            compliance_subjects: maps.iter().map(|s| s.to_string()).collect(),
            area: None,
        };
        let math = courses::create_subject(&pool, &w.actor, subject("Mathematics", &["mathematics"])).await.unwrap();
        let la =
            courses::create_subject(&pool, &w.actor, subject("Language Arts", &["reading", "spelling", "grammar"]))
                .await
                .unwrap();
        let reading =
            courses::create_subject(&pool, &w.actor, subject("Reading", &["reading", "spelling"])).await.unwrap();
        let civics = courses::create_subject(&pool, &w.actor, subject("History", &["good_citizenship"])).await.unwrap();
        let course = |title: &str, subject: &str, who: Vec<String>| CourseInput {
            title: title.into(),
            subject_id: Some(subject.into()),
            grading_scheme: "complete".into(),
            student_ids: who,
            ..Default::default()
        };
        let (eli, june) = (w.eli.clone(), w.june.clone());
        for c in [
            course("Math 5", &math.id, vec![eli.clone()]),
            course("Language Arts 5", &la.id, vec![eli.clone()]),
            course("Civics block", &civics.id, vec![eli.clone()]),
            course("Math 1", &math.id, vec![june.clone()]),
            course("Reading 1", &reading.id, vec![june.clone()]),
            course("Read-aloud & history", &civics.id, vec![june.clone()]),
            course("Art", &civics.id, vec![]),
        ] {
            courses::create(&pool, &w.actor, c).await.unwrap();
        }
        let cov = coverage(&pool, &w.actor.household_id).await.unwrap();
        let labels: Vec<_> = cov.subjects.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["Reading", "Spelling", "Grammar", "Mathematics", "Good citizenship"]);
        assert_eq!(cov.gaps, vec![Gap { subject: "grammar".into(), student_id: june.clone() }]);
        let grammar = &cov.subjects[2];
        let by = |s: &str| grammar.students.iter().find(|x| x.student_id == s).unwrap().covered_by.clone();
        assert_eq!(by(&eli), ["Language Arts 5"]);
        assert!(by(&june).is_empty());
        let citizenship = &cov.subjects[4];
        assert_eq!(
            citizenship.students.iter().find(|x| x.student_id == june).unwrap().covered_by,
            ["Read-aloud & history"]
        );
    }
}
