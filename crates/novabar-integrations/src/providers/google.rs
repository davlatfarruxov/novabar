//! Google APIs over OAuth (see [`crate::oauth`]):
//!
//! * Gmail API v1 — unread count of the inbox (`users.labels.get`) and the
//!   sender/subject of the newest unread messages (`users.messages.list` with
//!   label filters + `users.messages.get?format=metadata`). Scope
//!   `gmail.metadata`: NovaBar can never read message bodies.
//! * Calendar API v3 — upcoming events of the primary calendar
//!   (`events.list`, `singleEvents=true`, `orderBy=startTime`). Scope
//!   `calendar.events.readonly`.

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use novabar_core::DataError;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{Http, Secret};

pub const GMAIL_BASE: &str = "https://gmail.googleapis.com";
pub const CALENDAR_BASE: &str = "https://www.googleapis.com";
const MAX_MESSAGES: u64 = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MailSummary {
    pub from: String,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GmailData {
    pub unread: u64,
    /// Newest unread inbox messages (empty when the widget hides them).
    pub recent: Vec<MailSummary>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventSummary {
    pub title: String,
    /// RFC 3339 for timed events, `YYYY-MM-DD` for all-day events.
    pub start: String,
    pub end: String,
    pub all_day: bool,
    pub location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalendarData {
    pub events: Vec<EventSummary>,
}

fn bearer(token: &Secret) -> String {
    format!("Bearer {}", token.expose())
}

fn join(base: &str, path: &str) -> Result<Url, DataError> {
    Url::parse(base).and_then(|b| b.join(path)).map_err(|e| DataError::Invalid(e.to_string()))
}

/// "Ada Lovelace <ada@example.com>" → "Ada Lovelace"; bare addresses kept.
pub fn display_name(from: &str) -> String {
    let from = from.trim();
    match from.split_once('<') {
        Some((name, addr)) => {
            let name = name.trim().trim_matches('"').trim();
            if name.is_empty() {
                addr.trim_end_matches('>').trim().to_owned()
            } else {
                name.to_owned()
            }
        }
        None => from.to_owned(),
    }
}

pub async fn gmail(http: &Http, base: &str, token: &Secret, with_messages: bool) -> Result<GmailData, DataError> {
    let auth = bearer(token);
    let h = [("authorization", auth.as_str())];
    let inbox = http.get_json(join(base, "/gmail/v1/users/me/labels/INBOX")?, &h).await?;
    let unread = inbox
        .get("messagesUnread")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| DataError::Invalid("label without messagesUnread".into()))?;
    let mut recent = Vec::new();
    if with_messages && unread > 0 {
        let mut list = join(base, "/gmail/v1/users/me/messages")?;
        list.query_pairs_mut()
            .append_pair("labelIds", "INBOX")
            .append_pair("labelIds", "UNREAD")
            .append_pair("maxResults", &MAX_MESSAGES.to_string());
        let ids: Vec<String> = http
            .get_json(list, &h)
            .await?
            .get("messages")
            .and_then(|m| m.as_array())
            .map(|a| a.iter().filter_map(|m| m.get("id")?.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        for id in ids.iter().take(MAX_MESSAGES as usize) {
            // Message ids are hex; refuse anything else before putting it in a path.
            if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
                continue;
            }
            let mut u = join(base, &format!("/gmail/v1/users/me/messages/{id}"))?;
            u.query_pairs_mut()
                .append_pair("format", "metadata")
                .append_pair("metadataHeaders", "From")
                .append_pair("metadataHeaders", "Subject");
            let msg = http.get_json(u, &h).await?;
            let header = |name: &str| {
                msg.pointer("/payload/headers")
                    .and_then(|hs| hs.as_array())
                    .and_then(|hs| {
                        hs.iter().find(|x| x.get("name").and_then(|n| n.as_str()).is_some_and(|n| n.eq_ignore_ascii_case(name)))
                    })
                    .and_then(|x| x.get("value")?.as_str())
                    .unwrap_or("")
                    .to_owned()
            };
            let subject = header("Subject");
            recent.push(MailSummary {
                from: display_name(&header("From")),
                subject: if subject.trim().is_empty() { "(no subject)".into() } else { subject },
            });
        }
    }
    Ok(GmailData { unread, recent })
}

pub async fn calendar(
    http: &Http,
    base: &str,
    token: &Secret,
    params: &serde_json::Value,
    now: DateTime<Utc>,
) -> Result<CalendarData, DataError> {
    let days = params.get("days").and_then(|v| v.as_u64()).unwrap_or(7).clamp(1, 31);
    let max = params.get("max").and_then(|v| v.as_u64()).unwrap_or(6).clamp(1, 20);
    let mut u = join(base, "/calendar/v3/calendars/primary/events")?;
    // Start of today (UTC-safe lower bound: events that already began today still show).
    let from = now - ChronoDuration::hours(12);
    u.query_pairs_mut()
        .append_pair("timeMin", &from.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .append_pair("timeMax", &(now + ChronoDuration::days(days as i64)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .append_pair("singleEvents", "true")
        .append_pair("orderBy", "startTime")
        .append_pair("maxResults", &(max * 2).to_string())
        .append_pair("fields", "items(summary,status,start,end,location)");
    let auth = bearer(token);
    let v = http.get_json(u, &[("authorization", auth.as_str())]).await?;
    let items = v.get("items").and_then(|i| i.as_array()).cloned().unwrap_or_default();
    let mut events = Vec::new();
    for it in items {
        if it.get("status").and_then(|s| s.as_str()) == Some("cancelled") {
            continue;
        }
        let when = |k: &str| -> Option<(String, bool)> {
            let o = it.get(k)?;
            o.get("dateTime")
                .and_then(|d| d.as_str())
                .map(|d| (d.to_owned(), false))
                .or_else(|| o.get("date").and_then(|d| d.as_str()).map(|d| (d.to_owned(), true)))
        };
        let (Some((start, all_day)), Some((end, _))) = (when("start"), when("end")) else { continue };
        // Skip timed events that have already ended.
        if !all_day && DateTime::parse_from_rfc3339(&end).is_ok_and(|e| e.with_timezone(&Utc) <= now) {
            continue;
        }
        events.push(EventSummary {
            title: it.get("summary").and_then(|s| s.as_str()).filter(|s| !s.trim().is_empty()).unwrap_or("(no title)").to_owned(),
            start,
            end,
            all_day,
            location: it.get("location").and_then(|s| s.as_str()).filter(|s| !s.is_empty()).map(str::to_owned),
        });
        if events.len() as u64 >= max {
            break;
        }
    }
    Ok(CalendarData { events })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{self, Canned};

    #[test]
    fn sender_names() {
        assert_eq!(display_name("Ada Lovelace <ada@example.com>"), "Ada Lovelace");
        assert_eq!(display_name("\"Bob, B.\" <b@x.org>"), "Bob, B.");
        assert_eq!(display_name("<c@x.org>"), "c@x.org");
        assert_eq!(display_name("d@x.org"), "d@x.org");
    }

    #[tokio::test]
    async fn gmail_counts_and_headers() {
        let (base, seen) = testserver::serve(vec![
            Canned::json("/gmail/v1/users/me/labels/INBOX", r#"{"id":"INBOX","messagesUnread":12,"messagesTotal":400}"#),
            Canned::json("/gmail/v1/users/me/messages?", r#"{"messages":[{"id":"18c1a","threadId":"t"},{"id":"../evil"}]}"#),
            Canned::json(
                "/gmail/v1/users/me/messages/18c1a",
                r#"{"id":"18c1a","payload":{"headers":[{"name":"Subject","value":"Lunch?"},{"name":"From","value":"Ada <ada@x.org>"}]}}"#,
            ),
        ])
        .await;
        let http = testserver::client();
        let d = gmail(&http, &base, &Secret::new("tok".into()), true).await.unwrap();
        assert_eq!(d.unread, 12);
        assert_eq!(d.recent, vec![MailSummary { from: "Ada".into(), subject: "Lunch?".into() }]);
        let reqs = seen.lock().unwrap().join("\n");
        assert!(reqs.contains("authorization: Bearer tok"));
        assert!(reqs.contains("labelIds=INBOX&labelIds=UNREAD"));
        assert!(!reqs.contains("evil"), "invalid ids are never requested");
        assert!(reqs.contains("format=metadata"));
        // Hidden messages: one request only.
        let n = seen.lock().unwrap().len();
        gmail(&http, &base, &Secret::new("tok".into()), false).await.unwrap();
        assert_eq!(seen.lock().unwrap().len(), n + 1);
    }

    #[tokio::test]
    async fn calendar_events_filtered_and_capped() {
        let body = r#"{"items":[
            {"summary":"Old","start":{"dateTime":"2026-03-02T07:00:00Z"},"end":{"dateTime":"2026-03-02T08:00:00Z"}},
            {"summary":"Gone","status":"cancelled","start":{"dateTime":"2026-03-02T15:00:00Z"},"end":{"dateTime":"2026-03-02T16:00:00Z"}},
            {"summary":"Standup","location":"Room 2","start":{"dateTime":"2026-03-02T10:00:00+01:00"},"end":{"dateTime":"2026-03-02T10:15:00+01:00"}},
            {"start":{"date":"2026-03-03"},"end":{"date":"2026-03-04"}},
            {"summary":"Third","start":{"dateTime":"2026-03-04T10:00:00Z"},"end":{"dateTime":"2026-03-04T11:00:00Z"}}
        ]}"#;
        let (base, seen) = testserver::serve(vec![Canned::json("/calendar/v3/calendars/primary/events", body)]).await;
        let now = "2026-03-02T08:30:00Z".parse::<DateTime<Utc>>().unwrap();
        let d = calendar(&testserver::client(), &base, &Secret::new("t".into()), &serde_json::json!({"days": 3, "max": 2}), now)
            .await
            .unwrap();
        assert_eq!(d.events.len(), 2);
        assert_eq!(d.events[0].title, "Standup");
        assert_eq!(d.events[0].location.as_deref(), Some("Room 2"));
        assert_eq!((d.events[1].title.as_str(), d.events[1].all_day), ("(no title)", true));
        let req = seen.lock().unwrap()[0].clone();
        assert!(req.contains("singleEvents=true") && req.contains("orderBy=startTime"), "{req}");
        assert!(req.contains("timeMax=2026-03-05T08%3A30%3A00Z"), "{req}");
    }

    #[tokio::test]
    async fn rejected_token_is_unauthorized() {
        let (base, _) = testserver::serve(vec![Canned::status("/", 401)]).await;
        let r = gmail(&testserver::client(), &base, &Secret::new("t".into()), true).await;
        assert_eq!(r.unwrap_err(), DataError::Unauthorized);
    }
}
