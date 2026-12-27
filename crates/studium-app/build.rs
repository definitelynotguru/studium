fn main() {
    let dir = std::path::Path::new("i18n");
    // Compile-time enforcement: every `tr("…")` literal in the sources must
    // exist in the source-locale catalog, so an extraction miss fails the
    // build instead of panicking at runtime.
    let mut source = String::new();
    let mut entries: Vec<_> = std::fs::read_dir("src")
        .expect("read src")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    entries.sort();
    for path in entries {
        println!("cargo:rerun-if-changed={}", path.display());
        source.push_str(&std::fs::read_to_string(&path).expect("read source"));
        source.push('\n');
    }
    println!("cargo:rerun-if-changed=src");
    let catalog_json = std::fs::read_to_string(dir.join("app/en.json")).expect("read en.json");
    println!("cargo:rerun-if-changed=i18n/app/en.json");
    let mut missing = Vec::new();
    let bytes = source.as_bytes();
    let mut offset = 0usize;
    while let Some(found) = source[offset..].find("tr(\"") {
        let start = offset + found;
        // `tr` must be a standalone identifier, not the tail of push_str etc.
        let preceded_by_ident =
            start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
        offset = start + 4;
        if preceded_by_ident {
            continue;
        }
        let rest = &source[offset..];
        if let Some(end) = rest.find('\"') {
            let key = &rest[..end];
            // keys with escapes or placeholders are not plain literals; the
            // flat en.json object stores them quoted exactly as written
            let needle = format!("\"{}\"", key);
            if !key.contains('{') && !key.contains('\\') && !catalog_json.contains(&needle) {
                missing.push(key.to_owned());
            }
        }
    }
    missing.sort();
    missing.dedup();
    assert!(
        missing.is_empty(),
        "i18n keys missing from i18n/app/en.json: {missing:?}"
    );
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    rune_i18n::codegen::generate(dir, &out).expect("generate i18n catalog");
}
