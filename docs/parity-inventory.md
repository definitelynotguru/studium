# Parity inventory

This inventory is the behavioral contract for the port. It is intentionally explicit because visual similarity alone is not parity. Each row eventually becomes an executable scenario with initial fixtures, actions, screenshots and database assertions.

Status values: `inventory`, `scenario`, `implemented`, `passing`.

## Global application shell

| Area | Behavior | Status |
| --- | --- | --- |
| Window | opens at the persisted content size and maximized state through the native geometry hook (scale-aware logical sizing, degenerate sizes rejected); platform titlebar behavior and position persistence remain inventory | scenario |
| Tabs | Reader documents open in a native tab strip beside the library tab with close controls, per-document state parking/restoration across tab switches, drag reordering persisted across restarts, and layout verified inside the window; re-opening a document focuses its existing tab rather than duplicating it (tabs key by attachment identity); open tabs and the active document restore across restarts through UI-state storage | scenario |
| Menus | Native in-app menu bar with File/Edit/View/Tools menus wired to existing actions: new item, import/export pickers, close tab, undo/redo/select-all/copy citations, advanced search, special views, sync and empty trash; entries carry command-state enablement and dismiss on click-away or dispatch; entries extend to child-note creation, duplication and trashing; OS-native menu integration and access keys remain inventory | scenario |
| Keyboard | Arrow-key row navigation with collapse skipping, Left/Right expand/collapse, Enter opens the selected PDF, Delete trashes selections, Cmd/Ctrl+W closes the active reader tab, Cmd/Ctrl+F focuses the library or reader search field, Cmd/Ctrl+Shift+A toggles the advanced builder, Cmd/Ctrl+Shift+I opens import, and Cmd/Ctrl+C copies citations through application key fallbacks; new tab/window shortcuts remain inventory | scenario |
| Command state | Commands disable when selection, editable state or active tab makes them invalid | inventory |
| Undo | Trash/restore, metadata field edits, creator edits, tag add/remove, collection membership/renames and item/note/annotation creation participate in undo/redo with batch-trash grouping and Cmd/Ctrl+Z / Cmd/Ctrl+Shift+Z shortcuts; annotation edits, moves, erasures and deletions now undo/redo with batching and open-reader refresh, while note text (covered in-session by editor-internal undo), deletion-permanence and structural operations remain inventory | partial |
| Localization | infrastructure done: strings externalize through build-time generated rune-i18n catalogs with compile-time extraction enforcement, CLDR plurals/numbers/lists, system-locale negotiation and reactive re-rendering; menus ship in English and German as the proving surface; remaining breadth is mechanical extraction across the rest of the shell | scenario |
| Accessibility | Every interactive control has role, label, focus order, keyboard path and screen-reader state | inventory |

## Library pane

| Area | Behavior | Status |
| --- | --- | --- |
| Collection tree | Shows personal library, unfiled items, deterministic duplicate candidates, collections, subcollections and executable saved searches; feeds and group sections remain inventory | scenario |
| Collection creation/membership | Create root or nested collections in the shell and add/remove the selected item through typed commands | scenario |
| Collection operations | Rename/delete run through typed commands and native sidebar controls, including descendant deletion and optional item trashing; rows open a context menu with new-subcollection, rename (seeded and focused) and delete actions; collections drag onto other collection rows to nest through a typed MoveCollection command with cycle rejection and undo support; expand/collapse state persists per library through UI-state storage | scenario |
| Membership | One item can belong to multiple collections; child rows always resolve to bibliographic parents when membership changes, so child items never acquire incorrect independent membership (verified in drag/drop coverage) | scenario |
| Saved searches | Named searches persist, execute in the native sidebar, and can be created/replaced/deleted from quick or advanced-builder queries; and rows refresh automatically on library additions and edits because queries re-evaluate against live state | scenario |
| Trash | Deleted items appear in the native trash view, restore through typed commands, and purge permanently only from trash with backing-child cleanup; trash displays hierarchically with trashed children nesting under trashed parents through persistent expander state; orphaned files in the managed synced-files directory garbage-collect through the store gc_orphaned_files sweep and the studium gc CLI command (referenced files survive, user-owned source documents outside the managed directory are never touched); emptying trash is available with two-click confirmation and purges hierarchies transactionally | scenario |
| Feeds | Feed subscriptions refresh, mark read/unread, convert entries to library items and clean up old entries (30-day read-entry purge after refresh) | scenario |
| Groups | Group libraries display permission, ownership and sync state | inventory |

