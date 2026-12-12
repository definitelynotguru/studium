#![forbid(unsafe_code)]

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

#[cfg(test)]
mod tests {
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
}
