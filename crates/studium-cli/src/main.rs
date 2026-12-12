#![forbid(unsafe_code)]

use clap::{Parser, Subcommand, ValueEnum};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use studium_cite::format_bibliography;
use studium_core::{
    AdvancedSearchQuery, Attachment, AttachmentId, AttachmentLinkMode, Creator, CreatorName,
    CreatorRole, EvidenceCard, EvidencePolarity, EvidenceSourceKind, Hypothesis, Item, ItemId,
    ItemKind, LibraryCommand, LibraryId, MetadataValue, Note, NoteId, ReadingQueueEntry,
    ReadingStatus, ResearchQuestion, SavedSearch, SavedSearchId, SearchClause, SearchField,
    SearchJoinMode, SearchOperator, Workspace, WorkspaceId,
};
use studium_formats::{
    export_bibtex, export_csl_json, export_ris, item_from_bibtex_entry, item_from_csl_item,
    item_from_ris_entry, parse_bibtex, parse_csl_json, parse_ris,
};
use studium_graph::{
    KnowledgeGraph, OpenAlexClient, enrich_item_metadata, item_from_external_work,
    work_by_identifier,
};
use studium_import::{PdfImportOutcome, persist_pdf_import, prepare_pdf_import};
use studium_pdf::rotate_pdf_pages;
use studium_store::Store;
use walkdir::WalkDir;

mod api;

