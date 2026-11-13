//! Configured AI providers (`ai_provider`), their keys, and opening them.
//!
//! Locality comes from the base URL, never from what someone says about it: loopback, private and
//! link-local addresses, `localhost` and `*.local` names are Local; everything else is Cloud,
//! including a DNS name that happens to resolve to a private address. A cloud provider must use
//! HTTPS. On a hosted Hearth every provider is Cloud and private hosts are refused, so the server
//! cannot be pointed at its own network.

use std::net::IpAddr;
use std::sync::Arc;

use serde::Serialize;
use serde_json::json;

use super::Locality;
use super::anthropic::Anthropic;
use super::key::ApiKey;
use super::openai::{Endpoint, OpenAiCompat};
use super::provider::Provider;
use super::secrets::SecretStore;
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit, ids, time};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    OpenaiCompat,
    Anthropic,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::OpenaiCompat => "openai_compat",
            ProviderKind::Anthropic => "anthropic",
        }
    }

    pub fn parse(s: &str) -> CoreResult<Self> {
        match s {
            "openai_compat" => Ok(ProviderKind::OpenaiCompat),
            "anthropic" => Ok(ProviderKind::Anthropic),
            _ => Err(CoreError::invalid("kind", "Choose an OpenAI-compatible or an Anthropic provider")),
        }
    }
}

/// A provider row. It never holds a key, only the reference to one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRow {
    pub id: String,
    pub household_id: String,
    pub kind: ProviderKind,
    pub label: String,
    pub base_url: String,
    pub locality: Locality,
    pub secret_ref: Option<String>,
}

impl ProviderRow {
    pub fn endpoint(&self) -> Endpoint {
        Endpoint { id: self.id.clone(), base_url: self.base_url.clone(), locality: self.locality }
    }
}

/// What Settings → AI shows: never the key, only whether there is one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderView {
    pub id: String,
    pub kind: ProviderKind,
    pub label: String,
    pub base_url: String,
    pub locality: Locality,
    pub has_key: bool,
}

pub struct NewProvider {
    pub kind: ProviderKind,
    pub label: String,
    pub base_url: String,
    pub api_key: Option<ApiKey>,
}

fn private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified(),
        IpAddr::V6(v6) => {
            let seg0 = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || (seg0 & 0xfe00) == 0xfc00 // unique local fc00::/7
                || (seg0 & 0xffc0) == 0xfe80 // link-local fe80::/10
                || v6.to_ipv4_mapped().is_some_and(|v4| private_ip(IpAddr::V4(v4)))
        }
    }
}

/// Where a base URL points, and whether Hearth accepts it.
pub fn classify_base_url(url: &str, hosted: bool) -> CoreResult<Locality> {
    let bad = |m: &str| Err(CoreError::invalid("baseUrl", m));
    let u = reqwest::Url::parse(url.trim()).map_err(|_| CoreError::invalid("baseUrl", "That is not a valid URL"))?;
    if !matches!(u.scheme(), "http" | "https") {
        return bad("Use an http or https URL");
    }
    if !u.username().is_empty() || u.password().is_some() || u.query().is_some() || u.fragment().is_some() {
        return bad("Leave out user names, passwords and anything after ? or #; the API key has its own field");
    }
    let Some(host) = u.host_str().map(|h| h.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase()) else {
        return bad("The URL needs a host");
    };
    let local = match host.parse::<IpAddr>() {
        Ok(ip) => private_ip(ip),
        Err(_) => host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local"),
    };
    if hosted {
        if local {
            return bad("On a hosted Hearth, AI providers must be public services");
        }
        if u.scheme() != "https" {
            return bad("Cloud providers must use https");
        }
        return Ok(Locality::Cloud);
    }
    if local {
        return Ok(Locality::Local);
    }
    if u.scheme() != "https" {
        return bad("Cloud providers must use https");
    }
    Ok(Locality::Cloud)
}

type Row = (String, String, String, String, String, i64, Option<String>);

