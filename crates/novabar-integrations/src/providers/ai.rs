//! AI API usage / spend from official organization APIs.
//!
//! * Anthropic: Usage and Cost Analytics API (beta header
//!   `analytics-usage-cost-2026-08-24`), Admin API key. Month-to-date cost
//!   (`/v1/organizations/analytics/cost`) and tokens/requests
//!   (`/v1/organizations/analytics/usage`). Data lands within ~4 h (up to
//!   24 h); `data_refreshed_at` says how current it is.
//! * OpenAI: organization Costs API (`/v1/organization/costs`), Admin key.
//! * DeepSeek: account balance (`/user/balance`), API key.
//!
//! Consumer apps (claude.ai, ChatGPT, Gemini) publish no usage API, so
//! NovaBar has no widget for them rather than scraping web sessions.

use chrono::{DateTime, Datelike, TimeZone, Utc};
use novabar_core::DataError;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{Http, Secret};

pub const ANTHROPIC_BASE: &str = "https://api.anthropic.com";
pub const OPENAI_BASE: &str = "https://api.openai.com";
pub const DEEPSEEK_BASE: &str = "https://api.deepseek.com";
const MAX_PAGES: usize = 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CostData {
    /// First day of the period (UTC), e.g. "2026-12-01".
    pub period_start: String,
    pub cost_usd: f64,
    pub tokens: Option<u64>,
    pub requests: Option<u64>,
    /// Where complete data ends (Anthropic `data_refreshed_at`).
    pub refreshed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Balance {
    pub currency: String,
    pub total: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BalanceData {
    pub available: bool,
    pub balances: Vec<Balance>,
}

pub fn month_start(now: DateTime<Utc>) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0).single().expect("valid first of month")
}

fn parse_err(e: impl std::fmt::Display) -> DataError {
    DataError::Invalid(e.to_string())
}

// ---- Anthropic -------------------------------------------------------------

#[derive(Deserialize)]
struct Page<T> {
    data: Vec<T>,
    #[serde(default)]
    has_more: bool,
    next_page: Option<String>,
    data_refreshed_at: Option<String>,
}

#[derive(Deserialize)]
struct CostRow {
    cost: CostAmount,
}

#[derive(Deserialize)]
struct CostAmount {
    /// Decimal string in cents, e.g. "41280.000000" = $412.80.
    amount: String,
}

#[derive(Deserialize)]
struct UsageRow {
    usage: UsageCounts,
}

#[derive(Deserialize)]
struct UsageCounts {
    #[serde(default)]
    total_tokens: u64,
    #[serde(default)]
    requests: u64,
}

async fn anthropic_pages<T: for<'de> Deserialize<'de>>(
    http: &Http,
    base: &str,
    path: &str,
    start: &str,
    key: &Secret,
) -> Result<(Vec<T>, Option<String>), DataError> {
    let headers = [
        ("x-api-key", key.expose()),
        ("anthropic-version", "2026-10-21"),
        ("anthropic-beta", "analytics-usage-cost-2026-08-24"),
    ];
    let mut rows = Vec::new();
    let mut refreshed = None;
    let mut page: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut url = Url::parse(base).map_err(parse_err)?.join(path).unwrap();
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("starting_at", start).append_pair("limit", "1000");
            if let Some(p) = &page {
                q.append_pair("page", p);
            }
        }
        let v = match http.get_json(url, &headers).await {
            // 410 = cursor expired because data refreshed mid-paging.
            Err(DataError::Invalid(m)) if m == "HTTP 410" => {
                return Err(DataError::Unavailable("usage data refreshed, retrying".into()))
            }
            other => other?,
        };
        let p: Page<T> = serde_json::from_value(v).map_err(parse_err)?;
        refreshed = refreshed.or(p.data_refreshed_at);
        rows.extend(p.data);
        match (p.has_more, p.next_page) {
            (true, Some(next)) => page = Some(next),
            _ => return Ok((rows, refreshed)),
        }
    }
    Err(DataError::Invalid("too many result pages".into()))
}

