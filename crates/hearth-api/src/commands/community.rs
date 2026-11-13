//! community.* commands: the guardian-only parent community over Matrix. Every command is
//! `MinRole::Guardian`; students and co-teachers never reach it. The Matrix session is kept in
//! the local settings table (`community_session:<household>`) and is never exported.

use base64::Engine;
use hearth_community_client::{CommunityClient, Config, Error, Session};
use hearth_core::{CoreError, CoreResult};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

pub const SESSION_PREFIX: &str = "community_session:";
/// When this household first joined the community (for new-account limits).
const FIRST_SEEN_PREFIX: &str = "community_first_seen:";
/// The code of conduct version a guardian accepts at sign-in.
pub const CONDUCT_VERSION: &str = "2026-11";
/// How long an account counts as new.
const NEW_ACCOUNT_DAYS: i64 = 7;

/// (household, action) -> (window start, count)
type Hits = std::collections::HashMap<(String, &'static str), (std::time::Instant, u32)>;
static LIMITS: std::sync::OnceLock<std::sync::Mutex<Hits>> = std::sync::OnceLock::new();

/// Per-household limits, tighter for the first week (spam and pile-ons from fresh accounts).
async fn limit(ctx: &Ctx, action: &'static str) -> CoreResult<()> {
    let actor = ctx.actor()?;
    let first: Option<String> =
        hearth_core::settings::get(ctx.pool(), &format!("{FIRST_SEEN_PREFIX}{}", actor.household_id)).await?;
    let new = first
        .and_then(|f| chrono::DateTime::parse_from_rfc3339(&f).ok())
        .is_none_or(|f| (chrono::Utc::now() - f.to_utc()).num_days() < NEW_ACCOUNT_DAYS);
    let (max, secs) = match (action, new) {
        ("message", true) => (20, 3600),
        ("message", false) => (200, 3600),
        ("group", true) => (2, 86_400),
        ("group", false) => (10, 86_400),
        ("direct", true) => (5, 86_400),
        (_, _) => (30, 86_400),
    };
    let mut hits = LIMITS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    let e = hits.entry((actor.household_id.clone(), action)).or_insert((now, 0));
    if now.duration_since(e.0).as_secs() >= secs {
        *e = (now, 0);
    }
    e.1 += 1;
    if e.1 > max {
        let who = if new { "New community accounts" } else { "Accounts" };
        let per = if secs == 3600 { "hour" } else { "day" };
        return Err(CoreError::Conflict(format!("{who} can do this at most {max} times per {per}. Try again later.")));
    }
    Ok(())
}

fn key(household_id: &str) -> String {
    format!("{SESSION_PREFIX}{household_id}")
}

fn config(ctx: &Ctx) -> Config {
    let h = ctx.app.config.community.homeserver.trim();
    Config { homeserver: (!h.is_empty()).then(|| h.to_string()) }
}

fn map(e: Error) -> CoreError {
    match e {
        Error::NotConfigured => CoreError::Unavailable(e.to_string()),
        Error::Invalid(m) => CoreError::invalid("community", m),
        Error::Server(m) => CoreError::Unavailable(format!("The community server said: {m}")),
    }
}

async fn session(ctx: &Ctx) -> CoreResult<Option<Session>> {
    let actor = ctx.actor()?;
    hearth_core::settings::get::<Session>(ctx.pool(), &key(&actor.household_id)).await
}

async fn client(ctx: &Ctx) -> CoreResult<CommunityClient> {
    if config(ctx).homeserver.is_none() {
        return Err(map(Error::NotConfigured));
    }
    let s = session(ctx).await?.ok_or_else(|| CoreError::invalid("community", "Sign in to the community first"))?;
    CommunityClient::restore(&s).await.map_err(map)
}

async fn status(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let cfg = config(&ctx);
    let s = session(&ctx).await?;
    ok(json!({
        "configured": cfg.homeserver.is_some(),
        "homeserver": cfg.homeserver,
        "signedIn": cfg.homeserver.is_some() && s.is_some(),
        "userId": s.as_ref().map(|s| s.user_id().to_string()),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SignIn {
    username: String,
    password: String,
    /// The guardian ticked "I agree to the code of conduct".
    #[serde(default)]
    accept_conduct: bool,
}

async fn sign_in(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: SignIn = parse(v)?;
    let actor = ctx.actor()?.clone();
    if !r.accept_conduct {
        return Err(CoreError::invalid("acceptConduct", "Agree to the community code of conduct to sign in"));
    }
    let (_, s) = CommunityClient::login(&config(&ctx), &r.username, &r.password).await.map_err(map)?;
    hearth_core::settings::set(ctx.pool(), &key(&actor.household_id), &s).await?;
    let conduct = json!({ "conduct": CONDUCT_VERSION });
    hearth_core::audit::record(ctx.pool(), Some(&actor), "community.signIn", s.user_id(), conduct).await?;
    let who = json!({ "userId": s.user_id() });
    hearth_core::privacy::record(ctx.pool(), &actor, "community_conduct", CONDUCT_VERSION, None, who).await?;
    let first = format!("{FIRST_SEEN_PREFIX}{}", actor.household_id);
    if hearth_core::settings::get::<String>(ctx.pool(), &first).await?.is_none() {
        hearth_core::settings::set(ctx.pool(), &first, &hearth_core::time::now_iso()).await?;
    }
    status(ctx, Value::Null).await
}

async fn sign_out(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    sqlx::query("DELETE FROM setting WHERE key=?").bind(key(&actor.household_id)).execute(ctx.pool()).await?;
    status(ctx, Value::Null).await
}

async fn rooms(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ok(client(&ctx).await?.rooms().await.map_err(map)?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoomReq {
    room_id: String,
}

async fn messages(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: RoomReq = parse(v)?;
    let c = client(&ctx).await?;
    let blocked = c.blocked().await.unwrap_or_default();
    let mut list = c.messages(&r.room_id, 50).await.map_err(map)?;
    list.retain(|m| !blocked.contains(&m.sender));
    ok(list)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendReq {
    room_id: String,
    body: String,
}

async fn send(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: SendReq = parse(v)?;
    limit(&ctx, "message").await?;
    ok(json!({ "eventId": client(&ctx).await?.send(&r.room_id, &r.body).await.map_err(map)? }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GroupReq {
    name: String,
    topic: Option<String>,
    #[serde(default)]
    invite: Vec<String>,
}

async fn create_group(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: GroupReq = parse(v)?;
    limit(&ctx, "group").await?;
    let id = client(&ctx).await?.create_group(&r.name, r.topic.as_deref(), &r.invite).await.map_err(map)?;
    ok(json!({ "roomId": id }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DirectReq {
    user_id: String,
}

async fn start_direct(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: DirectReq = parse(v)?;
    limit(&ctx, "direct").await?;
    ok(json!({ "roomId": client(&ctx).await?.create_direct(r.user_id.trim()).await.map_err(map)? }))
}

/// A local event as shared in a room.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventReq {
    title: String,
    /// RFC 3339 with offset, e.g. 2026-11-20T10:00:00-06:00.
    start: String,
    end: String,
    location: Option<String>,
}

fn check_event(e: &EventReq) -> CoreResult<(chrono::DateTime<chrono::Utc>, i64)> {
    let parse_t = |s: &str, f: &str| {
        chrono::DateTime::parse_from_rfc3339(s)
            .map(|d| d.to_utc())
            .map_err(|_| CoreError::invalid(f, "Use a date and time like 2026-11-20T10:00:00-06:00"))
    };
    let (s, e2) = (parse_t(&e.start, "start")?, parse_t(&e.end, "end")?);
    let minutes = (e2 - s).num_minutes();
    if e.title.trim().is_empty() || !(1..=24 * 60).contains(&minutes) {
        return Err(CoreError::invalid("end", "An event needs a title and lasts up to a day"));
    }
    Ok((s, minutes))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShareEventReq {
    room_id: String,
    #[serde(flatten)]
    event: EventReq,
}

async fn share_event(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ShareEventReq = parse(v)?;
    check_event(&r.event)?;
    limit(&ctx, "message").await?;
    let e = &r.event;
    let place = e.location.as_deref().map(|l| format!(" · {l}")).unwrap_or_default();
    let body = format!("📅 {} · {}{}", e.title.trim(), e.start, place);
    let payload =
        json!({ "kind": "event", "title": e.title.trim(), "start": e.start, "end": e.end, "location": e.location });
    ok(json!({ "eventId": client(&ctx).await?.send_hearth(&r.room_id, &body, payload).await.map_err(map)? }))
}

/// "Add to calendar": a shared event becomes a household block in this family's planner.
async fn add_event(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let e: EventReq = parse(v)?;
    let (start, minutes) = check_event(&e)?;
    let cat: Option<String> =
        sqlx::query_scalar("SELECT id FROM block_category WHERE household_id=? AND kind='appointment' LIMIT 1")
            .bind(&actor.household_id)
            .fetch_optional(ctx.pool())
            .await?;
    let cat = cat.ok_or_else(|| CoreError::invalid("category", "Add an appointment category first"))?;
    let b = hearth_core::scheduler::blocks::insert(
        ctx.pool(),
        &actor.household_id,
        &hearth_core::scheduler::blocks::NewBlock {
            title: e.title.trim().to_string(),
            category_id: cat,
            start_at: hearth_core::time::format_iso(start),
            duration_min: minutes,
            together: true,
            notes: Some(match &e.location {
                Some(l) => format!("From the community · {l}"),
                None => "From the community".into(),
            }),
            ..Default::default()
        },
    )
    .await?;
    hearth_core::audit::record(ctx.pool(), Some(&actor), "community.addEvent", &b.row.id, json!({})).await?;
    ok(json!({ "blockId": b.row.id }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharePackReq {
    room_id: String,
    pack_id: String,
}

/// Share an installed content pack (data only) so another guardian can install it.
async fn share_pack(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: SharePackReq = parse(v)?;
    limit(&ctx, "message").await?;
    let row: Option<(String, String, String)> =
        sqlx::query_as("SELECT title, version, manifest_json FROM pack WHERE id=? AND kind='content-pack'")
            .bind(&r.pack_id)
            .fetch_optional(ctx.pool())
            .await?;
    let (title, version, manifest) = row.ok_or_else(|| CoreError::not_found("pack"))?;
    let rec: hearth_core::plugins::Installed = serde_json::from_str(&manifest).map_err(CoreError::internal)?;
    let bytes = ctx.blobs()?.get(&rec.blob)?;
    let payload = json!({
        "kind": "pack", "packId": r.pack_id, "title": title, "version": version,
        "dataBase64": base64::engine::general_purpose::STANDARD.encode(bytes),
    });
    let body = format!("📦 Shared a pack: {title} {version}");
    ok(json!({ "eventId": client(&ctx).await?.send_hearth(&r.room_id, &body, payload).await.map_err(map)? }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShareLessonReq {
    room_id: String,
    lesson_id: String,
}

/// Share a lesson plan: its title, objectives and length (no student data).
async fn share_lesson(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ShareLessonReq = parse(v)?;
    limit(&ctx, "message").await?;
    let l = hearth_core::lessons::get(ctx.pool(), &actor.household_id, &r.lesson_id).await?;
    let payload =
        json!({ "kind": "lesson", "title": l.title, "objectives": l.objectives, "estMinutes": l.est_minutes });
    let body = format!("📝 Shared a lesson plan: {}", l.title);
    ok(json!({ "eventId": client(&ctx).await?.send_hearth(&r.room_id, &body, payload).await.map_err(map)? }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportReq {
    room_id: String,
    event_id: String,
    #[serde(default)]
    reason: String,
}

async fn report(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ReportReq = parse(v)?;
    client(&ctx).await?.report(&r.room_id, &r.event_id, &r.reason).await.map_err(map)?;
    let actor = ctx.actor()?.clone();
    let room = json!({ "roomId": r.room_id });
    hearth_core::audit::record(ctx.pool(), Some(&actor), "community.report", &r.event_id, room).await?;
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlockReq {
    user_id: String,
    #[serde(default = "yes")]
    blocked: bool,
}

fn yes() -> bool {
    true
}

async fn block(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: BlockReq = parse(v)?;
    ok(client(&ctx).await?.set_blocked(&r.user_id, r.blocked).await.map_err(map)?)
}

async fn blocked(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ok(client(&ctx).await?.blocked().await.map_err(map)?)
}

async fn my_level(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: RoomReq = parse(v)?;
    let level = client(&ctx).await?.my_level(&r.room_id).await.map_err(map)?;
    ok(json!({ "level": level, "moderator": level >= hearth_community_client::MODERATOR_LEVEL }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModeratorReq {
    room_id: String,
    user_id: String,
    moderator: bool,
}

async fn set_moderator(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ModeratorReq = parse(v)?;
    client(&ctx).await?.set_moderator(&r.room_id, &r.user_id, r.moderator).await.map_err(map)?;
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoveReq {
    room_id: String,
    user_id: String,
    #[serde(default)]
    reason: String,
}

async fn remove_member(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: RemoveReq = parse(v)?;
    client(&ctx).await?.remove_member(&r.room_id, &r.user_id, &r.reason).await.map_err(map)?;
    ok(json!({ "ok": true }))
}

async fn take_down(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ReportReq = parse(v)?;
    client(&ctx).await?.redact(&r.room_id, &r.event_id, &r.reason).await.map_err(map)?;
    ok(json!({ "ok": true }))
}

pub fn register(r: &mut Registry) {
    r.add("community.report", MinRole::Guardian, report);
    r.add("community.block", MinRole::Guardian, block);
    r.add("community.blocked", MinRole::Guardian, blocked);
    r.add("community.myLevel", MinRole::Guardian, my_level);
    r.add("community.setModerator", MinRole::Guardian, set_moderator);
    r.add("community.removeMember", MinRole::Guardian, remove_member);
    r.add("community.takeDown", MinRole::Guardian, take_down);
    r.add("community.status", MinRole::Guardian, status);
    r.add("community.signIn", MinRole::Guardian, sign_in);
    r.add("community.signOut", MinRole::Guardian, sign_out);
    r.add("community.rooms", MinRole::Guardian, rooms);
    r.add("community.messages", MinRole::Guardian, messages);
    r.add("community.send", MinRole::Guardian, send);
    r.add("community.createGroup", MinRole::Guardian, create_group);
    r.add("community.startDirect", MinRole::Guardian, start_direct);
    r.add("community.shareEvent", MinRole::Guardian, share_event);
    r.add("community.addEvent", MinRole::Guardian, add_event);
    r.add("community.sharePack", MinRole::Guardian, share_pack);
    r.add("community.shareLesson", MinRole::Guardian, share_lesson);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::testkit::Kit;

    #[tokio::test]
    async fn guardian_signs_in_talks_shares_and_adds_an_event() {
        let (url, st) = hearth_community_client::mock::spawn().await;
        let k = Kit::with_config(|c| c.community.homeserver = url.clone()).await;
        let g = k.guardian.clone();
        let s = k.as_actor(&g, "community.status", json!({})).await.unwrap();
        assert_eq!((s["configured"].as_bool(), s["signedIn"].as_bool()), (Some(true), Some(false)));
        assert!(k.as_actor(&g, "community.rooms", json!({})).await.is_err(), "sign in first");
        let refused = k.as_actor(&g, "community.signIn", json!({ "username": "ana", "password": "pw" })).await;
        assert!(refused.is_err_and(|e| e.to_string().contains("code of conduct")));
        assert!(k.as_actor(&g, "community.rooms", json!({})).await.is_err(), "no conduct, no sign-in");
        let ok_in = json!({ "username": "ana", "password": "pw", "acceptConduct": true });
        k.as_actor(&g, "community.signIn", ok_in).await.unwrap();
        let rooms = k.as_actor(&g, "community.rooms", json!({})).await.unwrap();
        let room = rooms[0]["roomId"].as_str().unwrap().to_string();
        k.as_actor(&g, "community.send", json!({ "roomId": room, "body": "Hello co-op" })).await.unwrap();
        let ev = json!({ "roomId": room, "title": "Park day", "start": "2026-11-20T10:00:00-06:00", "end": "2026-11-20T12:00:00-06:00", "location": "Zilker Park" });
        k.as_actor(&g, "community.shareEvent", ev).await.unwrap();
        let msgs = k.as_actor(&g, "community.messages", json!({ "roomId": room })).await.unwrap();
        let shared = msgs.as_array().unwrap().last().unwrap()["hearth"].clone();
        assert_eq!(shared["kind"], "event");
        let added = k.as_actor(&g, "community.addEvent", shared).await.unwrap();
        let start: String = sqlx::query_scalar("SELECT start_at FROM schedule_block WHERE id=?")
            .bind(added["blockId"].as_str().unwrap())
            .fetch_one(&k.app.pool)
            .await
            .unwrap();
        assert!(start.starts_with("2026-11-20T16:00:00"), "{start}");
        let lesson = k.eli_lesson.clone();
        k.as_actor(&g, "community.shareLesson", json!({ "roomId": room, "lessonId": lesson })).await.unwrap();
        let group = k.as_actor(&g, "community.createGroup", json!({ "name": "Math circle" })).await.unwrap();
        assert!(group["roomId"].as_str().unwrap().starts_with('!'));
        // The session is kept locally (and the exporter skips community_session:* keys).
        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM setting WHERE key LIKE 'community_session:%'")
            .fetch_one(&k.app.pool)
            .await
            .unwrap();
        assert_eq!(kept, 1);
        // Moderation: block hides a sender, report reaches the server, moderators can take down.
        let rude = st.lock().unwrap().rooms.get_mut(&room).unwrap().say("@troll:hearth.test", "rude");
        let rep = json!({ "roomId": room, "eventId": rude, "reason": "Insults" });
        k.as_actor(&g, "community.report", rep).await.unwrap();
        assert_eq!(st.lock().unwrap().reports.len(), 1);
        k.as_actor(&g, "community.block", json!({ "userId": "@troll:hearth.test" })).await.unwrap();
        let msgs = k.as_actor(&g, "community.messages", json!({ "roomId": room })).await.unwrap();
        assert!(!msgs.to_string().contains("@troll:hearth.test"), "blocked senders are hidden");
        let lvl = k.as_actor(&g, "community.myLevel", json!({ "roomId": room })).await.unwrap();
        assert_eq!(lvl["moderator"], true);
        let m = json!({ "roomId": room, "userId": "@bo:hearth.test", "moderator": true });
        k.as_actor(&g, "community.setModerator", m).await.unwrap();
        let td = json!({ "roomId": room, "eventId": rude, "reason": "Conduct" });
        k.as_actor(&g, "community.takeDown", td).await.unwrap();
        let rm = json!({ "roomId": room, "userId": "@troll:hearth.test" });
        k.as_actor(&g, "community.removeMember", rm).await.unwrap();
        // New accounts: at most 2 groups a day (one was made above).
        k.as_actor(&g, "community.createGroup", json!({ "name": "Second" })).await.unwrap();
        let third = k.as_actor(&g, "community.createGroup", json!({ "name": "Third" })).await;
        assert!(third.is_err_and(|e| e.to_string().contains("New community accounts")));
        k.as_actor(&g, "community.signOut", json!({})).await.unwrap();
        assert_eq!(st.lock().unwrap().rooms.len(), 3);
    }

    #[tokio::test]
    async fn without_a_homeserver_the_community_is_hidden() {
        let k = Kit::new().await;
        let s = k.as_actor(&k.guardian, "community.status", json!({})).await.unwrap();
        assert_eq!(s["configured"], false);
        assert!(
            k.as_actor(&k.guardian, "community.signIn", json!({ "username": "a", "password": "b" })).await.is_err()
        );
    }
}
