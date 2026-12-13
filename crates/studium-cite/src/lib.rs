#![forbid(unsafe_code)]

use citationberg::LocaleCode;
use hayagriva::{
    BibliographyDriver, BibliographyRequest, BufWriteFormat, CitationItem, CitationRequest,
    archive, citationberg, io,
};
use studium_core::{CreatorName, Item, ItemKind};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, CitationError>;

#[derive(Debug, Error)]
pub enum CitationError {
    #[error("unknown or unsupported CSL style `{0}`")]
    UnknownStyle(String),
    #[error("dependent CSL styles are not yet resolvable offline: `{0}`")]
    DependentStyle(String),
    #[error("bibliography conversion failed: {0}")]
    Conversion(String),
    #[error("citation formatting failed: {0}")]
    Format(String),
}

/// Format one or more items as bibliography entries with an embedded CSL style.
pub fn format_bibliography(items: &[&Item], style_name: &str) -> Result<Vec<String>> {
    let rendered = render_items(items, style_name, None)?;
    let Some(bibliography) = rendered.bibliography else {
        return Ok(Vec::new());
    };
    let mut output = Vec::new();
    for item in bibliography.items {
        let mut text = String::new();
        item.content
            .write_buf(&mut text, BufWriteFormat::Plain)
            .map_err(|error| CitationError::Format(error.to_string()))?;
        output.push(text);
    }
    Ok(output)
}

/// Format in-text citations with an embedded CSL style.
pub fn format_citations(items: &[&Item], style_name: &str) -> Result<Vec<String>> {
    format_citations_with_locator(items, style_name, None)
}

pub fn format_citations_with_locator(
    items: &[&Item],
    style_name: &str,
    locator: Option<&str>,
) -> Result<Vec<String>> {
    let rendered = render_items(items, style_name, locator)?;
    let mut output = Vec::new();
    for citation in rendered.citations {
        let mut text = String::new();
        citation
            .citation
            .write_buf(&mut text, BufWriteFormat::Plain)
            .map_err(|error| CitationError::Format(error.to_string()))?;
        output.push(text);
    }
    Ok(output)
}

fn render_items(
    items: &[&Item],
    style_name: &str,
    locator: Option<&str>,
) -> Result<hayagriva::Rendered> {
    let archived = archive::ArchivedStyle::by_name(style_name)
        .ok_or_else(|| CitationError::UnknownStyle(style_name.to_owned()))?;
    let style = archived.get();
    let citationberg::Style::Independent(style) = style else {
        return Err(CitationError::DependentStyle(style_name.to_owned()));
    };
    let locales = archive::locales();
    let yaml = items_yaml(items);
    let library =
        io::from_yaml_str(&yaml).map_err(|error| CitationError::Conversion(error.to_string()))?;

    let mut driver = BibliographyDriver::new();
    for entry in library.iter() {
        driver.citation(CitationRequest::new(
            vec![CitationItem::new(
                entry,
                locator.map(|value| {
                    hayagriva::SpecificLocator(
                        hayagriva::citationberg::taxonomy::Locator::Page,
                        hayagriva::LocatorPayload::Str(value),
                    )
                }),
                Some(LocaleCode::en_us()),
                false,
                None,
            )],
            &style,
            Some(LocaleCode::en_us()),
            &locales,
            None,
        ));
    }
    Ok(driver.finish(BibliographyRequest {
        style: &style,
        locale: Some(LocaleCode::en_us()),
        locale_files: &locales,
    }))
}

/// Format compact fallback references without requiring a CSL style load.
pub fn fallback_reference(item: &Item) -> String {
    let creators = item
        .creators
        .iter()
        .map(|creator| creator.name.display())
        .collect::<Vec<_>>()
        .join(", ");
    let year = item
        .fields
        .get("date")
        .map(|value| value.as_text())
        .unwrap_or_else(|| "n.d.".to_owned());
    let title = item.title();
    let venue = item
        .fields
        .get("publicationTitle")
        .or_else(|| item.fields.get("publisher"))
        .map(|value| value.as_text());
    match (creators.is_empty(), venue) {
        (true, None) => format!("{title} ({year})."),
        (true, Some(venue)) => format!("{title} ({year}). {venue}."),
        (false, None) => format!("{creators} ({year}). {title}."),
        (false, Some(venue)) => format!("{creators} ({year}). {title}. {venue}."),
    }
}