pub async fn anthropic(http: &Http, base: &str, key: &Secret, now: DateTime<Utc>) -> Result<CostData, DataError> {
    let start_dt = month_start(now);
    let start = start_dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    // No group_by / bucket width: one row per page covering the whole range.
    let (cost_rows, refreshed) = anthropic_pages::<CostRow>(http, base, "/v1/organizations/analytics/cost", &start, key).await?;
    let mut cents = 0.0;
    for r in &cost_rows {
        cents += r.cost.amount.trim().parse::<f64>().map_err(|_| DataError::Invalid("bad amount".into()))?;
    }
    let (usage_rows, _) = anthropic_pages::<UsageRow>(http, base, "/v1/organizations/analytics/usage", &start, key).await?;
    Ok(CostData {
        period_start: start_dt.format("%Y-%m-%d").to_string(),
        cost_usd: cents / 100.0,
        tokens: Some(usage_rows.iter().map(|r| r.usage.total_tokens).sum()),
        requests: Some(usage_rows.iter().map(|r| r.usage.requests).sum()),
        refreshed_at: refreshed,
    })
}

// ---- OpenAI ----------------------------------------------------------------

#[derive(Deserialize)]
struct OaPage {
    data: Vec<OaBucket>,
    #[serde(default)]
    has_more: bool,
    next_page: Option<String>,
}

#[derive(Deserialize)]
struct OaBucket {
    #[serde(default)]
    results: Vec<OaResult>,
}

#[derive(Deserialize)]
struct OaResult {
    amount: OaAmount,
}

#[derive(Deserialize)]
struct OaAmount {
    value: f64,
    currency: Option<String>,
}

pub async fn openai(http: &Http, base: &str, key: &Secret, now: DateTime<Utc>) -> Result<CostData, DataError> {
    let start_dt = month_start(now);
    let auth = format!("Bearer {}", key.expose());
    let mut total = 0.0;
    let mut page: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut url = Url::parse(base).map_err(parse_err)?.join("/v1/organization/costs").unwrap();
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("start_time", &start_dt.timestamp().to_string())
                .append_pair("bucket_width", "1d")
                .append_pair("limit", "31");
            if let Some(p) = &page {
                q.append_pair("page", p);
            }
        }
        let p: OaPage = serde_json::from_value(http.get_json(url, &[("authorization", &auth)]).await?).map_err(parse_err)?;
        for r in p.data.iter().flat_map(|b| &b.results) {
            if r.amount.currency.as_deref().is_some_and(|c| !c.eq_ignore_ascii_case("usd")) {
                return Err(DataError::Invalid("non-USD amounts".into()));
            }
            total += r.amount.value;
        }
        match (p.has_more, p.next_page) {
            (true, Some(next)) => page = Some(next),
            _ => {
                return Ok(CostData {
                    period_start: start_dt.format("%Y-%m-%d").to_string(),
                    cost_usd: total,
                    tokens: None,
                    requests: None,
                    refreshed_at: None,
                })
            }
        }
    }
    Err(DataError::Invalid("too many result pages".into()))
}

// ---- DeepSeek --------------------------------------------------------------

#[derive(Deserialize)]
struct DsBalance {
    is_available: bool,
    #[serde(default)]
    balance_infos: Vec<DsInfo>,
}

#[derive(Deserialize)]
struct DsInfo {
    currency: String,
    total_balance: String,
}

