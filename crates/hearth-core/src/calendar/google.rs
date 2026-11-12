//! Google Calendar adapter (Calendar API v3). Needs `calendar.google.client_id` (a desktop OAuth
//! client registered by a person; see DEFERRED.md). Without it, nothing is attempted.

use async_trait::async_trait;
use serde_json::{Value, json};

use super::oauth::query_escape;
use super::sync::{Changes, OutEvent, Provider, RemoteEvent};
use crate::time::{format_iso, parse_iso};
use crate::{CoreError, CoreResult};

pub const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const API_BASE: &str = "https://www.googleapis.com/calendar/v3";
pub const SCOPE: &str =
    "https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/calendar.readonly";

pub struct Google {
    pub http: reqwest::Client,
    pub base: String,
    pub access_token: String,
}

impl Google {
    pub fn new(access_token: &str) -> Self {
        Self::with_base(API_BASE, access_token)
    }

    pub fn with_base(base: &str, access_token: &str) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: base.trim_end_matches('/').into(),
            access_token: access_token.into(),
        }
    }

    fn events_url(&self, calendar_id: &str) -> String {
        format!("{}/calendars/{}/events", self.base, query_escape(calendar_id))
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> CoreResult<Value> {
        let r = req
            .bearer_auth(&self.access_token)
            .send()
            .await
            .map_err(|e| CoreError::invalid("calendar", format!("Could not reach Google Calendar: {e}")))?;
        let status = r.status();
        if status == reqwest::StatusCode::NO_CONTENT {
            return Ok(Value::Null);
        }
        if !status.is_success() {
            return Err(CoreError::invalid("calendar", format!("Google Calendar answered {status}")));
        }
        r.json().await.map_err(|e| CoreError::invalid("calendar", e.to_string()))
    }
}

/// `{dateTime}` or all-day `{date}` → UTC ISO.
fn when(v: &Value) -> Option<String> {
    if let Some(dt) = v.get("dateTime").and_then(Value::as_str) {
        return chrono::DateTime::parse_from_rfc3339(dt).ok().map(|d| format_iso(d.with_timezone(&chrono::Utc)));
    }
    v.get("date").and_then(Value::as_str).map(|d| format!("{d}T00:00:00Z"))
}

