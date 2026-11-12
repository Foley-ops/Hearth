//! Microsoft 365 / Outlook adapter (Microsoft Graph). Needs `calendar.microsoft.client_id` (a
//! desktop app registration made by a person). Delta queries give incremental sync; times are
//! requested and sent in UTC so no Windows time-zone mapping is needed.

use async_trait::async_trait;
use serde_json::{Value, json};

use super::oauth::query_escape;
use super::sync::{Changes, OutEvent, Provider, RemoteEvent};
use crate::time::{format_iso, parse_iso};
use crate::{CoreError, CoreResult};

pub const AUTH_URL: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize";
pub const TOKEN_URL: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/token";
pub const API_BASE: &str = "https://graph.microsoft.com/v1.0";
pub const SCOPE: &str = "offline_access Calendars.ReadWrite";
const MARK: &str = "hearth:";

pub struct Microsoft {
    pub http: reqwest::Client,
    pub base: String,
    pub access_token: String,
    /// Delta window: how far back and forward to follow events.
    pub window_days: (i64, i64),
}

impl Microsoft {
    pub fn new(access_token: &str) -> Self {
        Self::with_base(API_BASE, access_token)
    }

    pub fn with_base(base: &str, access_token: &str) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: base.trim_end_matches('/').into(),
            access_token: access_token.into(),
            window_days: (30, 365),
        }
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> CoreResult<Value> {
        let r = req
            .bearer_auth(&self.access_token)
            .header("Prefer", "outlook.timezone=\"UTC\"")
            .send()
            .await
            .map_err(|e| CoreError::invalid("calendar", format!("Could not reach Microsoft 365: {e}")))?;
        let status = r.status();
        if status == reqwest::StatusCode::NO_CONTENT {
            return Ok(Value::Null);
        }
        if !status.is_success() {
            return Err(CoreError::invalid("calendar", format!("Microsoft 365 answered {status}")));
        }
        r.json().await.map_err(|e| CoreError::invalid("calendar", e.to_string()))
    }
}

fn utc(v: Option<&Value>) -> String {
    let dt = v.and_then(|x| x.get("dateTime")).and_then(Value::as_str).unwrap_or("");
    // Graph returns "2026-11-12T19:30:00.0000000" in the requested zone (UTC).
    let trimmed = dt.split('.').next().unwrap_or(dt);
    chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S")
        .map(|n| format_iso(n.and_utc()))
        .unwrap_or_default()
}

