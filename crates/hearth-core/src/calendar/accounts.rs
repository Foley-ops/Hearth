//! Connected calendar accounts and the glue that turns a link into a working provider.
//!
//! Each household connects its own accounts (ADR-177). The `calendar_account` table says which
//! accounts a household has (the provider, the CalDAV address and user name, when the token
//! expires). The tokens and the CalDAV app password live in the secret store (the OS keychain on
//! a desktop, the encrypted secrets file on a server) under the household, in pieces small enough
//! for any store, never in the database, so they are never in an export or a backup. An account
//! saved before (a plain-text setting) is moved there when Hearth starts ([`adopt_legacy_accounts`]).
//!
//! On a hosted Hearth ([`Env::guard`] is set) every CalDAV request reaches public internet
//! addresses only (ADR-160), over https. Google and Microsoft sign-in comes back to the computer
//! Hearth runs on (a loopback address), so a hosted Hearth does not offer it (DEFERRED.md).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::caldav::CalDav;
use super::google::{self, Google};
use super::microsoft::{self, Microsoft};
use super::oauth;
use super::sync::{self, LinkConfig, Provider, Report};
use crate::ai::SecretStore;
use crate::ai::key::ApiKey;
use crate::auth::Actor;
use crate::config::Config;
use crate::db::Pool;
use crate::{CoreError, CoreResult, settings};

/// The settings key prefix accounts were kept under before ADR-177 (one set for the whole
/// database, tokens in plain text). [`account`] moves them on a one-household Hearth.
pub const PREFIX: &str = "calendar_account:";

const PROVIDERS: [&str; 3] = ["google", "microsoft", "caldav"];
/// The secrets an account can have.
const SECRETS: [&str; 3] = ["access_token", "refresh_token", "password"];

/// Each secret is kept in pieces of at most this many bytes, each piece one store entry holding
/// the piece in base64 (at most 1,000 ASCII characters). The Windows Credential Manager holds about
/// 1,280 characters per entry and a Microsoft token is often longer; base64 also keeps a piece
/// from starting or ending with a space, which `ApiKey` would trim.
const PIECE: usize = 750;
/// At most this many pieces (12 KB) per secret.
const MAX_PIECES: usize = 16;

fn secret_ref(provider: &str, field: &str, piece: usize) -> String {
    format!("calendar:{provider}:{field}#{piece}")
}

/// Every secret reference a household's calendar accounts can use; deleting a household forgets
/// them all (a keychain cannot list its entries).
pub fn secret_refs() -> Vec<String> {
    PROVIDERS
        .iter()
        .flat_map(|p| SECRETS.iter().flat_map(move |f| (0..MAX_PIECES).map(move |n| secret_ref(p, f, n))))
        .collect()
}

fn unreadable() -> CoreError {
    CoreError::Unavailable("A calendar's saved sign-in could not be read. Connect the calendar again.".into())
}

/// Keep one secret (or forget it, for `None` or an empty value) in pieces.
async fn put_secret(
    secrets: &dyn SecretStore,
    household: &str,
    provider: &str,
    field: &str,
    value: Option<&str>,
) -> CoreResult<()> {
    use base64::Engine;
    let bytes = value.map(str::trim).unwrap_or_default().as_bytes();
    if bytes.len() > PIECE * MAX_PIECES {
        return Err(CoreError::invalid(
            "calendar",
            "The calendar sent a sign-in token too long for Hearth to keep. Connect it again.",
        ));
    }
    let pieces = bytes.chunks(PIECE).count();
    for (n, piece) in bytes.chunks(PIECE).enumerate() {
        let key = ApiKey::new(base64::engine::general_purpose::STANDARD.encode(piece))?;
        secrets.put(household, &secret_ref(provider, field, n), key).await?;
    }
    // Pieces of a longer value saved before are contiguous: drop them up to the first gap.
    for n in pieces..MAX_PIECES {
        let r = secret_ref(provider, field, n);
        if secrets.get(household, &r).await?.is_none() {
            break;
        }
        secrets.delete(household, &r).await?;
    }
    Ok(())
}

