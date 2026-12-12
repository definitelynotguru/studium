# Import and export formats

Studium treats bibliographic formats as reversible domain mappings rather than opaque file imports. Format code lives in `studium-formats` so the CLI, desktop application, local API, tests, and future sync/translator layers use the same parser and serializer.

## BibTeX

Implemented now:

- `.bib` and `.bibtex` file import through `studium import`
- Article, book, book-section, conference-paper, thesis, report, preprint, webpage, manuscript, and generic document kind mapping
- Author and editor parsing with comma-style and western-order personal names
- Core metadata mapping for title, publication, book title, publisher, date/year, DOI, URL, pages, volume, issue, abstract, ISBN, ISSN, language, and keywords
- Unknown fields preserved in `extra` as `key=value` entries
- Original BibTeX keys and entry types preserved in internal metadata for stable round trips
- Duplicate detection by BibTeX key across repeated imports
- Export through `studium export --format bibtex`, including editor roles and deduplicated keys when generated keys collide

Known limitations:

- BibTeX string macros are concatenated but not yet semantically expanded through `@string` definitions.
- LaTeX accents and text-formatting commands are not fully translated to Unicode rich text yet.
- Corporate-author brace provenance is not preserved perfectly after cleanup.
- Crossref/series relationships and BibLaTeX-specific data models are incomplete.
- MODS, RDF, CSV, library-archive, and translator-driven web imports remain unimplemented.

These limitations belong in executable fixtures as import fidelity grows; they should not be hidden behind permissive parsing.

## CSL JSON

Implemented now:

- Single-object or array `.json` import when objects carry a CSL `type`
- Common kind mapping for journal articles, conference papers, books, chapters, theses, reports, webpages, blog posts, datasets, preprints, manuscripts, and documents
- Personal and literal creator mapping for authors and editors
- Date-part conversion for year, month, and day precision
- Core metadata mapping for container title, DOI, URL, abstract, pages, volume, issue, publisher, ISBN, and ISSN
- Keyword import into tags and tag export back to comma-separated keywords
- CSL identifiers, types, and unknown JSON fields preserved for round trips
- Duplicate detection by CSL id when present, otherwise by normalized title/date/DOI fallback
- Export through `studium export --format csl-json`

Known limitations:

- CSL type coverage is not exhaustive; unmapped types currently become generic documents while preserving their original type metadata.
- Name particles, suffixes, non-dropping particles, and institutional-author nuance are simplified.
- Date seasons, circa flags, literals, and range dates are not fully modeled yet.
- The importer intentionally ignores Studium's internal debugging JSON export rather than treating it as CSL input.

## RIS

Implemented now:

- `.ris` file import through `studium import`
- Repeated entries, repeated tags, and continuation-line concatenation
- Common kind mapping for journal articles, conference papers, books, chapters, theses, reports, webpages, blog posts, datasets, manuscripts, and generic documents
- Author and editor parsing with comma-style names
- Core metadata mapping for title, publication/book title, publisher, year/date, DOI, URL, pages, volume, issue, abstract, identifier, and language
- Keyword import into tags and tag export as repeated `KW` lines
- RIS identifiers, original types, and unknown tags preserved for round trips
- Duplicate detection by RIS id when present, otherwise by normalized title/date/DOI fallback
- Export through `studium export --format ris`

Known limitations:

- RIS subtypes and platform-specific vendor extensions are only partially normalized.
- Person-name suffixes, roles beyond author/editor, and structured dates are simplified.
- Page ranges are normalized to one `pages` field and may lose unusual non-range forms.
