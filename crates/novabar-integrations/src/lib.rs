//! External integrations (AI usage, GitHub, Spotify, weather, ...).
//!
//! Status: Phase 4. This crate currently provides the shared contract and the
//! input-validation rules every integration must use. No provider is
//! implemented yet, and NovaBar never shows placeholder data for one.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use url::Url;

/// Lifecycle state of an integration, surfaced to the user verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum IntegrationStatus {
    /// No credentials or configuration yet.
    NotConfigured,
    Connected,
    /// The provider rejected the credentials.
    Unauthorized,
    /// Transient failure; retried with backoff.
    Error { message: String },
    /// Provider has no documented API for this data (we will not scrape).
    NoOfficialApi,
}

/// Contract for an integration. Implementations run on the async runtime and
/// feed widgets; they must only call documented, official APIs over HTTPS.
pub trait Integration: Send + Sync {
    /// Stable provider id, e.g. `"github"`.
    fn provider(&self) -> &'static str;
    /// Minimum time between polls; respect provider rate limits.
    fn poll_interval(&self) -> Duration;
    fn status(&self) -> IntegrationStatus;
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EndpointError {
    #[error("invalid URL: {0}")]
    Parse(String),
    #[error("only https:// endpoints are allowed")]
    NotHttps,
    #[error("URLs with embedded credentials are not allowed")]
    EmbeddedCredentials,
    #[error("URL has no host")]
    MissingHost,
}

/// Validate a user-supplied endpoint (e.g. an uptime-monitor URL).
///
/// Enforces HTTPS, rejects `user:pass@` credentials in the URL (they would be
/// stored in plain text and leak into logs). `allow_loopback_http` permits
/// `http://localhost` / `127.0.0.1` / `[::1]` for local developer tooling.
pub fn validate_endpoint(raw: &str, allow_loopback_http: bool) -> Result<Url, EndpointError> {
    let url = Url::parse(raw.trim()).map_err(|e| EndpointError::Parse(e.to_string()))?;
    let host = url.host_str().ok_or(EndpointError::MissingHost)?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(EndpointError::EmbeddedCredentials);
    }
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    match url.scheme() {
        "https" => Ok(url),
        "http" if allow_loopback_http && loopback => Ok(url),
        _ => Err(EndpointError::NotHttps),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_rules() {
        assert!(validate_endpoint("https://api.github.com/user", false).is_ok());
        assert_eq!(validate_endpoint("http://example.com", false), Err(EndpointError::NotHttps));
        assert_eq!(validate_endpoint("ftp://example.com", true), Err(EndpointError::NotHttps));
        assert!(validate_endpoint("http://localhost:3000/health", true).is_ok());
        assert_eq!(validate_endpoint("http://localhost:3000", false), Err(EndpointError::NotHttps));
        assert!(validate_endpoint("http://[::1]:8080", true).is_ok());
        assert_eq!(
            validate_endpoint("https://user:pw@example.com", false),
            Err(EndpointError::EmbeddedCredentials)
        );
        assert!(matches!(validate_endpoint("not a url", false), Err(EndpointError::Parse(_))));
        assert_eq!(validate_endpoint("https://localhost.evil.com", false).unwrap().host_str(), Some("localhost.evil.com"));
        assert_eq!(validate_endpoint("http://localhost.evil.com", true), Err(EndpointError::NotHttps));
    }

    #[test]
    fn status_serializes_tagged() {
        let s = IntegrationStatus::Error { message: "timeout".into() };
        assert_eq!(serde_json::to_string(&s).unwrap(), r#"{"state":"error","message":"timeout"}"#);
        let back: IntegrationStatus = serde_json::from_str(r#"{"state":"not_configured"}"#).unwrap();
        assert_eq!(back, IntegrationStatus::NotConfigured);
    }
}
