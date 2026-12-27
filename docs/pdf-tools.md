# PDF Tools

PDF Tools is a native Studium workspace for everyday PDF paperwork: split, merge, compress, extract/delete/reorder pages, watermark, place a visual signature, turn images into a PDF, and protect a copy with a password. Every operation is a local, non-destructive copy: originals, library records, attachments, annotations and open documents stay where they are.

Open it from the **PDF Tools** tab in the tab strip or **Tools → PDF Tools**. The section is a full native Rune view owned by `crates/studium-app/src/pdf_tools.rs`, built on the shared controls and layout presets; it adds no web view, schema, HTTP API or CLI surface.

## Operations

| Tool | What it writes | Notes |
| --- | --- | --- |
| Pages | One copy with selected pages extracted, deleted, or reordered | Extract keeps the chosen pages in document order. Delete refuses to remove every page. Reorder starts from the original order and moves pages up/down; an unchanged order is not exported. |
| Split | One copy per page, or one per explicit range (`1-3, 5, 8-10`) | Outputs are named `<base>-page-N.pdf` or `<base>-pages-A-B.pdf`. Overlapping ranges are allowed with a warning; duplicate output names are rejected. |
| Merge | One copy combining PDFs in the listed order | Reorder, move or remove sources before exporting. Merge copies pages only; the first source keeps its catalog, while form fields, XFA behaviour, attachments and named destinations from additional sources after the first stay behind and are reported as warnings. |
| Compress | One copy, only when it is smaller than the input | Lossless mode prunes unreachable objects and recompresses streams with object/xref streams. Optional image reduction downsamples the longest edge (1600/2200/3200 px) and re-encodes images as JPEG (70/82/92), which is lossy. If the candidate is not smaller, nothing is written and the result explains why. |
| Watermark | One copy with text stamped on all or selected pages | Default is `DRAFT`, 52 pt, 14% opacity, 45°, soft grey. Sizes 36/52/80 pt, opacity 10/14/24%, angles 45/0/-45°. Uses the WinAnsi core font so Latin text, digits and common punctuation are supported; characters outside WinAnsi are rejected with a clear validation message. |
| Signature | One copy with a visual mark at an anchor | Image mode accepts PNG, JPEG, WebP or GIF (EXIF orientation applied, optional near-white background removal). Draw mode captures pointer strokes, trims them and stores vector ink in black or blue. Nine anchors and 20/28/42% width chips. Signatures are visual marks, not cryptographic signatures and not a claim of identity or document integrity. |
| Images to PDF | One new PDF, one image per page | Original size at 72/150/300 DPI, or A4/Letter with 0/24/48 pt margins. Landscape images receive a landscape sheet; portrait images keep portrait. Transparent images keep a soft mask; unmodified JPEGs are passed through without re-encoding. |
| Password | One encrypted copy | AES-256 (PDF 2.0, default) or AES-128 (PDF 1.7). One password sets both user and owner roles; after opening, printing and editing are permitted. The password is used only for this export, never logged, stored or included in filenames, errors or change fingerprints; secure inputs mask it, and it is cleared from UI state after a successful export. It cannot be recovered. |

## Non-destructive contract

- **Inputs are never written.** Every operation reads a source PDF (or images) and produces new bytes in memory. Export staging writes and syncs temporary files in the destination folder, checks that outputs do not collide with any input path, then commits by rename with replaced outputs kept as recoverable backups until the whole batch succeeds. A failure or cancellation rolls back every committed file in the batch (removing new files and restoring replaced ones) and removes staged temporary files, so the exported batch is all-or-nothing.
- **Existing outputs ask first.** If any planned output path already exists, export stops and opens a native modal listing the files. Cancel (the autofocused default), Escape and backdrop dismissal keep every existing file; only **Replace and export** writes over them. Source PDFs are still refused even after confirmation.
- **Encrypted or signed inputs are not edited.** Document inspection blocks writes to encrypted and digitally signed PDFs instead of decrypting, stripping protection or invalidating a signature. Encrypted copies made by PDF Tools can be inspected for metadata but are not accepted as write inputs.
- **Library records are untouched.** The source chooser lists existing PDF attachments from the current library and can also open any local PDF. Picking a library item reads its file path only; exporting never imports, creates, moves or mutates library items, attachments or annotations.
- **No surprise state.** PDF Tools keeps no durable preferences, does not write the database, and clears transient workspace state (sources, pending jobs, chosen output folder, password fields, results, notices and selections) when closed. Running jobs cancel on close; a cancelled export rolls back its batch, writes nothing and shows a notice.

## Preservation and fidelity limits

