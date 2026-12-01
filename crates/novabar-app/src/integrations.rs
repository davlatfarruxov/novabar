//! Integration scheduler: fetches widget data requests on the runtime's
//! async executor with per-request backoff and rate-limit handling.
//!
//! * A changed request (new city, repo, URL list) is fetched immediately;
//!   results of superseded requests are discarded via a generation counter.
//! * Success → next fetch after the widget's interval.
//! * Transient failure → exponential backoff from 30 s, capped at the interval.
//! * Rate limited → wait at least what the service asked (min 60 s).
//! * Missing/rejected credential or bad config → no retries until the
//!   configuration or the credential changes.
//! * While the dock is hidden no new fetches start.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use novabar_core::{DataError, DataRequest, DataResult};
use novabar_integrations::{providers, Http, Secret};
use tokio::sync::mpsc;

const BACKOFF_BASE: Duration = Duration::from_secs(30);
const PARKED: Duration = Duration::from_secs(24 * 3600);

pub struct Fetched {
    pub instance_id: String,
    generation: u64,
    pub result: DataResult,
}

struct Entry {
    req: DataRequest,
    next_due: Instant,
    failures: u32,
    in_flight: bool,
    generation: u64,
}

pub struct Scheduler {
    http: Result<Http, String>,
    entries: HashMap<String, Entry>,
    tx: mpsc::UnboundedSender<Fetched>,
    generation: u64,
    secrets: SecretStore,
}

/// Access to the OS credential store (injected so tests need no vault).
#[derive(Clone, Copy)]
pub struct SecretStore {
    pub get: fn(&str) -> Option<String>,
    pub set: fn(&str, &str) -> std::io::Result<()>,
}

impl Scheduler {
    pub fn new(tx: mpsc::UnboundedSender<Fetched>, secrets: SecretStore) -> Self {
        let http = Http::new();
        if let Err(e) = &http {
            tracing::error!(error = %e, "HTTP client unavailable; integrations disabled");
        }
        Self { http, entries: HashMap::new(), tx, generation: 0, secrets }
    }

    /// Reconcile with the widgets' current requests.
    pub fn sync(&mut self, requests: Vec<(String, DataRequest)>, now: Instant) {
        let mut keep = std::collections::HashSet::new();
        for (id, req) in requests {
            keep.insert(id.clone());
            let unchanged = self.entries.get(&id).is_some_and(|e| e.req == req);
            if !unchanged {
                self.generation += 1;
                self.entries.insert(
                    id,
                    Entry { req, next_due: now, failures: 0, in_flight: false, generation: self.generation },
                );
            }
        }
        self.entries.retain(|id, _| keep.contains(id));
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.entries.values().filter(|e| !e.in_flight).map(|e| e.next_due).min()
    }

    /// Start fetches that are due.
    pub fn start_due(&mut self, now: Instant) {
        for (id, e) in self.entries.iter_mut() {
            if e.in_flight || e.next_due > now {
                continue;
            }
            e.in_flight = true;
            let (id, req, generation, tx) = (id.clone(), e.req.clone(), e.generation, self.tx.clone());
            let http = self.http.clone();
            let secrets = self.secrets;
            tokio::spawn(async move {
                // Run the fetch in its own task so a panic in a provider still
                // produces a result; otherwise the entry would stay in flight forever.
                let fetch = tokio::spawn(async move {
                    match http {
                        Err(e) => Err(DataError::Unavailable(format!("TLS setup failed: {e}"))),
                        Ok(http) => fetch_one(&http, &req, secrets).await,
                    }
                });
                let result = fetch.await.unwrap_or_else(|e| {
                    tracing::error!(error = %e, "integration task failed");
                    Err(DataError::Unavailable("internal error".into()))
                });
                let _ = tx.send(Fetched { instance_id: id, generation, result });
            });
        }
    }

    /// Record a finished fetch. Returns the result to deliver, or `None` when
    /// it belongs to a request that has since changed or been removed.
    pub fn on_result(&mut self, f: Fetched, now: Instant) -> Option<(String, DataResult)> {
        let e = self.entries.get_mut(&f.instance_id)?;
        if e.generation != f.generation {
            return None;
        }
        e.in_flight = false;
        e.next_due = now + next_delay(&e.req, &f.result, &mut e.failures);
        if let Err(err) = &f.result {
            tracing::info!(instance = %f.instance_id, provider = e.req.provider, error = ?err, "integration fetch failed");
        }
        Some((f.instance_id, f.result))
    }

    /// A credential was saved or removed: refetch everything that uses it.
    pub fn secret_changed(&mut self, name: &str, now: Instant) {
        for e in self.entries.values_mut() {
            if e.req.secret == Some(name) {
                e.failures = 0;
                if !e.in_flight {
                    e.next_due = now;
                }
            }
        }
    }
}

fn next_delay(req: &DataRequest, result: &DataResult, failures: &mut u32) -> Duration {
    match result {
        Ok(_) => {
            *failures = 0;
            req.interval
        }
        Err(DataError::RateLimited { retry_after_secs }) => {
            *failures += 1;
            Duration::from_secs((*retry_after_secs).max(60))
        }
        Err(e) if e.is_transient() => {
            let delay = BACKOFF_BASE.saturating_mul(1u32 << (*failures).min(10));
            *failures += 1;
            delay.min(req.interval.max(BACKOFF_BASE))
        }
        // Needs the user to change something; secret_changed / sync wake it.
        Err(DataError::MissingSecret(_)) | Err(DataError::Unauthorized) => PARKED,
        Err(_) => req.interval.max(Duration::from_secs(30 * 60)),
    }
}

