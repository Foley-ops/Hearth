//! CalDAV adapter (RFC 4791 + sync-collection, RFC 6578) for iCloud, Fastmail, Nextcloud and
//! similar servers. Uses an app-specific password over HTTPS (Basic auth). Calendar ids are the
//! calendar collection URLs; event ids are their hrefs.

use async_trait::async_trait;
use chrono::{NaiveDate, NaiveDateTime, TimeZone};
use regex::Regex;

use super::sync::{Changes, OutEvent, Provider, RemoteEvent};
use crate::time::{format_iso, parse_iso};
use crate::{CoreError, CoreResult};

pub struct CalDav {
    pub http: reqwest::Client,
    pub base: String,
    pub user: String,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemoteCalendar {
    pub url: String,
    pub name: String,
}

fn method(m: &str) -> reqwest::Method {
    reqwest::Method::from_bytes(m.as_bytes()).expect("valid method")
}

/// Inner text of every `<prefix:name ...>…</prefix:name>` (namespace prefixes vary by server).
fn elements(xml: &str, name: &str) -> Vec<String> {
    let re = Regex::new(&format!(r"(?s)<(?:[\w-]+:)?{name}\b[^>]*>(.*?)</(?:[\w-]+:)?{name}>")).unwrap();
    re.captures_iter(xml).map(|c| c[1].trim().to_string()).collect()
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Unfold and read one VEVENT: (uid, summary, start UTC, end UTC, hearth block).
pub fn parse_vevent(ics: &str) -> Option<(String, String, String, String, Option<String>)> {
    let unfolded = ics.replace("\r\n ", "").replace("\n ", "").replace("\r\n\t", "");
    let mut uid = None;
    let mut summary = String::from("(no title)");
    let (mut start, mut end) = (None, None);
    let mut block = None;
    let mut in_event = false;
    for line in unfolded.lines() {
        let line = line.trim_end_matches('\r');
        if line == "BEGIN:VEVENT" {
            in_event = true;
            continue;
        }
        if line == "END:VEVENT" {
            break;
        }
        if !in_event {
            continue;
        }
        let Some((head, value)) = line.split_once(':') else { continue };
        let mut parts = head.split(';');
        let key = parts.next().unwrap_or("");
        let tzid = parts.find_map(|p| p.strip_prefix("TZID="));
        let at = |v: &str| -> Option<String> {
            if let Some(z) = v.strip_suffix('Z') {
                return NaiveDateTime::parse_from_str(z, "%Y%m%dT%H%M%S").ok().map(|n| format_iso(n.and_utc()));
            }
            if v.len() == 8 {
                return NaiveDate::parse_from_str(v, "%Y%m%d").ok().map(|d| format!("{d}T00:00:00Z"));
            }
            let n = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?;
            let tz: chrono_tz::Tz = tzid.and_then(|t| t.parse().ok()).unwrap_or(chrono_tz::UTC);
            tz.from_local_datetime(&n).earliest().map(|d| format_iso(d.with_timezone(&chrono::Utc)))
        };
        match key {
            "UID" => uid = Some(value.to_string()),
            "SUMMARY" => summary = value.replace("\\,", ",").replace("\\;", ";").replace("\\n", " "),
            "DTSTART" => start = at(value),
            "DTEND" => end = at(value),
            "X-HEARTH-BLOCK" => block = Some(value.to_string()),
            _ => {}
        }
    }
    let start = start?;
    let end = end.unwrap_or_else(|| start.clone());
    Some((uid?, summary, start, end, block))
}

fn ics_for(ev: &OutEvent) -> CoreResult<String> {
    let stamp = |iso: &str| -> CoreResult<String> { Ok(parse_iso(iso)?.format("%Y%m%dT%H%M%SZ").to_string()) };
    let esc = |s: &str| s.replace('\\', "\\\\").replace(',', "\\,").replace(';', "\\;");
    let mut out = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Hearth//EN\r\nBEGIN:VEVENT\r\nUID:{}@hearth\r\nDTSTAMP:{}\r\nDTSTART:{}\r\nDTEND:{}\r\nSUMMARY:{}\r\nX-HEARTH-BLOCK:{}\r\n",
        ev.hearth_block,
        chrono::Utc::now().format("%Y%m%dT%H%M%SZ"),
        stamp(&ev.start)?,
        stamp(&ev.end)?,
        esc(&ev.title),
        ev.hearth_block
    );
    if let Some(r) = &ev.rrule {
        out.push_str(&format!("RRULE:{}\r\n", r.trim_start_matches("RRULE:")));
    }
    out.push_str("END:VEVENT\r\nEND:VCALENDAR\r\n");
    Ok(out)
}

impl CalDav {
    pub fn new(base: &str, user: &str, password: &str) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: base.trim_end_matches('/').into(),
            user: user.into(),
            password: password.into(),
        }
    }

    fn abs(&self, href: &str) -> String {
        if href.starts_with("http") {
            return href.to_string();
        }
        let origin = self.base.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
        format!("{origin}{href}")
    }

    async fn dav(
        &self,
        m: &str,
        url: &str,
        depth: Option<&str>,
        body: Option<String>,
    ) -> CoreResult<(u16, String, Option<String>)> {
        let mut req = self.http.request(method(m), url).basic_auth(&self.user, Some(&self.password));
        if let Some(d) = depth {
            req = req.header("Depth", d);
        }
        if let Some(b) = body {
            req = req.header("Content-Type", "application/xml; charset=utf-8").body(b);
        }
        let r = req
            .send()
            .await
            .map_err(|e| CoreError::invalid("calendar", format!("Could not reach the calendar server: {e}")))?;
        let status = r.status().as_u16();
        if status == 401 {
            return Err(CoreError::invalid(
                "calendar",
                "The calendar server did not accept that user name and app password",
            ));
        }
        let etag = r.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
        Ok((status, r.text().await.unwrap_or_default(), etag))
    }

    /// Principal → calendar home → calendars (collections whose resourcetype includes calendar).
    pub async fn discover(&self) -> CoreResult<Vec<RemoteCalendar>> {
        let prop = |p: &str| {
            format!(
                "<d:propfind xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><d:prop>{p}</d:prop></d:propfind>"
            )
        };
        let (_, xml, _) =
            self.dav("PROPFIND", &self.base, Some("0"), Some(prop("<d:current-user-principal/>"))).await?;
        let principal = elements(&xml, "current-user-principal")
            .first()
            .and_then(|p| elements(p, "href").into_iter().next())
            .ok_or_else(|| CoreError::invalid("calendar", "That address is not a CalDAV server"))?;
        let (_, xml, _) =
            self.dav("PROPFIND", &self.abs(&principal), Some("0"), Some(prop("<c:calendar-home-set/>"))).await?;
        let home = elements(&xml, "calendar-home-set")
            .first()
            .and_then(|p| elements(p, "href").into_iter().next())
            .ok_or_else(|| CoreError::invalid("calendar", "No calendar home on that server"))?;
        let (_, xml, _) =
            self.dav("PROPFIND", &self.abs(&home), Some("1"), Some(prop("<d:resourcetype/><d:displayname/>"))).await?;
        Ok(elements(&xml, "response")
            .into_iter()
            .filter(|r| {
                elements(r, "resourcetype").iter().any(|t| Regex::new(r"<(?:[\w-]+:)?calendar\b").unwrap().is_match(t))
            })
            .filter_map(|r| {
                let href = elements(&r, "href").into_iter().next()?;
                let name = elements(&r, "displayname")
                    .into_iter()
                    .next()
                    .map(|n| unescape(&n))
                    .unwrap_or_else(|| href.clone());
                Some(RemoteCalendar { url: self.abs(&href), name })
            })
            .collect())
    }
}

