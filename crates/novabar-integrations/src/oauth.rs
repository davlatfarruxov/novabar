//! OAuth 2.0 for desktop apps: authorization code + PKCE (RFC 7636) with a
//! loopback redirect (RFC 8252 §7.3).
//!
//! * The user registers their **own** OAuth client (Google Cloud Console /
//!   Spotify Developer Dashboard) and saves its client ID — NovaBar ships no
//!   keys. The redirect URI to register is [`redirect_uri`].
//! * The browser is opened on the provider's consent page; the provider
//!   redirects to `http://127.0.0.1:43117/callback`, which a one-shot listener
//!   bound to the loopback interface only answers. `state` is checked.
//! * Only the long-lived grant ([`StoredGrant`]: client id, client secret if
//!   the provider has one, refresh token) is persisted, in the OS credential
//!   store. Access tokens live in memory and are refreshed on demand; rotated
//!   refresh tokens are written back.
//! * Each account requests the narrowest read-only scopes its widget needs.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use novabar_core::DataError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

use crate::{Http, Secret};

/// Fixed loopback port (Spotify requires the exact redirect URI to be registered).
pub const REDIRECT_PORT: u16 = 43117;
const CALLBACK_PATH: &str = "/callback";
/// How long to wait for the user to finish signing in.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

pub fn redirect_uri(port: u16) -> String {
    format!("http://127.0.0.1:{port}{CALLBACK_PATH}")
}

/// One connectable account type.
#[derive(Debug)]
pub struct AccountSpec {
    /// Credential name the grant is stored under; also the widget's `DataRequest::secret`.
    pub account: &'static str,
    /// Shown to the user: "Google (Gmail)".
    pub label: &'static str,
    pub authorize_url: &'static str,
    pub token_url: &'static str,
    pub revoke_url: Option<&'static str>,
    pub scopes: &'static [&'static str],
    /// Credential holding the user's OAuth client ID.
    pub client_id_secret: &'static str,
    /// Credential holding the client secret, for providers whose desktop
    /// clients have one (Google). PKCE-only providers (Spotify) use `None`.
    pub client_secret_secret: Option<&'static str>,
    pub extra_params: &'static [(&'static str, &'static str)],
}

const GOOGLE_AUTH: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_REVOKE: &str = "https://oauth2.googleapis.com/revoke";
/// `access_type=offline` returns a refresh token; `prompt=consent` makes Google
/// return one again when the user reconnects.
const GOOGLE_EXTRA: &[(&str, &str)] = &[("access_type", "offline"), ("prompt", "consent")];

pub static GMAIL: AccountSpec = AccountSpec {
    account: "google_gmail_oauth",
    label: "Google (Gmail)",
    authorize_url: GOOGLE_AUTH,
    token_url: GOOGLE_TOKEN,
    revoke_url: Some(GOOGLE_REVOKE),
    // Labels and message headers only — never message bodies.
    scopes: &["https://www.googleapis.com/auth/gmail.metadata"],
    client_id_secret: "google_client_id",
    client_secret_secret: Some("google_client_secret"),
    extra_params: GOOGLE_EXTRA,
};

pub static GOOGLE_CALENDAR: AccountSpec = AccountSpec {
    account: "google_calendar_oauth",
    label: "Google (Calendar)",
    authorize_url: GOOGLE_AUTH,
    token_url: GOOGLE_TOKEN,
    revoke_url: Some(GOOGLE_REVOKE),
    scopes: &["https://www.googleapis.com/auth/calendar.events.readonly"],
    client_id_secret: "google_client_id",
    client_secret_secret: Some("google_client_secret"),
    extra_params: GOOGLE_EXTRA,
};

pub static SPOTIFY: AccountSpec = AccountSpec {
    account: "spotify_oauth",
    label: "Spotify",
    authorize_url: "https://accounts.spotify.com/authorize",
    token_url: "https://accounts.spotify.com/api/token",
    revoke_url: None,
    scopes: &["user-read-playback-state", "user-modify-playback-state"],
    client_id_secret: "spotify_client_id",
    client_secret_secret: None,
    extra_params: &[],
};

