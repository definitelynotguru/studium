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