#[async_trait]
impl Provider for CalDav {
    async fn changes(&self, calendar_id: &str, token: Option<&str>) -> CoreResult<Changes> {
        let body = format!(
            "<d:sync-collection xmlns:d=\"DAV:\"><d:sync-token>{}</d:sync-token><d:sync-level>1</d:sync-level><d:prop><d:getetag/></d:prop></d:sync-collection>",
            token.unwrap_or("")
        );
        let (status, xml, _) = self.dav("REPORT", calendar_id, Some("1"), Some(body)).await?;
        if status >= 400 {
            return Err(CoreError::invalid("calendar", format!("The calendar server answered {status}")));
        }
        let next = elements(&xml, "sync-token").into_iter().last().unwrap_or_default();
        let mut events = Vec::new();
        for r in elements(&xml, "response") {
            let Some(href) = elements(&r, "href").into_iter().next() else { continue };
            if !href.ends_with(".ics") {
                continue;
            }
            let gone = elements(&r, "status").iter().any(|s| s.contains(" 404"));
            if gone {
                events.push(RemoteEvent {
                    id: href,
                    etag: String::new(),
                    title: String::new(),
                    start: String::new(),
                    end: String::new(),
                    deleted: true,
                    hearth_block: None,
                });
                continue;
            }
            let etag = elements(&r, "getetag").into_iter().next().map(|e| unescape(&e)).unwrap_or_default();
            let (_, ics, _) = self.dav("GET", &self.abs(&href), None, None).await?;
            if let Some((_, title, start, end, block)) = parse_vevent(&ics) {
                events.push(RemoteEvent { id: href, etag, title, start, end, deleted: false, hearth_block: block });
            }
        }
        Ok(Changes { events, next_token: next })
    }

