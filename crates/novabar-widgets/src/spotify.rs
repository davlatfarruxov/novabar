//! Spotify (Web API): what is playing on any of your Spotify devices — phone,
//! speaker or desktop — with play/pause and skip (control needs Premium).
//! Local playback on this PC is also covered by the Now Playing widget.

use std::time::Duration;

use chrono::{DateTime, Local};
use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ActionOutcome, ConfigError, ConfigField, ConfigFieldKind, ControlButton, ControlsView, DataRequest, DataResult,
    Health, UpdateContext, UpdateTrigger, Widget, WidgetAction, WidgetBody, WidgetCategory, WidgetDescriptor,
    WidgetSize, WidgetView,
};
use novabar_integrations::oauth::SPOTIFY;
use novabar_integrations::providers::spotify::SpotifyData;

use crate::account::{connect_view, needs_connect, on_connect};
use crate::Remote;

const PREV: &str = "M7 6v12 M18 6l-8 6l8 6z";
const NEXT: &str = "M17 6v12 M6 6l8 6l-8 6z";
const PLAY: &str = "M8 5.5v13l10.5-6.5z";
const PAUSE: &str = "M8 5.5v13 M16 5.5v13";

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "media.spotify",
    name: "Spotify",
    category: WidgetCategory::Media,
    description: "Now playing on any of your Spotify devices, with play/pause and skip (control needs Spotify Premium).",
    default_size: WidgetSize::Medium,
    icon: "M12 3.5a8.5 8.5 0 1 0 0 17a8.5 8.5 0 1 0 0-17z M7.5 9.5c3-1 6.5-.7 9 .8 M8 12.5c2.5-.7 5.2-.4 7.3.8 M8.6 15.3c2-.5 4-.3 5.6.6",
};

pub const FACTORY: WidgetFactory = WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(Spotify::default()) };

#[derive(Debug)]
pub struct Spotify {
    remote: Remote<SpotifyData>,
    /// Control command riding on the next data request; cleared by the reply.
    pending: Option<&'static str>,
    received: DateTime<Local>,
    now: DateTime<Local>,
}

impl Default for Spotify {
    fn default() -> Self {
        let now = Local::now();
        Self { remote: Remote::default(), pending: None, received: now, now }
    }
}

impl Spotify {
    /// Playback position, advanced by the time since the last reply while playing.
    fn progress(&self, d: &SpotifyData) -> Option<f32> {
        let t = d.track.as_ref()?;
        if t.duration_ms == 0 {
            return None;
        }
        let elapsed = if t.is_playing { (self.now - self.received).num_milliseconds().max(0) as u64 } else { 0 };
        Some(((t.progress_ms + elapsed) as f32 / t.duration_ms as f32).clamp(0.0, 1.0))
    }
}

