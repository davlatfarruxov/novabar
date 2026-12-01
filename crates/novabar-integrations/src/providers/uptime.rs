//! Uptime / localhost / API monitor: GET each target, record status + latency.

use std::time::{Duration, Instant};

use novabar_core::DataError;
use serde::{Deserialize, Serialize};

use crate::{validate_endpoint, Http};

pub const MAX_TARGETS: usize = 6;
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetResult {
    /// Display label: host[:port][/path].
    pub label: String,
    pub up: bool,
    pub status: Option<u16>,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UptimeData {
    pub results: Vec<TargetResult>,
}

/// Split the user's text into validated targets (one per line or comma).
pub fn parse_targets(raw: &str) -> Result<Vec<url::Url>, DataError> {
    let targets: Vec<&str> = raw.split([',', '\n']).map(str::trim).filter(|s| !s.is_empty()).collect();
    if targets.is_empty() {
        return Err(DataError::NotConfigured("Add URLs to check in Customize".into()));
    }
    if targets.len() > MAX_TARGETS {
        return Err(DataError::NotConfigured(format!("At most {MAX_TARGETS} URLs")));
    }
    targets
        .into_iter()
        .map(|t| {
            validate_endpoint(t, true).map_err(|e| DataError::NotConfigured(format!("{t}: {e}")))
        })
        .collect()
}

fn label(u: &url::Url) -> String {
    let mut s = u.host_str().unwrap_or("?").to_owned();
    if let Some(p) = u.port() {
        s.push_str(&format!(":{p}"));
    }
    if u.path() != "/" {
        s.push_str(u.path());
    }
    s
}

pub async fn check(params: &serde_json::Value) -> Result<UptimeData, DataError> {
    let raw = params.get("targets").and_then(|v| v.as_str()).unwrap_or("");
    let targets = parse_targets(raw)?;
    let http = Http::for_monitoring(TIMEOUT).map_err(DataError::Unavailable)?;
    check_with(&http, targets).await
}

pub(crate) async fn check_with(http: &Http, targets: Vec<url::Url>) -> Result<UptimeData, DataError> {
    let mut set = tokio::task::JoinSet::new();
    for (i, url) in targets.into_iter().enumerate() {
        let client = http.inner().clone();
        set.spawn(async move {
            let started = Instant::now();
            let res = client.get(url.clone()).send().await;
            let latency = started.elapsed().as_millis() as u64;
            let r = match res {
                Ok(resp) => {
                    let code = resp.status().as_u16();
                    let up = resp.status().is_success() || resp.status().is_redirection();
                    TargetResult {
                        label: label(&url),
                        up,
                        status: Some(code),
                        latency_ms: Some(latency),
                        error: (!up).then(|| format!("HTTP {code}")),
                    }
                }
                Err(e) => TargetResult {
                    label: label(&url),
                    up: false,
                    status: None,
                    latency_ms: None,
                    error: Some(match crate::http::transport_error(e) {
                        DataError::Unavailable(m) => m,
                        other => other.summary(),
                    }),
                },
            };
            (i, r)
        });
    }
    let mut results: Vec<(usize, TargetResult)> = Vec::new();
    while let Some(joined) = set.join_next().await {
        results.push(joined.map_err(|e| DataError::Unavailable(e.to_string()))?);
    }
    results.sort_by_key(|(i, _)| *i);
    Ok(UptimeData { results: results.into_iter().map(|(_, r)| r).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{client, serve, Canned};

    #[test]
    fn target_parsing() {
        assert_eq!(parse_targets("https://a.com, http://localhost:3000/health").unwrap().len(), 2);
        assert!(matches!(parse_targets(""), Err(DataError::NotConfigured(_))));
        assert!(matches!(parse_targets("http://example.com"), Err(DataError::NotConfigured(_))), "plain http only for loopback");
        assert!(parse_targets(&"https://a.com\n".repeat(7)).is_err());
    }

    #[tokio::test]
    async fn checks_up_down_and_unreachable() {
        let (base, _) = serve(vec![Canned::json("/health", "{}"), Canned::status("/broken", 503)]).await;
        // A port nothing listens on: bind then drop to get a free one.
        let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let targets = parse_targets(&format!("{base}/health, {base}/broken, http://{dead}/x")).unwrap();
        let d = check_with(&client(), targets).await.unwrap();
        assert_eq!(d.results.len(), 3);
        assert!(d.results[0].up && d.results[0].status == Some(200) && d.results[0].latency_ms.is_some());
        assert_eq!((d.results[1].up, d.results[1].error.as_deref()), (false, Some("HTTP 503")));
        assert_eq!((d.results[2].up, d.results[2].status), (false, None));
        assert!(d.results[0].label.starts_with("127.0.0.1:"));
    }
}
