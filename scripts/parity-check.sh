#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

PDFIUM_PATH="$ROOT/vendor/pdfium/linux-x64/lib/libpdfium.so"
if [[ -f "$PDFIUM_PATH" ]]; then
  export STUDIUM_PDFIUM_LIBRARY="$PDFIUM_PATH"
fi

echo "[parity] running workspace tests"
cargo test --workspace --quiet

echo "[parity] building CLI"
cargo build -p studium-cli --quiet
BIN="$ROOT/target/debug/studium"
DB=$(mktemp /tmp/studium-parity.XXXXXX.db)
API_PID=""
trap 'if [[ -n "$API_PID" ]]; then kill "$API_PID" 2>/dev/null || true; fi; rm -f "$DB" "$DB-shm" "$DB-wal"' EXIT

step() { echo "[parity] $1"; }
need() {
  local haystack=$1 needle=$2 label=$3
  if ! grep -qF "$needle" <<<"$haystack"; then
    echo "[parity] FAILED: $label" >&2
    echo "[parity] expected to find: $needle" >&2
    echo "[parity] in output:" >&2
    echo "$haystack" >&2
    exit 1
  fi
}
need_not() {
  local haystack=$1 needle=$2 label=$3
  if grep -qF "$needle" <<<"$haystack"; then
    echo "[parity] FAILED: $label" >&2
    echo "[parity] did not expect: $needle" >&2
    echo "[parity] in output:" >&2
    echo "$haystack" >&2
    exit 1
  fi
}

wait_port() {
  local port=$1
  for _ in $(seq 1 50); do
    if (echo >/dev/tcp/127.0.0.1/"$port") 2>/dev/null; then
      return 0
    fi
    sleep 0.2
  done
  echo "[parity] FAILED: port $port never became ready" >&2
  exit 1
}

step "item metadata, creators, tags, and search"
created=$($BIN --db "$DB" item create journalArticle --title "Memory safety in systems research")
item_id=$(cut -f1 <<<"$created")
$BIN --db "$DB" item set "$item_id" date 2024 >/dev/null
$BIN --db "$DB" item creator-add "$item_id" --first Ada --last Lovelace >/dev/null
$BIN --db "$DB" item tag-add "$item_id" rust >/dev/null
shown=$($BIN --db "$DB" item show "$item_id")
need "$shown" "Memory safety in systems research" "item title round trip"
need "$shown" "Lovelace" "creator round trip"
need "$shown" "rust" "tag round trip"
$BIN --db "$DB" item type "$item_id" book >/dev/null
shown=$($BIN --db "$DB" item show "$item_id")
need "$shown" "book" "item type change round trip"
if $BIN --db "$DB" item type "$item_id" note >/dev/null 2>&1; then
  echo "[parity] FAIL bibliographic item could become note backing item" >&2
  exit 1
fi
search=$($BIN --db "$DB" search memory)
need "$search" "Memory safety" "full-text metadata search"

step "duplicate merge preserves the primary item and absorbs metadata"
duplicate_id=$($BIN --db "$DB" item create book --title "Memory safety in systems research" | cut -f1)
$BIN --db "$DB" item set "$duplicate_id" DOI 10.1/merged-duplicate >/dev/null
merged=$($BIN --db "$DB" item merge "$item_id" "$duplicate_id")
need "$merged" "merged" "duplicate merge command"
shown=$($BIN --db "$DB" item show "$item_id")
need "$shown" "10.1/merged-duplicate" "duplicate metadata merged into primary"
duplicate_shown=$($BIN --db "$DB" item show "$duplicate_id")
need "$duplicate_shown" "deleted	true" "merged duplicate moved to trash"

step "advanced and saved searches"
advanced=$($BIN --db "$DB" search --clause title:contains:memory --clause tag:is:rust)
need "$advanced" "Memory safety in systems research" "multi-condition advanced search"
saved=$($BIN --db "$DB" saved-search create "Memory systems" --clause title:contains:memory --clause tag:is:rust)
need "$saved" "Memory systems" "saved search creation"
saved_list=$($BIN --db "$DB" saved-search list)
need "$saved_list" "2 clauses" "saved search listing"
saved_run=$($BIN --db "$DB" saved-search run "Memory systems")
need "$saved_run" "$item_id" "saved search execution"
saved_delete=$($BIN --db "$DB" saved-search delete "Memory systems")
need "$saved_delete" "deleted" "saved search deletion"

