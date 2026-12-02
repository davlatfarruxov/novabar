//! Now Playing: the OS media session (Spotify, browsers, Media Player...)
//! with previous / play-pause / next.

use novabar_core::registry::WidgetFactory;
use novabar_core::{
    ActionOutcome, ConfigError, ControlButton, ControlsView, Health, MediaInfo, Metric,
    PlaybackState, SystemCommand, UpdateContext, UpdateTrigger, Widget, WidgetAction, WidgetBody,
    WidgetCategory, WidgetDescriptor, WidgetSize, WidgetView,
};

pub static DESCRIPTOR: WidgetDescriptor = WidgetDescriptor {
    kind: "media.now_playing",
    name: "Now Playing",
    category: WidgetCategory::Media,
    description: "What's playing in any app that reports to Windows' media controls, with play/pause and skip.",
    default_size: WidgetSize::Large,
    icon: "M9 17.5V6l10-2v11.5 M9 17.5a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0 M19 15.5a2.5 2.5 0 1 1-5 0a2.5 2.5 0 1 1 5 0",
};

pub const FACTORY: WidgetFactory =
    WidgetFactory { descriptor: &DESCRIPTOR, create: || Box::new(NowPlaying::default()) };

pub const ICON_PREV: &str = "M7 6v12 M18 6.5l-8 5.5 8 5.5z";
pub const ICON_NEXT: &str = "M17 6v12 M6 6.5l8 5.5-8 5.5z";
pub const ICON_PLAY: &str = "M8.5 5.5v13l10-6.5z";
pub const ICON_PAUSE: &str = "M8.5 5.5v13 M15.5 5.5v13";

#[derive(Debug, Default)]
pub struct NowPlaying {
    media: Metric<Option<MediaInfo>>,
}

fn button(id: &str, icon: &str, label: &str, enabled: bool, primary: bool) -> ControlButton {
    ControlButton { id: id.into(), icon: icon.into(), label: label.into(), enabled, primary }
}

