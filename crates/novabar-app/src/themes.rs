//! User themes: `*.json` files (same format as the built-ins in
//! `assets/themes`) in `<data dir>/themes`.

use std::path::{Path, PathBuf};

use novabar_core::Theme;

const MAX_THEME_FILE: u64 = 64 * 1024;
const MAX_THEMES: usize = 50;

pub fn themes_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("themes")
}

/// Load valid themes, sorted by name; invalid files are skipped and logged.
pub fn load(dir: &Path) -> Vec<Theme> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut themes: Vec<Theme> = Vec::new();
    for e in entries.filter_map(Result::ok).take(500) {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        if e.metadata().map(|m| m.len() > MAX_THEME_FILE).unwrap_or(true) {
            tracing::warn!(file = %path.display(), "theme file too large; skipped");
            continue;
        }
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Theme::from_json(&t).map_err(|e| e.to_string())) {
            Ok(mut t) => {
                t.name = t.name.trim().chars().take(40).collect();
                if t.name.is_empty() || matches!(t.name.as_str(), "System" | "Dark" | "Light") {
                    tracing::warn!(file = %path.display(), "theme needs a unique, non-reserved name; skipped");
                } else if !themes.iter().any(|x| x.name == t.name) {
                    themes.push(t);
                }
            }
            Err(e) => tracing::warn!(file = %path.display(), error = %e, "invalid theme file; skipped"),
        }
    }
    themes.sort_by_key(|t| t.name.to_lowercase());
    themes.truncate(MAX_THEMES);
    themes
}

/// Write an editable copy of `base` as a new theme file; returns its path.
pub fn create_from(dir: &Path, base: &Theme) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for n in 1..=99 {
        let name = if n == 1 { "My theme".to_owned() } else { format!("My theme {n}") };
        let path = dir.join(format!("{name}.json"));
        if path.exists() {
            continue;
        }
        let theme = Theme { name, ..base.clone() };
        let json = serde_json::to_string_pretty(&theme).map_err(std::io::Error::other)?;
        std::fs::write(&path, json + "\n")?;
        return Ok(path);
    }
    Err(std::io::Error::other("too many theme files"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_load_and_skip_invalid() {
        let dir = std::env::temp_dir().join(format!("novabar-themes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p1 = create_from(&dir, &Theme::nova_dark()).unwrap();
        let p2 = create_from(&dir, &Theme::nova_light()).unwrap();
        assert!(p1.ends_with("My theme.json") && p2.ends_with("My theme 2.json"));
        std::fs::write(dir.join("broken.json"), "{ not json").unwrap();
        std::fs::write(dir.join("reserved.json"), serde_json::to_string(&Theme { name: "Dark".into(), ..Theme::nova_dark() }).unwrap()).unwrap();
        std::fs::write(dir.join("notes.txt"), "ignored").unwrap();
        std::fs::write(dir.join("huge.json"), " ".repeat(70_000)).unwrap();
        let themes = load(&dir);
        assert_eq!(themes.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["My theme", "My theme 2"]);
        assert!(!themes[1].dark, "copied from the light theme");
        std::fs::remove_dir_all(&dir).ok();
        assert!(load(&dir).is_empty());
    }
}