step "collections are non-owning membership views"
collection=$($BIN --db "$DB" collection create "Systems")
collection_id=$(cut -f1 <<<"$collection")
$BIN --db "$DB" collection add "$collection_id" "$item_id" >/dev/null
collection_items=$($BIN --db "$DB" collection items "$collection_id")
need "$collection_items" "$item_id" "collection membership"
collections=$($BIN --db "$DB" collection list)
need "$collections" "Systems" "collection listing"
$BIN --db "$DB" collection rename "$collection_id" "Systems renamed" >/dev/null
collections=$($BIN --db "$DB" collection list)
need "$collections" "Systems renamed" "collection rename"
child_collection=$($BIN --db "$DB" collection create "Memory systems" --parent "$collection_id")
child_collection_id=$(cut -f1 <<<"$child_collection")
$BIN --db "$DB" collection delete "$collection_id" >/dev/null
collections=$($BIN --db "$DB" collection list)
need_not "$collections" "Systems renamed" "collection deletion"
need_not "$collections" "$child_collection_id" "descendant collection deletion"
search_after_collection_delete=$($BIN --db "$DB" search memory)
need "$search_after_collection_delete" "Memory safety" "collection deletion preserves items"
# Recreate the collection for subsequent membership-independent scenarios.
collection=$($BIN --db "$DB" collection create "Systems")
collection_id=$(cut -f1 <<<"$collection")

step "notes attach to items without replacing them"
$BIN --db "$DB" note create "$item_id" --title "Evidence" --text "Important note body" >/dev/null
notes=$($BIN --db "$DB" note list "$item_id")
need "$notes" "Important note body" "note round trip"
note_search=$($BIN --db "$DB" search "Important note body")
need "$note_search" "Evidence" "note body full-text search"

step "research workspace questions, hypotheses, evidence, and queue"
workspace=$($BIN --db "$DB" workspace create "Memory safety review")
workspace_id=$(cut -f1 <<<"$workspace")
$BIN --db "$DB" workspace question "$workspace_id" "Which mitigations compose?" >/dev/null
$BIN --db "$DB" workspace hypothesis "$workspace_id" "Isolation reduces exploitation" --confidence 70 >/dev/null
$BIN --db "$DB" workspace evidence "$workspace_id" 0 "$item_id" --kind item --polarity supports --quote "Memory safety evidence" >/dev/null
$BIN --db "$DB" workspace enqueue "$workspace_id" "$item_id" --status reading >/dev/null
workspace_show=$($BIN --db "$DB" workspace show "$workspace_id")
need "$workspace_show" "Which mitigations compose?" "research question persistence"
need "$workspace_show" "Isolation reduces exploitation" "hypothesis persistence"
need "$workspace_show" "Memory safety in systems research" "queue/evidence item visibility"
need "$workspace_show" "Memory safety evidence" "evidence-board quote persistence"
need "$workspace_show" "Supports" "evidence-board polarity visibility"

step "citations and exports use the same item model"
citation=$($BIN --db "$DB" cite --style apa "$item_id")
need "$citation" "Memory safety" "APA citation smoke check"
exported=$($BIN --db "$DB" export --format json)
need "$exported" "Memory safety in systems research" "JSON export"
$BIN --db "$DB" collection add "$collection_id" "$item_id" >/dev/null
scoped_export=$($BIN --db "$DB" export --format json --collection Systems)
need "$scoped_export" "Memory safety in systems research" "collection-scoped export includes members"
empty_scoped=$($BIN --db "$DB" collection create "Empty scope")
empty_scoped_id=$(cut -f1 <<<"$empty_scoped")
empty_export=$($BIN --db "$DB" export --format json --collection "$empty_scoped_id")
need_not "$empty_export" "Memory safety in systems research" "collection-scoped export excludes non-members"

step "trash excludes items from search and restore brings them back"
$BIN --db "$DB" item trash "$item_id" >/dev/null
trashed_search=$($BIN --db "$DB" search memory || true)
need_not "$trashed_search" "Memory safety" "trashed item search exclusion"
$BIN --db "$DB" item restore "$item_id" >/dev/null
restored_search=$($BIN --db "$DB" search memory)
need "$restored_search" "Memory safety" "restored item search inclusion"
purge_id=$($BIN --db "$DB" item create journalArticle --title "Purge me" | cut -f1)
if $BIN --db "$DB" item purge "$purge_id" >/dev/null 2>&1; then
  echo "[parity] FAIL active item could be permanently deleted" >&2
  exit 1
