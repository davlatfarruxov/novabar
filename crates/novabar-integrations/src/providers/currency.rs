//! Exchange rates via Frankfurter (European Central Bank reference rates,
//! no key). Rates update once per working day around 16:00 CET.

use novabar_core::DataError;
use serde::{Deserialize, Serialize};
use url::Url;

use super::param;
use crate::Http;

pub const BASE: &str = "https://api.frankfurter.dev";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurrencyData {
    pub base: String,
    pub quote: String,
    pub rate: f64,
    /// ECB reference date, e.g. "2026-11-30".
    pub date: String,
}

pub fn valid_code(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())
}

#[derive(Deserialize)]
struct Latest {
    date: String,
    rates: std::collections::HashMap<String, f64>,
}

pub async fn fetch(http: &Http, base_url: &str, params: &serde_json::Value) -> Result<CurrencyData, DataError> {
    let base = param(params, "base").unwrap_or("USD").to_ascii_uppercase();
    let quote = param(params, "quote").unwrap_or("EUR").to_ascii_uppercase();
    if !valid_code(&base) || !valid_code(&quote) {
        return Err(DataError::NotConfigured("Use 3-letter currency codes, e.g. USD".into()));
    }
    if base == quote {
        return Err(DataError::NotConfigured("Pick two different currencies".into()));
    }
    let mut url = Url::parse(base_url).map_err(|e| DataError::Invalid(e.to_string()))?.join("/v1/latest").unwrap();
    url.query_pairs_mut().append_pair("base", &base).append_pair("symbols", &quote);
    let latest: Latest = serde_json::from_value(http.get_json(url, &[]).await?).map_err(|e| DataError::Invalid(e.to_string()))?;
    let rate = *latest
        .rates
        .get(&quote)
        .ok_or_else(|| DataError::NotConfigured(format!("{quote} is not an ECB reference currency")))?;
    if !rate.is_finite() || rate <= 0.0 {
        return Err(DataError::Invalid("non-positive rate".into()));
    }
    Ok(CurrencyData { base, quote, rate, date: latest.date })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{client, serve, Canned};

    #[tokio::test]
    async fn fetches_rate() {
        let (base, seen) =
            serve(vec![Canned::json("/v1/latest", r#"{"amount":1.0,"base":"USD","date":"2026-11-30","rates":{"EUR":0.91794}}"#)]).await;
        let c = fetch(&client(), &base, &serde_json::json!({"base": "usd", "quote": "EUR"})).await.unwrap();
        assert_eq!(c, CurrencyData { base: "USD".into(), quote: "EUR".into(), rate: 0.91794, date: "2026-11-30".into() });
        assert!(seen.lock().unwrap()[0].contains("base=USD&symbols=EUR"));
    }

    #[tokio::test]
    async fn validation_and_errors() {
        let (base, _) = serve(vec![Canned::status("/v1/latest", 404)]).await;
        let bad = fetch(&client(), &base, &serde_json::json!({"base": "dollars"})).await.unwrap_err();
        assert!(matches!(bad, DataError::NotConfigured(_)));
        let same = fetch(&client(), &base, &serde_json::json!({"base": "EUR", "quote": "EUR"})).await.unwrap_err();
        assert!(matches!(same, DataError::NotConfigured(_)));
        let nf = fetch(&client(), &base, &serde_json::json!({"base": "USD", "quote": "XYZ"})).await.unwrap_err();
        assert!(matches!(nf, DataError::NotConfigured(_)));
    }
}