fn row_of(r: Row) -> CoreResult<ProviderRow> {
    Ok(ProviderRow {
        id: r.0,
        household_id: r.1,
        kind: ProviderKind::parse(&r.2)?,
        label: r.3,
        base_url: r.4,
        locality: if r.5 != 0 { Locality::Local } else { Locality::Cloud },
        secret_ref: r.6,
    })
}

const COLS: &str = "id, household_id, kind, label, base_url, is_local, secret_ref";

/// One of the household's providers.
pub async fn get(pool: &Pool, household_id: &str, id: &str) -> CoreResult<ProviderRow> {
    let r: Option<Row> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLS} FROM ai_provider WHERE id=? AND household_id=?")))
            .bind(id)
            .bind(household_id)
            .fetch_optional(pool)
            .await?;
    row_of(r.ok_or_else(|| CoreError::not_found("AI provider"))?)
}

/// Every provider of the household.
pub async fn rows(pool: &Pool, household_id: &str) -> CoreResult<Vec<ProviderRow>> {
    let rs: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM ai_provider WHERE household_id=? ORDER BY created_at, rowid"
    )))
    .bind(household_id)
    .fetch_all(pool)
    .await?;
    rs.into_iter().map(row_of).collect()
}

fn check_label(label: &str) -> CoreResult<String> {
    let l = label.trim();
    if l.is_empty() || l.chars().count() > 80 {
        return Err(CoreError::invalid("label", "Give the provider a name (up to 80 characters)"));
    }
    Ok(l.to_string())
}

/// Add a provider (guardians only). The key, if any, goes to the secret store; the row keeps only
/// its reference.
pub async fn add(
    pool: &Pool,
    secrets: &dyn SecretStore,
    actor: &Actor,
    p: NewProvider,
    hosted: bool,
) -> CoreResult<ProviderRow> {
    actor.require_guardian()?;
    let label = check_label(&p.label)?;
    let locality = classify_base_url(&p.base_url, hosted)?;
    let id = ids::new_id();
    let secret_ref = p.api_key.as_ref().map(|_| format!("ai_provider:{id}"));
    if let (Some(r), Some(k)) = (&secret_ref, p.api_key) {
        secrets.put(&actor.household_id, r, k).await?;
    }
    let base_url = p.base_url.trim().trim_end_matches('/').to_string();
    sqlx::query(
        "INSERT INTO ai_provider (id, household_id, kind, label, base_url, is_local, secret_ref, created_at) VALUES (?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&actor.household_id)
    .bind(p.kind.as_str())
    .bind(&label)
    .bind(&base_url)
    .bind(locality == Locality::Local)
    .bind(&secret_ref)
    .bind(time::now_iso())
    .execute(pool)
    .await?;
    audit::record(
        pool,
        Some(actor),
        "ai.provider.add",
        &id,
        json!({ "provider_id": id, "kind": p.kind.as_str(), "label": label }),
    )
    .await?;
    get(pool, &actor.household_id, &id).await
}

/// Set or clear a provider's key (guardians only).
pub async fn set_key(
    pool: &Pool,
    secrets: &dyn SecretStore,
    actor: &Actor,
    id: &str,
    key: Option<ApiKey>,
) -> CoreResult<()> {
    actor.require_guardian()?;
    let row = get(pool, &actor.household_id, id).await?;
    let r = format!("ai_provider:{}", row.id);
    match key {
        Some(k) => secrets.put(&actor.household_id, &r, k).await?,
        None => secrets.delete(&actor.household_id, &r).await?,
    }
    let has = secrets.get(&actor.household_id, &r).await?.is_some();
    sqlx::query("UPDATE ai_provider SET secret_ref=? WHERE id=?")
        .bind(has.then_some(&r))
        .bind(&row.id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "ai.provider.key", &row.id, json!({ "provider_id": row.id, "hasKey": has })).await
}

/// The household's providers, for Settings → AI (guardians only).
pub async fn list(pool: &Pool, actor: &Actor) -> CoreResult<Vec<ProviderView>> {
    actor.require_guardian()?;
    Ok(rows(pool, &actor.household_id)
        .await?
        .into_iter()
        .map(|r| ProviderView {
            id: r.id,
            kind: r.kind,
            label: r.label,
            base_url: r.base_url,
            locality: r.locality,
            has_key: r.secret_ref.is_some(),
        })
        .collect())
}

/// Remove a provider: its key first, then the row (its models go with it).
pub async fn remove(pool: &Pool, secrets: &dyn SecretStore, actor: &Actor, id: &str) -> CoreResult<()> {
    actor.require_guardian()?;
    let row = get(pool, &actor.household_id, id).await?;
    if let Some(r) = &row.secret_ref {
        secrets.delete(&actor.household_id, r).await?;
    }
    sqlx::query("DELETE FROM ai_provider WHERE id=?").bind(&row.id).execute(pool).await?;
    audit::record(
        pool,
        Some(actor),
        "ai.provider.remove",
        &row.id,
        json!({ "provider_id": row.id, "label": row.label }),
    )
    .await
}

/// The key references of a household's providers (read before the household is deleted).
pub async fn secret_refs(pool: &Pool, household_id: &str) -> CoreResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT secret_ref FROM ai_provider WHERE household_id=? AND secret_ref IS NOT NULL")
        .bind(household_id)
        .fetch_all(pool)
        .await?)
}