## Item table

| Area | Behavior | Status |
| --- | --- | --- |
| Columns | Title, creator and date columns sort in both directions through clickable native headers while hierarchy stays grouped; publication now sorts and displays alongside them; DOI, URL, added and modified columns are toggleable through the header context picker with persistence and sorting; and headers drag-drop into free display ordering persisted across restarts | scenario |
| Virtualization | Large libraries mount only rows intersecting the viewport plus overscan while preserving hierarchical ordering; rubber-band selection maps intersecting rows arithmetically across the virtual window | scenario |
| Selection | Ctrl/Cmd-click toggles discontiguous multi-selection with anchor seeding, Shift-click selects visible-row ranges in either direction, plain clicks and arrow navigation collapse to single selection, rows render multi-selection state, and batch trashing applies to the effective selection with count reporting; Shift+Arrow range extension with pivot anchoring extends and retracts keyboard selection ranges, while and drags from empty list space rubber-band select intersecting rows live with a selection overlay; Cmd/Ctrl+A selects all visible rows and export scopes to active multi-selections | scenario |
| Drag/drop | Item rows drag onto collection rows as typed in-app payloads, adding membership through typed commands with child rows resolving to bibliographic parents and duplicate drops rejected; child rows drag onto bibliographic parent rows to re-parent attachments and notes with undo support; rows hand off to OS file drag-out when leaving the window, resolving attachment files directly and first file-backed children for bibliographic rows; bibliographic rows carry formatted citation text in the same drag-out payload | scenario |
| Context menu | Right-clicking item rows selects the row and opens a native menu anchored at the pointer with Open PDF, kind-aware citation copying, attachment file reveal and view-aware trash/restore actions plus click-away dismissal; trash and restore labels adapt to the selection count while editable-state adaptation and full action breadth remain inventory | scenario |
| Item hierarchy | Parent rows reveal child attachments and notes with indentation, expansion state and child-aware quick search; every row carries a type-specific colored letter badge mirroring the reference's per-kind icons | scenario |
| Quick search | Search updates incrementally, matches titles, creators, tags, note text and indexed PDF/EPUB full text, handles empty state and preserves selection behavior | scenario |
| Advanced search | Multi-condition boolean queries with field-specific operators run through CLI/store and a native clause builder with All/Any composition, editing, removal, live filtering and persistence, with field and operator chosen through inline dropdowns listing every option; opening the builder with quicksearch text seeds the first clause from it (query conversion), preserving existing edits | scenario |
| Duplicate view | Deterministic title/creator/year candidates appear in the native duplicate view and a selected candidate can absorb the next match through a typed merge that combines metadata, creators, tags, memberships, children and workspace references while moving the duplicate to trash; the native review surface supports primary-version choice and differing-field selection, while exact content-hash and matching web attachments consolidate annotations and reader state; batch multi-item selection, text-similarity attachment matching and full embedded-file mastering remain inventory | scenario |
| Retraction state | OpenAlex retraction parses, caches through migration-backed storage, propagates to collected/enriched items, and surfaces a visible warning banner in the details pane | scenario |

## Item details pane