/// Read one secret back from its pieces.
async fn get_secret(
    secrets: &dyn SecretStore,
    household: &str,
    provider: &str,
    field: &str,
) -> CoreResult<Option<String>> {
    use base64::Engine;
    let mut bytes = zeroize::Zeroizing::new(Vec::new());
    for n in 0..MAX_PIECES {
        let Some(k) = secrets.get(household, &secret_ref(provider, field, n)).await? else { break };
        let piece = zeroize::Zeroizing::new(
            base64::engine::general_purpose::STANDARD.decode(k.expose()).map_err(|_| unreadable())?,
        );
        bytes.extend_from_slice(&piece);
    }
    if bytes.is_empty() {
        return Ok(None);
    }
    String::from_utf8(bytes.to_vec()).map(Some).map_err(|_| unreadable())
}

/// Forget every piece of every secret of a household's account.
async fn forget_secrets(secrets: &dyn SecretStore, household: &str, provider: &str) -> CoreResult<()> {
    for f in SECRETS {
        for n in 0..MAX_PIECES {
            secrets.delete(household, &secret_ref(provider, f, n)).await?;
        }
    }
    Ok(())
}

/// What calendar calls need besides the database.
#[derive(Clone)]
pub struct Env {
    /// Where tokens and app passwords are kept.
    pub secrets: Arc<dyn SecretStore>,
    /// On a hosted Hearth, the resolver that keeps CalDAV on public addresses (ADR-160). The API
    /// sets it exactly when the Hearth is hosted.
    pub guard: Option<Arc<dyn crate::egress::Resolve>>,
}

impl Env {
    fn hosted(&self) -> bool {
        self.guard.is_some()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    /// Unix seconds.
    pub expires_at: Option<i64>,
    pub caldav_url: Option<String>,
    pub caldav_user: Option<String>,
    pub caldav_password: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderState {
    pub provider: String,
    /// False when the OAuth app is not registered (empty client id), or on a hosted Hearth, which
    /// has no sign-in for Google or Microsoft: nothing is attempted.
    pub configured: bool,
    pub connected: bool,
}

fn client_id<'a>(config: &'a Config, provider: &str) -> &'a str {
    match provider {
        "google" => config.calendar.google.client_id.trim(),
        "microsoft" => config.calendar.microsoft.client_id.trim(),
        _ => "",
    }
}

#[derive(sqlx::FromRow)]
struct AccountRow {
    caldav_url: Option<String>,
    caldav_user: Option<String>,
    expires_at: Option<i64>,
}

/// An account saved before ADR-177, in the settings table for the whole database. On a Hearth
/// with one household (a desktop) it is that household's: it moves into `calendar_account` and
/// the secret store, and the plain-text setting goes. With more households it is left alone,
/// because nothing says whose it is.
///
/// Moving is best effort: when the secret store refuses (a keychain that is locked or missing),
/// the move is logged and the account is returned as it is, read from the setting, so the
/// Calendars page, sync and disconnect still work and the move is tried again next time.
async fn adopt_legacy(
    pool: &Pool,
    secrets: &dyn SecretStore,
    household: &str,
    provider: &str,
) -> CoreResult<Option<Account>> {
    let key = format!("{PREFIX}{provider}");
    let Some(a) = settings::get::<Account>(pool, &key).await? else { return Ok(None) };
    let only: Option<String> =
        sqlx::query_scalar("SELECT MIN(id) FROM household HAVING COUNT(*) = 1").fetch_optional(pool).await?.flatten();
    if only.as_deref() != Some(household) {
        return Ok(None);
    }
    match save(pool, secrets, household, provider, &a).await {
        Ok(()) => {
            sqlx::query("DELETE FROM setting WHERE key=?").bind(key).execute(pool).await?;
            Ok(None)
        }
        Err(e) => {
            tracing::warn!("a {provider} calendar account from before could not move to the secret store yet: {e}");
            Ok(Some(a))
        }
    }
}

