//! Two-way calendar sync (v0.2). Source-of-truth rules:
//! - Hearth owns its blocks: they are pushed to the provider and Hearth's copy wins.
//! - Providers own their events: they come in as read-only "ghost" external events; Hearth never
//!   edits them. A guardian can **adopt** one, which makes a Hearth block and hides the ghost.
//!
//! Pulls are incremental (provider sync token + per-event etag); pushes only send what changed.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::scheduler::blocks::{self, NewBlock};
use crate::time::{format_iso, parse_iso};
use crate::{CoreError, CoreResult, audit};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEvent {
    pub id: String,
    pub etag: String,
    pub title: String,
    /// UTC ISO-8601.
    pub start: String,
    pub end: String,
    #[serde(default)]
    pub deleted: bool,
    /// Set on events Hearth itself pushed, so they are not pulled back in as ghosts.
    #[serde(default)]
    pub hearth_block: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Changes {
    pub events: Vec<RemoteEvent>,
    pub next_token: String,
}

/// An event Hearth wants on the provider calendar.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutEvent {
    pub hearth_block: String,
    pub title: String,
    pub start: String,
    pub end: String,
    pub rrule: Option<String>,
    pub timezone: String,
}

#[async_trait]
pub trait Provider: Send + Sync {
    /// Events changed since `token` (`None` = everything).
    async fn changes(&self, calendar_id: &str, token: Option<&str>) -> CoreResult<Changes>;
    /// Create (`remote_id = None`) or replace an event; returns its id and new etag.
    async fn upsert(&self, calendar_id: &str, remote_id: Option<&str>, ev: &OutEvent) -> CoreResult<(String, String)>;
    async fn delete(&self, calendar_id: &str, remote_id: &str) -> CoreResult<()>;
}

/// What a link stores in `config_json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LinkConfig {
    pub calendar_id: String,
    #[serde(default)]
    pub calendar_name: Option<String>,
    /// Events from this calendar belong to this student (`None` = the household / together lane).
    #[serde(default)]
    pub student_id: Option<String>,
    /// Push Hearth's blocks (for `student_id`'s lane, or all) to this calendar.
    #[serde(default)]
    pub push: bool,
    /// block id → (remote id, fingerprint of what was sent)
    #[serde(default)]
    pub pushed: BTreeMap<String, (String, String)>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub pushed: usize,
    pub unpushed: usize,
}

#[derive(sqlx::FromRow)]
struct LinkRow {
    household_id: String,
    config_json: String,
    sync_token: Option<String>,
}

