//! Configured AI providers (`ai_provider`), their keys, and opening them.
//!
//! Locality comes from the base URL, never from what someone says about it:
//!
//! - Loopback, private (including 100.64.0.0/10, used by VPNs such as Tailscale), link-local and
//!   unique-local IP addresses, and the name `localhost`, are Local.
//! - `*.local` and `*.localhost` names are Local only when every address they resolve to is;
//!   otherwise they are Cloud (a name can point anywhere).
//! - Everything else is Cloud and must use HTTPS.
//! - On a hosted Hearth every provider is Cloud, and a host that is, or resolves to, a non-public
//!   address is refused when it is added and again each time it is opened, so the server cannot be
//!   pointed at its own network. The opened provider's client then looks its host up again on
//!   every connection and drops every non-public answer ([`crate::egress::PublicOnly`]), so a name
//!   whose answer changes after the check (DNS rebinding) still reaches only public addresses; a
//!   literal non-public IP is refused before any request (ADR-160).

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
pub use crate::egress::{Resolve, SystemResolver};
use crate::egress::{local_ip, non_global};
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

/// Where a base URL points, and whether Hearth accepts it.
pub async fn classify(url: &str, hosted: bool, resolver: &dyn Resolve) -> CoreResult<Locality> {
    let bad = |m: &str| Err(CoreError::invalid("baseUrl", m));
    let u = reqwest::Url::parse(url.trim()).map_err(|_| CoreError::invalid("baseUrl", "That is not a valid URL"))?;
    if !matches!(u.scheme(), "http" | "https") {
        return bad("Use an http or https URL");
    }
    if !u.username().is_empty() || u.password().is_some() || u.query().is_some() || u.fragment().is_some() {
        return bad("Leave out user names, passwords and anything after ? or #; the API key has its own field");
    }
    let Some(raw) = u.host_str() else { return bad("The URL needs a host") };
    // "localhost." is "localhost".
    let host = raw.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase();
    let port = u.port_or_known_default().unwrap_or(443);
    let literal = host.parse::<IpAddr>().ok();
    if hosted {
        let addrs = match literal {
            Some(ip) => vec![ip],
            None if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") => {
                return bad("On a hosted Hearth, AI providers must be public services");
            }
            None => resolver.lookup(&host, port).await,
        };
        if addrs.is_empty() {
            return bad("That host could not be found");
        }
        if addrs.into_iter().any(non_global) {
            return bad("On a hosted Hearth, AI providers must be public services");
        }
        if u.scheme() != "https" {
            return bad("Cloud providers must use https");
        }
        return Ok(Locality::Cloud);
    }
    let local = match literal {
        Some(ip) => local_ip(ip),
        None if host == "localhost" => true,
        None if host.ends_with(".localhost") || host.ends_with(".local") => {
            let addrs = resolver.lookup(&host, port).await;
            !addrs.is_empty() && addrs.into_iter().all(local_ip)
        }
        None => false,
    };
    if local {
        return Ok(Locality::Local);
    }
    if u.scheme() != "https" {
        return bad("Cloud providers must use https (a local name must point at this computer or your own network)");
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
    add_with(pool, secrets, actor, p, hosted, &SystemResolver).await
}

