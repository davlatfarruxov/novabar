fn main() {
    // Translations live in /locales/<lang>/LC_MESSAGES/novabar-ui.po and are
    // compiled into the binary. No context: the same catalog also serves the
    // Rust side (novabar-core::i18n), keyed by the English text only.
    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations("../../locales")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/dock.slint", config).expect("failed to compile Slint UI");
    println!("cargo:rerun-if-changed=../../locales");
}
