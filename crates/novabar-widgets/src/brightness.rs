//! Display brightness widget (built-in panel or DDC/CI external monitor).

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ActionOutcome, BrightnessInfo, BrightnessSource, ConfigError, ConfigField, ConfigFieldKind, ControlButton,
    ControlsView, Health, Metric, SystemCommand, UpdateContext, UpdateTrigger, Widget, WidgetAction, WidgetBody,
    WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};
use serde::{Deserialize, Serialize};

const SUN: &str = "M12 8.5a3.5 3.5 0 1 0 0 7a3.5 3.5 0 1 0 0-7z";
const RAYS: &str = "M12 3v2 M12 19v2 M3 12h2 M19 12h2 M5.6 5.6l1.4 1.4 M17 17l1.4 1.4 M5.6 18.4l1.4-1.4 M17 7l1.4-1.4";

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "system.brightness",
    name: "Brightness",
    category: WidgetCategory::System,
    description: "Screen brightness for the built-in display, or an external monitor that supports DDC/CI.",
    default_size: WidgetSize::Medium,
    icon: "M12 8.5a3.5 3.5 0 1 0 0 7a3.5 3.5 0 1 0 0-7z M12 3v2 M12 19v2 M3 12h2 M19 12h2 M5.6 5.6l1.4 1.4 M17 17l1.4 1.4 M5.6 18.4l1.4-1.4 M17 7l1.4-1.4",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Brightness::default()) };

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrightnessConfig {
    /// Percentage points per button press.
    pub step: u8,
}

impl Default for BrightnessConfig {
    fn default() -> Self {
        Self { step: 10 }
    }
}

#[derive(Debug, Default)]
pub struct Brightness {
    config: BrightnessConfig,
    info: Metric<BrightnessInfo>,
}

impl Widget for Brightness {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::SystemSample
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.info = ctx.system.brightness;
    }

    fn view(&self) -> WidgetView {
        let (compact, health, controls) = match self.info {
            Metric::Value(b) => {
                let source = match b.source {
                    BrightnessSource::Internal => "Built-in display",
                    BrightnessSource::External => "External monitor",
                };
                (
                    format!("{}%", b.percent),
                    Health::Normal,
                    ControlsView {
                        headline: format!("{}%", b.percent),
                        subline: source.into(),
                        caption: if b.writable { String::new() } else { "Read-only (no permission to change)".into() },
                        buttons: vec![
                            ControlButton {
                                id: "down".into(),
                                icon: format!("{SUN} M3 12h4"),
                                label: "Dimmer".into(),
                                enabled: b.writable && b.percent > 1,
                                primary: false,
                            },
                            ControlButton {
                                id: "up".into(),
                                icon: format!("{SUN} {RAYS}"),
                                label: "Brighter".into(),
                                enabled: b.writable && b.percent < 100,
                                primary: true,
                            },
                        ],
                        level: Some(b.percent as f32 / 100.0),
                    },
                )
            }
            Metric::Pending => ("–".to_owned(), Health::Pending, ControlsView { headline: "–".into(), ..Default::default() }),
            Metric::Unsupported => (
                "n/a".to_owned(),
                Health::Unsupported,
                ControlsView {
                    headline: "Not available".into(),
                    subline: "This display does not expose brightness control".into(),
                    ..Default::default()
                },
            ),
        };
        WidgetView { compact, title: "Brightness".into(), health, body: WidgetBody::Controls(controls), ..Default::default() }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let c: BrightnessConfig = serde_json::from_value(config.clone())?;
        if !(1..=50).contains(&c.step) {
            return Err(ConfigError::Invalid("step must be 1-50%".into()));
        }
        self.config = c;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.config).expect("brightness config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![ConfigField { key: "step", label: "Step (%)", kind: ConfigFieldKind::Number { min: 1.0, max: 50.0, step: 1.0 } }]
    }

    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        let Metric::Value(b) = self.info else { return ActionOutcome::NONE };
        if !b.writable {
            return ActionOutcome::NONE;
        }
        let step = self.config.step as i8;
        match action {
            WidgetAction::Named(id) if id == "up" => ActionOutcome::command(SystemCommand::BrightnessStep(step)),
            WidgetAction::Named(id) if id == "down" => ActionOutcome::command(SystemCommand::BrightnessStep(-step)),
            _ => ActionOutcome::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Local;
    use novabar_core::SystemSnapshot;

    fn with(info: Metric<BrightnessInfo>) -> Brightness {
        let mut w = Brightness::default();
        let snap = SystemSnapshot { brightness: info, ..Default::default() };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        w
    }

    #[test]
    fn level_and_commands() {
        let mut w = with(Metric::Value(BrightnessInfo { percent: 70, source: BrightnessSource::External, writable: true }));
        let v = w.view();
        assert_eq!(v.compact, "70%");
        let WidgetBody::Controls(c) = v.body else { panic!() };
        assert_eq!(c.subline, "External monitor");
        assert_eq!(c.level, Some(0.7));
        assert_eq!(w.on_action(&WidgetAction::Named("up".into())).command, Some(SystemCommand::BrightnessStep(10)));
        w.configure(&serde_json::json!({"step": 5})).unwrap();
        assert_eq!(w.on_action(&WidgetAction::Named("down".into())).command, Some(SystemCommand::BrightnessStep(-5)));
        assert!(w.configure(&serde_json::json!({"step": 0})).is_err());
    }

    #[test]
    fn read_only_and_unsupported_have_no_actions() {
        let mut ro = with(Metric::Value(BrightnessInfo { percent: 40, source: BrightnessSource::Internal, writable: false }));
        let WidgetBody::Controls(c) = ro.view().body else { panic!() };
        assert!(c.buttons.iter().all(|b| !b.enabled));
        assert!(!c.caption.is_empty());
        assert_eq!(ro.on_action(&WidgetAction::Named("up".into())), ActionOutcome::NONE);
        let mut un = with(Metric::Unsupported);
        assert_eq!(un.view().health, Health::Unsupported);
        assert_eq!(un.on_action(&WidgetAction::Named("up".into())), ActionOutcome::NONE);
    }
}