/// Move every account saved before ADR-177 into the secret store, at start (`App::start_background`),
/// so their tokens do not stay in the database (and its backups) until a calendar page is opened.
/// Only on a Hearth with one household; failures are logged and tried again on the next read.
pub async fn adopt_legacy_accounts(pool: &Pool, secrets: &dyn SecretStore) -> CoreResult<()> {
    let only: Option<String> =
        sqlx::query_scalar("SELECT MIN(id) FROM household HAVING COUNT(*) = 1").fetch_optional(pool).await?.flatten();
    let Some(household) = only else { return Ok(()) };
    for p in PROVIDERS {
        adopt_legacy(pool, secrets, &household, p).await?;
    }
    Ok(())
}

/// A household's account for `provider`, with its tokens.
pub async fn account(
    pool: &Pool,
    secrets: &dyn SecretStore,
    household: &str,
    provider: &str,
) -> CoreResult<Option<Account>> {
    if let Some(legacy) = adopt_legacy(pool, secrets, household, provider).await? {
        return Ok(Some(legacy));
    }
    let row: Option<AccountRow> = sqlx::query_as(
        "SELECT caldav_url, caldav_user, expires_at FROM calendar_account WHERE household_id=? AND provider=?",
    )
    .bind(household)
    .bind(provider)
    .fetch_optional(pool)
    .await?;
    let Some(r) = row else { return Ok(None) };
    let access_token = get_secret(secrets, household, provider, "access_token").await?;
    let refresh_token = get_secret(secrets, household, provider, "refresh_token").await?;
    let caldav_password = get_secret(secrets, household, provider, "password").await?;
    Ok(Some(Account {
        access_token,
        refresh_token,
        expires_at: r.expires_at,
        caldav_url: r.caldav_url,
        caldav_user: r.caldav_user,
        caldav_password,
    }))
}

/// Save a household's account: what it is in `calendar_account`, its secrets in the store.
pub async fn save(
    pool: &Pool,
    secrets: &dyn SecretStore,
    household: &str,
    provider: &str,
    a: &Account,
) -> CoreResult<()> {
    if !PROVIDERS.contains(&provider) {
        return Err(CoreError::invalid("provider", "Unknown calendar provider"));
    }
    for (field, value) in
        [("access_token", &a.access_token), ("refresh_token", &a.refresh_token), ("password", &a.caldav_password)]
    {
        put_secret(secrets, household, provider, field, value.as_deref()).await?;
    }
    sqlx::query(
        "INSERT INTO calendar_account (household_id, provider, caldav_url, caldav_user, expires_at, connected_at)
         VALUES (?,?,?,?,?,?)
         ON CONFLICT(household_id, provider) DO UPDATE SET caldav_url=excluded.caldav_url,
           caldav_user=excluded.caldav_user, expires_at=excluded.expires_at",
    )
    .bind(household)
    .bind(provider)
    .bind(&a.caldav_url)
    .bind(&a.caldav_user)
    .bind(a.expires_at)
    .bind(crate::time::now_iso())
    .execute(pool)
    .await?;
    Ok(())
}

/// Which providers this household can connect, and which it has connected.
pub async fn states(pool: &Pool, config: &Config, env: &Env, household: &str) -> CoreResult<Vec<ProviderState>> {
    let mut out = Vec::new();
    for p in PROVIDERS {
        let legacy = adopt_legacy(pool, env.secrets.as_ref(), household, p).await?.is_some();
        let connected: bool = legacy
            || sqlx::query_scalar("SELECT COUNT(*) > 0 FROM calendar_account WHERE household_id=? AND provider=?")
                .bind(household)
                .bind(p)
                .fetch_one(pool)
                .await?;
        out.push(ProviderState {
            provider: p.into(),
            configured: p == "caldav" || (!env.hosted() && !client_id(config, p).is_empty()),
            connected,
        });
    }
    Ok(out)
}

