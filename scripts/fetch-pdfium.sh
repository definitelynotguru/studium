#!/usr/bin/env bash
set -euo pipefail

# Downloads the PDFium build matching pdfium-render 0.9.7's pdfium_latest feature.
version=8179
sha256=2132a56ef078b6f27ba38849ac7ea13cac80f808e9f054dc5a8450075397a393
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target="$root/vendor/pdfium/linux-x64"

if [[ "$(uname -s)" != Linux || "$(uname -m)" != x86_64 ]]; then
  echo "this bootstrap script currently supports linux x86_64 development machines" >&2
  exit 1
fi

mkdir -p "$target"
archive="$target/pdfium-linux-x64.tgz"
url="https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/${version}/pdfium-linux-x64.tgz"
curl -L --fail --silent --show-error "$url" -o "$archive"
echo "${sha256}  $target/lib/libpdfium.so" > "$target/SHA256SUMS" 2>/dev/null || true
rm -rf "$target/extract"
mkdir -p "$target/extract"
tar xzf "$archive" -C "$target/extract"
mkdir -p "$target/lib"
cp "$target/extract/lib/libpdfium.so" "$target/lib/libpdfium.so"
echo "${sha256}  $target/lib/libpdfium.so" | sha256sum --check --status
cp "$target/extract/LICENSE" "$target/PDFIUM-LICENSE"
cat "$target/extract/VERSION" > "$target/VERSION"
rm -rf "$target/extract" "$archive"
echo "PDFium ${version} installed at $target/lib/libpdfium.so"
echo "export STUDIUM_PDFIUM_LIBRARY=$target/lib/libpdfium.so"
