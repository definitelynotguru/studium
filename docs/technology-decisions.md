# Technology decisions

This document records the initial stack research and the constraints that shape implementation. It is a working decision record, not a marketing comparison.

## Rune

Source: [AnomalyCo Rune](https://github.com/anomalyco/rune), especially `README.md`, `crates/rune/README.md`, `ARCHITECTURE.md`, and the bundled examples at revision `86ede81f47904d784d743574784e0f03643577d1`.

Relevant capabilities:

- native GPU-rendered Rust UI on desktop, mobile and web
- headless rendering to PNG, element-tree dumps and scripted input without a display server
- virtualized rows, memoized subtrees, selectors, live values, background tasks and latest-wins requests
- positioned text explicitly intended for selectable and accessible overlays over externally rendered pages such as PDF bitmaps
- dynamic RGBA `Pixels` that can update without re-running the whole view
- native menus, context menus, file dialogs, drag/drop, multi-window support and accessibility trees
- performance guidance around zero work at rest, post-first-frame startup and memory trimming

Constraints:

- Rune is pre-release.
- Consumers must pin a `dev` revision.
- Cargo does not inherit dependency patches, so the application workspace must repeat every Rune patch at the same revision.
- The framework evolves quickly; APIs must be isolated in the shell layer.
- Every mismatch or missing capability must become a reproduction in [the gap log](rune-gap-log.md) and, when actionable, an upstream issue.

Decision: use Rune for the desktop shell. Do not leak Rune types into domain, storage, citation, graph or PDF modules.

## SQLite and FTS5

Sources: [rusqlite](https://github.com/rusqlite/rusqlite) and [SQLite FTS5](https://sqlite.org/fts5.html).

Relevant capabilities:

- `rusqlite` is an ergonomic Rust wrapper around SQLite.
- The `bundled` feature compiles a current SQLite, avoiding host-version differences.
- FTS5 is a SQLite virtual table module for full-text search.
- FTS5 can index external content or separately managed content and supports query operators, tokenizers, prefix indexes and ranking.

Why baseline:

- The library, metadata, notes, annotations, graph edges and search index share one local transactional database.
- FTS updates can commit atomically with source mutations while remaining rebuildable.
- Embedded search avoids a second storage engine during the correctness-first phase.

Constraints:

- FTS5 query syntax must be generated safely from user text.
- Ranking and large-scale incremental indexing may be weaker than a dedicated search engine.
- Complex faceting, typo tolerance and advanced relevance are not the initial parity requirement.

Decision: implement SQLite FTS5 first. Measure with realistic libraries before considering a second search engine.

## Tantivy

Sources: [Tantivy documentation](https://docs.rs/tantivy/latest/tantivy/) and [Tantivy README](https://github.com/quickwit-oss/tantivy).

Relevant capabilities:

- Lucene-inspired embeddable search engine written in Rust
- strict schema, tokenization, positions, stored fields, faceting and BM25-style retrieval
- explicit index commits and multithreaded indexing

Why deferred:

- It introduces another durable artifact with independent commit and crash-recovery semantics.
- It is not needed to establish correctness of the domain model or basic full-text search.
- The deciding evidence must be measured: indexing throughput, memory use, relevance, update latency and rebuild behavior on realistic libraries.

Decision: keep Tantivy as a possible adapter behind the search seam. Do not add it to the dependency graph until SQLite FTS5 fails a measured requirement.

## PDFium and `pdfium-render`

Source: [pdfium-render documentation](https://docs.rs/pdfium-render/latest/pdfium_render/).

Relevant capabilities:

- idiomatic Rust bindings to PDFium, the C++ PDF library used by Chromium
- page rendering to bitmaps
- text and image extraction
- forms, signatures, attachments, annotations, links, page objects and document creation/editing
- runtime binding to system-provided or bundled PDFium libraries
- examples covering threaded use and WASM packaging

Constraints:

- PDFium is external native code, so packaging and platform library distribution are first-class work.
- Runtime binding means startup must handle a missing or incompatible library without crashing the whole application.
- Rendering and extraction need cancellation and cache discipline; binding availability does not solve product performance.
- Annotation rendering and editing semantics require a fixture corpus because coordinate systems and page transformations are correctness-critical.

Decision: use `pdfium-render` behind the narrow `studium-pdf` seam. The first implementation must detect and report engine availability explicitly. Package a known PDFium binary per platform rather than relying on whatever the host happens to provide.


## `lopdf` for page-structure edits

PDFium is a rendering and inspection engine in this architecture, not the writer used for document-structure edits. Page rotation therefore uses `lopdf` inside the same narrow `studium-pdf` seam: it edits only intrinsic page rotation entries, stages the rewritten bytes beside the original file and atomically replaces the user-visible path after flushing. PDFium remains the behavioral oracle for whether the edited document renders and measures correctly.

PDF Tools extend the same write seam without adding a PDF writer or custom cryptography: page surgery, split/merge, watermark and signature overlays, image embedding and structural compression use `lopdf`; password protection builds `lopdf`'s standard security handler (AES-256/R6 or AES-128/R4) and verifies the encrypted copy by reopening it before writing. Compression uses the existing `flate2` crate, image decoding/encoding uses the already-vendored `image` crate with PNG/JPEG/GIF/WebP features, and `getrandom` supplies OS entropy for file IDs and encryption material. All three packages were already present in the workspace lockfile. The app enables Rune's `native-file-dialog` feature so PDF Tools file, image, signature and destination-folder pickers reach the OS (Linux uses the XDG desktop portal over D-Bus, Windows uses Win32 `IFileDialog`, macOS uses AppKit/rfd); this adds the `rfd` crate to `Cargo.lock` and no new bundled native library. PDF Tools always export new copies and never rewrite a source; see [pdf-tools.md](pdf-tools.md).

## Hayagriva

Sources: [Hayagriva repository](https://github.com/typst/hayagriva), [format documentation](https://github.com/typst/hayagriva/blob/main/docs/file-format.md), and [crate documentation](https://docs.rs/hayagriva/latest/hayagriva/).

Relevant capabilities:

- Rust bibliography data model
- YAML literature collections
- BibTeX/BibLaTeX interoperability
- CSL formatting for in-text citations and bibliographies
- embedded archive covering thousands of citation styles and locales
- library and CLI usage

Constraints:

- Its native entry model is not identical to the application item model.
- Conversion must preserve unmappable metadata somewhere instead of dropping it.
- Formatting output needs fixture tests per style because small metadata mapping differences become visible citation bugs.
- Dependent CSL styles need an offline resolution strategy if users add external styles.

Decision: use Hayagriva behind `studium-cite`. Convert core items at the boundary and never expose Hayagriva types through app commands.

## OpenAlex

Sources: [OpenAlex API reference](https://help.openalex.org/api/) and [OpenAlex citation data documentation](https://help.openalex.org/data/works/citations/).

Relevant capabilities:

- REST API over works, authors, sources, institutions, topics and related entities
- no key required for basic use, with a free key raising the daily budget
- `referenced_works` for outgoing citations and `cited_by_count` for citation volume
- citation links built from source reference lists and, for open-access works, PDF extraction
- filtering by stable entity IDs rather than ambiguous names
- DOI, ORCID, ROR and ISSN lookup paths

Constraints:

- Citation extraction and linking are probabilistic. Provenance and confidence are product requirements, not decoration.
- Online enrichment must be optional, rate-limited, cached and offline-degradable.
- External works must remain distinct from local items until the user explicitly imports or links them.
- Nested API entities are dehydrated stubs, so graph expansion requires deliberate fetching rather than assuming complete records.

Decision: implement OpenAlex as one enrichment provider behind a graph-provider seam. Store provider entity IDs, retrieval time, confidence and raw evidence references. Never block local graph construction on network availability.

## Initial dependency posture

Use now:

- `rusqlite` with bundled SQLite
- `hayagriva` with embedded styles
- `pdfium-render` behind an engine seam
- `clap` for the CLI
- `serde` for durable/imported data boundaries
- `uuid` v7 identifiers

Defer until measured or needed:

- Tantivy
- a plugin scripting runtime
- sync conflict replication
- additional citation providers
- vector search or embedding indexes

## Security and privacy posture

- Network enrichment is explicit and provider-specific.
- Metadata lookups should prefer identifiers already present in user data rather than uploading whole library contents.
- External API responses are untrusted input and parsed at boundaries.
- PDF parsing is native-code risk; isolate crashes where practical and keep engine failures out of the core state machine.
- Credentials belong to a future sync adapter, not the core domain model.


## External-work records

OpenAlex matches and their referenced-work context are persisted as `ExternalWork` records, not as library items. This keeps discovery separate from collection: a paper the user has merely seen in a graph is not presented as a paper the user owns. The CLI enrichment path caches provider responses locally before graph rendering, preserving provenance and offline inspectability while avoiding fake local bibliographic items.

## Native layouts and bundled fonts

The M3-12 redesign keeps all presentation in the existing Rune shell. It adds no web stack, UI framework, CSS engine or dependency pin change. Shared roles and metrics live in `design.rs`, shared native controls in `controls.rs`, and the Appearance sheet in `settings.rs`; the three layout presets are placements of the same controls and owners. This keeps domain, storage, PDF and citation crates independent of visual state and ensures switching presets cannot duplicate a reader, editor, command handler or fetch.

Typefaces are bundled as OFL assets under `crates/studium-app/assets/fonts` with license notices: Newsreader, Source Sans 3, IBM Plex Sans, IBM Plex Mono and Archivo. Bundling keeps typography deterministic offline and avoids runtime font downloads or a network dependency on first launch. Cost is about 2.5 MB of repository and binary assets; adding a family requires updating the bundled bytes, license notice and release packaging together. System fallback still shapes missing scripts such as CJK, Arabic, Indic and math.

Only one durable preference is added: `ui.layout` in the existing `ui_state` table. It is optional UI state, not schema or research data, and older builds can ignore it without data loss. No animation engine was introduced; high-frequency and reading interactions remain instant.
