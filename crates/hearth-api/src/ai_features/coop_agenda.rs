//! S338 · Co-op agendas (`coop_agenda`, D1, adult): "Co-op agenda (AI)" in the week planner. From a
//! topic, how long the session runs, the children's ages and, if one is picked, a co-op block on the
//! schedule (its title, and its lesson's title and objectives), the model proposes an agenda with
//! minutes per item, roles for the adults and older kids, and a materials list.
//!
//! The agenda is for other families too, so the model never sees a child: not the block's students,
//! not its notes. Code renders the document from the structured answer and totals the minutes
//! itself; an agenda that runs over the session is marked "Check numbers". The draft is a
//! `documents` draft in the guardian's inbox (a co-teacher can ask too); accepting it writes nothing.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::scheduler::blocks;
use hearth_core::{CoreError, CoreResult, categories, lessons};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::cut;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, at, required_text};
use crate::registry::parse;

pub struct CoopAgenda;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("coop_agenda").expect("coop_agenda is in FEATURES"));

/// A session runs 15 minutes to 4 hours; an hour when nothing says otherwise.
const MIN_MINUTES: u32 = 15;
const MAX_MINUTES: u32 = 240;
const DEFAULT_MINUTES: u32 = 60;
const MAX_TOPIC: usize = 200;
const MAX_AGES: usize = 80;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// A co-op block on the schedule (its category's kind is `coop`).
    block_id: Option<String>,
    /// What the session is about, in the adult's words (1 to 200 characters).
    topic: String,
    /// How long it runs (15 to 240); the block's length when not given.
    minutes: Option<u32>,
    /// The children's ages, e.g. "6–10" (up to 80 characters).
    ages: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keep {
    minutes: u32,
    block_id: Option<String>,
}

impl CoopAgenda {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        let hid = actor.household_id.as_str();
        let topic = req.topic.trim().to_string();
        if topic.is_empty() || topic.chars().count() > MAX_TOPIC {
            return Err(CoreError::invalid("topic", "Say what the session is about, in up to 200 characters"));
        }
        if req.minutes.is_some_and(|m| !(MIN_MINUTES..=MAX_MINUTES).contains(&m)) {
            return Err(CoreError::invalid("minutes", "A session runs 15 to 240 minutes"));
        }
        let ages = req.ages.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("mixed ages").to_string();
        if ages.chars().count() > MAX_AGES {
            return Err(CoreError::invalid("ages", "Keep the ages to 80 characters"));
        }

