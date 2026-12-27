# Studium

A native, local-first research workspace. Collect papers, read them in a fast asynchronous PDF and EPUB reader, annotate them, connect them in a knowledge graph, and cite them. Written in Rust on the Rune toolkit, with a CLI and a local HTTP API driven by the same engine as the desktop shell.

![Studium demo](docs/assets/demo.gif)

## Screenshots

| Library | Reader |
| --- | --- |
| ![Library, dark](docs/assets/library-dark.png) | ![PDF reader, dark](docs/assets/reader-dark.png) |
| ![Library, light](docs/assets/library-light.png) | ![PDF reader, light](docs/assets/reader-light.png) |

## Layouts and appearance

Studium ships three native placements of the same library, reader and research workspace, selected in **Settings → Appearance** (also in **View → Appearance…**):

- **Marginalia** (default) pairs a collection index and title-led rows with the selected record in the right margin; marks and notes sit beside the page.
- **Register** uses compact catalog rows with a bottom record ledger, and moves reader annotations into a bottom dock on wide windows.
- **Fieldwork** leads with the research question and reading queue, expands the selected record inline, and groups evidence beside its source.

The choice is stored locally as `ui.layout` (no schema or research-data change) and is independent of System, Light and Dark appearance. The Appearance sheet includes schematic previews, applies choices immediately and restores focus when dismissed. Only the active layout is mounted, and switching preserves selection, open documents, drafts, split reading and workspace state. Bundled OFL typefaces (Newsreader, Source Sans 3, IBM Plex Sans, IBM Plex Mono and Archivo) ship with notices and no runtime font downloads. See [DESIGN.md](DESIGN.md) for the shared palette, roles, metrics and adaptation rules.

## Features

**Library management**

- Collections and nested subcollections, tags with colors, saved searches, feeds, duplicate detection and merge, trash with restore
- Quick search across titles, creators, tags, notes, and the full text of every imported PDF and EPUB
- Advanced search builder with field, operator, and boolean composition
- Identifier import: paste a DOI, PMID, arXiv id, or ISBN and the item is created with full metadata from OpenAlex and OpenLibrary
- Bulk PDF import with embedded metadata extraction, folder import, drag and drop import from the filesystem
- PDF Tools: non-destructive split, merge, compress, watermark, page extract/delete/reorder, visual signatures (image or drawn), images-to-PDF, and password-protected copies in a native workspace
- Undo and redo across library edits, annotation edits, collection operations, and merges

**Reading**

- Asynchronous PDF rendering through PDFium: continuous and paginated scrolling, true zoom with persistent fit modes, rotation, encrypted PDFs, text search inside the document
- EPUB and web snapshot readers with font, margin, and spacing controls and exact position anchoring
- Split-pane reading, tabbed documents, tab reordering, session restore
- Read aloud with pause, resume, and position tracking

**Annotations**

- Highlights, underlines, ink with pressure-sensitive width, text notes, image annotations, eraser
- Custom colors beyond the preset palette, per-annotation comments, drag to move, full undo
- Pinned annotation sidebar with navigation and editing
- EPUB and snapshot highlights with their own sidebar

**Knowledge graph and workspaces**

- A local graph over citations, references, authors, topics, notes, and annotations
- Ranked discovery of related research through OpenAlex enrichment
- Research workspaces: questions, hypotheses with confidence history, reading queues, evidence boards

**Citations**

- APA, MLA, Chicago, and IEEE styles for copy citations and bibliographies
- Page locators pulled from the open reader position

**Sync and programmability**

- Sync with a reference-protocol server, including attachment files and interactive conflict resolution
- External-process plugin API: context menu actions, validated mutations, sidebar sections
- Full CLI and a localhost HTTP API over the same command surface as the UI
- German and English interface catalogs, system locale negotiation

## Installation

### Linux

