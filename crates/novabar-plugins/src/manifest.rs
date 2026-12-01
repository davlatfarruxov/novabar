//! `plugin.json`: what a plugin is, which settings it has and which
//! capabilities it asks for. Everything here is untrusted input and is
//! validated before anything is registered.

use novabar_core::{WidgetCategory, WidgetSize};
use serde::Deserialize;

pub const MANIFEST_FILE: &str = "plugin.json";
pub const MODULE_FILE: &str = "widget.wasm";
const MAX_FIELDS: usize = 16;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Reverse-DNS style id, e.g. `example.moon-phase`. The widget kind is `plugin.<id>`.
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub category: Category,
    /// SVG path data (24x24 viewbox).
    pub icon: String,
    #[serde(default)]
    pub default_size: Size,
    /// Seconds between `update` events.
    #[serde(default = "default_update_secs")]
    pub update_secs: u64,
    #[serde(default)]
    pub config: Vec<FieldSpec>,
    #[serde(default)]
    pub permissions: Permissions,
}

fn default_update_secs() -> u64 {
    60
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Productivity,
    System,
    Ai,
    Developer,
    Media,
    Internet,
}

impl From<Category> for WidgetCategory {
    fn from(c: Category) -> Self {
        match c {
            Category::Productivity => WidgetCategory::Productivity,
            Category::System => WidgetCategory::System,
            Category::Ai => WidgetCategory::Ai,
            Category::Developer => WidgetCategory::Developer,
            Category::Media => WidgetCategory::Media,
            Category::Internet => WidgetCategory::Internet,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Small,
    #[default]
    Medium,
    Large,
}

impl From<Size> for WidgetSize {
    fn from(s: Size) -> Self {
        match s {
            Size::Small => WidgetSize::Small,
            Size::Medium => WidgetSize::Medium,
            Size::Large => WidgetSize::Large,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    /// Receive CPU / memory / network / battery / GPU readings with each update.
    #[serde(default)]
    pub system: bool,
    /// Hosts the plugin may ask NovaBar to GET JSON from (HTTPS only, exact names).
    #[serde(default)]
    pub http: Vec<String>,
}

// No `deny_unknown_fields` here: serde does not support it with `flatten`;
// the tagged `FieldKind` below rejects unknown keys instead.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FieldSpec {
    pub key: String,
    pub label: String,
    #[serde(flatten)]
    pub kind: FieldKind,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum FieldKind {
    Bool { default: bool },
    Choice { options: Vec<(String, String)>, default: String },
    Number { min: f64, max: f64, step: f64, default: f64 },
    Text { #[serde(default)] placeholder: String, max_len: usize, #[serde(default)] default: String },
}

#[derive(Debug, thiserror::Error, PartialEq)]
#[error("{0}")]
pub struct ManifestError(pub String);

fn bad(msg: impl Into<String>) -> ManifestError {
    ManifestError(msg.into())
}

fn plain(s: &str, field: &str, max: usize) -> Result<(), ManifestError> {
    if s.trim().is_empty() || s.chars().count() > max || s.chars().any(char::is_control) {
        return Err(bad(format!("`{field}` must be 1-{max} printable characters")));
    }
    Ok(())
}

/// SVG path data only: commands, digits, separators.
pub fn valid_icon(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 2000
        && path.chars().all(|c| "MmLlHhVvCcSsQqTtAaZz0123456789.,-+eE ".contains(c))
}

pub fn valid_host(h: &str) -> bool {
    let labels: Vec<&str> = h.split('.').collect();
    h.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && !labels.last().unwrap().bytes().all(|b| b.is_ascii_digit())
        && h != "localhost"
}

impl Manifest {
    pub fn parse(json: &str) -> Result<Self, ManifestError> {
        let m: Manifest = serde_json::from_str(json).map_err(|e| bad(format!("plugin.json: {e}")))?;
        m.validate()?;
        Ok(m)
    }

    pub fn kind(&self) -> String {
        format!("plugin.{}", self.id)
    }

    fn validate(&self) -> Result<(), ManifestError> {
        let id_ok = (3..=64).contains(&self.id.len())
            && self.id.contains('.')
            && self.id.split('.').all(|p| {
                !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            });
        if !id_ok {
            return Err(bad("`id` must look like `author.widget-name` (lowercase letters, digits, - and .)"));
        }
        plain(&self.name, "name", 40)?;
        plain(&self.version, "version", 20)?;
        plain(&self.author, "author", 60)?;
        plain(&self.description, "description", 300)?;
        if !valid_icon(&self.icon) {
            return Err(bad("`icon` must be SVG path data (24x24 viewbox), at most 2000 characters"));
        }
        if !(1..=86_400).contains(&self.update_secs) {
            return Err(bad("`update_secs` must be 1-86400"));
        }
        if self.permissions.http.len() > 4 {
            return Err(bad("at most 4 hosts in `permissions.http`"));
        }
        if let Some(h) = self.permissions.http.iter().find(|h| !valid_host(h)) {
            return Err(bad(format!("`{h}` is not a valid public host name")));
        }
        if self.config.len() > MAX_FIELDS {
            return Err(bad(format!("at most {MAX_FIELDS} settings")));
        }
        let mut keys = std::collections::HashSet::new();
        for f in &self.config {
            let key_ok = (1..=32).contains(&f.key.len()) && f.key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !key_ok || !keys.insert(f.key.as_str()) {
                return Err(bad(format!("setting key `{}` must be unique snake_case", f.key)));
            }
            plain(&f.label, "label", 40)?;
            match &f.kind {
                FieldKind::Bool { .. } => {}
                FieldKind::Choice { options, default } => {
                    if options.is_empty() || options.len() > 8 || !options.iter().any(|(v, _)| v == default) {
                        return Err(bad(format!("`{}`: 1-8 options and a default among them", f.key)));
                    }
                    for (v, l) in options {
                        plain(v, "option value", 32)?;
                        plain(l, "option label", 24)?;
                    }
                }
                FieldKind::Number { min, max, step, default } => {
                    let finite = [min, max, step, default].iter().all(|v| v.is_finite());
                    if !finite || min >= max || *step <= 0.0 || default < min || default > max {
                        return Err(bad(format!("`{}`: need min < max, step > 0, min ≤ default ≤ max", f.key)));
                    }
                }
                FieldKind::Text { placeholder, max_len, default } => {
                    if !(1..=200).contains(max_len) || default.chars().count() > *max_len || placeholder.chars().count() > 60 {
                        return Err(bad(format!("`{}`: max_len 1-200, default within it", f.key)));
                    }
                }
            }
        }
        Ok(())
    }

    /// Default configuration object.
    pub fn default_config(&self) -> serde_json::Map<String, serde_json::Value> {
        self.config
            .iter()
            .map(|f| {
                let v = match &f.kind {
                    FieldKind::Bool { default } => serde_json::json!(default),
                    FieldKind::Choice { default, .. } => serde_json::json!(default),
                    FieldKind::Number { default, .. } => serde_json::json!(default),
                    FieldKind::Text { default, .. } => serde_json::json!(default),
                };
                (f.key.clone(), v)
            })
            .collect()
    }

    /// Validate a stored/edited configuration against the schema; missing
    /// keys take their defaults, unknown keys and wrong types are rejected.
    pub fn check_config(&self, config: &serde_json::Value) -> Result<serde_json::Value, String> {
        let mut out = self.default_config();
        let given = match config {
            serde_json::Value::Null => return Ok(serde_json::Value::Object(out)),
            serde_json::Value::Object(m) => m,
            _ => return Err("settings must be an object".into()),
        };
        for (k, v) in given {
            let f = self.config.iter().find(|f| &f.key == k).ok_or_else(|| format!("unknown setting `{k}`"))?;
            let ok = match &f.kind {
                FieldKind::Bool { .. } => v.is_boolean(),
                FieldKind::Choice { options, .. } => v.as_str().is_some_and(|s| options.iter().any(|(o, _)| o == s)),
                FieldKind::Number { min, max, .. } => v.as_f64().is_some_and(|n| n >= *min && n <= *max),
                FieldKind::Text { max_len, .. } => {
                    v.as_str().is_some_and(|s| s.chars().count() <= *max_len && !s.chars().any(char::is_control))
                }
            };
            if !ok {
                return Err(format!("invalid value for `{}`", f.label));
            }
            out.insert(k.clone(), v.clone());
        }
        Ok(serde_json::Value::Object(out))
    }
}

#[cfg(test)]
pub(crate) mod tests_support {
    pub fn good() -> String {
        super::tests::GOOD.to_owned()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const GOOD: &str = r#"{
        "id": "example.moon-phase", "name": "Moon Phase", "version": "1.0.0", "author": "NovaBar examples",
        "description": "Phase of the moon.", "category": "productivity", "icon": "M12 3a9 9 0 1 0 0 18z",
        "update_secs": 600,
        "config": [
            {"key": "hemisphere", "label": "Hemisphere", "type": "choice", "options": [["north","North"],["south","South"]], "default": "north"},
            {"key": "decimals", "label": "Decimals", "type": "number", "min": 0, "max": 2, "step": 1, "default": 0}
        ],
        "permissions": {"system": false, "http": ["api.example.com"]}
    }"#;

    #[test]
    fn parses_and_checks_config() {
        let m = Manifest::parse(GOOD).unwrap();
        assert_eq!(m.kind(), "plugin.example.moon-phase");
        assert_eq!(m.check_config(&serde_json::Value::Null).unwrap(), serde_json::json!({"hemisphere": "north", "decimals": 0.0}));
        assert_eq!(m.check_config(&serde_json::json!({"hemisphere": "south"})).unwrap()["hemisphere"], "south");
        assert!(m.check_config(&serde_json::json!({"hemisphere": "east"})).is_err());
        assert!(m.check_config(&serde_json::json!({"decimals": 7})).is_err());
        assert!(m.check_config(&serde_json::json!({"other": 1})).is_err());
    }

    #[test]
    fn rejects_bad_manifests() {
        let with = |from: &str, to: &str| Manifest::parse(&GOOD.replace(from, to));
        assert!(with("example.moon-phase", "Moon Phase").is_err());
        assert!(with("example.moon-phase", "../etc").is_err());
        assert!(with("M12 3a9 9 0 1 0 0 18z", "<script>").is_err());
        assert!(with("api.example.com", "127.0.0.1").is_err());
        assert!(with("api.example.com", "localhost").is_err());
        assert!(with("api.example.com", "http://x.com").is_err());
        assert!(with("\"update_secs\": 600", "\"update_secs\": 0").is_err());
        assert!(with("\"default\": \"north\"", "\"default\": \"east\"").is_err());
        assert!(with("\"author\"", "\"evil\": 1, \"author\"").is_err(), "unknown keys rejected");
        assert!(valid_host("api.example.com") && !valid_host("example") && !valid_host("EXAMPLE.com"));
    }
}