fi
$BIN --db "$DB" item trash "$purge_id" >/dev/null
$BIN --db "$DB" item purge "$purge_id" >/dev/null
purged_search=$($BIN --db "$DB" search "Purge me" || true)
need_not "$purged_search" "Purge me" "permanently deleted item search exclusion"

if [[ -f "$ROOT/vendor/pdfium/linux-x64/lib/libpdfium.so" ]]; then
  step "PDF import, extraction, indexing, and duplicate detection"
  export STUDIUM_PDFIUM_LIBRARY="$ROOT/vendor/pdfium/linux-x64/lib/libpdfium.so"
  import=$($BIN --db "$DB" import "$ROOT/crates/studium-pdf/tests/fixtures/text.pdf")
  need "$import" "imported=1" "PDF import"
  pdf_search=$($BIN --db "$DB" search "systems research" --json)
  need "$pdf_search" "text" "PDF extracted-text search"
  duplicate=$($BIN --db "$DB" import "$ROOT/crates/studium-pdf/tests/fixtures/text.pdf")
  need "$duplicate" "duplicates=1" "PDF duplicate detection"
  ROTATED_PDF=$(mktemp /tmp/studium-rotate.XXXXXX.pdf)
  cp "$ROOT/crates/studium-pdf/tests/fixtures/text.pdf" "$ROTATED_PDF"
  rotated=$($BIN --db "$DB" pdf rotate "$ROTATED_PDF" --pages 0 --degrees 90)
  need "$rotated" "rotated" "PDF rotation command"
  need "$rotated" "degrees=90" "PDF rotation degree reporting"
  if $BIN --db "$DB" pdf rotate "$ROTATED_PDF" --pages 0 --degrees 45 >/dev/null 2>&1; then
    echo "[parity] FAIL PDF rotation accepted a non-quarter-turn angle" >&2
    exit 1
  fi
  rm -f "$ROTATED_PDF"
else
  echo "[parity] skipping PDF import smoke check; vendor PDFium is not installed"
fi



step "BibTeX import, duplicate detection, search, and export"
cat >/tmp/studium-parity.bib <<'BIB'
@article{doe2020memory,
  author = {Doe, Jane and John Smith},
  title = {Memory {Safety} in Systems},
  journal = {Journal of Rust},
  year = {2020},
  doi = {10.1000/test}
}
BIB
bib_import=$($BIN --db "$DB" import /tmp/studium-parity.bib)
need "$bib_import" "imported=1" "BibTeX import"
bib_reimport=$($BIN --db "$DB" import /tmp/studium-parity.bib)
need "$bib_reimport" "duplicates=1" "BibTeX duplicate detection"
bib_search=$($BIN --db "$DB" search "Memory Safety")
need "$bib_search" "Doe, Jane" "BibTeX author metadata"
bib_export=$($BIN --db "$DB" export --format bibtex)
need "$bib_export" "@article{doe2020memory" "BibTeX key-preserving export"
need "$bib_export" "journal = {Journal of Rust}" "BibTeX journal export"

if command -v curl >/dev/null 2>&1; then
  step "CSL JSON import, duplicate detection, search, and export"
CSL_FILE=$(mktemp /tmp/studium-csl.XXXXXX.json)
cat >"$CSL_FILE" <<'JSON'
[{
  "id": "csl-memory-1",
  "type": "article-journal",
  "title": "CSL memory safety",
  "author": [{"given": "Grace", "family": "Hopper"}],
  "issued": {"date-parts": [[2023, 4, 5]]},
  "container-title": "Journal of CSL",
  "DOI": "10.2/csl-memory",
  "keyword": "csl, memory",
  "custom-note": "preserved"
}]
JSON
csl_import=$($BIN --db "$DB" import "$CSL_FILE")
need "$csl_import" "imported=1" "CSL JSON import"
csl_duplicate=$($BIN --db "$DB" import "$CSL_FILE")
need "$csl_duplicate" "duplicates=1" "CSL duplicate detection"
csl_search=$($BIN --db "$DB" search "CSL memory")
need "$csl_search" "Hopper, Grace" "CSL creator search visibility"
csl_export=$($BIN --db "$DB" export --format csl-json)
need "$csl_export" "csl-memory-1" "CSL stable id export"
need "$csl_export" "custom-note" "CSL unknown field export"
rm -f "$CSL_FILE"

