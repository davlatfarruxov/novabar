//! Weather via Open-Meteo (no key; free for non-commercial use, attribution
//! "Weather data by Open-Meteo.com" in the gallery description).

use novabar_core::DataError;
use serde::{Deserialize, Serialize};
use url::Url;

use super::param;
use crate::Http;

pub const BASE: &str = "https://api.open-meteo.com";
pub const GEO_BASE: &str = "https://geocoding-api.open-meteo.com";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherData {
    pub place: String,
    pub temperature: f64,
    pub unit: String,
    pub code: u8,
    pub condition: String,
    pub is_day: bool,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub wind_kmh: Option<f64>,
}

/// WMO weather interpretation codes (as documented by Open-Meteo).
pub fn condition(code: u8) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51 | 53 | 55 => "Drizzle",
        56 | 57 => "Freezing drizzle",
        61 | 63 | 65 => "Rain",
        66 | 67 => "Freezing rain",
        71 | 73 | 75 => "Snow",
        77 => "Snow grains",
        80..=82 => "Showers",
        85 | 86 => "Snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm, hail",
        _ => "Unknown",
    }
}

/// Parse `"lat,lon"` input so users can skip geocoding.
fn parse_coords(s: &str) -> Option<(f64, f64)> {
    let (a, b) = s.split_once(',')?;
    let (lat, lon) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
}

#[derive(Deserialize)]
struct GeoResponse {
    #[serde(default)]
    results: Vec<GeoResult>,
}

#[derive(Deserialize)]
struct GeoResult {
    name: String,
    latitude: f64,
    longitude: f64,
    country: Option<String>,
}

#[derive(Deserialize)]
struct Forecast {
    current: Current,
    daily: Option<Daily>,
}

#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    weather_code: u8,
    is_day: Option<u8>,
    wind_speed_10m: Option<f64>,
}

#[derive(Deserialize)]
struct Daily {
    temperature_2m_max: Vec<Option<f64>>,
    temperature_2m_min: Vec<Option<f64>>,
}

pub async fn fetch(http: &Http, base: &str, geo_base: &str, params: &serde_json::Value) -> Result<WeatherData, DataError> {
    let location = param(params, "location").ok_or_else(|| DataError::NotConfigured("Set a city in Customize".into()))?;
    if location.chars().count() > 100 {
        return Err(DataError::NotConfigured("City name is too long".into()));
    }
    let fahrenheit = param(params, "unit") == Some("fahrenheit");

    let (lat, lon, place) = match parse_coords(location) {
        Some((lat, lon)) => (lat, lon, format!("{lat:.2}, {lon:.2}")),
        None => {
            let mut url = Url::parse(geo_base).map_err(|e| DataError::Invalid(e.to_string()))?.join("/v1/search").unwrap();
            url.query_pairs_mut()
                .append_pair("name", location)
                .append_pair("count", "1")
                // Place names in the interface language ("Toshkent", "Ташкент").
                .append_pair("language", match param(params, "lang") {
                    Some(l @ ("uz" | "ru")) => l,
                    _ => "en",
                })
                .append_pair("format", "json");
            let geo: GeoResponse = serde_json::from_value(http.get_json(url, &[]).await?)
                .map_err(|e| DataError::Invalid(e.to_string()))?;
            let g = geo
                .results
                .into_iter()
                .next()
                .ok_or_else(|| DataError::NotConfigured(format!("City “{location}” not found")))?;
            let place = match g.country {
                Some(c) => format!("{}, {c}", g.name),
                None => g.name,
            };
            (g.latitude, g.longitude, place)
        }
    };

    let mut url = Url::parse(base).map_err(|e| DataError::Invalid(e.to_string()))?.join("/v1/forecast").unwrap();
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("latitude", &format!("{lat:.4}"))
            .append_pair("longitude", &format!("{lon:.4}"))
            .append_pair("current", "temperature_2m,weather_code,is_day,wind_speed_10m")
            .append_pair("daily", "temperature_2m_max,temperature_2m_min")
            .append_pair("timezone", "auto")
            .append_pair("forecast_days", "1");
        if fahrenheit {
            q.append_pair("temperature_unit", "fahrenheit");
        }
    }
    let f: Forecast = serde_json::from_value(http.get_json(url, &[]).await?).map_err(|e| DataError::Invalid(e.to_string()))?;
    let first = |v: &Option<Daily>, max: bool| {
        v.as_ref().and_then(|d| if max { d.temperature_2m_max.first() } else { d.temperature_2m_min.first() }).copied().flatten()
    };
    Ok(WeatherData {
        place,
        temperature: f.current.temperature_2m,
        unit: if fahrenheit { "°F".into() } else { "°C".into() },
        code: f.current.weather_code,
        condition: condition(f.current.weather_code).into(),
        is_day: f.current.is_day.unwrap_or(1) == 1,
        high: first(&f.daily, true),
        low: first(&f.daily, false),
        wind_kmh: f.current.wind_speed_10m,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{client, serve, Canned};

    const FORECAST: &str = r#"{"latitude":52.52,"longitude":13.41,"current":{"time":"2026-12-01T11:00","temperature_2m":4.2,"weather_code":61,"is_day":1,"wind_speed_10m":12.5},"daily":{"time":["2026-12-01"],"temperature_2m_max":[6.1],"temperature_2m_min":[1.3]}}"#;

    #[tokio::test]
    async fn geocodes_then_forecasts() {
        let (base, seen) = serve(vec![
            Canned::json("/v1/search", r#"{"results":[{"name":"Berlin","latitude":52.52,"longitude":13.41,"country":"Germany"}]}"#),
            Canned::json("/v1/forecast", FORECAST),
        ])
        .await;
        let w = fetch(&client(), &base, &base, &serde_json::json!({"location": "Berlin"})).await.unwrap();
        assert_eq!(w.place, "Berlin, Germany");
        assert_eq!((w.temperature, w.condition.as_str(), w.high, w.low), (4.2, "Rain", Some(6.1), Some(1.3)));
        let reqs = seen.lock().unwrap();
        assert!(reqs[0].contains("name=Berlin"));
        assert!(reqs[1].contains("latitude=52.5200"));
    }

    #[tokio::test]
    async fn coordinates_skip_geocoding_and_units() {
        let (base, seen) = serve(vec![Canned::json("/v1/forecast", FORECAST)]).await;
        let w = fetch(&client(), &base, &base, &serde_json::json!({"location": "52.52, 13.41", "unit": "fahrenheit"}))
            .await
            .unwrap();
        assert_eq!(w.unit, "°F");
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert!(seen.lock().unwrap()[0].contains("temperature_unit=fahrenheit"));
    }

    #[tokio::test]
    async fn unknown_city_and_missing_config() {
        let (base, _) = serve(vec![Canned::json("/v1/search", r#"{"generationtime_ms":0.1}"#)]).await;
        let e = fetch(&client(), &base, &base, &serde_json::json!({"location": "Nowhereville"})).await.unwrap_err();
        assert_eq!(e, DataError::NotConfigured("City “Nowhereville” not found".into()));
        let e = fetch(&client(), &base, &base, &serde_json::json!({})).await.unwrap_err();
        assert!(matches!(e, DataError::NotConfigured(_)));
    }

    #[test]
    fn codes_and_coords() {
        assert_eq!(condition(0), "Clear");
        assert_eq!(condition(81), "Showers");
        assert_eq!(parse_coords("41.3,69.2"), Some((41.3, 69.2)));
        assert_eq!(parse_coords("200,0"), None);
        assert_eq!(parse_coords("Paris"), None);
    }
}
