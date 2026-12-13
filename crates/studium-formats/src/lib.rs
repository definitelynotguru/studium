#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use studium_core::{Creator, CreatorName, CreatorRole, Item, ItemKind, LibraryId};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BibtexEntry {
    pub entry_type: String,
    pub key: String,
    pub fields: BTreeMap<String, String>,
}

#[derive(Debug, Error)]
pub enum FormatError {
    #[error("invalid BibTeX at byte {position}: {message}")]
    Bibtex { position: usize, message: String },
    #[error(transparent)]
    Domain(#[from] studium_core::Error),
    #[error("invalid CSL JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid MODS XML: {0}")]
    Xml(String),
}

pub type Result<T> = std::result::Result<T, FormatError>;

pub fn parse_bibtex(input: &str) -> Result<Vec<BibtexEntry>> {
    Parser::new(input).parse()
}

pub fn item_from_bibtex_entry(library: LibraryId, entry: &BibtexEntry) -> Result<Item> {
    let kind = match entry.entry_type.as_str() {
        "article" => ItemKind::JournalArticle,
        "book" => ItemKind::Book,
        "incollection" | "inbook" => ItemKind::BookSection,
        "conference" | "inproceedings" => ItemKind::ConferencePaper,
        "mastersthesis" | "phdthesis" | "thesis" => ItemKind::Thesis,
        "techreport" | "report" => ItemKind::Report,
        "online" | "webpage" | "misc" if entry.fields.contains_key("url") => ItemKind::Webpage,
        "unpublished" => ItemKind::Manuscript,
        "manual" | "booklet" | "misc" | "miscellaneous" => ItemKind::Document,
        "preprint" => ItemKind::Preprint,
        _ => ItemKind::Document,
    };
    let mut item = Item::new(library, kind);
    let title = entry
        .fields
        .get("title")
        .filter(|value| !value.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| entry.key.clone());
    item.set_field("title", title)?;
    item.set_field("_bibtexKey", entry.key.as_str())?;
    item.set_field("_bibtexEntryType", entry.entry_type.as_str())?;

    for (order, name) in entry
        .fields
        .get("author")
        .map(|value| split_bibtex_people(value))
        .unwrap_or_default()
        .into_iter()
        .enumerate()
    {
        item.creators.push(Creator {
            name: parse_bibtex_person(&name),
            role: CreatorRole::Author,
            order: order as u32,
        });
    }
    for (order, name) in entry
        .fields
        .get("editor")
        .map(|value| split_bibtex_people(value))
        .unwrap_or_default()
        .into_iter()
        .enumerate()
    {
        item.creators.push(Creator {
            name: parse_bibtex_person(&name),
            role: CreatorRole::Editor,
            order: item.creators.len() as u32 + order as u32,
        });
    }

    let mut extra = Vec::new();
    for (key, value) in &entry.fields {
        let target = match key.as_str() {
            "author" | "editor" | "title" | "key" => None,
            "journal" | "journaltitle" => Some("publicationTitle"),
            "booktitle" => Some("bookTitle"),
            "publisher" => Some("publisher"),
            "year" => Some("date"),
            "date" => Some("date"),
            "doi" => Some("DOI"),
            "url" => Some("url"),
            "pages" => Some("pages"),
            "volume" => Some("volume"),
            "number" => Some("issue"),
            "abstract" => Some("abstractNote"),
            "isbn" => Some("ISBN"),
            "issn" => Some("ISSN"),
            "language" => Some("language"),
            "keywords" => Some("keywords"),
            _ => {
                extra.push(format!("{key}={value}"));
                None
            }
        };
        if let Some(target) = target {
            item.set_field(target, value.as_str())?;
        }
    }
    if !extra.is_empty() {
        item.set_field("extra", extra.join("; "))?;
    }
    Ok(item)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RisEntry {
    pub entry_type: String,
    pub fields: BTreeMap<String, Vec<String>>,
}

pub fn parse_ris(input: &str) -> Result<Vec<RisEntry>> {
    let mut entries = Vec::new();
    let mut current_type: Option<String> = None;
    let mut fields: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut last_tag: Option<String> = None;
    for raw_line in input.lines() {
        let line = raw_line.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        if line.len() >= 6 && line.as_bytes().get(2..=5) == Some(b"  - ") {
            let tag = line[..2].to_ascii_uppercase();
            let value = line[6..].trim().to_owned();
            if tag == "TY" {
                if current_type.is_some() {
                    entries.push(RisEntry {
                        entry_type: current_type.take().unwrap_or_default(),
                        fields: std::mem::take(&mut fields),
                    });
                }
                current_type = Some(value.to_ascii_uppercase());
                fields.clear();
            } else if tag == "ER" {
                if let Some(entry_type) = current_type.take() {
                    entries.push(RisEntry {
                        entry_type,
                        fields: std::mem::take(&mut fields),
                    });
                }
                last_tag = None;
                continue;
            } else {
                fields.entry(tag.clone()).or_default().push(value);
            }
            last_tag = Some(tag);
        } else if let Some(tag) = &last_tag {
            if let Some(values) = fields.get_mut(tag) {
                if let Some(value) = values.last_mut() {
                    if !value.is_empty() {
                        value.push(' ');
                    }
                    value.push_str(line.trim());
                }
            }
        }
    }
    if let Some(entry_type) = current_type {
        entries.push(RisEntry {
            entry_type,
            fields: std::mem::take(&mut fields),
        });
    }
    Ok(entries)
}

pub fn item_from_ris_entry(library: LibraryId, entry: &RisEntry) -> Result<Item> {
    let kind = match entry.entry_type.as_str() {
        "JOUR" | "ARTICLE" => ItemKind::JournalArticle,
        "CONF" | "CPAPER" => ItemKind::ConferencePaper,
        "BOOK" => ItemKind::Book,
        "CHAP" => ItemKind::BookSection,
        "THES" => ItemKind::Thesis,
        "RPRT" => ItemKind::Report,
        "ELEC" => ItemKind::Webpage,
        "BLOG" => ItemKind::BlogPost,
        "DATA" => ItemKind::Dataset,
        "MANSCPT" => ItemKind::Manuscript,
        _ => ItemKind::Document,
    };
    let mut item = Item::new(library, kind);
    item.set_field(
        "title",
        first_ris_value(entry, &["TI", "T1"]).unwrap_or_else(|| "Untitled".into()),
    )?;
    item.set_field("_risType", entry.entry_type.as_str())?;
    if let Some(id) = first_ris_value(entry, &["ID"]) {
        item.set_field("_risId", id)?;
    }
    for tag in ["AU", "A1"] {
        for name in ris_values(entry, tag) {
            item.creators.push(Creator {
                name: parse_ris_person(&name),
                role: CreatorRole::Author,
                order: item.creators.len() as u32,
            });
        }
    }
    for tag in ["ED", "A2"] {
        for name in ris_values(entry, tag) {
            item.creators.push(Creator {
                name: parse_ris_person(&name),
                role: CreatorRole::Editor,
                order: item.creators.len() as u32,
            });
        }
    }
    if let Some(date) = first_ris_value(entry, &["PY", "Y1", "DA"]) {
        item.set_field("date", normalize_ris_date(date))?;
    }
    for (tags, target) in [
        (&["JO", "JF", "T2"][..], "publicationTitle"),
        (&["BT"][..], "bookTitle"),
        (&["PB"][..], "publisher"),
        (&["DO"][..], "DOI"),
        (&["UR"][..], "url"),
        (&["VL"][..], "volume"),
        (&["IS"][..], "issue"),
        (&["AB", "N2"][..], "abstractNote"),
        (&["SN"][..], "ISBN"),
        (&["LA"][..], "language"),
    ] {
        if let Some(value) = first_ris_value(entry, tags) {
            item.set_field(target, value)?;
        }
    }
    let start = first_ris_value(entry, &["SP"]);
    let end = first_ris_value(entry, &["EP"]);
    match (start, end) {
        (Some(start), Some(end)) if start != end => {
            item.set_field("pages", format!("{start}-{end}"))?
        }
        (Some(start), _) => item.set_field("pages", start)?,
        (None, Some(end)) => item.set_field("pages", end)?,
        _ => {}
    }
    for keyword in ris_values(entry, "KW") {
        for keyword in keyword
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            item.add_tag(keyword)?;
        }
    }
    let known = [
        "TY", "ER", "TI", "T1", "ID", "AU", "A1", "ED", "A2", "PY", "Y1", "DA", "JO", "JF", "T2",
        "BT", "PB", "DO", "UR", "VL", "IS", "AB", "N2", "SN", "LA", "SP", "EP", "KW",
    ];
    let unknown = entry
        .fields
        .iter()
        .filter(|(tag, _)| !known.contains(&tag.as_str()))
        .map(|(tag, values)| (tag.clone(), values.clone()))
        .collect::<BTreeMap<_, _>>();
    if !unknown.is_empty() {
        item.set_field("_risUnknown", serde_json::to_string(&unknown)?)?;
    }
    Ok(item)
}

pub fn export_ris(items: &[Item]) -> Result<String> {
    let mut output = String::new();
    for item in items {
        if matches!(
            item.kind,
            ItemKind::Attachment | ItemKind::Annotation | ItemKind::Note
        ) {
            continue;
        }
        let ris_type = item
            .fields
            .get("_risType")
            .map(|value| value.as_text())
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| match item.kind {
                ItemKind::JournalArticle => "JOUR".into(),
                ItemKind::ConferencePaper => "CONF".into(),
                ItemKind::Book => "BOOK".into(),
                ItemKind::BookSection => "CHAP".into(),
                ItemKind::Thesis => "THES".into(),
                ItemKind::Report => "RPRT".into(),
                ItemKind::Webpage => "ELEC".into(),
                ItemKind::BlogPost => "BLOG".into(),
                ItemKind::Dataset => "DATA".into(),
                ItemKind::Manuscript => "MANSCPT".into(),
                _ => "GEN".into(),
            });
        push_ris_line(&mut output, "TY", &ris_type);
        if let Some(id) = item.fields.get("_risId") {
            push_ris_line(&mut output, "ID", &id.as_text());
        }
        push_ris_line(&mut output, "TI", &item.title());
        for creator in item
            .creators
            .iter()
            .filter(|creator| creator.role == CreatorRole::Author)
        {
            push_ris_line(&mut output, "AU", &creator.name.display());
        }
        for creator in item
            .creators
            .iter()
            .filter(|creator| creator.role == CreatorRole::Editor)
        {
            push_ris_line(&mut output, "ED", &creator.name.display());
        }
        for (tag, key) in [
            ("PY", "date"),
            ("JO", "publicationTitle"),
            ("BT", "bookTitle"),
            ("PB", "publisher"),
            ("DO", "DOI"),
            ("UR", "url"),
            ("VL", "volume"),
            ("IS", "issue"),
            ("AB", "abstractNote"),
            ("SN", "ISBN"),
            ("LA", "language"),
        ] {
            if let Some(value) = item.fields.get(key) {
                let value = value.as_text();
                let value = if tag == "PY" {
                    value.chars().take(4).collect()
                } else {
                    value
                };
                push_ris_line(&mut output, tag, &value);
            }
        }
        if let Some(pages) = item.fields.get("pages").map(|value| value.as_text()) {
            if let Some((start, end)) = pages.split_once('-') {
                push_ris_line(&mut output, "SP", start);
                push_ris_line(&mut output, "EP", end);
            } else {
                push_ris_line(&mut output, "SP", &pages);
            }
        }
        for tag in &item.tags {
            push_ris_line(&mut output, "KW", tag);
        }
        if let Some(unknown) = item.fields.get("_risUnknown") {
            if let Ok(fields) =
                serde_json::from_str::<BTreeMap<String, Vec<String>>>(&unknown.as_text())
            {
                for (tag, values) in fields {
                    for value in values {
                        push_ris_line(&mut output, &tag, &value);
                    }
                }
            }
        }
        push_ris_line(&mut output, "ER", "");
        output.push('\n');
    }
    Ok(output)
}

