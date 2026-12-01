//! Shared HTTP client: HTTPS-only by default, strict timeouts, response size
//! cap, and a single mapping from HTTP status to [`DataError`].

use std::sync::Once;
use std::time::Duration;

use novabar_core::DataError;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, RETRY_AFTER};
use reqwest::{Response, StatusCode};
use url::Url;

/// Responses larger than this are rejected (a widget never needs more).
const MAX_BODY: usize = 2 * 1024 * 1024;
const USER_AGENT: &str = concat!("NovaBar/", env!("CARGO_PKG_VERSION"), " (desktop widgets)");

static CRYPTO: Once = Once::new();

#[derive(Clone)]
pub struct Http {
    client: reqwest::Client,
}

impl Http {
    /// Client for third-party APIs: HTTPS only.
    pub fn new() -> Result<Self, String> {
        Self::build(true, Duration::from_secs(15))
    }

    /// Client for uptime checks, which may target `http://localhost`. Callers
    /// must validate every URL with [`crate::validate_endpoint`] first.
    pub fn for_monitoring(timeout: Duration) -> Result<Self, String> {
        Self::build(false, timeout)
    }

    fn build(https_only: bool, timeout: Duration) -> Result<Self, String> {
        CRYPTO.call_once(|| {
            // Ignore the error: another component may already have installed one.
            let _ = rustls::crypto::ring::default_provider().install_default();
        });
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .https_only(https_only)
            .timeout(timeout)
            .connect_timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::limited(3))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client })
    }

    /// The underlying client (for streaming downloads).
    pub fn inner(&self) -> &reqwest::Client {
        &self.client
    }

    /// GET a JSON document with the given headers.
    pub(crate) async fn get_json(&self, url: Url, headers: &[(&str, &str)]) -> Result<serde_json::Value, DataError> {
        let resp = self.client.get(url).headers(Self::header_map(headers)?).send().await.map_err(transport_error)?;
        let resp = check_status(resp)?;
        let bytes = read_capped(resp).await?;
        serde_json::from_slice(&bytes).map_err(|e| DataError::Invalid(format!("not JSON ({e})")))
    }
}

/// Body of a response that may legitimately be empty (204, or a command
/// endpoint that answers with no content).
pub(crate) enum Body {
    Empty,
    Json(serde_json::Value),
}

impl Http {
    fn header_map(headers: &[(&str, &str)]) -> Result<HeaderMap, DataError> {
        let mut map = HeaderMap::new();
        for (k, v) in headers {
            let name = HeaderName::from_bytes(k.as_bytes()).map_err(|e| DataError::Invalid(e.to_string()))?;
            let mut value =
                HeaderValue::from_str(v).map_err(|_| DataError::NotConfigured("Key contains invalid characters".into()))?;
            if k.eq_ignore_ascii_case("authorization") || k.to_ascii_lowercase().contains("key") {
                value.set_sensitive(true);
            }
            map.insert(name, value);
        }
        Ok(map)
    }

    /// Send `method` with optional headers; an empty/204 body is not an error.
    pub(crate) async fn send(
        &self,
        method: reqwest::Method,
        url: Url,
        headers: &[(&str, &str)],
    ) -> Result<Body, DataError> {
        let resp = self
            .client
            .request(method, url)
            .headers(Self::header_map(headers)?)
            .header(reqwest::header::CONTENT_LENGTH, "0")
            .send()
            .await
            .map_err(transport_error)?;
        let resp = check_status(resp)?;
        let bytes = read_capped(resp).await?;
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(Body::Empty);
        }
        serde_json::from_slice(&bytes).map(Body::Json).map_err(|e| DataError::Invalid(format!("not JSON ({e})")))
    }

    /// POST an `application/x-www-form-urlencoded` body (OAuth token
    /// endpoints). Returns the status and the parsed JSON body even for 4xx,
    /// because OAuth errors are reported in the body.
    pub(crate) async fn post_form(&self, url: Url, form: &[(&str, &str)]) -> Result<(u16, serde_json::Value), DataError> {
        let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
        let resp = self
            .client
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(reqwest::header::ACCEPT, "application/json")
            .body(body)
            .send()
            .await
            .map_err(transport_error)?;
        let status = resp.status().as_u16();
        if status == 429 || status >= 500 {
            return Err(check_status(resp).err().unwrap_or(DataError::Unavailable("server error".into())));
        }
        let bytes = read_capped(resp).await?;
        let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        Ok((status, json))
    }
}

/// Describe a transport error without echoing the URL (which may contain
/// query parameters) or headers.
pub fn transport_error(e: reqwest::Error) -> DataError {
    let what = if e.is_timeout() {
        "timed out"
    } else if e.is_connect() {
        "can't connect"
    } else if e.is_redirect() {
        "too many redirects"
    } else {
        "request failed"
    };
    DataError::Unavailable(what.into())
}

/// Map an HTTP status to a [`DataError`], or pass the response through.
pub fn check_status(resp: Response) -> Result<Response, DataError> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let retry_after = resp
        .headers()
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    // GitHub signals rate limiting with 403 + x-ratelimit-remaining: 0.
    let gh_exhausted = resp.headers().get("x-ratelimit-remaining").is_some_and(|v| v == "0");
    Err(match status {
        StatusCode::TOO_MANY_REQUESTS => DataError::RateLimited { retry_after_secs: retry_after.unwrap_or(60) },
        StatusCode::FORBIDDEN if gh_exhausted => {
            let reset_in = resp
                .headers()
                .get("x-ratelimit-reset")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<i64>().ok())
                .map(|reset| (reset - chrono::Utc::now().timestamp()).max(60) as u64);
            DataError::RateLimited { retry_after_secs: retry_after.or(reset_in).unwrap_or(300) }
        }
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => DataError::Unauthorized,
        StatusCode::NOT_FOUND => DataError::NotConfigured("Not found — check the settings".into()),
        s if s.is_server_error() => DataError::Unavailable(format!("server error {}", s.as_u16())),
        s => DataError::Invalid(format!("HTTP {}", s.as_u16())),
    })
}

pub(crate) async fn read_capped(mut resp: Response) -> Result<Vec<u8>, DataError> {
    if resp.content_length().is_some_and(|n| n as usize > MAX_BODY) {
        return Err(DataError::Invalid("response too large".into()));
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(transport_error)? {
        if out.len() + chunk.len() > MAX_BODY {
            return Err(DataError::Invalid("response too large".into()));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}