pub static ACCOUNTS: [&AccountSpec; 3] = [&GMAIL, &GOOGLE_CALENDAR, &SPOTIFY];

pub fn spec(account: &str) -> Option<&'static AccountSpec> {
    ACCOUNTS.iter().copied().find(|s| s.account == account)
}

/// What is persisted in the credential store for a connected account.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredGrant {
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    pub refresh_token: String,
}

impl std::fmt::Debug for StoredGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StoredGrant(***)")
    }
}

impl StoredGrant {
    pub fn to_secret(&self) -> Secret {
        Secret::new(serde_json::to_string(self).expect("grant serializes"))
    }

    pub fn parse(secret: &Secret) -> Result<Self, DataError> {
        serde_json::from_str(secret.expose()).map_err(|_| DataError::Unauthorized)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConnectError {
    #[error("add your {0} in Customize first")]
    MissingClient(&'static str),
    #[error("port {0} is in use — close the other sign-in or app using it")]
    PortInUse(u16),
    #[error("could not open the browser: {0}")]
    Browser(String),
    #[error("sign-in was cancelled")]
    Denied,
    #[error("sign-in timed out")]
    TimedOut,
    #[error("{0}")]
    Token(String),
}

// ---------------------------------------------------------------- PKCE ----

pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

fn random_b64(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("OS random source available");
    URL_SAFE_NO_PAD.encode(buf)
}

pub fn pkce() -> Pkce {
    // 32 bytes → 43 characters, the minimum RFC 7636 verifier length.
    let verifier = random_b64(32);
    Pkce { challenge: challenge_for(&verifier), verifier }
}

pub fn challenge_for(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub fn authorize_url(spec: &AccountSpec, base: &str, client_id: &str, redirect: &str, challenge: &str, state: &str) -> Url {
    let mut url = Url::parse(base).expect("static authorize URL");
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("client_id", client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", redirect)
            .append_pair("scope", &spec.scopes.join(" "))
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", state);
        for (k, v) in spec.extra_params {
            q.append_pair(k, v);
        }
    }
    url
}

// ------------------------------------------------------------ callback ----

/// Bind the loopback listener (127.0.0.1 only — never reachable from the network).
pub async fn bind_loopback(port: u16) -> Result<(TcpListener, String), ConnectError> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await.map_err(|_| ConnectError::PortInUse(port))?;
    let port = listener.local_addr().map_err(|_| ConnectError::PortInUse(port))?.port();
    Ok((listener, redirect_uri(port)))
}

const PAGE_DONE: &str = "Sign-in received. NovaBar is finishing the connection — you can close this tab.";
const PAGE_DENIED: &str = "Sign-in was cancelled. You can close this tab.";

async fn respond(sock: &mut tokio::net::TcpStream, status: &str, text: &str) {
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>NovaBar</title>\
         <body style=\"font:16px system-ui;margin:3em;color:#222\"><h2>NovaBar</h2><p>{text}</p>"
    );
    let resp = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\n\
         cache-control: no-store\r\nreferrer-policy: no-referrer\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = sock.write_all(resp.as_bytes()).await;
    let _ = sock.shutdown().await;
}

/// Read one request head (≤ 8 KiB, ≤ 10 s) and return its request target.
async fn read_target(sock: &mut tokio::net::TcpStream) -> Option<String> {
    let mut buf = vec![0u8; 8192];
    let mut n = 0;
    let read = async {
        loop {
            let r = sock.read(&mut buf[n..]).await.ok()?;
            if r == 0 {
                return None;
            }
            n += r;
            if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
            if n == buf.len() {
                return None;
            }
        }
        let head = std::str::from_utf8(&buf[..n]).ok()?;
        let mut parts = head.lines().next()?.split_whitespace();
        (parts.next()? == "GET").then_some(())?;
        parts.next().map(str::to_owned)
    };
    tokio::time::timeout(Duration::from_secs(10), read).await.ok().flatten()
}

/// Wait for the provider's redirect and return the authorization code.
/// Requests to other paths (e.g. `/favicon.ico`) and redirects with a wrong
/// `state` (another site trying to inject a code) are answered and ignored.
pub async fn wait_for_code(listener: &TcpListener, state: &str, timeout: Duration) -> Result<String, ConnectError> {
    let wait = async {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { continue };
            let Some(target) = read_target(&mut sock).await else { continue };
            let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else { continue };
            if url.path() != CALLBACK_PATH {
                respond(&mut sock, "404 Not Found", "Not found.").await;
                continue;
            }
            let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
            if q.get("state").map(String::as_str) != Some(state) {
                respond(&mut sock, "400 Bad Request", "This sign-in link is not valid.").await;
                continue;
            }
            if q.contains_key("error") {
                respond(&mut sock, "200 OK", PAGE_DENIED).await;
                return Err(ConnectError::Denied);
            }
            match q.get("code").filter(|c| !c.is_empty() && c.len() <= 2048) {
                Some(code) => {
                    respond(&mut sock, "200 OK", PAGE_DONE).await;
                    return Ok(code.clone());
                }
                None => respond(&mut sock, "400 Bad Request", "The reply had no authorization code.").await,
            }
        }
    };
    tokio::time::timeout(timeout, wait).await.map_err(|_| ConnectError::TimedOut)?
}

// -------------------------------------------------------------- tokens ----

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    refresh_token: Option<String>,
}