fn ris_values(entry: &RisEntry, tag: &str) -> Vec<String> {
    entry.fields.get(tag).cloned().unwrap_or_default()
}

fn first_ris_value(entry: &RisEntry, tags: &[&str]) -> Option<String> {
    tags.iter()
        .find_map(|tag| entry.fields.get(*tag).and_then(|values| values.first()))
        .filter(|value| !value.trim().is_empty())
        .cloned()
}

fn parse_ris_person(value: &str) -> CreatorName {
    if let Some((last, first)) = value.split_once(',') {
        CreatorName::Person {
            first: first.trim().to_owned(),
            last: last.trim().to_owned(),
        }
    } else {
        CreatorName::Organization {
            name: value.trim().to_owned(),
        }
    }
}

fn normalize_ris_date(value: String) -> String {
    let value = value.trim().replace('/', "-");
    let mut parts = value.split('-').filter(|part| !part.is_empty());
    let Some(year) = parts.next() else {
        return value;
    };
    let mut normalized = year.to_owned();
    if let Some(month) = parts.next() {
        if let Ok(month) = month.parse::<u32>() {
            normalized.push_str(&format!("-{month:02}"));
        }
    }
    if let Some(day) = parts.next() {
        if let Ok(day) = day.parse::<u32>() {
            normalized.push_str(&format!("-{day:02}"));
        }
    }
    normalized
}