| Area | Behavior | Status |
| --- | --- | --- |
| Inline metadata editing | Title, date, publication, DOI and abstract edit in-place and autosave through the shared command executor | scenario |
| Item type editing | Bibliographic item types can change through CLI, typed commands and a native scrollable type picker while attachment/note/annotation backing kinds remain protected; and type-specific field migration preserves invalid fields in `extra` reference-style | scenario |
| Metadata editor | Type-aware field list updates on item-kind changes and validates input | inventory |
| Creator editing | Add/remove creators and edit person names, organization names and roles in-place through the shared command executor | scenario |
| Creator ordering/modes | Creators reorder through native up/down controls and switch person/organization modes with name-carrying conversion, and reorder through drag-and-drop or keyboard-accessible buttons; complete role-picker ergonomics remain inventory | scenario |
| Tag editing | Add, deduplicate and remove tags in-place through the shared command executor | scenario |
| Tag selector/filter | Tags in the current view list with counts, toggle cumulatively with AND semantics, clear and compose with collection/search filters; color assignment is native with a cycling palette, colored dots and persistence; the details-pane tag input autocompletes from existing library tags with clickable filtered suggestions, and feed-conversion enrichment (authors and categories as creators/tags) toggles per library with persistence, and right-click context actions rename tags globally (inline editor migrating colors and active filters) or delete them everywhere | scenario |
| Notes list | Child notes display with previews and open into the backing note editor from clickable detail rows; and notes reorder manually through persisted up/down ordering within their parent | scenario |
| Child-note creation | Child notes create backing item and note row atomically from CLI or shell | scenario |
| Attachments list | PDF attachments open internally, web links open externally, local files open or reveal through the desktop system launcher from clickable detail rows with content-type badges; web links offer one-click snapshot conversion into managed storage; deeper snapshot fidelity (assets, pixel-perfect capture) remains inventory | scenario |
| Related items | User-created relationships add, deduplicate, remove and navigate in both directions through the details pane with picker-style suggestions filtering out existing relations; imported relationships remain inventory | scenario |
| Info sections | Abstract, extra, dates, identifiers, rights and library catalog fields preserve formatting | inventory |
| Custom sections | item-hook plugins run as external processes through a documented JSON protocol (discovery, context-menu surfacing, validated typed-command application) and section-hook plugins contribute read-only sidebar sections rendered natively, per docs/plugins.md | scenario |
| Empty/overflow | Long detail panes scroll while titles and narrow metadata truncate; complete responsive wrapping parity remains inventory | scenario |

## Notes

| Area | Behavior | Status |
| --- | --- | --- |
| Rich text | Notes load as safe rich HTML, edit with native command-key formatting and toolbar actions for bold, italic, underline, strike, lists, headings, blockquotes and code, and autosave serialized marks, inline text colors through a swatch row, and hyperlinks through an inline URL editor, all round-tripping through note HTML; inline images render and edit through rune pill images bridged to standard `<img>` html (data URIs and library file sources, size attributes honored, toolbar insertion copying picked images into the library), with embedded references remaining inventory | scenario |
| Embedded references | Citations and item links survive editing and export | inventory |
| Child notes | Notes attach to items and annotations with correct navigation | inventory |
| Plaintext note editing | Child notes edit title/body in-place and autosave plaintext plus safe HTML representation | scenario |

| Autosave | Edits persist transactionally without focus-loss data loss | inventory |
| Search | Note plaintext participates in SQLite FTS search and reindexes without stale content | scenario |
| Export | HTML/Markdown/print behavior preserves citations and embedded media | inventory |

## Attachments and files

| Area | Behavior | Status |
| --- | --- | --- |
| Import file | Copies, links or embeds files according to user choice and attachment type | inventory |
| Rename files | Metadata-driven naming templates apply predictably and reversibly | inventory |
| Locate files | Missing local attachment files show a red Missing state in the details pane and report the absent path instead of opening; missing attachments offer one-click relinking that searches nearby trees for the same filename and updates the stored path; externally-changed PDFs reindex on open (hash comparison, full-text field refresh, search reindex) | partial |
| Snapshots | Web snapshots preserve single-file content and reader behavior | inventory |
| File hashing | Content hashes identify duplication and cache invalidation | inventory |
| Storage sync | Future sync state is explicit and recoverable rather than a set of hidden flags | inventory |

## PDF reader

| Area | Behavior | Status |
| --- | --- | --- |
| Rendering | Pages render asynchronously through latest-wins background work, continuous mode incrementally prefetches a bounded nearby-page window through the byte-budgeted cache, and large documents virtualize page frames while key-based navigation reaches unmounted variable-height pages | scenario |
| Zoom | Toolbar and command-key zoom in/out/reset preserve per-attachment state, scale page layout with smooth transitions, re-render pages at zoom-bucketed resolution through the byte-budgeted cache, refresh stale continuous prefetch pages, re-sync scroll position and pan horizontally through the two-axis reader viewport; pinch and ctrl-wheel magnify gestures zoom the active reader viewport multiplicatively with clamping while scroll re-syncs; continuous-mode zoom anchors the focal scroll position by scaling the offset with the zoom ratio through exact viewport scrolling in both continuous and paginated modes; fit-width and fit-page compute exact zoom from measured viewport layout | scenario |
| Scrolling | Continuous vertical scrolling and single-page mode persist per attachment, scroll position synchronizes the current page, and keyboard navigation programmatically reveals pages; fully independent split-pane scroll physics and mixed-size page-offset precision remain inventory | scenario; independent split-pane scrolling in continuous mode is a documented limitation; reader page raster/glyph content can paint over dropdown menus opened above the viewport (observed with View-menu zoom entries over continuous pages; library overlays composite correctly), tracked upstream as anomalyco/rune#6858 (positioned_text glyph z-order escape) (both panes share one scroll viewport, independent only in paginated mode) |
| Text layer | Selection, copying and search align with rendered glyphs | inventory |
| PDF search | Visible matches paint byte-accurately and document-wide asynchronous search navigates matching pages forward and backward with wraparound; persistent document text indexing remains inventory | scenario |