async fn fetch_one(http: &Http, req: &DataRequest, secrets: SecretStore) -> DataResult {
    let secret = match req.secret {
        Some(name) => {
            let name = name.to_owned();
            let get = secrets.get;
            tokio::task::spawn_blocking(move || get(&name).map(Secret::new)).await.ok().flatten()
        }
        None => None,
    };
    if secret.is_none() && providers::requires_secret(req.provider) {
        return Err(DataError::MissingSecret(req.secret.unwrap_or_default().to_owned()));
    }
    // OAuth providers: the stored secret is a grant; exchange it for an access token.
    let secret = match (providers::oauth_account(req.provider), secret) {
        (Some(spec), Some(grant)) => {
            let set = secrets.set;
            let persist = move |g: &Secret| set(spec.account, g.expose()).map_err(|e| e.to_string());
            Some(novabar_integrations::oauth::access_token(http, spec, spec.token_url, &grant, &persist).await?)
        }
        (_, s) => s,
    };
    providers::fetch(http, req.provider, &req.params, secret.as_ref()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_SECRETS: SecretStore = SecretStore { get: |_| None, set: |_, _| Ok(()) };

    fn req(provider: &'static str, secret: Option<&'static str>) -> DataRequest {
        DataRequest { provider, params: serde_json::json!({"x": 1}), interval: Duration::from_secs(600), secret }
    }

    #[test]
    fn backoff_policy() {
        let r = req("weather", None);
        let mut f = 0;
        assert_eq!(next_delay(&r, &Ok(serde_json::Value::Null), &mut f), Duration::from_secs(600));
        let off = Err(DataError::Unavailable("x".into()));
        assert_eq!(next_delay(&r, &off, &mut f), Duration::from_secs(30));
        assert_eq!(next_delay(&r, &off, &mut f), Duration::from_secs(60));
        assert_eq!(next_delay(&r, &off, &mut f), Duration::from_secs(120));
        for _ in 0..10 {
            next_delay(&r, &off, &mut f);
        }
        assert_eq!(next_delay(&r, &off, &mut f), Duration::from_secs(600), "capped at the interval");
        assert_eq!(next_delay(&r, &Err(DataError::RateLimited { retry_after_secs: 5 }), &mut f), Duration::from_secs(60));
        assert_eq!(next_delay(&r, &Err(DataError::Unauthorized), &mut f), PARKED);
        assert_eq!(next_delay(&r, &Ok(serde_json::Value::Null), &mut f), Duration::from_secs(600));
        assert_eq!(f, 0, "success resets backoff");
    }

    #[tokio::test]
    async fn missing_secret_short_circuits_without_network() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut s = Scheduler::new(tx, NO_SECRETS);
        let t0 = Instant::now();
        s.sync(vec![("gh#0".into(), req("github", Some("github_token")))], t0);
        assert_eq!(s.next_deadline(), Some(t0));
        s.start_due(t0);
        assert_eq!(s.next_deadline(), None, "in flight");
        let f = rx.recv().await.unwrap();
        let (id, result) = s.on_result(f, t0).unwrap();
        assert_eq!(id, "gh#0");
        assert_eq!(result, Err(DataError::MissingSecret("github_token".into())));
        assert_eq!(s.next_deadline(), Some(t0 + PARKED));
        s.secret_changed("github_token", t0);
        assert_eq!(s.next_deadline(), Some(t0), "saving the key wakes it");
    }

    #[tokio::test]
    async fn panicking_fetch_still_reports() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        // The secret lookup runs inside the fetch task; make it panic.
        let mut s = Scheduler::new(tx, SecretStore { get: |_| panic!("boom"), set: |_, _| Ok(()) });
        let t0 = Instant::now();
        s.sync(vec![("x#0".into(), req("github", Some("t")))], t0);
        s.start_due(t0);
        let f = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.unwrap().unwrap();
        let (_, result) = s.on_result(f, t0).unwrap();
        assert!(result.is_err(), "a crash inside a fetch becomes an error result");
        assert!(s.next_deadline().is_some(), "not stuck in flight");
    }

    #[tokio::test]
    async fn changed_requests_discard_stale_results() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut s = Scheduler::new(tx, NO_SECRETS);
        let t0 = Instant::now();
        s.sync(vec![("w#0".into(), req("github", Some("t")))], t0);
        s.start_due(t0);
        // User edits the config while the fetch is in flight.
        let mut changed = req("github", Some("t"));
        changed.params = serde_json::json!({"x": 2});
        s.sync(vec![("w#0".into(), changed)], t0);
        let stale = rx.recv().await.unwrap();
        assert!(s.on_result(stale, t0).is_none(), "result for the old params is dropped");
        // Removing the widget drops its entry.
        s.sync(vec![], t0);
        assert_eq!(s.next_deadline(), None);
    }
}
