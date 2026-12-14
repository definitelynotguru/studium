#!/usr/bin/env bash
# Validation gate: fmt, tests, parity, whitespace, forbidden scan.
# Exits nonzero if anything fails — chain pushes behind this.
set -euo pipefail
cd "$(dirname "$0")/.."
export STUDIUM_PDFIUM_LIBRARY=$PWD/vendor/pdfium/linux-x64/lib/libpdfium.so
cargo fmt --all
# Check the compiler/test exit status directly. Piping into grep hides it.
test_log=$(mktemp)
if ! cargo test --workspace 2>&1 | tee "$test_log"; then
    echo "TESTS FAILED (cargo exited nonzero)"
    rm -f "$test_log"
    exit 1
fi
if grep -E "test result: FAILED|^error(\[|:)" "$test_log"; then
    echo "TESTS FAILED (failure text in output)"
    rm -f "$test_log"
    exit 1
fi
rm -f "$test_log"
echo tests-ok
if ! bash scripts/parity-check.sh >/tmp/studium-parity-gate.log 2>&1; then
    echo "PARITY FAILED — see /tmp/studium-parity-gate.log"
    tail -30 /tmp/studium-parity-gate.log
    exit 1
fi
echo parity-ok
git diff --check || exit 1
echo diff-ok
if grep -RIn --exclude-dir=target --exclude-dir=.git --exclude=gate.sh -i zotero . >/dev/null 2>&1; then
    echo "FORBIDDEN NAME FOUND"
    exit 1
fi
echo scan-clean
