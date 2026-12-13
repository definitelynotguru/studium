#!/usr/bin/env bash
# Validation gate: fmt, tests, parity, whitespace, forbidden scan.
# Exits nonzero if anything fails — chain pushes behind this.
set -e
cd "$(dirname "$0")/.."
export STUDIUM_PDFIUM_LIBRARY=$PWD/vendor/pdfium/linux-x64/lib/libpdfium.so
cargo fmt --all
if cargo test --workspace 2>&1 | grep -E "test result: FAILED|failures:|^error(\[|:)"; then
    echo "TESTS FAILED"
    exit 1
fi
echo tests-ok
bash scripts/parity-check.sh >/dev/null 2>&1 || { echo "PARITY FAILED"; exit 1; }
echo parity-ok
git diff --check || exit 1
echo diff-ok
if grep -RIn --exclude-dir=target --exclude-dir=.git --exclude=gate.sh -i zotero . >/dev/null 2>&1; then
    echo "FORBIDDEN NAME FOUND"
    exit 1
fi
echo scan-clean
