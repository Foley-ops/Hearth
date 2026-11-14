//! submission.*, attachment.*, comment.* commands.

use base64::Engine;
use hearth_core::submissions::{self, DraftInput, ListFilter, selfcheck};
use hearth_core::time::now_iso;
use hearth_core::{CoreError, CoreResult, attachments, ids::new_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssignmentReq {
    assignment_id: String,
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn draft(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AssignmentReq = parse(v)?;
    ok(submissions::get_or_create_draft(ctx.pool(), &actor, &r.assignment_id).await?)
}

/// The student portal's 30-second heartbeat while an assignment is on screen and in use.
async fn heartbeat(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AssignmentReq = parse(v)?;
    let counted =
        hearth_core::assignments::work_time::heartbeat(ctx.pool(), &actor, &r.assignment_id, chrono::Utc::now())
            .await?;
    ok(json!({ "counted": counted }))
}

async fn save(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(submissions::save_draft(ctx.pool(), &actor, parse::<DraftInput>(v)?).await?)
}

async fn submit(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    ok(submissions::submit(ctx.pool(), &actor, &r.id).await?)
}

async fn list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(submissions::list(ctx.pool(), &actor, &parse::<ListFilter>(v)?).await?)
}

async fn get(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    ok(submissions::get(ctx.pool(), &actor, &r.id).await?)
}

#[derive(Deserialize)]
struct ReturnReq {
    id: String,
    #[serde(default)]
    feedback: String,
}

async fn return_(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ReturnReq = parse(v)?;
    ok(submissions::return_for_revision(ctx.pool(), &actor, &r.id, &r.feedback).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecordedAnswer {
    item_id: String,
    value: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecordReq {
    submission_id: String,
    answers: Vec<RecordedAnswer>,
}

/// Answers the student wrote on paper, recorded on turned-in work (an accepted photo-answers
/// draft, S335). Guardian only; never overwrites an answer; never sets a grade.
async fn record_answers(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: RecordReq = parse(v)?;
    let answers: Vec<submissions::AnswerInput> =
        r.answers.into_iter().map(|a| submissions::AnswerInput { item_id: a.item_id, value: Some(a.value) }).collect();
    ok(submissions::record_answers(ctx.pool(), &actor, &r.submission_id, &answers).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixedReq {
    id: String,
    item_ids: Vec<String>,
}

async fn mark_fixed(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: FixedReq = parse(v)?;
    ok(selfcheck::mark_fixed(ctx.pool(), &actor, &r.id, &r.item_ids).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnerReq {
    owner_type: String,
    owner_id: String,
}

async fn attachment_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: OwnerReq = parse(v)?;
    ok(attachments::list(ctx.pool(), &actor, &r.owner_type, &r.owner_id).await?)
}

async fn attachment_delete(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    attachments::delete(ctx.pool(), &actor, &r.id).await?;
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadReq {
    owner_type: String,
    owner_id: String,
    name: Option<String>,
    mime: Option<String>,
    data_base64: String,
}

/// Upload over IPC (the desktop window has no HTTP server); same rules as `POST /api/upload`.
async fn attachment_upload(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: UploadReq = parse(v)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(r.data_base64.as_bytes())
        .map_err(|_| CoreError::invalid("file", "The file could not be read"))?;
    if bytes.len() > ctx.app.config.max_upload_bytes() {
        return Err(CoreError::invalid("file", "File is too large"));
    }
    let app = &ctx.app;
    ok(attachments::create(
        &app.pool,
        &app.blobs_for(&actor.household_id),
        &actor,
        &r.owner_type,
        &r.owner_id,
        &bytes,
        r.mime.as_deref(),
        r.name.as_deref(),
    )
    .await?)
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct CommentReq {
    target_type: String,
    target_id: String,
    body: Option<String>,
    anchor: Option<Value>,
}

/// Comments attach to a submission the actor can see (students: their own).
async fn check_target(ctx: &Ctx, r: &CommentReq) -> CoreResult<()> {
    let actor = ctx.actor()?;
    match r.target_type.as_str() {
        "submission" => submissions::get(ctx.pool(), actor, &r.target_id).await.map(|_| ()),
        _ => Err(CoreError::invalid("targetType", "Comments go on submissions")),
    }
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Comment {
    id: String,
    target_type: String,
    target_id: String,
    anchor_json: Option<String>,
    author_id: String,
    body: String,
    created_at: String,
}

async fn comment_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: CommentReq = parse(v)?;
    check_target(&ctx, &r).await?;
    let rows: Vec<Comment> =
        sqlx::query_as("SELECT * FROM comment WHERE target_type=? AND target_id=? ORDER BY created_at")
            .bind(&r.target_type)
            .bind(&r.target_id)
            .fetch_all(ctx.pool())
            .await?;
    ok(rows)
}

async fn comment_add(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: CommentReq = parse(v)?;
    check_target(&ctx, &r).await?;
    let body = r.body.clone().unwrap_or_default();
    if body.trim().is_empty() {
        return Err(CoreError::invalid("body", "Write a comment"));
    }
    let id = new_id();
    sqlx::query(
        "INSERT INTO comment (id,target_type,target_id,anchor_json,author_id,body,created_at) VALUES (?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&r.target_type)
    .bind(&r.target_id)
    .bind(r.anchor.as_ref().map(|a| a.to_string()))
    .bind(&actor.user_id)
    .bind(body.trim())
    .bind(now_iso())
    .execute(ctx.pool())
    .await?;
    ok(json!({ "id": id }))
}

pub fn register(r: &mut Registry) {
    r.add("submission.getOrCreateDraft", MinRole::Member, draft);
    r.add("submission.saveDraft", MinRole::Member, save);
    r.add("work.heartbeat", MinRole::Member, heartbeat);
    r.add("submission.submit", MinRole::Member, submit);
    r.add("submission.list", MinRole::Member, list);
    r.add("submission.get", MinRole::Member, get);
    r.add("submission.return", MinRole::Adult, return_);
    r.add("submission.markFixed", MinRole::Member, mark_fixed);
    r.add("submission.recordAnswers", MinRole::Guardian, record_answers);
    r.add("attachment.list", MinRole::Member, attachment_list);
    r.add("attachment.delete", MinRole::Member, attachment_delete);
    r.add("attachment.upload", MinRole::Member, attachment_upload);
    r.add("comment.list", MinRole::Member, comment_list);
    r.add("comment.add", MinRole::Member, comment_add);
}
