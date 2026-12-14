pub mod legacy;

use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use studium_core::{
    Attachment, AttachmentId, AttachmentLinkMode, Item, ItemKind, LibraryCommand, LibraryId,
};
use studium_pdf::{PdfEngine, PdfiumEngine};
use studium_store::Store;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedPdfImport {
    pub path: PathBuf,
    pub title: String,
    pub author: Option<String>,
    pub content_hash: String,
    pub full_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PdfImportOutcome {
    Imported {
        parent_item: Item,
        attachment_item: Item,
        attachment: Attachment,
    },
    Duplicate {
        attachment: Attachment,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("fetch failed: {0}")]
    Fetch(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Core(#[from] studium_core::Error),
    #[error(transparent)]
    Store(#[from] studium_store::StoreError),
    #[error(transparent)]
    Format(#[from] studium_formats::FormatError),
}

pub fn prepare_pdf_import(path: &Path) -> Result<PreparedPdfImport, ImportError> {
    let metadata = studium_pdf::extract_document_metadata(path);
    let title = metadata
        .as_ref()
        .and_then(|(title, _)| title.clone())
        .unwrap_or_else(|| title_from_filename(path));
    let author = metadata.and_then(|(_, author)| author);
    Ok(PreparedPdfImport {
        path: path.to_path_buf(),
        title,
        author,
        content_hash: sha256_file(path)?,
        full_text: extract_pdf_text(path),
    })
}

pub fn persist_pdf_import(
    store: &mut Store,
    library: LibraryId,
    prepared: PreparedPdfImport,
) -> Result<PdfImportOutcome, ImportError> {
    if let Some(attachment) = store.attachment_by_hash(&prepared.content_hash)? {
        return Ok(PdfImportOutcome::Duplicate { attachment });
    }
    let mut parent_item = Item::new(library, ItemKind::Document);
    parent_item.set_field("title", prepared.title.clone())?;
    if let Some(text) = prepared.full_text {
        parent_item.set_field("_fullText", text)?;
    }
    if let Some(author) = &prepared.author {
        let names: Vec<&str> = author
            .split([';', '&'])
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .collect();
        for (order, name) in names.iter().enumerate() {
            let mut parts = name.rsplitn(2, ' ');
            let last = parts.next().unwrap_or("");
            let first = parts.next().unwrap_or("");
            parent_item
                .creators
                .push(studium_core::Creator::person(first, last, order as u32));
        }
    }
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", prepared.title.clone())?;
    let attachment = Attachment {
        id: AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_item.id),
        link_mode: AttachmentLinkMode::LinkedFile,
        content_type: "application/pdf".to_owned(),
        path: prepared.path.to_string_lossy().into_owned(),
        content_hash: Some(prepared.content_hash),
        title: prepared.title,
    };
    store.apply(LibraryCommand::CreateAttachment {
        parent_item: parent_item.clone(),
        attachment_item: attachment_item.clone(),
        attachment: attachment.clone(),
    })?;
    Ok(PdfImportOutcome::Imported {
        parent_item,
        attachment_item,
        attachment,
    })
}

/// Attach a prepared PDF beneath an existing parent item, returning the new
/// attachment item and attachment rows. The caller is responsible for
/// duplicate detection and for the parent already being persisted.
pub fn attach_pdf_to_item(
    store: &mut Store,
    parent_item: &Item,
    prepared: PreparedPdfImport,
) -> Result<(Item, Attachment), ImportError> {
    let mut attachment_item = Item::new(parent_item.library_id, ItemKind::Attachment);
    attachment_item.set_field("title", prepared.title.clone())?;
    let attachment = Attachment {
        id: AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_item.id),
        link_mode: AttachmentLinkMode::LinkedFile,
        content_type: "application/pdf".to_owned(),
        path: prepared.path.to_string_lossy().into_owned(),
        content_hash: Some(prepared.content_hash),
        title: prepared.title,
    };
    store.apply(LibraryCommand::CreateAttachment {
        parent_item: parent_item.clone(),
        attachment_item: attachment_item.clone(),
        attachment: attachment.clone(),
    })?;
    Ok((attachment_item, attachment))
}

/// Download a PDF to a target file path, returning the bytes length written.
pub fn download_pdf(url: &str, target: &Path) -> Result<u64, ImportError> {
    let bytes = ureq::get(url)
        .call()
        .map_err(|error| ImportError::Fetch(error.to_string()))?
        .into_body()
        .read_to_vec()
        .map_err(|error| ImportError::Fetch(error.to_string()))?;
    if bytes.len() < 5 || !bytes.starts_with(b"%PDF-") {
        return Err(ImportError::Fetch(format!(
            "{url} did not return a PDF document"
        )));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(target, &bytes)?;
    Ok(bytes.len() as u64)
}

/// Import an EPUB as a book item with metadata plus its attachment rows.
pub fn persist_epub_import(
    store: &mut Store,
    library: LibraryId,
    path: &Path,
) -> Result<PdfImportOutcome, ImportError> {
    let epub =
        studium_ebook::parse_epub(path).map_err(|error| ImportError::Fetch(error.to_string()))?;
    let hash = sha256_file(path)?;
    if let Some(attachment) = store.attachment_by_hash(&hash)? {
        return Ok(PdfImportOutcome::Duplicate { attachment });
    }
    let mut parent_item = studium_ebook::item_from_epub_metadata(library, &epub.metadata)?;
    if parent_item.fields.get("title").is_none() {
        parent_item.set_field("title", title_from_filename(path))?;
    }
    // index the full book text for search
    let full_text = epub
        .sections
        .iter()
        .map(|section| section.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    if !full_text.trim().is_empty() {
        parent_item.set_field("_fullText", full_text)?;
    }
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", parent_item.title())?;
    let attachment = Attachment {
        id: AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_item.id),
        link_mode: AttachmentLinkMode::LinkedFile,
        content_type: "application/epub+zip".to_owned(),
        path: path.to_string_lossy().into_owned(),
        content_hash: Some(hash),
        title: parent_item.title(),
    };
    store.apply(LibraryCommand::CreateAttachment {
        parent_item: parent_item.clone(),
        attachment_item: attachment_item.clone(),
        attachment: attachment.clone(),
    })?;
    Ok(PdfImportOutcome::Imported {
        parent_item,
        attachment_item,
        attachment,
    })
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub fn extract_pdf_text(path: &Path) -> Option<String> {
    const MAX_INDEXED_CHARS: usize = 2_000_000;

    let mut engine = PdfiumEngine;
    let page_count = engine.page_count(path).ok()?;
    let mut text = String::new();
    for page in 0..page_count {
        if text.len() >= MAX_INDEXED_CHARS {
            break;
        }
        if let Ok(page_text) = engine.extract_text(path, page) {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(&page_text);
        }
    }
    text.truncate(MAX_INDEXED_CHARS);
    (!text.trim().is_empty()).then_some(text)
}

fn title_from_filename(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Untitled")
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn prepare_pdf_import_prefers_embedded_metadata() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/metadata.pdf");
        let prepared = prepare_pdf_import(&path).expect("prepares");
        assert_eq!(prepared.title, "Embedded Title");
        assert_eq!(
            prepared.author.as_deref(),
            Some("Ada Lovelace; Charles Babbage")
        );
    }

    #[test]
    fn persist_pdf_import_creates_creators_from_metadata() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/metadata.pdf");
        let prepared = prepare_pdf_import(&path).expect("prepares");
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let outcome = persist_pdf_import(&mut store, library, prepared).expect("imports");
        let PdfImportOutcome::Imported { parent_item, .. } = outcome else {
            panic!("expected import");
        };
        assert_eq!(parent_item.creators.len(), 2);
        assert_eq!(parent_item.title(), "Embedded Title");
    }

    use super::*;

    #[test]
    fn mods_text_imports_with_duplicate_detection() {
        let xml = r#"<modsCollection xmlns="http://www.loc.gov/mods/v3">
  <mods>
    <titleInfo><title>Import target</title></titleInfo>
    <genre>article</genre>
    <originInfo><dateIssued>2021</dateIssued></originInfo>
    <identifier type="doi">10.5555/mods-test</identifier>
    <recordInfo><recordIdentifier>rec-1</recordIdentifier></recordInfo>
  </mods>
</modsCollection>"#;
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("test").unwrap();
        let (imported, duplicates) = import_mods_text(&mut store, library, xml).unwrap();
        assert_eq!((imported, duplicates), (1, 0));
        let items = store.list_items(100).unwrap();
        assert_eq!(
            items[0].fields.get("DOI").map(|v| v.as_text().to_owned()),
            Some("10.5555/mods-test".to_owned())
        );
        let (imported, duplicates) = import_mods_text(&mut store, library, xml).unwrap();
        assert_eq!((imported, duplicates), (0, 1), "record id dedupes");

        // auto-detection routes MODS XML through import_bibliographic_text
        let mut store2 = Store::in_memory().unwrap();
        let library2 = store2.ensure_library("test").unwrap();
        let outcome = import_bibliographic_text(&mut store2, library2, xml).unwrap();
        assert!(matches!(outcome, Some((BibliographicFormat::Mods, 1, 0))));
    }

    #[test]
    fn detect_isbn_validates_shapes() {
        assert_eq!(
            detect_isbn("978-0-13-468599-1"),
            Some("9780134685991".to_string())
        );
        assert_eq!(detect_isbn("0-13-468599-X"), Some("013468599X".to_string()));
        assert_eq!(
            detect_isbn("isbn:9780134685991"),
            Some("9780134685991".to_string())
        );
        assert_eq!(detect_isbn("0134685991"), None, "bare 10 digits stay PMIDs");
        assert_eq!(detect_isbn("10.1234/xyz"), None, "dois are not isbns");
        assert_eq!(detect_isbn("12345"), None);
    }

    #[test]
    fn openlibrary_book_converts_to_external_work() {
        let book = OpenLibraryBook {
            title: "The Rust Book".into(),
            authors: vec!["Ada Lovelace".into()],
            first_publish_year: Some(2023),
            publisher: Some("Press".into()),
            isbn: "9780134685991".into(),
        };
        let work = external_work_from_book(&book);
        assert_eq!(work.title, "The Rust Book");
        assert_eq!(work.work_type.as_deref(), Some("book"));
        assert_eq!(work.publication_year, Some(2023));
        assert_eq!(work.authorships, vec!["Ada Lovelace".to_string()]);
        assert_eq!(work.id, "isbn:9780134685991");
    }

    #[test]
    fn extracts_highwire_metadata() {
        let html = r#"<html><head>
<meta name="citation_title" content="Memory safety in practice">
<meta name="citation_author" content="Ada Lovelace">
<meta name="citation_author" content="Alan Turing">
<meta name="citation_doi" content="10.1234/test">
<meta name="citation_journal_title" content="Systems Journal">
<meta name="citation_publication_date" content="2024-01-15">
<meta name="citation_pdf_url" content="https://example.com/paper.pdf">
<meta name='citation_abstract' content='An abstract with &amp; entities'>
</head><body>page</body></html>"#;
        let meta = extract_webpage_metadata(html);
        assert_eq!(meta.title.as_deref(), Some("Memory safety in practice"));
        assert_eq!(meta.authors, vec!["Ada Lovelace", "Alan Turing"]);
        assert_eq!(meta.doi.as_deref(), Some("10.1234/test"));
        assert_eq!(meta.journal.as_deref(), Some("Systems Journal"));
        assert_eq!(
            meta.pdf_url.as_deref(),
            Some("https://example.com/paper.pdf")
        );
        assert_eq!(
            meta.abstract_text.as_deref(),
            Some("An abstract with & entities")
        );
        assert_eq!(meta.kind, Some(ItemKind::JournalArticle));
    }

    #[test]
    fn falls_back_to_dublin_core_and_opengraph() {
        let html = r#"<html><head>
<meta property="og:title" content="OG page">
<meta name="dc.creator" content="Grace Hopper">
<meta name="dc.description" content="DC abstract">
</head></html>"#;
        let meta = extract_webpage_metadata(html);
        assert_eq!(meta.title.as_deref(), Some("OG page"));
        assert_eq!(meta.authors, vec!["Grace Hopper"]);
        assert_eq!(meta.abstract_text.as_deref(), Some("DC abstract"));
        assert_eq!(meta.kind, None, "plain webpages stay webpages");
    }

    #[test]
    fn builds_items_from_metadata() {
        let meta = WebpageMetadata {
            title: Some("Paper".into()),
            authors: vec!["Ada Lovelace".into()],
            doi: Some("10.1/x".into()),
            journal: None,
            date: Some("2024".into()),
            pdf_url: None,
            abstract_text: None,
            kind: Some(ItemKind::JournalArticle),
        };
        let item = item_from_webpage_metadata(LibraryId::new(), "https://x", &meta).unwrap();
        assert_eq!(item.kind, ItemKind::JournalArticle);
        assert_eq!(item.creators.len(), 1);
        assert_eq!(item.creators[0].name.display(), "Lovelace, Ada");
    }

    #[test]
    fn import_persists_parent_child_and_detects_duplicate() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf");
        if !path.exists() || std::env::var("STUDIUM_PDFIUM_LIBRARY").is_err() {
            return;
        }
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let prepared = prepare_pdf_import(&path).unwrap();
        let outcome = persist_pdf_import(&mut store, library, prepared.clone()).unwrap();
        let PdfImportOutcome::Imported {
            parent_item,
            attachment_item,
            attachment,
        } = outcome
        else {
            panic!("first import should succeed");
        };
        assert_eq!(attachment.parent_item_id, Some(parent_item.id));
        assert_eq!(attachment.item_id, attachment_item.id);
        assert_eq!(
            store.child_item_links().unwrap()[0].child_item_id,
            attachment_item.id
        );
        assert!(matches!(
            persist_pdf_import(&mut store, library, prepared).unwrap(),
            PdfImportOutcome::Duplicate { .. }
        ));
    }
}

// ---------------------------------------------------------------------------
// Webpage metadata import (HighWire citation_*, Dublin Core, Open Graph)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WebpageMetadata {
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub doi: Option<String>,
    pub journal: Option<String>,
    pub date: Option<String>,
    pub pdf_url: Option<String>,
    pub abstract_text: Option<String>,
    pub kind: Option<ItemKind>,
}

/// Parse HTML attributes from a tag body into (lowercased name, value) pairs,
/// handling single/double quotes and attribute order.
fn parse_attributes(tag: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let bytes = tag.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' || bytes[i] == b'/' {
            break;
        }
        let start = i;
        while i < bytes.len() && bytes[i] != b'=' && !(bytes[i] as char).is_whitespace() {
            i += 1;
        }
        let name = tag[start..i].to_lowercase();
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            if !name.is_empty() {
                attrs.push((name, String::new()));
            }
            continue;
        }
        i += 1;
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote == b'"' || quote == b'\'' {
            i += 1;
            let value_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            attrs.push((name, tag[value_start..i].to_string()));
            i += 1;
        } else {
            let value_start = i;
            while i < bytes.len() && !(bytes[i] as char).is_whitespace() && bytes[i] != b'>' {
                i += 1;
            }
            attrs.push((name, tag[value_start..i].to_string()));
        }
    }
    attrs
}

