//! Provider registry and dispatch.

pub mod ai;
pub mod currency;
pub mod git;
pub mod github;
pub mod uptime;
pub mod weather;

use novabar_core::{DataError, DataResult};

use crate::{Http, Secret};

/// Whether a provider cannot work at all without its credential.
/// (`github_actions` works anonymously for public repositories.)
pub fn requires_secret(provider: &str) -> bool {
    matches!(provider, "github" | "anthropic_usage" | "openai_costs" | "deepseek_balance")
}

/// Fetch data for `provider`. `secret` is the resolved credential, if any.
pub async fn fetch(http: &Http, provider: &str, params: &serde_json::Value, secret: Option<&Secret>) -> DataResult {
    match provider {
        "weather" => to_json(weather::fetch(http, weather::BASE, weather::GEO_BASE, params).await),
        "currency" => to_json(currency::fetch(http, currency::BASE, params).await),
        "github" => to_json(github::notifications(http, github::BASE, need(secret, provider)?).await),
        "github_actions" => to_json(github::latest_run(http, github::BASE, params, secret).await),
        "uptime" => to_json(uptime::check(params).await),
        "git_status" => to_json(git::status(params).await),
        "anthropic_usage" => to_json(ai::anthropic(http, ai::ANTHROPIC_BASE, need(secret, provider)?, chrono::Utc::now()).await),
        "openai_costs" => to_json(ai::openai(http, ai::OPENAI_BASE, need(secret, provider)?, chrono::Utc::now()).await),
        "deepseek_balance" => to_json(ai::deepseek(http, ai::DEEPSEEK_BASE, need(secret, provider)?).await),
        other => Err(DataError::Invalid(format!("unknown provider `{other}`"))),
    }
}

fn to_json<T: serde::Serialize>(r: Result<T, DataError>) -> DataResult {
    r.and_then(|v| serde_json::to_value(v).map_err(|e| DataError::Invalid(e.to_string())))
}

fn need<'a>(secret: Option<&'a Secret>, provider: &str) -> Result<&'a Secret, DataError> {
    secret.ok_or_else(|| DataError::MissingSecret(provider.to_owned()))
}

/// Read a string parameter.
pub(crate) fn param<'a>(params: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    params.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty())
}