fn push_ris_line(output: &mut String, tag: &str, value: &str) {
    if tag.len() == 2 && !value.trim().is_empty() || tag == "ER" {
        output.push_str(&format!("{tag}  - {}\n", value.trim()));
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CslItem {
    #[serde(rename = "type")]
    pub item_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub author: Vec<CslCreator>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub editor: Vec<CslCreator>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issued: Option<CslDate>,
    #[serde(
        rename = "container-title",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub container_title: Option<String>,
    #[serde(rename = "DOI", default, skip_serializing_if = "Option::is_none")]
    pub doi: Option<String>,
    #[serde(rename = "URL", default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(rename = "abstract", default, skip_serializing_if = "Option::is_none")]
    pub abstract_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(rename = "ISBN", default, skip_serializing_if = "Option::is_none")]
    pub isbn: Option<String>,
    #[serde(rename = "ISSN", default, skip_serializing_if = "Option::is_none")]
    pub issn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyword: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CslCreator {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub literal: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct CslDate {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub date_parts: Vec<Vec<i64>>,
}

pub fn parse_csl_json(input: &str) -> Result<Vec<CslItem>> {
    let value: serde_json::Value = serde_json::from_str(input)?;
    if value.is_array() {
        return Ok(serde_json::from_value(value)?);
    }
    Ok(vec![serde_json::from_value(value)?])
}

pub fn item_from_csl_item(library: LibraryId, csl: &CslItem) -> Result<Item> {
    let kind = match csl.item_type.as_str() {
        "article-journal" | "article" => ItemKind::JournalArticle,
        "paper-conference" => ItemKind::ConferencePaper,
        "book" => ItemKind::Book,
        "chapter" => ItemKind::BookSection,
        "thesis" => ItemKind::Thesis,
        "report" => ItemKind::Report,
        "webpage" => ItemKind::Webpage,
        "post-weblog" => ItemKind::BlogPost,
        "dataset" => ItemKind::Dataset,
        "preprint" => ItemKind::Preprint,
        "manuscript" => ItemKind::Manuscript,
        _ => ItemKind::Document,
    };
    let mut item = Item::new(library, kind);
    item.set_field(
        "title",
        csl.title.clone().unwrap_or_else(|| "Untitled".into()),
    )?;
    item.set_field("_cslType", csl.item_type.as_str())?;
    if let Some(id) = &csl.id {
        item.set_field("_cslId", csl_id_text(id))?;
    }
    for (order, creator) in csl.author.iter().enumerate() {
        item.creators.push(Creator {
            name: csl_creator_name(creator),
            role: CreatorRole::Author,
            order: order as u32,
        });
    }
    for creator in &csl.editor {
        item.creators.push(Creator {
            name: csl_creator_name(creator),
            role: CreatorRole::Editor,
            order: item.creators.len() as u32,
        });
    }
    if let Some(date) = csl_date_text(csl) {
        item.set_field("date", date)?;
    }
    for (target, value) in [
        ("publicationTitle", csl.container_title.as_ref()),
        ("DOI", csl.doi.as_ref()),
        ("url", csl.url.as_ref()),
        ("abstractNote", csl.abstract_note.as_ref()),
        ("pages", csl.page.as_ref()),
        ("volume", csl.volume.as_ref()),
        ("issue", csl.issue.as_ref()),
        ("publisher", csl.publisher.as_ref()),
        ("ISBN", csl.isbn.as_ref()),
        ("ISSN", csl.issn.as_ref()),
    ] {
        if let Some(value) = value {
            item.set_field(target, value.as_str())?;
        }
    }
    if let Some(keywords) = &csl.keyword {
        for keyword in keywords
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
        {
            item.add_tag(keyword)?;
        }
    }
    if !csl.extra.is_empty() {
        item.set_field("_cslUnknown", serde_json::to_string(&csl.extra)?)?;
    }
    Ok(item)
}

pub fn item_to_csl_item(item: &Item) -> CslItem {
    let item_type = item
        .fields
        .get("_cslType")
        .map(|value| value.as_text())
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| match item.kind {
            ItemKind::JournalArticle => "article-journal".into(),
            ItemKind::ConferencePaper => "paper-conference".into(),
            ItemKind::Book => "book".into(),
            ItemKind::BookSection => "chapter".into(),
            ItemKind::Thesis => "thesis".into(),
            ItemKind::Report => "report".into(),
            ItemKind::Webpage => "webpage".into(),
            ItemKind::BlogPost => "post-weblog".into(),
            ItemKind::Dataset => "dataset".into(),
            ItemKind::Preprint => "preprint".into(),
            ItemKind::Manuscript => "manuscript".into(),
            _ => "document".into(),
        });
    let date_parts = item
        .fields
        .get("date")
        .map(|value| value.as_text())
        .and_then(|date| {
            let mut parts = date
                .split('-')
                .filter_map(|part| part.parse::<i64>().ok())
                .collect::<Vec<_>>();
            if parts.is_empty() {
                None
            } else {
                parts.truncate(3);
                Some(vec![parts])
            }
        });
    CslItem {
        item_type,
        id: item
            .fields
            .get("_cslId")
            .map(|value| serde_json::Value::String(value.as_text())),
        title: Some(item.title()),
        author: item
            .creators
            .iter()
            .filter(|creator| creator.role == CreatorRole::Author)
            .map(|creator| csl_creator_model(&creator.name))
            .collect(),
        editor: item
            .creators
            .iter()
            .filter(|creator| creator.role == CreatorRole::Editor)
            .map(|creator| csl_creator_model(&creator.name))
            .collect(),
        issued: date_parts.map(|date_parts| CslDate { date_parts }),
        container_title: item
            .fields
            .get("publicationTitle")
            .map(|value| value.as_text()),
        doi: item.fields.get("DOI").map(|value| value.as_text()),
        url: item.fields.get("url").map(|value| value.as_text()),
        abstract_note: item.fields.get("abstractNote").map(|value| value.as_text()),
        page: item.fields.get("pages").map(|value| value.as_text()),
        volume: item.fields.get("volume").map(|value| value.as_text()),
        issue: item.fields.get("issue").map(|value| value.as_text()),
        publisher: item.fields.get("publisher").map(|value| value.as_text()),
        isbn: item.fields.get("ISBN").map(|value| value.as_text()),
        issn: item.fields.get("ISSN").map(|value| value.as_text()),
        keyword: if item.tags.is_empty() {
            None
        } else {
            Some(item.tags.iter().cloned().collect::<Vec<_>>().join(", "))
        },
        extra: item
            .fields
            .get("_cslUnknown")
            .and_then(|value| serde_json::from_str(&value.as_text()).ok())
            .unwrap_or_default(),
    }
}

pub fn export_csl_json(items: &[Item]) -> Result<String> {
    let csl_items = items
        .iter()
        .filter(|item| {
            !matches!(
                item.kind,
                ItemKind::Attachment | ItemKind::Annotation | ItemKind::Note
            )
        })
        .map(item_to_csl_item)
        .collect::<Vec<_>>();
    Ok(serde_json::to_string_pretty(&csl_items)?)
}

fn csl_id_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

fn csl_date_text(csl: &CslItem) -> Option<String> {
    let parts = csl.issued.as_ref()?.date_parts.first()?;
    if parts.is_empty() {
        return None;
    }
    let mut text = parts[0].to_string();
    if let Some(month) = parts.get(1) {
        text.push_str(&format!("-{month:02}"));
    }
    if let Some(day) = parts.get(2) {
        text.push_str(&format!("-{day:02}"));
    }
    Some(text)
}

fn csl_creator_name(creator: &CslCreator) -> CreatorName {
    if let Some(literal) = creator
        .literal
        .as_ref()
        .filter(|value| !value.trim().is_empty())
    {
        CreatorName::Organization {
            name: literal.clone(),
        }
    } else {
        CreatorName::Person {
            first: creator.given.clone().unwrap_or_default(),
            last: creator.family.clone().unwrap_or_default(),
        }
    }
}

fn csl_creator_model(name: &CreatorName) -> CslCreator {
    match name {
        CreatorName::Person { first, last } => CslCreator {
            given: if first.is_empty() {
                None
            } else {
                Some(first.clone())
            },
            family: if last.is_empty() {
                None
            } else {
                Some(last.clone())
            },
            literal: None,
        },
        CreatorName::Organization { name } => CslCreator {
            given: None,
            family: None,
            literal: Some(name.clone()),
        },
    }
}

pub fn export_bibtex(items: &[Item]) -> String {
    let mut output = String::new();
    let mut used_keys = BTreeSet::new();
    for item in items {
        if matches!(
            item.kind,
            ItemKind::Attachment | ItemKind::Annotation | ItemKind::Note
        ) {
            continue;
        }
        let entry_type = match item.kind {
            ItemKind::JournalArticle => "article",
            ItemKind::Book => "book",
            ItemKind::BookSection => "incollection",
            ItemKind::ConferencePaper => "inproceedings",
            ItemKind::Thesis => "phdthesis",
            ItemKind::Report => "techreport",
            ItemKind::Preprint => "article",
            ItemKind::Webpage => "misc",
            _ => "misc",
        };
        let mut key = item
            .fields
            .get("_bibtexKey")
            .map(|value| value.as_text())
            .filter(|key| !key.trim().is_empty())
            .unwrap_or_else(|| bibtex_key(item));
        let base = key.clone();
        let mut suffix = 2usize;
        while !used_keys.insert(key.clone()) {
            key = format!("{base}-{suffix}");
            suffix += 1;
        }
        output.push_str(&format!("@{}{{{},\n", entry_type, key));
        push_bibtex_field(&mut output, "title", &item.title());
        let authors = creators_for_role(item, CreatorRole::Author);
        if !authors.is_empty() {
            push_bibtex_field(&mut output, "author", &authors.join(" and "));
        }
        let editors = creators_for_role(item, CreatorRole::Editor);
        if !editors.is_empty() {
            push_bibtex_field(&mut output, "editor", &editors.join(" and "));
        }
        for (target, key) in [
            ("year", "date"),
            ("journal", "publicationTitle"),
            ("booktitle", "bookTitle"),
            ("publisher", "publisher"),
            ("doi", "DOI"),
            ("url", "url"),
            ("pages", "pages"),
            ("volume", "volume"),
            ("number", "issue"),
            ("abstract", "abstractNote"),
            ("isbn", "ISBN"),
            ("issn", "ISSN"),
        ] {
            if let Some(value) = item.fields.get(key) {
                let value = value.as_text();
                let value = if target == "year" {
                    value.chars().take(4).collect()
                } else {
                    value
                };
                push_bibtex_field(&mut output, target, &value);
            }
        }
        output.push_str("}\n\n");
    }
    output
}

fn creators_for_role(item: &Item, role: CreatorRole) -> Vec<String> {
    item.creators
        .iter()
        .filter(|creator| creator.role == role)
        .map(|creator| creator.name.display())
        .collect()
}

fn split_bibtex_people(value: &str) -> Vec<String> {
    value
        .split(" and ")
        .flat_map(|part| part.split(" AND "))
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn parse_bibtex_person(value: &str) -> CreatorName {
    let value = value.trim();
    if let Some((last, first)) = value.split_once(',') {
        return CreatorName::Person {
            first: first.trim().to_owned(),
            last: last.trim().to_owned(),
        };
    }
    let mut words = value.split_whitespace().collect::<Vec<_>>();
    if words.len() > 1 {
        let last = words.pop().unwrap_or_default().to_owned();
        CreatorName::Person {
            first: words.join(" "),
            last,
        }
    } else {
        CreatorName::Person {
            first: String::new(),
            last: value.to_owned(),
        }
    }
}

fn push_bibtex_field(output: &mut String, key: &str, value: &str) {
    if value.trim().is_empty() {
        return;
    }
    let escaped = value
        .replace('\\', "\\textbackslash{}")
        .replace('{', "\\{")
        .replace('}', "\\}");
    output.push_str(&format!("  {key} = {{{escaped}}},\n"));
}

fn bibtex_key(item: &Item) -> String {
    let family = item
        .creators
        .first()
        .map(|creator| match &creator.name {
            CreatorName::Person { last, .. } => last.clone(),
            CreatorName::Organization { name } => name.clone(),
        })
        .unwrap_or_else(|| "item".to_owned());
    let year = item
        .fields
        .get("date")
        .map(|value| value.as_text().chars().take(4).collect::<String>())
        .unwrap_or_default();
    let word = item
        .title()
        .split_whitespace()
        .next()
        .unwrap_or("untitled")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_lowercase();
    let mut key = format!("{}{}{}", family.replace(' ', ""), year, word);
    key.retain(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':'));
    if key.is_empty() {
        item.id.to_string().replace('-', "")
    } else {
        key
    }
}

struct Parser<'a> {
    input: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self { input, pos: 0 }
    }

    fn parse(mut self) -> Result<Vec<BibtexEntry>> {
        let mut entries = Vec::new();
        while let Some(at) = self.input[self.pos..]
            .find('@')
            .map(|index| self.pos + index)
        {
            self.pos = at + 1;
            self.skip_ws();
            let entry_type = self.ident()?.to_ascii_lowercase();
            self.skip_ws();
            let open = self.peek();
            if !matches!(open, Some(b'{') | Some(b'(')) {
                return self.error("expected entry opening delimiter");
            }
            self.pos += 1;
            let close = if open == Some(b'{') { b'}' } else { b')' };
            if matches!(entry_type.as_str(), "string" | "preamble" | "comment") {
                self.skip_balanced(close)?;
                continue;
            }
            self.skip_ws();
            let key = self
                .parse_until(|byte| byte == b',' || byte == close)
                .trim()
                .to_owned();
            self.skip_ws();
            let mut fields = BTreeMap::new();
            if self.peek() == Some(b',') {
                self.pos += 1;
                loop {
                    self.skip_ws();
                    if self.peek() == Some(close) {
                        self.pos += 1;
                        break;
                    }
                    let name = self.ident()?.to_ascii_lowercase();
                    self.skip_ws();
                    if self.peek() != Some(b'=') {
                        return self.error("expected `=` after field name");
                    }
                    self.pos += 1;
                    let mut parts = Vec::new();
                    loop {
                        self.skip_ws();
                        parts.push(self.parse_value(close)?);
                        self.skip_ws();
                        if self.peek() == Some(b'#') {
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                    fields.insert(name, parts.concat());
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(byte) if byte == close => {
                            self.pos += 1;
                            break;
                        }
                        _ => return self.error("expected comma or entry closing delimiter"),
                    }
                }
            } else if self.peek() == Some(close) {
                self.pos += 1;
            } else {
                return self.error("expected comma after entry key");
            }
            if key.is_empty() {
                return self.error("entry key cannot be empty");
            }
            entries.push(BibtexEntry {
                entry_type,
                key,
                fields,
            });
        }
        Ok(entries)
    }

    fn parse_value(&mut self, close: u8) -> Result<String> {
        match self.peek() {
            Some(b'{') => {
                self.pos += 1;
                let start = self.pos;
                let end = self.find_balanced_end(b'}')?;
                let raw = &self.input[start..end];
                Ok(clean_bibtex_value(raw))
            }
            Some(b'"') => {
                self.pos += 1;
                let start = self.pos;
                let mut escaped = false;
                while self.pos < self.input.len() {
                    let byte = self.input.as_bytes()[self.pos];
                    if byte == b'"' && !escaped {
                        let raw = &self.input[start..self.pos];
                        self.pos += 1;
                        return Ok(clean_bibtex_value(raw));
                    }
                    escaped = byte == b'\\' && !escaped;
                    if byte != b'\\' {
                        escaped = false;
                    }
                    self.pos += 1;
                }
                self.error("unterminated quoted value")
            }
            Some(_) => {
                let raw = self
                    .parse_until(|byte| byte == b',' || byte == close || byte == b'#')
                    .trim()
                    .to_owned();
                Ok(raw)
            }
            None => self.error("expected value"),
        }
    }

    fn skip_balanced(&mut self, close: u8) -> Result<()> {
        self.find_balanced_end(close).map(|_| ())
    }

    fn find_balanced_end(&mut self, close: u8) -> Result<usize> {
        let mut depth = 1usize;
        let mut escaped = false;
        while self.pos < self.input.len() {
            let byte = self.input.as_bytes()[self.pos];
            if escaped {
                escaped = false;
                self.pos += 1;
                continue;
            }
            if byte == b'\\' {
                escaped = true;
                self.pos += 1;
                continue;
            }
            if byte == b'{' {
                depth += 1;
            } else if byte == close {
                depth -= 1;
                if depth == 0 {
                    let end = self.pos;
                    self.pos += 1;
                    return Ok(end);
                }
            }
            self.pos += 1;
        }
        self.error("unterminated entry")
    }

    fn parse_until(&mut self, stop: impl Fn(u8) -> bool) -> &'a str {
        let start = self.pos;
        while self.pos < self.input.len() && !stop(self.input.as_bytes()[self.pos]) {
            self.pos += 1;
        }
        &self.input[start..self.pos]
    }

    fn ident(&mut self) -> Result<&'a str> {
        let start = self.pos;
        while self.pos < self.input.len() {
            let byte = self.input.as_bytes()[self.pos];
            if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-') {
                self.pos += 1;
            } else {
                break;
            }
        }
        if start == self.pos {
            self.error("expected identifier")
        } else {
            Ok(&self.input[start..self.pos])
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.input.len() && self.input.as_bytes()[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.as_bytes().get(self.pos).copied()
    }

    fn error<T>(&self, message: &str) -> Result<T> {
        Err(FormatError::Bibtex {
            position: self.pos,
            message: message.to_owned(),
        })
    }
}