- Page surgery, merge, split, watermark and signature copy pages. Complex PDF features tied to the original document — form fields on removed pages, XFA behaviour, embedded attachments and named destinations — may not carry over; merging preserves the first source's catalog while features from additional sources after the first are left behind. The export plan surfaces warnings from inspection before exporting.
- Compression in lossless mode keeps page content and geometry; image reduction is deliberately lossy and reports how many images were re-encoded.
- Signatures are painted into page content and resources as visual overlays; they do not create a digital signature dictionary and do not lock the document.
- Password protection applies encryption only. It does not add usage restrictions or a separate owner password, and losing the password means losing access to the copy.
- Writes are verified where the library can reopen the output (for example encrypted copies are reopened with the password before any file is written).

## Interface and layouts

The same eight-tool workspace adapts to the active Rune layout preset and window width:

- **Marginalia**: vertical tool index on the left, source bar, page rail and workbench in the centre, export margin on the right.
- **Register**: compact vertical index, workbench with an inline options column, and a bottom export ledger placing plan, destination and action side by side.
- **Fieldwork**: a top title band, horizontal tool strip, workbench and right export margin.
- **Narrow windows (< 1080 pt)**: one vertical scroll with header band, horizontal tool strip, source bar, page rail, plan banner, result, preview, options and export panel.

Only the active preset mounts. Controls carry semantic roles (tabs, radio groups, checkboxes, dialogs, alerts, status), visible focus rings and disabled states while a job runs. External PDF, image, signature and destination-folder choices use Rune's native OS file dialogs. The library picker, overwrite modal and result actions all return focus predictably; password inputs use secure text fields so values never appear in rendered text or accessibility names. New PDF Tools strings are extracted into the English source catalog and fall back to English in the German locale until translations are added.

## Output paths and names

- Default folder: the active source PDF's folder (or the first merge/image input's folder); otherwise `~/Downloads` when present, then the home folder. A folder chosen with **Change…** applies to the open PDF Tools workspace and is remembered until PDF Tools closes.
- Default names: `<stem>-extract.pdf`, `<stem>-removed.pdf`, `<stem>-reordered.pdf`, `<stem>-split.pdf`, `<stem>-merged.pdf`, `<stem>-compressed.pdf`, `<stem>-watermarked.pdf`, `<stem>-signed.pdf`, `<first>-images.pdf` (or `<first>.pdf` for one image), `<stem>-protected.pdf`.
- Names are sanitized for cross-platform safety: separators, control characters and Windows-forbidden characters become `-`; trailing dots/spaces are trimmed; Windows reserved device names are prefixed with `_`; the `.pdf` extension is enforced; long names are capped by UTF-8 byte length (at most 110 bytes for the stem plus the extension), and staging/backup temporary files use bounded names independent of the output name.
- The plan always shows the full destination preview, warnings, what will be kept/removed/placed, and any blocking validation before the export button is enabled.

## Implementation and verification

- **Engine seam**: `crates/studium-pdf/src/tools/` (`mod.rs`, `stamps.rs`, `images.rs`, `compress.rs`) owns inspection, page surgery, split/merge, watermark and signature stamping, image conversion, compression and password protection. It uses the existing `lopdf` dependency for structure writes, PDFium for rendering/preview, and existing lockfile crates (`flate2`, `image`, `getrandom`) for compression, image decoding/encoding and OS entropy. No new native library is bundled. The app enables Rune's `native-file-dialog` feature so picker requests reach the OS (Linux uses the XDG desktop portal over D-Bus, Windows uses Win32 `IFileDialog`, macOS uses AppKit/rfd); enabling it adds the `rfd` crate to `Cargo.lock`.
- **App seam**: `crates/studium-app/src/pdf_tools.rs` owns the native UI, pure export planner/fingerprint, background workers (`Latest` slots), cancellation and staged output writing. `pdf_tools/tests.rs` holds the app tests. Shared integration points are the tab strip, Tools menu, reader parking, Escape/dismiss order, Cmd/Ctrl+W handling and icon vocabulary.
- **Tests**: `crates/studium-pdf/tests/tools.rs` verifies the library operations including PDFium-rendered comparisons for stamp/watermark placement, watermark glyph orientation and source graphics-state isolation, signature detection, OpenAction filtering across page removal, bounded partial merges and previews. `crates/studium-app/src/pdf_tools/tests.rs` covers all eight exports on real fixture PDFs/images, page order and selected-page behavior, overwrite/cancel/confirm flows, batch rollback on cancellation or error, UTF-8 byte-bounded long output names, duplicate image rows, source protection, password encryption/no-leak/clearing, close-state clearing and Close Tab, library identity preservation, planner validation, all three layouts in light/dark, narrow and 150% text, tool option keys, signature pad dragging and secure password typing. Native screenshots live under the private `renders/STUD-13/` handoff.
- **Limits**: automated UI and screenshot runs execute on Linux X11/Xvfb with SwiftShader; headless runs script picker answers, so native dialogs were verified separately in a real X11 window with the XDG desktop portal. On a Linux desktop without an XDG desktop portal, native picker requests report an unavailable picker error. Windows and macOS runtime behavior is not exercised by this environment; Windows path rules are enforced and tested at the naming layer.
