//! Friendly names for media-session source apps.

/// Turn a session's source identifier (an exe name or an AppUserModelID) into
/// a short display name: `"Spotify.exe"` → `"Spotify"`,
/// `"Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"` → `"Media Player"`.
pub fn app_display_name(source: &str) -> String {
    let base = source
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(source)
        .split('!')
        .next()
        .unwrap_or(source);
    let base = base.split('_').next().unwrap_or(base);
    let base = base.strip_suffix(".exe").or_else(|| base.strip_suffix(".EXE")).unwrap_or(base);
    let known = match base.to_ascii_lowercase().as_str() {
        "spotify" | "spotifyab.spotifymusic" => Some("Spotify"),
        "chrome" => Some("Chrome"),
        "msedge" => Some("Edge"),
        "firefox" | "mozilla.firefox" => Some("Firefox"),
        "microsoft.zunemusic" | "microsoft.media.player" => Some("Media Player"),
        "vlc" => Some("VLC"),
        "brave" => Some("Brave"),
        "opera" => Some("Opera"),
        _ => None,
    };
    if let Some(k) = known {
        return k.to_owned();
    }
    // "Vendor.Product" -> "Product"
    base.rsplit('.').next().filter(|s| !s.is_empty()).unwrap_or(base).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendly_names() {
        assert_eq!(app_display_name("Spotify.exe"), "Spotify");
        assert_eq!(app_display_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "Spotify");
        assert_eq!(app_display_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), "Media Player");
        assert_eq!(app_display_name("MSEdge"), "Edge");
        assert_eq!(app_display_name("C:\\Apps\\foobar2000.exe"), "foobar2000");
        assert_eq!(app_display_name("Contoso.Tunes_abc!App"), "Tunes");
        assert_eq!(app_display_name(""), "");
    }
}