/// [`add`] with a given resolver (tests).
pub async fn add_with(
    pool: &Pool,
    secrets: &dyn SecretStore,
    actor: &Actor,
    p: NewProvider,
    hosted: bool,
    resolver: &dyn Resolve,
) -> CoreResult<ProviderRow> {
    actor.require_guardian()?;
    let label = check_label(&p.label)?;
    let locality = classify(&p.base_url, hosted, resolver).await?;
    let id = ids::new_id();
    let secret_ref = p.api_key.as_ref().map(|_| format!("ai_provider:{id}"));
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
    // The row first, then its key: a key is never stored for a provider that does not exist.
    if let (Some(r), Some(k)) = (&secret_ref, p.api_key)
        && let Err(e) = secrets.put(&actor.household_id, r, k).await
    {
        sqlx::query("DELETE FROM ai_provider WHERE id=?").bind(&id).execute(pool).await?;
        return Err(e);
    }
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

/// Add a model whose capabilities are already known (guardians only): the evals' mock model and
/// a maintainer's provider copied into the demo household (`hearth-cli ai eval`). It counts as
/// probed, so the gateway uses `caps` as they are. Returns the model id.
pub async fn add_model(
    pool: &Pool,
    actor: &Actor,
    provider_id: &str,
    name: &str,
    tier: Option<super::Tier>,
    caps: &super::types::Caps,
) -> CoreResult<String> {
    actor.require_guardian()?;
    let row = get(pool, &actor.household_id, provider_id).await?;
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(CoreError::invalid("name", "Give the model's name"));
    }
    let id = ids::new_id();
    let tier = tier.and_then(|t| serde_json::to_value(t).ok()).and_then(|v| v.as_str().map(String::from));
    sqlx::query("INSERT INTO ai_model (id, provider_id, name, tier, caps_json, probed_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(&row.id)
        .bind(name)
        .bind(tier)
        .bind(serde_json::to_string(caps).map_err(CoreError::internal)?)
        .bind(time::now_iso())
        .execute(pool)
        .await?;
    Ok(id)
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

/// Delete every stored key of a household: all of them in stores that can list keys, and every
/// reference given in the others. Every key is attempted.
pub async fn forget_keys(secrets: &dyn SecretStore, household_id: &str, refs: &[String]) -> CoreResult<()> {
    secrets.delete_household(household_id, refs).await
}

/// Opens a provider with its key. Tests swap in mocks.
#[async_trait::async_trait]
pub trait ProviderFactory: Send + Sync {
    async fn open(&self, row: &ProviderRow, key: Option<ApiKey>) -> CoreResult<Arc<dyn Provider>>;
}

/// The real adapters. The locality stored with a provider is checked against its URL again each
/// time it is opened (the server may have become hosted, a name may now point elsewhere). On a
/// hosted Hearth the opened provider reaches public addresses only, on every connection.
pub struct HttpProviderFactory {
    pub hosted: bool,
}

impl HttpProviderFactory {
    /// [`ProviderFactory::open`] with a given resolver (tests). It answers the check and, on a
    /// hosted Hearth, every lookup the provider's client makes later.
    pub async fn open_with(
        &self,
        row: &ProviderRow,
        key: Option<ApiKey>,
        resolver: Arc<dyn Resolve>,
    ) -> CoreResult<Arc<dyn Provider>> {
        let now = classify(&row.base_url, self.hosted, resolver.as_ref()).await.map_err(|_| {
            CoreError::Unavailable(format!("{} can no longer be used from here; check it in Settings → AI", row.label))
        })?;
        if now != row.locality {
            return Err(CoreError::Unavailable(format!(
                "{}'s address now points somewhere else; check it in Settings → AI",
                row.label
            )));
        }
        let ep = row.endpoint();
        Ok(match (row.kind, self.hosted) {
            (ProviderKind::OpenaiCompat, false) => Arc::new(OpenAiCompat::new(ep, key)?),
            (ProviderKind::OpenaiCompat, true) => Arc::new(OpenAiCompat::public_only(ep, key, resolver)?),
            (ProviderKind::Anthropic, false) => Arc::new(Anthropic::new(ep, key)?),
            (ProviderKind::Anthropic, true) => Arc::new(Anthropic::public_only(ep, key, resolver)?),
        })
    }
}

#[async_trait::async_trait]
impl ProviderFactory for HttpProviderFactory {
    async fn open(&self, row: &ProviderRow, key: Option<ApiKey>) -> CoreResult<Arc<dyn Provider>> {
        self.open_with(row, key, Arc::new(SystemResolver)).await
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Read;
    use std::time::Duration;

    use super::*;
    use crate::ai::DataClass;
    use crate::ai::mock::tests::request;
    use crate::ai::provider::{AiError, Cleared};
    use crate::ai::secrets::{FileSecrets, MemorySecrets};
    use crate::ai::testing::{FakeServer, Reply};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    /// A model added with known capabilities is probed as given, for the household's own provider
    /// only, by a guardian.
    #[tokio::test]
    async fn add_model_counts_as_probed() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let secrets = MemorySecrets::default();
        let new = NewProvider {
            kind: ProviderKind::OpenaiCompat,
            label: "Box".into(),
            base_url: "http://localhost:11434/v1".into(),
            api_key: None,
        };
        let p = add(&pool, &secrets, &w.actor, new, false).await.unwrap();
        let caps = crate::ai::types::Caps { probe_version: 1, json_schema: true, ..Default::default() };
        add_model(&pool, &w.actor, &p.id, "llama", Some(crate::ai::Tier::Small), &caps).await.unwrap();
        let routes = crate::ai::router::load_routes(&pool, &w.actor.household_id).await.unwrap();
        assert_eq!(routes.len(), 1);
        assert_eq!((routes[0].model.as_str(), routes[0].tier), ("llama", Some(crate::ai::Tier::Small)));
        assert_eq!(routes[0].caps.as_ref(), Some(&caps));
        assert!(add_model(&pool, &w.actor, "nope", "llama", None, &caps).await.is_err(), "not this household's");
        assert!(add_model(&pool, &w.actor, &p.id, " ", None, &caps).await.is_err(), "a name is needed");
        let mut co = w.actor.clone();
        co.role = crate::auth::Role::Coteacher;
        assert!(add_model(&pool, &co, &p.id, "llama", None, &caps).await.is_err(), "guardians only");
    }

    /// A fixed resolver, so tests never ask real DNS.
    struct Fixed(Vec<(&'static str, &'static str)>);

    #[async_trait::async_trait]
    impl Resolve for Fixed {
        async fn lookup(&self, host: &str, _port: u16) -> Vec<IpAddr> {
            self.0.iter().filter(|(h, _)| *h == host).map(|(_, ip)| ip.parse().unwrap()).collect()
        }
    }

    fn dns() -> Fixed {
        Fixed(vec![
            ("ollama.local", "192.168.1.20"),
            ("box.localhost", "127.0.0.1"),
            ("evil.local", "34.120.1.1"),
            ("mixed.local", "192.168.1.20"),
            ("mixed.local", "34.120.1.1"),
            ("127.0.0.1.nip.io", "127.0.0.1"),
            ("metadata.example.com", "169.254.169.254"),
            ("api.openai.com", "162.159.140.245"),
            ("api.anthropic.com", "160.79.104.10"),
            ("llm.example.internal", "93.184.216.34"),
        ])
    }

    async fn class(u: &str, hosted: bool) -> CoreResult<Locality> {
        classify(u, hosted, &dns()).await
    }

    #[tokio::test]
    async fn classify_resolves_local_names_and_refuses_private_hosts_when_hosted() {
        // Local names count only when they really point at this computer or the home network.
        assert_eq!(class("http://ollama.local:11434/v1", false).await.unwrap(), Locality::Local);
        assert_eq!(class("http://box.localhost:8080/v1", false).await.unwrap(), Locality::Local);
        assert!(
            class("http://evil.local/v1", false).await.is_err(),
            "a .local name pointing at the internet needs https"
        );
        assert_eq!(class("https://evil.local/v1", false).await.unwrap(), Locality::Cloud);
        assert_eq!(class("https://mixed.local/v1", false).await.unwrap(), Locality::Cloud);
        assert!(class("http://unknown.local/v1", false).await.is_err(), "an unresolvable local name is not trusted");
        assert_eq!(class("http://localhost.:11434/v1", false).await.unwrap(), Locality::Local, "trailing dot");
        assert_eq!(class("http://100.101.102.103:11434/v1", false).await.unwrap(), Locality::Local, "a VPN address");
        // Hosted: names that resolve inward, special ranges and embedded IPv4 are all refused.
        for u in [
            "https://127.0.0.1.nip.io/v1",
            "https://metadata.example.com/",
            "https://localhost.:8443/",
            "https://[64:ff9b::a00:1]/",
            "https://[2002:a00:1::]/",
            "https://[::10.0.0.1]/",
            "https://100.100.100.200/",
            "https://198.18.0.5/",
            "https://192.0.0.8/",
            "https://0.1.2.3/",
            "https://nowhere.example/",
        ] {
            assert!(class(u, true).await.is_err(), "hosted accepted {u}");
        }
        assert_eq!(class("https://api.openai.com/v1", true).await.unwrap(), Locality::Cloud);
    }

    #[tokio::test]
    async fn classify_base_url_table() {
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
            assert_eq!(class(u, false).await.unwrap(), Locality::Local, "{u}");
            assert!(class(u, true).await.is_err(), "hosted refuses {u}");
        }
        for u in [
            "https://api.openai.com/v1",
            "https://8.8.8.8/v1",
            "https://llm.example.internal/v1",
            "https://api.anthropic.com",
        ] {
            assert_eq!(class(u, false).await.unwrap(), Locality::Cloud, "{u}");
            assert_eq!(class(u, true).await.unwrap(), Locality::Cloud, "{u}");
        }
        for u in [
            "http://api.openai.com/v1",
            "https://user:pw@api.openai.com/v1",
            "https://api.openai.com/v1?key=sk-1",
            "https://api.openai.com/v1#x",
            "ftp://localhost",
            "not a url",
        ] {
            assert!(class(u, false).await.is_err(), "{u}");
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
    async fn opening_rechecks_the_locality() {
        let row = ProviderRow {
            id: "p".into(),
            household_id: "h".into(),
            kind: ProviderKind::OpenaiCompat,
            label: "Mislabelled".into(),
            base_url: "https://api.openai.com/v1".into(),
            locality: Locality::Local,
            secret_ref: None,
        };
        let e = HttpProviderFactory { hosted: false }.open(&row, None).await.err().unwrap();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("points somewhere else")), "{e:?}");
        let local = ProviderRow { base_url: "http://10.0.0.5:11434/v1".into(), ..row.clone() };
        assert!(HttpProviderFactory { hosted: false }.open(&local, None).await.is_ok());
        // The same row on a server that became hosted is refused.
        assert!(HttpProviderFactory { hosted: true }.open(&local, None).await.is_err());
    }

    fn cloud_row(kind: ProviderKind, base_url: String) -> ProviderRow {
        ProviderRow {
            id: "p".into(),
            household_id: "h".into(),
            kind,
            label: "Rebinder".into(),
            base_url,
            locality: Locality::Cloud,
            secret_ref: None,
        }
    }

    /// ADR-160: a hosted provider's name passes the check with a public answer, then answers with
    /// internal addresses. Every later connection looks it up again and drops them, so nothing
    /// reaches the listener on this computer that the URL's port points at.
    #[tokio::test]
    async fn hosted_providers_drop_internal_answers_at_connect_time() {
        use crate::egress::tests::{Listener, Rebinding};
        let l = Listener::start("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await;
        for kind in [ProviderKind::OpenaiCompat, ProviderKind::Anthropic] {
            let dns = Rebinding::new(&[
                &["93.184.216.34"],
                &["10.0.0.5"],
                &["127.0.0.1"],
                &["::ffff:10.0.0.1"],
                &["fd00::1"],
                &["127.0.0.1", "10.0.0.5"],
            ]);
            let row = cloud_row(kind, format!("https://rebind.example:{}/v1", l.port));
            let p = HttpProviderFactory { hosted: true }.open_with(&row, None, dns.clone()).await.unwrap();
            for _ in 0..5 {
                let e = p.list_models().await.unwrap_err();
                assert_eq!(e, AiError::Unreachable("the provider's address is not on the public internet".into()));
            }
            assert_eq!(dns.asked().len(), 6, "the check, then one lookup per connection ({kind:?})");
            assert!(dns.asked().iter().all(|h| h == "rebind.example"));
        }
        assert_eq!(l.connections(), 0, "no internal address was ever connected to");
    }

    /// The resolver is really installed on the hosted client: a public-looking name that resolves
    /// only to this computer is refused, and the fake server hears nothing. The same server is
    /// reached by a Local provider on a Hearth that is not hosted.
    #[tokio::test]
    async fn the_hosted_client_resolves_through_the_guard_and_local_providers_still_work() {
        use crate::egress::tests::Rebinding;
        let s = FakeServer::start(vec![("GET /v1/models", Reply::json(200, "openai/models.json"))]).await;
        let port = s.base.rsplit(':').next().unwrap();
        let dns = Rebinding::new(&[&["127.0.0.1"]]);
        let ep = Endpoint {
            id: "p".into(),
            base_url: format!("https://api.example.test:{port}/v1"),
            locality: Locality::Cloud,
        };
        let hosted = OpenAiCompat::public_only(ep, None, dns.clone()).unwrap();
        assert!(matches!(hosted.list_models().await, Err(AiError::Unreachable(_))));
        assert_eq!(dns.asked(), ["api.example.test"], "the guard was asked, never the system");
        assert!(s.requests().is_empty(), "the fake server heard nothing");

        let local = ProviderRow {
            base_url: format!("{}/v1", s.base),
            locality: Locality::Local,
            ..cloud_row(ProviderKind::OpenaiCompat, String::new())
        };
        let p = HttpProviderFactory { hosted: false }.open_with(&local, None, dns.clone()).await.unwrap();
        assert!(!p.list_models().await.unwrap().is_empty(), "a Local provider still reaches 127.0.0.1");
        assert_eq!(s.requests().len(), 1);
        assert_eq!(dns.asked().len(), 1, "a literal local address is not looked up");
    }

    /// A hosted client is never made for a literal non-public address (the resolver never sees
    /// those), nor for plain http.
    #[test]
    fn hosted_clients_refuse_literal_non_public_urls() {
        let dns: Arc<dyn Resolve> = Arc::new(Fixed(vec![]));
        for u in [
            "https://10.0.0.5/v1",
            "https://127.0.0.1:11434/v1",
            "https://[::1]:8080/v1",
            "https://[::ffff:10.0.0.1]/v1",
            "https://[fd00::1]/v1",
            "https://169.254.169.254/v1",
            "https://100.100.100.200/v1",
            "http://93.184.216.34/v1",
        ] {
            let ep = Endpoint { id: "p".into(), base_url: u.into(), locality: Locality::Cloud };
            assert!(OpenAiCompat::public_only(ep.clone(), None, dns.clone()).is_err(), "{u}");
            assert!(Anthropic::public_only(ep, None, dns.clone()).is_err(), "{u}");
        }
        let ep = Endpoint { id: "p".into(), base_url: "https://93.184.216.34/v1".into(), locality: Locality::Cloud };
        assert!(OpenAiCompat::public_only(ep, None, dns).is_ok(), "a public literal address is fine");
    }

    #[tokio::test]
    async fn a_key_is_never_kept_for_a_provider_that_was_not_saved() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let dir = std::env::temp_dir().join(format!("hearth-addkey-{}", ids::new_id()));
        // A hosted store without a master key refuses to save keys.
        let refusing = crate::ai::secrets::FileSecrets::new(&dir, true);
        let r = add(
            &pool,
            &refusing,
            &w.actor,
            new(ProviderKind::Anthropic, "https://api.anthropic.com", Some("sk-ant-1234567")),
            false,
        )
        .await;
        assert!(r.is_err());
        assert!(rows(&pool, &w.actor.household_id).await.unwrap().is_empty(), "the row went with the failed key");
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