fn to_remote(item: &Value) -> Option<RemoteEvent> {
    let id = item.get("id")?.as_str()?.to_string();
    if item.get("@removed").is_some() {
        return Some(RemoteEvent {
            id,
            etag: String::new(),
            title: String::new(),
            start: String::new(),
            end: String::new(),
            deleted: true,
            hearth_block: None,
        });
    }
    Some(RemoteEvent {
        id,
        etag: item
            .get("@odata.etag")
            .or_else(|| item.get("changeKey"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        title: item.get("subject").and_then(Value::as_str).unwrap_or("(no title)").to_string(),
        start: utc(item.get("start")),
        end: utc(item.get("end")),
        deleted: item.get("isCancelled").and_then(Value::as_bool).unwrap_or(false),
        hearth_block: item
            .get("transactionId")
            .and_then(Value::as_str)
            .and_then(|t| t.strip_prefix(MARK))
            .map(str::to_string),
    })
}

/// RRULE FREQ=DAILY|WEEKLY (with BYDAY) → Graph's recurrence; anything else is sent as one event.
fn recurrence(rrule: &str, start_date: &str) -> Option<Value> {
    let parts: std::collections::HashMap<&str, &str> =
        rrule.trim_start_matches("RRULE:").split(';').filter_map(|p| p.split_once('=')).collect();
    let days = |s: &str| -> Vec<&'static str> {
        s.split(',')
            .filter_map(|d| match d {
                "MO" => Some("monday"),
                "TU" => Some("tuesday"),
                "WE" => Some("wednesday"),
                "TH" => Some("thursday"),
                "FR" => Some("friday"),
                "SA" => Some("saturday"),
                "SU" => Some("sunday"),
                _ => None,
            })
            .collect()
    };
    let interval: i64 = parts.get("INTERVAL").and_then(|i| i.parse().ok()).unwrap_or(1);
    let pattern = match *parts.get("FREQ")? {
        "DAILY" => json!({ "type": "daily", "interval": interval }),
        "WEEKLY" => {
            json!({ "type": "weekly", "interval": interval, "daysOfWeek": days(parts.get("BYDAY").copied().unwrap_or("MO")) })
        }
        _ => return None,
    };
    let range = match parts.get("UNTIL") {
        Some(u) => {
            json!({ "type": "endDate", "startDate": start_date, "endDate": format!("{}-{}-{}", &u[0..4], &u[4..6], &u[6..8]) })
        }
        None => json!({ "type": "noEnd", "startDate": start_date }),
    };
    Some(json!({ "pattern": pattern, "range": range }))
}

fn body(ev: &OutEvent) -> CoreResult<Value> {
    let s = parse_iso(&ev.start)?;
    let e = parse_iso(&ev.end)?;
    let mut b = json!({
        "subject": ev.title,
        "start": { "dateTime": s.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": "UTC" },
        "end": { "dateTime": e.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": "UTC" },
        "transactionId": format!("{MARK}{}", ev.hearth_block),
    });
    let local_date = s.with_timezone(&ev.timezone.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC)).date_naive();
    if let Some(r) = ev.rrule.as_deref().and_then(|r| recurrence(r, &local_date.to_string())) {
        b["recurrence"] = r;
    }
    Ok(b)
}

#[async_trait]
impl Provider for Microsoft {
    async fn changes(&self, calendar_id: &str, token: Option<&str>) -> CoreResult<Changes> {
        let mut url = match token {
            Some(delta_link) => delta_link.to_string(),
            None => {
                let now = chrono::Utc::now();
                format!(
                    "{}/me/calendars/{}/calendarView/delta?startDateTime={}&endDateTime={}",
                    self.base,
                    query_escape(calendar_id),
                    query_escape(&format_iso(now - chrono::Duration::days(self.window_days.0))),
                    query_escape(&format_iso(now + chrono::Duration::days(self.window_days.1))),
                )
            }
        };
        let mut events = Vec::new();
        loop {
            let v = self.send(self.http.get(&url)).await?;
            events.extend(v.get("value").and_then(Value::as_array).into_iter().flatten().filter_map(to_remote));
            if let Some(next) = v.get("@odata.nextLink").and_then(Value::as_str) {
                url = next.to_string();
                continue;
            }
            let delta = v.get("@odata.deltaLink").and_then(Value::as_str).unwrap_or_default().to_string();
            return Ok(Changes { events, next_token: delta });
        }
    }

    async fn upsert(&self, calendar_id: &str, remote_id: Option<&str>, ev: &OutEvent) -> CoreResult<(String, String)> {
        let b = body(ev)?;
        let v = match remote_id {
            Some(id) => {
                self.send(self.http.patch(format!("{}/me/events/{}", self.base, query_escape(id))).json(&b)).await?
            }
            None => {
                self.send(
                    self.http.post(format!("{}/me/calendars/{}/events", self.base, query_escape(calendar_id))).json(&b),
                )
                .await?
            }
        };
        let id = v.get("id").and_then(Value::as_str).ok_or_else(|| CoreError::invalid("calendar", "No event id"))?;
        Ok((id.to_string(), v.get("@odata.etag").and_then(Value::as_str).unwrap_or("").to_string()))
    }

    async fn delete(&self, _calendar_id: &str, remote_id: &str) -> CoreResult<()> {
        self.send(self.http.delete(format!("{}/me/events/{}", self.base, query_escape(remote_id)))).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::oauth::mock;
    use std::sync::Arc;

    #[tokio::test]
    async fn delta_sync_and_writes_against_a_mocked_graph() {
        let base_cell: Arc<std::sync::Mutex<String>> = Arc::default();
        let b2 = base_cell.clone();
        let handler: mock::Handler = Arc::new(move |m, p, _| {
            let base = b2.lock().unwrap().clone();
            match (m, p) {
                ("GET", p) if p.contains("calendarView/delta?startDateTime") => mock::json(json!({
                    "value": [{ "id": "m1", "@odata.etag": "W/\"1\"", "subject": "Piano",
                                "start": { "dateTime": "2026-11-12T22:00:00.0000000", "timeZone": "UTC" },
                                "end": { "dateTime": "2026-11-12T22:45:00.0000000", "timeZone": "UTC" } }],
                    "@odata.nextLink": format!("{base}/page2")
                })),
                ("GET", "/page2") => mock::json(json!({
                    "value": [{ "id": "m2", "subject": "Ours", "transactionId": "hearth:b7",
                                "start": { "dateTime": "2026-11-12T15:00:00.0000000" }, "end": { "dateTime": "2026-11-12T16:00:00.0000000" } }],
                    "@odata.deltaLink": format!("{base}/delta1")
                })),
                ("GET", "/delta1") => mock::json(json!({
                    "value": [{ "id": "m1", "@removed": { "reason": "deleted" } }],
                    "@odata.deltaLink": format!("{base}/delta2")
                })),
                ("POST", _) => mock::json(json!({ "id": "x1", "@odata.etag": "W/\"1\"" })),
                ("PATCH", _) => mock::json(json!({ "id": "x1", "@odata.etag": "W/\"2\"" })),
                ("DELETE", _) => (204, String::new()),
                _ => (404, "{}".into()),
            }
        });
        let seen = mock::Seen::default();
        let base = mock::serve(handler, seen.clone()).await;
        *base_cell.lock().unwrap() = base.clone();
        let ms = Microsoft::with_base(&base, "t");

        let full = ms.changes("cal-1", None).await.unwrap();
        assert_eq!(full.events.len(), 2);
        assert_eq!(
            (full.events[0].start.as_str(), full.events[0].end.as_str()),
            ("2026-11-12T22:00:00Z", "2026-11-12T22:45:00Z")
        );
        assert_eq!(full.events[1].hearth_block.as_deref(), Some("b7"));
        assert_eq!(full.next_token, format!("{base}/delta1"));
        let inc = ms.changes("cal-1", Some(&full.next_token)).await.unwrap();
        assert!(inc.events[0].deleted);

        let ev = OutEvent {
            hearth_block: "b1".into(),
            title: "Math 5".into(),
            start: "2026-11-09T15:00:00Z".into(),
            end: "2026-11-09T16:00:00Z".into(),
            rrule: Some("FREQ=WEEKLY;BYDAY=MO,WE".into()),
            timezone: "America/Chicago".into(),
        };
        assert_eq!(ms.upsert("cal-1", None, &ev).await.unwrap().0, "x1");
        ms.upsert("cal-1", Some("x1"), &ev).await.unwrap();
        ms.delete("cal-1", "x1").await.unwrap();
        let log = seen.0.lock().unwrap().clone();
        let post = log.iter().find(|(m, _, _)| m == "POST").unwrap();
        let sent: Value = serde_json::from_str(&post.2).unwrap();
        assert_eq!(sent["transactionId"], "hearth:b1");
        assert_eq!(sent["start"]["timeZone"], "UTC");
        assert_eq!(sent["recurrence"]["pattern"]["daysOfWeek"], json!(["monday", "wednesday"]));
        assert_eq!(sent["recurrence"]["range"]["startDate"], "2026-11-09");
        assert!(log.iter().any(|(m, p, _)| m == "PATCH" && p == "/me/events/x1"));
        assert!(post.1.starts_with("/me/calendars/cal-1/events"));
    }

    #[test]
    fn unsupported_rules_send_a_single_event() {
        assert!(recurrence("FREQ=MONTHLY;BYMONTHDAY=1", "2026-11-01").is_none());
        assert_eq!(
            recurrence("FREQ=DAILY;INTERVAL=2;UNTIL=20261220T000000Z", "2026-11-01").unwrap()["range"]["endDate"],
            "2026-12-20"
        );
    }
}
