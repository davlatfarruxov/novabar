//! Contract between widgets and external data providers.
//!
//! A widget never performs I/O. It *describes* the data it wants with a
//! [`DataRequest`]; the application's scheduler fetches it (async, with
//! backoff and rate-limit handling) and hands the result back through
//! [`crate::Widget::on_data`]. Secrets are referenced by *name* only; the
//! value is resolved from the OS credential store at fetch time and never
//! enters widget config, the database or logs.

use std::time::Duration;

/// What a widget instance wants fetched.
#[derive(Debug, Clone, PartialEq)]
pub struct DataRequest {
    /// Provider id understood by `novabar-integrations`, e.g. `"weather"`.
    pub provider: &'static str,
    /// Provider parameters (validated again by the provider).
    pub params: serde_json::Value,
    /// Refresh cadence after a success.
    pub interval: Duration,
    /// Name of a credential the provider needs, e.g. `"github_token"`.
    pub secret: Option<&'static str>,
}

/// Why data could not be fetched. Every variant is shown to the user as-is;
/// widgets never substitute placeholder values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataError {
    /// A required setting is missing or invalid (message says which).
    NotConfigured(String),
    /// The named credential has not been saved yet.
    MissingSecret(String),
    /// The service rejected the credential (401/403).
    Unauthorized,
    /// Too many requests; the scheduler waits at least this long.
    RateLimited { retry_after_secs: u64 },
    /// Network failure, timeout or server error; retried with backoff.
    Unavailable(String),
    /// The service answered with something we could not understand.
    Invalid(String),
}

impl DataError {
    /// Short human text for a card's detail line.
    pub fn summary(&self) -> String {
        match self {
            DataError::NotConfigured(m) => crate::i18n::tr_str(m).to_owned(),
            DataError::MissingSecret(_) => crate::t!("Add your key in Customize").into(),
            DataError::Unauthorized => crate::t!("Key rejected — check it in Customize").into(),
            DataError::RateLimited { .. } => crate::t!("Rate limited — retrying later").into(),
            DataError::Unavailable(m) => crate::t!("Offline: {}", crate::i18n::tr_str(m)),
            DataError::Invalid(m) => crate::t!("Unexpected reply: {}", m),
        }
    }

    /// Whether retrying without a configuration change can help.
    pub fn is_transient(&self) -> bool {
        matches!(self, DataError::Unavailable(_) | DataError::RateLimited { .. } | DataError::Invalid(_))
    }
}

pub type DataResult = Result<serde_json::Value, DataError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_and_transience() {
        assert!(DataError::Unavailable("timeout".into()).is_transient());
        assert!(!DataError::Unauthorized.is_transient());
        assert!(!DataError::MissingSecret("x".into()).is_transient());
        assert_eq!(DataError::Unavailable("timeout".into()).summary(), "Offline: timeout");
    }
}