pub async fn deepseek(http: &Http, base: &str, key: &Secret) -> Result<BalanceData, DataError> {
    let url = Url::parse(base).map_err(parse_err)?.join("/user/balance").unwrap();
    let auth = format!("Bearer {}", key.expose());
    let b: DsBalance = serde_json::from_value(http.get_json(url, &[("authorization", &auth)]).await?).map_err(parse_err)?;
    let balances = b
        .balance_infos
        .into_iter()
        .map(|i| {
            i.total_balance
                .trim()
                .parse::<f64>()
                .map(|total| Balance { currency: i.currency, total })
                .map_err(|_| DataError::Invalid("bad balance".into()))
        })
        .collect::<Result<_, _>>()?;
    Ok(BalanceData { available: b.is_available, balances })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{client, serve, Canned};

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 14, 9, 30, 0).unwrap()
    }

    #[tokio::test]
    async fn anthropic_sums_pages_and_sends_beta_headers() {
        let mut cost_p1 = Canned::json(
            "/v1/organizations/analytics/cost",
            r#"{"data":[{"starting_at":"2026-12-01T00:00:00Z","ending_at":"2026-12-14T09:00:00Z","group":{},"cost":{"currency":"USD","amount":"41280.000000","list_amount":"51600.000000","requests":12}}],"has_more":false,"next_page":null,"data_refreshed_at":"2026-12-14T06:02:11Z"}"#,
        );
        cost_p1.headers = vec![];
        let usage = Canned::json(
            "/v1/organizations/analytics/usage",
            r#"{"data":[{"starting_at":"x","ending_at":"y","group":{},"usage":{"uncached_input_tokens":1,"cache_read_input_tokens":2,"output_tokens":3,"total_tokens":5590800,"requests":4210}}],"has_more":false,"next_page":null,"data_refreshed_at":"2026-12-14T06:02:11Z"}"#,
        );
        let (base, seen) = serve(vec![cost_p1, usage]).await;
        let d = anthropic(&client(), &base, &Secret::new("sk-ant-admin01-test".into()), now()).await.unwrap();
        assert_eq!(d.cost_usd, 412.8);
        assert_eq!((d.tokens, d.requests), (Some(5_590_800), Some(4210)));
        assert_eq!(d.period_start, "2026-12-01");
        assert_eq!(d.refreshed_at.as_deref(), Some("2026-12-14T06:02:11Z"));
        let req = seen.lock().unwrap()[0].to_lowercase();
        assert!(req.contains("x-api-key: sk-ant-admin01-test"));
        assert!(req.contains("anthropic-beta: analytics-usage-cost-2026-08-24"));
        assert!(req.contains("anthropic-version: 2026-10-21"));
        assert!(req.contains("starting_at=2026-12-01t00%3a00%3a00z"));
    }

    #[tokio::test]
    async fn anthropic_follows_next_page() {
        // Same prefix answers both pages; the second request carries page=…
        let page = r#"{"data":[{"cost":{"amount":"100.000000"}}],"has_more":true,"next_page":"page_abc","data_refreshed_at":null}"#;
        let last = r#"{"data":[{"cost":{"amount":"50.000000"}}],"has_more":false,"next_page":null,"data_refreshed_at":null}"#;
        let (base, seen) = serve(vec![
            Canned::json("/v1/organizations/analytics/cost?starting_at=2026-12-01T00%3A00%3A00Z&limit=1000&page=", last),
            Canned::json("/v1/organizations/analytics/cost", page),
            Canned::json("/v1/organizations/analytics/usage", r#"{"data":[],"has_more":false,"next_page":null,"data_refreshed_at":null}"#),
        ])
        .await;
        let d = anthropic(&client(), &base, &Secret::new("k".into()), now()).await.unwrap();
        assert_eq!(d.cost_usd, 1.5);
        assert_eq!(d.tokens, Some(0));
        assert!(seen.lock().unwrap()[1].contains("page=page_abc"));
    }

    #[tokio::test]
    async fn anthropic_rejects_bad_key() {
        let (base, _) = serve(vec![Canned::status("/v1/organizations", 401)]).await;
        assert_eq!(anthropic(&client(), &base, &Secret::new("k".into()), now()).await.unwrap_err(), DataError::Unauthorized);
    }

    #[tokio::test]
    async fn openai_sums_buckets() {
        let body = r#"{"object":"page","data":[{"object":"bucket","start_time":1764547200,"end_time":1764633600,"results":[{"object":"organization.costs.result","amount":{"value":1.25,"currency":"usd"},"line_item":null,"project_id":null}]},{"object":"bucket","start_time":1,"end_time":2,"results":[{"object":"organization.costs.result","amount":{"value":0.5,"currency":"usd"}}]}],"has_more":false,"next_page":null}"#;
        let (base, seen) = serve(vec![Canned::json("/v1/organization/costs", body)]).await;
        let d = openai(&client(), &base, &Secret::new("sk-admin-x".into()), now()).await.unwrap();
        assert_eq!(d.cost_usd, 1.75);
        let req = seen.lock().unwrap()[0].to_lowercase();
        assert!(req.contains("authorization: bearer sk-admin-x"));
        assert!(req.contains(&format!("start_time={}", month_start(now()).timestamp())));
    }

    #[tokio::test]
    async fn deepseek_balance() {
        let body = r#"{"is_available":true,"balance_infos":[{"currency":"CNY","total_balance":"110.00","granted_balance":"10.00","topped_up_balance":"100.00"}]}"#;
        let (base, _) = serve(vec![Canned::json("/user/balance", body)]).await;
        let d = deepseek(&client(), &base, &Secret::new("sk-x".into())).await.unwrap();
        assert_eq!(d, BalanceData { available: true, balances: vec![Balance { currency: "CNY".into(), total: 110.0 }] });
    }

    #[test]
    fn month_start_is_utc_first() {
        assert_eq!(month_start(now()).to_rfc3339(), "2026-12-01T00:00:00+00:00");
    }
}
