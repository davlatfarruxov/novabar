//! Live checks against the real public APIs (no keys needed). Ignored by
//! default; run with `cargo test -p novabar-integrations --test live -- --ignored`.

use novabar_integrations::{fetch, Http};

#[tokio::test]
#[ignore = "network"]
async fn live_weather() {
    let http = Http::new().unwrap();
    let v = fetch(&http, "weather", &serde_json::json!({"location": "Berlin"}), None).await.unwrap();
    println!("{v}");
    assert!(v["place"].as_str().unwrap().starts_with("Berlin"));
    assert!(v["temperature"].as_f64().unwrap().abs() < 60.0);
}

#[tokio::test]
#[ignore = "network"]
async fn live_currency() {
    let http = Http::new().unwrap();
    let v = fetch(&http, "currency", &serde_json::json!({"base": "USD", "quote": "EUR"}), None).await.unwrap();
    println!("{v}");
    let rate = v["rate"].as_f64().unwrap();
    assert!(rate > 0.3 && rate < 3.0);
}

#[tokio::test]
#[ignore = "network"]
async fn https_only_client_refuses_plain_http() {
    let http = Http::new().unwrap();
    // The weather provider builds https URLs; a forced http base must be refused.
    let e = novabar_integrations::providers::weather::fetch(&http, "http://api.open-meteo.com", "http://geocoding-api.open-meteo.com", &serde_json::json!({"location": "1,1"})).await.unwrap_err();
    println!("{e:?}");
    assert!(matches!(e, novabar_core::DataError::Unavailable(_)));
}
