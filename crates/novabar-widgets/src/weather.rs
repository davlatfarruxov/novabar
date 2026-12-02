//! Weather widget (Open-Meteo).

use std::time::Duration;

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ConfigError, ConfigField, ConfigFieldKind, DataRequest, DataResult, Health, UpdateContext,
    UpdateTrigger, Widget, WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};
use novabar_integrations::providers::weather::WeatherData;
use serde::{Deserialize, Serialize};

use crate::Remote;

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "internet.weather",
    name: "Weather",
    category: WidgetCategory::Internet,
    description: "Current conditions and today's high/low for a city. Weather data by Open-Meteo.com (CC BY 4.0).",
    default_size: WidgetSize::Medium,
    icon: "M7.5 18a4 4 0 0 1-.5-8a5.5 5.5 0 0 1 10.5 1.5a3.25 3.25 0 0 1 0 6.5z",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Weather::default()) };

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WeatherConfig {
    /// City name, or "lat,lon".
    pub location: String,
    pub unit: String,
}

#[derive(Debug, Default)]
pub struct Weather {
    config: WeatherConfig,
    remote: Remote<WeatherData>,
}

impl Widget for Weather {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(3600))
    }

    fn update(&mut self, _ctx: &UpdateContext<'_>) {}

    fn view(&self) -> WidgetView {
        if self.config.location.trim().is_empty() {
            return WidgetView {
                compact: "Weather".into(),
                title: "Weather".into(),
                value: "–".into(),
                detail: "Set a city in Customize".into(),
                health: Health::Unsupported,
                ..Default::default()
            };
        }
        let Some(w) = &self.remote.data else {
            return self.remote.placeholder("Weather", "Fetching forecast…");
        };
        let temp = format!("{:.0}{}", w.temperature, w.unit);
        let condition = novabar_core::i18n::tr_str(&w.condition).to_owned();
        let mut detail = condition.clone();
        if let (Some(h), Some(l)) = (w.high, w.low) {
            detail.push_str(&novabar_core::t!(" · H {}° L {}°", format!("{h:.0}"), format!("{l:.0}")));
        }
        detail.push_str(self.remote.stale_note());
        WidgetView {
            compact: format!("{:.0}° {}", w.temperature, condition),
            title: w.place.split(',').next().unwrap_or(&w.place).to_owned(),
            value: temp,
            detail,
            progress: None,
            health: Health::Normal,
            history: Vec::new(),
            body: WidgetBody::Metric,
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let mut c: WeatherConfig = serde_json::from_value(config.clone())?;
        c.location = c.location.trim().to_owned();
        if c.location.chars().count() > 100 {
            return Err(ConfigError::Invalid("location is too long".into()));
        }
        if !matches!(c.unit.as_str(), "" | "celsius" | "fahrenheit") {
            return Err(ConfigError::Invalid("unit must be celsius or fahrenheit".into()));
        }
        if c != self.config {
            self.remote = Remote::default();
        }
        self.config = c;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(&self.config).expect("weather config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![
            ConfigField {
                key: "location",
                label: "City",
                kind: ConfigFieldKind::Text { placeholder: "e.g. Berlin or 52.52,13.40", max_len: 100 },
            },
            ConfigField {
                key: "unit",
                label: "Unit",
                kind: ConfigFieldKind::Choice(&[("celsius", "°C"), ("fahrenheit", "°F")]),
            },
        ]
    }

    fn data_request(&self) -> Option<DataRequest> {
        (!self.config.location.is_empty()).then(|| DataRequest {
            provider: "weather",
            params: serde_json::json!({
                "location": self.config.location,
                "unit": self.config.unit,
                "lang": novabar_core::i18n::lang().code(),
            }),
            interval: Duration::from_secs(15 * 60),
            secret: None,
        })
    }

    fn on_data(&mut self, result: &DataResult) {
        self.remote.apply(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use novabar_core::DataError;

    fn data() -> serde_json::Value {
        serde_json::json!({"place":"Berlin, Germany","temperature":4.2,"unit":"°C","code":61,"condition":"Rain","is_day":true,"high":6.1,"low":1.3,"wind_kmh":12.0})
    }

    #[test]
    fn unconfigured_requests_nothing() {
        let w = Weather::default();
        assert!(w.data_request().is_none());
        assert_eq!(w.view().detail, "Set a city in Customize");
    }

    #[test]
    fn shows_data_and_keeps_it_when_offline() {
        let mut w = Weather::default();
        w.configure(&serde_json::json!({"location": " Berlin "})).unwrap();
        let req = w.data_request().unwrap();
        assert_eq!(req.params["location"], "Berlin");
        assert_eq!(w.view().health, Health::Pending);
        w.on_data(&Ok(data()));
        let v = w.view();
        assert_eq!((v.title.as_str(), v.value.as_str(), v.compact.as_str()), ("Berlin", "4°C", "4° Rain"));
        assert_eq!(v.detail, "Rain · H 6° L 1°");
        w.on_data(&Err(DataError::Unavailable("timed out".into())));
        assert_eq!(w.view().detail, "Rain · H 6° L 1° · offline");
        w.on_data(&Err(DataError::NotConfigured("City “Bxl” not found".into())));
        assert_eq!(w.view().detail, "City “Bxl” not found");
    }

    #[test]
    fn changing_location_drops_old_data() {
        let mut w = Weather::default();
        w.configure(&serde_json::json!({"location": "Berlin"})).unwrap();
        w.on_data(&Ok(data()));
        w.configure(&serde_json::json!({"location": "Paris"})).unwrap();
        assert_eq!(w.view().health, Health::Pending, "no stale Berlin weather labelled Paris");
        assert!(w.configure(&serde_json::json!({"unit": "kelvin"})).is_err());
    }
}