| Outline | Hierarchical document outlines load asynchronously, render with depth, navigate destinations and reflect the current page | scenario |
| Thumbnails | Page thumbnails render asynchronously for the visible strip window through the byte-budgeted page cache, the strip virtualizes every document page with placeholders, follows reader page navigation, evicts distant bitmaps and navigates on click | scenario |
| Annotations | Highlight and underline render at content coordinates, ink strokes draw interactively with Chaikin-style smoothing and stylus pressure widths (per-point width arrays rendering as variable-width segments, splitting in parallel under the eraser, mouse fallback uniform), rapid nearby strokes merge, eraser drags split or delete strokes transactionally, click-placed text notes persist atomically, and image-region annotations drag out reference-style persistent rectangles with the 10 pt minimum plus asynchronously extracted bitmap previews in the annotation sidebar, text annotations render editable freeform content on the page at zoom-scaled font sizes, and image/text/ink annotations drag-move with PDF-coordinate persistence (ink through stroke hit-tested move regions), image annotations resize through corner handles clamped to the reference minimum size; rapid-stroke merging survives reader reopen within the ten-second window through persisted view state; image crops copy into an extracted-images note as embedded PNG bitmaps, and a note-from-annotations action compiles page-sorted excerpts, comments and crop images into a child note | scenario |
| Annotation inspection | Text-note, highlight, underline and ink annotations list page excerpts or positions, autosave comments, appear as attachment children and delete cleanly | scenario |

| Annotation sidebar | Document-wide annotations list with text/kind/comment filtering, page-order sorting, current-page visual synchronization and click navigation; kind/color alternative sort orders are native through a cycling control with within-group page ordering, and cards multi-select with Ctrl/Cmd-click, batching color changes and deletions across the selection with count reporting | scenario |
| Colors | Preset annotation colors persist and repaint text-note, highlight, underline and ink visuals; full custom picker/export representation remains inventory | scenario |
| Split view | Two panes can show different locations or documents with independent zoom/scroll | inventory |
| State restore | Sidebar state and complete tab/window reader restoration match reference behavior | inventory |
| Reading position | Last read page, zoom and continuous/single-page mode restore per attachment and persist across navigation | scenario |

| Rotation | Pages rotate left/right in-place through asynchronous quarter-turn edits, with rotation-aware text coordinates, persisted annotation-position transforms, CLI access and document reload; encrypted PDFs unlock through verified password registration persisted across restarts in the library database (hydrated into the process registry on startup) — CLI --password and a native reader prompt with wrong-password rejection — while nonstandard page-box edge cases remain inventory | scenario |
| Read aloud | done | scenario: PDF reader reads page text aloud from the current page forward with pause/resume/stop and restarts on navigation; EPUB and snapshot readers speak their sections; playback uses the upstream `rune-speech` platform backends |

## EPUB and snapshot reader

| Area | Behavior | Status |
| --- | --- | --- |
| EPUB navigation | EPUB archives import as book items with metadata/creators/full-text indexing, open into a native reading surface rendering spine sections as continuous paragraphs with adjustable text size, close control, scroll-fraction position persistence across close/reopen and full reader-tab integration (tabs register, park with loaded state, reactivate without re-parsing and close through the shared strip); text selections create persistent highlight annotations through the shared annotation model, rendering inline as byte-accurate span backgrounds per paragraph (creation, exact-range deletion, recoloring and comment editing are covered end-to-end); text size, margins and paragraph spacing adjust through toolbar controls and persist globally across restarts; reading positions persist exactly through measured paragraph anchoring (layout-callback positions, first-visible-paragraph tracking, fraction+anchor persistence with backward-compatible parsing) so positions survive text-size and spacing changes; a toggleable annotation sidebar lists highlights with color/excerpt, navigates on click and deletes directly | partial |
| Snapshot rendering | Archived pages render offline in a readable-text surface sharing the ebook reader; faithful visual fidelity remains inventory | partial |
| Annotations | Highlights create, persist, render inline and delete through exact-range selection in both EPUB and snapshot surfaces through the shared annotation modelwith recoloring and comment editing; location stability across reflow remains inventory | partial |
| Text search | Search finds and navigates matches across document structure with counts, highlighting and wraparound | scenario |

