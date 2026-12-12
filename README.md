# Studium

**Research and knowledge management. Knowledge, connected.**

A native, local-first research workspace for collecting, reading, connecting and citing knowledge. Built with Rust and Rune.

> Status: early foundation. The first implementation pass is establishing the typed domain core, SQLite storage, programmable CLI, parity methodology, and Rune shell architecture.

## Principles

- **Local-first:** your library, notes, files, annotations and graph remain usable without a network.
- **Programmable:** the same Rust engine powers the desktop UI, CLI and local API.
- **Native reading:** asynchronous PDF rendering, intelligent caching, split-screen reading and responsive annotation tools.
- **Connected research:** citations, references, authors, topics, notes and unread relevant research become a first-class knowledge graph.
- **Research workspaces:** questions, hypotheses, reading queues, evidence boards and progress are project objects rather than loose files.
- **Verifiable parity:** behavior and visual compatibility are tested through executable scenarios, not remembered manually.

## Programmable interface

The target CLI surface is:

```sh
studium import ./papers
studium search "memory safety"
studium cite --style apa
studium export --format bibtex
studium item lookup 10.1038/nature12373
studium item lookup arXiv:1706.03762
studium enrich <item-id> --discover 5
studium graph --collection rust
studium pdf rotate paper.pdf --pages 0 --degrees 90
studium serve --addr 127.0.0.1:8642
```

The CLI and UI are intentionally thin adapters over the same core commands and queries.

## Workspace layout

| Crate | Responsibility |
| --- | --- |
| `studium-core` | Typed domain model, commands, queries, events, graph and workspace vocabulary |
| `studium-store` | SQLite persistence, migrations, invariants, normalized metadata and FTS5 indexing |
| `studium-formats` | Import/export format parsing and serialization, covering BibTeX, CSL JSON and RIS |
| `studium-cite` | Citation and bibliography formatting through a dedicated citation seam |
| `studium-pdf` | PDF engine seam, PDFium integration, extraction, asynchronous rendering policy and page-structure editing |
| `studium-graph` | Knowledge graph construction, neighborhood queries and discovery logic |
| `studium-cli` | `studium` command-line interface |
| `studium-app` | Native Rune desktop shell |

## Documents

- [Rust rewrite principles](docs/rust-rewrite-principles.md)
- [Architecture](docs/architecture.md)
- [Parity inventory](docs/parity-inventory.md)
- [Rune gap log](docs/rune-gap-log.md)
- [Technology decisions](docs/technology-decisions.md)
- [Local API](docs/local-api.md)
- [Import/export formats](docs/import-export-formats.md)
- [Domain glossary](GLOSSARY.md)

## Development

```sh
cargo check
cargo test
scripts/parity-check.sh
cargo run -p studium-cli -- --help
cargo run -p studium-app
```

PDF features use PDFium at runtime. On a Linux x86_64 development machine, bootstrap the pinned PDFium build with:

```sh
scripts/fetch-pdfium.sh
export STUDIUM_PDFIUM_LIBRARY="$PWD/vendor/pdfium/linux-x64/lib/libpdfium.so"
```

The `vendor/pdfium` directory is local machine state and is not committed.

Rune is pinned to an exact development revision because it is pre-release. The workspace root carries the required `[patch.crates-io]` entries at the same revision.

## License

AGPL-3.0-or-later
