//! EPUB parsing: container, package metadata, spine extraction and HTML-to-text.

use std::io::Read;
use std::path::Path;
use studium_core::{Creator, CreatorName, CreatorRole, Item, ItemKind, LibraryId};

#[derive(Debug, thiserror::Error)]
pub enum EpubError {
    #[error("not a readable epub archive: {0}")]
    Archive(String),
    #[error("epub container is missing a package document")]
    MissingPackage,
    #[error("epub package document is malformed: {0}")]
    Malformed(String),
    #[error(transparent)]
    Core(#[from] studium_core::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EpubMetadata {
    pub title: Option<String>,
    pub creators: Vec<String>,
    pub language: Option<String>,
    pub date: Option<String>,
    pub identifier: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpubSection {
    pub order: usize,
    pub href: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Epub {
    pub metadata: EpubMetadata,
    pub sections: Vec<EpubSection>,
}

fn read_entry(
    archive: &mut zip::ZipArchive<std::fs::File>,
    name: &str,
) -> Result<String, EpubError> {
    let mut file = archive
        .by_name(name)
        .map_err(|_| EpubError::Malformed(format!("missing archive entry {name}")))?;
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|error| EpubError::Malformed(error.to_string()))?;
    Ok(text)
}

/// Extract the text content of the first element with the given local name.
fn element_text(xml: &str, local: &str) -> Option<String> {
    let open_a = format!("<{local}>");
    let open_b = format!("<{local} ");
    let mut search = 0usize;
    while search < xml.len() {
        let start = xml[search..]
            .find(&open_a)
            .map(|i| i + open_a.len())
            .or_else(|| {
                xml[search..].find(&open_b).map(|i| {
                    // skip attributes to the closing angle bracket
                    let tag_start = search + i;
                    let inner = xml[tag_start..].find('>').map(|gt| gt + 1).unwrap_or(0);
                    i + inner
                })
            })?;
        let content_start = search + start;
        let close = format!("</{local}>");
        // handle namespaced closes like </dc:title> by searching the bare close too
        let end = xml[content_start..].find(&close).map(|i| content_start + i);
        if let Some(end) = end {
            let text = xml[content_start..end].trim().to_string();
            if !text.is_empty() {
                return Some(text);
            }
            search = end + close.len();
        } else {
            return None;
        }
    }
    None
}

/// Every text block of elements with the given local name (e.g. dc:creator).
fn element_texts(xml: &str, local: &str) -> Vec<String> {
    let mut results = Vec::new();
    let mut rest = xml;
    loop {
        let open_a = format!("<{local}>");
        let open_b = format!("<{local} ");
        let (pos, skip) = match (rest.find(&open_a), rest.find(&open_b)) {
            (Some(a), Some(b)) => {
                if a < b {
                    (a, open_a.len())
                } else {
                    let gt = rest[b..].find('>').map(|i| i + 1).unwrap_or(0);
                    (b, gt + open_b.len() - 1)
                }
            }
            (Some(a), None) => (a, open_a.len()),
            (None, Some(b)) => {
                let gt = rest[b..].find('>').map(|i| i + 1).unwrap_or(0);
                (b, gt + open_b.len() - 1)
            }
            (None, None) => break,
        };
        let content_start = pos + skip;
        let close = format!("</{local}>");
        if let Some(end) = rest[content_start..].find(&close) {
            let text = rest[content_start..content_start + end].trim().to_string();
            if !text.is_empty() {
                results.push(text);
            }
            rest = &rest[content_start + end + close.len()..];
        } else {
            break;
        }
    }
    results
}

/// Find attribute values for elements matching a local tag name.
fn element_attr(xml: &str, local: &str, attr: &str) -> Vec<(String, String)> {
    // returns (attribute value, whole tag) pairs
    let mut results = Vec::new();
    let mut rest = xml;
    let open = format!("<{local} ");
    while let Some(pos) = rest.find(&open) {
        let after = &rest[pos..];
        let Some(end) = after.find('>') else { break };
        let tag = &after[..end + 1];
        let attr_pattern = format!("{attr}=\"");
        if let Some(attr_pos) = tag.find(&attr_pattern) {
            let value_start = attr_pos + attr_pattern.len();
            if let Some(close) = tag[value_start..].find('"') {
                results.push((
                    tag[value_start..value_start + close].to_string(),
                    tag.to_string(),
                ));
            }
        }
        rest = &rest[pos + open.len()..];
    }
    results
}

fn attr_of(tag: &str, attr: &str) -> Option<String> {
    let pattern = format!("{attr}=\"");
    let start = tag.find(&pattern)? + pattern.len();
    let end = tag[start..].find('"')?;
    Some(tag[start..start + end].to_string())
}

/// Convert XHTML into plain text with paragraph structure preserved.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut stripped = html.to_string();
    // drop script/style/head blocks entirely
    loop {
        let lower = stripped.to_lowercase();
        let mut cut = None;
        for (tag, close_tag) in [
            ("<script", "</script>"),
            ("<style", "</style>"),
            ("<head", "</head>"),
        ] {
            if let Some(start) = lower.find(tag) {
                if let Some(end) = lower[start..].find(close_tag) {
                    cut = Some((start, start + end + close_tag.len()));
                    break;
                }
            }
        }
        match cut {
            Some((start, end)) => {
                stripped = format!("{}{}", &stripped[..start], &stripped[end..]);
            }
            None => break,
        }
    }
    let rest = stripped.as_str();
    let mut i = 0;
    let bytes = rest.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let end = rest[i..].find('>').map(|e| i + e + 1).unwrap_or(rest.len());
            let tag = rest[i + 1..end.saturating_sub(1).max(i + 1)].to_lowercase();
            let name = tag
                .trim_start_matches('/')
                .split([' ', '/'])
                .next()
                .unwrap_or("");
            if matches!(
                name,
                "p" | "div"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "li"
                    | "blockquote"
                    | "section"
                    | "br"
            ) {
                if !out.ends_with("\n\n") && !out.is_empty() {
                    if out.ends_with('\n') {
                        out.push('\n');
                    } else {
                        out.push_str("\n\n");
                    }
                }
            }
            i = end;
        } else if bytes[i] == b'&' {
            let end = rest[i..].find(';').map(|e| i + e + 1).unwrap_or(i + 1);
            let entity = &rest[i..end];
            let decoded = match entity {
                "&amp;" => "&",
                "&lt;" => "<",
                "&gt;" => ">",
                "&quot;" => "\"",
                "&apos;" | "&#39;" | "&#x27;" => "'",
                "&nbsp;" => " ",
                _ => entity,
            };
            out.push_str(decoded);
            i = end;
        } else {
            let ch_len = utf8_len(bytes[i]);
            out.push_str(&rest[i..(i + ch_len).min(rest.len())]);
            i += ch_len;
        }
    }
    // collapse runs of whitespace within lines but keep paragraph breaks
    let mut collapsed = String::with_capacity(out.len());
    let mut pending_newlines = 0;
    let mut pending_spaces = false;
    for ch in out.chars() {
        if ch == '\n' {
            pending_newlines += 1;
            pending_spaces = false;
        } else if ch.is_whitespace() {
            pending_spaces = true;
        } else {
            if pending_newlines >= 2 {
                collapsed.push_str("\n\n");
            } else if pending_newlines == 1 || pending_spaces {
                if !collapsed.is_empty() {
                    collapsed.push(' ');
                }
            }
            pending_newlines = 0;
            pending_spaces = false;
            collapsed.push(ch);
        }
    }
    collapsed.trim().to_string()
}

