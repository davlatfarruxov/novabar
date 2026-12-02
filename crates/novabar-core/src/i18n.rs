//! Interface language.
//!
//! One gettext catalog per language, `locales/<lang>/LC_MESSAGES/novabar-ui.po`,
//! serves both the Slint UI (bundled by `novabar-ui/build.rs`) and Rust code
//! (embedded here). Keys are the English strings; a missing translation falls
//! back to English. Placeholders are `{}` in order, as in Slint's `@tr`.
//!
//! ```ignore
//! use novabar_core::i18n::{tr, trn};
//! let label = tr("Not available");
//! let cores = trn("{} logical core", "{} logical cores", 8).replace("{}", "8");
//! ```

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Uz,
    Ru,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::En, Lang::Uz, Lang::Ru];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Uz => "uz",
            Lang::Ru => "ru",
        }
    }

    /// The language's name in itself, for the language picker.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Uz => "O‘zbekcha",
            Lang::Ru => "Русский",
        }
    }

    /// Parse a code like "uz", "ru-RU" or "uz-Latn-UZ".
    pub fn from_code(code: &str) -> Option<Lang> {
        let primary = code.split(['-', '_', '.']).next()?.to_ascii_lowercase();
        match primary.as_str() {
            "en" => Some(Lang::En),
            "uz" => Some(Lang::Uz),
            "ru" => Some(Lang::Ru),
            _ => None,
        }
    }

    /// The OS display language if we have it, else English.
    pub fn system() -> Lang {
        sys_locale::get_locale().as_deref().and_then(Lang::from_code).unwrap_or(Lang::En)
    }

    /// Index of the plural form for `n` (matches the catalogs' Plural-Forms).
    fn plural_index(self, n: u64) -> usize {
        match self {
            Lang::En | Lang::Uz => usize::from(n != 1),
            Lang::Ru => {
                let (m10, m100) = (n % 10, n % 100);
                if m10 == 1 && m100 != 11 {
                    0
                } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                    1
                } else {
                    2
                }
            }
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set_lang(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::Uz,
        2 => Lang::Ru,
        _ => Lang::En,
    }
}

/// msgid -> forms (one entry for plain messages, several for plurals).
type Catalog = HashMap<&'static str, Vec<String>>;

const UZ_PO: &str = include_str!("../../../locales/uz/LC_MESSAGES/novabar-ui.po");
const RU_PO: &str = include_str!("../../../locales/ru/LC_MESSAGES/novabar-ui.po");

fn catalog(lang: Lang) -> Option<&'static Catalog> {
    static UZ: OnceLock<Catalog> = OnceLock::new();
    static RU: OnceLock<Catalog> = OnceLock::new();
    match lang {
        Lang::En => None,
        Lang::Uz => Some(UZ.get_or_init(|| parse_po(UZ_PO))),
        Lang::Ru => Some(RU.get_or_init(|| parse_po(RU_PO))),
    }
}

/// Unescape the inside of a PO string literal.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A small gettext PO parser: msgid / msgid_plural / msgstr / msgstr[n],
/// multi-line strings and comments. Entries with an empty translation are
/// skipped so they fall back to English.
pub fn parse_po(src: &'static str) -> Catalog {
    #[derive(PartialEq)]
    enum Field {
        None,
        Id,
        Plural,
        Str(usize),
    }
    fn quoted(rest: &str) -> &str {
        let r = rest.trim();
        r.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or("")
    }
    let mut out = Catalog::new();
    let (mut id, mut strs, mut field) = (String::new(), Vec::<String>::new(), Field::None);
    let mut flush = |id: &mut String, strs: &mut Vec<String>| {
        if !id.is_empty() && strs.iter().any(|s| !s.is_empty()) {
            let key: &'static str = Box::leak(std::mem::take(id).into_boxed_str());
            out.insert(key, std::mem::take(strs));
        }
        id.clear();
        strs.clear();
    };
    for line in src.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some(rest) = l.strip_prefix("msgid_plural ") {
            field = Field::Plural;
            let _ = quoted(rest);
        } else if let Some(rest) = l.strip_prefix("msgid ") {
            flush(&mut id, &mut strs);
            id = unescape(quoted(rest));
            field = Field::Id;
        } else if let Some(rest) = l.strip_prefix("msgstr[") {
            let (n, rest) = rest.split_once(']').unwrap_or(("0", ""));
            let n: usize = n.parse().unwrap_or(0);
            if strs.len() <= n {
                strs.resize(n + 1, String::new());
            }
            strs[n] = unescape(quoted(rest));
            field = Field::Str(n);
        } else if let Some(rest) = l.strip_prefix("msgstr ") {
            strs = vec![unescape(quoted(rest))];
            field = Field::Str(0);
        } else if l.starts_with('"') {
            let piece = unescape(quoted(l));
            match field {
                Field::Id => id.push_str(&piece),
                Field::Str(n) => strs[n].push_str(&piece),
                Field::Plural | Field::None => {}
            }
        }
    }
    flush(&mut id, &mut strs);
    out
}

