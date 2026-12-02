//! Wi-Fi: connected network and signal quality.

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ConfigError, Health, Metric, UpdateContext, UpdateTrigger, Widget, WidgetBody, WidgetCategory,
    WidgetDescriptor, WidgetSize, WidgetView, WifiInfo,
};

use crate::{pending_view, unsupported_view};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "system.wifi",
    name: "Wi-Fi",
    category: WidgetCategory::System,
    description: "Connected wireless network and signal quality.",
    default_size: WidgetSize::Small,
    icon: "M2.5 9a14 14 0 0 1 19 0 M5.5 12.5a9.5 9.5 0 0 1 13 0 M8.5 16a5 5 0 0 1 7 0 M12 19.5h.01",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Wifi::default()) };

#[derive(Debug, Default)]
pub struct Wifi {
    info: Metric<Option<WifiInfo>>,
}

fn quality(signal: u8) -> &'static str {
    match signal {
        80..=100 => "Excellent",
        60..=79 => "Good",
        35..=59 => "Fair",
        _ => "Weak",
    }
}

impl Widget for Wifi {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }
    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::SystemSample
    }
    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.info = ctx.system.wifi.clone();
    }
    fn view(&self) -> WidgetView {
        match &self.info {
            Metric::Pending => pending_view("Wi-Fi"),
            Metric::Unsupported => unsupported_view("Wi-Fi", "No Wi-Fi adapter"),
            Metric::Value(None) => WidgetView {
                compact: "Offline".into(),
                title: "Wi-Fi".into(),
                value: "Not connected".into(),
                detail: "Wi-Fi is on but not connected".into(),
                health: Health::Warning,
                ..Default::default()
            },
            Metric::Value(Some(w)) => {
                let name = w.ssid.clone().unwrap_or_else(|| "Connected".into());
                WidgetView {
                    compact: format!("{}%", w.signal),
                    title: "Wi-Fi".into(),
                    value: name,
                    detail: novabar_core::t!("Signal {}% · {}", w.signal, novabar_core::i18n::tr(quality(w.signal))),
                    progress: Some(w.signal as f32 / 100.0),
                    health: if w.signal < 35 { Health::Warning } else { Health::Normal },
                    history: Vec::new(),
                    body: WidgetBody::Metric,
                }
            }
        }
    }
    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        match config {
            serde_json::Value::Null => Ok(()),
            serde_json::Value::Object(m) if m.is_empty() => Ok(()),
            _ => Err(ConfigError::Invalid("Wi-Fi widget takes no options".into())),
        }
    }
    fn config(&self) -> serde_json::Value {
        serde_json::Value::Null
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Local;
    use novabar_core::SystemSnapshot;

    fn view(m: Metric<Option<WifiInfo>>) -> WidgetView {
        let mut w = Wifi::default();
        let snap = SystemSnapshot { wifi: m, ..Default::default() };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        w.view()
    }

    #[test]
    fn states() {
        let v = view(Metric::Value(Some(WifiInfo { ssid: Some("Home".into()), signal: 82 })));
        assert_eq!((v.value.as_str(), v.detail.as_str(), v.compact.as_str()), ("Home", "Signal 82% · Excellent", "82%"));
        assert_eq!(view(Metric::Value(Some(WifiInfo { ssid: None, signal: 20 }))).health, Health::Warning);
        assert_eq!(view(Metric::Value(None)).value, "Not connected");
        assert_eq!(view(Metric::Unsupported).detail, "No Wi-Fi adapter");
    }
}
