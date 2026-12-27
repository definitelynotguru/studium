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

The layout overhaul was checked against the preserved `ed75553` release build on the same cloud Linux Xvfb host with SwiftShader Vulkan, fresh copies of the synthetic fixture, and alternating run order. `docs/benchmarks.json` is unchanged. Native launches use the default release binaries. Headless snapshots use matched release builds with Rune's opt-in `tooling` feature (`--features rune/tooling`) so `--snap`, `--tree`, `--script` and `--first-pixels` exist; both sides enable it identically and neither source tree changed. Process peak RSS is `/usr/bin/time` `%M`; native RSS is `VmRSS` after 5 s; idle CPU is `/proc/<pid>/stat` ticks over 10 s after 5 s. Five headless runs were made per build and scenario (search/select for library, open paper for reader), plus three native launches per build.

| Measurement | Baseline `ed75553` | Layout overhaul | Ratio | Notes |
| --- | --- | --- | --- | --- |
| Native window map, warm release | 61.7 ms median (3) | 59.1 ms median (3) | 0.96× | X11 `Studium` window appears; baseline 58–79 ms, overhaul 34–63 ms |
| Native `first_view` app stamp | 67 ms median (3) | 61 ms median (3) | 0.91× | Materializing first app view, from process start |
| Native settled RSS | 61.5 MiB median (3) | 63.1 MiB median (3) | 1.03× | +1.6 MiB; inside `min(1.15B, B + 30 MiB)` |
| Native idle CPU over 10 s | 0.1% median (3) | 0.0% median (3) | — | One core after setup; no Rune warnings |
| Library snapshot, first GPU-complete frame | 1.49 s median (5) | 1.82 s median (5) | 1.22× | `headless_ms`, offscreen SwiftShader |
| Library snapshot wall to exit | 11.56 s median (5) | 16.44 s median (5) | 1.42× | 16 scripted frames at 10 fps, software raster |
| Library snapshot peak RSS | 157.7 MiB median (5) | 160.5 MiB median (5) | 1.02× | `/usr/bin/time` peak |
| Reader snapshot, first GPU-complete frame | 1.48 s median (5) | 1.82 s median (5) | 1.23× | Search, select, open real fixture PDF |
| Reader snapshot wall to exit | 18.00 s median (5) | 24.56 s median (5) | 1.36× | 25 scripted frames at 10 fps |
| Reader snapshot peak RSS | 220.2 MiB median (5) | 223.6 MiB median (5) | 1.02× | `/usr/bin/time` peak |

Breakdown of the headless snapshot gap (library / reader, medians):
`state_ms` 9.2→9.9 / 9.2→10.0, `gpu_init_ms` 277→233 / 251→241, `frame_cpu_ms` 38.8→44.0 / 39.5→45.5, and `readback_ms` 1141→1519 / 1179→1504. The app's initial `first_view` stamp in the headless logs was 291→245 ms. The extra first-frame time is therefore rasterization/readback in SwiftShader, not slower state loading or view construction: the approved shell adds chrome, glyphs and embedded font/icon instances (200→231 tree keys in the library snapshot, 815→1037 instances in the final frame; frame CPU +5 ms), and software rasterization of those frames scales with them.

Interpretation and limits:

- Warm release native launch to window map and `first_view` met the proposed ≤1.10× budget on this software Xvfb host (0.96× and 0.91×). Settled memory stayed well inside the memory budget and idle CPU was zero in this short run.
- The offscreen SwiftShader first-frame snapshot did **not** meet the 1.10× budget: 1.22× for library and 1.23× for reader, with wall time 1.42× and 1.36× as the scripted frames also rasterize the richer shell in software. This is a concrete software-renderer miss, not a waiver. It does not establish hardware GPU launch or frame pacing; hardware GPU, Windows/macOS, 60 s/5 min soaks, 60 Hz scroll/pan p95/p99, 100k-row library UI, graph camera and background-import timing remain unmeasured.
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
