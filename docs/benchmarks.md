# Benchmarks

Numbers first, methodology after. Every figure on this page is reproducible
with the commands in the reproduction section. The measurement machine is a
virtualized x86-64 Linux host with software OpenGL rendering, which inflates
rendering and startup figures for both applications equally.

## Results

| Metric | Studium | Reference application | Notes |
| --- | --- | --- | --- |
| CLI startup and search | 43 ms | n/a (no CLI) | Process spawn, database open, one search |
| Application startup to visible window | 522 ms | 712 ms | Median-style single measurement, warm disk cache |
| Idle memory, populated library | 169 MB | 357 MB (empty library) | Main process RSS after settling |
| Indexing throughput | 614 items/s | not measured | 100,000 items with 2,000-word full text each, sustained over the full corpus |
| Search latency, selective query, 100,000 documents | 13 to 17 ms | not measured | Two-word topic query matching about 2 percent of the corpus |
| Search latency, worst case, 100,000 documents | 443 ms | not measured | Three common terms matching nearly every document; cost scales with match count because every match is ranked |
| PDF rendering | 32 to 52 ms/page | shares the same engine family | 8 pages per paper, width 1632 px |

## What the numbers do not yet cover

Library scrolling performance has no trustworthy harness yet. Simulating
scroll input over X11 and timing frame presentation in a software-rendered
virtual machine measures the emulator more than the application, so no
number is published rather than a misleading one. This is the open item.

## Methodology

### Corpus

The indexing and search corpus is synthetic and reproducible: 100,000
journal articles, each with a title, a date, one creator, and 2,000 words
of full text. Word frequency follows a Zipfian distribution over a
background vocabulary, and each document draws about a fifth of its words
from two of twenty topic keywords, which is how real papers repeat their
subject terms. A two-word topic query matches a small fraction of the
library, as it would in a real collection. An earlier uniform-vocabulary
corpus matched nearly every document on every query and measured worst-case
scan behavior rather than search; it was replaced.

### Indexing throughput

Insert all 100,000 items one at a time through the public `upsert_item`
path, the same path the import feature uses. The figure includes full-text
indexing.

### Search latency

Five queries against the finished 100,000-document index through the public
`search` path, timed in process. One warmup query runs first. The reported
latency includes hydrating the 25 result items, not just the index lookup.

### Startup

Application startup is measured from process spawn to the window becoming
visible to the X11 window manager. Both applications were measured with the
same probe on the same machine, with warm disk caches. The reference
application measurement used an empty library; studium used a small
populated library with reader tabs restored, which makes the comparison
conservative for studium.

CLI startup is the wall-clock time of `studium search attention` including
process exit.

### Memory

Resident set size of the main process read from `/proc/<pid>/status` after
the application settled at idle. The reference application figure covers
only its main process; its helper processes add further memory.

### PDF rendering

Render eight pages each of three real papers (attention, diffusion, and
resnet arXiv PDFs) at width 1632 pixels through `PdfRenderService` with the
cache disabled, single worker, one warmup page. Software OpenGL inflates
absolute numbers.

## Known costs this exposed

Benchmarking is only useful if it changes the software. It already has:

- Reindexing was quadratic. `item_id` is unindexed in the FTS5 table, so
  every reindex delete scanned the whole index. Throughput fell to
  12 items/s by ten thousand items. Deletes now go through a rowid side
  table and throughput is 614 items/s, a 51x improvement.
- Database size is about 65 KB per item for 12 KB of text. Full text is
  stored in item fields, in normalized form, and inside the FTS index.
  Shrinking this amplification is planned work.
- Search latency scales with match count because every match is ranked
  before the limit applies. Selective queries answer in 13 to 17 ms at
  100,000 documents. A query matching nearly the whole library takes
  443 ms. Reducing worst-case cost is planned work; see the roadmap.

## M3-12 layout overhaul release probe

The layout overhaul was checked against the preserved `ed75553` release build on the same cloud Linux Xvfb host with SwiftShader Vulkan, fresh copies of the synthetic fixture and alternating run order. `docs/benchmarks.json` is unchanged. Native launches use the default release binaries; headless snapshots use matched release builds with Rune's opt-in `tooling` feature (`--features rune/tooling`) so `--snap`, `--tree`, `--script` and `--first-pixels` exist; both sides enable it identically. Process peak RSS is `/usr/bin/time` `%M`; native RSS is `VmRSS` after 5 s; idle CPU is `/proc/<pid>/stat` ticks over 10 s after 5 s. Five headless runs were made per build and scenario (search/select for library, open paper for reader), plus three native launches per build. The measured headless binaries were `bbf7c4…` (baseline) and `30f677…` (optimized); native binaries were `850da6…` and `21da19…`.