fn token_error(status: u16, body: &serde_json::Value) -> DataError {
    let code = body.get("error").and_then(|e| e.as_str()).unwrap_or("");
    match (status, code) {
        // Refresh token revoked/expired or the client was deleted: reconnect.
        (_, "invalid_grant" | "invalid_client" | "unauthorized_client") | (401 | 403, _) => DataError::Unauthorized,
        _ => DataError::Invalid(format!("token endpoint answered HTTP {status}")),
    }
}

async fn token_request(http: &Http, token_url: &str, form: &[(&str, &str)]) -> Result<TokenResponse, DataError> {
    let url = Url::parse(token_url).map_err(|e| DataError::Invalid(e.to_string()))?;
    let (status, body) = http.post_form(url, form).await?;
    if !(200..300).contains(&status) {
        return Err(token_error(status, &body));
    }
    serde_json::from_value(body).map_err(|e| DataError::Invalid(format!("token reply: {e}")))
}

/// Exchange the authorization code. Fails if the provider returned no refresh token.
#[allow(clippy::too_many_arguments)]
pub async fn exchange_code(
    http: &Http,
    spec: &AccountSpec,
    token_url: &str,
    client_id: &str,
    client_secret: Option<&str>,
    code: &str,
    verifier: &str,
    redirect: &str,
) -> Result<StoredGrant, ConnectError> {
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect),
        ("client_id", client_id),
        ("code_verifier", verifier),
    ];
    if let Some(s) = client_secret {
        form.push(("client_secret", s));
    }
    let resp = token_request(http, token_url, &form).await.map_err(|e| ConnectError::Token(match e {
        DataError::Unauthorized => "the client ID or secret was rejected".into(),
        other => other.summary(),
    }))?;
    let refresh_token = resp
        .refresh_token
        .ok_or_else(|| ConnectError::Token(format!("{} returned no refresh token", spec.label)))?;
    let grant = StoredGrant { client_id: client_id.to_owned(), client_secret: client_secret.map(str::to_owned), refresh_token };
    cache_insert(spec.account, &grant, None, resp.access_token, resp.expires_in);
    Ok(grant)
}

struct Cached {
    refresh_token: String,
    /// The refresh token this one replaced (a fetch that read the vault before
    /// the rotation was written still presents the old one).
    rotated_from: Option<String>,
    access_token: Secret,
    expires: Instant,
}