## Import and identifier lookup

| Area | Behavior | Status |
| --- | --- | --- |
| File import | BibTeX, CSL JSON and RIS round-trip core metadata with duplicate detection; native PDF picking imports atomically through the same store path, preferring embedded document-metadata titles and splitting metadata authors into typed creators; CSV imports through file and clipboard paths with header mapping, creators/tags/type detection and duplicate detection; MODS XML imports with host-publication contexts, page extents, creator roles and record-id duplicate detection; library archives remain inventory; the legacy RDF vocabulary is permanently out of scope because its namespace names the legacy application | scenario |
| Folder import | CLI folder import creates parent/child PDF structures, indexes extracted text and avoids duplicates; native multi-file picking and PDF drag-and-drop import batches atomically per file and recursive folder imports pick through a native folder dialog (bounded-depth traversal, hidden entries skipped) | scenario |
| Clipboard import | RIS, BibTeX and CSL JSON text on the clipboard imports through File > Import from Clipboard with format auto-detection, duplicate detection and item reload, sharing the studium-import bibliographic pipeline with the CLI | scenario |
| Identifier lookup | DOI, PMID and arXiv identifiers fetch OpenAlex metadata asynchronously in the shell and through the CLI with duplicate detection; ISBN resolves through OpenLibrary into typed book items and URLs import through web translation | scenario |
| Web translation | HighWire citation_*, Dublin Core and Open Graph metadata extract into typed items through CLI import-url and the native identifier input accepting URLs, with duplicate-URL detection and automatic HTML snapshot archival whose snapshots open in a native readable-text surface sharing the ebook reader machinery; citation_pdf_url documents download, validate, hash, index and attach beneath the imported item through the shared pipeline, while site-specific translator breadth remains inventory | partial |
| PDF metadata | Title, author, DOI and references are extracted conservatively with provenance | inventory |
| Errors | Malformed input reports actionable errors and never partially commits silent corruption | inventory |

## Export and copy

| Area | Behavior | Status |
| --- | --- | --- |
| Bibliographic export | BibTeX, CSL JSON and RIS exports preserve stable ids, fields, creators and unknown source fields, and the shell writes them through a native save dialog; BibLaTeX and RDF remain inventory; collection-scoped export resolves collections by name or id | scenario |
| Bibliography copy | Selected items copy bibliography entries with plaintext fallback; the citation style is configurable through the Edit menu (APA, MLA, Chicago, IEEE) and persists across restarts; arbitrary CSL style installation and locale selection remain inventory | scenario |
| Citation copy | Selected items copy citations in the configured style with plaintext fallback, batching multi-selections in first-creator/date/title order and attaching the open reader's page as a locator | scenario |
| Quick copy | Configurable quick-copy format works from keyboard and drag/drop | inventory |
| Report export | Printable item reports preserve notes, metadata and hierarchy | inventory |
| Round trip | Export then import preserves stable semantics even when IDs intentionally differ | inventory |

## Citations

| Area | Behavior | Status |
| --- | --- | --- |
| Styles | Embedded CSL styles render citations and bibliographies through the shared citation crate; style update management remains inventory | scenario |
| Quick copy | Native details pane copies APA in-text citations and bibliography entries to the clipboard with plaintext fallback | scenario |
| Locales | Terms, punctuation, dates and names localize correctly | inventory |
| Style editor | Style selection and preview update deterministically | inventory |
| Word integration | Future adapter seam for document processors; core citation state remains local | inventory |
| RTF scan | Citation markers scan and transform documents | inventory |

## Sync and collaboration