| Measurement | Baseline `ed75553` | Layout overhaul | Ratio | Notes |
| --- | --- | --- | --- | --- |
| Native window map, warm release | 68.7 ms median (3) | 69.9 ms median (3) | 1.02× | X11 `Studium` window appears; inclusive of Xvfb window discovery |
| Native `first_view` app stamp | 70 ms median (3) | 73 ms median (3) | 1.04× | Materializing first app view, from process start |
| Native settled RSS | 62.2 MiB median (3) | 62.8 MiB median (3) | 1.01× | +0.6 MiB |
| Native idle CPU over 10 s | 0.0% median (3) | 0.1% median (3) | — | Sub-percent sampling jitter; one core after setup |
| Library snapshot, first GPU-complete frame | 1,480 ms median (5) | 1,133 ms median (5) | 0.77× | `headless_ms`, offscreen SwiftShader |
| Library snapshot wall to exit | 11.46 s median (5) | 5.38 s median (5) | 0.47× | 16 scripted frames at 10 fps, software raster |
| Library snapshot peak RSS | 157.0 MiB median (5) | 160.8 MiB median (5) | 1.02× | `/usr/bin/time` peak |
| Reader snapshot, first GPU-complete frame | 1,566 ms median (5) | 1,134 ms median (5) | 0.72× | Search, select, open real fixture PDF |
| Reader snapshot wall to exit | 18.11 s median (5) | 14.19 s median (5) | 0.78× | 25 scripted frames at 10 fps |
| Reader snapshot peak RSS | 220–258 MiB range (5) | 224–260 MiB range (5) | — | Bimodal SwiftShader/PDFium allocation across runs in both builds; medians 222 vs 258 MiB are sample-order sensitive |

Breakdown of the headless snapshot medians (library / reader):
`state_ms` 9.1→10.1 / 9.3→10.2, `gpu_init_ms` 250→252 / 261→258,
`frame_cpu_ms` 39.8→44.1 / 39.3→45.1, and `readback_ms` 1,177→832 / 1,225→810.
The first-frame miss was previously a 1.22×/1.23× regression in SwiftShader rasterization/readback. Profiling isolated it to opaque rectangle overdraw rather than font registration, glyph shaping/outlines, segment strokes, effects or state/view construction: Rune's `--cpu-boot` draw dump showed the overhaul drew 4.03 Mpx of clipped `Rect` instances versus 3.28 Mpx on baseline. An isolated SwiftShader scene confirmed cost scales with filled rectangle area (a single 1180×696 opaque fill added roughly 0.3 s to the first GPU-complete frame), while glyphs and segments were small contributors. The visual implementation now omits fills that duplicate an opaque ancestor surface (library root/content, item table, toolbar, normal row backgrounds) and the duplicated inspector wrapper fill; row hover and selection/alternating fills are unchanged and required borders remain. The remaining `Rect` quads are mostly transparent-fill border carriers rather than opaque fills.

The optimized headless medians are 0.77× and 0.72× baseline (library/reader), wall is 0.47×/0.78×, and all 30 final candidate capture scenarios remain byte-for-byte pixel-identical to the approved pre-optimization captures (tree style records now report the omitted redundant fills as transparent).

Interpretation and limits:

- Native warm release launch to window map, `first_view` and memory stay inside the ≤1.10× budget on this software Xvfb host (1.02× / 1.04× / 1.01×). Offscreen SwiftShader first-frame and scripted-wall measurements now beat the baseline (0.72–0.77× first frame, 0.47–0.78× wall), rather than missing the 1.10× budget. This remains a software-renderer measurement.
- It does not establish hardware GPU launch or frame pacing; hardware GPU, Windows/macOS, 60 s/5 min soaks, 60 Hz scroll/pan p95/p99, 100k-row library UI, graph camera and background-import timing remain unmeasured.
- The probe uses a small synthetic library, one reader document and Marginalia; Register and Fieldwork are checked structurally and visually rather than timed separately.

## Reproduction

```bash
cargo build --release -p studium-cli
STUDIUM_PDFIUM_LIBRARY=vendor/pdfium/linux-x64/lib/libpdfium.so \
  ./target/release/studium-bench 100000
cat docs/benchmarks.json
```

Startup and memory measurements use `scripts/bench-startup.sh` against a
release build of `studium-app`.