/// Start an OAuth sign-in: returns the URL to open; a background task finishes the exchange when
/// the browser comes back to the loopback address, and saves the tokens for the guardian's
/// household.
pub async fn begin_oauth(pool: &Pool, config: &Config, env: &Env, actor: &Actor, provider: &str) -> CoreResult<String> {
    actor.require_guardian()?;
    if env.hosted() && provider != "caldav" {
        // The sign-in would come back to the server, not to the guardian's computer.
        return Err(CoreError::forbidden(
            "On a hosted Hearth, Google and Microsoft calendars can't be connected yet. Use CalDAV.",
        ));
    }
    let cid = client_id(config, provider).to_string();
    if cid.is_empty() {
        return Err(CoreError::invalid(
            "provider",
            "Not configured: this build has no app registration for that calendar",
        ));
    }
    let (auth, token, scope) = match provider {
        "google" => (google::AUTH_URL, google::TOKEN_URL, google::SCOPE),
        "microsoft" => (microsoft::AUTH_URL, microsoft::TOKEN_URL, microsoft::SCOPE),
        _ => return Err(CoreError::invalid("provider", "Use connectCaldav for CalDAV")),
    };
    let lb = oauth::Loopback::bind().await?;
    let p = oauth::pkce();
    let state = crate::ids::new_id();
    let url = oauth::authorize_url(auth, &cid, &lb.redirect_uri, scope, &p, &state);
    let (pool, provider, redirect) = (pool.clone(), provider.to_string(), lb.redirect_uri.clone());
    let (secrets, household) = (env.secrets.clone(), actor.household_id.clone());
    tokio::spawn(async move {
        let run = async {
            let code = tokio::time::timeout(std::time::Duration::from_secs(600), lb.code(&state))
                .await
                .map_err(|_| CoreError::invalid("oauth", "Timed out"))??;
            let t = oauth::exchange_code(&reqwest::Client::new(), token, &cid, &code, &p.verifier, &redirect).await?;
            let acct = Account {
                access_token: Some(t.access_token),
                refresh_token: t.refresh_token,
                expires_at: t.expires_in.map(|s| chrono::Utc::now().timestamp() + s - 60),
                ..Default::default()
            };
            save(&pool, secrets.as_ref(), &household, &provider, &acct).await
        };
        if let Err(e) = run.await {
            tracing::warn!("calendar sign-in did not finish: {e}");
        }
    });
    Ok(url)
}

/// A CalDAV client for this Hearth: on a hosted one it is guarded ([`CalDav::guarded`]).
fn caldav(env: &Env, url: &str, user: &str, password: &str) -> CoreResult<CalDav> {
    match &env.guard {
        Some(g) => CalDav::guarded(url, user, password, g.clone()),
        None => Ok(CalDav::new(url, user, password)),
    }
}

/// Check CalDAV credentials by discovering calendars, then save them for the guardian's household.
pub async fn connect_caldav(
    pool: &Pool,
    env: &Env,
    actor: &Actor,
    url: &str,
    user: &str,
    password: &str,
) -> CoreResult<Vec<(String, String)>> {
    actor.require_guardian()?;
    // A desktop may reach a CalDAV server on this computer; a hosted Hearth never does.
    let local = !env.hosted() && url.starts_with("http://127.0.0.1");
    if !url.starts_with("https://") && !local {
        return Err(CoreError::invalid("url", "Use the https address your calendar provider gives for CalDAV"));
    }
    let cals = caldav(env, url, user, password)?.discover().await?;
    save(
        pool,
        env.secrets.as_ref(),
        &actor.household_id,
        "caldav",
        &Account {
            caldav_url: Some(url.into()),
            caldav_user: Some(user.into()),
            caldav_password: Some(password.into()),
            ..Default::default()
        },
    )
    .await?;
    Ok(cals.into_iter().map(|c| (c.url, c.name)).collect())
}

async fn fresh_token(
    pool: &Pool,
    config: &Config,
    env: &Env,
    household: &str,
    provider: &str,
    mut a: Account,
) -> CoreResult<String> {
    let expired = a.expires_at.is_some_and(|t| t <= chrono::Utc::now().timestamp());
    if (expired || a.access_token.is_none())
        && let Some(r) = a.refresh_token.clone()
    {
        let url = if provider == "google" { google::TOKEN_URL } else { microsoft::TOKEN_URL };
        let t = oauth::refresh(&reqwest::Client::new(), url, client_id(config, provider), &r).await?;
        a.access_token = Some(t.access_token);
        a.expires_at = t.expires_in.map(|s| chrono::Utc::now().timestamp() + s - 60);
        if t.refresh_token.is_some() {
            a.refresh_token = t.refresh_token;
        }
        save(pool, env.secrets.as_ref(), household, provider, &a).await?;
    }
    a.access_token.ok_or_else(|| CoreError::invalid("calendar", "Reconnect this calendar"))
}