| Area | Behavior | Status |
| --- | --- | --- |
| Account state | Sign-in, key validation and permission errors surface clearly | inventory |
| Object sync | Items and collections sync through the reference protocol: version-numbered envelopes, since-pulls, conditional pushes, deletion tombstones and conflict counting via `studium sync` and a native sidebar surface with persisted server settings, background execution and outcome reporting, verified live against a protocol-implementing HTTP server; note content and parent linkage round-trip for child objects; deletions push end-to-end (local tombstones queue, propagate to the server and purge on peers); conflicts preserve dirty local edits (local wins and pushes its resolution) with conflict keys reported; attachment file payloads now upload on push and download into a per-database synced-files directory on pull, verified live over HTTP; interactive conflict resolution surfaces conflicted items in the sync section with the remote snapshot preserved, offering use-remote and keep-local resolution; server-compatible key mapping remains inventory | partial |
| File sync | Storage upload/download, hash verification and partial progress are recoverable | inventory |
| Groups | Roles, editable state, membership and shared library semantics | inventory |
| Offline | Offline changes queue and reconcile explicitly after reconnect | inventory |
| Migration | Local database migration validates counts, backs up and can roll back | inventory |

## Knowledge graph

These are native improvements beyond strict parity. They still require the same verification discipline.

| Area | Behavior | Status |
| --- | --- | --- |
| Local citation graph | Shows every known outgoing reference, incoming citation and other local link with direction, provenance, confidence and click navigation; radial nodes deduplicate reciprocal edges | scenario |
| External works | Explicitly discovered referenced and citing works appear as distinct external nodes rather than fake local items | scenario |
| Discovery collection | Clicking an external graph node collects it as a real deduplicated library item with metadata, creators, topics and cached-work provenance | scenario |
| Authors | Shared-author expansion distinguishes exact identifiers from name inference | inventory |
| Topics | Topic relationships expose source and confidence | inventory |
| Notes | Personal notes and PDF annotations derive first-class local graph connections for parent papers, attachments and the note/annotation items themselves, with distinct visual node types | scenario |
| Discovery | Explicit graph-panel discovery runs off the UI thread, caches matched, referenced and citing external works, refreshes the graph and reports failures | scenario |
| Discovery ranking | Unread or absent relevant work is scored by citation impact, reference/citing direction, topical overlap and library availability, then exposed as clickable research-gap candidates | scenario |
| Layout | Force, timeline and focused-neighborhood layouts preserve interaction state | inventory |
| Offline | Existing graph remains fully usable offline; enrichment is resumable | inventory |

## Research workspaces

| Area | Behavior | Status |
| --- | --- | --- |
| Questions | Create research questions in the shell and persist them through typed workspace commands | scenario |
| Question depth | Edit text, link the selected item, prioritize and close/reopen research questions in the shell | scenario |
| Hypotheses | Create hypotheses in the shell, link evidence and persist through typed workspace commands | scenario |
| Hypothesis depth | Edit statements and confidence in the shell; evidence polarity cycles supports/contradicts/neutral per card, and hypothesis history logs confidence changes, statement revisions and evidence additions with timestamps, rendered in the shell and persisted in the workspace model | scenario |
| Reading queue | Add selected items from the shell, avoid duplicates, mark entries read and show progress | scenario |
| Queue depth | Native reordering, priority cycling and queued/reading/skimmed/read/archived transitions | scenario |
| Evidence board | Evidence cards keep editable excerpts/comments, support/contradiction polarity and exact item, note or annotation links; cards can be added from the selected item, open their source or be removed | scenario |
| Progress | Workspace progress reflects explicit states rather than inferred file counts alone | inventory |

## Programmable interface

| Area | Behavior | Status |
| --- | --- | --- |
| CLI | Import, search, cite, export and graph commands expose machine-readable and human output | inventory |
| Local API | Documented local API exposes authenticated command/query access for automation | inventory |
| Scripting safety | Mutating commands are transactional and idempotent where retries are expected | inventory |
| Versioning | CLI/API schema versions are explicit and backward compatibility is deliberate | inventory |

## First executable parity slices

These are the first slices small enough to verify end to end:

1. Create library, create journal article, edit title/creator/tag, search it, export it.
2. Import a folder of PDFs, avoid duplicate files by hash, preserve missing metadata visibly.
3. Open item in reader, render first pages, zoom, scroll, select text and restore position.
4. Add a highlight annotation, edit its comment/color, restart and verify exact placement.
5. Copy APA bibliography for two journal articles and compare expected output.
6. Create collection hierarchy, move items, delete/restore and verify membership.
7. Construct local citation graph from imported references and verify direction/provenance.