/// Delete every stored key of a deleted household.
pub async fn forget_keys(secrets: &dyn SecretStore, household_id: &str, refs: &[String]) -> CoreResult<()> {
    for r in refs {
        secrets.delete(household_id, r).await?;
    }
    Ok(())
}

/// Opens a provider with its key. Tests swap in mocks.
#[async_trait::async_trait]
pub trait ProviderFactory: Send + Sync {
    async fn open(&self, row: &ProviderRow, key: Option<ApiKey>) -> CoreResult<Arc<dyn Provider>>;
}

/// The real adapters.
pub struct HttpProviderFactory;

#[async_trait::async_trait]
impl ProviderFactory for HttpProviderFactory {
    async fn open(&self, row: &ProviderRow, key: Option<ApiKey>) -> CoreResult<Arc<dyn Provider>> {
        Ok(match row.kind {
            ProviderKind::OpenaiCompat => Arc::new(OpenAiCompat::new(row.endpoint(), key)?),
            ProviderKind::Anthropic => Arc::new(Anthropic::new(row.endpoint(), key)?),
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Read;
    use std::time::Duration;

    use super::*;
    use crate::ai::DataClass;
    use crate::ai::mock::tests::request;
    use crate::ai::provider::Cleared;
    use crate::ai::secrets::{FileSecrets, MemorySecrets};
    use crate::ai::testing::{FakeServer, Reply};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[test]
    fn classify_base_url_table() {
        let local = [
            "http://127.0.0.1:11434/v1",
            "http://[::1]:8080",
            "http://10.0.0.5:1234/v1",
            "http://192.168.1.20:11434/v1",
            "http://172.16.4.1/v1",
            "http://169.254.1.1",
            "http://[fd00::1]:8080",
            "http://ollama.local:11434/v1",
            "http://localhost:11434/v1",
        ];
        for u in local {
            assert_eq!(classify_base_url(u, false).unwrap(), Locality::Local, "{u}");
            assert!(classify_base_url(u, true).is_err(), "hosted refuses {u}");
        }
        for u in [
            "https://api.openai.com/v1",
            "https://8.8.8.8/v1",
            "https://llm.example.internal/v1",
            "https://api.anthropic.com",
        ] {
            assert_eq!(classify_base_url(u, false).unwrap(), Locality::Cloud, "{u}");
            assert_eq!(classify_base_url(u, true).unwrap(), Locality::Cloud, "{u}");
        }
        for u in [
            "http://api.openai.com/v1",
            "https://user:pw@api.openai.com/v1",
            "https://api.openai.com/v1?key=sk-1",
            "https://api.openai.com/v1#x",
            "ftp://localhost",
            "not a url",
        ] {
            assert!(classify_base_url(u, false).is_err(), "{u}");
        }
    }

    fn new(kind: ProviderKind, url: &str, key: Option<&str>) -> NewProvider {
        NewProvider {
            kind,
            label: "Ollama".into(),
            base_url: url.into(),
            api_key: key.map(|k| ApiKey::new(k).unwrap()),
        }
    }

    #[tokio::test]
    async fn list_shows_has_key_only_and_remove_deletes_secret() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let s = MemorySecrets::default();
        let p = add(&pool, &s, &w.actor, new(ProviderKind::OpenaiCompat, "http://localhost:11434/v1/", None), false)
            .await
            .unwrap();
        assert_eq!(
            (p.locality, p.base_url.as_str(), p.secret_ref.clone()),
            (Locality::Local, "http://localhost:11434/v1", None)
        );
        let c = add(
            &pool,
            &s,
            &w.actor,
            new(ProviderKind::Anthropic, "https://api.anthropic.com", Some("sk-ant-test-1234567")),
            false,
        )
        .await
        .unwrap();
        let views = list(&pool, &w.actor).await.unwrap();
        assert_eq!(views.iter().map(|v| v.has_key).collect::<Vec<_>>(), [false, true]);
        assert!(!serde_json::to_string(&views).unwrap().contains("sk-ant"));
        set_key(&pool, &s, &w.actor, &p.id, Some(ApiKey::new("sk-local-1234567").unwrap())).await.unwrap();
        assert!(get(&pool, &w.actor.household_id, &p.id).await.unwrap().secret_ref.is_some());
        set_key(&pool, &s, &w.actor, &p.id, None).await.unwrap();
        assert!(get(&pool, &w.actor.household_id, &p.id).await.unwrap().secret_ref.is_none());
        let r = c.secret_ref.clone().unwrap();
        remove(&pool, &s, &w.actor, &c.id).await.unwrap();
        assert!(s.get(&w.actor.household_id, &r).await.unwrap().is_none(), "the key goes with the provider");
        assert_eq!(list(&pool, &w.actor).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn non_guardians_cannot_touch_providers() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let s = MemorySecrets::default();
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(matches!(
            add(&pool, &s, &co, new(ProviderKind::OpenaiCompat, "http://localhost:1/v1", None), false).await,
            Err(CoreError::Forbidden(_))
        ));
        assert!(matches!(list(&pool, &co).await, Err(CoreError::Forbidden(_))));
        let p = add(&pool, &s, &w.actor, new(ProviderKind::OpenaiCompat, "http://localhost:1/v1", None), false)
            .await
            .unwrap();
        assert!(matches!(remove(&pool, &s, &co, &p.id).await, Err(CoreError::Forbidden(_))));
        assert!(matches!(get(&pool, "another-household", &p.id).await, Err(CoreError::NotFound(_))));
    }

    #[tokio::test]
    async fn forget_keys_deletes_all() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let s = MemorySecrets::default();
        for k in ["sk-a-1234567", "sk-b-1234567"] {
            add(&pool, &s, &w.actor, new(ProviderKind::OpenaiCompat, "https://api.example.com/v1", Some(k)), false)
                .await
                .unwrap();
        }
        let refs = secret_refs(&pool, &w.actor.household_id).await.unwrap();
        assert_eq!(refs.len(), 2);
        forget_keys(&s, &w.actor.household_id, &refs).await.unwrap();
        for r in &refs {
            assert!(s.get(&w.actor.household_id, r).await.unwrap().is_none());
        }
    }

    /// A buffer the tracing subscriber writes into.
    #[derive(Clone, Default)]
    struct Buf(Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// S291 check: an API key never appears in logs, rows, exports, backups, config or the key file.
    #[tokio::test(flavor = "current_thread")]
    async fn key_never_in_logs_or_exports() {
        const SENTINEL: &str = "sk-test-SENTINEL-7f3a";
        let buf = Buf::default();
        let w2 = buf.clone();
        let subscriber =
            tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).with_writer(move || w2.clone()).finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        // A database on disk, so a real backup can be taken.
        let data = std::env::temp_dir().join(format!("hearth-keytest-{}", ids::new_id()));
        let pool = crate::db::open(&data.join("db")).await.unwrap();
        let w = week(&pool).await;
        let secrets = FileSecrets::new(&data, false);
        let ok = FakeServer::start(vec![("POST /v1/chat/completions", Reply::sse("openai/chat_stream.sse"))]).await;
        let echo =
            FakeServer::start(vec![("POST /v1/chat/completions", Reply::json(401, "openai/error_401_echo.json"))])
                .await;

        let mut errors = vec![];
        for (server, expect_ok) in [(&ok, true), (&echo, false)] {
            let p = add(
                &pool,
                &secrets,
                &w.actor,
                new(ProviderKind::OpenaiCompat, &format!("{}/v1", server.base), Some(SENTINEL)),
                false,
            )
            .await
            .unwrap();
            let key = secrets.get(&w.actor.household_id, p.secret_ref.as_deref().unwrap()).await.unwrap();
            assert_eq!(format!("{key:?}"), "Some(ApiKey(***))");
            let provider = OpenAiCompat::for_test(p.endpoint(), key, Duration::from_secs(5));
            let r = provider.chat(Cleared::new(request("t@1"), DataClass::D1, Locality::Local), None).await;
            assert_eq!(r.is_ok(), expect_ok);
            assert_eq!(
                server.last().headers["authorization"],
                format!("Bearer {SENTINEL}"),
                "the provider got the key"
            );
            if let Err(e) = r {
                errors.push(format!("{e} {e:?} {}", CoreError::from(e.clone())));
            }
            errors.push(format!("{p:?}"));
            tracing::info!(provider = ?p, "provider used");
        }
        assert!(errors.iter().all(|e| !e.contains("SENTINEL")), "{errors:?}");
        assert_eq!(errors.len(), 3);

        // Rows: a snapshot of the whole database (every table).
        let all = crate::export::snapshot(&pool).await.unwrap();
        assert!(!serde_json::to_string(&all).unwrap().contains("SENTINEL"));
        let providers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_provider").fetch_one(&pool).await.unwrap();
        assert_eq!(providers, 2);
        // Exports: the household snapshot and every unzipped entry of the export file.
        let snap = crate::export::snapshot_household(&pool, &w.actor.household_id).await.unwrap();
        assert!(!serde_json::to_string(&snap).unwrap().contains("SENTINEL"));
        let blobs = crate::blobs::BlobStore::new(&data);
        let zip = crate::export::export_zip(&pool, &blobs, &w.actor).await.unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).unwrap();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            assert!(
                !String::from_utf8_lossy(&s).contains("SENTINEL"),
                "{}",
                f.name().map(|n| n.to_string()).unwrap_or_default()
            );
        }
        // A backup snapshot.
        let backups = data.join("backups");
        let info = crate::backup::now(&pool, &blobs, &backups, "test", chrono::Utc::now()).await.unwrap();
        for entry in walk(&backups) {
            let bytes = std::fs::read(&entry).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("SENTINEL"), "{} ({info:?})", entry.display());
        }
        // Config and the sealed key file.
        assert!(!toml::to_string(&crate::config::Config::default()).unwrap().contains("SENTINEL"));
        assert!(!std::fs::read_to_string(data.join("secrets/ai.json")).unwrap().contains("SENTINEL"));
        // Logs.
        let log = String::from_utf8_lossy(&buf.0.lock().unwrap()).into_owned();
        assert!(log.contains("provider used"), "the log was captured");
        assert!(!log.contains("SENTINEL"), "{log}");
    }

    fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() { out.extend(walk(&p)) } else { out.push(p) }
        }
        out
    }
}