fn items_yaml(items: &[&Item]) -> String {
    let mut yaml = String::new();
    for item in items {
        yaml.push_str(&item.id.to_string());
        yaml.push_str(":\n");
        yaml.push_str("    type: ");
        yaml.push_str(hayagriva_type(item.kind));
        yaml.push('\n');
        push_field(&mut yaml, "title", &item.title());
        if !item.creators.is_empty() {
            yaml.push_str("    author:\n");
            for creator in &item.creators {
                let name = match &creator.name {
                    CreatorName::Person { first, last } if !first.is_empty() => {
                        format!("{last}, {first}")
                    }
                    CreatorName::Person { last, .. } => last.clone(),
                    CreatorName::Organization { name } => name.clone(),
                };
                yaml.push_str("        - ");
                yaml.push_str(&yaml_scalar(&name));
                yaml.push('\n');
            }
        }
        if let Some(date) = field(item, "date") {
            push_field(&mut yaml, "date", &date);
        }
        if let Some(publisher) = field(item, "publisher") {
            push_field(&mut yaml, "publisher", &publisher);
        }
        if let Some(pages) = field(item, "pages") {
            push_field(&mut yaml, "page-range", &pages);
        }
        if let Some(url) = field(item, "url") {
            push_field(&mut yaml, "url", &url);
        }
        if let Some(doi) = field(item, "DOI") {
            yaml.push_str("    serial-number:\n        doi: ");
            yaml.push_str(&yaml_scalar(&doi));
            yaml.push('\n');
        }
        if let Some(parent_title) =
            field(item, "publicationTitle").or_else(|| field(item, "bookTitle"))
        {
            yaml.push_str("    parent:\n        type: Periodical\n        title: ");
            yaml.push_str(&yaml_scalar(&parent_title));
            yaml.push('\n');
        }
    }
    yaml
}

fn field(item: &Item, key: &str) -> Option<String> {
    item.fields
        .get(key)
        .map(|value| value.as_text())
        .filter(|value| !value.trim().is_empty())
}

fn push_field(yaml: &mut String, key: &str, value: &str) {
    yaml.push_str("    ");
    yaml.push_str(key);
    yaml.push_str(": ");
    yaml.push_str(&yaml_scalar(value));
    yaml.push('\n');
}

fn yaml_scalar(value: &str) -> String {
    serde_yaml::to_string(value)
        .unwrap_or_else(|_| format!("\"{}\"", value.replace('"', "\\\"")))
        .trim_end()
        .to_owned()
}

fn hayagriva_type(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::JournalArticle
        | ItemKind::MagazineArticle
        | ItemKind::NewspaperArticle
        | ItemKind::ConferencePaper => "Article",
        ItemKind::Book => "Book",
        ItemKind::BookSection => "Chapter",
        ItemKind::Thesis => "Thesis",
        ItemKind::Webpage | ItemKind::BlogPost | ItemKind::ForumPost => "Web",
        ItemKind::Report => "Report",
        ItemKind::Patent => "Patent",
        ItemKind::Presentation => "Presentation",
        ItemKind::Film | ItemKind::TvBroadcast | ItemKind::VideoRecording => "Video",
        ItemKind::Podcast | ItemKind::RadioBroadcast | ItemKind::AudioRecording => "Audio",
        ItemKind::Dataset => "Dataset",
        ItemKind::ComputerProgram => "Software",
        _ => "Misc",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studium_core::{Creator, LibraryId};

    #[test]
    fn apa_bibliography_contains_core_parts() {
        let mut item = Item::new(LibraryId::new(), ItemKind::JournalArticle);
        item.set_field("title", "Memory safety in practice")
            .unwrap();
        item.set_field("date", "2024").unwrap();
        item.set_field("publicationTitle", "Systems Journal")
            .unwrap();
        item.creators.push(Creator::person("Ada", "Lovelace", 0));
        let output = format_bibliography(&[&item], "apa").unwrap();
        assert_eq!(output.len(), 1);
        assert!(
            output[0].contains("Memory safety in practice"),
            "{}",
            output[0]
        );
        assert!(output[0].contains("Lovelace"), "{}", output[0]);
        assert!(output[0].contains("2024"), "{}", output[0]);

        let citations = format_citations(&[&item], "apa").unwrap();
        assert_eq!(citations.len(), 1);
        assert!(citations[0].contains("Lovelace"), "{}", citations[0]);
        assert!(citations[0].contains("2024"), "{}", citations[0]);

        let located = format_citations_with_locator(&[&item], "apa", Some("42")).unwrap();
        assert!(located[0].contains("42"), "{}", located[0]);
        let unlocated = format_citations_with_locator(&[&item], "apa", None).unwrap();
        assert!(!unlocated[0].contains("42"), "{}", unlocated[0]);
    }
}
