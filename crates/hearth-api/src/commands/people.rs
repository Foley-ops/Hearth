//! household.* and student.* commands.

use hearth_core::CoreResult;
use hearth_core::auth::users;
use hearth_core::household::{self, HouseholdPatch};
use hearth_core::students::{self, NewStudent, Student, StudentPatch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentView {
    #[serde(flatten)]
    pub student: Student,
    pub age: i32,
    pub has_pin: bool,
}

async fn view(ctx: &Ctx, s: Student) -> CoreResult<StudentView> {
    let tz = household::get(ctx.pool(), &s.household_id).await?.tz();
    let has_pin = users::student_user(ctx.pool(), &s.id).await?.is_some_and(|u| u.pin_hash.is_some());
    Ok(StudentView { age: s.age_today(tz), has_pin, student: s })
}

async fn household_get(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    ok(household::get(ctx.pool(), &ctx.actor()?.household_id).await?)
}

async fn household_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let patch: HouseholdPatch = parse(v)?;
    let h = household::update(ctx.pool(), &actor.household_id, patch).await?;
    hearth_core::audit::record(ctx.pool(), Some(&actor), "household.update", &h.id, json!({})).await?;
    ok(h)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct ListReq {
    include_archived: bool,
}

async fn student_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let req: ListReq = parse(v)?;
    let all = students::list(ctx.pool(), &actor.household_id, req.include_archived && actor.is_guardian()).await?;
    let mut out = Vec::new();
    for s in all {
        // A student sees only themself.
        if actor.is_student() && actor.student_id.as_deref() != Some(s.id.as_str()) {
            continue;
        }
        out.push(view(&ctx, s).await?);
    }
    ok(out)
}

async fn student_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let req: NewStudent = parse(v)?;
    let s = students::create(ctx.pool(), &actor, req).await?;
    ok(view(&ctx, s).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateReq {
    id: String,
    #[serde(flatten)]
    patch: StudentPatch,
}

async fn student_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let req: UpdateReq = parse(v)?;
    let s = students::update(ctx.pool(), &actor, &req.id, req.patch).await?;
    ok(view(&ctx, s).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PinReq {
    id: String,
    pin: String,
}

async fn student_set_pin(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let req: PinReq = parse(v)?;
    users::set_student_pin(ctx.pool(), &actor, &req.id, &req.pin).await?;
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveReq {
    id: String,
    #[serde(default = "yes")]
    archived: bool,
}

fn yes() -> bool {
    true
}

async fn student_archive(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let req: ArchiveReq = parse(v)?;
    let s = students::archive(ctx.pool(), &actor, &req.id, req.archived).await?;
    ok(view(&ctx, s).await?)
}

pub fn register(r: &mut Registry) {
    r.add("household.get", MinRole::Member, household_get);
    r.add("household.update", MinRole::Guardian, household_update);
    r.add("student.list", MinRole::Member, student_list);
    r.add("student.create", MinRole::Guardian, student_create);
    r.add("student.update", MinRole::Guardian, student_update);
    r.add("student.setPin", MinRole::Guardian, student_set_pin);
    r.add("student.archive", MinRole::Guardian, student_archive);
}

#[cfg(test)]
mod tests {
    use crate::testkit::Kit;
    use serde_json::json;

    #[tokio::test]
    async fn household_and_student_commands() {
        let k = Kit::new().await;
        let h = k.guardian("household.get", json!({})).await.unwrap();
        assert_eq!(h["name"], "Demo Homeschool");
        let u = k.guardian("household.update", json!({ "dayEnd": "15:30" })).await.unwrap();
        assert_eq!(u["dayEnd"], "15:30");
        let list = k.guardian("student.list", json!({})).await.unwrap();
        assert_eq!(list.as_array().unwrap().len(), 2);
        assert!(list[0]["age"].as_i64().unwrap() >= 10);
        // Student sees only themself.
        let own = k.as_student(&k.eli, "student.list", json!({})).await.unwrap();
        assert_eq!(own.as_array().unwrap().len(), 1);
        assert_eq!(own[0]["id"], k.eli);
        let made =
            k.guardian("student.create", json!({ "displayName": "Ada", "birthdate": "2018-01-02" })).await.unwrap();
        let id = made["id"].as_str().unwrap().to_string();
        let up = k.guardian("student.update", json!({ "id": id, "gradeLabel": "2nd grade" })).await.unwrap();
        assert_eq!(up["gradeLabel"], "2nd grade");
        k.guardian("student.setPin", json!({ "id": id, "pin": "1357" })).await.unwrap();
        let ar = k.guardian("student.archive", json!({ "id": id })).await.unwrap();
        assert_eq!(ar["archived"], true);
        assert!(
            k.as_student(&k.eli, "student.create", json!({ "displayName": "X", "birthdate": "2018-01-02" }))
                .await
                .is_err()
        );
    }
}
