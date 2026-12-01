//! Now playing + transport controls via Windows'
//! GlobalSystemMediaTransportControlsSessionManager (the same source as the
//! media flyout). Works with any app that publishes a media session:
//! Spotify, browsers, Media Player, VLC...

use std::time::{Duration, Instant};

use novabar_core::{MediaInfo, Metric, PlaybackState, SystemCommand};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

use crate::media_name::app_display_name;

pub struct Media {
    manager: Option<Manager>,
    retry_at: Option<Instant>,
}

impl Media {
    pub fn new() -> Self {
        let mut m = Self { manager: None, retry_at: None };
        m.connect();
        m
    }

    fn connect(&mut self) {
        // `RequestAsync` blocks briefly; we are on the sampler thread.
        match Manager::RequestAsync().and_then(|op| op.join()) {
            Ok(mgr) => self.manager = Some(mgr),
            Err(e) => {
                tracing::info!(error = %e, "media session API unavailable");
                self.retry_at = Some(Instant::now() + Duration::from_secs(60));
            }
        }
    }

    fn session(&mut self) -> Option<Session> {
        if self.manager.is_none() && self.retry_at.is_some_and(|t| Instant::now() >= t) {
            self.connect();
        }
        // GetCurrentSession fails/returns null when nothing is playing.
        self.manager.as_ref()?.GetCurrentSession().ok()
    }

    pub fn sample(&mut self) -> Metric<Option<MediaInfo>> {
        if self.manager.is_none() && self.retry_at.is_none() {
            return Metric::Unsupported;
        }
        let Some(session) = self.session() else {
            return if self.manager.is_some() { Metric::Value(None) } else { Metric::Unsupported };
        };
        let props = session.TryGetMediaPropertiesAsync().and_then(|op| op.join()).ok();
        let text = |r: windows::core::Result<windows::core::HSTRING>| r.map(|h| h.to_string()).unwrap_or_default();
        let (title, artist, album) = match &props {
            Some(p) => (text(p.Title()), text(p.Artist()), text(p.AlbumTitle())),
            None => Default::default(),
        };
        let info = session.GetPlaybackInfo().ok();
        let controls = info.as_ref().and_then(|i| i.Controls().ok());
        let flag = |f: &dyn Fn(&windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackControls) -> windows::core::Result<bool>| {
            controls.as_ref().and_then(|c| f(c).ok()).unwrap_or(false)
        };
        let state = match info.as_ref().and_then(|i| i.PlaybackStatus().ok()) {
            Some(Status::Playing) => PlaybackState::Playing,
            Some(Status::Paused) => PlaybackState::Paused,
            Some(Status::Stopped) | Some(Status::Closed) => PlaybackState::Stopped,
            _ => PlaybackState::Other,
        };
        Metric::Value(Some(MediaInfo {
            title,
            artist,
            album,
            source: app_display_name(&text(session.SourceAppUserModelId())),
            state,
            can_play_pause: flag(&|c| c.IsPlayPauseToggleEnabled()),
            can_next: flag(&|c| c.IsNextEnabled()),
            can_previous: flag(&|c| c.IsPreviousEnabled()),
        }))
    }

    pub fn execute(&mut self, cmd: SystemCommand) -> Result<(), String> {
        let session = self.session().ok_or("nothing is playing")?;
        let op = match cmd {
            SystemCommand::MediaPlayPause => session.TryTogglePlayPauseAsync(),
            SystemCommand::MediaNext => session.TrySkipNextAsync(),
            SystemCommand::MediaPrevious => session.TrySkipPreviousAsync(),
            _ => return Err("not a media command".into()),
        };
        match op.and_then(|op| op.join()) {
            Ok(true) => Ok(()),
            Ok(false) => Err("the app declined the command".into()),
            Err(e) => Err(e.to_string()),
        }
    }
}
