//! Credential handling. Values are only ever held in [`Secret`], whose Debug
//! output is redacted so a stray `{:?}` can never log a key.

/// A credential value. Not `Display`, redacted `Debug`, not serializable.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// Credential names are fixed identifiers like `github_token`.
pub fn valid_secret_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Normalise a pasted key: trim, then reject empty, oversized, or anything
/// with whitespace/control characters (API keys never contain them; a paste
/// that does is almost certainly wrong and could smuggle header injection).
pub fn validate_secret_value(raw: &str) -> Result<String, &'static str> {
    let v = raw.trim();
    if v.is_empty() {
        return Err("key is empty");
    }
    if v.len() > 4096 {
        return Err("key is too long");
    }
    if v.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("key must not contain spaces or line breaks");
    }
    Ok(v.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_and_validates() {
        let s = Secret::new("sk-ant-admin-123".into());
        assert_eq!(format!("{s:?}"), "Secret(***)");
        assert_eq!(s.expose(), "sk-ant-admin-123");
        assert!(valid_secret_name("github_token"));
        assert!(!valid_secret_name("GitHub Token"));
        assert!(!valid_secret_name(""));
        assert_eq!(validate_secret_value("  ghp_abc \n"), Ok("ghp_abc".into()));
        assert!(validate_secret_value("a b").is_err());
        assert!(validate_secret_value("abc\r\nX-Evil: 1").is_err());
        assert!(validate_secret_value("   ").is_err());
    }
}