fn clean_bibtex_value(raw: &str) -> String {
    let mut cleaned = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if matches!(chars.peek(), Some('{' | '}' | '\\' | '&' | '%' | '_' | '#')) => {
                if let Some(next) = chars.next() {
                    cleaned.push(next);
                }
            }
            '{' | '}' => {}
            ch if ch.is_whitespace() => {
                if !cleaned.ends_with(' ') {
                    cleaned.push(' ');
                }
            }
            ch => cleaned.push(ch),
        }
    }
    cleaned.trim().to_owned()
}

fn mods_child<'a>(node: roxmltree::Node<'a, 'a>, tag: &str) -> Option<roxmltree::Node<'a, 'a>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == tag)
}

fn mods_children<'a>(node: roxmltree::Node<'a, 'a>, tag: &str) -> Vec<roxmltree::Node<'a, 'a>> {
    node.children()
        .filter(|child| child.is_element() && child.tag_name().name() == tag)
        .collect()
}

fn mods_text(node: roxmltree::Node<'_, '_>, path: &[&str]) -> Option<String> {
    let mut current = node;
    for tag in path {
        current = mods_child(current, tag)?;
    }
    current
        .text()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn mods_texts(node: roxmltree::Node<'_, '_>, path: &[&str]) -> Vec<String> {
    let Some((last, parents)) = path.split_last() else {
        return Vec::new();
    };
    let mut bases = vec![node];
    for tag in parents {
        bases = bases
            .into_iter()
            .flat_map(|base| mods_children(base, tag))
            .collect();
    }
    bases
        .into_iter()
        .flat_map(|base| mods_children(base, last))
        .filter_map(|node| node.text().map(str::trim).map(str::to_owned))
        .filter(|text| !text.is_empty())
        .collect()
}

fn mods_identifiers(node: roxmltree::Node<'_, '_>, type_attr: &str) -> Vec<String> {
    mods_children(node, "identifier")
        .into_iter()
        .filter(|child| child.attribute("type") == Some(type_attr))
        .filter_map(|child| child.text().map(str::trim).map(str::to_owned))
        .filter(|text| !text.is_empty())
        .collect()
}

fn mods_person_name(name: roxmltree::Node<'_, '_>) -> CreatorName {
    let parts = mods_children(name, "namePart");
    let given = parts
        .iter()
        .find(|part| part.attribute("type") == Some("given"))
        .and_then(|part| part.text())
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();
    let family = parts
        .iter()
        .find(|part| part.attribute("type") == Some("family"))
        .and_then(|part| part.text())
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();
    if !family.is_empty() || !given.is_empty() {
        return CreatorName::Person {
            first: given,
            last: family,
        };
    }
    let display = parts
        .iter()
        .filter(|part| part.attribute("type").is_none())
        .filter_map(|part| part.text())
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ");
    let display = if display.is_empty() {
        name.text().map(str::trim).unwrap_or_default().to_owned()
    } else {
        display
    };
    if let Some((last, first)) = display.split_once(',') {
        CreatorName::Person {
            first: first.trim().to_owned(),
            last: last.trim().to_owned(),
        }
    } else {
        match display.rsplit_once(' ') {
            Some((first, last)) => CreatorName::Person {
                first: first.trim().to_owned(),
                last: last.trim().to_owned(),
            },
            None => CreatorName::Organization { name: display },
        }
    }
}

fn mods_role(name: roxmltree::Node<'_, '_>) -> CreatorRole {
    let role = mods_text(name, &["role", "roleTerm"]).unwrap_or_default();
    match role.to_ascii_lowercase().as_str() {
        "editor" | "edt" => CreatorRole::Editor,
        "translator" | "trl" => CreatorRole::Translator,
        _ => CreatorRole::Author,
    }
}

/// Parses MODS XML (a `mods` document or a `modsCollection`) into items,
/// extracting titles, creators with roles, dates, publishers, identifiers,
/// host-publication contexts, page extents, urls and abstracts.
pub fn items_from_mods(library: LibraryId, input: &str) -> Result<Vec<Item>> {
    let document =
        roxmltree::Document::parse(input).map_err(|error| FormatError::Xml(error.to_string()))?;
    let root = document.root_element();
    let records: Vec<roxmltree::Node<'_, '_>> = if root.tag_name().name() == "mods" {
        vec![root]
    } else {
        root.children()
            .filter(|child| child.is_element() && child.tag_name().name() == "mods")
            .collect()
    };
    if records.is_empty() {
        return Err(FormatError::Xml("no mods records found".to_owned()));
    }
    let mut items = Vec::new();
    for record in records {
        let host = mods_children(record, "relatedItem")
            .into_iter()
            .find(|item| item.attribute("type") == Some("host"));
        let genre = mods_text(record, &["genre"])
            .unwrap_or_default()
            .to_ascii_lowercase();
        let kind = match genre.as_str() {
            "article" | "journal article" | "journalArticle" => ItemKind::JournalArticle,
            "book" => ItemKind::Book,
            "book chapter" | "chapter" => ItemKind::BookSection,
            "conference paper" | "proceedings" | "conference publication" => {
                ItemKind::ConferencePaper
            }
            "thesis" | "dissertation" => ItemKind::Thesis,
            "report" | "technical report" => ItemKind::Report,
            "web page" | "website" | "webpage" => ItemKind::Webpage,
            _ if host.is_some() => ItemKind::JournalArticle,
            _ => ItemKind::Document,
        };
        let mut item = Item::new(library, kind);
        let mut title = mods_text(record, &["titleInfo", "title"]).unwrap_or_default();
        if let Some(subtitle) = mods_text(record, &["titleInfo", "subTitle"]) {
            if !title.is_empty() {
                title.push_str(": ");
            }
            title.push_str(&subtitle);
        }
        item.set_field(
            "title",
            if title.is_empty() {
                "Untitled".to_owned()
            } else {
                title
            },
        )?;
        for name in mods_children(record, "name") {
            let mut creator = Creator {
                name: mods_person_name(name),
                role: mods_role(name),
                order: item.creators.len() as u32,
            };
            if matches!(&creator.name, CreatorName::Organization { name } if name.is_empty()) {
                continue;
            }
            creator.order = item.creators.len() as u32;
            item.creators.push(creator);
        }
        if let Some(date) = mods_text(record, &["originInfo", "dateIssued"]) {
            item.set_field("date", date)?;
        }
        if let Some(publisher) = mods_text(record, &["originInfo", "publisher"]) {
            item.set_field("publisher", publisher)?;
        }
        if let Some(abstract_text) = mods_text(record, &["abstract"]) {
            item.set_field("abstractNote", abstract_text)?;
        }
        if let Some(language) = mods_text(record, &["language", "languageTerm"]) {
            item.set_field("language", language)?;
        }
        for url in mods_texts(record, &["location", "url"]) {
            item.set_field("url", url)?;
            break;
        }
        if let Some(doi) = mods_identifiers(record, "doi").into_iter().next() {
            item.set_field("DOI", doi)?;
        }
        if let Some(isbn) = mods_identifiers(record, "isbn").into_iter().next() {
            item.set_field("isbn", isbn)?;
        }
        if let Some(issn) = mods_identifiers(record, "issn").into_iter().next() {
            item.set_field("issn", issn)?;
        }
        if let Some(id) = mods_text(record, &["recordInfo", "recordIdentifier"]) {
            item.set_field("_modsId", id)?;
        }
        if let Some(host) = host {
            if let Some(journal) = mods_text(host, &["titleInfo", "title"]) {
                item.set_field("publicationTitle", journal)?;
            }
            let details = mods_children(host, "part")
                .into_iter()
                .flat_map(|part| mods_children(part, "detail"))
                .collect::<Vec<_>>();
            let detail_number = |type_attr: &str| {
                details
                    .iter()
                    .find(|detail| detail.attribute("type") == Some(type_attr))
                    .and_then(|detail| mods_text(*detail, &["number"]))
            };
            if let Some(volume) = detail_number("volume") {
                item.set_field("volume", volume)?;
            }
            if let Some(issue) = detail_number("issue") {
                item.set_field("issue", issue)?;
            }
            if let Some(start) = mods_text(host, &["part", "extent", "start"]) {
                let end = mods_text(host, &["part", "extent", "end"]);
                let pages = match end {
                    Some(end) if end != start => format!("{start}-{end}"),
                    _ => start,
                };
                item.set_field("pages", pages)?;
            }
        }
        items.push(item);
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_records_parse_into_typed_items() {
        let xml = r#"<?xml version="1.0"?>
<modsCollection xmlns="http://www.loc.gov/mods/v3">
  <mods>
    <titleInfo><title>Deep Learning</title><subTitle>A Modern Approach</subTitle></titleInfo>
    <name type="personal">
      <namePart type="given">Ian</namePart>
      <namePart type="family">Goodfellow</namePart>
      <role><roleTerm type="text">author</roleTerm></role>
    </name>
    <name type="personal">
      <namePart type="given">Yoshua</namePart>
      <namePart type="family">Bengio</namePart>
      <role><roleTerm type="text">editor</roleTerm></role>
    </name>
    <genre>article</genre>
    <originInfo>
      <dateIssued>2016</dateIssued>
      <publisher>MIT Press</publisher>
    </originInfo>
    <abstract>Deep learning overview.</abstract>
    <identifier type="doi">10.1000/test-mods</identifier>
    <identifier type="isbn">9780262035613</identifier>
    <language><languageTerm>eng</languageTerm></language>
    <location><url>https://example.org/dl</url></location>
    <recordInfo><recordIdentifier>mods-42</recordIdentifier></recordInfo>
    <relatedItem type="host">
      <titleInfo><title>Nature</title></titleInfo>
      <part>
        <detail type="volume"><number>521</number></detail>
        <detail type="issue"><number>7553</number></detail>
        <extent unit="page"><start>436</start><end>444</end></extent>
      </part>
    </relatedItem>
  </mods>
</modsCollection>"#;
        let items = items_from_mods(LibraryId::new(), xml).unwrap();
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.kind, ItemKind::JournalArticle);
        assert_eq!(
            item.fields.get("title").map(|v| v.as_text().to_owned()),
            Some("Deep Learning: A Modern Approach".to_owned())
        );
        assert_eq!(item.creators.len(), 2);
        assert!(matches!(item.creators[0].role, CreatorRole::Author));
        assert!(matches!(item.creators[1].role, CreatorRole::Editor));
        assert_eq!(
            item.fields
                .get("publicationTitle")
                .map(|v| v.as_text().to_owned()),
            Some("Nature".to_owned())
        );
        assert_eq!(
            item.fields.get("volume").map(|v| v.as_text().to_owned()),
            Some("521".to_owned())
        );
        assert_eq!(
            item.fields.get("issue").map(|v| v.as_text().to_owned()),
            Some("7553".to_owned())
        );
        assert_eq!(
            item.fields.get("pages").map(|v| v.as_text().to_owned()),
            Some("436-444".to_owned())
        );
        assert_eq!(
            item.fields.get("DOI").map(|v| v.as_text().to_owned()),
            Some("10.1000/test-mods".to_owned())
        );
        assert_eq!(
            item.fields.get("_modsId").map(|v| v.as_text().to_owned()),
            Some("mods-42".to_owned())
        );
    }

    use super::*;
    use studium_core::LibraryId;

    #[test]
    fn parses_bibtex_entry_and_nested_values() {
        let entries = parse_bibtex(
            r#"
            @article{doe2020memory,
              author = {Doe, Jane and John Smith},
              title = {Memory {Safety} in Systems},
              journal = {Journal of Rust},
              year = {2020},
              doi = {10.1000/test},
              abstract = {A paper with braces \{literal\}.}
            }
            "#,
        )
        .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].entry_type, "article");
        assert_eq!(entries[0].fields["title"], "Memory Safety in Systems");
        assert_eq!(
            entries[0].fields["abstract"],
            "A paper with braces {literal}."
        );
    }

    #[test]
    fn maps_entry_to_domain_item() {
        let entry = parse_bibtex(
            "@inproceedings{smith2024rust, author={Smith, John and Doe, Jane}, title={Rust Systems}, booktitle={Systems Conf}, year={2024}}",
        )
        .unwrap()
        .remove(0);
        let item = item_from_bibtex_entry(LibraryId::new(), &entry).unwrap();
        assert_eq!(item.kind, ItemKind::ConferencePaper);
        assert_eq!(item.creators.len(), 2);
        assert!(!item.fields.contains_key("publicationTitle"));
        assert_eq!(item.fields["bookTitle"].as_text(), "Systems Conf");
        assert_eq!(item.fields["date"].as_text(), "2024");
    }

    #[test]
    fn exported_bibtex_round_trips_core_metadata() {
        let entry = parse_bibtex(
            "@article{doe2020memory, author={Doe, Jane}, title={Memory Safety}, journal={Journal}, year={2020}}",
        )
        .unwrap()
        .remove(0);
        let item = item_from_bibtex_entry(LibraryId::new(), &entry).unwrap();
        let exported = export_bibtex(&[item]);
        let round_tripped = parse_bibtex(&exported).unwrap().remove(0);
        assert_eq!(round_tripped.key, "doe2020memory");
        assert_eq!(round_tripped.fields["author"], "Doe, Jane");
        assert_eq!(round_tripped.fields["title"], "Memory Safety");
    }

    #[test]
    fn csl_json_maps_domain_fields_creators_tags_and_unknowns() {
        let parsed = parse_csl_json(
            r#"[{
                "id":"work-1",
                "type":"article-journal",
                "title":"Memory safety",
                "author":[{"given":"Ada","family":"Lovelace"}],
                "editor":[{"literal":"ACM Editorial Board"}],
                "issued":{"date-parts":[[2024,3,2]]},
                "container-title":"Journal of Systems",
                "DOI":"10.1/test",
                "abstract":"Abstract",
                "keyword":"rust, memory",
                "custom-note":"preserve me"
            }]"#,
        )
        .unwrap();
        let item = item_from_csl_item(LibraryId::new(), &parsed[0]).unwrap();
        assert_eq!(item.kind, ItemKind::JournalArticle);
        assert_eq!(item.creators.len(), 2);
        assert_eq!(item.fields["date"].as_text(), "2024-03-02");
        assert!(item.tags.contains("rust"));
        assert!(item.fields["_cslUnknown"].as_text().contains("custom-note"));
        let exported = export_csl_json(&[item]).unwrap();
        assert!(exported.contains("work-1"));
        assert!(exported.contains("custom-note"));
        assert!(exported.contains("Lovelace"));
    }

    #[test]
    fn csl_export_uses_stable_type_and_date_parts() {
        let mut item = Item::new(LibraryId::new(), ItemKind::ConferencePaper);
        item.set_field("title", "Paper").unwrap();
        item.set_field("date", "2024-05-06").unwrap();
        item.creators.push(Creator::person("Ada", "Lovelace", 0));
        let csl = item_to_csl_item(&item);
        assert_eq!(csl.item_type, "paper-conference");
        assert_eq!(csl.issued.unwrap().date_parts, vec![vec![2024, 5, 6]]);
        assert_eq!(csl.author[0].family.as_deref(), Some("Lovelace"));
    }

    #[test]
    fn ris_round_trip_preserves_core_metadata_and_unknown_tags() {
        let entries = parse_ris(
            "TY  - JOUR\nID  - ris-1\nTI  - Memory safety\nAU  - Hopper, Grace\nED  - Editor, Eve\nPY  - 2024\nJO  - Journal of RIS\nDO  - 10.3/ris\nSP  - 10\nEP  - 20\nKW  - rust\nZZ  - preserved\nER  - \n",
        )
        .unwrap();
        let item = item_from_ris_entry(LibraryId::new(), &entries[0]).unwrap();
        assert_eq!(item.kind, ItemKind::JournalArticle);
        assert_eq!(item.creators.len(), 2);
        assert_eq!(item.fields["pages"].as_text(), "10-20");
        assert!(item.tags.contains("rust"));
        let exported = export_ris(&[item]).unwrap();
        assert!(exported.contains("ID  - ris-1"));
        assert!(exported.contains("ZZ  - preserved"));
        let round_trip = parse_ris(&exported).unwrap();
        assert_eq!(round_trip[0].entry_type, "JOUR");
        assert_eq!(round_trip[0].fields["AU"][0], "Hopper, Grace");
    }
}
