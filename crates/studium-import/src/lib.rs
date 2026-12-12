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
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Core(#[from] studium_core::Error),
    #[error(transparent)]
    Store(#[from] studium_store::StoreError),
}

pub fn prepare_pdf_import(path: &Path) -> Result<PreparedPdfImport, ImportError> {
    Ok(PreparedPdfImport {
        path: path.to_path_buf(),
        title: title_from_filename(path),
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

fn extract_pdf_text(path: &Path) -> Option<String> {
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
    use super::*;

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
