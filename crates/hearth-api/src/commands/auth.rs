//! auth.* commands.

use hearth_core::auth::{session, users};
use hearth_core::household;
use hearth_core::{CoreError, CoreResult};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

/// Key a handler uses to hand a new session to the transport (cookie / desktop state).
pub const SESSION_KEY: &str = "_session";
/// Key a handler uses to ask the transport to forget the session.
pub const LOGOUT_KEY: &str = "_logout";

async fn me_value(ctx: &Ctx, user_id: &str, csrf: Option<&str>) -> CoreResult<Value> {
    let user = users::get(ctx.pool(), user_id).await?;
    let h = household::get(ctx.pool(), &user.household_id).await?;
    let student = match &user.student_id {
        Some(id) => Some(hearth_core::students::get(ctx.pool(), id).await?),
        None => None,
    };
    Ok(json!({
        "user": user,
        "role": user.role,
        "household": { "id": h.id, "name": h.name, "timezone": h.timezone },
        "student": student,
        "csrfToken": csrf,
    }))
}

async fn signed_in(ctx: &Ctx, user: users::User) -> CoreResult<Value> {
    let actor = user.actor()?;
    let s = session::create(ctx.pool(), &user.id, actor.role, None).await?;
    let mut v = me_value(ctx, &user.id, Some(&s.csrf_token)).await?;
    v[SESSION_KEY] = json!({ "id": s.id, "csrfToken": s.csrf_token });
    Ok(v)
}

#[derive(Deserialize, Default)]
struct StatusReq {
    /// Hosted mode: the household sign-in code from the student sign-in link.
    household: Option<String>,
}

async fn status(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let hosted = ctx.app.config.server.hosted;
    let req: StatusReq = if v.is_null() { StatusReq::default() } else { parse(v)? };
    let setup_needed = !hosted && !users::has_guardian(ctx.pool()).await?;
    let me = match (&ctx.actor, &ctx.session_id) {
        (Some(a), Some(sid)) => {
            let csrf = session::validate(ctx.pool(), sid).await.ok().map(|v| v.session.csrf_token);
            Some(me_value(&ctx, &a.user_id, csrf.as_deref()).await?)
        }
        _ => None,
    };
    let (tiles, household_name) = if setup_needed {
        (vec![], None)
    } else if hosted {
        // Never list one family's children to another: tiles only for the code's household.
        match req.household.as_deref() {
            Some(code) => match users::household_for_code(ctx.pool(), code).await? {
                Some(h) => {
                    let name = household::get(ctx.pool(), &h).await?.name;
                    (users::student_tiles(ctx.pool(), Some(&h)).await?, Some(name))
                }
                None => (vec![], None),
            },
            None => (vec![], None),
        }
    } else {
        (users::student_tiles(ctx.pool(), None).await?, household::first(ctx.pool()).await?.map(|h| h.name))
    };
    let jurisdictions = hearth_core::compliance::selectable_jurisdictions(ctx.pool()).await?;
    ok(
        json!({ "setupNeeded": setup_needed, "hosted": hosted, "signedIn": me.is_some(), "me": me, "studentTiles": tiles, "householdName": household_name, "jurisdictions": jurisdictions }),
    )
}

/// Hosted mode: a guardian creates an account and a new household (students never sign up).
async fn signup(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let req: users::SetupGuardian = parse(v)?;
    let (_h, user) = users::signup_guardian(ctx.pool(), req).await?;
    signed_in(&ctx, user).await
}

#[derive(Deserialize)]
struct CodeReq {
    #[serde(default)]
    rotate: bool,
}

async fn signin_code(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: CodeReq = if v.is_null() { CodeReq { rotate: false } } else { parse(v)? };
    let code = users::signin_code(ctx.pool(), &actor, r.rotate).await?;
    ok(json!({ "code": code, "path": format!("/login?student=1&household={code}") }))
}