async fn connected(pool: &Pool, env: &Env, household: &str, provider: &str) -> CoreResult<Account> {
    account(pool, env.secrets.as_ref(), household, provider)
        .await?
        .ok_or_else(|| CoreError::invalid("calendar", "Not connected"))
}

/// The household's provider for `provider`, signed in with its own account.
pub async fn provider_for(
    pool: &Pool,
    config: &Config,
    env: &Env,
    household: &str,
    provider: &str,
) -> CoreResult<Box<dyn Provider>> {
    let a = connected(pool, env, household, provider).await?;
    Ok(match provider {
        "google" => Box::new(Google::new(&fresh_token(pool, config, env, household, provider, a).await?)),
        "microsoft" => Box::new(Microsoft::new(&fresh_token(pool, config, env, household, provider, a).await?)),
        "caldav" => Box::new(caldav(
            env,
            a.caldav_url.as_deref().unwrap_or_default(),
            a.caldav_user.as_deref().unwrap_or_default(),
            a.caldav_password.as_deref().unwrap_or_default(),
        )?),
        _ => return Err(CoreError::invalid("provider", "Unknown calendar provider")),
    })
}

/// The household's account's calendars: (id, name).
pub async fn remote_calendars(
    pool: &Pool,
    config: &Config,
    env: &Env,
    household: &str,
    provider: &str,
) -> CoreResult<Vec<(String, String)>> {
    let a = connected(pool, env, household, provider).await?;
    let http = reqwest::Client::new();
    let list = |v: Value, items: &str, name: &str| -> Vec<(String, String)> {
        v.get(items)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|c| Some((c.get("id")?.as_str()?.to_string(), c.get(name)?.as_str()?.to_string())))
            .collect()
    };
    match provider {
        "google" => {
            let t = fresh_token(pool, config, env, household, provider, a).await?;
            let v: Value = http
                .get(format!("{}/users/me/calendarList", google::API_BASE))
                .bearer_auth(t)
                .send()
                .await
                .map_err(|e| CoreError::invalid("calendar", e.to_string()))?
                .json()
                .await
                .map_err(|e| CoreError::invalid("calendar", e.to_string()))?;
            Ok(list(v, "items", "summary"))
        }
        "microsoft" => {
            let t = fresh_token(pool, config, env, household, provider, a).await?;
            let v: Value = http
                .get(format!("{}/me/calendars", microsoft::API_BASE))
                .bearer_auth(t)
                .send()
                .await
                .map_err(|e| CoreError::invalid("calendar", e.to_string()))?
                .json()
                .await
                .map_err(|e| CoreError::invalid("calendar", e.to_string()))?;
            Ok(list(v, "value", "name"))
        }
        _ => {
            let dav = caldav(
                env,
                a.caldav_url.as_deref().unwrap_or_default(),
                a.caldav_user.as_deref().unwrap_or_default(),
                a.caldav_password.as_deref().unwrap_or_default(),
            )?;
            Ok(dav.discover().await?.into_iter().map(|c| (c.url, c.name)).collect())
        }
    }
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct LinkRow {
    pub id: String,
    pub provider: String,
    pub config_json: String,
    pub last_synced_at: Option<String>,
}

pub async fn links(pool: &Pool, household_id: &str) -> CoreResult<Vec<LinkRow>> {
    Ok(sqlx::query_as(
        "SELECT id, provider, config_json, last_synced_at FROM calendar_link
         WHERE household_id=? AND provider != 'ics_out' ORDER BY provider, id",
    )
    .bind(household_id)
    .fetch_all(pool)
    .await?)
}

