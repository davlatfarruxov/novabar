NovaBar uses the system UI font (Segoe UI Variable on Windows 11, Segoe UI on
Windows 10). Inter (Regular, SemiBold, Bold) is bundled as a fallback so the
dock always has a font — e.g. on stripped-down Windows installs, under Wine,
or when the font cache is broken. It is embedded into the binary through the
`import` statements in `crates/novabar-ui/ui/theme.slint`.

Inter © The Inter Project Authors, SIL Open Font License 1.1 — see
`LICENSE-Inter.txt`.