        // The co-op block, if one is picked: its title and length and its lesson's title and
        // objectives only (never its notes or its students).
        let mut session = json!({ "included": false });
        let mut block_minutes = None;
        let block_id = req.block_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if let Some(id) = block_id {
            // Household-scoped: another household's block is NotFound.
            let b = blocks::get(pool, hid, id).await?;
            let cat = categories::get(pool, hid, &b.row.category_id).await?;
            if cat.kind != "coop" {
                return Err(CoreError::invalid("blockId", "Pick a co-op block"));
            }
            block_minutes = Some(b.row.duration_min.clamp(MIN_MINUTES.into(), MAX_MINUTES.into()) as u32);
            session = json!({ "title": cut(b.row.title.trim(), 120) });
            if let Some(lid) = &b.row.lesson_id {
                let l = lessons::get(pool, hid, lid).await?;
                session["lesson"] = json!(cut(l.title.trim(), 120));
                if let Some(o) = l.objectives.as_deref().map(str::trim).filter(|o| !o.is_empty()) {
                    session["objectives"] = json!(cut(o, 600));
                }
            }
        }
        let minutes = req.minutes.or(block_minutes).unwrap_or(DEFAULT_MINUTES);
        let prompt = json!({ "topic": topic, "minutes": minutes.to_string(), "ages": ages, "session": session });
        let keep = Keep { minutes, block_id: block_id.map(str::to_string) };
        let keep = serde_json::to_value(keep).map_err(CoreError::internal)?;
        Ok(Context::new(prompt, DataClass::D1, vec![], Refs::default()).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for CoopAgenda {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    /// What the asker typed (or said), checked against the sensitive-terms list (ADR-179).
    fn typed_fields(&self) -> &'static [&'static str] {
        &["topic"]
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// The agenda as a document code renders: the agenda with minutes per item and a total code
    /// adds up, the roles, the materials.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k: Keep = serde_json::from_value(c.keep.clone()).map_err(CoreError::internal)?;
        let list = |name: &str| out[name].as_array().cloned().unwrap_or_default();
        let text = |v: &Value, field: &str| required_text(field, v.as_str().unwrap_or(""));
        let title = text(&out["title"], "title")?;

        let mut agenda = vec![];
        let mut items = vec![];
        let mut total: u64 = 0;
        for (i, a) in list("agenda").iter().enumerate() {
            let minutes =
                a["minutes"].as_u64().ok_or_else(|| at("agenda", i, CoreError::invalid("minutes", "minutes")))?;
            let item = text(&a["item"], "item").map_err(|e| at("agenda", i, e))?;
            let who = a["who"].as_str().map(str::trim).filter(|w| !w.is_empty()).map(str::to_string);
            total += minutes;
            agenda.push(match &who {
                Some(w) => format!("- {minutes} min · {item} ({w})"),
                None => format!("- {minutes} min · {item}"),
            });
            items.push(json!({ "minutes": minutes, "item": item, "who": who }));
        }
        if agenda.is_empty() {
            return Err(CoreError::invalid("agenda", "The agenda is empty"));
        }
        agenda.push(format!("Total: {total} of {} minutes", k.minutes));

        let mut roles = vec![];
        for (i, r) in list("roles").iter().enumerate() {
            let role = text(&r["role"], "role").map_err(|e| at("roles", i, e))?;
            let task = text(&r["task"], "task").map_err(|e| at("roles", i, e))?;
            roles.push(format!("- {role}: {task}"));
        }
        let materials: Vec<String> = list("materials")
            .iter()
            .filter_map(|m| m.as_str())
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(|m| format!("- {m}"))
            .collect();
        let notes = out["notes"].as_str().map(str::trim).filter(|n| !n.is_empty());

        let mut sections = vec![json!({ "heading": "Agenda", "body": agenda.join("\n") })];
        if !roles.is_empty() {
            sections.push(json!({ "heading": "Roles", "body": roles.join("\n") }));
        }
        if !materials.is_empty() {
            sections.push(json!({ "heading": "Materials", "body": materials.join("\n") }));
        }
        if let Some(n) = notes {
            sections.push(json!({ "heading": "Notes", "body": n }));
        }
        let body = sections
            .iter()
            .map(|s| format!("{}\n{}", s["heading"].as_str().unwrap_or(""), s["body"].as_str().unwrap_or("")))
            .collect::<Vec<_>>()
            .join("\n\n");
        let mut extra = json!({ "sections": sections, "minutes": k.minutes, "agenda": items });
        if let Some(b) = &k.block_id {
            extra["blockId"] = json!(b);
        }
        let mut p = Proposal::document("coop_agenda", &title, &body, extra);
        // Over time: the same "Check numbers" pill the evidence check uses.
        if total > u64::from(k.minutes) {
            p.meta =
                json!({ "warnings": ["number_not_in_evidence"], "overTime": { "total": total, "minutes": k.minutes } });
        }
        Ok(vec![p])
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::{AiKit, warnings};

    /// A one-off 60-minute co-op block on Tue Nov 10 with a private note. Returns its id. (The
    /// Kit's co-teacher is named and logs in as "Co", which the gateway would mask inside
    /// "co-op"; here she is Robin.)
    async fn coop_block(a: &AiKit) -> String {
        sqlx::query("UPDATE app_user SET display_name='Robin', login='robin' WHERE id='coteacher'")
            .execute(&a.k.app.pool)
            .await
            .unwrap();
        let hid = &a.k.guardian.household_id;
        let cat = categories::by_key(&a.k.app.pool, hid, "coop").await.unwrap().id;
        blocks::insert(
            &a.k.app.pool,
            hid,
            &blocks::NewBlock {
                title: "Co-op morning".into(),
                category_id: cat,
                start_at: "2026-11-10T17:00:00Z".into(),
                duration_min: 60,
                together: true,
                notes: Some("Mia's mom can't come".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id
    }

    fn input(block: &str) -> Value {
        json!({ "blockId": block, "topic": "Nature journaling", "ages": "6–10" })
    }

    /// The S338 Check for agendas: a co-teacher asks, and the agenda lands in the guardian's drafts
    /// inbox as a document code rendered, with code's total; nothing changes; the model saw the
    /// topic and the block's title, never the block's id, notes or students.
    #[tokio::test]
    async fn coop_agenda_lands_in_the_drafts_inbox() {
        let a = AiKit::new("coop_agenda").await;
        let block = coop_block(&a).await;
        let before = a.live_counts().await;

        let out = a.run(&a.k.coteacher, "coop_agenda", input(&block)).await.unwrap();
        assert_eq!((out["status"].as_str(), out["count"].as_i64()), (Some("pending"), Some(1)), "{out}");
        let drafts = a.pending("coop_agenda").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!(d["promptVersion"], "coop_agenda@1");
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "coop_agenda");
        assert_eq!(data["title"], "Nature journaling co-op");
        assert_eq!(data["blockId"], json!(block));
        assert_eq!(data["minutes"], 60);
        let body = data["body"].as_str().unwrap();
        for want in [
            "Agenda\n- 10 min · Welcome: share one thing you noticed outside (Host parent)",
            "Total: 55 of 60 minutes",
            "Roles\n- Host parent: Greets families and keeps time",
            "Materials\n- Crayons with paper peeled",
        ] {
            assert!(body.contains(want), "{want} not in {body}");
        }
        assert_eq!(data["sections"][0]["heading"], "Agenda");
        assert!(d["payload"]["meta"].get("warnings").is_none(), "{}", d["payload"]["meta"]);
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        let sent = a.sent();
        // The gateway folds typographic dashes: "6–10" is sent as "6-10".
        for want in ["Nature journaling", "Co-op morning", "60-minute", "6-10"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        for never in [block.as_str(), "Mia", "Student A", "Eli", "June", a.k.eli.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }

        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!((r["draft"]["status"].as_str(), &r["result"]), (Some("accepted"), &Value::Null));
        assert_eq!(a.live_counts().await, before);
    }

    /// An agenda longer than the session is marked "Check numbers", and the framework keeps the
    /// mapper's warning (docs C-10).
    #[tokio::test]
    async fn coop_agenda_over_time_is_flagged() {
        let mut a = AiKit::new("coop_agenda").await;
        let reply = json!({ "title": "Long co-op", "roles": [], "materials": [],
            "agenda": [ { "minutes": 45, "item": "Hike", "who": "Everyone" }, { "minutes": 30, "item": "Lunch", "who": "Student B" } ] });
        a.mock_with(|m| m.on("coop_agenda@1", [MockReply::Json(reply)]));
        a.run(&a.k.guardian, "coop_agenda", json!({ "topic": "Pond study", "minutes": 60 })).await.unwrap();
        let d = &a.pending("coop_agenda").await[0];
        assert!(d["payload"]["data"]["body"].as_str().unwrap().contains("Total: 75 of 60 minutes"));
        // The mapper's warning comes first; the framework's own codes are appended, never replace it.
        let warnings = d["payload"]["meta"]["warnings"].as_array().cloned().unwrap();
        assert_eq!(warnings[0], "number_not_in_evidence", "{warnings:?}");
        assert!(warnings.contains(&json!("placeholder_name")), "{warnings:?}");
        assert!(a.sent().contains("mixed ages") && a.sent().contains(r#"\"included\": false"#));
    }

    /// Only a co-op block, a topic, and 15 to 240 minutes: refused before any model call.
    #[tokio::test]
    async fn coop_agenda_needs_a_coop_block() {
        let a = AiKit::new("coop_agenda").await;
        for (input, field) in [
            (json!({ "blockId": a.k.eli_block, "topic": "Fractions" }), "blockId"),
            (json!({ "topic": "  " }), "topic"),
            (json!({ "topic": "Pond", "minutes": 5 }), "minutes"),
            (json!({ "topic": "Pond", "minutes": 300 }), "minutes"),
        ] {
            let e = a.run(&a.k.guardian, "coop_agenda", input.clone()).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field: f, .. } if f == field), "{input}: {e:?}");
        }
        let e =
            a.run(&a.k.guardian, "coop_agenda", json!({ "blockId": a.k.eli_block, "topic": "x" })).await.unwrap_err();
        assert!(e.to_string().contains("Pick a co-op block"), "{e}");
        assert!(a.requests().is_empty(), "nothing was sent");
    }

    /// Household B naming A's co-op block is NotFound, and nothing is sent (FC4). Students never
    /// reach the feature.
    #[tokio::test]
    async fn coop_agenda_refuses_another_households_ids() {
        let mut a = AiKit::new("coop_agenda").await;
        let block = coop_block(&a).await;
        let b = a.other_household("coop_agenda").await;
        let e = a.run(&b, "coop_agenda", input(&block)).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty());
        assert_eq!(a.count("ai_draft").await, 0);
        let e = a.k.as_student(&a.k.eli, "ai.run", json!({ "feature": "coop_agenda", "input": {} })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    }

    /// ADR-179: a co-teacher's topic that names a diagnosis still makes the agenda; the draft
    /// says the request looked like it held health or learning details.
    #[tokio::test]
    async fn coop_agenda_records_a_sensitive_topic_without_blocking() {
        let a = AiKit::new("coop_agenda").await;
        let block = coop_block(&a).await;
        let mut req = input(&block);
        req["topic"] = json!("Nature journaling; one boy is autistic and hates loud rooms");
        a.run(&a.k.coteacher, "coop_agenda", req).await.unwrap();
        assert!(a.sent().contains("autistic and hates loud rooms"), "sent as typed");
        let d = &a.pending("coop_agenda").await[0];
        assert_eq!(warnings(d), ["sensitive_d3"]);
    }
}
