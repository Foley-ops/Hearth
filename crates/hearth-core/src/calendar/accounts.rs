//! Connected calendar accounts and the glue that turns a link into a working provider.
//! Tokens and app passwords live in the local settings table under `calendar_account:*`; they are
//! never included in exports.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::caldav::CalDav;
use super::google::{self, Google};
use super::microsoft::{self, Microsoft};
use super::oauth;
use super::sync::{self, LinkConfig, Provider, Report};
use crate::auth::Actor;
use crate::config::Config;
use crate::db::Pool;
use crate::{CoreError, CoreResult, settings};

pub const PREFIX: &str = "calendar_account:";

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
    /// False when the OAuth app is not registered (empty client id): nothing is attempted.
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

pub async fn account(pool: &Pool, provider: &str) -> CoreResult<Option<Account>> {
    settings::get(pool, &format!("{PREFIX}{provider}")).await
}

pub async fn save(pool: &Pool, provider: &str, a: &Account) -> CoreResult<()> {
    settings::set(pool, &format!("{PREFIX}{provider}"), a).await
}

pub async fn states(pool: &Pool, config: &Config) -> CoreResult<Vec<ProviderState>> {
    let mut out = Vec::new();
    for p in ["google", "microsoft", "caldav"] {
        out.push(ProviderState {
            provider: p.into(),
            configured: p == "caldav" || !client_id(config, p).is_empty(),
            connected: account(pool, p).await?.is_some(),
        });
    }
    Ok(out)
}

/// Start an OAuth sign-in: returns the URL to open; a background task finishes the exchange when
/// the browser comes back to the loopback address.
pub async fn begin_oauth(pool: &Pool, config: &Config, actor: &Actor, provider: &str) -> CoreResult<String> {
    actor.require_guardian()?;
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
            save(&pool, &provider, &acct).await
        };
        if let Err(e) = run.await {
            tracing::warn!("calendar sign-in did not finish: {e}");
        }
    });
    Ok(url)
}

/// Check CalDAV credentials by discovering calendars, then save them.
pub async fn connect_caldav(
    pool: &Pool,
    actor: &Actor,
    url: &str,
    user: &str,
    password: &str,
) -> CoreResult<Vec<(String, String)>> {
    actor.require_guardian()?;
    if !url.starts_with("https://") && !url.starts_with("http://127.0.0.1") {
        return Err(CoreError::invalid("url", "Use the https address your calendar provider gives for CalDAV"));
    }
    let cals = CalDav::new(url, user, password).discover().await?;
    save(
        pool,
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

async fn fresh_token(pool: &Pool, config: &Config, provider: &str, mut a: Account) -> CoreResult<String> {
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
        save(pool, provider, &a).await?;
    }
    a.access_token.ok_or_else(|| CoreError::invalid("calendar", "Reconnect this calendar"))
}

pub async fn provider_for(pool: &Pool, config: &Config, provider: &str) -> CoreResult<Box<dyn Provider>> {
    let a = account(pool, provider).await?.ok_or_else(|| CoreError::invalid("calendar", "Not connected"))?;
    Ok(match provider {
        "google" => Box::new(Google::new(&fresh_token(pool, config, provider, a).await?)),
        "microsoft" => Box::new(Microsoft::new(&fresh_token(pool, config, provider, a).await?)),
        "caldav" => Box::new(CalDav::new(
            a.caldav_url.as_deref().unwrap_or_default(),
            a.caldav_user.as_deref().unwrap_or_default(),
            a.caldav_password.as_deref().unwrap_or_default(),
        )),
        _ => return Err(CoreError::invalid("provider", "Unknown calendar provider")),
    })
}

/// The account's calendars: (id, name).
pub async fn remote_calendars(pool: &Pool, config: &Config, provider: &str) -> CoreResult<Vec<(String, String)>> {
    let a = account(pool, provider).await?.ok_or_else(|| CoreError::invalid("calendar", "Not connected"))?;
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
            let t = fresh_token(pool, config, provider, a).await?;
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
            let t = fresh_token(pool, config, provider, a).await?;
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
            let dav = CalDav::new(
                a.caldav_url.as_deref().unwrap_or_default(),
                a.caldav_user.as_deref().unwrap_or_default(),
                a.caldav_password.as_deref().unwrap_or_default(),
            );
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

/// Forget an account and everything synced through it.
pub async fn disconnect(pool: &Pool, actor: &Actor, provider: &str) -> CoreResult<()> {
    actor.require_guardian()?;
    for l in links(pool, &actor.household_id).await?.into_iter().filter(|l| l.provider == provider) {
        remove_link(pool, actor, &l.id).await?;
    }
    sqlx::query("DELETE FROM setting WHERE key=?").bind(format!("{PREFIX}{provider}")).execute(pool).await?;
    Ok(())
}

/// Sync every link; one failing provider does not stop the others.
pub async fn sync_all(
    pool: &Pool,
    config: &Config,
    household_id: &str,
) -> CoreResult<Vec<(String, Result<Report, String>)>> {
    let mut out = Vec::new();
    for l in links(pool, household_id).await? {
        let r = async {
            let p = provider_for(pool, config, &l.provider).await?;
            sync::sync_link(pool, p.as_ref(), &l.id).await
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
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn not_configured_means_nothing_is_attempted() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let config = Config::default();
        let s = states(&pool, &config).await.unwrap();
        assert_eq!(
            s.iter().map(|p| (p.provider.as_str(), p.configured)).collect::<Vec<_>>(),
            [("google", false), ("microsoft", false), ("caldav", true)]
        );
        let err = begin_oauth(&pool, &config, &w.actor, "google").await.unwrap_err().to_string();
        assert!(err.contains("Not configured"));
        // Tokens never leave in an export.
        save(&pool, "caldav", &Account { caldav_password: Some("app-pw".into()), ..Default::default() }).await.unwrap();
        let snap = crate::export::snapshot(&pool).await.unwrap();
        assert!(!serde_json::to_string(&snap).unwrap().contains("app-pw"));
        disconnect(&pool, &w.actor, "caldav").await.unwrap();
        assert!(account(&pool, "caldav").await.unwrap().is_none());
    }
}
