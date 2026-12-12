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
- RIS, CSL JSON, MODS, RDF, and translator-driven web imports remain unimplemented.

These limitations belong in executable fixtures as import fidelity grows; they should not be hidden behind permissive parsing.
