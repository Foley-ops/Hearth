//! The shared kit for proposing drafts (ADR-106): connected AI apps' draft tools (`commands::mcp`)
//! and Hearth's own AI features (`ai_features`) both turn what they propose into [`Proposal`]s and
//! store them here, as pending drafts in the guardian's inbox. Nothing here writes a record:
//! `draft.accept` applies a draft later, through the normal command for its target.
//!
//! Every proposal is checked before any is stored (its target and op must be ones `draft.accept`
//! can apply, and its size must fit), then all are stored in one transaction, so one call or one
//! AI answer stores all of its drafts or none.

use hearth_core::ai::gateway::Provenance;
use hearth_core::drafts::{self, NewDraft, Source};
use hearth_core::{CoreError, CoreResult};
use serde_json::{Value, json};

use crate::registry::Ctx;

/// Where the guardian finds drafts.
pub(crate) const INBOX: &str = "Settings → AI → Drafts inbox";

/// One draft: its target, the op and data `draft.accept` applies, and `meta`, which only the inbox
/// reads (a preview, the state before a change, a group id, warnings).
#[derive(Debug, Clone)]
pub struct Proposal {
    pub target_type: &'static str,
    pub target_id: Option<String>,
    pub op: &'static str,
    pub data: Value,
    pub meta: Value,
}

impl Proposal {
    /// A document draft (a syllabus, a letter, a digest): accepting it writes nothing; the
    /// guardian keeps, edits, copies or prints it. `extra` adds fields to `data` (`studentIds`,
    /// `courseId`, `termId`, `sections`) and may override `kind` and `title`.
    pub fn document(kind: &str, title: &str, body: &str, extra: Value) -> Proposal {
        let mut data = json!({ "kind": kind, "title": title, "body": body });
        if let (Some(d), Value::Object(x)) = (data.as_object_mut(), extra) {
            for (k, v) in x {
                d.insert(k, v);
            }
        }
        Proposal { target_type: "documents", target_id: None, op: "create", data, meta: json!({}) }
    }
}

/// Drop the `null` fields of an object, so a draft's data holds only what was proposed.
pub(crate) fn compact(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.into_iter().filter(|(_, v)| !v.is_null()).collect()),
        other => other,
    }
}

/// Text that must not be blank, trimmed.
pub(crate) fn required_text(field: &str, s: &str) -> CoreResult<String> {
    let t = s.trim();
    if t.is_empty() {
        return Err(CoreError::invalid(field, "This can't be blank"));
    }
    Ok(t.to_string())
}

/// Name an invalid field by its place in a list (`changes[2].categoryId`).
pub(crate) fn at(list: &str, i: usize, e: CoreError) -> CoreError {
    match e {
        CoreError::Invalid { field, message } => CoreError::invalid(format!("{list}[{i}].{field}"), message),
        other => other,
    }
}

/// Who proposed the drafts.
pub(crate) enum Origin {
    /// A connected AI app's draft tool (`feature_key` `mcp:<tool>`, no provenance).
    App { tool: &'static str, app_id: String },
    /// One of Hearth's AI features, with where its answer came from.
    Feature { key: &'static str, provenance: Provenance },
}

/// Check every proposal (an applyable target and op, a size that fits), then store all of them as
/// pending drafts in one transaction. Returns their ids, in order.
pub(crate) async fn store(ctx: &Ctx, origin: Origin, list: Vec<Proposal>) -> CoreResult<Vec<String>> {
    let hid = ctx.actor()?.household_id.clone();
    for p in &list {
        // A draft accept would refuse is a bug in whatever proposed it, never the guardian's.
        crate::commands::drafts::applyable(p.target_type, p.op)
            .map_err(|e| CoreError::Internal(format!("unapplyable draft proposed: {e}")))?;
    }
    let (feature_key, provenance, mcp_app_id) = match origin {
        Origin::App { tool, app_id } => (format!("mcp:{tool}"), None, Some(app_id)),
        Origin::Feature { key, provenance } => (key.to_string(), Some(provenance), None),
    };
    let drafts: Vec<NewDraft> = list
        .into_iter()
        .map(|p| NewDraft {
            source: Source::Ai,
            feature_key: feature_key.clone(),
            plugin_id: None,
            target_type: p.target_type.into(),
            target_id: p.target_id,
            payload: json!({ "op": p.op, "data": p.data, "meta": p.meta }),
            provenance: provenance.clone(),
            mcp_app_id: mcp_app_id.clone(),
        })
        .collect();
    drafts::create_all(ctx.pool(), &hid, drafts).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_takes_extra_fields_and_overrides() {
        let p = Proposal::document(
            "syllabus",
            "Math 5",
            "Week 1…",
            json!({ "courseId": "c1", "title": "Math 5 syllabus" }),
        );
        assert_eq!((p.target_type, p.op, p.target_id.clone()), ("documents", "create", None));
        assert_eq!(
            p.data,
            json!({ "kind": "syllabus", "title": "Math 5 syllabus", "body": "Week 1…", "courseId": "c1" })
        );
        assert_eq!(
            Proposal::document("k", "t", "b", Value::Null).data,
            json!({ "kind": "k", "title": "t", "body": "b" })
        );
    }
}