fn to_remote(item: &Value) -> Option<RemoteEvent> {
    let deleted = item.get("status").and_then(Value::as_str) == Some("cancelled");
    Some(RemoteEvent {
        id: item.get("id")?.as_str()?.to_string(),
        etag: item.get("etag").and_then(Value::as_str).unwrap_or("").to_string(),
        title: item.get("summary").and_then(Value::as_str).unwrap_or("(no title)").to_string(),
        start: item.get("start").and_then(when).unwrap_or_default(),
        end: item.get("end").and_then(when).unwrap_or_default(),
        deleted,
        hearth_block: item
            .pointer("/extendedProperties/private/hearthBlock")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn body(ev: &OutEvent) -> CoreResult<Value> {
    let start = parse_iso(&ev.start)?.with_timezone(&ev.timezone.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC));
    let end = parse_iso(&ev.end)?.with_timezone(&start.timezone());
    let mut b = json!({
        "summary": ev.title,
        "start": { "dateTime": start.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": ev.timezone },
        "end": { "dateTime": end.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": ev.timezone },
        "extendedProperties": { "private": { "hearthBlock": ev.hearth_block } },
    });
    if let Some(r) = &ev.rrule {
        b["recurrence"] = json!([format!("RRULE:{}", r.trim_start_matches("RRULE:"))]);
    }
    Ok(b)
}

#[async_trait]
impl Provider for Google {
    async fn changes(&self, calendar_id: &str, token: Option<&str>) -> CoreResult<Changes> {
        let mut events = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let mut url = format!("{}?showDeleted=true&maxResults=250", self.events_url(calendar_id));
            match token {
                Some(t) => url.push_str(&format!("&syncToken={}", query_escape(t))),
                None => url.push_str("&singleEvents=false"),
            }
            if let Some(p) = &page {
                url.push_str(&format!("&pageToken={}", query_escape(p)));
            }
            let v = self.send(self.http.get(&url)).await?;
            events.extend(v.get("items").and_then(Value::as_array).into_iter().flatten().filter_map(to_remote));
            match v.get("nextPageToken").and_then(Value::as_str) {
                Some(p) => page = Some(p.to_string()),
                None => {
                    let next = v.get("nextSyncToken").and_then(Value::as_str).unwrap_or_default().to_string();
                    return Ok(Changes { events, next_token: next });
                }
            }
        }
    }

    async fn upsert(&self, calendar_id: &str, remote_id: Option<&str>, ev: &OutEvent) -> CoreResult<(String, String)> {
        let b = body(ev)?;
        let v = match remote_id {
            Some(id) => {
                self.send(self.http.put(format!("{}/{}", self.events_url(calendar_id), query_escape(id))).json(&b))
                    .await?
            }
            None => self.send(self.http.post(self.events_url(calendar_id)).json(&b)).await?,
        };
        let id = v.get("id").and_then(Value::as_str).ok_or_else(|| CoreError::invalid("calendar", "No event id"))?;
        Ok((id.to_string(), v.get("etag").and_then(Value::as_str).unwrap_or("").to_string()))
    }

    async fn delete(&self, calendar_id: &str, remote_id: &str) -> CoreResult<()> {
        self.send(self.http.delete(format!("{}/{}", self.events_url(calendar_id), query_escape(remote_id)))).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::oauth::{self, mock};
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn events_sync_against_a_mocked_api() {
        let created = Arc::new(Mutex::new(0));
        let c2 = created.clone();
        let handler: mock::Handler = Arc::new(move |m, p, _body| match (m, p) {
            ("GET", p) if p.contains("syncToken=tok1") => mock::json(json!({
                "items": [{ "id": "g1", "etag": "\"2\"", "status": "cancelled" }],
                "nextSyncToken": "tok2"
            })),
            ("GET", p) if p.contains("pageToken=p2") => mock::json(json!({
                "items": [{ "id": "g2", "etag": "\"1\"", "summary": "Field trip", "start": { "date": "2026-11-20" }, "end": { "date": "2026-11-21" } }],
                "nextSyncToken": "tok1"
            })),
            ("GET", _) => mock::json(json!({
                "items": [
                    { "id": "g1", "etag": "\"1\"", "summary": "Dentist",
                      "start": { "dateTime": "2026-11-12T13:30:00-06:00" }, "end": { "dateTime": "2026-11-12T14:30:00-06:00" } },
                    { "id": "h9", "etag": "\"1\"", "summary": "Phonics",
                      "start": { "dateTime": "2026-11-12T09:00:00-06:00" }, "end": { "dateTime": "2026-11-12T09:30:00-06:00" },
                      "extendedProperties": { "private": { "hearthBlock": "b1" } } }
                ],
                "nextPageToken": "p2"
            })),
            ("POST", _) => {
                *c2.lock().unwrap() += 1;
                mock::json(json!({ "id": "new1", "etag": "\"1\"" }))
            }
            ("PUT", _) => mock::json(json!({ "id": "new1", "etag": "\"2\"" })),
            ("DELETE", _) => (204, String::new()),
            _ => (404, "{}".into()),
        });
        let seen = mock::Seen::default();
        let base = mock::serve(handler, seen.clone()).await;
        let g = Google::with_base(&base, "access-1");

        let full = g.changes("primary", None).await.unwrap();
        assert_eq!(full.next_token, "tok1");
        assert_eq!(full.events.len(), 3, "both pages");
        assert_eq!(full.events[0].start, "2026-11-12T19:30:00Z");
        assert_eq!(full.events[1].hearth_block.as_deref(), Some("b1"));
        assert_eq!(full.events[2].start, "2026-11-20T00:00:00Z");
        let inc = g.changes("primary", Some("tok1")).await.unwrap();
        assert!(inc.events[0].deleted);
        assert_eq!(inc.next_token, "tok2");

        let ev = OutEvent {
            hearth_block: "b1".into(),
            title: "Math 5".into(),
            start: "2026-11-09T15:00:00Z".into(),
            end: "2026-11-09T16:00:00Z".into(),
            rrule: Some("FREQ=WEEKLY;BYDAY=MO,WE".into()),
            timezone: "America/Chicago".into(),
        };
        assert_eq!(g.upsert("primary", None, &ev).await.unwrap().0, "new1");
        g.upsert("primary", Some("new1"), &ev).await.unwrap();
        g.delete("primary", "new1").await.unwrap();
        assert_eq!(*created.lock().unwrap(), 1);
        let log = seen.0.lock().unwrap().clone();
        let post = log.iter().find(|(m, _, _)| m == "POST").unwrap();
        let sent: Value = serde_json::from_str(&post.2).unwrap();
        assert_eq!(sent["start"]["dateTime"], "2026-11-09T09:00:00");
        assert_eq!(sent["recurrence"][0], "RRULE:FREQ=WEEKLY;BYDAY=MO,WE");
        assert_eq!(sent["extendedProperties"]["private"]["hearthBlock"], "b1");
        assert!(log.iter().any(|(m, p, _)| m == "DELETE" && p.ends_with("/calendars/primary/events/new1")));
    }

    #[tokio::test]
    async fn token_exchange_with_pkce() {
        let handler: mock::Handler = Arc::new(|m, _p, body| {
            if m == "POST" && body.contains("code_verifier=") && body.contains("grant_type=authorization_code") {
                mock::json(json!({ "access_token": "a1", "refresh_token": "r1", "expires_in": 3600 }))
            } else if m == "POST" && body.contains("grant_type=refresh_token") {
                mock::json(json!({ "access_token": "a2", "expires_in": 3600 }))
            } else {
                (400, "{}".into())
            }
        });
        let base = mock::serve(handler, mock::Seen::default()).await;
        let http = reqwest::Client::new();
        let t = oauth::exchange_code(
            &http,
            &format!("{base}/token"),
            "cid",
            "code1",
            "verifier",
            "http://127.0.0.1:9/callback",
        )
        .await
        .unwrap();
        assert_eq!((t.access_token.as_str(), t.refresh_token.as_deref()), ("a1", Some("r1")));
        let t2 = oauth::refresh(&http, &format!("{base}/token"), "cid", "r1").await.unwrap();
        assert_eq!(t2.access_token, "a2");
    }
}