#[derive(Debug, Parser)]
#[command(
    name = "studium",
    version,
    about = "A programmable local-first research workspace"
)]
struct Cli {
    /// SQLite database path
    #[arg(long, global = true)]
    db: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Import documents or bibliographic files
    Import {
        /// File or directory to import
        path: PathBuf,
        /// Password for encrypted PDF files
        #[arg(long)]
        password: Option<String>,
    },
    /// Import a webpage by URL, extracting embedded citation metadata
    ImportUrl {
        /// Webpage URL
        url: String,
    },
    /// Search the local library
    Search {
        /// Quick search text; optional when --clause is used
        query: Option<String>,
        /// Advanced clause as field:operator:value; repeatable
        #[arg(long = "clause")]
        clauses: Vec<String>,
        /// Match any clause instead of all clauses
        #[arg(long)]
        any: bool,
        /// Maximum results
        #[arg(long, default_value_t = 20)]
        limit: u32,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Create, run, list, or delete persistent advanced searches
    SavedSearch {
        #[command(subcommand)]
        command: SavedSearchCommands,
    },
    /// Format bibliography entries
    Cite {
        /// CSL style name
        #[arg(long, default_value = "apa")]
        style: String,
        /// Item IDs; omit to cite the first 100 library items
        item_ids: Vec<String>,
    },
    /// Export the library
    Export {
        /// Export format
        #[arg(long, value_enum, default_value_t = ExportFormat::Bibtex)]
        format: ExportFormat,
        /// Output file; stdout when omitted
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Restrict export to a collection by name or id
        #[arg(long)]
        collection: Option<String>,
    },
    /// Create, edit, inspect, tag, trash, or restore items
    Item {
        #[command(subcommand)]
        command: ItemCommands,
    },
    /// Manage item notes
    Note {
        #[command(subcommand)]
        command: NoteCommands,
    },
    /// Manage collection hierarchies and membership
    Collection {
        #[command(subcommand)]
        command: CollectionCommands,
    },
    /// Subscribe to, refresh, and read syndication feeds
    Feed {
        #[command(subcommand)]
        command: FeedCommands,
    },
    /// Manage research workspaces
    Workspace {
        #[command(subcommand)]
        command: WorkspaceCommands,
    },
    /// Inspect or edit PDF documents
    Pdf {
        #[command(subcommand)]
        command: PdfCommands,
    },
    /// Synchronize the library with a reference-protocol server
    Sync {
        /// Server base URL, e.g. http://localhost:18934
        #[arg(long)]
        server: String,
        /// User id on the server
        #[arg(long)]
        user: String,
        /// API key
        #[arg(long, default_value = "")]
        api_key: String,
    },
    /// Run the programmable local HTTP API on localhost
    Serve {
        /// Listen address; keep loopback-only unless you understand the exposure
        #[arg(long, default_value = "127.0.0.1:8642")]
        addr: String,
    },
    /// Enrich an item from OpenAlex and cache external citation context locally
    Enrich {
        /// Item ID
        item_id: String,
        /// Fetch this many referenced external works for discovery context
        #[arg(long, default_value_t = 5)]
        discover: usize,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Show knowledge-graph relationships
    Graph {
        /// Center item ID
        #[arg(long)]
        item: Option<String>,
        /// Collection name or ID
        #[arg(long)]
        collection: Option<String>,
        /// Neighborhood depth
        #[arg(long, default_value_t = 1)]
        depth: u8,
    },
}

#[derive(Debug, Subcommand)]
enum PdfCommands {
    /// Rotate pages clockwise in-place by 90, 180, or 270 degrees
    Rotate {
        /// PDF file to edit
        path: PathBuf,
        /// Zero-based page indexes; comma-separated or repeated
        #[arg(long, value_delimiter = ',', required = true)]
        pages: Vec<u32>,
        /// Clockwise degrees: 90, 180, or 270
        #[arg(long, default_value_t = 90)]
        degrees: u16,
    },
}

#[derive(Debug, Subcommand)]
enum FeedCommands {
    /// Subscribe to a feed URL
    Add {
        /// Feed URL
        url: String,
    },
    /// Import subscriptions from an OPML file
    ImportOpml {
        /// OPML file path
        path: PathBuf,
    },
    /// Export subscriptions as OPML
    ExportOpml {
        /// Output file; stdout when omitted
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// List subscribed feeds with unread counts
    List,
    /// Unsubscribe from a feed and discard its entries
    Remove {
        /// Feed id or URL
        feed: String,
    },
    /// Refresh feeds, fetching new entries
    Refresh {
        /// Feed id or URL; omit to refresh all
        feed: Option<String>,
    },
    /// List entries for a feed
    Entries {
        /// Feed id or URL
        feed: String,
        /// Only unread entries
        #[arg(long)]
        unread: bool,
    },
    /// Mark a feed entry read
    Read {
        /// Entry id
        entry: String,
    },
    /// Convert a feed entry into a library item
    Convert {
        /// Entry id
        entry: String,
    },
}

#[derive(Debug, Subcommand)]
enum SavedSearchCommands {
    /// Create or replace a persistent advanced search
    Create {
        /// Saved search name
        name: String,
        /// Clause as field:operator:value; repeatable
        #[arg(long = "clause", required = true)]
        clauses: Vec<String>,
        /// Match any clause instead of all clauses
        #[arg(long)]
        any: bool,
    },
    /// Run a saved search by name or id
    Run {
        /// Saved search name or id
        search: String,
        /// Maximum results
        #[arg(long, default_value_t = 20)]
        limit: u32,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// List saved searches
    List,
    /// Delete a saved search by name or id
    Delete {
        /// Saved search name or id
        search: String,
    },
}

#[derive(Debug, Subcommand)]
enum ItemCommands {
    /// Create an item
    Create {
        /// Reference-compatible item kind, such as journalArticle or book
        kind: String,
        /// Item title
        #[arg(long)]
        title: String,
    },
    /// Create a collected item from a DOI, PMID, or arXiv identifier using OpenAlex metadata
    Lookup {
        /// DOI, PMID, arXiv id, or identifier URL
        identifier: String,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Show an item
    Show {
        /// Item ID
        item_id: String,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Merge a duplicate item into the primary item
    Merge {
        /// Item ID to keep
        primary_item_id: String,
        /// Duplicate item ID to merge and move to trash
        duplicate_item_id: String,
    },
    /// Change a bibliographic item type
    Type {
        /// Item ID
        item_id: String,
        /// Reference-compatible item kind, such as journalArticle or book
        kind: String,
    },
    /// Set a metadata field; an empty value removes it
    Set {
        /// Item ID
        item_id: String,
        /// Metadata field key
        key: String,
        /// Metadata field value
        value: String,
    },
    /// Add a creator
    CreatorAdd {
        /// Item ID
        item_id: String,
        /// Given name
        #[arg(long)]
        first: Option<String>,
        /// Family name
        #[arg(long)]
        last: Option<String>,
        /// Organization name
        #[arg(long)]
        organization: Option<String>,
        /// Reference-compatible creator role
        #[arg(long, default_value = "author")]
        role: String,
    },
    /// Add a tag
    TagAdd {
        /// Item ID
        item_id: String,
        /// Tag
        tag: String,
    },
    /// Remove a tag
    TagRemove {
        /// Item ID
        item_id: String,
        /// Tag
        tag: String,
    },
    /// Move an item to trash
    Trash {
        /// Item ID
        item_id: String,
    },
    /// Restore an item from trash
    Restore {
        /// Item ID
        item_id: String,
    },
    /// Permanently delete a trashed item and its child backing items
    Purge {
        /// Item ID
        item_id: String,
    },
    /// List attachments associated with an item
    Attachments {
        /// Item ID
        item_id: String,
    },
}

#[derive(Debug, Subcommand)]
enum WorkspaceCommands {
    /// List workspaces
    List,
    /// Create a workspace
    Create {
        /// Workspace name
        name: String,
    },
    /// Show workspace details
    Show {
        /// Workspace ID or name
        workspace: String,
    },
    /// Add a research question
    Question {
        /// Workspace ID or name
        workspace: String,
        /// Question text
        text: String,
    },
    /// Add a hypothesis
    Hypothesis {
        /// Workspace ID or name
        workspace: String,
        /// Hypothesis statement
        statement: String,
        /// Confidence from 0 to 100
        #[arg(long, default_value_t = 50)]
        confidence: u8,
    },
    /// Link evidence to a hypothesis by hypothesis index
    Evidence {
        /// Workspace ID or name
        workspace: String,
        /// Zero-based hypothesis index
        hypothesis_index: usize,
        /// Evidence item, note-item or annotation-item ID
        item_id: String,
        /// Evidence source kind
        #[arg(long, value_enum, default_value_t = CliEvidenceSourceKind::Item)]
        kind: CliEvidenceSourceKind,
        /// Whether the evidence supports or contradicts the hypothesis
        #[arg(long, value_enum, default_value_t = CliEvidencePolarity::Supports)]
        polarity: CliEvidencePolarity,
        /// Exact excerpt or quote represented by the evidence
        #[arg(long)]
        quote: Option<String>,
        /// Researcher comment about the evidence
        #[arg(long)]
        comment: Option<String>,
    },
    /// Add an item to the reading queue
    Enqueue {
        /// Workspace ID or name
        workspace: String,
        /// Item ID
        item_id: String,
        /// Queue status
        #[arg(long, value_enum, default_value_t = CliReadingStatus::Queued)]
        status: CliReadingStatus,
        /// Priority, lower numbers first
        #[arg(long, default_value_t = 1)]
        priority: u8,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliEvidenceSourceKind {
    Item,
    Note,
    Annotation,
}

impl From<CliEvidenceSourceKind> for EvidenceSourceKind {
    fn from(value: CliEvidenceSourceKind) -> Self {
        match value {
            CliEvidenceSourceKind::Item => Self::Item,
            CliEvidenceSourceKind::Note => Self::Note,
            CliEvidenceSourceKind::Annotation => Self::Annotation,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliEvidencePolarity {
    Supports,
    Contradicts,
    Neutral,
}

impl From<CliEvidencePolarity> for EvidencePolarity {
    fn from(value: CliEvidencePolarity) -> Self {
        match value {
            CliEvidencePolarity::Supports => Self::Supports,
            CliEvidencePolarity::Contradicts => Self::Contradicts,
            CliEvidencePolarity::Neutral => Self::Neutral,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliReadingStatus {
    Queued,
    Reading,
    Skimmed,
    Read,
    Archived,
}

impl From<CliReadingStatus> for ReadingStatus {
    fn from(value: CliReadingStatus) -> Self {
        match value {
            CliReadingStatus::Queued => Self::Queued,
            CliReadingStatus::Reading => Self::Reading,
            CliReadingStatus::Skimmed => Self::Skimmed,
            CliReadingStatus::Read => Self::Read,
            CliReadingStatus::Archived => Self::Archived,
        }
    }
}

#[derive(Debug, Subcommand)]
enum NoteCommands {
    /// Create a plaintext note attached to an item
    Create {
        /// Parent item ID
        item_id: String,
        /// Note title
        #[arg(long)]
        title: String,
        /// Plaintext note body
        #[arg(long)]
        text: String,
    },
    /// List notes attached to an item
    List {
        /// Parent item ID
        item_id: String,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Subcommand)]
enum CollectionCommands {
    /// List collections
    List,
    /// Create a collection
    Create {
        /// Collection name
        name: String,
        /// Parent collection ID
        #[arg(long)]
        parent: Option<String>,
    },
    /// Add an item to a collection
    Add {
        /// Collection ID
        collection_id: String,
        /// Item ID
        item_id: String,
    },
    /// Remove an item from a collection
    Remove {
        /// Collection ID
        collection_id: String,
        /// Item ID
        item_id: String,
    },
    /// List items in a collection
    Items {
        /// Collection ID
        collection_id: String,
    },
    /// Rename a collection
    Rename {
        /// Collection ID
        collection_id: String,
        /// New collection name
        name: String,
    },
    /// Delete a collection and descendant collections
    Delete {
        /// Collection ID
        collection_id: String,
        /// Move member items to trash instead of only removing the collections
        #[arg(long)]
        with_items: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ExportFormat {
    Bibtex,
    Json,
    CslJson,
    Ris,
}

fn run_pdf_command(command: PdfCommands) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        PdfCommands::Rotate {
            path,
            pages,
            degrees,
        } => {
            rotate_pdf_pages(&path, &pages, degrees)?;
            println!(
                "rotated\t{}\tpages={}\tdegrees={degrees}",
                path.display(),
                pages
                    .iter()
                    .map(|page| page.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
    }
    Ok(())
}

fn refresh_feed_entries(
    store: &mut Store,
    feed: &studium_core::Feed,
    parsed: &studium_feed::ParsedFeed,
) -> Result<usize, Box<dyn std::error::Error>> {
    let existing = store.feed_entries(feed.id)?;
    let known: std::collections::BTreeSet<String> =
        existing.iter().map(|e| e.guid.clone()).collect();
    let mut added = 0;
    for entry in &parsed.entries {
        if entry.guid.is_empty() || known.contains(&entry.guid) {
            continue;
        }
        store.upsert_feed_entry(&studium_core::FeedEntry {
            id: studium_core::FeedEntryId::new(),
            feed_id: feed.id,
            guid: entry.guid.clone(),
            title: entry.title.clone(),
            url: entry.url.clone(),
            summary: entry.summary.clone(),
            published: entry.published.clone(),
            read: false,
            item_id: None,
        })?;
        added += 1;
    }
    Ok(added)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    if matches!(&cli.command, Commands::Pdf { .. }) {
        let Commands::Pdf { command } = cli.command else {
            unreachable!()
        };
        return run_pdf_command(command);
    }
    let db = cli.db.unwrap_or_else(default_db_path);
    if let Some(parent) = db.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut store = Store::open(db)?;
    if let Ok(passwords) = store.pdf_passwords() {
        for (path, password) in passwords {
            studium_pdf::register_pdf_password(std::path::Path::new(&path), &password);
        }
    }
    let library = store.ensure_library("My Library")?;

    match cli.command {
        Commands::Import { path, password } => {
            if let Some(password) = password {
                if path.is_dir() {
                    for file in candidate_files(&path) {
                        if file
                            .extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                        {
                            let _ = studium_pdf::set_pdf_password(&file, &password);
                        }
                    }
                } else {
                    studium_pdf::set_pdf_password(&path, &password)
                        .map_err(|error| format!("could not unlock {}: {error}", path.display()))?;
                    let _ = store.save_pdf_password(&path.to_string_lossy(), &password);
                }
            }
            import_path(&mut store, library, &path)?
        }
        Commands::ImportUrl { url } => {
            let meta = studium_import::fetch_webpage_metadata(&url)
                .map_err(|e| -> Box<dyn std::error::Error> { e.to_string().into() })?;
            let item = studium_import::item_from_webpage_metadata(library, &url, &meta)
                .map_err(|e| -> Box<dyn std::error::Error> { e.to_string().into() })?;
            let title = item
                .fields
                .get("title")
                .map(|v| v.as_text())
                .unwrap_or_default();
            store.apply(LibraryCommand::CreateItem { item: item.clone() })?;
            println!("Imported '{}' as {}", title, item.id);
            if let Some(pdf_url) = &meta.pdf_url {
                println!("PDF available at {pdf_url}");
            }
        }
        Commands::Sync {
            server,
            user,
            api_key,
        } => {
            let mut transport = studium_sync::HttpTransport {
                base_url: server.trim_end_matches('/').to_string(),
                user_id: user,
                api_key,
                extra_headers: Vec::new(),
            };
            let outcome = studium_sync::sync_cycle(&mut store, &mut transport, library)
                .map_err(|e| -> Box<dyn std::error::Error> { e.to_string().into() })?;
            println!(
                "Sync complete: pushed {} items + {} collections, pulled {} items + {} collections, {} deletions, {} conflicts, {} files up/{} down (server version {})",
                outcome.pushed_items,
                outcome.pushed_collections,
                outcome.pulled_items,
                outcome.pulled_collections,
                outcome.deletions_applied,
                outcome.conflicts,
                outcome.files_uploaded,
                outcome.files_downloaded,
                outcome.last_version
            );
            if !outcome.conflict_keys.is_empty() {
                println!(
                    "Conflicts resolved in favor of local edits: {}",
                    outcome.conflict_keys.join(", ")
                );
            }
        }
        Commands::Search {
            query,
            clauses,
            any,
            limit,
            json,
        } => {
            let items = if clauses.is_empty() {
                store.search(query.as_deref().unwrap_or(""), limit)?
            } else {
                let query = parse_advanced_query(&clauses, any)?;
                store.advanced_search(&query, limit)?
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&items)?);
            } else {
                for item in items {
                    let creators = item
                        .creators
                        .iter()
                        .map(|c| c.name.display())
                        .collect::<Vec<_>>()
                        .join("; ");
                    let date = item
                        .fields
                        .get("date")
                        .map(|v| v.as_text())
                        .unwrap_or_default();
                    println!("{}\t{}\t{}\t{}", item.id, item.title(), creators, date);
                }
            }
        }
        Commands::SavedSearch { command } => match command {
            SavedSearchCommands::Create { name, clauses, any } => {
                let query = parse_advanced_query(&clauses, any)?;
                let existing = store
                    .saved_searches(library)?
                    .into_iter()
                    .find(|search| search.name == name);
                let search = SavedSearch {
                    id: existing
                        .map(|search| search.id)
                        .unwrap_or_else(SavedSearchId::new),
                    library_id: library,
                    name,
                    query,
                };
                store.apply(LibraryCommand::UpsertSavedSearch {
                    search: search.clone(),
                })?;
                println!("{}	{}", search.id, search.name);
            }
            SavedSearchCommands::Run {
                search,
                limit,
                json,
            } => {
                let search = resolve_saved_search(&store, library, &search)?;
                let items = store.advanced_search(&search.query, limit)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else {
                    print_item_rows(&items);
                }
            }
            SavedSearchCommands::List => {
                for search in store.saved_searches(library)? {
                    println!(
                        "{}	{}	{} clauses",
                        search.id,
                        search.name,
                        search.query.clauses.len()
                    );
                }
            }
            SavedSearchCommands::Delete { search } => {
                let search = resolve_saved_search(&store, library, &search)?;
                store.apply(LibraryCommand::DeleteSavedSearch {
                    search_id: search.id,
                })?;
                println!("deleted	{}	{}", search.id, search.name);
            }
        },
        Commands::Cite { style, item_ids } => {
            let items = load_items(&store, library, &item_ids)?;
            let refs = items.iter().collect::<Vec<_>>();
            for reference in format_bibliography(&refs, &style)? {
                println!("{reference}");
            }
        }
        Commands::Export {
            format,
            output,
            collection,
        } => {
            let items = if let Some(collection) = collection {
                let collections = store.list_collections(library)?;
                let resolved = collections
                    .iter()
                    .find(|entry| entry.id.to_string() == collection || entry.name == collection)
                    .ok_or_else(|| format!("no collection matched '{collection}'"))?;
                store.items_in_collection(resolved.id)?
            } else {
                store.list_items(100_000)?
            };
            let rendered = match format {
                ExportFormat::Bibtex => export_bibtex(&items),
                ExportFormat::Json => serde_json::to_string_pretty(&items)?,
                ExportFormat::CslJson => export_csl_json(&items)?,
                ExportFormat::Ris => export_ris(&items)?,
            };
            if let Some(output) = output {
                std::fs::write(output, rendered)?;
            } else {
                println!("{rendered}");
            }
        }
        Commands::Item { command } => match command {
            ItemCommands::Create { kind, title } => {
                let mut item = Item::new(library, ItemKind::parse(&kind)?);
                item.set_field("title", title)?;
                store.apply(LibraryCommand::CreateItem { item: item.clone() })?;
                println!("{}\t{}", item.id, item.title());
            }
            ItemCommands::Lookup { identifier, json } => {
                let client = OpenAlexClient::default();
                let work = work_by_identifier(&client, &identifier)?.ok_or_else(|| {
                    format!("no scholarly work matched identifier '{identifier}'")
                })?;
                let duplicate = work.doi.as_ref().and_then(|doi| {
                    store.list_items(100_000).ok()?.into_iter().find(|item| {
                        item.fields
                            .get("DOI")
                            .or_else(|| item.fields.get("doi"))
                            .map(|value| value.as_text().eq_ignore_ascii_case(doi))
                            .unwrap_or(false)
                    })
                });
                if let Some(existing) = duplicate {
                    println!("duplicate	{}	{}", existing.id, existing.title());
                } else {
                    let item = item_from_external_work(library, &work)?;
                    store.apply(LibraryCommand::CreateItem { item: item.clone() })?;
                    store.upsert_external_work(&work)?;
                    store.link_external_work(item.id, &work.id)?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&item)?);
                    } else {
                        println!("{}	{}", item.id, item.title());
                    }
                }
            }
            ItemCommands::Show { item_id, json } => {
                let item = load_item(&store, &item_id)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&item)?);
                } else {
                    print_item(&item);
                }
            }
            ItemCommands::Merge {
                primary_item_id,
                duplicate_item_id,
            } => {
                let primary_item_id = ItemId::parse(&primary_item_id)?;
                let duplicate_item_id = ItemId::parse(&duplicate_item_id)?;
                store.apply(LibraryCommand::MergeItems {
                    primary_item_id,
                    duplicate_item_id,
                    field_overrides: Default::default(),
                })?;
                println!("merged	{}	{}", primary_item_id, duplicate_item_id);
            }
            ItemCommands::Type { item_id, kind } => {
                let item_id = ItemId::parse(&item_id)?;
                let kind = ItemKind::parse(&kind)?;
                store.apply(LibraryCommand::ChangeItemKind { item_id, kind })?;
                println!("updated\t{}\t{}", item_id, kind.as_str());
            }
            ItemCommands::Set {
                item_id,
                key,
                value,
            } => {
                let item_id = ItemId::parse(&item_id)?;
                store.apply(LibraryCommand::UpdateItemFields {
                    item_id,
                    fields: [(key, MetadataValue::Text(value))].into_iter().collect(),
                })?;
                println!("updated\t{}", item_id);
            }
            ItemCommands::CreatorAdd {
                item_id,
                first,
                last,
                organization,
                role,
            } => {
                let mut item = load_item(&store, &item_id)?;
                let role = CreatorRole::parse(&role)?;
                let order = item.creators.len() as u32;
                let name = match (first, last, organization) {
                    (Some(first), Some(last), None) => CreatorName::Person { first, last },
                    (None, None, Some(name)) => CreatorName::Organization { name },
                    (None, Some(last), None) => CreatorName::Person {
                        first: String::new(),
                        last,
                    },
                    (Some(first), None, None) => CreatorName::Person {
                        first,
                        last: String::new(),
                    },
                    _ => {
                        return Err(
                            "provide a person name, an organization, or one name part".into()
                        );
                    }
                };
                item.creators.push(Creator { name, role, order });
                store.apply(LibraryCommand::UpdateItemCreators {
                    item_id: item.id,
                    creators: item.creators.clone(),
                })?;
                println!("updated\t{}", item.id);
            }
            ItemCommands::TagAdd { item_id, tag } => {
                let item_id = ItemId::parse(&item_id)?;
                store.apply(LibraryCommand::AddTag { item_id, tag })?;
                println!("updated\t{}", item_id);
            }
            ItemCommands::TagRemove { item_id, tag } => {
                let item_id = ItemId::parse(&item_id)?;
                store.apply(LibraryCommand::RemoveTag { item_id, tag })?;
                println!("updated\t{}", item_id);
            }
            ItemCommands::Trash { item_id } => {
                let item_id = ItemId::parse(&item_id)?;
                store.apply(LibraryCommand::TrashItem { item_id })?;
                println!("trashed\t{}", item_id);
            }
            ItemCommands::Restore { item_id } => {
                let item_id = ItemId::parse(&item_id)?;
                store.apply(LibraryCommand::RestoreItem { item_id })?;
                println!("restored\t{}", item_id);
            }
            ItemCommands::Purge { item_id } => {
                let item_id = ItemId::parse(&item_id)?;
                store.apply(LibraryCommand::DeleteItemPermanently { item_id })?;
                println!("purged\t{}", item_id);
            }
            ItemCommands::Attachments { item_id } => {
                for attachment in store.attachments_for_item(ItemId::parse(&item_id)?)? {
                    println!(
                        "{}\t{}\t{}\t{}",
                        attachment.id, attachment.content_type, attachment.path, attachment.title
                    );
                }
            }
        },
        Commands::Feed { command } => match command {
            FeedCommands::Add { url } => {
                let parsed = studium_feed::fetch_feed(&url)
                    .map_err(|e| -> Box<dyn std::error::Error> { e.to_string().into() })?;
                let feed = studium_core::Feed {
                    id: studium_core::FeedId::new(),
                    library_id: library,
                    url: url.clone(),
                    title: parsed.title.clone(),
                    last_refreshed: None,
                };
                store.upsert_feed(&feed)?;
                refresh_feed_entries(&mut store, &feed, &parsed)?;
                println!(
                    "Subscribed to {} ({} entries)",
                    feed.title,
                    parsed.entries.len()
                );
            }
            FeedCommands::ImportOpml { path } => {
                let body = std::fs::read_to_string(&path)
                    .map_err(|e| -> Box<dyn std::error::Error> { e.to_string().into() })?;
                let subscriptions = studium_feed::parse_opml(&body);
                if subscriptions.is_empty() {
                    println!("No subscriptions found in OPML");
                    return Ok(());
                }
                let existing: std::collections::BTreeSet<String> = store
                    .list_feeds(library)?
                    .iter()
                    .map(|feed| feed.url.clone())
                    .collect();
                let mut added = 0usize;
                let mut failed = 0usize;
                for (_title, url) in subscriptions {
                    if existing.contains(&url) {
                        continue;
                    }
                    match studium_feed::fetch_feed(&url) {
                        Ok(parsed) => {
                            let feed = studium_core::Feed {
                                id: studium_core::FeedId::new(),
                                library_id: library,
                                url: url.clone(),
                                title: parsed.title.clone(),
                                last_refreshed: None,
                            };
                            store.upsert_feed(&feed)?;
                            let _ = refresh_feed_entries(&mut store, &feed, &parsed);
                            added += 1;
                        }
                        Err(_) => {
                            failed += 1;
                        }
                    }
                }
                println!("Imported {added} subscriptions ({failed} unreachable)");
            }
            FeedCommands::ExportOpml { output } => {
                let feeds: Vec<(String, String)> = store
                    .list_feeds(library)?
                    .iter()
                    .map(|feed| (feed.title.clone(), feed.url.clone()))
                    .collect();
                let opml = studium_feed::generate_opml("Studium subscriptions", &feeds);
                match output {
                    Some(path) => {
                        std::fs::write(&path, &opml)
                            .map_err(|e| -> Box<dyn std::error::Error> { e.to_string().into() })?;
                        println!("Exported {} subscriptions", feeds.len());
                    }
                    None => print!("{opml}"),
                }
            }
            FeedCommands::List => {
                for feed in store.list_feeds(library)? {
                    let unread = store
                        .feed_entries(feed.id)?
                        .iter()
                        .filter(|e| !e.read)
                        .count();
                    println!("{}\t{}\t{} unread", feed.id, feed.title, unread);
                }
            }
            FeedCommands::Refresh { feed: feed_arg } => {
                let feeds = store.list_feeds(library)?;
                let targets = match feed_arg {
                    Some(arg) => feeds
                        .into_iter()
                        .filter(|f| f.id.to_string() == arg || f.url == arg)
                        .collect::<Vec<_>>(),
                    None => feeds,
                };
                if targets.is_empty() {
                    return Err("no matching feed".into());
                }
                for feed in targets {
                    let parsed = studium_feed::fetch_feed(&feed.url)
                        .map_err(|e| -> Box<dyn std::error::Error> { e.to_string().into() })?;
                    let count = refresh_feed_entries(&mut store, &feed, &parsed)?;
                    let mut updated = feed.clone();
                    updated.title = parsed.title.clone();
                    updated.last_refreshed = Some(studium_core::time::now_iso8601());
                    store.upsert_feed(&updated)?;
                    println!("{}: {} new entries", parsed.title, count);
                }
            }
            FeedCommands::Remove { feed: feed_arg } => {
                let feeds = store.list_feeds(library)?;
                let feed = feeds
                    .into_iter()
                    .find(|f| f.id.to_string() == feed_arg || f.url == feed_arg)
                    .ok_or("no matching feed")?;
                store.delete_feed(feed.id)?;
                println!("Unsubscribed from {}", feed.title);
            }
            FeedCommands::Entries {
                feed: feed_arg,
                unread,
            } => {
                let feeds = store.list_feeds(library)?;
                let feed = feeds
                    .into_iter()
                    .find(|f| f.id.to_string() == feed_arg || f.url == feed_arg)
                    .ok_or("no matching feed")?;
                for entry in store.feed_entries(feed.id)? {
                    if unread && entry.read {
                        continue;
                    }
                    println!(
                        "{}\t{}{}\t{}",
                        entry.id,
                        if entry.read { "" } else { "[unread] " },
                        entry.published.as_deref().unwrap_or(""),
                        entry.title
                    );
                }
            }
            FeedCommands::Read { entry } => {
                let id = studium_core::FeedEntryId::parse(&entry)
                    .map_err(|e| -> Box<dyn std::error::Error> { e.to_string().into() })?;
                store.mark_feed_entry_read(id, true)?;
                println!("Marked read");
            }
            FeedCommands::Convert { entry } => {
                let id = studium_core::FeedEntryId::parse(&entry)
                    .map_err(|e| -> Box<dyn std::error::Error> { e.to_string().into() })?;
                let entry = store.feed_entry(id)?.ok_or("no such entry")?;
                if entry.item_id.is_some() {
                    println!("Already converted");
                } else {
                    let mut item = Item::new(library, ItemKind::Webpage);
                    item.set_field("title", entry.title.clone())?;
                    if let Some(url) = &entry.url {
                        item.set_field("url", url.clone())?;
                    }
                    if let Some(published) = &entry.published {
                        item.set_field("date", published.clone())?;
                    }
                    if !entry.summary.is_empty() {
                        item.set_field("abstract", entry.summary.clone())?;
                    }
                    item.add_tag(format!("feed:{}", entry.feed_id))?;
                    store.apply(LibraryCommand::CreateItem { item: item.clone() })?;
                    store.set_feed_entry_item(id, item.id)?;
                    store.mark_feed_entry_read(id, true)?;
                    println!("Converted to item {}", item.id);
                }
            }
        },
        Commands::Workspace { command } => match command {
            WorkspaceCommands::List => {
                for workspace in store.workspaces(library)? {
                    println!(
                        "{}\t{}\t{} questions\t{} hypotheses\t{} queued",
                        workspace.id,
                        workspace.name,
                        workspace.questions.len(),
                        workspace.hypotheses.len(),
                        workspace.reading_queue.len()
                    );
                }
            }
            WorkspaceCommands::Create { name } => {
                let workspace = Workspace {
                    id: WorkspaceId::new(),
                    library_id: library,
                    name: name.clone(),
                    questions: Vec::new(),
                    hypotheses: Vec::new(),
                    reading_queue: Vec::new(),
                    evidence_board: Vec::new(),
                    notes: Default::default(),
                };
                store.apply(LibraryCommand::UpsertWorkspace {
                    workspace: workspace.clone(),
                })?;
                println!("{}\t{}", workspace.id, workspace.name);
            }
            WorkspaceCommands::Show { workspace } => {
                let workspace = resolve_workspace(&store, library, &workspace)?;
                print_workspace(&store, &workspace);
            }
            WorkspaceCommands::Question { workspace, text } => {
                let mut workspace = resolve_workspace(&store, library, &workspace)?;
                workspace.questions.push(ResearchQuestion {
                    text,
                    item_ids: Default::default(),
                    priority: 3,
                    status: studium_core::ResearchQuestionStatus::Open,
                });
                store.apply(LibraryCommand::UpsertWorkspace {
                    workspace: workspace.clone(),
                })?;
                println!("{}\tquestions={}", workspace.id, workspace.questions.len());
            }
            WorkspaceCommands::Hypothesis {
                workspace,
                statement,
                confidence,
            } => {
                let mut workspace = resolve_workspace(&store, library, &workspace)?;
                if confidence > 100 {
                    return Err("confidence must be between 0 and 100".into());
                }
                workspace.hypotheses.push(Hypothesis {
                    statement,
                    confidence,
                    evidence_item_ids: Default::default(),
                });
                store.apply(LibraryCommand::UpsertWorkspace {
                    workspace: workspace.clone(),
                })?;
                println!(
                    "{}\thypotheses={}",
                    workspace.id,
                    workspace.hypotheses.len()
                );
            }
            WorkspaceCommands::Evidence {
                workspace,
                hypothesis_index,
                item_id,
                kind,
                polarity,
                quote,
                comment,
            } => {
                let mut workspace = resolve_workspace(&store, library, &workspace)?;
                let item_id = ItemId::parse(&item_id)?;
                let source_item = store
                    .item(item_id)?
                    .ok_or_else(|| format!("item '{item_id}' not found"))?;
                let source_kind = EvidenceSourceKind::from(kind);
                let matches_kind = match source_kind {
                    EvidenceSourceKind::Item => !matches!(
                        source_item.kind,
                        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                    ),
                    EvidenceSourceKind::Note => source_item.kind == ItemKind::Note,
                    EvidenceSourceKind::Annotation => source_item.kind == ItemKind::Annotation,
                };
                if !matches_kind {
                    return Err(format!(
                        "evidence item kind '{}' does not match --kind {kind:?}",
                        source_item.kind.as_str()
                    )
                    .into());
                }
                let evidence_count = {
                    let hypothesis = workspace
                        .hypotheses
                        .get_mut(hypothesis_index)
                        .ok_or("hypothesis index out of range")?;
                    hypothesis.evidence_item_ids.insert(item_id);
                    hypothesis.evidence_item_ids.len()
                };
                workspace.evidence_board.push(EvidenceCard {
                    id: studium_core::EvidenceId::new(),
                    hypothesis_index,
                    source_item_id: item_id,
                    source_kind,
                    polarity: polarity.into(),
                    quote: quote.unwrap_or_else(|| source_item.title()),
                    comment: comment.unwrap_or_default(),
                    position: workspace.evidence_board.len() as u32,
                    created_at: studium_core::time::now_iso8601(),
                });
                workspace.evidence_board.sort_by_key(|card| card.position);
                store.apply(LibraryCommand::UpsertWorkspace {
                    workspace: workspace.clone(),
                })?;
                println!(
                    "{}	evidence={}	board={}",
                    workspace.id,
                    evidence_count,
                    workspace.evidence_board.len()
                );
            }
            WorkspaceCommands::Enqueue {
                workspace,
                item_id,
                status,
                priority,
            } => {
                let mut workspace = resolve_workspace(&store, library, &workspace)?;
                let item_id = ItemId::parse(&item_id)?;
                let position = workspace.reading_queue.len() as u32;
                workspace
                    .reading_queue
                    .retain(|entry| entry.item_id != item_id);
                workspace.reading_queue.push(ReadingQueueEntry {
                    item_id,
                    status: status.into(),
                    position,
                    priority,
                });
                workspace
                    .reading_queue
                    .sort_by_key(|entry| (entry.priority, entry.position));
                store.apply(LibraryCommand::UpsertWorkspace {
                    workspace: workspace.clone(),
                })?;
                println!("{}\tqueue={}", workspace.id, workspace.reading_queue.len());
            }
        },
        Commands::Note { command } => match command {
            NoteCommands::Create {
                item_id,
                title,
                text,
            } => {
                let parent = load_item(&store, &item_id)?;
                let mut note_item = Item::new(parent.library_id, ItemKind::Note);
                note_item.set_field("title", title.clone())?;
                // The backing item and note row are created atomically below.
                let note = Note {
                    id: NoteId::new(),
                    item_id: note_item.id,
                    parent_item_id: Some(parent.id),
                    title: title.clone(),
                    html: format!(
                        "<p>{}</p>",
                        text.replace('&', "&amp;")
                            .replace('<', "&lt;")
                            .replace('>', "&gt;")
                            .replace('\n', "<br>")
                    ),
                    plain_text: text,
                };
                store.apply(LibraryCommand::CreateNote {
                    item: note_item.clone(),
                    note,
                })?;
                println!("{}\t{}", note_item.id, title);
            }
            NoteCommands::List { item_id, json } => {
                let item_id = ItemId::parse(&item_id)?;
                let notes = store.notes_for_item(item_id)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&notes)?);
                } else {
                    for note in notes {
                        println!(
                            "{}	{}	{}",
                            note.item_id,
                            note.title,
                            note.plain_text.chars().take(80).collect::<String>()
                        );
                    }
                }
            }
        },
        Commands::Collection { command } => match command {
            CollectionCommands::List => {
                for collection in store.list_collections(library)? {
                    let parent = collection
                        .parent_id
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "-".to_owned());
                    println!(
                        "{}\t{}\t{}\t{} items",
                        collection.id,
                        collection.name,
                        parent,
                        collection.item_ids.len()
                    );
                }
            }
            CollectionCommands::Create { name, parent } => {
                let parent = parent
                    .map(|value| studium_core::CollectionId::parse(&value))
                    .transpose()?;
                let collection = studium_core::Collection {
                    id: studium_core::CollectionId::new(),
                    library_id: library,
                    parent_id: parent,
                    name: name.clone(),
                    item_ids: Default::default(),
                };
                store.apply(LibraryCommand::CreateCollection {
                    collection: collection.clone(),
                })?;
                println!("{}\t{}", collection.id, name);
            }
            CollectionCommands::Add {
                collection_id,
                item_id,
            } => {
                store.apply(LibraryCommand::MoveItemToCollection {
                    collection_id: studium_core::CollectionId::parse(&collection_id)?,
                    item_id: ItemId::parse(&item_id)?,
                })?;
                println!("added");
            }
            CollectionCommands::Remove {
                collection_id,
                item_id,
            } => {
                store.apply(LibraryCommand::RemoveItemFromCollection {
                    collection_id: studium_core::CollectionId::parse(&collection_id)?,
                    item_id: ItemId::parse(&item_id)?,
                })?;
                println!("removed");
            }
            CollectionCommands::Items { collection_id } => {
                for item in
                    store.items_in_collection(studium_core::CollectionId::parse(&collection_id)?)?
                {
                    println!("{}\t{}", item.id, item.title());
                }
            }
            CollectionCommands::Rename {
                collection_id,
                name,
            } => {
                let collection_id = studium_core::CollectionId::parse(&collection_id)?;
                store.apply(LibraryCommand::RenameCollection {
                    collection_id,
                    name: name.clone(),
                })?;
                println!("renamed\t{collection_id}\t{name}");
            }
            CollectionCommands::Delete {
                collection_id,
                with_items,
            } => {
                let collection_id = studium_core::CollectionId::parse(&collection_id)?;
                store.apply(LibraryCommand::DeleteCollection {
                    collection_id,
                    trash_items: with_items,
                })?;
                println!("deleted\t{collection_id}\twith_items={with_items}");
            }
        },
        Commands::Pdf { .. } => unreachable!("PDF commands do not open the library database"),
        Commands::Serve { addr } => {
            api::serve(store, library, &addr)?;
            return Ok(());
        }
        Commands::Enrich {
            item_id,
            discover,
            json,
        } => {
            let item = load_item(&store, &item_id)?;
            let client = OpenAlexClient::default();
            let enrichment = enrich_item_metadata(&client, &item, discover)?
                .ok_or_else(|| format!("OpenAlex had no match for '{}'", item.title()))?;
            let work = enrichment.work;
            store.upsert_external_work(&work)?;
            store.link_external_work(item.id, &work.id)?;
            let mut discovered = Vec::new();
            for referenced in enrichment.discovered {
                store.upsert_external_work(&referenced)?;
                store.link_external_work(item.id, &referenced.id)?;
                discovered.push(referenced);
            }
            let discovery_failures = enrichment.discovery_failures;
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "item": item,
                        "work": work,
                        "discovered": discovered,
                        "discoveryFailures": discovery_failures,
                    })
                );
            } else {
                println!("matched	{}	{}", work.id, work.title);
                println!("references	{}", work.referenced_work_ids.len());
                println!("cached_discoveries	{}", discovered.len());
                if discovery_failures > 0 {
                    println!("discovery_failures	{discovery_failures}");
                }
            }
        }
        Commands::Graph {
            item,
            collection,
            depth,
        } => {
            if let Some(item) = item {
                let item_id = ItemId::parse(&item)?;
                let edges = store.graph_edges(item_id)?;
                let graph = KnowledgeGraph::new(edges.clone());
                let neighborhood = graph.neighborhood(item_id, depth);
                for edge in &edges {
                    print_edge(&edge);
                }
                for work in store.external_works_for_item(item_id)? {
                    println!(
                        "external	{}	{}	cited_by={}	references={}",
                        work.id,
                        work.title,
                        work.cited_by_count,
                        work.referenced_work_ids.len()
                    );
                    for referenced_id in &work.referenced_work_ids {
                        if let Some(referenced) = store.external_work(referenced_id)? {
                            println!(
                                "external-reference	{}	{}	cited_by={}",
                                referenced.id, referenced.title, referenced.cited_by_count
                            );
                        }
                    }
                }
                for (id, level) in neighborhood {
                    println!("node\t{id}\tdepth={level}");
                }
            } else if let Some(collection) = collection {
                let collection_id = resolve_collection(&store, library, &collection)?;
                let items = store.items_in_collection(collection_id)?;
                let mut seen = std::collections::BTreeSet::new();
                for item in items {
                    for edge in store.graph_edges(item.id)? {
                        let key = (
                            edge.source.to_string(),
                            edge.target.to_string(),
                            format!("{:?}", edge.kind),
                            format!("{:?}", edge.provenance),
                        );
                        if seen.insert(key) {
                            print_edge(&edge);
                        }
                    }
                }
            } else {
                println!("graph output requires --item <id> or --collection <name-or-id>");
            }
        }
    }
    Ok(())
}

fn parse_advanced_query(
    specs: &[String],
    any: bool,
) -> Result<AdvancedSearchQuery, Box<dyn std::error::Error>> {
    let mut clauses = Vec::new();
    for spec in specs {
        let parts = spec.splitn(3, ':').collect::<Vec<_>>();
        if parts.len() < 2 {
            return Err("advanced clauses must use field:operator:value".into());
        }
        let field = parts[0];
        let operator = SearchOperator::parse(parts[1])?;
        let value = parts.get(2).copied().unwrap_or_default();
        if value.is_empty()
            && !matches!(
                operator,
                SearchOperator::IsEmpty | SearchOperator::IsNotEmpty
            )
        {
            return Err("advanced clauses must use field:operator:value".into());
        }
        clauses.push(SearchClause {
            field: SearchField::parse(field)?,
            operator,
            value: value.to_owned(),
        });
    }
    let query = AdvancedSearchQuery {
        join: if any {
            SearchJoinMode::Any
        } else {
            SearchJoinMode::All
        },
        clauses,
    };
    query.validate()?;
    Ok(query)
}

fn resolve_saved_search(
    store: &Store,
    library: LibraryId,
    value: &str,
) -> Result<SavedSearch, Box<dyn std::error::Error>> {
    if let Ok(id) = SavedSearchId::parse(value) {
        if let Some(search) = store.saved_search(id)? {
            return Ok(search);
        }
    }
    store
        .saved_searches(library)?
        .into_iter()
        .find(|search| search.name == value)
        .ok_or_else(|| format!("saved search '{value}' does not exist").into())
}

fn print_item_rows(items: &[Item]) {
    for item in items {
        let creators = item
            .creators
            .iter()
            .map(|creator| creator.name.display())
            .collect::<Vec<_>>()
            .join("; ");
        let date = item
            .fields
            .get("date")
            .map(|value| value.as_text())
            .unwrap_or_default();
        println!("{}\t{}\t{}\t{}", item.id, item.title(), creators, date);
    }
}

fn default_db_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".local/share/studium/studium.db")
}

