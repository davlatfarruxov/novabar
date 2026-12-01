//! GitHub REST API (api.github.com, version 2022-11-28).
//!
//! * `notifications`: unread notifications + open PRs requesting your review
//!   (needs a token: fine-grained PAT with "Notifications: read" for
//!   notifications; search works with any token).
//! * `latest_run`: newest GitHub Actions workflow run of a repository
//!   ("deployment status"). Works without a token for public repositories.

use novabar_core::DataError;
use serde::{Deserialize, Serialize};
use url::Url;

use super::param;
use crate::{Http, Secret};

pub const BASE: &str = "https://api.github.com";
const PAGE: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotificationsData {
    pub unread: u32,
    /// True when there are at least `unread` (one page fetched to stay cheap).
    pub unread_capped: bool,
    pub review_requests: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunData {
    pub repo: String,
    pub workflow: String,
    pub branch: String,
    pub event: String,
    /// queued | in_progress | completed | waiting | requested | pending
    pub status: String,
    /// success | failure | cancelled | skipped | timed_out | action_required | neutral | null
    pub conclusion: Option<String>,
    pub run_number: u64,
    /// RFC 3339 timestamp.
    pub updated_at: String,
}

/// `owner/name` with GitHub's allowed characters.
/// Owners are letters, digits and hyphens; repository names may also use
/// `.` and `_` (e.g. `.github`) but never `.`/`..`, so the value can't walk
/// the API path.
pub fn valid_repo(repo: &str) -> bool {
    let owner_ok = |s: &str| !s.is_empty() && s.len() <= 39 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let name_ok = |s: &str| {
        !s.is_empty() && s.len() <= 100 && s != "." && s != ".." && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    matches!(repo.split_once('/'), Some((o, n)) if owner_ok(o) && name_ok(n))
}

fn headers(token: Option<&Secret>) -> Vec<(&'static str, String)> {
    let mut h = vec![
        ("accept", "application/vnd.github+json".to_owned()),
        ("x-github-api-version", "2022-11-28".to_owned()),
    ];
    if let Some(t) = token {
        h.push(("authorization", format!("Bearer {}", t.expose())));
    }
    h
}

async fn get(http: &Http, url: Url, token: Option<&Secret>) -> Result<serde_json::Value, DataError> {
    let h = headers(token);
    let refs: Vec<(&str, &str)> = h.iter().map(|(k, v)| (*k, v.as_str())).collect();
    http.get_json(url, &refs).await
}

pub async fn notifications(http: &Http, base: &str, token: &Secret) -> Result<NotificationsData, DataError> {
    let root = Url::parse(base).map_err(|e| DataError::Invalid(e.to_string()))?;
    let mut n = root.join("/notifications").unwrap();
    n.query_pairs_mut().append_pair("per_page", &PAGE.to_string());
    let list = get(http, n, Some(token)).await?;
    let unread = list.as_array().ok_or_else(|| DataError::Invalid("expected a list".into()))?.len();

    let mut s = root.join("/search/issues").unwrap();
    s.query_pairs_mut()
        .append_pair("q", "is:open is:pr review-requested:@me archived:false")
        .append_pair("per_page", "1");
    let search = get(http, s, Some(token)).await?;
    let review_requests = search
        .get("total_count")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| DataError::Invalid("search reply without total_count".into()))?;
    Ok(NotificationsData {
        unread: unread as u32,
        unread_capped: unread >= PAGE,
        review_requests: review_requests.min(u32::MAX as u64) as u32,
    })
}

#[derive(Deserialize)]
struct Runs {
    workflow_runs: Vec<Run>,
}

#[derive(Deserialize)]
struct Run {
    name: Option<String>,
    head_branch: Option<String>,
    event: String,
    status: Option<String>,
    conclusion: Option<String>,
    run_number: u64,
    updated_at: String,
}

pub async fn latest_run(http: &Http, base: &str, params: &serde_json::Value, token: Option<&Secret>) -> Result<RunData, DataError> {
    let repo = param(params, "repo").ok_or_else(|| DataError::NotConfigured("Set a repository (owner/name)".into()))?;
    if !valid_repo(repo) {
        return Err(DataError::NotConfigured("Repository must look like owner/name".into()));
    }
    let mut url = Url::parse(base)
        .map_err(|e| DataError::Invalid(e.to_string()))?
        .join(&format!("/repos/{repo}/actions/runs"))
        .unwrap();
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("per_page", "1");
        if let Some(branch) = param(params, "branch") {
            if branch.len() <= 255 && !branch.chars().any(|c| c.is_whitespace() || c.is_control()) {
                q.append_pair("branch", branch);
            }
        }
    }
    let runs: Runs = match get(http, url, token).await {
        // Anonymous 404 on a private repo: say what will fix it.
        Err(DataError::NotConfigured(_)) if token.is_none() => {
            return Err(DataError::NotConfigured("Repository not found (private? add a GitHub token)".into()))
        }
        other => serde_json::from_value(other?).map_err(|e| DataError::Invalid(e.to_string()))?,
    };
    let r = runs
        .workflow_runs
        .into_iter()
        .next()
        .ok_or_else(|| DataError::NotConfigured("No workflow runs yet".into()))?;
    Ok(RunData {
        repo: repo.to_owned(),
        workflow: r.name.unwrap_or_else(|| "Workflow".into()),
        branch: r.head_branch.unwrap_or_default(),
        event: r.event,
        status: r.status.unwrap_or_else(|| "unknown".into()),
        conclusion: r.conclusion,
        run_number: r.run_number,
        updated_at: r.updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{client, serve, Canned};

    #[test]
    fn repo_validation() {
        assert!(valid_repo("rust-lang/rust"));
        assert!(valid_repo("acme/.github"));
        assert!(!valid_repo("a.b/c_d-e"), "owners have no dots");
        assert!(!valid_repo("rust-lang"));
        assert!(!valid_repo("a/b/c"));
        assert!(!valid_repo("a/.."));
        assert!(!valid_repo("../etc"));
        assert!(!valid_repo("a b/c"));
    }

    #[tokio::test]
    async fn notifications_and_reviews() {
        let (base, seen) = serve(vec![
            Canned::json("/notifications", r#"[{"id":"1"},{"id":"2"},{"id":"3"}]"#),
            Canned::json("/search/issues", r#"{"total_count":2,"items":[{}]}"#),
        ])
        .await;
        let d = notifications(&client(), &base, &Secret::new("ghp_test".into())).await.unwrap();
        assert_eq!(d, NotificationsData { unread: 3, unread_capped: false, review_requests: 2 });
        let reqs = seen.lock().unwrap();
        assert!(reqs[0].to_lowercase().contains("authorization: bearer ghp_test"));
        assert!(reqs[0].to_lowercase().contains("x-github-api-version: 2022-11-28"));
        assert!(reqs[1].contains("review-requested%3A%40me"));
    }

    #[tokio::test]
    async fn auth_and_rate_limit_mapping() {
        let (base, _) = serve(vec![Canned::status("/notifications", 401)]).await;
        assert_eq!(notifications(&client(), &base, &Secret::new("bad".into())).await.unwrap_err(), DataError::Unauthorized);
        let mut limited = Canned::status("/notifications", 403);
        limited.headers = vec![("x-ratelimit-remaining", "0".into()), ("retry-after", "120".into())];
        let (base, _) = serve(vec![limited]).await;
        assert_eq!(
            notifications(&client(), &base, &Secret::new("t".into())).await.unwrap_err(),
            DataError::RateLimited { retry_after_secs: 120 }
        );
    }

    #[tokio::test]
    async fn latest_run_anonymous_and_errors() {
        let body = r#"{"total_count":1,"workflow_runs":[{"name":"CI","head_branch":"main","event":"push","status":"completed","conclusion":"failure","run_number":812,"updated_at":"2026-12-01T10:00:00Z"}]}"#;
        let (base, seen) = serve(vec![Canned::json("/repos/acme/app/actions/runs", body)]).await;
        let r = latest_run(&client(), &base, &serde_json::json!({"repo": "acme/app", "branch": "main"}), None).await.unwrap();
        assert_eq!((r.workflow.as_str(), r.conclusion.as_deref(), r.run_number), ("CI", Some("failure"), 812));
        assert!(!seen.lock().unwrap()[0].to_lowercase().contains("authorization"), "anonymous");
        assert!(seen.lock().unwrap()[0].contains("branch=main"));

        let (base, _) = serve(vec![Canned::status("/repos/", 404)]).await;
        let e = latest_run(&client(), &base, &serde_json::json!({"repo": "acme/secret"}), None).await.unwrap_err();
        assert_eq!(e, DataError::NotConfigured("Repository not found (private? add a GitHub token)".into()));
        let e = latest_run(&client(), &base, &serde_json::json!({"repo": "nope"}), None).await.unwrap_err();
        assert!(matches!(e, DataError::NotConfigured(_)));
    }
}
