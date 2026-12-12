#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

echo "[parity] running workspace tests"
cargo test --workspace --quiet

echo "[parity] building CLI"
cargo build -p studium-cli --quiet
BIN="$ROOT/target/debug/studium"
DB=$(mktemp /tmp/studium-parity.XXXXXX.db)
trap 'rm -f "$DB" "$DB-shm" "$DB-wal"' EXIT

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
search=$($BIN --db "$DB" search memory)
need "$search" "Memory safety" "full-text metadata search"

step "collections are non-owning membership views"
collection=$($BIN --db "$DB" collection create "Systems")
collection_id=$(cut -f1 <<<"$collection")
$BIN --db "$DB" collection add "$collection_id" "$item_id" >/dev/null
collection_items=$($BIN --db "$DB" collection items "$collection_id")
need "$collection_items" "$item_id" "collection membership"
collections=$($BIN --db "$DB" collection list)
need "$collections" "Systems" "collection listing"

step "notes attach to items without replacing them"
$BIN --db "$DB" note create "$item_id" --title "Evidence" --text "Important note body" >/dev/null
notes=$($BIN --db "$DB" note list "$item_id")
need "$notes" "Important note body" "note round trip"

step "research workspace questions, hypotheses, evidence, and queue"
workspace=$($BIN --db "$DB" workspace create "Memory safety review")
workspace_id=$(cut -f1 <<<"$workspace")
$BIN --db "$DB" workspace question "$workspace_id" "Which mitigations compose?" >/dev/null
$BIN --db "$DB" workspace hypothesis "$workspace_id" "Isolation reduces exploitation" --confidence 70 >/dev/null
$BIN --db "$DB" workspace evidence "$workspace_id" 0 "$item_id" >/dev/null
$BIN --db "$DB" workspace enqueue "$workspace_id" "$item_id" --status reading >/dev/null
workspace_show=$($BIN --db "$DB" workspace show "$workspace_id")
need "$workspace_show" "Which mitigations compose?" "research question persistence"
need "$workspace_show" "Isolation reduces exploitation" "hypothesis persistence"
need "$workspace_show" "Memory safety in systems research" "queue/evidence item visibility"

step "citations and exports use the same item model"
citation=$($BIN --db "$DB" cite --style apa "$item_id")
need "$citation" "Memory safety" "APA citation smoke check"
exported=$($BIN --db "$DB" export --format json)
need "$exported" "Memory safety in systems research" "JSON export"

step "trash excludes items from search and restore brings them back"
$BIN --db "$DB" item trash "$item_id" >/dev/null
trashed_search=$($BIN --db "$DB" search memory || true)
need_not "$trashed_search" "Memory safety" "trashed item search exclusion"
$BIN --db "$DB" item restore "$item_id" >/dev/null
restored_search=$($BIN --db "$DB" search memory)
need "$restored_search" "Memory safety" "restored item search inclusion"

if [[ -f "$ROOT/vendor/pdfium/linux-x64/lib/libpdfium.so" ]]; then
  step "PDF import, extraction, indexing, and duplicate detection"
  export STUDIUM_PDFIUM_LIBRARY="$ROOT/vendor/pdfium/linux-x64/lib/libpdfium.so"
  import=$($BIN --db "$DB" import "$ROOT/crates/studium-pdf/tests/fixtures/text.pdf")
  need "$import" "imported=1" "PDF import"
  pdf_search=$($BIN --db "$DB" search "systems research" --json)
  need "$pdf_search" "text" "PDF extracted-text search"
  duplicate=$($BIN --db "$DB" import "$ROOT/crates/studium-pdf/tests/fixtures/text.pdf")
  need "$duplicate" "duplicates=1" "PDF duplicate detection"
else
  echo "[parity] skipping PDF import smoke check; vendor PDFium is not installed"
fi

echo "[parity] PASS"
