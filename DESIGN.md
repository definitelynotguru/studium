# Studium design language and native layouts

A reader should recognize a paper by its title and be able to retrace a claim to the passage that prompted it. Studium keeps that context in a margin, a ledger or a question band rather than in nested cards. The title, document and research question must still make sense when a secondary pane is closed.

## Three native layout presets

**One application, three placements of the same controls and research data.** Only the selected layout is mounted. Switching layouts does not reload the library, reopen documents, create a workspace copy, reset undo or record new evidence. Toolbar, table, reader, workspace and command ownership stay single.

| Preset | Library and navigation | Reader | Research workspace |
| --- | --- | --- | --- |
| **Marginalia** (default) | Persistent 208-point collection index, title-led rows around 31 points, selected record in the 304-point right margin. Newsreader titles with Source Sans 3 controls. | 224-point page index, marks and notes in a 276-point margin beside the page, zoom and page position visible. | Broad main column of questions, hypotheses and evidence with a 276-point reading-queue margin. |
| **Register** | Narrow 170-point index, compact 27-point catalog rows, selected record in a bottom ledger (190 points at 100% text scale) with table-aligned metadata and citation actions. IBM Plex Sans and Mono. | 196-point rail plus a bottom note dock (166 points at 100% text scale) when a wide window has annotations; split view keeps notes in the split margin. | Two-column question/hypothesis comparison, evidence board and reading queue stacked beneath. |
| **Fieldwork** | Top question/context switcher and wide table with no permanent navigation column; selected record expands into an inline brief. Archivo. | 244-point page index with a question/queue context band above the page and question context kept beside the source. | Question and hypothesis columns above a bounded evidence board grouped by explicit polarity, with reading queue alongside the top row. |

All three presets support System, Light and Dark appearance independently. Narrow windows adapt the active layout instead of changing the stored choice: below a 1040-point reader width the page index includes a Notes tab, split reading keeps notes in the split margin, and library navigation contracts at narrow widths. Layout metrics scale from the shared text scale; captured checks cover 150% for library, Register and Appearance, and unit tests assert enlarged-text reader geometry.

## Settings → Appearance

Open **Appearance** from the settings button in the shell bar or **View → Appearance…**, including while reading. The modal sheet presents two named radio groups:

1. **Layout**: Marginalia, Register and Fieldwork, each with a schematic wireframe preview, description, selected check and focus ring.
2. **Appearance**: System, Light and Dark.

Choices apply immediately without dismissing the sheet or moving focus. Arrow keys move within each radio group. **Done** or Escape closes the sheet and returns focus to the Appearance trigger. View menu theme actions and the sheet agree, and System follows OS appearance changes.

## Local preference and rollback

The active layout is stored as `ui.layout` in the existing `ui_state` table with the exact values `marginalia`, `register` and `fieldwork`. It is loaded beside `ui.theme` and written only on an explicit choice. Missing, unknown or future values fall back to Marginalia without overwriting the stored value. If saving fails, the chosen layout stays active for the session and the sheet reports that it could not be saved.

There is no schema migration, sync field, research-data write or new durable preference. An older build that ignores `ui.layout` leaves the value untouched.

## Appearance roles

`crates/studium-app/src/design.rs` resolves one palette and metric set from `(layout, effective appearance, text scale)`. Roles are shared instead of parsed per row.

| Role | Marginalia light / dark | Register light / dark | Fieldwork light / dark |
| --- | --- | --- | --- |
| Ground | `#F4F2ED` / `#191714` | `#EDF0F3` / `#10161B` | `#F0F1EC` / `#121713` |
| Quiet surface | `#FAF9F5` / `#201E1A` | `#F5F7F9` / `#151C22` | `#F6F7F3` / `#181E1A` |
| Ink | `#1B1A17` / `#ECE7DC` | `#151B20` / `#E7EEF2` | `#171C18` / `#E8EDE7` |
| Supporting ink | `#3D3A34` / `#CFC8BA` | `#39454D` / `#C2CED6` | `#3A453D` / `#C4D0C6` |
| Action fill | `#6F1D2B` / `#8C2433` | `#0B666E` / `#0F6C75` | `#3D5F4B` / `#4F7C61` |
| Lead mark / focus | `#6F1D2B` / `#E39AA3` | `#0B666E` / `#5BC8CE` | `#3D5F4B` / `#9AC2A5` |
| Selected surface | `#EFE4DF` / `#2F2324` | `#D9EAEC` / `#163238` | `#DCE8DD` / `#1D3025` |
| Document desk | `#EAE7E0` / `#13110F` | `#E3E7EA` / `#0A1014` | `#E2E4DA` / `#0D110E` |