impl Widget for Spotify {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::Interval(Duration::from_secs(1))
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.now = ctx.now;
    }

    fn view(&self) -> WidgetView {
        if needs_connect(self.remote.error.as_ref()) {
            return connect_view("Spotify", "Spotify", self.remote.error.as_ref());
        }
        let Some(d) = &self.remote.data else { return self.remote.placeholder("Spotify", "Checking Spotify…") };
        let busy = self.pending.is_none();
        let Some(t) = &d.track else {
            return WidgetView {
                compact: "Idle".into(),
                title: "Spotify".into(),
                health: Health::Normal,
                body: WidgetBody::Controls(ControlsView {
                    headline: "Nothing playing".into(),
                    subline: "Start Spotify on any device".into(),
                    caption: d.notice.clone().unwrap_or_default(),
                    ..Default::default()
                }),
                ..Default::default()
            };
        };
        let button = |id: &str, icon: &str, label: &str, primary| ControlButton {
            id: id.into(),
            icon: icon.into(),
            label: label.into(),
            enabled: busy,
            primary,
        };
        let device = d.device.as_deref().map(|n| novabar_core::t!("On {}", n)).unwrap_or_default();
        WidgetView {
            compact: if t.is_playing { t.title.clone() } else { "Paused".into() },
            title: "Spotify".into(),
            health: Health::Normal,
            body: WidgetBody::Controls(ControlsView {
                headline: t.title.clone(),
                subline: t.artist.clone(),
                caption: match &d.notice {
                    Some(n) => n.clone(),
                    None => format!("{device}{}", self.remote.stale_note()),
                },
                buttons: vec![
                    button("previous", PREV, "Previous", false),
                    if t.is_playing { button("pause", PAUSE, "Pause", true) } else { button("play", PLAY, "Play", true) },
                    button("next", NEXT, "Next", false),
                ],
                level: self.progress(d),
            }),
            ..Default::default()
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        match config {
            serde_json::Value::Null => Ok(()),
            serde_json::Value::Object(m) if m.is_empty() => Ok(()),
            _ => Err(ConfigError::Invalid("Spotify has no options besides its account".into())),
        }
    }

    fn config(&self) -> serde_json::Value {
        serde_json::Value::Null
    }

    fn config_schema(&self) -> Vec<ConfigField> {
        vec![
            ConfigField {
                key: SPOTIFY.client_id_secret,
                label: "Spotify client ID",
                kind: ConfigFieldKind::Secret { hint: "developer.spotify.com → your app → Client ID" },
            },
            ConfigField { key: SPOTIFY.account, label: "Spotify account", kind: ConfigFieldKind::Account { hint: "Not connected" } },
        ]
    }

    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        if let Some(o) = on_connect(action, SPOTIFY.account) {
            return o;
        }
        let WidgetAction::Named(id) = action else { return ActionOutcome::NONE };
        let cmd = match id.as_str() {
            "play" => "play",
            "pause" => "pause",
            "next" => "next",
            "previous" => "previous",
            _ => return ActionOutcome::NONE,
        };
        if self.pending.is_some() || self.remote.data.as_ref().is_none_or(|d| d.track.is_none()) {
            return ActionOutcome::NONE;
        }
        self.pending = Some(cmd);
        ActionOutcome::VIEW
    }

    fn data_request(&self) -> Option<DataRequest> {
        Some(DataRequest {
            provider: "spotify",
            params: match self.pending {
                Some(c) => serde_json::json!({ "command": c }),
                None => serde_json::Value::Null,
            },
            interval: Duration::from_secs(20),
            secret: Some(SPOTIFY.account),
        })
    }

    fn on_data(&mut self, result: &DataResult) {
        // Any reply (success or failure) ends the command; it is never retried.
        self.pending = None;
        self.received = Local::now();
        self.now = self.received;
        self.remote.apply(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use novabar_core::{AccountAction, DataError, SystemSnapshot};

    fn playing(is_playing: bool) -> DataResult {
        Ok(serde_json::json!({
            "track": {"title": "Song", "artist": "A", "album": "LP", "is_playing": is_playing, "progress_ms": 50000, "duration_ms": 200000},
            "device": "Kitchen", "notice": null
        }))
    }

    #[test]
    fn commands_ride_on_one_request() {
        let mut w = Spotify::default();
        w.on_data(&playing(true));
        assert_eq!(w.data_request().unwrap().params, serde_json::Value::Null);
        let v = w.view();
        assert_eq!(v.compact, "Song");
        let WidgetBody::Controls(c) = &v.body else { panic!() };
        assert_eq!(c.buttons.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["previous", "pause", "next"]);
        assert_eq!(c.caption, "On Kitchen");
        assert!((c.level.unwrap() - 0.25).abs() < 0.01);

        assert_eq!(w.on_action(&WidgetAction::Named("next".into())), ActionOutcome::VIEW);
        assert_eq!(w.data_request().unwrap().params, serde_json::json!({"command": "next"}));
        assert_eq!(w.on_action(&WidgetAction::Named("pause".into())), ActionOutcome::NONE, "one at a time");
        let WidgetBody::Controls(c) = w.view().body else { panic!() };
        assert!(c.buttons.iter().all(|b| !b.enabled), "buttons disabled while sending");
        // A failed command is not retried.
        w.on_data(&Err(DataError::Unavailable("timeout".into())));
        assert_eq!(w.data_request().unwrap().params, serde_json::Value::Null);
    }

    #[test]
    fn progress_advances_while_playing() {
        let mut w = Spotify::default();
        w.on_data(&playing(true));
        let snap = SystemSnapshot::default();
        w.update(&UpdateContext { now: w.received + chrono::Duration::seconds(50), system: &snap });
        assert!((w.progress(w.remote.data.as_ref().unwrap()).unwrap() - 0.5).abs() < 0.01);
        w.on_data(&playing(false));
        w.update(&UpdateContext { now: w.received + chrono::Duration::seconds(50), system: &snap });
        assert!((w.progress(w.remote.data.as_ref().unwrap()).unwrap() - 0.25).abs() < 0.01, "paused stays put");
        assert_eq!(w.view().compact, "Paused");
    }

    #[test]
    fn connect_and_idle() {
        let mut w = Spotify::default();
        w.on_data(&Err(DataError::MissingSecret("spotify_oauth".into())));
        assert_eq!(w.on_action(&WidgetAction::Named("connect".into())).account, Some(AccountAction::Connect("spotify_oauth")));
        assert_eq!(w.on_action(&WidgetAction::Named("next".into())), ActionOutcome::NONE);
        w.on_data(&Ok(serde_json::json!({"track": null, "device": null, "notice": null})));
        assert_eq!(w.view().compact, "Idle");
    }
}
