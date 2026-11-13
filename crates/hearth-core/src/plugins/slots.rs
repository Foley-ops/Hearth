//! UI slots (Plugin API v1 §8): where a code plugin's views appear, and rendering them. Only
//! adults see plugin views: there are no student-facing slots in v1. A view is shown only when the
//! guardian granted the slot's `ui:` capability, and its document is checked against the UI schema
//! before it reaches the screen.

use serde::Serialize;
use serde_json::{Value, json};

use super::manifest::{Manifest, slot_capability};
use super::runtime::{self, RunOptions};
use crate::auth::Actor;
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::{CoreError, CoreResult};

/// Slots code plugins can fill (`assignment_template` is content, not a view).
pub const SLOTS: [&str; 4] = ["sidebar", "today_card", "progress.report", "student_tab"];

/// One view a plugin contributes to a slot.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Contribution {
    pub plugin_id: String,
    pub plugin_name: String,
    pub slot: String,
    pub view: String,
    pub title: String,
    /// The plugin's declared actions, so the view's buttons can ask for confirmation.
    pub actions: Vec<super::manifest::Action>,
}

fn bad(msg: impl Into<String>) -> CoreError {
    CoreError::invalid("slot", msg)
}

/// The views for `slot` from the household's enabled, unpaused v1 code plugins.
pub async fn contributions(pool: &Pool, actor: &Actor, slot: &str) -> CoreResult<Vec<Contribution>> {
    actor.require_adult()?;
    if !SLOTS.contains(&slot) {
        return Err(bad(format!("{slot} is not a plugin slot")));
    }
    if super::kill_switch_on(pool).await? {
        return Ok(vec![]);
    }
    let rows: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT plugin_id, name, manifest_json, granted_json FROM plugin_install
         WHERE household_id=? AND kind='code' AND api='1' AND enabled=1 AND paused=0 ORDER BY name, plugin_id",
    )
    .bind(&actor.household_id)
    .fetch_all(pool)
    .await?;
    let cap = slot_capability(slot).unwrap_or_default();
    let mut out = Vec::new();
    for (id, name, manifest, granted) in rows {
        let granted: Vec<String> = serde_json::from_str(&granted).unwrap_or_default();
        if !granted.iter().any(|g| g == cap) {
            continue;
        }
        if !actor.is_guardian() && super::query::guardian_only_plugin(&granted) {
            continue;
        }
        let Ok(m) = serde_json::from_str::<Manifest>(&manifest) else { continue };
        for u in m.ui.iter().filter(|u| u.slot == slot) {
            out.push(Contribution {
                plugin_id: id.clone(),
                plugin_name: name.clone(),
                slot: slot.into(),
                view: u.view.clone(),
                title: u.title.clone().unwrap_or_else(|| name.clone()),
                actions: m.actions.clone(),
            });
        }
    }
    Ok(out)
}

/// Render one contributed view: `run_report` for `progress.report`, `render_view` otherwise. The
/// result must be a valid v1 UI document. `student_tab` views get `params.student_id`, which must be
/// a student of this household.
#[allow(clippy::too_many_arguments)]
pub async fn render(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    plugin_id: &str,
    slot: &str,
    view: &str,
    params: Value,
    opts: &RunOptions,
) -> CoreResult<Value> {
    let found = contributions(pool, actor, slot).await?.into_iter().any(|c| c.plugin_id == plugin_id && c.view == view);
    if !found {
        return Err(CoreError::not_found("plugin view"));
    }
    let params = if params.is_null() { json!({}) } else { params };
    if !params.is_object() {
        return Err(bad("params is an object"));
    }
    if slot == "student_tab" {
        let sid = params["student_id"].as_str().ok_or_else(|| bad("a student tab needs student_id"))?;
        crate::students::get_in(pool, actor, sid).await?;
    }
    let (export, input) = if slot == "progress.report" {
        ("run_report", json!({ "report": view, "params": params }))
    } else {
        ("render_view", json!({ "view": view, "params": params }))
    };
    let out = runtime::run(pool, blobs, actor, plugin_id, export, input, opts).await?.output;
    super::content::validate_file("report_layouts", "view", &out.to_string()).map_err(|e| {
        CoreError::invalid("plugin", format!("The plugin returned a view Hearth cannot show: {}", e.join("; ")))
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::plugins::runtime::tests::{PROBE, blobs, install_probe};
    use crate::scheduler::testkit::week;

    #[tokio::test(flavor = "multi_thread")]
    async fn views_need_their_grant_and_come_back_checked() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = blobs();
        install_probe(&pool, &b, &w.actor, &["read:students"], json!({})).await;
        let c = contributions(&pool, &w.actor, "progress.report").await.unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(
            (c[0].plugin_id.as_str(), c[0].view.as_str(), c[0].title.as_str()),
            (PROBE, "ui/report.json", "Probe")
        );
        assert!(contributions(&pool, &w.actor, "today_card").await.unwrap().is_empty());
        let doc =
            render(&pool, &b, &w.actor, PROBE, "progress.report", "ui/report.json", Value::Null, &Default::default())
                .await
                .unwrap();
        assert_eq!(doc["title"], "Students");
        assert_eq!(doc["blocks"][0]["value"], 2);
        // Views not declared for the slot are not rendered.
        assert!(
            render(&pool, &b, &w.actor, PROBE, "today_card", "ui/report.json", Value::Null, &Default::default())
                .await
                .is_err()
        );
        assert!(contributions(&pool, &w.actor, "students_only").await.is_err());
        let student = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(contributions(&pool, &student, "progress.report").await.is_err(), "no student-facing slots");
        // The kill switch empties every slot.
        crate::settings::set(&pool, crate::plugins::KILL_SWITCH, &true).await.unwrap();
        assert!(contributions(&pool, &w.actor, "progress.report").await.unwrap().is_empty());
    }
}