fn import_path(
    store: &mut Store,
    library: LibraryId,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut imported = 0usize;
    let mut duplicates = 0usize;
    let mut skipped = 0usize;
    for file in candidate_files(path) {
        let Some(extension) = file
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
        else {
            skipped += 1;
            continue;
        };
        if matches!(extension.as_str(), "bib" | "bibtex") {
            let (bibtex_imported, bibtex_duplicates) = import_bibtex_file(store, library, &file)?;
            imported += bibtex_imported;
            duplicates += bibtex_duplicates;
            continue;
        }
        if extension == "ris" {
            let (ris_imported, ris_duplicates) = import_ris_file(store, library, &file)?;
            imported += ris_imported;
            duplicates += ris_duplicates;
            continue;
        }
        if extension == "json" {
            let (csl_imported, csl_duplicates) = import_csl_json_file(store, library, &file)?;
            if csl_imported == 0 && csl_duplicates == 0 {
                skipped += 1;
            } else {
                imported += csl_imported;
                duplicates += csl_duplicates;
            }
            continue;
        }
        let content_type = match extension.as_str() {
            "pdf" => "application/pdf",
            "epub" => "application/epub+zip",
            "html" | "htm" => "text/html",
            _ => {
                skipped += 1;
                continue;
            }
        };
        if extension == "pdf" {
            let prepared = prepare_pdf_import(&file)?;
            match persist_pdf_import(store, library, prepared)? {
                PdfImportOutcome::Imported { .. } => imported += 1,
                PdfImportOutcome::Duplicate { .. } => duplicates += 1,
            }
            continue;
        }
        if extension == "epub" {
            match studium_import::persist_epub_import(store, library, &file)? {
                PdfImportOutcome::Imported { .. } => imported += 1,
                PdfImportOutcome::Duplicate { .. } => duplicates += 1,
            }
            continue;
        }
        let hash = sha256_file(&file)?;
        if store.attachment_by_hash(&hash)?.is_some() {
            duplicates += 1;
            continue;
        }
        let mut item = Item::new(library, ItemKind::Document);
        item.set_field("title", title_from_filename(&file))?;
        store.upsert_item(&item)?;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", item.title())?;
        store.upsert_item(&attachment_item)?;
        let attachment = Attachment {
            id: AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(item.id),
            link_mode: AttachmentLinkMode::LinkedFile,
            content_type: content_type.to_owned(),
            path: file.to_string_lossy().into_owned(),
            content_hash: Some(hash),
            title: item.title(),
        };
        store.add_attachment(&attachment)?;
        imported += 1;
    }
    println!("imported={imported} duplicates={duplicates} skipped={skipped}");
    Ok(())
}

