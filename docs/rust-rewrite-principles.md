# Rust rewrite principles for Studium

This document distills first-party retrospectives from successful Rust rewrites and turns them into operating rules for Studium. It is intentionally product-neutral: the legacy reference application is called **the reference implementation** throughout.

## Sources studied

- Zed: [We Have to Start Over](https://zed.dev/blog/we-have-to-start-over), [Leveraging Rust and the GPU to render user interfaces at 120 FPS](https://zed.dev/blog/videogame), and [Introducing Zed](https://zed.dev/blog/beta)
- Discord: [Why Discord is switching from Go to Rust](https://discord.com/blog/why-discord-is-switching-from-go-to-rust)
- Figma: [Rust in production at Figma](https://www.figma.com/blog/rust-in-production-at-figma/) and [Supporting faster file load times with memory optimizations in Rust](https://www.figma.com/blog/supporting-faster-file-load-times-with-memory-optimizations-in-rust/)
- Dropbox: [Rewriting the heart of our sync engine](https://dropbox.tech/infrastructure/rewriting-the-heart-of-our-sync-engine) and [Testing sync at Dropbox](https://dropbox.tech/infrastructure/-testing-our-new-sync-engine)
- Mozilla: [Porting a cross-platform GUI application to Rust](https://hacks.mozilla.org/2024/04/porting-a-cross-platform-gui-application-to-rust/)
- fish: [Fish 4.0: The Fish Of Theseus](https://fishshell.com/blog/rustport/)
- 1Password: [1Password 8: The Story So Far](https://1password.com/blog/1password-8-the-story-so-far) and [Typeshare for Rust](https://1password.com/blog/typeshare-for-rust)
- Cloudflare: [How we built Pingora](https://blog.cloudflare.com/how-we-built-pingora-the-proxy-that-connects-cloudflare-to-the-internet/)
- WSP: [We rebuilt WSP from Electron to GPUI in three days](https://usewsp.com/blog/gpui-port)
- Ray: [Ray is getting rusty](https://spatie.be/blog/ray-is-getting-rusty)
- Cap: [GPUI vs Tauri: why we rebuilt Cap's desktop app](https://cap.so/blog/rebuilding-cap-in-gpui)

## Principles

### 1. Start from user-visible outcomes, not Rust advocacy

Every successful rewrite named a concrete product failure first. Discord needed to remove tail-latency spikes in a hot-path service. Figma needed predictable document synchronization. Zed needed a UI that could reliably hit frame deadlines. Cloudflare needed connection reuse and programmability that its process model prevented.

**Studium rule:** every milestone states a user-visible outcome and a measurement. Examples: opening a 10,000-item library remains responsive, scrolling a PDF does not block metadata editing, quick search returns useful results as the user types, and the UI visually matches the reference implementation.

### 2. Rewrite only foundational problems; do not romanticize the rewrite

Dropbox explicitly warns that a rewrite is often a terrible idea. It proceeded because the old data model made valid and invalid states indistinguishable, and incremental fixes could not change the system's foundational nouns. Cloudflare similarly chose a clean slate only after repeatedly evaluating less invasive options.

**Studium rule:** we may re-architect the domain model, persistence, rendering, and concurrency, but only where the reference architecture is structurally limiting. We do not invent a new object model because it looks nicer. Each departure must solve a named problem.

### 3. Inventory behavior before writing the replacement

Ray began by mapping every feature and behavior in the prior codebase, then manually validating that inventory. WSP learned that "build Settings" was insufficient and eventually wrote thousands of checks covering empty states, keyboard behavior, long text, and visual details.

**Studium rule:** maintain a behavior inventory before implementing a screen or subsystem. Each entry records the trigger, visible result, empty state, keyboard path, error state, persistence effect, and relevant screenshot or fixture. A feature is not done because it exists; it is done when its inventory entries pass.

### 4. Keep the old and new systems comparable for as long as possible

fish ported component by component so the program always worked and its end-to-end tests continued to run. WSP ran both applications side by side and treated the old UI as the visual oracle. Cap shipped its new UI first as an opt-in preview, then filled gaps until replacement.

**Studium rule:** the reference implementation remains the behavioral oracle during development. Studium must support repeatable side-by-side comparison at the same window size, theme, data set, and interaction state. Until parity is reached, improvements are additive rather than excuses for missing behavior.

### 5. Build a parity harness before polishing

WSP's first screenshot tests missed whole-window character because they compared isolated components or allowed too much difference. Ray built a harness that drove both applications through the same scenarios and compared screenshots, logs, files on disk, and visible text. Both teams discovered that pixel tests alone were insufficient: hit-testing, scrolling capture, and interaction feel needed behavioral checks too.

**Studium rule:** create a parity harness early. It must compare:

- whole-window screenshots at fixed sizes and themes
- element text and accessibility roles
- keyboard shortcuts and focus movement
- context menus and command enablement
- database effects and exported files
- scroll, zoom, selection, and drag behavior
- empty, loading, error, overflow, and selection states

Pixel thresholds are a triage tool, not a definition of correctness.

### 6. Preserve behavior first, then clean the architecture

fish initially kept the old component structure so before-and-after behavior could be compared and mistranslations isolated. That did not mean preserving accidental complexity forever; it meant sequencing correctness before redesign.

**Studium rule:** first encode the observable domain in typed Rust models and behaviors. Once a subsystem passes parity checks, simplify accidental implementation structure. Do not mix a behavior port and a speculative redesign in the same unverifiable step.

### 7. Put one typed Rust core behind every surface

1Password consolidated non-UI behavior into a shared Rust core so search results, editing, recovery, cryptography, and server communication behaved consistently across platforms. It stopped just short of the user interface. Typeshare then kept cross-language schemas synchronized where FFI existed.

**Studium rule:** the UI, CLI, local API, importers, exporters, citation engine, graph engine, and future sync client all call the same core modules. UI-only rendering stays in the shell. If a behavior matters, it is testable without opening a window.

### 8. Design away invalid states

Dropbox's central architectural principle was to prevent invalid states rather than handle them everywhere. It used stable identifiers and a stricter data model so tests could assert meaningful invariants. Rust's type system is useful only if the domain is shaped to exploit it.

**Studium rule:** key entities by stable IDs, never by display strings or mutable paths. Model mutually exclusive states as enums. Parse external data at boundaries. Do not let partially valid imports, orphaned annotations, impossible attachment states, or ambiguous creator roles become representable inside the core.

### 9. Persist observations and truth, not ephemeral work items

Dropbox replaced persisted outstanding-work state with observations of local, remote, and synced trees. That made convergence the invariant and behavior derivable. The same lesson applies to imports, indexing, annotation extraction, citation lookup, and file watching.

**Studium rule:** durable tables represent entities, observations, content hashes, and relationships. Derived work such as indexing or metadata refresh is reproducible from those facts. A crash leaves behind recoverable truth rather than a mysterious half-finished operation.

### 10. Make concurrency deterministic at the core

Dropbox concentrated logic on a single control thread and offloaded I/O and CPU-heavy work to bounded workers. This let tests serialize asynchronous execution and eliminated classes of flaky scheduling. Figma isolated performance-sensitive work and simplified ownership to reduce borrow-checker and runtime complexity.

**Studium rule:** one logical command coordinator owns state transitions. SQLite access, PDF rendering, indexing, network metadata lookups, and file I/O run in explicit bounded workers with cancellation and backpressure. Tests can run the same state machine synchronously. No hidden thread pools inside domain modules.

### 11. Deterministic randomized testing beats heroic manual foresight

Dropbox generated a random seed, used it for all decisions, printed it on failure, and ran tens of millions of randomized tests. The critical property was reproducibility. This is especially relevant where imports, malformed metadata, file-system races, annotations, and graph edges combine explosively.

**Studium rule:** property-test import/export round trips, migration sequences, citation formatting inputs, annotation coordinate transforms, search index updates, and graph construction. Every randomized failure prints a seed and a minimal reproducer.

### 12. Do not trust a crate because it exists

Figma hit subtle correctness issues in early Rust compression libraries and chose a battle-tested C library instead. The lesson is not to avoid dependencies; it is to classify dependencies by correctness risk and validate them at system boundaries.

**Studium rule:** use mature, testable dependencies: SQLite through `rusqlite`, PDFium through maintained bindings, Hayagriva for bibliography formatting, and Tantivy only where it beats SQLite FTS5. Validate lossless behavior with corpus fixtures. Anything that can corrupt user research data is held to a higher bar than rendering convenience.

### 13. Rust does not automatically make memory small

WSP's early Rust port grew from 81 MiB to hundreds of MiB because the same records were duplicated across views, full-size images were kept when thumbnails were enough, allocations were never returned, and prepared text lived forever. Figma reduced memory by choosing flat sorted vectors after measuring real file shapes.

**Studium rule:** budget memory per subsystem and measure with realistic libraries. Share records behind immutable snapshots or IDs. Cache rendered PDF pages by content hash, page, scale, and rotation with eviction. Load full text lazily. Never keep unbounded editor, image, or graph state just because rebuilding is inconvenient.

### 14. Treat frame time as a hard budget

Zed framed the problem as 8.33 ms per frame on a 120 Hz display and owned the rendering pipeline because DOM relayout and garbage collection were outside its control. It also narrowed scope: instead of arbitrary GPU graphics, it implemented the primitives the product actually needed.

**Studium rule:** define frame budgets for library scrolling, PDF panning and zooming, annotation dragging, graph manipulation, and typing. Use asynchronous page rendering, incremental layout, virtualization, and cancellation. Optimize the primitives Studium needs rather than building a generic rendering engine inside the app.

### 15. Measure where invalidation actually goes

WSP found a tiny changing number redrew the surrounding page tens of thousands of times while only a small fraction of frames reached the screen. The fix was locality: isolate moving regions and stop hidden animations.

**Studium rule:** instrumentation must show invalidation causes, not just FPS. Animated or live UI must update small regions. Hidden PDF pages, background graphs, inactive tabs, and offscreen virtual rows must not request redraws.

### 16. Native feel is product behavior, not toolkit purity

Mozilla chose a minimal declarative GUI model with platform-specific implementations because native feel and accessibility mattered, and deliberately avoided creating a general GUI framework. 1Password used one Rust core but platform-appropriate frontends. Cap abandoned webviews because inconsistent browser engines produced platform-specific defects they could not control.

**Studium rule:** use Rune for one consistent GPU-rendered shell, but respect platform conventions for shortcuts, menus, window behavior, accessibility, IME, clipboard, drag-and-drop, and file pickers. The core must not encode platform assumptions.

### 17. Use bleeding-edge technology with explicit containment

Discord knowingly adopted nightly async Rust because the advantage justified the risk and the bet was temporary. Rune is pre-release, so the same logic applies here.

**Studium rule:** pin the exact Rune revision and all required patch revisions. Keep Rune usage behind app-level view modules rather than leaking framework types into the domain core. Maintain a gap log with repro, impact, workaround, and upstream issue link. A missing Rune capability is a tracked dependency risk, not an untracked surprise.

### 18. Own the narrow layer where control differentiates the product

Zed built GPUI because control over rendering was core to its vision. Cloudflare built its own HTTP implementation because permissive nonstandard behavior was essential. Figma did not rewrite everything in Rust when the ecosystem was immature; it isolated the performance-sensitive component.

**Studium rule:** own the domain model, interaction coordinator, PDF caching policy, graph model, and parity harness because they define the product. Do not build a database, PDF engine, citation processor, search library, or UI toolkit from scratch unless the existing layer measurably fails a core requirement.

### 19. Progressive rollout is part of correctness

Figma rolled out progressively and watched real performance metrics. Cap shipped an opt-in preview before replacing its existing interface. This matters even for a local-first app: data migrations and importer behavior can be more dangerous than UI regressions.

**Studium rule:** major subsystems land behind explicit capability flags until they pass fixtures and interaction checks. Migration code is transactional, backs up before mutation, validates counts and invariants, and can be rehearsed on copied user data.

### 20. The bottleneck is verification, not code generation

WSP found that writing another screen stopped being the slow part; opening it, trying awkward cases, and finding what tests missed became the bottleneck. Ray reached parity through repeated loops: choose a failing check, understand expected behavior, write a scenario, make the smallest fix, run every check, and commit.

**Studium rule:** every implementation round ends with executable evidence. Prefer one small behavior fix plus its parity check over broad unverified surface area. Review output is fed back into checklists, fixtures, and lint or schema structure so the same mistake is not rediscovered manually.

## Application plan for Studium

### Milestone 0: oracle and parity inventory

- Build a feature and behavior inventory from the reference implementation.
- Collect representative PDFs, metadata files, notes, annotations, collections, tags, feeds, duplicate items, and malformed input fixtures.
- Define visual comparison scenarios and deterministic local test data.

### Milestone 1: domain core and storage

- Implement typed entities for libraries, items, creators, collections, tags, notes, attachments, annotations, relations, saved searches, feeds, and workspace objects.
- Implement SQLite storage with explicit migrations, stable IDs, foreign keys, content hashes, and invariant checks.
- Expose a small command/query interface shared by all surfaces.

### Milestone 2: programmable core

- Implement the CLI shape: `studium import`, `studium search`, `studium cite`, `studium export`, and `studium graph`.
- Implement import/export round-trip fixtures before broad format coverage.
- Integrate Hayagriva behind a citation seam rather than exposing its types throughout the app.

### Milestone 3: search and indexing

- Start with SQLite FTS5 for library metadata and extracted text because it shares storage and transactions with the source of truth.
- Evaluate Tantivy only if measured ranking, large-scale indexing, or incremental-update behavior requires it.
- Index asynchronously with explicit progress, cancellation, and rebuild invariants.

### Milestone 4: native PDF reading

- Use PDFium bindings behind a narrow PDF engine seam.
- Implement asynchronous page rendering, tile/page caching, zoom-level invalidation, text extraction, selection overlays, and annotations.
- Test coordinate transforms and cache correctness with deterministic PDF fixtures.

### Milestone 5: Rune shell and visual parity

- Build the shell as a thin Rune surface over core commands and queries.
- Implement library pane, item list, metadata pane, tag selector, collections, tabs, reader, notes, preferences, import/export dialogs, and menus as parity-checked units.
- Compare whole windows, interactions, keyboard flows, and exported artifacts, not isolated screenshots only.

### Milestone 6: knowledge graph and discovery

- Store first-class relationship edges with provenance, confidence, direction, and timestamps.
- Distinguish local evidence, user-created relationships, imported references, and externally fetched citation data.
- Integrate OpenAlex as an optional online enrichment provider with caching, rate limiting, and offline degradation.
- Make graph construction incremental rather than recomputing the world per selection.

### Milestone 7: research workspaces

- Model research questions, hypotheses, reading queues, evidence links, notes, tasks, and progress as typed domain objects, not sidebar metadata.
- Treat workspaces as projections over the same library rather than a separate silo.

### Milestone 8: sync and extensibility

- Add sync only after local invariants are strong. Sync magnifies bad models.
- Expose a documented local API and stable plugin-facing commands after the core interface has real callers.

## Definition of done for the rewrite

A subsystem is done when all of these are true:

1. Its behavior inventory entries pass.
2. Core behavior runs headlessly without the UI.
3. Crash recovery and cancellation leave valid persistent state.
4. Realistic-data performance and memory are measured.
5. Visual and interaction parity evidence exists where applicable.
6. The same command path is used by UI and CLI or the divergence is deliberate and documented.
7. Any Rune or dependency limitation is recorded with a repro and, where appropriate, an upstream issue.
