//! Spotify Web API (OAuth, see [`crate::oauth`]): playback state of the
//! user's active device (`GET /v1/me/player`) and playback control
//! (`PUT /v1/me/player/{play,pause}`, `POST /v1/me/player/{next,previous}`).
//! Control requires Spotify Premium; Spotify answers 403 otherwise, which is
//! reported as a notice rather than as a broken connection.

use std::time::Duration;

use novabar_core::DataError;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::http::Body;
use crate::{Http, Secret};

pub const BASE: &str = "https://api.spotify.com";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub is_playing: bool,
    pub progress_ms: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifyData {
    /// `None` = nothing is playing on any device.
    pub track: Option<Track>,
    pub device: Option<String>,
    /// Outcome of a control command that Spotify refused.
    pub notice: Option<String>,
}

fn endpoint(command: &str) -> Option<(Method, &'static str)> {
    Some(match command {
        "play" => (Method::PUT, "/v1/me/player/play"),
        "pause" => (Method::PUT, "/v1/me/player/pause"),
        "next" => (Method::POST, "/v1/me/player/next"),
        "previous" => (Method::POST, "/v1/me/player/previous"),
        _ => return None,
    })
}

async fn control(http: &Http, base: &str, auth: &str, command: &str) -> Result<Option<String>, DataError> {
    let (method, path) = endpoint(command).ok_or_else(|| DataError::Invalid(format!("unknown command `{command}`")))?;
    let url = Url::parse(base).and_then(|b| b.join(path)).map_err(|e| DataError::Invalid(e.to_string()))?;
    let resp = http
        .inner()
        .request(method, url)
        .header("authorization", auth)
        .header("content-length", "0")
        .send()
        .await
        .map_err(crate::transport_error)?;
    Ok(match resp.status().as_u16() {
        200..=299 => None,
        401 => return Err(DataError::Unauthorized),
        403 => Some("Playback control needs Spotify Premium".into()),
        404 => Some("No active Spotify device".into()),
        _ => return Err(crate::check_status(resp).err().unwrap_or(DataError::Invalid("unexpected reply".into()))),
    })
}

pub async fn player(http: &Http, base: &str, token: &Secret, params: &serde_json::Value) -> Result<SpotifyData, DataError> {
    let auth = format!("Bearer {}", token.expose());
    let mut notice = None;
    if let Some(cmd) = params.get("command").and_then(|c| c.as_str()) {
        notice = control(http, base, &auth, cmd).await?;
        if notice.is_none() {
            // Give Spotify a moment so the state we read reflects the command.
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
    }
    let url = Url::parse(base).and_then(|b| b.join("/v1/me/player")).map_err(|e| DataError::Invalid(e.to_string()))?;
    let state = match http.send(Method::GET, url, &[("authorization", auth.as_str())]).await? {
        Body::Empty => return Ok(SpotifyData { track: None, device: None, notice }),
        Body::Json(v) => v,
    };
    let device = state.pointer("/device/name").and_then(|v| v.as_str()).map(str::to_owned);
    let item = state.get("item").filter(|i| !i.is_null());
    let track = item.map(|item| {
        let s = |p: &str| item.pointer(p).and_then(|v| v.as_str()).unwrap_or("").to_owned();
        // Tracks have artists + album; podcast episodes have a show.
        let artist = item
            .get("artists")
            .and_then(|a| a.as_array())
            .map(|a| a.iter().filter_map(|x| x.get("name")?.as_str()).collect::<Vec<_>>().join(", "))
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| s("/show/name"));
        Track {
            title: s("/name"),
            artist,
            album: s("/album/name"),
            is_playing: state.get("is_playing").and_then(|v| v.as_bool()).unwrap_or(false),
            progress_ms: state.get("progress_ms").and_then(|v| v.as_u64()).unwrap_or(0),
            duration_ms: item.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(0),
        }
    });
    Ok(SpotifyData { track, device, notice })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{self, Canned};

    const PLAYING: &str = r#"{"device":{"name":"Kitchen speaker","volume_percent":40},"is_playing":true,"progress_ms":61000,
        "item":{"name":"Song","duration_ms":200000,"artists":[{"name":"A"},{"name":"B"}],"album":{"name":"LP"}}}"#;

    #[tokio::test]
    async fn state_and_commands() {
        let (base, seen) = testserver::serve(vec![
            Canned::json("/v1/me/player/next", ""),
            Canned::status("/v1/me/player/pause", 403),
            Canned::json("/v1/me/player", PLAYING),
        ])
        .await;
        let http = testserver::client();
        let t = Secret::new("tok".into());
        let d = player(&http, &base, &t, &serde_json::Value::Null).await.unwrap();
        let tr = d.track.unwrap();
        assert_eq!((tr.title.as_str(), tr.artist.as_str(), tr.album.as_str()), ("Song", "A, B", "LP"));
        assert!(tr.is_playing && tr.progress_ms == 61000 && tr.duration_ms == 200000);
        assert_eq!(d.device.as_deref(), Some("Kitchen speaker"));

        let d = player(&http, &base, &t, &serde_json::json!({"command": "next"})).await.unwrap();
        assert_eq!(d.notice, None);
        assert!(seen.lock().unwrap().iter().any(|r| r.starts_with("POST /v1/me/player/next")));
        let d = player(&http, &base, &t, &serde_json::json!({"command": "pause"})).await.unwrap();
        assert_eq!(d.notice.as_deref(), Some("Playback control needs Spotify Premium"));
        assert!(player(&http, &base, &t, &serde_json::json!({"command": "rm -rf"})).await.is_err());
    }

    #[tokio::test]
    async fn nothing_playing_is_204() {
        let (base, _) = testserver::serve(vec![Canned { path_prefix: "/v1/me/player", status: 204, headers: vec![], body: String::new() }]).await;
        let d = player(&testserver::client(), &base, &Secret::new("t".into()), &serde_json::Value::Null).await.unwrap();
        assert_eq!(d, SpotifyData { track: None, device: None, notice: None });
    }
}