fn import_ris_file(
    store: &mut Store,
    library: LibraryId,
    path: &Path,
) -> Result<(usize, usize), Box<dyn std::error::Error>> {
    let input = std::fs::read_to_string(path)?;
    let entries = parse_ris(&input)?;
    let existing = store.list_items(100_000)?;
    let mut seen_ids = existing
        .iter()
        .filter_map(|item| item.fields.get("_risId").map(|value| value.as_text()))
        .collect::<std::collections::BTreeSet<_>>();
    let mut seen_fallbacks = existing
        .iter()
        .map(|item| item_identity_fallback(item))
        .collect::<std::collections::BTreeSet<_>>();
    let mut imported = 0usize;
    let mut duplicates = 0usize;
    for entry in &entries {
        let item = item_from_ris_entry(library, entry)?;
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

fn import_csl_json_file(
    store: &mut Store,
    library: LibraryId,
    path: &Path,
) -> Result<(usize, usize), Box<dyn std::error::Error>> {
    let input = std::fs::read_to_string(path)?;
    let entries = match parse_csl_json(&input) {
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
        .map(|item| {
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
        })
        .collect::<std::collections::BTreeSet<_>>();
    let mut imported = 0usize;
    let mut duplicates = 0usize;
    for entry in &entries {
        let item = item_from_csl_item(library, entry)?;
        let fallback = format!(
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
        );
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

fn import_bibtex_file(
    store: &mut Store,
    library: LibraryId,
    path: &Path,
) -> Result<(usize, usize), Box<dyn std::error::Error>> {
    let input = std::fs::read_to_string(path)?;
    let entries = parse_bibtex(&input)?;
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
        let item = item_from_bibtex_entry(library, entry)?;
        store.apply(LibraryCommand::CreateItem { item })?;
        imported += 1;
    }
    Ok((imported, duplicates))
}

fn candidate_files(path: &Path) -> Vec<PathBuf> {
    if path.is_file() {
        return vec![path.to_path_buf()];
    }
    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| entry.into_path())
        .collect()
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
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

fn title_from_filename(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Untitled")
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn load_items(
    store: &Store,
    _library: LibraryId,
    item_ids: &[String],
) -> Result<Vec<Item>, Box<dyn std::error::Error>> {
    if item_ids.is_empty() {
        return Ok(store.list_items(100)?);
    }
    let mut items = Vec::new();
    for id in item_ids {
        let parsed = ItemId::parse(id)?;
        let item = store
            .item(parsed)?
            .ok_or_else(|| format!("item not found: {id}"))?;
        items.push(item);
    }
    Ok(items)
}

fn load_item(store: &Store, item_id: &str) -> Result<Item, Box<dyn std::error::Error>> {
    let parsed = ItemId::parse(item_id)?;
    store
        .item(parsed)?
        .ok_or_else(|| format!("item not found: {item_id}").into())
}

fn print_item(item: &Item) {
    println!("{}\t{}\t{}", item.id, item.kind.as_str(), item.title());
    for creator in &item.creators {
        println!(
            "creator\t{}\t{}",
            creator.role.as_str(),
            creator.name.display()
        );
    }
    for (key, value) in &item.fields {
        println!("field\t{key}\t{}", value.as_text());
    }
    for tag in &item.tags {
        println!("tag\t{tag}");
    }
    println!("deleted\t{}", item.deleted);
}

fn resolve_workspace(
    store: &Store,
    library: LibraryId,
    value: &str,
) -> Result<Workspace, Box<dyn std::error::Error>> {
    if let Ok(id) = WorkspaceId::parse(value) {
        if let Some(workspace) = store
            .workspaces(library)?
            .into_iter()
            .find(|workspace| workspace.id == id)
        {
            return Ok(workspace);
        }
    }
    store
        .workspaces(library)?
        .into_iter()
        .find(|workspace| workspace.name.eq_ignore_ascii_case(value))
        .ok_or_else(|| format!("workspace not found: {value}").into())
}

fn print_workspace(store: &Store, workspace: &Workspace) {
    println!("{}\t{}", workspace.id, workspace.name);
    let title = |item_id: ItemId| {
        store
            .item(item_id)
            .ok()
            .flatten()
            .map(|item| item.title())
            .unwrap_or_else(|| "Missing item".to_owned())
    };
    for (index, question) in workspace.questions.iter().enumerate() {
        println!(
            "question[{index}]\t{}\tP{}\t{}",
            question.text,
            question.priority,
            match question.status {
                studium_core::ResearchQuestionStatus::Open => "open",
                studium_core::ResearchQuestionStatus::Closed => "closed",
            }
        );
    }
    for (index, hypothesis) in workspace.hypotheses.iter().enumerate() {
        let evidence = hypothesis
            .evidence_item_ids
            .iter()
            .map(|item_id| title(*item_id))
            .collect::<Vec<_>>()
            .join("; ");
        println!(
            "hypothesis[{index}]\t{}%\t{}\tevidence={}\t{}",
            hypothesis.confidence,
            hypothesis.statement,
            hypothesis.evidence_item_ids.len(),
            evidence
        );
    }
    for card in &workspace.evidence_board {
        println!(
            "evidence[{}]	{}	{:?}	{:?}	hypothesis={}	{}	{}",
            card.position,
            card.source_item_id,
            card.source_kind,
            card.polarity,
            card.hypothesis_index,
            title(card.source_item_id),
            card.quote
        );
    }
    for entry in &workspace.reading_queue {
        println!(
            "queue\t{}\t{}\t{:?}\tpriority={}",
            entry.item_id,
            title(entry.item_id),
            entry.status,
            entry.priority
        );
    }
}

fn print_edge(edge: &studium_core::GraphEdge) {
    println!(
        "{}\t{:?}\t{}\t{:?}\t{:.2}",
        edge.source, edge.kind, edge.target, edge.provenance, edge.confidence
    );
}

fn resolve_collection(
    store: &Store,
    library: LibraryId,
    value: &str,
) -> Result<studium_core::CollectionId, Box<dyn std::error::Error>> {
    if let Ok(id) = studium_core::CollectionId::parse(value) {
        return Ok(id);
    }
    store
        .list_collections(library)?
        .into_iter()
        .find(|collection| collection.name.eq_ignore_ascii_case(value))
        .map(|collection| collection.id)
        .ok_or_else(|| format!("collection not found: {value}").into())
}