    async fn upsert(&self, calendar_id: &str, remote_id: Option<&str>, ev: &OutEvent) -> CoreResult<(String, String)> {
        let href = match remote_id {
            Some(h) => h.to_string(),
            None => {
                let path = calendar_id.splitn(4, '/').nth(3).map(|p| format!("/{p}")).unwrap_or_default();
                format!("{}/{}.ics", path.trim_end_matches('/'), ev.hearth_block)
            }
        };
        let r = self
            .http
            .put(self.abs(&href))
            .basic_auth(&self.user, Some(&self.password))
            .header("Content-Type", "text/calendar; charset=utf-8")
            .body(ics_for(ev)?)
            .send()
            .await
            .map_err(|e| CoreError::invalid("calendar", e.to_string()))?;
        if !r.status().is_success() {
            return Err(CoreError::invalid("calendar", format!("The calendar server answered {}", r.status())));
        }
        let etag = r.headers().get("etag").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        Ok((href, etag))
    }

    async fn delete(&self, _calendar_id: &str, remote_id: &str) -> CoreResult<()> {
        let (status, _, _) = self.dav("DELETE", &self.abs(remote_id), None, None).await?;
        if status >= 400 && status != 404 {
            return Err(CoreError::invalid("calendar", format!("The calendar server answered {status}")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::oauth::mock;
    use std::sync::Arc;

    const DENTIST: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:abc-1\r\nSUMMARY:Dentist\\, June\r\nDTSTART;TZID=America/Chicago:20261112T133000\r\nDTEND;TZID=America/Chicago:20261112T143000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    fn responder() -> mock::Handler {
        Arc::new(|m, p, body| {
            let xml = |s: &str| (207, s.to_string());
            match (m, p) {
                ("PROPFIND", "/dav") => xml(
                    "<d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>/dav</d:href><d:propstat><d:prop><d:current-user-principal><d:href>/dav/principals/me/</d:href></d:current-user-principal></d:prop></d:propstat></d:response></d:multistatus>",
                ),
                ("PROPFIND", "/dav/principals/me/") => xml(
                    "<D:multistatus xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\"><D:response><D:href>/dav/principals/me/</D:href><D:propstat><D:prop><C:calendar-home-set><D:href>/dav/calendars/me/</D:href></C:calendar-home-set></D:prop></D:propstat></D:response></D:multistatus>",
                ),
                ("PROPFIND", "/dav/calendars/me/") => {
                    xml("<d:multistatus xmlns:d=\"DAV:\" xmlns:cal=\"urn:ietf:params:xml:ns:caldav\">\
                    <d:response><d:href>/dav/calendars/me/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>\
                    <d:response><d:href>/dav/calendars/me/family/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><cal:calendar/></d:resourcetype><d:displayname>Family &amp; school</d:displayname></d:prop></d:propstat></d:response>\
                    </d:multistatus>")
                }
                ("REPORT", "/dav/calendars/me/family/") if body.contains("<d:sync-token></d:sync-token>") => {
                    xml("<d:multistatus xmlns:d=\"DAV:\">\
                    <d:response><d:href>/dav/calendars/me/family/abc-1.ics</d:href><d:propstat><d:prop><d:getetag>&quot;e1&quot;</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>\
                    <d:sync-token>http://example/sync/1</d:sync-token></d:multistatus>")
                }
                ("REPORT", "/dav/calendars/me/family/") => xml("<d:multistatus xmlns:d=\"DAV:\">\
                    <d:response><d:href>/dav/calendars/me/family/abc-1.ics</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>\
                    <d:sync-token>http://example/sync/2</d:sync-token></d:multistatus>"),
                ("GET", "/dav/calendars/me/family/abc-1.ics") => (200, DENTIST.to_string()),
                ("PUT", _) => (201, String::new()),
                ("DELETE", _) => (204, String::new()),
                _ => (404, String::new()),
            }
        })
    }

    #[tokio::test]
    async fn discover_sync_and_write() {
        let seen = mock::Seen::default();
        let base = mock::serve(responder(), seen.clone()).await;
        let dav = CalDav::new(&format!("{base}/dav"), "me@example.com", "app-password");
        let cals = dav.discover().await.unwrap();
        assert_eq!(
            cals,
            vec![RemoteCalendar { url: format!("{base}/dav/calendars/me/family/"), name: "Family & school".into() }]
        );

        let full = dav.changes(&cals[0].url, None).await.unwrap();
        assert_eq!(full.next_token, "http://example/sync/1");
        let e = &full.events[0];
        assert_eq!(
            (e.title.as_str(), e.start.as_str(), e.end.as_str()),
            ("Dentist, June", "2026-11-12T19:30:00Z", "2026-11-12T20:30:00Z")
        );
        assert_eq!(e.etag, "\"e1\"");
        let inc = dav.changes(&cals[0].url, Some(&full.next_token)).await.unwrap();
        assert!(inc.events[0].deleted);

        let ev = OutEvent {
            hearth_block: "b1".into(),
            title: "Math 5; review".into(),
            start: "2026-11-09T15:00:00Z".into(),
            end: "2026-11-09T16:00:00Z".into(),
            rrule: Some("FREQ=WEEKLY;BYDAY=MO".into()),
            timezone: "America/Chicago".into(),
        };
        let (href, _) = dav.upsert(&cals[0].url, None, &ev).await.unwrap();
        assert_eq!(href, "/dav/calendars/me/family/b1.ics");
        dav.delete(&cals[0].url, &href).await.unwrap();
        let log = seen.0.lock().unwrap().clone();
        let put = log.iter().find(|(m, _, _)| m == "PUT").unwrap();
        assert!(put.2.contains("SUMMARY:Math 5\\; review") && put.2.contains("RRULE:FREQ=WEEKLY;BYDAY=MO"));
        assert!(put.2.contains("X-HEARTH-BLOCK:b1") && put.2.contains("DTSTART:20261109T150000Z"));
        let back = parse_vevent(&put.2).unwrap();
        assert_eq!(back.4.as_deref(), Some("b1"));
    }
}
