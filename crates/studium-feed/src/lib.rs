//! RSS/Atom/JSON feed fetching and parsing for Studium.

use studium_core::{Error, Result};

/// A normalized feed parsed from any supported syndication format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFeed {
    pub title: String,
    pub entries: Vec<ParsedEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEntry {
    pub guid: String,
    pub title: String,
    pub url: Option<String>,
    pub summary: String,
    pub published: Option<String>,
    pub categories: Vec<String>,
    pub authors: Vec<String>,
}

/// Fetch and parse a feed URL, returning a normalized representation.
pub fn fetch_feed(url: &str) -> Result<ParsedFeed> {
    let body = ureq::get(url)
        .call()
        .map_err(|e| Error::invalid("feed", format!("fetch failed for {url}: {e}")))?
        .into_body()
        .read_to_string()
        .map_err(|e| Error::invalid("feed", format!("could not read response body: {e}")))?;
    parse_feed(&body)
}

/// Parse feed bytes (Atom, RSS 2.0/1.0/0.x, JSON Feed).
pub fn parse_feed(body: &str) -> Result<ParsedFeed> {
    let feed = feed_rs::parser::parse(body.as_bytes())
        .map_err(|e| Error::invalid("feed", format!("unparseable feed document: {e}")))?;
    let title = feed
        .title
        .map(|t| t.content)
        .unwrap_or_else(|| "Untitled feed".to_string());
    let entries = feed
        .entries
        .into_iter()
        .map(|entry| {
            let guid = if entry.id.is_empty() {
                entry
                    .links
                    .first()
                    .map(|l| l.href.clone())
                    .unwrap_or_default()
            } else {
                entry.id
            };
            let summary = entry
                .summary
                .map(|t| t.content)
                .or_else(|| entry.content.and_then(|c| c.body))
                .unwrap_or_default();
            ParsedEntry {
                guid,
                title: entry
                    .title
                    .map(|t| t.content)
                    .unwrap_or_else(|| "Untitled entry".to_string()),
                url: entry.links.first().map(|l| l.href.clone()),
                summary,
                published: entry.published.or(entry.updated).map(|dt| dt.to_string()),
                categories: entry
                    .categories
                    .into_iter()
                    .map(|category| category.term)
                    .filter(|term| !term.trim().is_empty())
                    .collect(),
                authors: entry
                    .authors
                    .into_iter()
                    .filter_map(|person| person.name)
                    .filter(|name| !name.trim().is_empty())
                    .collect(),
            }
        })
        .collect();
    Ok(ParsedFeed { title, entries })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rss_feeds() {
        let xml = r#"<?xml version="1.0"?>
<rss version="2.0"><channel><title>Test feed</title>
<item><guid>g1</guid><title>Entry one</title><link>https://x/1</link><pubDate>Mon, 01 Jan 2024 00:00:00 GMT</pubDate></item>
<item><guid>g2</guid><title>Entry two</title><link>https://x/2</link></item>
</channel></rss>"#;
        let feed = parse_feed(xml).unwrap();
        assert_eq!(feed.title, "Test feed");
        assert_eq!(feed.entries.len(), 2);
        assert_eq!(feed.entries[0].guid, "g1");
        assert_eq!(feed.entries[0].url.as_deref(), Some("https://x/1"));
        assert!(feed.entries[0].published.is_some());
    }

    #[test]
    fn parses_atom_feeds() {
        let xml = r#"<?xml version="1.0"?>
<feed xmlns="http://www.w3.org/2005/Atom"><title>Atom test</title>
<entry><id>a1</id><title>Atom entry</title><link href="https://x/a1"/><summary>sum</summary></entry>
</feed>"#;
        let feed = parse_feed(xml).unwrap();
        assert_eq!(feed.title, "Atom test");
        assert_eq!(feed.entries[0].summary, "sum");
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_feed("<html><body>nope</body></html>").is_err());
    }
}

/// Parse an OPML subscription list into `(title, xml_url)` pairs.
pub fn parse_opml(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find("<outline") {
        rest = &rest[start + 8..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end.min(rest.len())];
        rest = &rest[end.min(rest.len())..];
        let xml_url = attr(tag, "xmlUrl").or_else(|| attr(tag, "xmlurl"));
        if let Some(url) = xml_url {
            let title = attr(tag, "title")
                .or_else(|| attr(tag, "text"))
                .unwrap_or_else(|| url.clone());
            out.push((title, url));
        }
    }
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let needle = format!("{name}={quote}");
        if let Some(pos) = tag.find(&needle) {
            let value_start = pos + needle.len();
            let rest = &tag[value_start..];
            if let Some(end) = rest.find(quote) {
                return Some(unescape_xml(&rest[..end]));
            }
        }
    }
    None
}

/// Generate an OPML subscription list document.
pub fn generate_opml(title: &str, feeds: &[(String, String)]) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n<head><title>{}</title></head>\n<body>\n",
        escape_xml(title)
    );
    for (feed_title, url) in feeds {
        out.push_str(&format!(
            "<outline type=\"rss\" text=\"{}\" title=\"{}\" xmlUrl=\"{}\"/>\n",
            escape_xml(feed_title),
            escape_xml(feed_title),
            escape_xml(url)
        ));
    }
    out.push_str("</body>\n</opml>\n");
    out
}

fn unescape_xml(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod opml_tests {
    use super::*;

    #[test]
    fn opml_round_trips_subscriptions() {
        let feeds = vec![
            (
                "Nature News".to_string(),
                "https://nature.com/feed".to_string(),
            ),
            (
                "arXiv CS".to_string(),
                "https://arxiv.org/rss/cs".to_string(),
            ),
        ];
        let opml = generate_opml("My subscriptions", &feeds);
        let parsed = parse_opml(&opml);
        assert_eq!(parsed, feeds, "subscriptions round-trip");
    }

    #[test]
    fn opml_escapes_special_characters() {
        let feeds = vec![(
            "A & B <Feed>".to_string(),
            "https://x.com/f?a=1&b=2".to_string(),
        )];
        let parsed = parse_opml(&generate_opml("t", &feeds));
        assert_eq!(parsed, feeds);
    }
}
