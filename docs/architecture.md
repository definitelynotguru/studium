# Studium architecture

## Shape

Studium is a Rust workspace with a typed local-first core and thin adapters.

```text
┌─────────────────────────────────────────────────────────────┐
│ Rune desktop shell                                          │
│ windows, panes, menus, keyboard, PDF canvas, graph canvas   │
└───────────────┬─────────────────────────────────────────────┘
                │ commands / queries / event snapshots
┌───────────────▼─────────────────────────────────────────────┐
│ studium-core                                                │
│ domain types, invariants, commands, queries, workspace model│
└───────┬───────────────┬───────────────┬───────────────┬─────┘
        │               │               │               │
┌───────▼──────┐ ┌──────▼──────┐ ┌──────▼──────┐ ┌──────▼─────┐
│ studium-store│ │ studium-pdf │ │studium-cite │ │studium-graph│
│ SQLite + FTS │ │ PDFium seam │ │CSL/Hayagriva│ │edges/OpenAlex│
└──────────────┘ └─────────────┘ └─────────────┘ └────────────┘
```

`studium-import` owns file preparation, content hashing, duplicate detection and atomic parent/attachment creation shared by the CLI and shell. The CLI, Rune shell and future local HTTP API all use the same command and query surface. Domain logic must be executable headlessly.

## Reference implementation lessons carried forward

The reference implementation is a mature desktop research manager with these broad subsystems:

- a main library window with a collection tree, item table, item details pane, tag selector and tabbed reader
- a layered object model over SQLite with libraries, items, typed metadata, creators, collections, tags, notes, attachments, annotations, saved searches, feeds, relations, sync state and full text
- a translation framework with hundreds of web translators and import/export translators
- a citation pipeline using CSL styles and locales
- a document reader covering PDF, EPUB and HTML snapshots with annotations
- a document worker for PDF text extraction, annotation processing and structured-document text
- a rich-text note editor
- browser connector integration through a local HTTP server
- file sync, object sync, groups, feeds, duplicate detection, retraction checking and plugin APIs

Studium keeps the user-facing breadth but does not copy the legacy implementation structure. The core uses explicit typed state, deterministic persistence invariants and small module seams.

## Core invariants

1. Every object has a stable typed ID.
2. Display names, paths and filenames are never identity.
3. Metadata imported from external formats is parsed at boundaries and preserved when unknown.
4. An item cannot reference a collection, creator role or relationship kind that does not exist.
5. Attachment identity and file identity are separate; moving a file does not rewrite research identity.
6. Annotation positions are content coordinates, independent of zoom or device scale.
7. Relationship edges always carry provenance and confidence.
8. Index data, thumbnails and rendered pages are derived artifacts and can be rebuilt from source truth.
9. Every mutation is transactional across entity tables and derived-index updates.
10. UI state never becomes the only copy of research state.

## Persistence model

SQLite is the source of truth. The first schema covers:

- libraries
- items and typed metadata fields
- ordered creators and creator roles
- tags
- collections and collection membership
- attachments and content hashes
- notes
- annotations
- provenance-bearing graph edges
- workspaces
- FTS5 virtual index rows

The schema deliberately separates durable truth from derived search data. FTS rows are updated in the same transaction as item mutations, but they remain rebuildable.

## Search strategy

SQLite FTS5 is the baseline because it is local-first, transactional and already embedded. Tantivy remains a possible second adapter if measurements show that ranking, indexing throughput or large-library behavior requires a dedicated search engine. The search interface must hide that choice from callers.

## PDF strategy

PDFium sits behind `studium-pdf`. The engine interface owns:

- document open/close lifecycle
- page count and dimensions
- page rasterization requests
- text extraction
- annotation coordinate mapping
- cancellation
- cache keys based on document hash, page, scale, rotation and render flags

The UI does not call PDFium directly. Rendering is asynchronous, with a small control coordinator and bounded worker pool. Page bitmaps and text layers have separate cache policies.

Non-destructive PDF Tools sit in the same crate under `studium-pdf::tools`: `lopdf` performs page surgery, split/merge, watermark and signature stamping, image embedding, structural compression and password encryption on new byte buffers; PDFium renders previews and verifies output. Encrypted and digitally signed inputs are refused for writes, high-risk features (forms, XFA, attachments) are reported before export, and writes stage temporary files before renaming. The desktop shell owns planning, confirmation modals, native OS file/folder pickers and background workers in `pdf_tools.rs`; it does not touch the database and never imports exports into the library. See [docs/pdf-tools.md](pdf-tools.md).

## Knowledge graph strategy

Relationships are durable rows before they are pixels. The graph layer builds projections for:

