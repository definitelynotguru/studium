#!/usr/bin/env bash
set -euo pipefail

# Downloads the Windows x64 PDFium build matching pdfium-render 0.9.7's
# pdfium_latest feature. Runs in Git Bash on Windows; Linux and macOS
# development machines use scripts/fetch-pdfium.sh instead.
version=8179
archive_sha256=836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6
dll_sha256=b9324fe77556753e24443b8ff1d03b39a3aa01ccd6e56e7debb82922438e8965
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target="$root/vendor/pdfium/win-x64"

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) ;;
  *)
    echo "this bootstrap script installs the Windows x64 PDFium DLL; run it from Git Bash on Windows" >&2
    exit 1
    ;;
esac
case "$(uname -m)" in
  x86_64|amd64) ;;
  *)
    echo "this bootstrap script installs the Windows x64 PDFium DLL; this machine is $(uname -m)" >&2
    exit 1
    ;;
esac

mkdir -p "$target"
archive="$target/pdfium-win-x64.tgz"
url="https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/${version}/pdfium-win-x64.tgz"
curl -L --fail --silent --show-error "$url" -o "$archive"
echo "${archive_sha256}  $archive" | sha256sum --check --status
rm -rf "$target/extract"
mkdir -p "$target/extract"
tar xzf "$archive" -C "$target/extract"
mkdir -p "$target/bin"
cp "$target/extract/bin/pdfium.dll" "$target/bin/pdfium.dll"
echo "${dll_sha256}  $target/bin/pdfium.dll" | sha256sum --check --status
cp "$target/extract/LICENSE" "$target/PDFIUM-LICENSE"
cat "$target/extract/VERSION" > "$target/VERSION"
rm -rf "$target/extract" "$archive"
echo "PDFium ${version} installed at $target/bin/pdfium.dll"