fn decode_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&#x27;", "'")
}

/// Extract bibliographic metadata from a webpage's HTML head. HighWire
/// `citation_*` tags win, Dublin Core and Open Graph fill gaps.
pub fn extract_webpage_metadata(html: &str) -> WebpageMetadata {
    let mut meta = WebpageMetadata::default();
    let mut og_title = None::<String>;
    let mut dc = std::collections::BTreeMap::<String, Vec<String>>::new();
    let mut citation = std::collections::BTreeMap::<String, Vec<String>>::new();

    let lower = html.to_lowercase();
    let mut search_from = 0usize;
    while let Some(offset) = lower[search_from..].find("<meta") {
        let start = search_from + offset;
        let Some(end_offset) = lower[start..].find('>') else {
            break;
        };
        let tag = &html[start..start + end_offset + 1];
        search_from = start + end_offset + 1;
        let attrs = parse_attributes(&tag[5..tag.len().saturating_sub(1)]);
        let get = |key: &str| {
            attrs
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| decode_entities(value))
        };
        let name = get("name").unwrap_or_default().to_lowercase();
        let property = get("property").unwrap_or_default().to_lowercase();
        let content = get("content").unwrap_or_default();
        if content.is_empty() {
            continue;
        }
        if let Some(key) = name.strip_prefix("citation_") {
            citation
                .entry(key.to_string())
                .or_default()
                .push(content.clone());
        } else if let Some(key) = name.strip_prefix("dc.") {
            dc.entry(key.to_string()).or_default().push(content.clone());
        } else if property == "og:title" {
            og_title = Some(content.clone());
        }
    }

    let first = |key: &str| citation.get(key).and_then(|values| values.first()).cloned();
    meta.title = first("title").or_else(|| {
        dc.get("title")
            .and_then(|values| values.first())
            .cloned()
            .or(og_title)
    });
    meta.authors = citation
        .get("author")
        .cloned()
        .unwrap_or_else(|| dc.get("creator").cloned().unwrap_or_default());
    meta.doi = first("doi");
    meta.journal = first("journal_title").or_else(|| first("conference_title"));
    meta.date = first("publication_date")
        .or_else(|| first("online_date"))
        .or_else(|| first("date"));
    meta.pdf_url = first("pdf_url");
    meta.abstract_text = first("abstract").or_else(|| {
        dc.get("description")
            .and_then(|values| values.first())
            .cloned()
    });
    // JSON-LD scholarly objects fill remaining gaps (lower priority than citation_*)
    let ld = extract_json_ld_metadata(html);
    if meta.title.is_none() {
        meta.title = ld.title;
    }
    if meta.authors.is_empty() {
        meta.authors = ld.authors;
    }
    if meta.doi.is_none() {
        meta.doi = ld.doi;
    }
    if meta.journal.is_none() {
        meta.journal = ld.journal;
    }
    if meta.date.is_none() {
        meta.date = ld.date;
    }
    if meta.abstract_text.is_none() {
        meta.abstract_text = ld.abstract_text;
    }
    if first("journal_title").is_some() || first("doi").is_some() {
        meta.kind = Some(ItemKind::JournalArticle);
    } else if meta.kind.is_none() && (ld.scholarly || meta.doi.is_some()) {
        meta.kind = Some(ItemKind::JournalArticle);
    }
    meta
}

