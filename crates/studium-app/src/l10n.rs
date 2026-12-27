pub(crate) mod i18n_catalog {
    #![allow(dead_code)]
    include!(concat!(env!("OUT_DIR"), "/i18n.rs"));
}

pub(crate) static I18N: rune_i18n::I18n = rune_i18n::I18n::new(&i18n_catalog::CATALOG);

/// The current locale's message for an extracted literal. Build-time checks in
/// `build.rs` guarantee every wrapped literal exists in the source catalog, and
/// untranslated locales fall back to the English source through the catalog's
/// locale chain.
pub(crate) fn tr(label: &'static str) -> &'static str {
    I18N.text(rune_i18n::Key::named(&i18n_catalog::KEYS, label))
}

/// Format a count with the locale's singular/plural noun (for example
/// `1 item` / `2 items` and `1 Eintrag` / `2 Einträge`).
pub(crate) fn count_items(count: usize) -> String {
    let noun = if count == 1 { tr("item") } else { tr("items") };
    format!("{count} {noun}")
}

pub(crate) fn selected_items(count: usize) -> String {
    format!("{} {}", tr("Selected"), count_items(count))
}

pub(crate) fn negotiate_system_locale() {
    let languages = rune_i18n::system_languages();
    let tags: Vec<&str> = languages.iter().map(String::as_str).collect();
    let index = I18N.negotiate(tags);
    I18N.set_locale(index);
}
