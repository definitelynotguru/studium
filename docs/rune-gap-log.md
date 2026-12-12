# Rune gap log

Rune is pre-release. Every limitation encountered while building Studium gets a row here before or alongside an upstream issue. Do not treat this file as a complaint list; it is a dependency-risk register with reproductions.

| Status | Area | Gap | Impact on Studium | Minimal repro | Workaround | Upstream issue |
| --- | --- | --- | --- | --- | --- | --- |
| watching | Dependency pinning | Apps must manually mirror every `[patch.crates-io]` entry at the exact same git revision | Pin drift can silently skip patches or compile duplicate framework copies | [Rune dependency docs](https://github.com/anomalyco/rune/tree/dev/crates/rune#depending-on-rune) | Pin one revision in the workspace root and verify during CI | not yet filed |
| inventory | PDF text overlay | Need proof that selectable/accessible positioned text can stay aligned over externally rendered page bitmaps at all zoom levels | Core requirement for the native PDF reader | pending first PDF shell prototype | use Rune's positioned-text support and validate in headless scenarios | not yet filed |
| inventory | Canvas/image pipeline | Need proof that high-frequency PDF page invalidation can render asynchronously without excessive copies or GPU stalls | Panning and zooming must remain responsive | pending first PDF shell prototype | cache pages by content hash/page/scale/rotation and invalidate incrementally | not yet filed |
| inventory | Graph interaction | Need proof that a large force-directed graph can use live values or compositor access without committing the whole view per frame | Graph manipulation should remain smooth with thousands of nodes | pending graph prototype | isolate graph rendering and cache layout state | not yet filed |
| inventory | Menus/window integration | Need platform-conventional menu bar, context menus, file pickers, drag-out payloads and multi-window behavior verified on each OS | Required for literal desktop parity | pending shell prototype | implement one platform first, then extract platform seam | not yet filed |

## Filing rules

An upstream issue should contain:

1. the exact Rune revision
2. operating system, backend and scale factor
3. minimal Rust repro or headless scene
4. expected behavior
5. actual behavior
6. performance or memory measurements when relevant
7. whether the issue blocks parity, performance, accessibility or packaging
