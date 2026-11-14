//! The guardian's report for one attempt: a skills profile (points by skill tag), the placement
//! the pack's rule gives, the section path, and items still waiting for the parent to score.

use serde::Serialize;
use serde_json::Value;

use super::engine::{AttemptView, SectionResult, get_attempt, load_pack, responses};
use super::pack::{AssessmentPack, ItemType, RubricLevel};
use crate::CoreResult;
use crate::auth::Actor;
use crate::db::Pool;

/// Share of a skill's points (on scored items) that makes it secure.
pub const SECURE_AT: f64 = 0.8;
/// Share of a skill's points (on scored items) that makes it developing.
pub const DEVELOPING_AT: f64 = 0.5;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SkillStatus {
    /// 80% or more of the points on scored items for the skill.
    Secure,
    /// 50% to 79%.
    Developing,
    /// Under 50%.
    NotYet,
    /// No scored items yet (the branch never reached them).
    NotReached,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SkillScore {
    pub skill_id: String,
    pub name: String,
    pub earned: f64,
    pub possible: f64,
    pub status: SkillStatus,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PendingItem {
    pub item_id: String,
    pub section_id: String,
    pub kind: ItemType,
    pub prompt: String,
    pub points: u32,
    pub rubric: Vec<RubricLevel>,
    pub passage: Option<String>,
    pub target_wcpm: Option<u32>,
    pub response: Value,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub attempt: AttemptView,
    pub subject: String,
    /// The pack's grade band (for example `["K", "2"]`).
    pub grade_band: Vec<String>,
    pub authors: Vec<String>,
    /// The pack's rule: `highest_section_passed` or `ability_band`.
    pub placement_rule: String,
    /// The placement wording, once the attempt is complete.
    pub placement: Option<String>,
    pub placement_section: Option<String>,
    pub skills: Vec<SkillScore>,
    /// Section titles by id, for the path.
    pub section_titles: Vec<(String, String)>,
    pub pending: Vec<PendingItem>,
}

fn status(earned: f64, possible: f64) -> SkillStatus {
    if possible <= 0.0 {
        SkillStatus::NotReached
    } else if earned >= possible * SECURE_AT {
        SkillStatus::Secure
    } else if earned >= possible * DEVELOPING_AT {
        SkillStatus::Developing
    } else {
        SkillStatus::NotYet
    }
}

/// `highest_section_passed`: the passed section latest in pack order.
pub fn placement(pack: &AssessmentPack, path: &[SectionResult]) -> (Option<String>, Option<String>) {
    let best = pack.sections.iter().rev().find(|s| path.iter().any(|p| p.passed && p.section == s.id));
    match best {
        Some(s) => {
            let text = pack
                .scoring
                .placements
                .get(&s.id)
                .cloned()
                .unwrap_or_else(|| format!("Passed {}", s.title.clone().unwrap_or_else(|| s.id.clone())));
            (Some(text), Some(s.id.clone()))
        }
        None => (pack.scoring.none_passed.clone(), None),
    }
}

pub async fn report(pool: &Pool, actor: &Actor, attempt_id: &str) -> CoreResult<Report> {
    actor.require_adult()?;
    let row = get_attempt(pool, actor, attempt_id).await?;
    let pack = load_pack(pool, &actor.household_id, &row.assessment_id).await?;
    let rs = responses(pool, attempt_id).await?;
    let skills = pack
        .skills
        .iter()
        .map(|sk| {
            let (mut earned, mut possible) = (0.0, 0.0);
            for s in &pack.sections {
                for it in s.items.iter().filter(|i| i.skills.contains(&sk.id)) {
                    if let Some(p) = rs.iter().find(|r| r.item_id == it.id).and_then(|r| r.points) {
                        earned += p;
                        possible += f64::from(it.points);
                    }
                }
            }
            SkillScore {
                skill_id: sk.id.clone(),
                name: sk.name.clone(),
                earned,
                possible,
                status: status(earned, possible),
            }
        })
        .collect();
    let pending = rs
        .iter()
        .filter(|r| r.points.is_none())
        .filter_map(|r| {
            let (s, it) = pack.item(&r.item_id)?;
            Some(PendingItem {
                item_id: it.id.clone(),
                section_id: s.id.clone(),
                kind: it.kind,
                prompt: it.prompt.clone(),
                points: it.points,
                rubric: it.rubric.clone(),
                passage: it.passage.clone(),
                target_wcpm: it.target_wcpm,
                response: serde_json::from_str(&r.response_json).unwrap_or(Value::Null),
            })
        })
        .collect();
    let path = row.path();
    let (placement, placement_section) = match (row.status.as_str(), pack.scoring.placement_rule.as_str()) {
        ("complete", "ability_band") => {
            let est = super::engine::ability(&pack, &rs);
            let band = pack.scoring.ability_bands.iter().rev().find(|b| est.theta >= b.min_theta);
            (band.map(|b| b.label.clone()).or(pack.scoring.none_passed.clone()), None)
        }
        ("complete", _) => placement(&pack, &path),
        _ => (None, None),
    };
    let view = super::engine::attempts(pool, actor, Some(&row.student_id))
        .await?
        .into_iter()
        .find(|a| a.id == row.id)
        .ok_or_else(|| crate::CoreError::not_found("attempt"))?;
    Ok(Report {
        attempt: view,
        subject: pack.subject.clone(),
        grade_band: pack.grade_band.clone(),
        authors: pack.authors.iter().map(|a| a.name.clone()).collect(),
        placement_rule: pack.scoring.placement_rule.clone(),
        placement,
        placement_section,
        skills,
        section_titles: pack
            .sections
            .iter()
            .map(|s| (s.id.clone(), s.title.clone().unwrap_or_else(|| s.id.clone())))
            .collect(),
        pending,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assessment::engine::tests::installed_fixture;
    use crate::assessment::engine::{ScoreInput, assign, respond, score};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;
    use serde_json::json;

    #[tokio::test]
    async fn skills_profile_pending_items_and_placement() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let aid = installed_fixture(&pool, &w.actor).await;
        let at = assign(&pool, &w.actor, &aid, &w.eli).await.unwrap().id;
        for (item, r) in [
            ("s1-q1", json!({"choice": 1})),
            ("s1-q2", json!({"value": 13})),
            ("s1-q3", json!({"value": 9})),
            ("s1-q4", json!({"choice": 0})),
            ("s1-q5", json!({"value": 7})),
            ("s2-q1", json!({"value": 7})),
            ("s2-q2", json!({"value": 2})),
            ("s2-q3", json!({"text": "counted on"})),
        ] {
            respond(&pool, &w.actor, &at, item, r).await.unwrap();
        }
        let r = report(&pool, &w.actor, &at).await.unwrap();
        assert_eq!(r.placement, None, "no placement until the attempt is complete");
        assert_eq!(r.pending.len(), 1);
        assert_eq!(r.pending[0].rubric.len(), 3);
        assert_eq!(r.pending[0].response["text"], "counted on");
        let by = |r: &Report, id: &str| r.skills.iter().find(|s| s.skill_id == id).unwrap().clone();
        assert_eq!(by(&r, "count-to-20").status, SkillStatus::Secure); // 4 of 5
        assert_eq!(by(&r, "explain-thinking").status, SkillStatus::NotReached);
        // Parent gives 1 of 2: section 2 has 1 correct of 3 → fail → stop. Placement = section 1.
        let sc = ScoreInput { attempt_id: at.clone(), item_id: "s2-q3".into(), points: Some(1.0), wcpm: None };
        score(&pool, &w.actor, sc).await.unwrap();
        let r = report(&pool, &w.actor, &at).await.unwrap();
        assert_eq!(r.attempt.status, "complete");
        assert_eq!(r.placement.as_deref(), Some("Counting is solid"));
        assert_eq!(r.placement_rule, "highest_section_passed");
        assert_eq!(r.grade_band, ["K", "2"]);
        assert_eq!(by(&r, "add-within-20").status, SkillStatus::Developing); // 2 of 4 points
        assert_eq!(by(&r, "explain-thinking").status, SkillStatus::Developing); // 1 of 2 points
        assert!(r.pending.is_empty());
        let student = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(report(&pool, &student, &at).await.is_err(), "the report is for the parent");
    }

    #[test]
    fn placement_rule_and_fallbacks() {
        let pack = crate::assessment::pack::tests::fixture();
        let res = |s: &str, passed: bool| SectionResult {
            section: s.into(),
            passed,
            correct: 0,
            of: 0,
            earned: 0.0,
            possible: 0.0,
        };
        assert_eq!(placement(&pack, &[res("s1", false)]).0.as_deref(), Some("Start with counting"));
        assert_eq!(placement(&pack, &[res("s1", true), res("s2", true), res("s3", false)]).1.as_deref(), Some("s2"));
        assert_eq!(status(0.0, 0.0), SkillStatus::NotReached);
        assert_eq!(status(0.79, 1.0), SkillStatus::Developing);
        assert_eq!(status(0.49, 1.0), SkillStatus::NotYet);
        assert_eq!(status(SECURE_AT, 1.0), SkillStatus::Secure);
        assert_eq!(status(DEVELOPING_AT, 1.0), SkillStatus::Developing);
    }
}
