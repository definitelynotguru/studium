# Rune gap log

Rune is pre-release. Every limitation encountered while building Studium gets a row here before or alongside an upstream issue. Do not treat this file as a complaint list; it is a dependency-risk register with reproductions.

| Status | Area | Gap | Impact on Studium | Minimal repro | Workaround | Upstream issue |
| --- | --- | --- | --- | --- | --- | --- |
| watching | Dependency pinning | Apps must manually mirror every `[patch.crates-io]` entry at the exact same git revision | Pin drift can silently skip patches or compile duplicate framework copies | [Rune dependency docs](https://github.com/anomalyco/rune/tree/dev/crates/rune#depending-on-rune) | Pin one revision in the workspace root and verify during CI | not yet filed |
| validated | PDF text overlay | Positioned text can stay aligned over externally rendered page bitmaps in the current single-pane reader path | Core requirement for the native PDF reader | covered by positioned-glyph and reader shell tests | use Rune positioned text with byte-range highlights | no gap filed |
| watching | Canvas/image pipeline | High-frequency PDF invalidation works through replaceable pixels, but continuous zoom/pan GPU and memory costs are not yet measured | Panning and zooming must remain responsive | measure a large PDF while continuous scrolling and zooming | byte-budgeted page cache plus bounded nearby-page prefetch | not yet filed |
| inventory | Graph interaction | Need proof that a large force-directed graph can use live values or compositor access without committing the whole view per frame | Graph manipulation should remain smooth with thousands of nodes | pending graph prototype | isolate graph rendering and cache layout state | not yet filed |
| inventory | Menus/window integration | Need platform-conventional menu bar, context menus, file pickers, drag-out payloads and multi-window behavior verified on each OS | Required for literal desktop parity | pending shell prototype | implement one platform first, then extract platform seam | not yet filed |
| filed | Speech synthesis | Rune has no text-to-speech API on any platform; `rune-media` plays audio files but cannot synthesize speech, and nothing wraps NSSpeechSynthesizer/SAPI/speech-dispatcher/web speechSynthesis | Reader read-aloud parity is impossible without per-platform shell-outs that lose pause/resume, rate control and word-boundary highlighting | `grep -ri speech crates/` at the pinned rev finds only media-playback false positives | none acceptable; waiting on upstream | [anomalyco/rune#6730](https://github.com/anomalyco/rune/issues/6730) |
| watching | Stateful continuous scroll reporting | `on_scroll_offset` is intentionally stateless, while `on_scroll_snap` is stateful only for snapping; continuous readers need a settle/threshold callback that can update domain state without a Live-plus-poll bridge | Current-page synchronization uses indirect state flow and could lag or double-request under rapid scroll | Studium continuous-reader implementation at the pinned Rune revision | mirror offsets into `Live` values and reconcile in the app poll loop | not yet filed; first verify whether this is intended Rune idiomatic usage rather than a defect |

## Filing rules

An upstream issue should contain:

1. the exact Rune revision
2. operating system, backend and scale factor
3. minimal Rust repro or headless scene
4. expected behavior
5. actual behavior
6. performance or memory measurements when relevant
7. whether the issue blocks parity, performance, accessibility or packaging
