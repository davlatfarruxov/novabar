#!/usr/bin/env python3
"""Collect translatable strings and check the gettext catalogs.

    python3 tools/i18n/extract.py            # list msgids missing from each catalog
    python3 tools/i18n/extract.py --check    # exit 1 if any are missing (CI)
    python3 tools/i18n/extract.py --list     # print every msgid

Sources: `@tr("…")` in Slint files; `t!`, `tn!`, `tr(…)` and `tr_str`-translated
literals in Rust (widget names, descriptions, setting labels, static card text).
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LANGS = ["uz", "ru"]

def rust_literals(src):
    return re.findall(r'"((?:[^"\\]|\\.)*)"', src)

def non_test(src):
    return src.split("#[cfg(test)]")[0]

# Proper names that stay as they are in every language.
KEEP = {"Anthropic API", "OpenAI API", "Anthropic API Usage", "OpenAI API Usage", "DeepSeek", "DeepSeek Balance",
        "GitHub", "Gmail", "Google", "Spotify", "Pomodoro", "Git", "Intel ", "Intel(R) ", "{} {}", "{} task"}

ICON = re.compile(r"^[MmLlHhVvCcSsQqTtAaZz0-9 .,\-+e]+$")

def wanted(s):
    if not re.search(r"[a-z]{2}", s):
        return False                     # ids like "USD", numbers, symbols
    if ICON.match(s) or re.fullmatch(r"[a-z0-9_.#\-/:]+", s):
        return False                     # svg paths, ids, keys, paths
    if re.search(r"\{[a-z_][a-z_0-9.:]*\}|\{:[^}]*\}|\{[a-z_]+:", s):
        return False                     # Rust format captures (not user templates)
    if s.startswith(("http", "https", "application/", "text/")):
        return False
    return True

def collect():
    ids = set()
    for f in (ROOT / "crates/novabar-ui/ui").glob("*.slint"):
        ids.update(re.findall(r'@tr\("((?:[^"\\]|\\.)*)"', f.read_text()))
    # Explicit macro/function uses anywhere in Rust.
    for f in (ROOT / "crates").rglob("*.rs"):
        src = non_test(f.read_text())
        for m in re.finditer(r'\b(?:t!|tn!)\(\s*"((?:[^"\\]|\\.)*)"(?:\s*,\s*"((?:[^"\\]|\\.)*)")?', src):
            ids.add(m.group(1))
        for m in re.finditer(r'\btr\(\s*"((?:[^"\\]|\\.)*)"', src):
            ids.add(m.group(1))
        for m in re.finditer(r'\btr\(if [^{]+\{\s*"([^"]+)"\s*\}\s*else\s*\{\s*"([^"]+)"', src):
            ids.update(m.groups())
    # Widget crate: static card text, names, labels (translated at display time).
    skip_line = re.compile(r"\.expect\(|kind:|icon:|key:|provider:|secret:|instance_id|id: \"|tracing::|const [A-Z_]+: &str = \"M")
    for f in (ROOT / "crates/novabar-widgets/src").glob("*.rs"):
        for line in non_test(f.read_text()).splitlines():
            if line.strip().startswith("//") or skip_line.search(line):
                continue
            ids.update(s for s in rust_literals(line) if wanted(s))
    # Data that reaches the UI from other crates.
    for rel in ["crates/novabar-integrations/src/providers/weather.rs", "crates/novabar-core/src/format.rs",
                "crates/novabar-core/src/widget.rs", "crates/novabar-integrations/src/providers/uptime.rs"]:
        src = non_test((ROOT / rel).read_text())
        for line in src.splitlines():
            if "=> \"" in line or line.strip().startswith('"') or "label()" in line or "const " in line:
                ids.update(s for s in rust_literals(line) if wanted(s) or s in ("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"))
    # Network error texts that reach cards via DataError (novabar-integrations/src/http.rs).
    ids.update(["timed out", "can't connect", "too many redirects", "request failed", "response too large", "server error", "down"])
    for unit in ["B", "KB", "MB", "GB", "TB", "All", "AI"] + ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]:
        ids.add(unit)
    ids.discard("")
    return ids - KEEP

def po_ids(lang):
    path = ROOT / f"locales/{lang}/LC_MESSAGES/novabar-ui.po"
    text = path.read_text(encoding="utf-8")
    found = set()
    for block in re.split(r"\n\s*\n", text):
        m = re.search(r'^msgid "((?:[^"\\]|\\.)*)"((?:\n"(?:[^"\\]|\\.)*")*)', block, re.M)
        if not m:
            continue
        mid = m.group(1) + "".join(re.findall(r'"((?:[^"\\]|\\.)*)"', m.group(2)))
        strs = re.findall(r'msgstr(?:\[\d\])? "((?:[^"\\]|\\.)*)"', block)
        if mid and any(strs):
            found.add(mid)
            plural = re.search(r'^msgid_plural "((?:[^"\\]|\\.)*)"', block, re.M)
            if plural:
                found.add(plural.group(1))
    return found

def main():
    ids = collect()
    if "--list" in sys.argv:
        for i in sorted(ids):
            print(i)
        return
    missing_any = False
    for lang in LANGS:
        missing = sorted(ids - po_ids(lang))
        if missing:
            missing_any = True
            print(f"{lang}: {len(missing)} missing")
            for m in missing[:400]:
                print("   ", m)
    if "--check" in sys.argv and missing_any:
        sys.exit("translations missing (python3 tools/i18n/extract.py)")
    if not missing_any:
        print(f"all {len(ids)} strings translated in {', '.join(LANGS)}")

if __name__ == "__main__":
    main()