/// Translate `en` into the current language (English if untranslated).
pub fn tr(en: &'static str) -> &'static str {
    match catalog(lang()).and_then(|c| c.get(en)).and_then(|f| f.first()) {
        Some(s) if !s.is_empty() => s.as_str(),
        _ => en,
    }
}

/// Like [`tr`] for strings that are not `'static` (e.g. labels passed through).
pub fn tr_str(en: &str) -> &str {
    match catalog(lang()).and_then(|c| c.get(en)).and_then(|f| f.first()) {
        Some(s) if !s.is_empty() => s.as_str(),
        _ => en,
    }
}

/// Plural-aware translation; `one` is the catalog key.
pub fn trn(one: &'static str, other: &'static str, n: u64) -> &'static str {
    let lang = lang();
    if let Some(forms) = catalog(lang).and_then(|c| c.get(one)) {
        let i = lang.plural_index(n).min(forms.len().saturating_sub(1));
        if let Some(s) = forms.get(i).filter(|s| !s.is_empty()) {
            return s.as_str();
        }
    }
    if n == 1 {
        one
    } else {
        other
    }
}

/// Replace each `{}` in `template` with the next argument.
pub fn fill(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut args = args.iter();
    let mut rest = template;
    while let Some(i) = rest.find("{}") {
        out.push_str(&rest[..i]);
        match args.next() {
            Some(a) => out.push_str(&a.to_string()),
            None => out.push_str("{}"),
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

/// `t!("{} of {}", a, b)`: translate the template, then fill the placeholders.
#[macro_export]
macro_rules! t {
    ($en:literal) => { $crate::i18n::tr($en) };
    ($en:literal, $($arg:expr),+ $(,)?) => {
        $crate::i18n::fill($crate::i18n::tr($en), &[$(&$arg as &dyn ::std::fmt::Display),+])
    };
}

/// `tn!("{} task", "{} tasks", n)`: plural form chosen by `n`, `{}` filled with `n`.
#[macro_export]
macro_rules! tn {
    ($one:literal, $other:literal, $n:expr) => {{
        let n = $n;
        $crate::i18n::fill($crate::i18n::trn($one, $other, n as u64), &[&n as &dyn ::std::fmt::Display])
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    const PO: &str = r#"
msgid ""
msgstr "Plural-Forms: nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);\n"

# comment
msgid "Not available"
msgstr "Недоступно"

msgid "{} task"
msgid_plural "{} tasks"
msgstr[0] "{} задача"
msgstr[1] "{} задачи"
msgstr[2] "{} задач"

msgid "Untranslated"
msgstr ""

msgid "Long "
"line"
msgstr "Длинная "
"строка \"в кавычках\""
"#;

    #[test]
    fn parses_po() {
        let c = parse_po(PO);
        assert_eq!(c["Not available"], vec!["Недоступно"]);
        assert_eq!(c["{} task"].len(), 3);
        assert!(!c.contains_key("Untranslated"), "empty translations fall back");
        assert_eq!(c["Long line"], vec!["Длинная строка \"в кавычках\""]);
        assert!(!c.contains_key(""), "header is not a message");
    }

    #[test]
    fn russian_plurals() {
        let forms: Vec<usize> = [1, 2, 4, 5, 11, 12, 21, 22, 25, 101, 111].iter().map(|&n| Lang::Ru.plural_index(n)).collect();
        assert_eq!(forms, [0, 1, 1, 2, 2, 2, 0, 1, 2, 0, 2]);
        assert_eq!(Lang::En.plural_index(1), 0);
        assert_eq!(Lang::Uz.plural_index(3), 1);
    }

    #[test]
    fn codes_and_fill() {
        assert_eq!(Lang::from_code("uz-Latn-UZ"), Some(Lang::Uz));
        assert_eq!(Lang::from_code("ru_RU.UTF-8"), Some(Lang::Ru));
        assert_eq!(Lang::from_code("de-DE"), None);
        assert_eq!(fill("{} of {}", &[&3, &"5 GB"]), "3 of 5 GB");
        assert_eq!(fill("{} left", &[]), "{} left");
    }

    #[test]
    fn english_is_the_fallback() {
        set_lang(Lang::En);
        assert_eq!(tr("Not available"), "Not available");
        assert_eq!(tn!("{} task", "{} tasks", 3), "3 tasks");
        assert_eq!(tn!("{} task", "{} tasks", 1), "1 task");
    }
}