Download the latest Linux package from [Releases](https://github.com/definitelynotguru/studium/releases/latest):

```sh
sudo apt install ./studium_<version>_amd64.deb   # Debian, Ubuntu, and derivatives
chmod +x Studium-<version>-x86_64.AppImage && ./Studium-<version>-x86_64.AppImage  # any distribution
```

Both packages bundle the pinned PDFium build, so there is nothing else to install. The `.deb` ships `studium-app` and the `studium` CLI; the AppImage runs the app with no arguments and the CLI with any argument.

### Windows

Every push to `main` builds a single `Studium-Setup.exe` on Windows CI. It installs the desktop app (`studium-app.exe`), the CLI (`studium.exe`), the pinned PDFium library, and the licenses into `%LOCALAPPDATA%\Programs\Studium` for the current user, without administrator rights. It is a CI build artifact, not a published release asset yet.

1. Open the repository's **Actions** tab, pick the latest successful **ci** run on `main`, and download the `Studium-Setup.exe` artifact (GitHub requires signing in to download artifacts). It downloads as the installer itself, not a zip.
2. Run `Studium-Setup.exe`. The installer is not code-signed, so Windows SmartScreen may show "Windows protected your PC". If it does, choose **More info**, then **Run anyway**.
3. Finish the wizard and start Studium from the Start menu. Nothing else needs to be downloaded or extracted.

The CLI lives next to the app, for example `"%LOCALAPPDATA%\Programs\Studium\studium.exe" --help`. Uninstall from **Settings > Apps** or the **Uninstall Studium** Start menu entry.

Windows x64 only; ARM64 is not built.

### From source

To build from source on Linux:

```sh
git clone https://github.com/definitelynotguru/studium.git
cd studium
scripts/fetch-pdfium.sh
export STUDIUM_PDFIUM_LIBRARY="$PWD/vendor/pdfium/linux-x64/lib/libpdfium.so"
cargo build --release
```

Requirements: a Rust stable toolchain, a C linker, and the pinned PDFium build fetched by `scripts/fetch-pdfium.sh`. To build the release packages locally after the release build, run `scripts/build-packages.sh`.

## Supported platforms

- **Linux x86_64**: developed and tested here; CI runs the full workspace tests and the parity harness.
- **Windows x64**: CI builds the release binaries with MSVC, packages them with the pinned PDFium DLL (`scripts/fetch-pdfium-windows.sh`) into `Studium-Setup.exe`, installs it, and imports and searches a PDF with the installed CLI. The parity harness runs on Linux only.
- **macOS**: the engine and the Rune shell are portable, but there is no PDFium bootstrap or CI for it. Treat it as unsupported.

## Migration and interoperability

Import formats: BibTeX, RIS, CSL JSON, MODS XML, CSV, and clipboard auto-detection of the same. Export formats: BibTeX, RIS, CSL JSON, CSV.

Moving an existing library is the deciding factor for most users, so import correctness is treated as a first-class feature with round-trip fixtures rather than a best-effort converter. The current state:

- **BibTeX, RIS, CSL JSON**: full import with duplicate detection, unknown fields preserved in `extra` for lossless round trips.
- **MODS XML**: full records with host volume, issue, pages, creator roles, and record-id dedupe.
- **Direct database migration from the legacy reference application's storage**: implemented with annotations carried over. Remaining gaps for group libraries, saved searches, feed subscriptions, and linked-file attachments are listed in the roadmap.

## Roadmap

The v1.0.0 feature set is complete and tested. This list is what comes next, in priority order.

1. **Migration depth**: group libraries, saved searches, feed subscriptions, and linked-file attachment styles are not migrated by the direct database import yet.
2. **Search performance**: ranking cost and database size amplification are the known targets. Numbers and methodology live in [docs/benchmarks.md](docs/benchmarks.md).
3. **More platforms**: a signed Windows installer published with releases, and macOS packages once the PDFium bootstrap and CI cover it.
4. **Group libraries**: shared collections over the sync protocol. Needs server infrastructure that does not exist yet.
5. **Wider localization**: the catalog infrastructure is in place with English and German complete; more locales are mechanical work.

Tracked architectural limitations and upstream toolkit gaps are documented in [docs/parity-inventory.md](docs/parity-inventory.md) and [docs/rune-gap-log.md](docs/rune-gap-log.md).

## Development

```sh
cargo test --workspace     # unit and integration tests
scripts/parity-check.sh    # behavioral parity harness
scripts/gate.sh            # the full validation gate
```

CI runs rustfmt, the workspace tests, and the parity harness on every push, and builds, installs, and smoke-tests the Windows installer. A `v*` tag reruns the same gate, then builds and publishes the packages; the release notes for a version live in `docs/releases/v<version>.md`. `scripts/build-packages.sh` builds the same `.deb` and AppImage locally. PDFium is pinned and fetched per machine; `vendor/pdfium` is not committed. Rune is pinned to an exact revision because it is pre-release.

## Workspace layout

| Crate | Responsibility |
| --- | --- |
| `studium-core` | Typed domain model, commands, queries, events, graph and workspace vocabulary |
| `studium-store` | SQLite persistence, migrations, invariants, normalized metadata and FTS5 indexing |
| `studium-formats` | Import/export parsing and serialization: BibTeX, RIS, CSL JSON, MODS, CSV |
| `studium-import` | Identifier resolution, embedded PDF metadata, webpage metadata import |
| `studium-cite` | Citation and bibliography formatting |
| `studium-pdf` | PDFium integration, extraction, asynchronous rendering, page editing, non-destructive PDF tools |
| `studium-ebook` | EPUB parsing, layout, and reading state |
| `studium-graph` | Knowledge graph construction, neighborhood queries, discovery |
| `studium-feed` | Syndication feed parsing and conversion |
| `studium-sync` | Sync protocol client, conflict preservation |
| `studium-plugin` | External plugin protocol, discovery, validated mutations |
| `studium-cli` | `studium` command-line interface |
| `studium-app` | Native desktop shell |

## Documents

- [Design language and native layouts](DESIGN.md)
- [Architecture](docs/architecture.md)
- [Rust rewrite principles](docs/rust-rewrite-principles.md)
- [PDF Tools](docs/pdf-tools.md)
- [Import/export formats](docs/import-export-formats.md)
- [Plugin protocol](docs/plugins.md)
- [Local API](docs/local-api.md)
- [Parity inventory](docs/parity-inventory.md)
- [Technology decisions](docs/technology-decisions.md)
- [Domain glossary](GLOSSARY.md)
