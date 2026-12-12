#![forbid(unsafe_code)]

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use studium_core::{
    Creator, CreatorName, CreatorRole, ExternalWork, GraphEdge, Item, ItemId, ItemKind, LibraryId,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KnowledgeGraph {
    pub edges: Vec<GraphEdge>,
}

impl KnowledgeGraph {
    pub fn new(edges: Vec<GraphEdge>) -> Self {
        Self { edges }
    }

    pub fn neighborhood(&self, item_id: ItemId, depth: u8) -> BTreeMap<ItemId, u8> {
        let mut seen = BTreeMap::from([(item_id, 0)]);
        let mut frontier = BTreeSet::from([item_id]);
        for level in 1..=depth {
            let mut next = BTreeSet::new();
            for edge in &self.edges {
                for current in &frontier {
                    let candidate = if edge.source == *current {
                        Some(edge.target)
                    } else if edge.target == *current {
                        Some(edge.source)
                    } else {
                        None
                    };
                    if let Some(candidate) = candidate {
                        if !seen.contains_key(&candidate) {
                            seen.insert(candidate, level);
                            next.insert(candidate);
                        }
                    }
                }
            }
            frontier = next;
        }
        seen
    }
}

/// Project an external scholarly work into a collected library item.
///
/// This conversion is explicit: discovery records remain external until the user
/// chooses identifier import or collection, so discovery never pollutes the library.
pub fn item_from_external_work(
    library: LibraryId,
    work: &ExternalWork,
) -> studium_core::Result<Item> {
    let kind = match work.work_type.as_deref().unwrap_or("article") {
        "book" => ItemKind::Book,
        "book-chapter" => ItemKind::BookSection,
        "dataset" => ItemKind::Dataset,
        "dissertation" => ItemKind::Thesis,
        "preprint" => ItemKind::Preprint,
        "report" => ItemKind::Report,
        _ => ItemKind::JournalArticle,
    };
    let mut item = Item::new(library, kind);
    item.set_field("title", work.title.as_str())?;
    item.set_field("_openAlexId", work.id.as_str())?;
    if work.is_retracted {
        item.set_field("retracted", "true")?;
    }
    if let Some(doi) = &work.doi {
        item.set_field("DOI", doi.as_str())?;
    }
    if let Some(year) = work.publication_year {
        item.set_field("date", year.to_string())?;
    }
    for (order, author) in work.authorships.iter().enumerate() {
        item.creators.push(Creator {
            name: display_name_to_creator(author),
            role: CreatorRole::Author,
            order: order as u32,
        });
    }
    if !work.topics.is_empty() {
        for topic in &work.topics {
            item.add_tag(topic.as_str())?;
        }
    }
    Ok(item)
}

fn display_name_to_creator(value: &str) -> CreatorName {
    let value = value.trim();
    let Some((first, last)) = value.rsplit_once(' ') else {
        return CreatorName::Organization {
            name: value.to_owned(),
        };
    };
    CreatorName::Person {
        first: first.to_owned(),
        last: last.to_owned(),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EnrichmentError {
    #[error(transparent)]
    Http(#[from] ureq::Error),
    #[error("the provider response did not contain a work id or title")]
    MalformedResponse,
    #[error("unsupported scholarly identifier `{0}`")]
    UnsupportedIdentifier(String),
}

pub type EnrichmentResult<T> = std::result::Result<T, EnrichmentError>;

/// Synchronous scholarly-work enrichment provider seam.
///
/// Callers are expected to run implementations off interactive/UI threads. Keeping the
/// seam synchronous makes the network policy explicit and easy to wrap in latest-wins
/// background work without embedding a runtime choice in the graph crate.
pub trait WorkEnrichmentProvider {
    fn work_by_doi(&self, doi: &str) -> EnrichmentResult<Option<ExternalWork>>;
    fn work_by_pmid(&self, pmid: &str) -> EnrichmentResult<Option<ExternalWork>>;
    fn search_work(&self, title: &str) -> EnrichmentResult<Option<ExternalWork>>;
    fn work(&self, openalex_id: &str) -> EnrichmentResult<Option<ExternalWork>>;
    fn citing_works(&self, openalex_id: &str, limit: usize) -> EnrichmentResult<Vec<ExternalWork>>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkEnrichment {
    pub work: ExternalWork,
    pub discovered: Vec<ExternalWork>,
    pub discovery_failures: usize,
}

pub fn enrich_item_metadata(
    provider: &dyn WorkEnrichmentProvider,
    item: &Item,
    discover: usize,
) -> EnrichmentResult<Option<WorkEnrichment>> {
    let doi = item
        .fields
        .get("doi")
        .or_else(|| item.fields.get("DOI"))
        .map(|value| value.as_text());
    let work = if let Some(doi) = doi.filter(|doi| !doi.trim().is_empty()) {
        provider.work_by_doi(&doi)?
    } else {
        provider.search_work(&item.title())?
    };
    let Some(work) = work else {
        return Ok(None);
    };
    let mut discovered = Vec::new();
    let mut discovery_failures = 0usize;
    let reference_limit = discover.div_ceil(2);
    let citing_limit = discover.saturating_sub(reference_limit.min(discover));
    for external_id in work.referenced_work_ids.iter().take(reference_limit) {
        match provider.work(external_id) {
            Ok(Some(referenced)) => discovered.push(referenced),
            Ok(None) | Err(_) => discovery_failures += 1,
        }
    }
    match provider.citing_works(&work.id, citing_limit) {
        Ok(citing) => discovered.extend(citing),
        Err(_) => discovery_failures += citing_limit,
    }
    Ok(Some(WorkEnrichment {
        work,
        discovered,
        discovery_failures,
    }))
}

pub fn work_by_identifier(
    provider: &dyn WorkEnrichmentProvider,
    identifier: &str,
) -> EnrichmentResult<Option<ExternalWork>> {
    let identifier = identifier.trim();
    let lowercase = identifier.to_ascii_lowercase();
    if lowercase.starts_with("pmid:") {
        return provider.work_by_pmid(identifier[5..].trim());
    }
    if lowercase.starts_with("arxiv:") {
        return provider.work_by_doi(&format!("10.48550/arXiv.{}", identifier[6..].trim()));
    }
    if lowercase.contains("arxiv.org/abs/") {
        let id = identifier
            .split("arxiv.org/abs/")
            .nth(1)
            .unwrap_or_default()
            .trim_end_matches('/')
            .trim();
        return provider.work_by_doi(&format!("10.48550/arXiv.{id}"));
    }
    if identifier.bytes().all(|byte| byte.is_ascii_digit()) && (6..=10).contains(&identifier.len())
    {
        return provider.work_by_pmid(identifier);
    }
    if looks_like_arxiv_id(identifier) {
        return provider.work_by_doi(&format!("10.48550/arXiv.{identifier}"));
    }
    if lowercase.starts_with("10.")
        || lowercase.starts_with("doi:")
        || lowercase.contains("doi.org/")
    {
        return provider.work_by_doi(identifier);
    }
    Err(EnrichmentError::UnsupportedIdentifier(
        identifier.to_owned(),
    ))
}

fn looks_like_arxiv_id(identifier: &str) -> bool {
    let (prefix, suffix) = identifier.split_once('/').unwrap_or((identifier, ""));
    if !suffix.is_empty() {
        return matches!(
            prefix,
            "astro-ph"
                | "cond-mat"
                | "cs"
                | "econ"
                | "eess"
                | "gr-qc"
                | "hep-ex"
                | "hep-lat"
                | "hep-ph"
                | "hep-th"
                | "math"
                | "math-ph"
                | "nlin"
                | "nucl-ex"
                | "nucl-th"
                | "physics"
                | "q-bio"
                | "q-fin"
                | "quant-ph"
                | "stat"
        );
    }
    let mut parts = identifier.split('.');
    let Some(date) = parts.next() else {
        return false;
    };
    let Some(number) = parts.next() else {
        return false;
    };
    parts.next().is_none()
        && date.len() == 4
        && date.bytes().all(|byte| byte.is_ascii_digit())
        && (4..=5).contains(&number.len())
        && number.bytes().all(|byte| byte.is_ascii_digit())
}

#[derive(Debug, Clone)]
pub struct OpenAlexClient {
    base_url: String,
    contact: Option<String>,
}

impl Default for OpenAlexClient {
    fn default() -> Self {
        Self::new(None::<String>)
    }
}

impl OpenAlexClient {
    pub fn new(contact: Option<impl Into<String>>) -> Self {
        Self {
            base_url: "https://api.openalex.org".to_owned(),
            contact: contact.map(Into::into),
        }
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_owned();
        self
    }

    fn get_json<T: for<'de> Deserialize<'de>>(&self, url: &str) -> EnrichmentResult<Option<T>> {
        let mut request = ureq::get(url).header(
            "User-Agent",
            "Studium/0.1 (local-first research workspace; https://github.com/definitelynotguru/studium)",
        );
        if let Some(contact) = &self.contact {
            request = request.header("From", contact);
        }
        match request.call() {
            Ok(mut response) => Ok(Some(response.body_mut().read_json::<T>()?)),
            Err(ureq::Error::StatusCode(404)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn endpoint(&self, path: &str, query: &[(&str, &str)]) -> String {
        let mut url = format!("{}{path}", self.base_url);
        let mut first = true;
        for (key, value) in query {
            url.push(if first { '?' } else { '&' });
            first = false;
            url.push_str(key);
            url.push('=');
            url.push_str(&percent_encode(value));
        }
        if let Some(contact) = &self.contact {
            url.push(if first { '?' } else { '&' });
            url.push_str("mailto=");
            url.push_str(&percent_encode(contact));
        }
        url
    }
}

impl WorkEnrichmentProvider for OpenAlexClient {
    fn work_by_doi(&self, doi: &str) -> EnrichmentResult<Option<ExternalWork>> {
        let normalized = normalize_doi(doi);
        let encoded = percent_encode(&normalized);
        let url = self.endpoint(&format!("/works/doi:{encoded}"), &[]);
        Ok(self
            .get_json::<OpenAlexWork>(&url)?
            .map(OpenAlexWork::into_external_work))
    }

    fn work_by_pmid(&self, pmid: &str) -> EnrichmentResult<Option<ExternalWork>> {
        let url = self.endpoint(&format!("/works/pmid:{}", percent_encode(pmid.trim())), &[]);
        Ok(self
            .get_json::<OpenAlexWork>(&url)?
            .map(OpenAlexWork::into_external_work))
    }

    fn search_work(&self, title: &str) -> EnrichmentResult<Option<ExternalWork>> {
        let url = self.endpoint(
            "/works",
            &[
                ("search", title),
                ("per-page", "1"),
                ("sort", "cited_by_count:desc"),
            ],
        );
        let Some(results) = self.get_json::<OpenAlexResults>(&url)? else {
            return Ok(None);
        };
        Ok(results
            .results
            .into_iter()
            .next()
            .map(OpenAlexWork::into_external_work))
    }

    fn work(&self, openalex_id: &str) -> EnrichmentResult<Option<ExternalWork>> {
        let id = openalex_id
            .strip_prefix("https://openalex.org/")
            .unwrap_or(openalex_id);
        let url = self.endpoint(&format!("/works/{}", percent_encode(id)), &[]);
        Ok(self
            .get_json::<OpenAlexWork>(&url)?
            .map(OpenAlexWork::into_external_work))
    }

    fn citing_works(&self, openalex_id: &str, limit: usize) -> EnrichmentResult<Vec<ExternalWork>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let id = openalex_id
            .strip_prefix("https://openalex.org/")
            .unwrap_or(openalex_id);
        let url = self.endpoint(
            "/works",
            &[
                ("filter", &format!("cites:{id}")),
                ("per-page", &limit.min(200).to_string()),
                ("sort", "cited_by_count:desc"),
            ],
        );
        let Some(results) = self.get_json::<OpenAlexResults>(&url)? else {
            return Ok(Vec::new());
        };
        Ok(results
            .results
            .into_iter()
            .map(OpenAlexWork::into_external_work)
            .collect())
    }
}

pub fn normalize_doi(doi: &str) -> String {
    doi.trim()
        .trim_start_matches("https://doi.org/")
        .trim_start_matches("http://doi.org/")
        .trim_start_matches("doi:")
        .to_owned()
}

fn percent_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    encoded
}

#[derive(Debug, Deserialize)]
struct OpenAlexResults {
    #[serde(default)]
    results: Vec<OpenAlexWork>,
}

#[derive(Debug, Deserialize)]
struct OpenAlexWork {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    doi: Option<String>,
    #[serde(rename = "type", default)]
    work_type: Option<String>,
    #[serde(default)]
    publication_year: Option<i32>,
    #[serde(default)]
    cited_by_count: u64,
    #[serde(default)]
    authorships: Vec<OpenAlexAuthorship>,
    #[serde(default)]
    primary_topic: Option<OpenAlexTopic>,
    #[serde(default)]
    referenced_works: Vec<String>,
    #[serde(default)]
    is_retracted: bool,
}

impl OpenAlexWork {
    fn into_external_work(self) -> ExternalWork {
        ExternalWork {
            id: self.id,
            title: self
                .title
                .unwrap_or_else(|| "Untitled external work".to_owned()),
            doi: self.doi.map(|doi| normalize_doi(&doi)),
            work_type: self.work_type,
            publication_year: self.publication_year,
            cited_by_count: self.cited_by_count,
            authorships: self
                .authorships
                .into_iter()
                .filter_map(|authorship| authorship.author.and_then(|author| author.display_name))
                .collect(),
            topics: self
                .primary_topic
                .and_then(|topic| topic.display_name)
                .into_iter()
                .collect(),
            referenced_work_ids: self.referenced_works,
            is_retracted: self.is_retracted,
        }
    }
}

#[derive(Debug, Deserialize)]
struct OpenAlexAuthorship {
    #[serde(default)]
    author: Option<OpenAlexAuthor>,
}

#[derive(Debug, Deserialize)]
struct OpenAlexAuthor {
    #[serde(default)]
    display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenAlexTopic {
    #[serde(default)]
    display_name: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use studium_core::{Provenance, RelationshipKind};

    #[test]
    fn neighborhood_assigns_depth() {
        let a = ItemId::new();
        let b = ItemId::new();
        let c = ItemId::new();
        let edge = |source, target| GraphEdge {
            source,
            target,
            kind: RelationshipKind::Cites,
            provenance: Provenance::User,
            confidence: 1.0,
            evidence: None,
        };
        let graph = KnowledgeGraph::new(vec![edge(a, b), edge(b, c)]);
        let neighborhood = graph.neighborhood(a, 2);
        assert_eq!(neighborhood[&a], 0);
        assert_eq!(neighborhood[&b], 1);
        assert_eq!(neighborhood[&c], 2);
    }

    #[test]
    fn percent_encoding_preserves_url_unreserved_characters() {
        assert_eq!(percent_encode("10.1234/a b+c"), "10.1234%2Fa%20b%2Bc");
    }

    #[test]
    fn openalex_work_converts_to_external_work() {
        let work: OpenAlexWork = serde_json::from_str(
            r#"{
            "id":"https://openalex.org/W1",
            "title":"Memory safety",
            "doi":"https://doi.org/10.1234/test",
            "publication_year":2024,
            "cited_by_count":9,
            "authorships":[{"author":{"display_name":"Ada"}}],
            "referenced_works":["https://openalex.org/W0"]
        }"#,
        )
        .unwrap();
        let external = work.into_external_work();
        assert!(!external.is_retracted, "unmarked works are not retracted");
        assert_eq!(external.doi.as_deref(), Some("10.1234/test"));
        assert_eq!(external.authorships, vec!["Ada"]);
        assert_eq!(
            external.referenced_work_ids,
            vec!["https://openalex.org/W0"]
        );
    }

    #[test]
    fn openalex_retraction_parses() {
        let work: OpenAlexWork = serde_json::from_str(
            r#"{"id":"https://openalex.org/W2","title":"Bad paper","is_retracted":true}"#,
        )
        .unwrap();
        assert!(work.into_external_work().is_retracted);
    }

    #[test]
    fn external_work_projects_into_collected_item() {
        let work = ExternalWork {
            id: "https://openalex.org/W1".into(),
            title: "Memory safety".into(),
            doi: Some("10.1/test".into()),
            work_type: Some("preprint".into()),
            publication_year: Some(2024),
            cited_by_count: 1,
            authorships: vec!["Ada Lovelace".into()],
            topics: vec!["Memory safety".into()],
            referenced_work_ids: vec![],
            is_retracted: false,
        };
        let item = item_from_external_work(studium_core::LibraryId::new(), &work).unwrap();
        assert_eq!(item.kind, ItemKind::Preprint);
        assert_eq!(item.fields["DOI"].as_text(), "10.1/test");
        assert_eq!(item.creators[0].name.display(), "Lovelace, Ada");
        assert!(item.tags.contains("Memory safety"));
    }

    #[test]
    fn identifier_classifier_recognizes_arxiv_forms() {
        assert!(looks_like_arxiv_id("1706.03762"));
        assert!(looks_like_arxiv_id("hep-ph/9905221"));
        assert!(!looks_like_arxiv_id("10.1038/nature12373"));
    }

    struct MockProvider;

    impl WorkEnrichmentProvider for MockProvider {
        fn work_by_doi(&self, doi: &str) -> EnrichmentResult<Option<ExternalWork>> {
            assert_eq!(doi, "10.1/test");
            Ok(Some(ExternalWork {
                id: "work".into(),
                title: "Matched".into(),
                doi: Some(doi.into()),
                work_type: Some("article".into()),
                publication_year: Some(2024),
                cited_by_count: 1,
                authorships: vec![],
                topics: vec![],
                referenced_work_ids: vec!["reference".into()],
                is_retracted: false,
            }))
        }

        fn work_by_pmid(&self, _pmid: &str) -> EnrichmentResult<Option<ExternalWork>> {
            unreachable!()
        }

        fn search_work(&self, _title: &str) -> EnrichmentResult<Option<ExternalWork>> {
            unreachable!()
        }

        fn work(&self, openalex_id: &str) -> EnrichmentResult<Option<ExternalWork>> {
            assert_eq!(openalex_id, "reference");
            Ok(Some(ExternalWork {
                id: openalex_id.into(),
                title: "Reference".into(),
                doi: None,
                work_type: None,
                publication_year: None,
                cited_by_count: 0,
                authorships: vec![],
                topics: vec![],
                referenced_work_ids: vec![],
                is_retracted: false,
            }))
        }

        fn citing_works(
            &self,
            openalex_id: &str,
            _limit: usize,
        ) -> EnrichmentResult<Vec<ExternalWork>> {
            assert_eq!(openalex_id, "work");
            Ok(vec![ExternalWork {
                id: "citing".into(),
                title: "Citing work".into(),
                doi: None,
                work_type: None,
                publication_year: None,
                cited_by_count: 0,
                authorships: vec![],
                topics: vec![],
                referenced_work_ids: vec![],
                is_retracted: false,
            }])
        }
    }

    #[test]
    fn metadata_enrichment_matches_doi_and_fetches_discovery_context() {
        let mut item = Item::new(
            studium_core::LibraryId::new(),
            studium_core::ItemKind::JournalArticle,
        );
        item.set_field("title", "Local").unwrap();
        item.set_field("DOI", "10.1/test").unwrap();
        let enrichment = enrich_item_metadata(&MockProvider, &item, 1)
            .unwrap()
            .unwrap();
        assert_eq!(enrichment.work.id, "work");
        assert_eq!(enrichment.discovered.len(), 2);
        assert_eq!(enrichment.discovery_failures, 0);
    }

    #[test]
    #[ignore = "hits the live OpenAlex API"]
    fn openalex_live_doi_fetches_reference_citing_author_and_topic_context() {
        let client = OpenAlexClient::default();
        let mut item = Item::new(
            studium_core::LibraryId::new(),
            studium_core::ItemKind::JournalArticle,
        );
        item.set_field("title", "Live OpenAlex fixture").unwrap();
        item.set_field("DOI", "10.1038/nature12373").unwrap();
        let enrichment = enrich_item_metadata(&client, &item, 4).unwrap().unwrap();
        assert!(!enrichment.work.authorships.is_empty());
        assert!(!enrichment.discovered.is_empty());
        assert!(
            work_by_identifier(&client, "pmid:23044704")
                .unwrap()
                .is_some()
        );
        assert!(
            work_by_identifier(&client, "arXiv:1706.03762")
                .unwrap()
                .is_some()
        );
    }
}
