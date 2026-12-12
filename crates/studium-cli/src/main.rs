#![forbid(unsafe_code)]

use clap::{Parser, Subcommand, ValueEnum};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use studium_cite::format_bibliography;
use studium_core::{
    Attachment, AttachmentId, AttachmentLinkMode, Item, ItemId, ItemKind, LibraryId,
};
use studium_graph::KnowledgeGraph;
use studium_store::Store;
use walkdir::WalkDir;

#[derive(Debug, Parser)]
#[command(name = "studium", version, about = "A programmable local-first research workspace")]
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
    },
    /// Search the local library
    Search {
        /// Search text
        query: String,
        /// Maximum results
        #[arg(long, default_value_t = 20)]
        limit: u32,
        /// Emit JSON
        #[arg(long)]
        json: bool,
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
    },
    /// Show knowledge-graph relationships
    Graph {
        /// Center item ID
        #[arg(long)]
        item: Option<String>,
        /// Neighborhood depth
        #[arg(long, default_value_t = 1)]
        depth: u8,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ExportFormat {
    Bibtex,
    Json,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let db = cli.db.unwrap_or_else(default_db_path);
    if let Some(parent) = db.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut store = Store::open(db)?;
    let library = store.ensure_library("My Library")?;

    match cli.command {
        Commands::Import { path } => import_path(&mut store, library, &path)?,
        Commands::Search { query, limit, json } => {
            let items = store.search(&query, limit)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&items)?);
            } else {
                for item in items {
                    let creators = item.creators.iter().map(|c| c.name.display()).collect::<Vec<_>>().join("; ");
                    let date = item.fields.get("date").map(|v| v.as_text()).unwrap_or_default();
                    println!("{}\t{}\t{}\t{}", item.id, item.title(), creators, date);
                }
            }
        }
        Commands::Cite { style, item_ids } => {
            let items = load_items(&store, library, &item_ids)?;
            let refs = items.iter().collect::<Vec<_>>();
            for reference in format_bibliography(&refs, &style)? {
                println!("{reference}");
            }
        }
        Commands::Export { format, output } => {
            let items = store.list_items(100_000)?;
            let rendered = match format {
                ExportFormat::Bibtex => export_bibtex(&items),
                ExportFormat::Json => serde_json::to_string_pretty(&items)?,
            };
            if let Some(output) = output {
                std::fs::write(output, rendered)?;
            } else {
                println!("{rendered}");
            }
        }
        Commands::Graph { item, depth } => {
            if let Some(item) = item {
                let item_id = ItemId::parse(&item)?;
                let edges = store.graph_edges(item_id)?;
                let graph = KnowledgeGraph::new(edges.clone());
                let neighborhood = graph.neighborhood(item_id, depth);
                for edge in &edges {
                    println!("{}\t{:?}\t{}\t{:?}\t{:.2}", edge.source, edge.kind, edge.target, edge.provenance, edge.confidence);
                }
                for (id, level) in neighborhood {
                    println!("node\t{id}\tdepth={level}");
                }
            } else {
                println!("graph output currently requires --item <id>; collection-wide graph export is next");
            }
        }
    }
    Ok(())
}

fn default_db_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".local/share/studium/studium.db")
}

fn import_path(store: &mut Store, library: LibraryId, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut imported = 0usize;
    let mut duplicates = 0usize;
    let mut skipped = 0usize;
    for file in candidate_files(path) {
        let Some(extension) = file.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()) else {
            skipped += 1;
            continue;
        };
        let content_type = match extension.as_str() {
            "pdf" => "application/pdf",
            "epub" => "application/epub+zip",
            "html" | "htm" => "text/html",
            _ => {
                skipped += 1;
                continue;
            }
        };
        let hash = sha256_file(&file)?;
        if store.attachment_by_hash(&hash)?.is_some() {
            duplicates += 1;
            continue;
        }
        let mut item = Item::new(library, ItemKind::Document);
        item.set_field("title", title_from_filename(&file))?;
        store.upsert_item(&item)?;
        let attachment = Attachment {
            id: AttachmentId::new(),
            item_id: item.id,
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
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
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

fn load_items(store: &Store, _library: LibraryId, item_ids: &[String]) -> Result<Vec<Item>, Box<dyn std::error::Error>> {
    if item_ids.is_empty() {
        return Ok(store.list_items(100)?);
    }
    let mut items = Vec::new();
    for id in item_ids {
        let parsed = ItemId::parse(id)?;
        let item = store.item(parsed)?.ok_or_else(|| format!("item not found: {id}"))?;
        items.push(item);
    }
    Ok(items)
}

fn export_bibtex(items: &[Item]) -> String {
    let mut output = String::new();
    for item in items {
        if matches!(item.kind, ItemKind::Attachment | ItemKind::Annotation | ItemKind::Note) {
            continue;
        }
        let entry_type = match item.kind {
            ItemKind::JournalArticle => "article",
            ItemKind::Book => "book",
            ItemKind::BookSection => "incollection",
            ItemKind::ConferencePaper => "inproceedings",
            ItemKind::Thesis => "phdthesis",
            ItemKind::Report => "techreport",
            ItemKind::Webpage => "misc",
            _ => "misc",
        };
        output.push_str(&format!("@{}{{{},\n", entry_type, bibtex_key(item)));
        push_bibtex_field(&mut output, "title", &item.title());
        if !item.creators.is_empty() {
            let authors = item.creators.iter().map(|creator| creator.name.display()).collect::<Vec<_>>().join(" and ");
            push_bibtex_field(&mut output, "author", &authors);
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
        ] {
            if let Some(value) = item.fields.get(key) {
                let value = value.as_text();
                let value = if target == "year" { value.chars().take(4).collect() } else { value };
                push_bibtex_field(&mut output, target, &value);
            }
        }
        output.push_str("}\n\n");
    }
    output
}

fn push_bibtex_field(output: &mut String, key: &str, value: &str) {
    if value.trim().is_empty() {
        return;
    }
    let escaped = value.replace('\\', "\\textbackslash{}").replace('{', "\\{").replace('}', "\\}");
    output.push_str(&format!("  {key} = {{{escaped}}},\n"));
}

fn bibtex_key(item: &Item) -> String {
    let family = item
        .creators
        .first()
        .map(|creator| match &creator.name {
            studium_core::CreatorName::Person { last, .. } => last.clone(),
            studium_core::CreatorName::Organization { name } => name.clone(),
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
    if key.is_empty() { item.id.to_string().replace('-', "") } else { key }
}
