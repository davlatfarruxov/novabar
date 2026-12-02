# Translating NovaBar

NovaBar's interface is available in **English, Uzbek (Latin) and Russian**.
It follows the Windows display language; users can switch any time in
*Customize → Settings → Appearance → Language*, without restarting.

## Files

One gettext catalog per language, shared by the Slint UI and the Rust code:

```
locales/uz/LC_MESSAGES/novabar-ui.po
locales/ru/LC_MESSAGES/novabar-ui.po
```

* `msgid` is the English text; `msgstr` the translation. An empty `msgstr`
  falls back to English.
* `{}` are placeholders filled in order. Keep the same number of them.
* Counts use plural forms (`msgid_plural`, `msgstr[0..]`): Russian has three
  (1 / 2–4 / 5+), Uzbek two.
* Month keys `of December` are the forms used after a day number ("2 декабря").
* Uzbek uses ʻ (U+02BB) in oʻ/gʻ and ʼ (U+02BC) for the apostrophe.

The catalogs are compiled into the app (Slint bundles them; `novabar-core`
embeds the same files), so nothing is loaded at run time.

## Checking

```
python3 tools/i18n/extract.py          # lists strings missing from each catalog
python3 tools/i18n/extract.py --check  # CI: fails if any are missing
```

The extractor collects `@tr("…")` from the `.slint` files and `t!`, `tn!`,
`tr(…)` plus static card text, widget names, descriptions and setting labels
from Rust. Proper names (GitHub, Spotify, …) are intentionally not translated.

## In code

```rust
use novabar_core::{t, tn};
let a = t!("Not available");                       // &'static str
let b = t!("{} of {}", used, total);               // String
let c = tn!("{} logical core", "{} logical cores", n);
```

Whole static strings in widget views (title, value, detail, headlines,
button labels) are translated automatically when they are shown, so widgets
only use `t!` for text they build with placeholders. User content (to-do
items, notes) is never translated.

The website (`tools/site/build.py`) reads the same catalogs for its live demo.
