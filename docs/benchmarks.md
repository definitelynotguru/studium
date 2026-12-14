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

## Reproduction

```bash
cargo build --release -p studium-cli
STUDIUM_PDFIUM_LIBRARY=vendor/pdfium/linux-x64/lib/libpdfium.so \
  ./target/release/studium-bench 100000
cat docs/benchmarks.json
```

Startup and memory measurements use `scripts/bench-startup.sh` against a
release build of `studium-app`.