fn utf8_len(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first >> 5 == 0b110 {
        2
    } else if first >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

/// Parse an EPUB archive into metadata and spine-ordered plain-text sections.
pub fn parse_epub(path: &Path) -> Result<Epub, EpubError> {
    let file = std::fs::File::open(path).map_err(|error| EpubError::Archive(error.to_string()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| EpubError::Archive(error.to_string()))?;

    let container = read_entry(&mut archive, "META-INF/container.xml")
        .map_err(|_| EpubError::MissingPackage)?;
    let rootfiles = element_attr(&container, "rootfile", "full-path");
    let Some((opf_path, _)) = rootfiles.into_iter().next() else {
        return Err(EpubError::MissingPackage);
    };
    let opf = read_entry(&mut archive, &opf_path)?;

    let mut metadata = EpubMetadata {
        title: element_text(&opf, "dc:title").or_else(|| element_text(&opf, "title")),
        creators: {
            let mut creators = element_texts(&opf, "dc:creator");
            if creators.is_empty() {
                creators = element_texts(&opf, "creator");
            }
            creators
        },
        language: element_text(&opf, "dc:language").or_else(|| element_text(&opf, "language")),
        date: element_text(&opf, "dc:date").or_else(|| element_text(&opf, "date")),
        identifier: element_text(&opf, "dc:identifier"),
        publisher: element_text(&opf, "dc:publisher"),
        description: element_text(&opf, "dc:description")
            .or_else(|| element_text(&opf, "description")),
    };
    metadata.title = metadata.title.filter(|t| !t.trim().is_empty());

    // manifest: id -> href
    let mut manifest = std::collections::BTreeMap::new();
    for (_, tag) in element_attr(&opf, "item", "id") {
        if let (Some(id), Some(href)) = (attr_of(&tag, "id"), attr_of(&tag, "href")) {
            manifest.insert(id, href);
        }
    }
    // spine order
    let base = opf_path
        .rsplit_once('/')
        .map(|(dir, _)| format!("{dir}/"))
        .unwrap_or_default();
    let mut sections = Vec::new();
    for (order, (_, tag)) in element_attr(&opf, "itemref", "idref").iter().enumerate() {
        let Some(idref) = attr_of(tag, "idref") else {
            continue;
        };
        let Some(href) = manifest.get(&idref) else {
            continue;
        };
        let full = format!("{base}{href}");
        if let Ok(html) = read_entry(&mut archive, &full) {
            let text = html_to_text(&html);
            if !text.is_empty() {
                sections.push(EpubSection {
                    order,
                    href: full,
                    text,
                });
            }
        }
    }
    Ok(Epub { metadata, sections })
}

/// Build a library book item from epub metadata.
pub fn item_from_epub_metadata(
    library: LibraryId,
    metadata: &EpubMetadata,
) -> studium_core::Result<Item> {
    let mut item = Item::new(library, ItemKind::Book);
    if let Some(title) = &metadata.title {
        item.set_field("title", title.clone())?;
    }
    if let Some(date) = &metadata.date {
        item.set_field("date", date.clone())?;
    }
    if let Some(publisher) = &metadata.publisher {
        item.set_field("publisher", publisher.clone())?;
    }
    if let Some(description) = &metadata.description {
        item.set_field("abstract", description.clone())?;
    }
    if let Some(language) = &metadata.language {
        item.set_field("language", language.clone())?;
    }
    for (order, creator) in metadata.creators.iter().enumerate() {
        item.creators.push(Creator {
            name: CreatorName::Person {
                first: creator
                    .rsplit_once(' ')
                    .map(|(first, _)| first.to_string())
                    .unwrap_or_default(),
                last: creator
                    .rsplit_once(' ')
                    .map(|(_, last)| last.to_string())
                    .unwrap_or_else(|| creator.clone()),
            },
            role: CreatorRole::Author,
            order: order as u32,
        });
    }
    Ok(item)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_test_epub(path: &Path) {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("META-INF/container.xml", options).unwrap();
        zip.write_all(br#"<?xml version="1.0"?>
<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0">
<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#).unwrap();
        zip.start_file("OEBPS/content.opf", options).unwrap();
        zip.write_all(
            br#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:title>The Test Book</dc:title>
<dc:creator>Jane Author</dc:creator>
<dc:creator>Second Writer</dc:creator>
<dc:language>en</dc:language>
<dc:date>2024-03-01</dc:date>
<dc:publisher>Test Press</dc:publisher>
</metadata>
<manifest>
<item id="ch1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
<item id="ch2" href="ch2.xhtml" media-type="application/xhtml+xml"/>
</manifest>
<spine>
<itemref idref="ch1"/>
<itemref idref="ch2"/>
</spine>
</package>"#,
        )
        .unwrap();
        zip.start_file("OEBPS/ch1.xhtml", options).unwrap();
        zip.write_all(
            br#"<html><head><title>c1</title><style>body{}</style></head><body>
<h1>Chapter One</h1><p>First paragraph of chapter one.</p><p>Second paragraph.</p>
<script>evil()</script></body></html>"#,
        )
        .unwrap();
        zip.start_file("OEBPS/ch2.xhtml", options).unwrap();
        zip.write_all(
            br#"<html><body><p>Chapter two content with &amp; entity.</p></body></html>"#,
        )
        .unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn parses_epub_metadata_and_spine() {
        let path = std::env::temp_dir().join(format!("test-{}.epub", std::process::id()));
        write_test_epub(&path);
        let epub = parse_epub(&path).unwrap();
        assert_eq!(epub.metadata.title.as_deref(), Some("The Test Book"));
        assert_eq!(epub.metadata.creators, vec!["Jane Author", "Second Writer"]);
        assert_eq!(epub.metadata.language.as_deref(), Some("en"));
        assert_eq!(epub.metadata.publisher.as_deref(), Some("Test Press"));
        assert_eq!(epub.sections.len(), 2, "both spine sections parse");
        assert!(
            epub.sections[0].text.contains("Chapter One"),
            "section text: {}",
            epub.sections[0].text
        );
        assert!(
            epub.sections[0]
                .text
                .contains("First paragraph of chapter one.")
        );
        assert!(
            !epub.sections[0].text.contains("evil"),
            "script content is stripped"
        );
        assert!(
            epub.sections[1].text.contains("with & entity"),
            "entities decode: {}",
            epub.sections[1].text
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn builds_book_items_from_metadata() {
        let metadata = EpubMetadata {
            title: Some("Book".into()),
            creators: vec!["Jane Author".into()],
            date: Some("2024".into()),
            publisher: Some("Press".into()),
            ..Default::default()
        };
        let item = item_from_epub_metadata(LibraryId::new(), &metadata).unwrap();
        assert_eq!(item.kind, ItemKind::Book);
        assert_eq!(item.creators.len(), 1);
        assert_eq!(item.creators[0].name.display(), "Author, Jane");
    }

    #[test]
    fn html_to_text_preserves_paragraphs() {
        let text = html_to_text("<p>one</p><p>two</p>");
        assert!(text.contains("one"), "{text}");
        assert!(text.contains("two"), "{text}");
        assert!(
            text.contains(
                "

"
            ),
            "paragraph break: {text:?}"
        );
    }
}