static CACHE: Mutex<Option<HashMap<&'static str, Cached>>> = Mutex::new(None);
/// Serialises refreshes so two widgets on one account never race a rotation.
static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn cache_insert(account: &'static str, grant: &StoredGrant, rotated_from: Option<String>, token: String, expires_in: Option<u64>) {
    // Treat tokens as expiring a minute early; default to 30 min if unspecified.
    let life = expires_in.unwrap_or(1800).saturating_sub(60).max(30);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.get_or_insert_with(HashMap::new).insert(
        account,
        Cached {
            refresh_token: grant.refresh_token.clone(),
            rotated_from,
            access_token: Secret::new(token),
            expires: Instant::now() + Duration::from_secs(life),
        },
    );
}

fn cache_get(account: &str, refresh_token: &str) -> Option<Secret> {
    let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let c = cache.as_ref()?.get(account)?;
    let same = c.refresh_token == refresh_token || c.rotated_from.as_deref() == Some(refresh_token);
    (same && c.expires > Instant::now()).then(|| c.access_token.clone())
}

/// Drop the in-memory access token (on disconnect).
pub fn forget(account: &str) {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(map) = cache.as_mut() {
        map.remove(account);
    }
}

/// A valid access token for `spec`'s account, refreshing if needed.
/// `persist` is called with the new grant when the provider rotates the
/// refresh token.
pub async fn access_token(
    http: &Http,
    spec: &'static AccountSpec,
    token_url: &str,
    stored: &Secret,
    persist: &(dyn Fn(&Secret) -> Result<(), String> + Sync),
) -> Result<Secret, DataError> {
    let mut grant = StoredGrant::parse(stored)?;
    if let Some(t) = cache_get(spec.account, &grant.refresh_token) {
        return Ok(t);
    }
    let _guard = REFRESH.lock().await;
    if let Some(t) = cache_get(spec.account, &grant.refresh_token) {
        return Ok(t);
    }
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", grant.refresh_token.as_str()),
        ("client_id", grant.client_id.as_str()),
    ];
    if let Some(s) = grant.client_secret.as_deref() {
        form.push(("client_secret", s));
    }
    let resp = token_request(http, token_url, &form).await?;
    let mut rotated_from = None;
    if let Some(new) = resp.refresh_token.filter(|t| *t != grant.refresh_token) {
        rotated_from = Some(std::mem::replace(&mut grant.refresh_token, new));
        if let Err(e) = persist(&grant.to_secret()) {
            tracing::warn!(account = spec.account, error = %e, "could not store rotated refresh token");
        }
    }
    let token = Secret::new(resp.access_token.clone());
    cache_insert(spec.account, &grant, rotated_from, resp.access_token, resp.expires_in);
    Ok(token)
}

/// Best-effort revocation at the provider (Google). Spotify has no revoke
/// endpoint; users remove access at spotify.com/account/apps.
pub async fn revoke(http: &Http, revoke_url: &str, grant: &StoredGrant) -> Result<(), DataError> {
    let url = Url::parse(revoke_url).map_err(|e| DataError::Invalid(e.to_string()))?;
    let (status, body) = http.post_form(url, &[("token", grant.refresh_token.as_str())]).await?;
    if (200..300).contains(&status) || status == 400 {
        // 400 = token already invalid, which is what we wanted.
        Ok(())
    } else {
        Err(token_error(status, &body))
    }
}

