# Studium

Studium is a native, local-first research workspace for collecting, reading, annotating, and citing papers. It combines a PDF and EPUB reader, research workspaces, a citation graph, and PDF Tools in one desktop app. The desktop app, the `studium` CLI, and a loopback HTTP API share one Rust engine.

Linux x86_64 has published packages, Windows x64 builds come from CI on `main`, and macOS is not supported. The library is a local SQLite database, and every feature works offline except the optional network features listed under [Local data and network](#local-data-and-network).

![Studium library in the Marginalia layout with a collection index, synthetic paper rows, and the selected record in the right margin](docs/assets/library-marginalia.png)

## What you can do

- **Collect and read.** Import PDFs, folders, EPUBs, webpages, and bibliographic files, or look up a DOI, PMID, arXiv ID, ISBN, or URL. Read PDFs with search, zoom, rotation, encrypted files, split panes, tabs, and session restore. Read EPUBs and webpage snapshots with typography controls. Annotate with highlights, underlines, text notes, ink, image regions, comments, and custom colors. Read aloud works where a platform speech engine exists.
- **Research and cite.** Organize with nested collections, tags, saved searches, feeds, duplicate merge, trash, and undo. Track questions, hypotheses, reading queues, and evidence boards in workspaces. Explore a local citation graph, use optional OpenAlex discovery, and copy APA, MLA, Chicago, or IEEE citations and bibliographies.
- **Work with PDFs.** Use [PDF Tools](#pdf-tools) to split, merge, compress, extract, delete, or reorder pages, add a watermark or visual signature, turn images into a PDF, or make a password-protected copy without changing the original.

## Install

### Install on Linux

The only published release is [v1.0.0](https://github.com/definitelynotguru/studium/releases/tag/v1.0.0) for Linux x86_64. It predates the native layouts and PDF Tools on `main`. Its desktop binary requires glibc 2.43 or newer, and its CLI requires glibc 2.38. On older distributions such as Ubuntu 24.04, the desktop app does not start. Build `main` from source instead.

Install the `.deb` on Debian, Ubuntu, or a derivative that meets the glibc requirement:

```sh
base=https://github.com/definitelynotguru/studium/releases/download/v1.0.0
curl -LO "$base/studium_1.0.0_amd64.deb"
sudo apt install ./studium_1.0.0_amd64.deb
```

Or run the AppImage on another x86_64 distribution. A bare launch opens the app, and arguments run the CLI:

```sh
base=https://github.com/definitelynotguru/studium/releases/download/v1.0.0
curl -LO "$base/Studium-1.0.0-x86_64.AppImage"
chmod +x Studium-1.0.0-x86_64.AppImage
./Studium-1.0.0-x86_64.AppImage
./Studium-1.0.0-x86_64.AppImage --version
```

Both packages bundle PDFium and include the app and CLI. `SHA256SUMS.txt` lists their checksums.

### Install on Windows x64

Windows has no published release asset. Each push to `main` builds an unsigned `Studium-Setup.exe` in the [`ci` workflow](https://github.com/definitelynotguru/studium/actions/workflows/ci.yml). The installer contains the code from the run that built it.

1. Open the [`ci` workflow runs](https://github.com/definitelynotguru/studium/actions/workflows/ci.yml), select the latest successful run on `main`, and download the `Studium-Setup.exe` artifact. GitHub requires sign-in for artifacts. The download is the installer itself, not a zip file.
2. Run `Studium-Setup.exe`. Because it is unsigned, SmartScreen may show "Windows protected your PC". If it does, choose **More info**, then **Run anyway**.
3. Finish the wizard and start Studium from the Start menu. The installer adds the app, CLI, PDFium, and license notices to `%LOCALAPPDATA%\Programs\Studium` for the current user without administrator rights. Run the CLI with `"%LOCALAPPDATA%\Programs\Studium\studium.exe" --help`. Uninstall from **Settings > Apps** or the Start menu.

The installer supports Windows x64 only.

### Build from source

To build the desktop app and CLI on Linux x86_64, install Rust 1.100 or newer, a C linker, `git`, `curl`, `tar`, and these Debian or Ubuntu build libraries:

```sh
sudo apt install pkg-config libasound2-dev libfontconfig1-dev \
  libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libx11-dev \
  libxcursor-dev libxi-dev libxrandr-dev libxfixes-dev libxrender-dev
```

Then fetch PDFium, build both binaries, and start the app:

```sh
git clone https://github.com/definitelynotguru/studium.git
cd studium
scripts/fetch-pdfium.sh
export STUDIUM_PDFIUM_LIBRARY="$PWD/vendor/pdfium/linux-x64/lib/libpdfium.so"
cargo build --release --locked -p studium-app -p studium-cli
./target/release/studium-app
```

The build writes `target/release/studium-app` and `target/release/studium`. `bash scripts/build-packages.sh` packages the release build into `dist/`. Windows source builds use `scripts/fetch-pdfium-windows.sh`, MSVC, and Inno Setup 6. See the [`ci` workflow](.github/workflows/ci.yml). macOS is not supported.

## Try your first workflow

1. Start Studium from your application menu or with `studium-app`.
2. Click **Add**, paste a DOI, PMID, arXiv ID, ISBN, or URL, and click **Look up**. To add local files, choose **Import PDFs** or drop PDF files onto the library.
3. Select an item and click **Read** or press Enter. Use the reader toolbar to highlight, underline, add a text note, draw ink, select an image region, or erase marks.
4. Use the gear button or **View → Appearance…** to switch layouts.
5. Open **PDF Tools** in the tab strip or **Tools → PDF Tools** for split, merge, compression, signatures, and passwords.
6. Pick APA, MLA, Chicago, or IEEE in the **Edit** menu, then use **Copy Citation** or **Copy Bibliography**. Export from the **…** menu with **Export library**.

![Studium PDF reader in the Fieldwork layout with a research question band, highlight annotations, and a reading queue](docs/assets/reader-fieldwork.png)

The CLI shares the library database with the app. Pass `--db` to use a separate database:

```sh
studium --db research.db import paper.pdf
studium --db research.db search "memory safety"
studium --db research.db cite --style apa <item-id>
studium --db research.db export --format bibtex -o library.bib
```

Replace `<item-id>` with the ID printed by `search`. Run `studium --help` for all commands. `studium item lookup <identifier>` adds an item from a DOI, PMID, arXiv ID, or ISBN over the network.

## Layouts and appearance

Open **Appearance** from the gear button in the app bar or **View → Appearance…**. The three layouts place the same library, reader, and workspace differently:

- **Marginalia** (default): collection index, title-led rows, a right-hand record margin, and notes beside the page.
- **Register**: compact catalog rows, a record ledger below the table, and a reader note dock.
- **Fieldwork**: research question and reading queue first, an inline record brief, and evidence beside its source.

The choice is stored locally as `ui.layout` and is independent of the System, Light, and Dark theme. Switching keeps the selection, open documents, drafts, and split reading state. Bundled OFL fonts ship with the app, and the app does not download fonts at runtime. See [DESIGN.md](DESIGN.md).

![Appearance sheet with Marginalia, Register, and Fieldwork cards and System, Light, and Dark choices](docs/assets/appearance.png)

## PDF Tools

Open **PDF Tools** in the tab strip or **Tools → PDF Tools**. It has eight local tools: pages (extract, delete, reorder), split, merge, compress, watermark, signature, images to PDF, and password protection. Every tool writes a new copy and leaves the source file, library record, attachments, and annotations unchanged. PDF Tools asks for confirmation before it replaces an existing output file.

Signatures are visual marks, not cryptographic signatures. Password protection creates an AES-256 or AES-128 copy that keeps printing and editing allowed and never stores or recovers the password. PDF Tools refuses encrypted or digitally signed PDFs as sources, merge keeps the first PDF's catalog, and watermark text covers WinAnsi characters only. It is desktop-only, and the CLI has only `studium pdf rotate`. On Linux, file pickers need the XDG desktop portal. PDF Tools labels are English-only for now. See [docs/pdf-tools.md](docs/pdf-tools.md).

![PDF Tools Pages workspace with page 2 selected, a preview, and an extracted one-page copy result](docs/assets/pdf-tools-extract.png)

## Import and export

In the app, **File → Import Folder…** imports PDFs from a folder, and **File → Import from Clipboard** accepts BibTeX, RIS, CSL JSON, MODS XML, and CSV text. Import EPUBs with the CLI. The app then opens them in its EPUB reader.

The CLI imports files and folders in PDF, EPUB, HTML, BibTeX, RIS, CSL JSON, MODS XML, and CSV formats:

```sh
studium import paper.pdf
studium import book.epub
studium import references.bib
```

`studium migrate path/to/legacy.sqlite` migrates a legacy reference-application database with items, creators, fields, tags, notes, collections, in-place file attachments, and annotations. Group libraries, saved searches, and feed subscriptions are not migrated yet.

Export the library or the current selection to BibTeX, CSL JSON, or RIS from the **…** menu with **Export library**, or with `studium export` and `--collection`. `studium feed export-opml` exports feed subscriptions as OPML.

## Local data and network

The library is a local SQLite database at `~/.local/share/studium/studium.db` on Linux and `%LOCALAPPDATA%\studium\studium.db` on Windows. Imported PDFs and EPUBs stay at the paths you choose, and synced files live in `synced-files` beside the database. No account is required, and the app has no telemetry.

Network access happens only when you use these features:

- Identifier lookup, URL import, OpenAlex enrichment, and discovery contact OpenAlex, OpenLibrary, or the URL you enter.
- Feed refresh downloads the RSS or Atom feeds you subscribe to.
- Sync contacts the server URL you configure.
- Plugins run local external processes with your user permissions and no extra sandbox. See [docs/plugins.md](docs/plugins.md).

Reading, annotations, search, workspaces, citations, and PDF Tools work offline. The local HTTP API (`studium serve`) binds to `127.0.0.1:8642` by default and has no authentication or TLS. Keep it on loopback. See [docs/local-api.md](docs/local-api.md).

## Supported platforms and limits

- **Linux x86_64**: developed and tested here. CI runs the workspace tests and parity harness, and releases publish `.deb` and AppImage packages.
- **Windows x64**: CI builds, installs, and smoke-tests the app, CLI, and installer on every push to `main`. No Windows release is published yet, and ARM64 is not built.
- **macOS**: not supported. There is no macOS PDFium bootstrap or CI job.

Known gaps:

- Group libraries and shared collections are not implemented.
- Sync requires a reference-protocol server.

## Build and test

Studium is a Rust workspace on the Rune toolkit. Rune is pinned to an exact revision because it is pre-release, and `vendor/pdfium` is not committed.

After the [source build setup](#build-from-source), run the workspace tests and parity harness:

```sh
export STUDIUM_PDFIUM_LIBRARY="$PWD/vendor/pdfium/linux-x64/lib/libpdfium.so"
cargo test --workspace
bash scripts/parity-check.sh
```

`scripts/gate.sh` runs `cargo fmt --all`, the workspace tests, the parity harness, a whitespace check, and the forbidden-name scan. CI runs formatting checks, workspace tests, and the parity harness on Linux. It also builds, installs, and smoke-tests the Windows app, CLI, and installer. A `v*` tag runs the release workflow, which publishes the Linux packages with notes from `docs/releases/v<version>.md`.

## Documentation

- [Design language and native layouts](DESIGN.md)
- [PDF Tools](docs/pdf-tools.md)
- [Architecture](docs/architecture.md)
- [Local API](docs/local-api.md)
- [Plugin protocol](docs/plugins.md)
- [Benchmarks](docs/benchmarks.md)
- [Parity inventory](docs/parity-inventory.md) and [Rune gap log](docs/rune-gap-log.md)
- [Technology decisions](docs/technology-decisions.md), [Rust rewrite principles](docs/rust-rewrite-principles.md), and [Glossary](GLOSSARY.md)
- [Release notes for v1.0.0](docs/releases/v1.0.0.md)

## License

Studium is licensed under [AGPL-3.0-or-later](LICENSE). Bundled PDFium and fonts keep their own licenses. PDFium's license ships with the packages, and the font notices are in [`crates/studium-app/assets/fonts`](crates/studium-app/assets/fonts).