/// One of the household's links; another household's is "not found".
async fn load(pool: &Pool, household_id: &str, link_id: &str) -> CoreResult<(LinkRow, LinkConfig)> {
    let row: LinkRow =
        sqlx::query_as("SELECT household_id, config_json, sync_token FROM calendar_link WHERE id=? AND household_id=?")
            .bind(link_id)
            .bind(household_id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(|| CoreError::not_found("calendar link"))?;
    let cfg: LinkConfig = serde_json::from_str(&row.config_json).map_err(CoreError::internal)?;
    Ok((row, cfg))
}

#[derive(sqlx::FromRow)]
struct OwnBlock {
    id: String,
    title: String,
    start_at: String,
    duration_min: i64,
    rrule: Option<String>,
    timezone: String,
}

/// Hearth's blocks this link should carry: local blocks in the student's lane (or all).
async fn own_blocks(pool: &Pool, household_id: &str, student: Option<&str>) -> CoreResult<Vec<OwnBlock>> {
    Ok(sqlx::query_as(
        "SELECT b.id, b.title, b.start_at, b.duration_min, b.rrule, b.timezone FROM schedule_block b
         WHERE b.household_id = ?1 AND b.source = 'local' AND b.deleted_at IS NULL
           AND (?2 IS NULL OR EXISTS (SELECT 1 FROM block_lane l WHERE l.block_id = b.id
                                      AND (l.student_id IS NULL OR l.student_id = ?2)))
         ORDER BY b.id",
    )
    .bind(household_id)
    .bind(student)
    .fetch_all(pool)
    .await?)
}

fn fingerprint(e: &OutEvent) -> String {
    format!("{}|{}|{}|{}", e.title, e.start, e.end, e.rrule.clone().unwrap_or_default())
}

/// Pull the provider's changes into ghosts, then push Hearth's changed blocks. The link must be
/// `household_id`'s, and `provider` that household's own account.
pub async fn sync_link(pool: &Pool, provider: &dyn Provider, household_id: &str, link_id: &str) -> CoreResult<Report> {
    let (row, mut cfg) = load(pool, household_id, link_id).await?;
    let mut report = Report::default();

    // Pull: providers own their events.
    let changes = provider.changes(&cfg.calendar_id, row.sync_token.as_deref()).await?;
    for ev in changes.events {
        if ev.hearth_block.is_some() {
            continue; // our own pushed copy
        }
        let existing: Option<(String, Option<String>)> =
            sqlx::query_as("SELECT id, etag FROM external_event WHERE calendar_link_id=? AND external_id=?")
                .bind(link_id)
                .bind(&ev.id)
                .fetch_optional(pool)
                .await?;
        if ev.deleted {
            if let Some((id, _)) = existing {
                sqlx::query("DELETE FROM external_event WHERE id=?").bind(id).execute(pool).await?;
                report.removed += 1;
            }
            continue;
        }
        parse_iso(&ev.start)?;
        parse_iso(&ev.end)?;
        match existing {
            Some((_, etag)) if etag.as_deref() == Some(ev.etag.as_str()) => {}
            Some((id, _)) => {
                sqlx::query("UPDATE external_event SET etag=?, title=?, start_at=?, end_at=? WHERE id=?")
                    .bind(&ev.etag)
                    .bind(&ev.title)
                    .bind(&ev.start)
                    .bind(&ev.end)
                    .bind(id)
                    .execute(pool)
                    .await?;
                report.updated += 1;
            }
            None => {
                sqlx::query(
                    "INSERT INTO external_event (id, calendar_link_id, external_id, etag, title, start_at, end_at, student_id)
                     VALUES (?,?,?,?,?,?,?,?)",
                )
                .bind(new_id())
                .bind(link_id)
                .bind(&ev.id)
                .bind(&ev.etag)
                .bind(&ev.title)
                .bind(&ev.start)
                .bind(&ev.end)
                .bind(&cfg.student_id)
                .execute(pool)
                .await?;
                report.added += 1;
            }
        }
    }

    // Push: Hearth owns its blocks.
    if cfg.push {
        let blocks = own_blocks(pool, &row.household_id, cfg.student_id.as_deref()).await?;
        for b in &blocks {
            let start = parse_iso(&b.start_at)?;
            let out = OutEvent {
                hearth_block: b.id.clone(),
                title: b.title.clone(),
                start: format_iso(start),
                end: format_iso(start + chrono::Duration::minutes(b.duration_min)),
                rrule: b.rrule.clone(),
                timezone: b.timezone.clone(),
            };
            let fp = fingerprint(&out);
            let prior = cfg.pushed.get(&b.id).cloned();
            if prior.as_ref().is_some_and(|(_, f)| *f == fp) {
                continue;
            }
            let (rid, _) = provider.upsert(&cfg.calendar_id, prior.as_ref().map(|p| p.0.as_str()), &out).await?;
            cfg.pushed.insert(b.id.clone(), (rid, fp));
            report.pushed += 1;
        }
        let gone: Vec<String> = cfg.pushed.keys().filter(|k| !blocks.iter().any(|b| &b.id == *k)).cloned().collect();
        for k in gone {
            if let Some((rid, _)) = cfg.pushed.remove(&k) {
                provider.delete(&cfg.calendar_id, &rid).await?;
                report.unpushed += 1;
            }
        }
    }

    sqlx::query("UPDATE calendar_link SET sync_token=?, config_json=?, last_synced_at=? WHERE id=?")
        .bind(&changes.next_token)
        .bind(serde_json::to_string(&cfg).map_err(CoreError::internal)?)
        .bind(crate::time::now_iso())
        .bind(link_id)
        .execute(pool)
        .await?;
    Ok(report)
}

/// Make a Hearth block from a ghost event; the ghost is hidden from then on.
pub async fn adopt(pool: &Pool, actor: &Actor, external_event_id: &str, category_id: &str) -> CoreResult<String> {
    actor.require_guardian()?;
    let ev: (String, String, String, Option<String>, String) = sqlx::query_as(
        "SELECT e.title, e.start_at, e.end_at, e.student_id, l.household_id FROM external_event e
         JOIN calendar_link l ON l.id = e.calendar_link_id WHERE e.id=? AND e.adopted_block_id IS NULL",
    )
    .bind(external_event_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("event"))?;
    if ev.4 != actor.household_id {
        return Err(CoreError::not_found("event"));
    }
    let (s, e) = (parse_iso(&ev.1)?, parse_iso(&ev.2)?);
    let b = blocks::create(
        pool,
        actor,
        NewBlock {
            title: ev.0.clone(),
            category_id: category_id.into(),
            start_at: format_iso(s),
            duration_min: (e - s).num_minutes().max(5),
            student_ids: ev.3.clone().into_iter().collect(),
            together: ev.3.is_none(),
            ..Default::default()
        },
    )
    .await?;
    sqlx::query("UPDATE external_event SET adopted_block_id=? WHERE id=?")
        .bind(&b.row.id)
        .bind(external_event_id)
        .execute(pool)
        .await?;
    audit::record(
        pool,
        Some(actor),
        "calendar.adoptEvent",
        external_event_id,
        serde_json::json!({ "block": b.row.id }),
    )
    .await?;
    Ok(b.row.id)
}

/// A provider kept in memory: for tests and for the "Not configured" fallback.
#[derive(Default)]
pub struct FakeProvider {
    inner: std::sync::Mutex<FakeState>,
}

#[derive(Default)]
struct FakeState {
    events: BTreeMap<String, RemoteEvent>,
    /// (change number, event id)
    log: Vec<(u64, String)>,
    seq: u64,
}

impl FakeProvider {
    /// Simulate a change made in the other calendar app.
    pub fn put_external(&self, id: &str, title: &str, start: &str, end: &str) {
        let mut s = self.inner.lock().unwrap();
        s.seq += 1;
        let seq = s.seq;
        s.events.insert(
            id.into(),
            RemoteEvent {
                id: id.into(),
                etag: format!("e{seq}"),
                title: title.into(),
                start: start.into(),
                end: end.into(),
                deleted: false,
                hearth_block: None,
            },
        );
        s.log.push((seq, id.into()));
    }

    pub fn delete_external(&self, id: &str) {
        let mut s = self.inner.lock().unwrap();
        s.seq += 1;
        let seq = s.seq;
        if let Some(e) = s.events.get_mut(id) {
            e.deleted = true;
            e.etag = format!("e{seq}");
        }
        s.log.push((seq, id.into()));
    }

    pub fn hearth_events(&self) -> Vec<RemoteEvent> {
        self.inner.lock().unwrap().events.values().filter(|e| e.hearth_block.is_some() && !e.deleted).cloned().collect()
    }
}

#[async_trait]
impl Provider for FakeProvider {
    async fn changes(&self, _: &str, token: Option<&str>) -> CoreResult<Changes> {
        let s = self.inner.lock().unwrap();
        let since: u64 = token.and_then(|t| t.parse().ok()).unwrap_or(0);
        let mut ids: Vec<&String> = s.log.iter().filter(|(n, _)| *n > since).map(|(_, id)| id).collect();
        ids.dedup();
        let events = ids.into_iter().filter_map(|id| s.events.get(id).cloned()).collect();
        Ok(Changes { events, next_token: s.seq.to_string() })
    }

    async fn upsert(&self, _: &str, remote_id: Option<&str>, ev: &OutEvent) -> CoreResult<(String, String)> {
        let mut s = self.inner.lock().unwrap();
        s.seq += 1;
        let seq = s.seq;
        let id = remote_id.map(str::to_string).unwrap_or_else(|| format!("h{seq}"));
        s.events.insert(
            id.clone(),
            RemoteEvent {
                id: id.clone(),
                etag: format!("e{seq}"),
                title: ev.title.clone(),
                start: ev.start.clone(),
                end: ev.end.clone(),
                deleted: false,
                hearth_block: Some(ev.hearth_block.clone()),
            },
        );
        s.log.push((seq, id.clone()));
        Ok((id, format!("e{seq}")))
    }

    async fn delete(&self, _: &str, remote_id: &str) -> CoreResult<()> {
        let mut s = self.inner.lock().unwrap();
        s.seq += 1;
        let seq = s.seq;
        if let Some(e) = s.events.get_mut(remote_id) {
            e.deleted = true;
        }
        s.log.push((seq, remote_id.into()));
        Ok(())
    }
}

/// Create a link for `provider` (`google`, `microsoft`, `caldav`). On a hosted Hearth (`hosted`)
/// a CalDAV calendar id is an address the server will request, so it must be https on the public
/// internet (ADR-160); the guarded client checks every request again.
pub async fn create_link(
    pool: &Pool,
    actor: &Actor,
    provider: &str,
    cfg: &LinkConfig,
    hosted: bool,
) -> CoreResult<String> {
    actor.require_guardian()?;
    if !["google", "microsoft", "caldav"].contains(&provider) {
        return Err(CoreError::invalid("provider", "Unknown calendar provider"));
    }
    if hosted && provider == "caldav" {
        let public =
            reqwest::Url::parse(&cfg.calendar_id).is_ok_and(|u| u.scheme() == "https" && crate::egress::public_url(&u));
        if !public {
            return Err(CoreError::invalid(
                "calendarId",
                format!("Pick one of the calendars CalDAV found: {}", crate::egress::NotPublic),
            ));
        }
    }
    if let Some(s) = &cfg.student_id {
        crate::students::get_in(pool, actor, s).await?;
    }
    let id = new_id();
    sqlx::query("INSERT INTO calendar_link (id, household_id, provider, config_json) VALUES (?,?,?,?)")
        .bind(&id)
        .bind(&actor.household_id)
        .bind(provider)
        .bind(serde_json::to_string(cfg).map_err(CoreError::internal)?)
        .execute(pool)
        .await?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::{conflicts, testkit::week};

    #[tokio::test]
    async fn pull_ghosts_push_blocks_adopt() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let fake = FakeProvider::default();
        fake.put_external("g1", "Dentist", "2026-11-12T19:30:00Z", "2026-11-12T20:30:00Z");
        fake.put_external("g2", "Soccer", "2026-11-13T22:00:00Z", "2026-11-13T23:00:00Z");
        let cfg = LinkConfig {
            calendar_id: "family".into(),
            student_id: Some(w.june.clone()),
            push: true,
            ..Default::default()
        };
        let link = create_link(&pool, &w.actor, "google", &cfg, false).await.unwrap();
        let other = Actor { household_id: "another household".into(), ..w.actor.clone() };
        assert!(matches!(
            sync_link(&pool, &FakeProvider::default(), &other.household_id, &link).await,
            Err(CoreError::NotFound(_))
        ));
        let june_block = blocks::create(
            &pool,
            &w.actor,
            NewBlock {
                title: "Phonics".into(),
                category_id: w.cat_june.clone(),
                start_at: "2026-11-12T15:00:00Z".into(),
                duration_min: 30,
                student_ids: vec![w.june.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let h = w.actor.household_id.clone();
        let r = sync_link(&pool, &fake, &h, &link).await.unwrap();
        assert_eq!((r.added, r.pushed), (2, 1));
        assert_eq!(fake.hearth_events().len(), 1);
        // Ghosts show in June's lane as read-only external occurrences.
        let from = parse_iso("2026-11-09T00:00:00Z").unwrap();
        let to = parse_iso("2026-11-16T00:00:00Z").unwrap();
        let ext = conflicts::external_occurrences(&pool, &w.actor.household_id, from, to).await.unwrap();
        assert_eq!(ext.len(), 2);
        assert!(ext.iter().all(|o| o.source == "external" && o.student_ids == vec![w.june.clone()]));

        // Incremental: nothing changed → nothing done; our pushed copy is not pulled back as a ghost.
        let r = sync_link(&pool, &fake, &h, &link).await.unwrap();
        assert_eq!(r, Report::default());

        // The other app moves the dentist and deletes soccer; Hearth renames phonics.
        fake.put_external("g1", "Dentist", "2026-11-12T20:00:00Z", "2026-11-12T21:00:00Z");
        fake.delete_external("g2");
        blocks::update(
            &pool,
            &w.actor,
            &june_block.row.id,
            blocks::BlockPatch { title: Some("Phonics & sight words".into()), ..Default::default() },
        )
        .await
        .unwrap();
        let r = sync_link(&pool, &fake, &h, &link).await.unwrap();
        assert_eq!((r.updated, r.removed, r.pushed), (1, 1, 1));
        assert_eq!(fake.hearth_events()[0].title, "Phonics & sight words");

        // Adopt the dentist: it becomes a Hearth block and the ghost disappears.
        let ghost: String =
            sqlx::query_scalar("SELECT id FROM external_event WHERE external_id='g1'").fetch_one(&pool).await.unwrap();
        let block = adopt(&pool, &w.actor, &ghost, &w.cat_june).await.unwrap();
        assert!(conflicts::external_occurrences(&pool, &w.actor.household_id, from, to).await.unwrap().is_empty());
        let b = blocks::get(&pool, &w.actor.household_id, &block).await.unwrap();
        assert_eq!((b.row.title.as_str(), b.row.start_at.as_str()), ("Dentist", "2026-11-12T20:00:00Z"));

        // Deleting a Hearth block removes its pushed copy, also when the block is kept for its done
        // history (ADR-170).
        crate::scheduler::ops::set_status(&pool, &w.actor, &june_block.row.id, "2026-11-12T15:00:00Z", "done")
            .await
            .unwrap();
        blocks::delete(&pool, &w.actor, &june_block.row.id).await.unwrap();
        let r = sync_link(&pool, &fake, &h, &link).await.unwrap();
        assert_eq!(r.unpushed, 1);
        // The adopted dentist block is Hearth's now, so it is pushed.
        assert_eq!(r.pushed, 1);
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(create_link(&pool, &eli, "google", &cfg, false).await.is_err());
        // A hosted CalDAV link must name an https calendar on the public internet.
        let inward = LinkConfig { calendar_id: "https://10.0.0.5/cal/".into(), ..cfg.clone() };
        assert!(create_link(&pool, &w.actor, "caldav", &inward, true).await.is_err());
        let plain = LinkConfig { calendar_id: "http://dav.example/cal/".into(), ..cfg.clone() };
        assert!(create_link(&pool, &w.actor, "caldav", &plain, true).await.is_err());
        assert!(create_link(&pool, &w.actor, "caldav", &plain, false).await.is_ok(), "a desktop decides for itself");
        let public = LinkConfig { calendar_id: "https://dav.example/cal/".into(), ..cfg.clone() };
        assert!(create_link(&pool, &w.actor, "caldav", &public, true).await.is_ok());
    }
}