pub async fn remove_link(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    actor.require_guardian()?;
    sqlx::query("DELETE FROM external_event WHERE calendar_link_id IN (SELECT id FROM calendar_link WHERE id=? AND household_id=?)")
        .bind(id)
        .bind(&actor.household_id)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM calendar_link WHERE id=? AND household_id=? AND provider != 'ics_out'")
        .bind(id)
        .bind(&actor.household_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Forget the household's account and everything synced through it.
pub async fn disconnect(pool: &Pool, env: &Env, actor: &Actor, provider: &str) -> CoreResult<()> {
    actor.require_guardian()?;
    if !PROVIDERS.contains(&provider) {
        return Err(CoreError::invalid("provider", "Unknown calendar provider"));
    }
    if adopt_legacy(pool, env.secrets.as_ref(), &actor.household_id, provider).await?.is_some() {
        // It could not move, and it is this household's (the only one): the plain-text copy goes.
        sqlx::query("DELETE FROM setting WHERE key=?").bind(format!("{PREFIX}{provider}")).execute(pool).await?;
    }
    for l in links(pool, &actor.household_id).await?.into_iter().filter(|l| l.provider == provider) {
        remove_link(pool, actor, &l.id).await?;
    }
    forget_secrets(env.secrets.as_ref(), &actor.household_id, provider).await?;
    sqlx::query("DELETE FROM calendar_account WHERE household_id=? AND provider=?")
        .bind(&actor.household_id)
        .bind(provider)
        .execute(pool)
        .await?;
    Ok(())
}

/// Sync every link of the household with its own accounts; one failing provider does not stop
/// the others.
pub async fn sync_all(
    pool: &Pool,
    config: &Config,
    env: &Env,
    household_id: &str,
) -> CoreResult<Vec<(String, Result<Report, String>)>> {
    let mut out = Vec::new();
    for l in links(pool, household_id).await? {
        let r = async {
            let p = provider_for(pool, config, env, household_id, &l.provider).await?;
            sync::sync_link(pool, p.as_ref(), household_id, &l.id).await
        }
        .await
        .map_err(|e| e.to_string());
        out.push((l.id, r));
    }
    Ok(out)
}

/// Parse a link's config for display.
pub fn config_of(l: &LinkRow) -> LinkConfig {
    serde_json::from_str(&l.config_json).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::MemorySecrets;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn desktop() -> Env {
        Env { secrets: Arc::new(MemorySecrets::default()), guard: None }
    }

    #[tokio::test]
    async fn not_configured_means_nothing_is_attempted() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let config = Config::default();
        let env = desktop();
        let h = &w.actor.household_id;
        let s = states(&pool, &config, &env, h).await.unwrap();
        assert_eq!(
            s.iter().map(|p| (p.provider.as_str(), p.configured)).collect::<Vec<_>>(),
            [("google", false), ("microsoft", false), ("caldav", true)]
        );
        let err = begin_oauth(&pool, &config, &env, &w.actor, "google").await.unwrap_err().to_string();
        assert!(err.contains("Not configured"));
        // Tokens are in the secret store, never the database, so never in an export.
        let a = Account {
            caldav_url: Some("https://dav.example/".into()),
            caldav_password: Some("app-pw".into()),
            ..Default::default()
        };
        save(&pool, env.secrets.as_ref(), h, "caldav", &a).await.unwrap();
        let snap = crate::export::snapshot(&pool).await.unwrap();
        let text = serde_json::to_string(&snap).unwrap();
        assert!(!text.contains("app-pw") && text.contains("https://dav.example/"));
        assert_eq!(account(&pool, env.secrets.as_ref(), h, "caldav").await.unwrap().unwrap(), a);
        assert!(states(&pool, &config, &env, h).await.unwrap().iter().any(|p| p.provider == "caldav" && p.connected));
        disconnect(&pool, &env, &w.actor, "caldav").await.unwrap();
        assert!(account(&pool, env.secrets.as_ref(), h, "caldav").await.unwrap().is_none());
        assert!(env.secrets.get(h, "calendar:caldav:password#0").await.unwrap().is_none(), "the password is forgotten");
    }

    /// An account saved before ADR-177 (a plain-text setting) moves to the household on a
    /// one-household Hearth, and its password into the secret store.
    #[tokio::test]
    async fn a_desktop_account_from_before_moves_to_its_household() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let env = desktop();
        let old = Account {
            caldav_url: Some("https://dav.example/".into()),
            caldav_user: Some("me".into()),
            caldav_password: Some("old-pw".into()),
            ..Default::default()
        };
        settings::set(&pool, &format!("{PREFIX}caldav"), &old).await.unwrap();
        let got = account(&pool, env.secrets.as_ref(), &w.actor.household_id, "caldav").await.unwrap();
        assert_eq!(got, Some(old));
        assert!(settings::get::<Account>(&pool, &format!("{PREFIX}caldav")).await.unwrap().is_none());
        let stored: String =
            sqlx::query_scalar("SELECT json_group_array(json_object('u', caldav_user)) FROM calendar_account")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(stored.contains("me") && !stored.contains("old-pw"));
    }

    /// A store with the Windows Credential Manager's limit (2,560 bytes of UTF-16 an entry), which
    /// can also refuse everything, as a locked or missing keychain does.
    #[derive(Default)]
    struct SmallKeychain {
        inner: MemorySecrets,
        refuse: std::sync::atomic::AtomicBool,
    }

    #[async_trait::async_trait]
    impl SecretStore for SmallKeychain {
        fn kind(&self) -> &'static str {
            "keychain"
        }
        async fn put(&self, h: &str, r: &str, key: ApiKey) -> CoreResult<()> {
            let refuse = self.refuse.load(std::sync::atomic::Ordering::SeqCst);
            if refuse || key.expose().encode_utf16().count() * 2 > 2560 {
                return Err(CoreError::Unavailable("The system keychain could not be used: TooLong".into()));
            }
            self.inner.put(h, r, key).await
        }
        async fn get(&self, h: &str, r: &str) -> CoreResult<Option<ApiKey>> {
            self.inner.get(h, r).await
        }
        async fn delete(&self, h: &str, r: &str) -> CoreResult<()> {
            self.inner.delete(h, r).await
        }
    }

    /// A Microsoft token is often longer than one keychain entry holds: it is kept in pieces.
    #[tokio::test]
    async fn long_tokens_fit_a_keychain_with_small_entries() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let h = &w.actor.household_id;
        let store = SmallKeychain::default();
        let jwt: String = (0..3000).map(|i| ['a', 'B', '9', '.', '-', '_'][i % 6]).collect();
        // A password whose space and two-byte letter fall where one piece ends comes back whole.
        let password = format!("{} é{}", "x".repeat(PIECE - 2), "y".repeat(10));
        let long = Account {
            access_token: Some(jwt.clone()),
            refresh_token: Some("r".repeat(1500)),
            expires_at: Some(1),
            caldav_password: Some(password.clone()),
            ..Default::default()
        };
        save(&pool, &store, h, "microsoft", &long).await.unwrap();
        assert_eq!(account(&pool, &store, h, "microsoft").await.unwrap().unwrap(), long);
        assert!(store.get(h, "calendar:microsoft:access_token#3").await.unwrap().is_some());
        // A shorter token later leaves no piece of the longer one behind.
        let short = Account { access_token: Some("short".into()), ..long.clone() };
        save(&pool, &store, h, "microsoft", &short).await.unwrap();
        assert_eq!(
            account(&pool, &store, h, "microsoft").await.unwrap().unwrap().access_token.as_deref(),
            Some("short")
        );
        assert!(store.get(h, "calendar:microsoft:access_token#1").await.unwrap().is_none());
        let huge = Account { access_token: Some("t".repeat(PIECE * MAX_PIECES + 1)), ..Default::default() };
        let e = save(&pool, &store, h, "microsoft", &huge).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "calendar"), "{e:?}");
        // Disconnecting forgets every piece.
        let env = Env { secrets: Arc::new(store), guard: None };
        disconnect(&pool, &env, &w.actor, "microsoft").await.unwrap();
        for r in secret_refs() {
            assert!(env.secrets.get(h, &r).await.unwrap().is_none(), "{r}");
        }
    }

    /// An account from before that cannot move yet (the keychain refuses) is still shown, used and
    /// disconnected from its setting; nothing fails because the move did.
    #[tokio::test]
    async fn an_account_from_before_that_cannot_move_still_works() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let h = &w.actor.household_id;
        let store = Arc::new(SmallKeychain::default());
        store.refuse.store(true, std::sync::atomic::Ordering::SeqCst);
        let env = Env { secrets: store.clone(), guard: None };
        let old = Account { access_token: Some("tok".into()), expires_at: Some(i64::MAX), ..Default::default() };
        let key = format!("{PREFIX}microsoft");
        settings::set(&pool, &key, &old).await.unwrap();
        let s = states(&pool, &Config::default(), &env, h).await.unwrap();
        assert!(s.iter().any(|p| p.provider == "microsoft" && p.connected), "{s:?}");
        assert_eq!(account(&pool, env.secrets.as_ref(), h, "microsoft").await.unwrap(), Some(old.clone()));
        assert!(adopt_legacy_accounts(&pool, env.secrets.as_ref()).await.is_ok());
        assert!(settings::get::<Account>(&pool, &key).await.unwrap().is_some(), "kept until it can move");
        disconnect(&pool, &env, &w.actor, "microsoft").await.unwrap();
        assert!(settings::get::<Account>(&pool, &key).await.unwrap().is_none(), "the plain-text copy is gone");
        let s = states(&pool, &Config::default(), &env, h).await.unwrap();
        assert!(s.iter().all(|p| !p.connected), "{s:?}");
    }

    /// At start, an account from before moves into the secret store, so its tokens are not left in
    /// the database (or a backup of it) until someone opens the Calendars page.
    #[tokio::test]
    async fn accounts_from_before_move_at_start() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let secrets = MemorySecrets::default();
        let old = Account {
            caldav_url: Some("https://dav.example/".into()),
            caldav_password: Some("old-pw".into()),
            ..Default::default()
        };
        settings::set(&pool, &format!("{PREFIX}caldav"), &old).await.unwrap();
        adopt_legacy_accounts(&pool, &secrets).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM setting WHERE key LIKE 'calendar_account:%'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0);
        assert_eq!(account(&pool, &secrets, &w.actor.household_id, "caldav").await.unwrap(), Some(old));
    }

    /// A hosted Hearth: no Google or Microsoft sign-in, and CalDAV only over https to the public
    /// internet (ADR-160).
    #[tokio::test]
    async fn hosted_calendars_are_caldav_over_https_to_public_addresses() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let mut config = Config::default();
        config.calendar.google.client_id = "registered".into();
        let l =
            crate::egress::tests::Listener::start("HTTP/1.1 207 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
        let r = crate::egress::tests::Rebinding::new(&[&["127.0.0.1"]]);
        let env = Env { secrets: Arc::new(MemorySecrets::default()), guard: Some(r) };
        let s = states(&pool, &config, &env, &w.actor.household_id).await.unwrap();
        assert!(s.iter().all(|p| p.configured == (p.provider == "caldav")), "{s:?}");
        let e = begin_oauth(&pool, &config, &env, &w.actor, "google").await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        for url in [
            format!("http://127.0.0.1:{}/dav", l.port),
            format!("https://127.0.0.1:{}/dav", l.port),
            format!("https://[::1]:{}/dav", l.port),
            format!("https://10.0.0.5:{}/dav", l.port),
            format!("https://inside.example:{}/dav", l.port),
        ] {
            let e = connect_caldav(&pool, &env, &w.actor, &url, "me", "pw").await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "url"), "{url}: {e:?}");
        }
        assert_eq!(l.connections(), 0, "the hosted server never connected");
        assert!(account(&pool, env.secrets.as_ref(), &w.actor.household_id, "caldav").await.unwrap().is_none());
        // On a desktop the same local server is reachable.
        let e = connect_caldav(&pool, &desktop(), &w.actor, &format!("http://127.0.0.1:{}/dav", l.port), "me", "pw")
            .await
            .unwrap_err();
        assert!(e.to_string().contains("not a CalDAV server"), "{e}");
        assert_eq!(l.connections(), 1);
    }
}