Error, warning and success roles remain distinct from accent roles. Graph source/author/topic/external roles use the same palette resolution. Fine rules align rows and columns; essential control boundaries and focus rings use stronger supporting or focus colors.

Annotation colors are **document data, not appearance tokens**. The existing five named swatches and custom hex remain unchanged across layouts and themes, including the default highlight `#FFD400` and underline `#2EA8FF`. PDF page pixels are rendered by PDFium and are never tinted, themed or replaced by desk color.

## Type, spacing and shape

Bundled OFL typefaces ship with the application and are loaded from `crates/studium-app/assets/fonts` with their license notices: Newsreader (Marginalia titles), Source Sans 3 (Marginalia controls), IBM Plex Sans (Register), IBM Plex Mono (monospace fallback), Archivo (Fieldwork) and Source Sans 3 fallback. No fonts are downloaded at runtime. PDF document typography is never overridden.

- Body and controls: 13/18 at 100% text scale; secondary captions and numeric folios 12/16 with tabular figures; selected title 20/24; research question 24/29.
- Row heights adapt to the tallest scaled line plus spacing: Marginalia 31 points, Register 27, Fieldwork 29 at 100%; controls stay at least 28 points tall and utility controls 30 points.
- Spacing uses 2, 4, 8, 12, 16 and 24-point steps.
- Sections are square and flat. Buttons and inputs use modest 3-point corners, menus 5-point corners and dialogs 6-point corners. Drawers/margins use a quiet surface and single rule rather than stacked cards.

CJK, Arabic, combining marks and long German strings rely on system fallback and wrapping; `lib-adversarial` is the visual fixture for this case.

## Motion and interaction

No animation was added to keyboard actions, reading, scroll, zoom, text selection, marking, search, layout switching or theme switching. Those paths update instantly without racing the input. The overhaul adds no traveling transitions, delayed hit targets or idle repaint schedules, so reduced-motion users lose no authored travel or fades.

Focus is visible, modal sheets contain focus, Escape dismisses, and the Appearance trigger regains focus. Existing selection, fit mode, zoom, split reading, drafts and workspace history are preserved across switches. Reader selection survives toolbar and overflow-menu interaction so Highlight/Underline actions can be chosen without losing the passage.

## Implementation ownership

- `src/design.rs`: `LayoutPreset`, palette roles, typography and metrics resolved once; pure, no Rune widgets or persistence.
- `src/controls.rs`: shared native action, icon, input, heading and empty-state builders with stable roles, labels and states.
- `src/settings.rs`: Appearance sheet presentation and choices; never opens a database.
- `src/main.rs`: owns active preset, theme override, sheet overlay, focus return and persistence through existing UI state.
- `src/library.rs`, `src/library_view.rs`, `src/reader.rs`, `src/workspace.rs`, `src/details.rs`, `src/notes.rs`, `src/ebook.rs`: choose placement before building the one active tree, using the shared controls and existing commands.
- `src/pdf_tools.rs`: owns the PDF Tools workspace in all three placements and narrow windows: pure plan/validation plus staged background export workers, native tool index/strip, workbench, export margin/ledger, overwrite dialog and secure password fields. It never writes the database and keeps document and library identity outside its state. See [docs/pdf-tools.md](docs/pdf-tools.md).

## Verification and limits

Verification follows [docs/visual-parity-fixtures.md](docs/visual-parity-fixtures.md): native headless tree/rect tests, deterministic before/after captures with intentional differences recorded in a manifest, matched software-rendered performance probes, and the full parity gate. Native captures and the side-by-side real-paper recording exercise the desktop shell under Linux X11/Xvfb; they do not establish hardware frame pacing, Windows/macOS execution, compositor behavior or screen-reader bridge delivery. Real-paper captures use public arXiv papers with recorded attribution and remain private review artifacts unless explicitly cleared for publication.
