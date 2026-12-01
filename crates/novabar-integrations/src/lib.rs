//! External data providers.
//!
//! Every provider calls an official, documented API over HTTPS (or a local
//! tool such as `git`). Providers return plain JSON whose shape is defined by
//! the `*Data` structs in each module; widgets deserialize those structs.
//! Nothing here invents data: failures become a [`DataError`] that the widget
//! shows verbatim.

mod http;
pub mod oauth;
pub mod providers;
mod secret;
/// In-process HTTP server for tests (also used by other crates' tests).
#[cfg(any(test, feature = "test-support"))]
pub mod testserver;

pub use http::{check_status, transport_error, Http};
pub use novabar_core::{DataError, DataResult};
pub use providers::fetch;
pub use secret::{valid_secret_name, validate_secret_value, Secret};

use url::Url;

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
        assert_eq!(validate_endpoint("http://localhost.evil.com", true), Err(EndpointError::NotHttps));
    }
}