- outgoing references
- incoming citations
- shared authors
- shared topics
- notes and evidence links
- external works not yet in the library
- discovery candidates and gaps

OpenAlex is an optional enrichment adapter. Network use is explicit, cached, rate-limited and degradable offline. External entities are not silently merged into local items; matches carry confidence and provenance.

## Workspace strategy

Workspaces are projections over library data. They contain research questions, hypotheses, reading queue entries, evidence cards and progress state. Evidence cards link back to item, note or annotation items and record excerpt, comment and polarity without copying the underlying research objects into a separate document silo.

## Rune shell strategy

The Rune shell is intentionally thin:

- view state mirrors snapshots and events from the core
- commands are submitted through the shared command interface
- expensive work is represented as cancellable tasks with progress states
- lists are virtualized
- visual parity scenarios drive whole-window screenshots and input behavior
- accessibility labels and keyboard paths are part of the element tree, not an afterthought

Rune is pre-release and pinned to revision `86ede81f47904d784d743574784e0f03643577d1`. Every Rune limitation encountered during implementation goes into [the gap log](rune-gap-log.md) with impact, repro and upstream status.

## Native design and appearance

The native shell exposes one shared control vocabulary and three layout presets rather than three live trees. `design.rs` owns `LayoutPreset` (`Marginalia`, `Register`, `Fieldwork`), resolved light/dark palettes, bundled font families and scale-aware metrics. `controls.rs` owns shared native action, input, heading and icon builders. `main.rs` owns the active preset and theme override, while `settings.rs` presents the Appearance sheet and emits choices without touching storage directly.

Only the selected placement mounts for Library, Reader, Workspace and secondary workflows. Pane order and margins are chosen before the active tree is built. Changing presets preserves selection, query, open tabs, split panes, zoom/fit state, unsaved drafts, workspace history and undo; it does not reload documents, start fetches, create evidence links or rewrite research data. Narrow windows adapt within the active preset, for example moving reader annotations into a Notes tab and keeping active editors reachable by scrolling.

The sole durable addition is `ui.layout` in the existing `ui_state` store (`marginalia`, `register`, `fieldwork`). Missing, unknown and future values fall back to Marginalia without overwriting stored data; a failed save keeps the session choice and surfaces an error. System, Light and Dark remain independent of layout and the View menu theme actions agree with the sheet. Annotation colors and PDF page pixels remain document data and are never themed. Bundled typefaces carry OFL notices under `crates/studium-app/assets/fonts`; there are no runtime downloads. See [DESIGN.md](../DESIGN.md).

## Module seams

### Rune shell seams

The shell stays split by ownership rather than by visual component library: `design.rs` is pure tokens and metrics, `settings.rs` is pure Appearance presentation, `controls.rs` builds shared Rune elements, and existing `library*.rs`, `reader.rs`, `workspace.rs`, `details.rs`, `notes.rs`, `ebook.rs` and `pdf_tools.rs` owners keep command execution and specialized geometry. No Rune type crosses into domain or storage crates, and no new workspace crate was added for the layout or PDF Tools work; the app enables Rune's `native-file-dialog` feature so its pickers reach the OS (adding `rfd` to `Cargo.lock`).

### Core command seam

Small interface, deep implementation. UI and CLI submit `LibraryCommand` values and read snapshots through `LibraryQuery`. Callers do not know SQL, PDFium, Hayagriva or OpenAlex types.

### Storage seam

The store owns migrations, transactions, integrity checks, indexing and persistence errors. It accepts domain objects, not loose key-value bags.

### Citation seam

The citation adapter converts core items into bibliography inputs and returns formatted output. Hayagriva types remain inside `studium-cite` so the processor can evolve without infecting the UI or CLI.

### PDF seam

The PDF adapter owns PDFium objects and rendering details. Core code deals in document IDs, page numbers, extraction results, cache invalidations and annotation geometry.

### Graph seam

The graph adapter consumes relationship rows and external provider responses. It exposes neighborhoods, ranked discovery candidates and evidence-aware expansions.

## Concurrency model

- One logical command coordinator sequences mutations.
- SQLite writes are serialized.
- SQLite reads may be pooled after the first measured need.
- PDF rendering, text extraction, indexing and external network work run in bounded workers.
- Every worker task carries cancellation and progress state.
- Tests can execute the same transitions synchronously.

## Verification model

- Unit tests cover invariants and pure transformations.
- SQLite round trips cover persistence and migration behavior.
- Property tests cover import/export and coordinate transformations.
- Headless Rune tests cover element behavior.
- Parity scenarios cover cross-surface behavior and whole-window visuals.
- Randomized tests use deterministic seeds and emit reproduction data.
