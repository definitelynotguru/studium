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

## M3-12 layout overhaul probe

The layout overhaul was checked against the preserved `ed75553` binary with matched debug builds, fresh copies of the same synthetic fixture, and alternating run order on the same cloud Linux Xvfb host with SwiftShader Vulkan. This is a bounded probe from a scratch harness; `docs/benchmarks.json` is unchanged. Process peak RSS comes from `/usr/bin/time` (`%M`, KiB converted to MiB), native RSS is `VmRSS` after settling, and CPU is `/proc/<pid>/stat` ticks over 10 seconds after a 5-second settle.

| Measurement | Baseline `ed75553` | Layout overhaul | Notes |
| --- | --- | --- | --- |
| Library snapshot, first frame | 613.7 ms median (5) | 874.2 ms median (5) | `--frames 1`, Rune-reported first frame, software renderer |
| Library snapshot wall to exit | 6.58 s median (5) | 8.25 s median (5) | Includes SwiftShader raster and startup, debug binaries |
| Library snapshot peak RSS | 266 MiB median (5) | 267 MiB median (5) | +0.6% |
| Reader snapshot, first frame | 605.2 ms (n=1) | 852.3 ms (n=1) | 16 frames, `open_reader.json` in a 1180×760 window |
| Reader snapshot wall to exit | 50.95 s (n=1) | 72.66 s (n=1) | Software rendering dominates; single observation |
| Reader snapshot peak RSS | 369 MiB (n=1) | 408 MiB (n=1) | +10.4%, single observation |
| Native window map time | 91.5 ms median (3) | 89.9 ms median (3) | Xvfb X11 window appears; ranges 66–102 ms vs 67–100 ms |
| Native settled RSS | 146.5 MiB median (3) | 147.3 MiB median (3) | +0.5%, +5 s after launch |
| Native idle CPU over 10 s | 0.1% median (3) | 0.1% median (3) | One core, after +5 s settle; no Rune poll warnings |
| First-frame layout nodes / glyphs | 433 / 1469 | 457 / 1914 | Library shell, debug tree |

Interpretation and limits:

- Native window mapping, settled memory and short idle CPU remained at parity in this probe, and the new shell produced no `poll` warnings at rest. This supports the zero periodic redraw and bounded memory goals at this small synthetic library size, but is not a 60-second or 5-minute soak.
- The headless library snapshot first frame and wall time increased in the debug software-rendered probe (+42% first frame, +25% wall). The native rune first-frame log increased about 10% (468 ms to 513 ms median), while native map time was flat. The single reader observation was slower for both first frame and wall. These figures are dominated by SwiftShader rasterization and debug builds; they neither establish release/hardware behavior nor meet the proposed 1.10× launch budget on the snapshot probe. Treat launch/perf as unverified until a release, hardware/GPU run follows the protocol above; do not present these numbers as production speed.
- Hardware frame pacing, 60 Hz scroll p95/p99, large-library virtualization at 100k rows, graph camera timing, background import loading and annotation/cached-tab interaction budgets remain unmeasured here. The single reader capture also emitted one Rune debug warning for a 15 ms blocking `on_visible_rows` thumbnail callback; it is a debug observation, not a hardware timing result.
- Layout counts include the normal Marginalia placement; the alternate presets share the same owners and are checked structurally rather than timed separately.

## Reproduction

```bash
cargo build --release -p studium-cli
STUDIUM_PDFIUM_LIBRARY=vendor/pdfium/linux-x64/lib/libpdfium.so \
  ./target/release/studium-bench 100000
cat docs/benchmarks.json
```

Startup and memory measurements use `scripts/bench-startup.sh` against a
release build of `studium-app`.
