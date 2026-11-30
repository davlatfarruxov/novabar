//! Theme definitions.
//!
//! Built-in themes live as JSON in `assets/themes/` and are embedded at compile
//! time, so the same format is used for user themes later.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// An sRGB color with alpha, written as `#RRGGBB` or `#RRGGBBAA` in JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        let hex = s.strip_prefix('#').ok_or_else(|| format!("color `{s}` must start with #"))?;
        if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("color `{s}` must be #RRGGBB or #RRGGBBAA"));
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string());
        Ok(Self {
            r: byte(0)?,
            g: byte(2)?,
            b: byte(4)?,
            a: if hex.len() == 8 { byte(6)? } else { 255 },
        })
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
    }
}

impl Serialize for Rgba {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgba::parse(&s).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub dark: bool,
    /// Glass body of the dock.
    pub surface: Rgba,
    /// Cards inside the expanded dock.
    pub surface_raised: Rgba,
    /// Hairline border around the glass.
    pub border: Rgba,
    /// Top-edge specular highlight.
    pub highlight: Rgba,
    pub shadow: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    pub accent_alt: Rgba,
    pub warning: Rgba,
    pub critical: Rgba,
    pub track: Rgba,
}

const DARK_JSON: &str = include_str!("../../../assets/themes/nova-dark.json");
const LIGHT_JSON: &str = include_str!("../../../assets/themes/nova-light.json");

impl Theme {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn nova_dark() -> Self {
        Self::from_json(DARK_JSON).expect("embedded nova-dark theme is valid")
    }

    pub fn nova_light() -> Self {
        Self::from_json(LIGHT_JSON).expect("embedded nova-light theme is valid")
    }

    pub fn for_dark_mode(dark: bool) -> Self {
        if dark {
            Self::nova_dark()
        } else {
            Self::nova_light()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colors() {
        assert_eq!(Rgba::parse("#ff8000").unwrap(), Rgba::new(255, 128, 0, 255));
        assert_eq!(Rgba::parse("#ff800080").unwrap(), Rgba::new(255, 128, 0, 128));
        assert!(Rgba::parse("ff8000").is_err());
        assert!(Rgba::parse("#ff80").is_err());
        assert!(Rgba::parse("#gg8000").is_err());
        assert_eq!(Rgba::new(1, 2, 3, 4).to_hex(), "#01020304");
    }

    #[test]
    fn builtin_themes_load() {
        let d = Theme::nova_dark();
        let l = Theme::nova_light();
        assert!(d.dark && !l.dark);
        assert!(d.surface.a < 255, "glass surface must be translucent");
        let json = serde_json::to_string(&d).unwrap();
        assert_eq!(Theme::from_json(&json).unwrap(), d);
    }
}