async fn setup_guardian(ctx: Ctx, v: Value) -> CoreResult<Value> {
    if ctx.app.config.server.hosted {
        return Err(CoreError::forbidden("On a hosted Hearth, guardians sign up instead"));
    }
    let req: users::SetupGuardian = parse(v)?;
    let (_h, user) = users::setup_guardian(ctx.pool(), req).await?;
    signed_in(&ctx, user).await
}

#[derive(Deserialize)]
struct LoginReq {
    login: String,
    password: String,
}

async fn login(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let req: LoginReq = parse(v)?;
    let user = users::login(ctx.pool(), &req.login, &req.password).await?;
    signed_in(&ctx, user).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PinReq {
    student_id: String,
    pin: String,
    /// Hosted mode: the household sign-in code the tiles came from.
    household: Option<String>,
}

async fn login_student_pin(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let req: PinReq = parse(v)?;
    if ctx.app.config.server.hosted {
        let h = match req.household.as_deref() {
            Some(code) => users::household_for_code(ctx.pool(), code).await?,
            None => None,
        };
        let student_household: Option<String> = sqlx::query_scalar("SELECT household_id FROM student WHERE id=?")
            .bind(&req.student_id)
            .fetch_optional(ctx.pool())
            .await?;
        if h.is_none() || h != student_household {
            return Err(CoreError::forbidden("Unknown student"));
        }
    }
    let user = users::login_student_pin(ctx.pool(), &ctx.app.lockout, &req.student_id, &req.pin).await?;
    signed_in(&ctx, user).await
}

async fn logout(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    if let Some(sid) = &ctx.session_id {
        session::revoke(ctx.pool(), sid).await?;
    }
    ok(json!({ "ok": true, LOGOUT_KEY: true }))
}

async fn me(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let csrf = match &ctx.session_id {
        Some(sid) => session::validate(ctx.pool(), sid).await.ok().map(|v| v.session.csrf_token),
        None => None,
    };
    me_value(&ctx, &actor.user_id, csrf.as_deref()).await.map_err(|_| CoreError::forbidden("not signed in"))
}

pub fn register(r: &mut Registry) {
    r.add("auth.status", MinRole::Public, status);
    r.add("auth.setupGuardian", MinRole::Public, setup_guardian);
    r.add("auth.signup", MinRole::Public, signup);
    r.add("household.signinCode", MinRole::Guardian, signin_code);
    r.add("auth.login", MinRole::Public, login);
    r.add("auth.loginStudentPin", MinRole::Public, login_student_pin);
    r.add("auth.logout", MinRole::Member, logout);
    r.add("auth.me", MinRole::Member, me);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;

    pub fn setup_payload() -> Value {
        json!({ "guardianName": "Nick", "login": "nick", "password": "a long password", "householdName": "Demo Homeschool", "jurisdictionId": "US-TX", "timezone": "America/Chicago" })
    }

    #[tokio::test]
    async fn setup_twice_conflicts_and_wrong_password_forbidden() {
        let app = App::in_memory().await;
        let r = crate::registry();
        let ctx = Ctx { app, actor: None, session_id: None };
        let st = r.call(ctx.clone(), "auth.status", json!({})).await.unwrap();
        assert_eq!(st["setupNeeded"], true);
        let v = r.call(ctx.clone(), "auth.setupGuardian", setup_payload()).await.unwrap();
        assert_eq!(v["role"], "guardian");
        assert!(v[SESSION_KEY]["id"].as_str().unwrap().len() == 64);
        assert!(matches!(
            r.call(ctx.clone(), "auth.setupGuardian", setup_payload()).await,
            Err(CoreError::Conflict(_))
        ));
        let bad = r.call(ctx.clone(), "auth.login", json!({ "login": "nick", "password": "wrong password" })).await;
        assert!(matches!(bad, Err(CoreError::Forbidden(_))));
        let good =
            r.call(ctx.clone(), "auth.login", json!({ "login": "nick", "password": "a long password" })).await.unwrap();
        assert_eq!(good["household"]["name"], "Demo Homeschool");
        assert!(matches!(r.call(ctx, "auth.me", json!({})).await, Err(CoreError::Forbidden(_))));
    }
}