/// Run the whole sign-in: listen, open the consent page, wait, exchange.
/// `open` opens a URL in the user's browser.
#[allow(clippy::too_many_arguments)]
pub async fn connect(
    http: &Http,
    spec: &'static AccountSpec,
    authorize_base: &str,
    token_url: &str,
    client_id: &str,
    client_secret: Option<&str>,
    port: u16,
    timeout: Duration,
    open: impl FnOnce(&Url) -> Result<(), String>,
) -> Result<StoredGrant, ConnectError> {
    let (listener, redirect) = bind_loopback(port).await?;
    let pkce = pkce();
    let state = random_b64(16);
    let url = authorize_url(spec, authorize_base, client_id, &redirect, &pkce.challenge, &state);
    open(&url).map_err(ConnectError::Browser)?;
    let code = wait_for_code(&listener, &state, timeout).await?;
    drop(listener);
    exchange_code(http, spec, token_url, client_id, client_secret, &code, &pkce.verifier, &redirect).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{self, Canned};

    #[test]
    fn pkce_matches_rfc7636_example() {
        // RFC 7636 Appendix B.
        assert_eq!(
            challenge_for("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let p = pkce();
        assert_eq!(p.verifier.len(), 43);
        assert_ne!(pkce().verifier, p.verifier);
    }

    #[test]
    fn authorize_url_carries_pkce_scope_and_extras() {
        let u = authorize_url(&GMAIL, GMAIL.authorize_url, "cid.apps", &redirect_uri(43117), "chal", "st8");
        let q: HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(u.host_str(), Some("accounts.google.com"));
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:43117/callback");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["scope"], "https://www.googleapis.com/auth/gmail.metadata");
        assert_eq!(q["access_type"], "offline");
        assert_eq!(q["state"], "st8");
        let s = authorize_url(&SPOTIFY, SPOTIFY.authorize_url, "c", "r", "x", "y");
        assert!(s.query_pairs().all(|(k, _)| k != "access_type"));
        assert!(spec("spotify_oauth").is_some() && spec("nope").is_none());
        for s in ACCOUNTS {
            assert!(crate::valid_secret_name(s.account) && crate::valid_secret_name(s.client_id_secret));
            assert!(s.authorize_url.starts_with("https://") && s.token_url.starts_with("https://"));
        }
    }

    #[test]
    fn grant_debug_is_redacted() {
        let g = StoredGrant { client_id: "c".into(), client_secret: Some("s".into()), refresh_token: "r".into() };
        assert_eq!(format!("{g:?}"), "StoredGrant(***)");
        assert_eq!(StoredGrant::parse(&g.to_secret()).unwrap(), g);
        assert_eq!(StoredGrant::parse(&Secret::new("garbage".into())), Err(DataError::Unauthorized));
    }

    async fn browser_get(url: &str) -> String {
        let u = Url::parse(url).unwrap();
        let mut s = tokio::net::TcpStream::connect((u.host_str().unwrap(), u.port().unwrap())).await.unwrap();
        let target = match u.query() {
            Some(q) => format!("{}?{q}", u.path()),
            None => u.path().to_owned(),
        };
        s.write_all(format!("GET {target} HTTP/1.1\r\nhost: x\r\n\r\n").as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    #[tokio::test]
    async fn callback_ignores_wrong_state_and_other_paths() {
        let (listener, redirect) = bind_loopback(0).await.unwrap();
        let waiter = tokio::spawn(async move { wait_for_code(&listener, "good", Duration::from_secs(5)).await });
        assert!(browser_get(&redirect.replace("/callback", "/favicon.ico")).await.starts_with("HTTP/1.1 404"));
        assert!(browser_get(&format!("{redirect}?code=evil&state=bad")).await.starts_with("HTTP/1.1 400"));
        let page = browser_get(&format!("{redirect}?code=c0de&state=good")).await;
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("Sign-in received"));
        assert_eq!(waiter.await.unwrap(), Ok("c0de".into()));
    }

    #[tokio::test]
    async fn callback_denied_and_timeout() {
        let (listener, redirect) = bind_loopback(0).await.unwrap();
        let waiter = tokio::spawn(async move { wait_for_code(&listener, "s", Duration::from_secs(5)).await });
        browser_get(&format!("{redirect}?error=access_denied&state=s")).await;
        assert_eq!(waiter.await.unwrap(), Err(ConnectError::Denied));
        let (listener, _) = bind_loopback(0).await.unwrap();
        assert_eq!(wait_for_code(&listener, "s", Duration::from_millis(50)).await, Err(ConnectError::TimedOut));
    }

    #[tokio::test]
    async fn full_connect_flow_against_mock_provider() {
        let (base, seen) = testserver::serve(vec![Canned::json(
            "/token",
            r#"{"access_token":"at-1","expires_in":3600,"refresh_token":"rt-1","token_type":"Bearer"}"#,
        )])
        .await;
        let http = testserver::client();
        let token_url = format!("{base}/token");
        // The "browser": follow the consent URL straight to the redirect with a code.
        let opened = std::sync::Arc::new(Mutex::new(None::<Url>));
        let o2 = opened.clone();
        let grant = connect(&http, &GOOGLE_CALENDAR, GOOGLE_AUTH, &token_url, "cid", Some("csec"), 0, Duration::from_secs(5), move |u| {
            *o2.lock().unwrap() = Some(u.clone());
            let q: HashMap<_, _> = u.query_pairs().into_owned().collect();
            let back = format!("{}?code=the-code&state={}", q["redirect_uri"], q["state"]);
            tokio::spawn(async move { browser_get(&back).await });
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(grant.refresh_token, "rt-1");
        assert_eq!(grant.client_secret.as_deref(), Some("csec"));
        let req = seen.lock().unwrap().join("\n");
        assert!(req.starts_with("POST /token"), "{req}");
        // The access token from the exchange is cached, so no refresh is needed.
        let t = access_token(&http, &GOOGLE_CALENDAR, &token_url, &grant.to_secret(), &|_| panic!("no rotation"))
            .await
            .unwrap();
        assert_eq!(t.expose(), "at-1");
        assert_eq!(seen.lock().unwrap().len(), 1);
        forget(GOOGLE_CALENDAR.account);
    }

    #[tokio::test]
    async fn refresh_rotation_and_revoked_grant() {
        let (base, _) = testserver::serve(vec![
            Canned::json("/rotating", r#"{"access_token":"at-2","expires_in":3600,"refresh_token":"rt-NEW"}"#),
            Canned { path_prefix: "/revoked", status: 400, headers: vec![], body: r#"{"error":"invalid_grant"}"#.into() },
        ])
        .await;
        let http = testserver::client();
        let old = StoredGrant { client_id: "c".into(), client_secret: None, refresh_token: "rt-OLD".into() };
        let saved = std::sync::Arc::new(Mutex::new(None::<String>));
        let s2 = saved.clone();
        let persist = move |s: &Secret| {
            *s2.lock().unwrap() = Some(s.expose().to_owned());
            Ok(())
        };
        let t = access_token(&http, &SPOTIFY, &format!("{base}/rotating"), &old.to_secret(), &persist).await.unwrap();
        assert_eq!(t.expose(), "at-2");
        let stored: StoredGrant = serde_json::from_str(saved.lock().unwrap().as_deref().unwrap()).unwrap();
        assert_eq!(stored.refresh_token, "rt-NEW");
        // A fetch still holding the pre-rotation grant reuses the cached token.
        let again = access_token(&http, &SPOTIFY, "http://127.0.0.1:1/unused", &old.to_secret(), &persist).await.unwrap();
        assert_eq!(again.expose(), "at-2");
        forget(SPOTIFY.account);
        let r = access_token(&http, &SPOTIFY, &format!("{base}/revoked"), &old.to_secret(), &persist).await;
        assert_eq!(r.unwrap_err(), DataError::Unauthorized);
    }

    #[tokio::test]
    async fn revoke_treats_already_invalid_as_done() {
        let (base, seen) = testserver::serve(vec![
            Canned::json("/ok", "{}"),
            Canned { path_prefix: "/gone", status: 400, headers: vec![], body: r#"{"error":"invalid_token"}"#.into() },
            Canned::status("/down", 503),
        ])
        .await;
        let http = testserver::client();
        let g = StoredGrant { client_id: "c".into(), client_secret: None, refresh_token: "rt".into() };
        assert_eq!(revoke(&http, &format!("{base}/ok"), &g).await, Ok(()));
        assert!(seen.lock().unwrap()[0].starts_with("POST /ok"));
        assert_eq!(revoke(&http, &format!("{base}/gone"), &g).await, Ok(()));
        assert!(revoke(&http, &format!("{base}/down"), &g).await.is_err());
    }
}