impl Widget for NowPlaying {
    fn descriptor(&self) -> &'static WidgetDescriptor {
        &DESCRIPTOR
    }

    fn update_trigger(&self) -> UpdateTrigger {
        UpdateTrigger::SystemSample
    }

    fn update(&mut self, ctx: &UpdateContext<'_>) {
        self.media = ctx.system.media.clone();
    }

    fn view(&self) -> WidgetView {
        let (compact, health, controls) = match &self.media {
            Metric::Unsupported => (
                "n/a".to_owned(),
                Health::Unsupported,
                ControlsView {
                    headline: "Not available".into(),
                    subline: "Media controls need Windows 10 or later".into(),
                    ..Default::default()
                },
            ),
            Metric::Pending => ("–".to_owned(), Health::Pending, ControlsView { headline: "Connecting…".into(), ..Default::default() }),
            Metric::Value(None) => (
                "Nothing playing".to_owned(),
                Health::Normal,
                ControlsView {
                    headline: "Nothing playing".into(),
                    subline: "Start music or a video in any app".into(),
                    buttons: vec![
                        button("prev", ICON_PREV, "Previous", false, false),
                        button("play", ICON_PLAY, "Play", false, true),
                        button("next", ICON_NEXT, "Next", false, false),
                    ],
                    ..Default::default()
                },
            ),
            Metric::Value(Some(m)) => {
                let playing = m.state == PlaybackState::Playing;
                let title = if m.title.is_empty() { "Unknown title".to_owned() } else { m.title.clone() };
                let mut compact: String = title.chars().take(18).collect();
                if title.chars().count() > 18 {
                    compact.push('…');
                }
                if !playing {
                    compact = format!("⏸ {compact}");
                }
                let subline = match (m.artist.is_empty(), m.album.is_empty()) {
                    (false, false) => format!("{} — {}", m.artist, m.album),
                    (false, true) => m.artist.clone(),
                    (true, false) => m.album.clone(),
                    (true, true) => String::new(),
                };
                (
                    compact,
                    Health::Normal,
                    ControlsView {
                        headline: title,
                        subline,
                        caption: match (playing, m.source.is_empty()) {
                            (true, false) => novabar_core::t!("Playing in {}", m.source),
                            (false, false) => novabar_core::t!("Paused · {}", m.source),
                            (true, true) => "Playing".into(),
                            (false, true) => "Paused".into(),
                        },
                        buttons: vec![
                            button("prev", ICON_PREV, "Previous", m.can_previous, false),
                            button(
                                "play",
                                if playing { ICON_PAUSE } else { ICON_PLAY },
                                if playing { "Pause" } else { "Play" },
                                m.can_play_pause,
                                true,
                            ),
                            button("next", ICON_NEXT, "Next", m.can_next, false),
                        ],
                        level: None,
                    },
                )
            }
        };
        WidgetView {
            compact,
            title: "Now playing".into(),
            health,
            body: WidgetBody::Controls(controls),
            ..Default::default()
        }
    }

    fn configure(&mut self, config: &serde_json::Value) -> Result<(), ConfigError> {
        match config {
            serde_json::Value::Null => Ok(()),
            serde_json::Value::Object(m) if m.is_empty() => Ok(()),
            _ => Err(ConfigError::Invalid("now playing takes no options".into())),
        }
    }

    fn config(&self) -> serde_json::Value {
        serde_json::Value::Null
    }

    fn on_action(&mut self, action: &WidgetAction) -> ActionOutcome {
        let Metric::Value(Some(m)) = &self.media else { return ActionOutcome::NONE };
        match action {
            WidgetAction::Named(id) if id == "play" && m.can_play_pause => ActionOutcome::command(SystemCommand::MediaPlayPause),
            WidgetAction::Named(id) if id == "next" && m.can_next => ActionOutcome::command(SystemCommand::MediaNext),
            WidgetAction::Named(id) if id == "prev" && m.can_previous => ActionOutcome::command(SystemCommand::MediaPrevious),
            _ => ActionOutcome::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Local;
    use novabar_core::SystemSnapshot;

    fn with(media: Metric<Option<MediaInfo>>) -> NowPlaying {
        let mut w = NowPlaying::default();
        let snap = SystemSnapshot { media, ..Default::default() };
        w.update(&UpdateContext { now: Local::now(), system: &snap });
        w
    }

    fn controls(w: &NowPlaying) -> ControlsView {
        match w.view().body {
            WidgetBody::Controls(c) => c,
            _ => panic!("expected controls"),
        }
    }

    #[test]
    fn playing_track_and_commands() {
        let mut w = with(Metric::Value(Some(MediaInfo {
            title: "A Very Long Song Title Indeed".into(),
            artist: "Artist".into(),
            source: "Spotify".into(),
            state: PlaybackState::Playing,
            can_play_pause: true,
            can_next: true,
            can_previous: false,
            ..Default::default()
        })));
        assert_eq!(w.view().compact, "A Very Long Song T…");
        let c = controls(&w);
        assert_eq!(c.caption, "Playing in Spotify");
        assert_eq!(c.buttons[1].icon, ICON_PAUSE);
        assert!(!c.buttons[0].enabled);
        assert_eq!(w.on_action(&WidgetAction::Named("play".into())).command, Some(SystemCommand::MediaPlayPause));
        assert_eq!(w.on_action(&WidgetAction::Named("next".into())).command, Some(SystemCommand::MediaNext));
        assert_eq!(w.on_action(&WidgetAction::Named("prev".into())).command, None, "disabled by the app");
    }

    #[test]
    fn nothing_playing_and_unsupported() {
        let mut idle = with(Metric::Value(None));
        assert_eq!(controls(&idle).headline, "Nothing playing");
        assert!(controls(&idle).buttons.iter().all(|b| !b.enabled));
        assert_eq!(idle.on_action(&WidgetAction::Named("play".into())), ActionOutcome::NONE);
        let un = with(Metric::Unsupported);
        assert_eq!(un.view().health, Health::Unsupported);
        assert!(controls(&un).buttons.is_empty());
    }
}