#[derive(Default)]
struct JsonLdMetadata {
    title: Option<String>,
    authors: Vec<String>,
    doi: Option<String>,
    journal: Option<String>,
    date: Option<String>,
    abstract_text: Option<String>,
    scholarly: bool,
}

/// Extract schema.org scholarly metadata from JSON-LD script blocks.
fn extract_json_ld_metadata(html: &str) -> JsonLdMetadata {
    let mut out = JsonLdMetadata::default();
    let lower = html.to_lowercase();
    let mut search_from = 0usize;
    while let Some(offset) = lower[search_from..].find("<script") {
        let start = search_from + offset;
        let Some(open_end) = lower[start..].find('>') else {
            break;
        };
        let open_tag = &lower[start..start + open_end + 1];
        if !open_tag.contains("ld+json") {
            search_from = start + open_end + 1;
            continue;
        }
        let content_start = start + open_end + 1;
        let Some(close) = lower[content_start..].find("</script") else {
            break;
        };
        let body = &html[content_start..content_start + close];
        search_from = content_start + close;
        let Ok(value) = serde_json::from_str::<serde_json::Value>(body.trim()) else {
            continue;
        };
        let mut objects = vec![&value];
        // unwrap @graph arrays and top-level arrays
        let mut queue: Vec<&serde_json::Value> = Vec::new();
        for object in objects.drain(..) {
            if let Some(graph) = object.get("@graph").and_then(|v| v.as_array()) {
                queue.extend(graph.iter());
            }
            if let Some(array) = object.as_array() {
                queue.extend(array.iter());
            }
            queue.push(object);
        }
        for object in queue {
            let types: Vec<String> = match object.get("@type") {
                Some(serde_json::Value::String(single)) => vec![single.to_lowercase()],
                Some(serde_json::Value::Array(multiple)) => multiple
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_lowercase))
                    .collect(),
                _ => continue,
            };
            let scholarly = types.iter().any(|kind| {
                kind.contains("scholarlyarticle")
                    || kind.contains("article")
                    || kind.contains("preprint")
                    || kind.contains("report")
                    || kind.contains("thesis")
            });
            if !scholarly {
                continue;
            }
            out.scholarly = true;
            if out.title.is_none() {
                out.title = object
                    .get("headline")
                    .or_else(|| object.get("name"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
            }
            if out.authors.is_empty() {
                let mut names = Vec::new();
                let mut collect = |author: &serde_json::Value| match author {
                    serde_json::Value::String(name) => names.push(name.clone()),
                    serde_json::Value::Object(_) => {
                        if let Some(name) = author.get("name").and_then(|v| v.as_str()) {
                            names.push(name.to_string());
                        } else {
                            let given = author
                                .get("givenName")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let family = author
                                .get("familyName")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let joined = format!("{given} {family}").trim().to_string();
                            if !joined.is_empty() {
                                names.push(joined);
                            }
                        }
                    }
                    _ => {}
                };
                match object.get("author") {
                    Some(serde_json::Value::Array(list)) => {
                        for author in list {
                            collect(author);
                        }
                    }
                    Some(single) => collect(single),
                    None => {}
                }
                out.authors = names;
            }
            if out.doi.is_none() {
                out.doi = object
                    .get("doi")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or_else(|| {
                        object.get("identifier").and_then(|identifier| {
                            if let Some(text) = identifier.as_str() {
                                return text
                                    .strip_prefix("https://doi.org/")
                                    .map(str::to_string)
                                    .or_else(|| text.starts_with("10.").then(|| text.to_string()));
                            }
                            let property_value = |entry: &serde_json::Value| {
                                let matches_type = entry
                                    .get("propertyID")
                                    .and_then(|v| v.as_str())
                                    .map(|kind| kind.eq_ignore_ascii_case("doi"))
                                    .unwrap_or(false);
                                if matches_type {
                                    entry
                                        .get("value")
                                        .and_then(|v| v.as_str())
                                        .map(str::to_string)
                                } else {
                                    None
                                }
                            };
                            if identifier.is_object() {
                                property_value(identifier)
                            } else {
                                identifier
                                    .as_array()
                                    .and_then(|list| list.iter().find_map(property_value))
                            }
                        })
                    });
            }
            if out.journal.is_none() {
                out.journal = object.get("isPartOf").and_then(|part| {
                    if let Some(name) = part.get("name").and_then(|v| v.as_str()) {
                        return Some(name.to_string());
                    }
                    part.as_str().map(str::to_string)
                });
            }
            if out.date.is_none() {
                out.date = object
                    .get("datePublished")
                    .or_else(|| object.get("dateCreated"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
            }
            if out.abstract_text.is_none() {
                out.abstract_text = object
                    .get("abstract")
                    .or_else(|| object.get("description"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
            }
        }
    }
    out
}

/// Split a display name into (first, last) using the final whitespace boundary.
fn split_full_name(name: &str) -> studium_core::CreatorName {
    let trimmed = name.trim();
    match trimmed.rsplit_once(char::is_whitespace) {
        Some((first, last)) if !first.trim().is_empty() => studium_core::CreatorName::Person {
            first: first.trim().to_string(),
            last: last.trim().to_string(),
        },
        _ => studium_core::CreatorName::Person {
            first: String::new(),
            last: trimmed.to_string(),
        },
    }
}

/// Build a library item from extracted webpage metadata.
pub fn item_from_webpage_metadata(
    library: LibraryId,
    url: &str,
    meta: &WebpageMetadata,
) -> studium_core::Result<Item> {
    let mut item = Item::new(library, meta.kind.unwrap_or(ItemKind::Webpage));
    if let Some(title) = &meta.title {
        item.set_field("title", title.clone())?;
    } else {
        item.set_field("title", url.to_string())?;
    }
    item.set_field("url", url.to_string())?;
    if let Some(doi) = &meta.doi {
        item.set_field("DOI", doi.clone())?;
    }
    if let Some(journal) = &meta.journal {
        item.set_field("publication", journal.clone())?;
    }
    if let Some(date) = &meta.date {
        item.set_field("date", date.clone())?;
    }
    if let Some(abstract_text) = &meta.abstract_text {
        item.set_field("abstract", abstract_text.clone())?;
    }
    for (order, author) in meta.authors.iter().enumerate() {
        item.creators.push(studium_core::Creator {
            name: split_full_name(author),
            role: studium_core::CreatorRole::Author,
            order: order as u32,
        });
    }
    Ok(item)
}

/// Fetch a webpage, returning its raw body alongside extracted bibliographic metadata.
/// Detect an ISBN-10/ISBN-13 in user input, returning the normalized digits.
pub fn detect_isbn(input: &str) -> Option<String> {
    let stripped: String = input
        .trim()
        .trim_start_matches("isbn:")
        .trim_start_matches("ISBN:")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if stripped.len() == 13
        && stripped.bytes().all(|b| b.is_ascii_digit())
        && (stripped.starts_with("978") || stripped.starts_with("979"))
    {
        return Some(stripped);
    }
    if stripped.len() == 10 {
        let (digits, check) = stripped.split_at(9);
        let well_formed = digits.bytes().all(|b| b.is_ascii_digit())
            && check
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b'X' || b == b'x');
        // All-digit 10-character input is ambiguous with PMIDs; require
        // unambiguous ISBN evidence (hyphens, X check digit, or a prefix).
        let unambiguous = input.contains('-')
            || check.eq_ignore_ascii_case("x")
            || input.to_ascii_lowercase().starts_with("isbn:");
        if well_formed && unambiguous {
            return Some(stripped.to_uppercase());
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenLibraryBook {
    pub title: String,
    pub authors: Vec<String>,
    pub first_publish_year: Option<i32>,
    pub publisher: Option<String>,
    pub isbn: String,
}

/// Fetch book metadata from an OpenLibrary-compatible search endpoint.
pub fn fetch_openlibrary_book(
    base_url: &str,
    isbn: &str,
) -> Result<Option<OpenLibraryBook>, ImportError> {
    let url = format!(
        "{}/search.json?isbn={isbn}&limit=1",
        base_url.trim_end_matches('/')
    );
    let body = ureq::get(&url)
        .call()
        .map_err(|error| ImportError::Fetch(error.to_string()))?
        .into_body()
        .read_to_string()
        .map_err(|error| ImportError::Fetch(error.to_string()))?;
    let json: serde_json::Value = serde_json::from_str(&body)
        .map_err(|error| ImportError::Fetch(format!("invalid JSON: {error}")))?;
    let doc = json
        .get("docs")
        .and_then(|docs| docs.as_array())
        .and_then(|docs| docs.first())
        .cloned();
    let Some(doc) = doc else {
        return Ok(None);
    };
    let title = doc
        .get("title")
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string();
    if title.is_empty() {
        return Ok(None);
    }
    let authors = doc
        .get("author_name")
        .and_then(|value| value.as_array())
        .map(|names| {
            names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let first_publish_year = doc
        .get("first_publish_year")
        .and_then(|value| value.as_i64())
        .map(|year| year as i32);
    let publisher = doc
        .get("publisher")
        .and_then(|value| value.as_array())
        .and_then(|names| names.first())
        .and_then(|name| name.as_str())
        .map(str::to_string);
    Ok(Some(OpenLibraryBook {
        title,
        authors,
        first_publish_year,
        publisher,
        isbn: isbn.to_string(),
    }))
}

/// Convert an OpenLibrary book into the shared external-work shape so the
/// standard item-creation path applies.
pub fn external_work_from_book(book: &OpenLibraryBook) -> studium_core::ExternalWork {
    studium_core::ExternalWork {
        id: format!("isbn:{}", book.isbn),
        title: book.title.clone(),
        doi: None,
        work_type: Some("book".to_string()),
        publication_year: book.first_publish_year,
        cited_by_count: 0,
        authorships: book.authors.clone(),
        topics: Vec::new(),
        referenced_work_ids: Vec::new(),
        is_retracted: false,
    }
}

pub fn fetch_webpage(url: &str) -> Result<(String, WebpageMetadata), ImportError> {
    let body = ureq::get(url)
        .call()
        .map_err(|error| ImportError::Fetch(error.to_string()))?
        .into_body()
        .read_to_string()
        .map_err(|error| ImportError::Fetch(error.to_string()))?;
    let meta = extract_webpage_metadata(&body);
    Ok((body, meta))
}

/// Fetch a webpage and extract its bibliographic metadata.
pub fn fetch_webpage_metadata(url: &str) -> Result<WebpageMetadata, ImportError> {
    fetch_webpage(url).map(|(_, meta)| meta)
}

/// Persist a webpage snapshot HTML file as an attachment beneath a bibliographic item.
pub fn persist_snapshot_attachment(
    store: &mut Store,
    parent_item: &Item,
    path: &Path,
    title: &str,
) -> Result<(Item, Attachment), ImportError> {
    let mut attachment_item = Item::new(parent_item.library_id, ItemKind::Attachment);
    attachment_item.set_field("title", title.to_string())?;
    let hash = sha256_file(path).ok();
    let attachment = Attachment {
        id: AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_item.id),
        link_mode: AttachmentLinkMode::LinkedFile,
        content_type: "text/html".to_owned(),
        path: path.to_string_lossy().into_owned(),
        content_hash: hash,
        title: title.to_owned(),
    };
    store.apply(LibraryCommand::CreateAttachment {
        parent_item: parent_item.clone(),
        attachment_item: attachment_item.clone(),
        attachment: attachment.clone(),
    })?;
    Ok((attachment_item, attachment))
}

#[cfg(test)]
mod json_ld_tests {
    use super::*;

    #[test]
    fn json_ld_scholarly_metadata_extracts() {
        let html = r#"<html><head>
        <script type="application/ld+json">
        {
          "@context": "https://schema.org",
          "@type": "ScholarlyArticle",
          "headline": "Attention mechanisms in practice",
          "author": [
            {"@type": "Person", "givenName": "Ashish", "familyName": "Vaswani"},
            {"@type": "Person", "name": "Noam Shazeer"}
          ],
          "datePublished": "2017-06-12",
          "isPartOf": {"@type": "Periodical", "name": "NeurIPS"},
          "identifier": {"@type": "PropertyValue", "propertyID": "doi", "value": "10.5555/3295222"},
          "abstract": "Dominant sequence transduction models..."
        }
        </script>
        </head><body></body></html>"#;
        let meta = extract_webpage_metadata(html);
        assert_eq!(
            meta.title.as_deref(),
            Some("Attention mechanisms in practice")
        );
        assert_eq!(meta.authors.len(), 2);
        assert_eq!(meta.authors[0], "Ashish Vaswani");
        assert_eq!(meta.authors[1], "Noam Shazeer");
        assert_eq!(meta.doi.as_deref(), Some("10.5555/3295222"));
        assert_eq!(meta.journal.as_deref(), Some("NeurIPS"));
        assert_eq!(meta.date.as_deref(), Some("2017-06-12"));
        assert!(meta.abstract_text.is_some());
        assert_eq!(meta.kind, Some(ItemKind::JournalArticle));
    }

    #[test]
    fn citation_meta_tags_still_win_over_json_ld() {
        let html = r#"<html><head>
        <meta name="citation_title" content="HighWire title"/>
        <script type="application/ld+json">
        {"@type": "ScholarlyArticle", "headline": "JSON-LD title"}
        </script>
        </head><body></body></html>"#;
        let meta = extract_webpage_metadata(html);
        assert_eq!(meta.title.as_deref(), Some("HighWire title"));
    }

    #[test]
    fn json_ld_graph_arrays_unwrap() {
        let html = r#"<html><head>
        <script type="application/ld+json">
        {"@context": "https://schema.org", "@graph": [
          {"@type": "WebPage", "name": "Wrapper"},
          {"@type": ["ScholarlyArticle"], "headline": "Graphed article", "author": {"name": "Single Author"}}
        ]}
        </script>
        </head><body></body></html>"#;
        let meta = extract_webpage_metadata(html);
        assert_eq!(meta.title.as_deref(), Some("Graphed article"));
        assert_eq!(meta.authors, vec!["Single Author".to_string()]);
    }
}

fn item_identity_fallback(item: &Item) -> String {
    format!(
        "{}|{}|{}",
        item.title().to_lowercase(),
        item.fields
            .get("date")
            .map(|value| value.as_text())
            .unwrap_or_default(),
        item.fields
            .get("DOI")
            .map(|value| value.as_text().to_lowercase())
            .unwrap_or_default()
    )
}

/// Import RIS entries from text, returning (imported, duplicates).
/// Import MODS XML records from text, returning (imported, duplicates).
pub fn import_mods_text(
    store: &mut Store,
    library: LibraryId,
    input: &str,
) -> Result<(usize, usize), ImportError> {
    let items = studium_formats::items_from_mods(library, input)?;
    let existing = store.list_items(100_000)?;
    let mut seen_ids = existing
        .iter()
        .filter_map(|item| item.fields.get("_modsId").map(|value| value.as_text()))
        .collect::<std::collections::BTreeSet<_>>();
    let mut seen_fallbacks = existing
        .iter()
        .map(item_identity_fallback)
        .collect::<std::collections::BTreeSet<_>>();
    let mut imported = 0usize;
    let mut duplicates = 0usize;
    for item in items {
        let duplicate = item
            .fields
            .get("_modsId")
            .map(|value| !seen_ids.insert(value.as_text()))
            .unwrap_or_else(|| !seen_fallbacks.insert(item_identity_fallback(&item)));
        if duplicate {
            duplicates += 1;
            continue;
        }
        store.apply(LibraryCommand::CreateItem { item })?;
        imported += 1;
    }
    Ok((imported, duplicates))
}

pub fn import_ris_text(
    store: &mut Store,
    library: LibraryId,
    input: &str,
) -> Result<(usize, usize), ImportError> {
    let entries = studium_formats::parse_ris(input)?;
    let existing = store.list_items(100_000)?;
    let mut seen_ids = existing
        .iter()
        .filter_map(|item| item.fields.get("_risId").map(|value| value.as_text()))
        .collect::<std::collections::BTreeSet<_>>();
    let mut seen_fallbacks = existing
        .iter()
        .map(item_identity_fallback)
        .collect::<std::collections::BTreeSet<_>>();
    let mut imported = 0usize;
    let mut duplicates = 0usize;
    for entry in &entries {
        let item = studium_formats::item_from_ris_entry(library, entry)?;
        let duplicate = item
            .fields
            .get("_risId")
            .map(|value| !seen_ids.insert(value.as_text()))
            .unwrap_or_else(|| !seen_fallbacks.insert(item_identity_fallback(&item)));
        if duplicate {
            duplicates += 1;
            continue;
        }
        store.apply(LibraryCommand::CreateItem { item })?;
        imported += 1;
    }
    Ok((imported, duplicates))
}

/// Import BibTeX entries from text, returning (imported, duplicates).
pub fn import_bibtex_text(
    store: &mut Store,
    library: LibraryId,
    input: &str,
) -> Result<(usize, usize), ImportError> {
    let entries = studium_formats::parse_bibtex(input)?;
    let mut seen_keys = store
        .list_items(100_000)?
        .iter()
        .filter_map(|item| item.fields.get("_bibtexKey").map(|value| value.as_text()))
        .collect::<std::collections::BTreeSet<_>>();
    let mut imported = 0usize;
    let mut duplicates = 0usize;
    for entry in &entries {
        if !seen_keys.insert(entry.key.clone()) {
            duplicates += 1;
            continue;
        }
        let item = studium_formats::item_from_bibtex_entry(library, entry)?;
        store.apply(LibraryCommand::CreateItem { item })?;
        imported += 1;
    }
    Ok((imported, duplicates))
}

/// Import CSL JSON items from text, returning (imported, duplicates); (0, 0) when
/// the text is not CSL JSON at all.
pub fn import_csl_json_text(
    store: &mut Store,
    library: LibraryId,
    input: &str,
) -> Result<(usize, usize), ImportError> {
    let entries = match studium_formats::parse_csl_json(input) {
        Ok(entries) => entries,
        Err(_) => return Ok((0, 0)),
    };
    if !entries.iter().any(|entry| !entry.item_type.is_empty()) {
        return Ok((0, 0));
    }
    let existing = store.list_items(100_000)?;
    let mut seen_ids = existing
        .iter()
        .filter_map(|item| item.fields.get("_cslId").map(|value| value.as_text()))
        .collect::<std::collections::BTreeSet<_>>();
    let mut seen_fallbacks = existing
        .iter()
        .map(item_identity_fallback)
        .collect::<std::collections::BTreeSet<_>>();
    let mut imported = 0usize;
    let mut duplicates = 0usize;
    for entry in &entries {
        let item = studium_formats::item_from_csl_item(library, entry)?;
        let fallback = item_identity_fallback(&item);
        let duplicate = item
            .fields
            .get("_cslId")
            .map(|value| !seen_ids.insert(value.as_text()))
            .unwrap_or_else(|| !seen_fallbacks.insert(fallback));
        if duplicate {
            duplicates += 1;
            continue;
        }
        store.apply(LibraryCommand::CreateItem { item })?;
        imported += 1;
    }
    Ok((imported, duplicates))
}

/// What a bibliographic text import detected, or why nothing matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BibliographicFormat {
    Ris,
    Bibtex,
    CslJson,
    Csv,
    Mods,
}

/// Detect and import bibliographic text (RIS, BibTeX or CSL JSON), returning the
/// detected format with (imported, duplicates). `Ok(None)` when the text matches
/// no supported bibliographic format.
pub fn import_bibliographic_text(
    store: &mut Store,
    library: LibraryId,
    input: &str,
) -> Result<Option<(BibliographicFormat, usize, usize)>, ImportError> {
    let trimmed = input.trim_start();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.starts_with('<') && trimmed.contains("<mods") {
        let (imported, duplicates) = import_mods_text(store, library, input)?;
        return Ok(Some((BibliographicFormat::Mods, imported, duplicates)));
    }
    if trimmed.starts_with("TY  -")
        || trimmed.contains(
            "
TY  -",
        )
    {
        let (imported, duplicates) = import_ris_text(store, library, input)?;
        return Ok(Some((BibliographicFormat::Ris, imported, duplicates)));
    }
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        let (imported, duplicates) = import_csl_json_text(store, library, input)?;
        if imported > 0 || duplicates > 0 {
            return Ok(Some((BibliographicFormat::CslJson, imported, duplicates)));
        }
    }
    if trimmed.starts_with('@') {
        let (imported, duplicates) = import_bibtex_text(store, library, input)?;
        if imported > 0 || duplicates > 0 {
            return Ok(Some((BibliographicFormat::Bibtex, imported, duplicates)));
        }
    }
    if trimmed.lines().next().is_some_and(|line| {
        line.split(',')
            .any(|cell| cell.trim().eq_ignore_ascii_case("title"))
    }) {
        let (imported, duplicates) = import_csv_text(store, library, input)?;
        if imported > 0 || duplicates > 0 {
            return Ok(Some((BibliographicFormat::Csv, imported, duplicates)));
        }
    }
    Ok(None)
}

/// Minimal RFC-4180-style CSV parsing: quoted fields, escaped quotes, commas.
fn parse_csv_rows(input: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = input.chars().peekable();
    let mut in_quotes = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else {
            match ch {
                '"' => in_quotes = true,
                ',' => {
                    row.push(field.trim().to_owned());
                    field.clear();
                }
                '\n' => {
                    row.push(field.trim().to_owned());
                    field.clear();
                    rows.push(row);
                    row = Vec::new();
                }
                '\r' => {}
                _ => field.push(ch),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field.trim().to_owned());
        rows.push(row);
    }
    rows
}

fn csv_header_index(header: &[String], names: &[&str]) -> Option<usize> {
    header.iter().position(|column| {
        let normalized = column.trim().to_lowercase().replace([' ', '_', '-'], "");
        names.iter().any(|name| normalized == *name)
    })
}

/// Import CSV rows with a header line as bibliographic items. Recognized columns:
/// title, author/creator, date/year, doi, publication/journal, url, abstract, tags
/// (semicolon-separated) and type/itemtype. Returns (imported, duplicates), or
/// `Ok((0, 0))` when the text has no usable header.
pub fn import_csv_text(
    store: &mut Store,
    library: LibraryId,
    input: &str,
) -> Result<(usize, usize), ImportError> {
    let rows = parse_csv_rows(input);
    let Some(header) = rows.first() else {
        return Ok((0, 0));
    };
    let Some(title_col) = csv_header_index(header, &["title"]) else {
        return Ok((0, 0));
    };
    let creator_col = csv_header_index(header, &["author", "authors", "creator", "creators"]);
    let date_col = csv_header_index(header, &["date", "year", "publicationyear"]);
    let doi_col = csv_header_index(header, &["doi"]);
    let publication_col = csv_header_index(header, &["publication", "journal", "publisher"]);
    let url_col = csv_header_index(header, &["url", "link"]);
    let abstract_col = csv_header_index(header, &["abstract", "abstractnote", "summary"]);
    let tags_col = csv_header_index(header, &["tags", "keywords"]);
    let type_col = csv_header_index(header, &["type", "itemtype", "kind"]);

    let cell = |row: &[String], col: Option<usize>| -> Option<String> {
        col.and_then(|index| row.get(index))
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    };

    let existing = store.list_items(100_000)?;
    let mut seen_fallbacks = existing
        .iter()
        .map(item_identity_fallback)
        .collect::<std::collections::BTreeSet<_>>();
    let mut imported = 0usize;
    let mut duplicates = 0usize;
    for row in rows.iter().skip(1) {
        let Some(title) = cell(row, Some(title_col)) else {
            continue;
        };
        let kind = match cell(row, type_col)
            .as_deref()
            .map(|value| value.to_lowercase())
        {
            Some(value) if value.contains("book") => ItemKind::Book,
            Some(value) if value.contains("report") => ItemKind::Report,
            Some(value) if value.contains("thesis") => ItemKind::Thesis,
            Some(value) if value.contains("conference") => ItemKind::ConferencePaper,
            Some(value) if value.contains("preprint") => ItemKind::Preprint,
            _ => ItemKind::JournalArticle,
        };
        let mut item = Item::new(library, kind);
        item.set_field("title", title.as_str())?;
        if let Some(date) = cell(row, date_col) {
            item.set_field("date", date.as_str())?;
        }
        if let Some(doi) = cell(row, doi_col) {
            item.set_field("DOI", doi.as_str())?;
        }
        if let Some(publication) = cell(row, publication_col) {
            item.set_field("publication", publication.as_str())?;
        }
        if let Some(url) = cell(row, url_col) {
            item.set_field("url", url.as_str())?;
        }
        if let Some(abstract_text) = cell(row, abstract_col) {
            item.set_field("abstract", abstract_text.as_str())?;
        }
        if let Some(creators) = cell(row, creator_col) {
            let mut order = 0u32;
            for name in creators
                .split(';')
                .map(str::trim)
                .filter(|name| !name.is_empty())
            {
                let (first, last) = if let Some((last, first)) = name.split_once(',') {
                    (first.trim().to_owned(), last.trim().to_owned())
                } else {
                    let mut parts = name.rsplitn(2, ' ');
                    let last = parts.next().unwrap_or_default().to_owned();
                    let first = parts.next().unwrap_or_default().to_owned();
                    (first, last)
                };
                item.creators
                    .push(studium_core::Creator::person(first, last, order));
                order += 1;
            }
        }
        if let Some(tags) = cell(row, tags_col) {
            item.tags = tags
                .split(';')
                .map(str::trim)
                .filter(|tag| !tag.is_empty())
                .map(str::to_owned)
                .collect();
        }
        if !seen_fallbacks.insert(item_identity_fallback(&item)) {
            duplicates += 1;
            continue;
        }
        store.apply(LibraryCommand::CreateItem { item })?;
        imported += 1;
    }
    Ok((imported, duplicates))
}
