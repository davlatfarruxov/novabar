//! Master volume widget for the default playback device.

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ActionOutcome, ConfigError, ConfigField, ConfigFieldKind, ControlButton, ControlsView, Health,
    Metric, SystemCommand, UpdateContext, UpdateTrigger, VolumeInfo, Widget, WidgetAction,
    WidgetBody, WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};
use serde::{Deserialize, Serialize};

const SPEAKER: &str = "M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z";

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "media.volume",
    name: "Volume",
    category: WidgetCategory::Media,
    description: "System volume and mute for the default speakers or headphones.",
    default_size: WidgetSize::Medium,
    icon: "M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z M15.5 9a4 4 0 0 1 0 6 M18 6.5a7.5 7.5 0 0 1 0 11",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Volume::default()) };

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VolumeConfig {
    /// Percentage points per button press.
    pub step: u8,
}

impl Default for VolumeConfig {
    fn default() -> Self {
        Self { step: 5 }
    }
}

#[derive(Debug, Default)]
pub struct Volume {
    config: VolumeConfig,
    info: Metric<VolumeInfo>,
}

fn icon(parts: &[&str]) -> String {
    parts.join(" ")
}

impl Widget for Volume {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::SystemSample
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.info = ctx.system.volume;
    }

    fn view(&self) -> WidgetView {
        let (compact, health, controls) = match self.info {
            Metric::Value(v) => {
                let pct = (v.level * 100.0).round() as u32;
                let enabled = true;
                (
                    if v.muted { "Muted".to_owned() } else { format!("{pct}%") },
                    Health::Normal,
                    ControlsView {
                        headline: format!("{pct}%"),
                        subline: if v.muted { "Muted".into() } else { "Default output".into() },
                        caption: String::new(),
                        buttons: vec![
                            ControlButton {
                                id: "down".into(),
                                icon: icon(&[SPEAKER, "M15.5 12h5"]),
                                label: "Volume down".into(),
                                enabled: enabled && v.level > 0.0,
                                primary: false,
                            },
                            ControlButton {
                                id: "mute".into(),
                                icon: if v.muted {
                                    icon(&[SPEAKER, "M15.5 9.5l5 5 M20.5 9.5l-5 5"])
                                } else {
                                    icon(&[SPEAKER, "M15.5 9a4 4 0 0 1 0 6 M18 6.5a7.5 7.5 0 0 1 0 11"])
                                },
                                label: if v.muted { "Unmute".into() } else { "Mute".into() },
                                enabled,
                                primary: true,
                            },
                            ControlButton {
                                id: "up".into(),
                                icon: icon(&[SPEAKER, "M15.5 12h5 M18 9.5v5"]),
                                label: "Volume up".into(),
                                enabled: enabled && v.level < 1.0,
                                primary: false,
                            },
                        ],
                        level: Some(if v.muted { 0.0 } else { v.level }),
                    },
                )
            }
            Metric::Pending => ("–".to_owned(), Health::Pending, ControlsView { headline: "–".into(), ..Default::default() }),
            Metric::Unsupported => (
                "n/a".to_owned(),
                Health::Unsupported,
                ControlsView {
                    headline: "Not available".into(),
                    subline: "No audio device found".into(),
                    ..Default::default()
                },
            ),
        };
        WidgetView { compact, title: "Volume".into(), health, body: WidgetBody::Controls(controls), ..Default::default() }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        let c: VolumeConfig = serde_json::from_value(config.clone())?;
        if !(1..=25).contains(&c.step) {
            return Err(ConfigError::Invalid("step must be 1-25%".into()));
        }
        self.config = c;
        Ok(())
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.config).expect("volume config serializes")
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![ConfigField { key: "step", label: "Step (%)", kind: ConfigFieldKind::Number { min: 1.0, max: 25.0, step: 1.0 } }]
    }

    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        if !matches!(self.info, Metric::Value(_)) {
            return ActionOutcome::NONE;
        }
        let step = self.config.step as f32 / 100.0;
        match action {
            WidgetAction::Named(id) if id == "up" => ActionOutcome::command(SystemCommand::VolumeStep(step)),
            WidgetAction::Named(id) if id == "down" => ActionOutcome::command(SystemCommand::VolumeStep(-step)),
            WidgetAction::Named(id) if id == "mute" => ActionOutcome::command(SystemCommand::ToggleMute),
            _ => ActionOutcome::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Local;
    use novabar_core::SystemSnapshot;

    fn with(info: Metric<VolumeInfo>) -> Volume {
        let mut w = Volume::default();
        let snap = SystemSnapshot { volume: info, ..Default::default() };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        w
    }

    #[test]
    fn level_mute_and_commands() {
        let mut w = with(Metric::Value(VolumeInfo { level: 0.48, muted: false }));
        assert_eq!(w.view().compact, "48%");
        assert_eq!(w.on_action(&WidgetAction::Named("up".into())).command, Some(SystemCommand::VolumeStep(0.05)));
        w.configure(&serde_json::json!({"step": 10})).unwrap();
        assert_eq!(w.on_action(&WidgetAction::Named("down".into())).command, Some(SystemCommand::VolumeStep(-0.1)));
        assert_eq!(w.on_action(&WidgetAction::Named("mute".into())).command, Some(SystemCommand::ToggleMute));
        let muted = with(Metric::Value(VolumeInfo { level: 0.48, muted: true }));
        assert_eq!(muted.view().compact, "Muted");
        assert!(w.configure(&serde_json::json!({"step": 90})).is_err());
    }

    #[test]
    fn unsupported_has_no_actions() {
        let mut w = with(Metric::Unsupported);
        assert_eq!(w.view().health, Health::Unsupported);
        assert_eq!(w.on_action(&WidgetAction::Named("up".into())), ActionOutcome::NONE);
    }
}