step "RIS import, duplicate detection, search, and export"
RIS_FILE=$(mktemp /tmp/studium-ris.XXXXXX.ris)
cat >"$RIS_FILE" <<'RISDATA'
TY  - JOUR
ID  - ris-memory-1
TI  - RIS memory safety
AU  - Turing, Alan
PY  - 2022
JO  - Journal of RIS
DO  - 10.4/ris-memory
KW  - ris
ZZ  - preserved
ER  - 
RISDATA
ris_import=$($BIN --db "$DB" import "$RIS_FILE")
need "$ris_import" "imported=1" "RIS import"
ris_duplicate=$($BIN --db "$DB" import "$RIS_FILE")
need "$ris_duplicate" "duplicates=1" "RIS duplicate detection"
ris_search=$($BIN --db "$DB" search "RIS memory")
need "$ris_search" "Turing, Alan" "RIS creator search visibility"
ris_export=$($BIN --db "$DB" export --format ris)
need "$ris_export" "ris-memory-1" "RIS stable id export"
need "$ris_export" "ZZ  - preserved" "RIS unknown field export"
rm -f "$RIS_FILE"

step "local HTTP API health, search, and typed commands"
  $BIN --db "$DB" serve --addr 127.0.0.1:18645 >/tmp/studium-parity-api.log 2>&1 &
  API_PID=$!
  ready=0
  for _ in $(seq 1 40); do
    if curl -fsS http://127.0.0.1:18645/api/health >/tmp/studium-parity-health.json 2>/dev/null; then
      ready=1
      break
    fi
    sleep 0.2
  done
  if [[ "$ready" != 1 ]]; then
    echo "[parity] FAILED: local API did not start" >&2
    cat /tmp/studium-parity-api.log >&2
    exit 1
  fi
  need "$(cat /tmp/studium-parity-health.json)" '"ok":true' "API health"
  api_search=$(curl -fsS 'http://127.0.0.1:18645/api/search?q=memory%20safety')
  need "$api_search" "Memory safety" "API search"
  printf '{"command":"trashItem","payload":{"item_id":"%s"}}' "$item_id" >/tmp/studium-parity-command.json
  api_command=$(curl -fsS -X POST -H 'Content-Type: application/json' --data @/tmp/studium-parity-command.json http://127.0.0.1:18645/api/commands)
  need "$api_command" "itemTrashed" "API typed command"
  printf '{"command":"restoreItem","payload":{"item_id":"%s"}}' "$item_id" >/tmp/studium-parity-command.json
  api_command=$(curl -fsS -X POST -H 'Content-Type: application/json' --data @/tmp/studium-parity-command.json http://127.0.0.1:18645/api/commands)
  need "$api_command" "itemRestored" "API typed command restoration"
  kill "$API_PID" 2>/dev/null || true
  wait "$API_PID" 2>/dev/null || true
  API_PID=""
else
  echo "[parity] skipping local API smoke check; curl is not installed"
fi

# --- webpage metadata import ---
if command -v python3 >/dev/null 2>&1; then
  WEB_DIR=$(mktemp -d /tmp/studium-web.XXXXXX)
  cat > "$WEB_DIR/paper.html" <<'HTML'
<html><head>
<meta name="citation_title" content="Parity web paper">
<meta name="citation_author" content="Ada Lovelace">
<meta name="citation_doi" content="10.9999/parity">
<meta name="citation_journal_title" content="Parity Journal">
</head><body>paper</body></html>
HTML
  python3 -m http.server 18933 --directory "$WEB_DIR" >/dev/null 2>&1 &
  WEB_SERVER_PID=$!
  wait_port 18933
  out=$($BIN --db "$DB" import-url http://127.0.0.1:18933/paper.html)
  need "$out" "Imported 'Parity web paper'" "webpage metadata import"
  results=$($BIN --db "$DB" search "Parity web paper")
  need "$results" "Parity web paper" "webpage import searchable"
  kill "$WEB_SERVER_PID" 2>/dev/null || true
  wait "$WEB_SERVER_PID" 2>/dev/null || true
  rm -rf "$WEB_DIR"
fi

# --- feed subscription lifecycle ---
FEED_DIR=$(mktemp -d /tmp/studium-feed.XXXXXX)
cat > "$FEED_DIR/feed.xml" <<'XML'
<?xml version="1.0"?>
<rss version="2.0"><channel><title>Parity Feed</title>
<item><guid>p1</guid><title>Parity paper one</title><link>https://example.com/p1</link></item>
</channel></rss>
XML
if command -v python3 >/dev/null 2>&1; then
  python3 -m http.server 18932 --directory "$FEED_DIR" >/dev/null 2>&1 &
  FEED_SERVER_PID=$!
  wait_port 18932
  out=$($BIN --db "$DB" feed add http://127.0.0.1:18932/feed.xml)
  need "$out" "Subscribed to Parity Feed" "feed subscription"
  feed_id=$($BIN --db "$DB" feed list | cut -f1 | head -1)
  if [[ -z "$feed_id" ]]; then echo "[parity] FAILED: feed listing empty" >&2; exit 1; fi
  entries=$($BIN --db "$DB" feed entries "$feed_id")
  need "$entries" "Parity paper one" "feed entries fetched"
  entry_id=$(echo "$entries" | head -1 | cut -f1)
  out=$($BIN --db "$DB" feed convert "$entry_id")
  need "$out" "Converted to item" "feed entry conversion"
  unread=$($BIN --db "$DB" feed entries "$feed_id" --unread | wc -l)
  if [ "$unread" -ne 0 ]; then echo "[parity] FAILED: converted entries leave the unread list" >&2; exit 1; fi
  # OPML round trip: export then reimport into a fresh database
  opml=$($BIN --db "$DB" feed export-opml)
  need "$opml" "Parity Feed" "opml export contains feed"
  need "$opml" "xmlUrl" "opml export structure"
  OPML_FILE=$(mktemp /tmp/studium-feeds.XXXXXX.opml)
  echo "$opml" > "$OPML_FILE"
  DB3=$(mktemp /tmp/studium-parity-opml.XXXXXX.db)
  out=$($BIN --db "$DB3" feed import-opml "$OPML_FILE")
  need "$out" "Imported 1 subscriptions" "opml import subscribes"
  rm -f "$DB3" "$DB3-shm" "$DB3-wal" "$OPML_FILE"
  kill "$FEED_SERVER_PID" 2>/dev/null || true
  wait "$FEED_SERVER_PID" 2>/dev/null || true
  rm -rf "$FEED_DIR"
fi

# --- sync against a live protocol server ---
if command -v python3 >/dev/null 2>&1; then
  python3 scripts/mock-sync-server.py 18934 >/dev/null 2>&1 &
  SYNC_SERVER_PID=$!
  wait_port 18934
  out=$($BIN --db "$DB" sync --server http://127.0.0.1:18934 --user 1)
  need "$out" "Sync complete" "sync cycle runs"
  # second cycle pushes nothing (dirty flags cleared) but still completes
  out=$($BIN --db "$DB" sync --server http://127.0.0.1:18934 --user 1)
  need "$out" "pushed 0 items" "second sync pushes nothing"
  # a fresh database pulls what the first one pushed
  SYNC_DIR=$(mktemp -d /tmp/studium-parity-sync.XXXXXX)
  DB2="$SYNC_DIR/fresh.db"
  out=$($BIN --db "$DB2" sync --server http://127.0.0.1:18934 --user 1)
  if grep -qF "pulled 0 items" <<<"$out"; then echo "[parity] FAILED: fresh database pulled nothing" >&2; echo "$out" >&2; exit 1; fi
  need "$out" "Sync complete" "pull cycle runs"
  # attachment file payloads upload from the first client and download to the fresh one
  if [ -d "$SYNC_DIR/synced-files" ] && [ -n "$(ls -A "$SYNC_DIR/synced-files" 2>/dev/null)" ]; then
    echo "[parity] ok: attachment file payload round-tripped through sync"
  else
    echo "[parity] FAILED: no synced attachment files downloaded" >&2; exit 1
  fi
  rm -rf "$SYNC_DIR"
  kill "$SYNC_SERVER_PID" 2>/dev/null || true
  wait "$SYNC_SERVER_PID" 2>/dev/null || true
fi

echo "[parity] PASS"
