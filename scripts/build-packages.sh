#!/usr/bin/env bash
# Build the Linux release artifacts for Studium: a .deb, an AppImage, and a
# SHA256SUMS manifest. Expects `cargo build --release -p studium-app -p studium-cli`
# and scripts/fetch-pdfium.sh to have run first.
#
# The .deb is assembled with ar and tar so this works on any Linux build host,
# not only Debian ones. The AppImage toolchain is downloaded and checked
# against pinned hashes: a release tool must not be a rolling target.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="$(awk '/^\[workspace.package\]/{f=1} f && /^version = /{gsub(/[",]/,""); print $3; exit}' "$ROOT/Cargo.toml")"
VERSION="${VERSION:-0.1.0}"
PDFIUM="$ROOT/vendor/pdfium/linux-x64/lib/libpdfium.so"
PDFIUM_LICENSE="$ROOT/vendor/pdfium/linux-x64/PDFIUM-LICENSE"
OUT="$ROOT/dist"
STAGE="$OUT/stage"

for binary in studium studium-app; do
  if [ ! -x "$ROOT/target/release/$binary" ]; then
    echo "release binary missing: target/release/$binary" >&2
    echo "run cargo build --release -p studium-app -p studium-cli first" >&2
    exit 1
  fi
done
if [ ! -f "$PDFIUM" ]; then
  echo "pdfium missing: $PDFIUM (run scripts/fetch-pdfium.sh)" >&2
  exit 1
fi

rm -rf "$STAGE"
mkdir -p "$STAGE/usr/bin" "$STAGE/usr/lib" "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/icons/hicolor/256x256/apps" "$STAGE/usr/share/doc/studium"

install -m755 "$ROOT/target/release/studium" "$STAGE/usr/bin/studium"
install -m755 "$ROOT/target/release/studium-app" "$STAGE/usr/bin/studium-app"
install -m755 "$PDFIUM" "$STAGE/usr/lib/libpdfium.so"
install -m644 "$ROOT/packaging/studium.desktop" "$STAGE/usr/share/applications/studium.desktop"
install -m644 "$ROOT/packaging/icon.png" "$STAGE/usr/share/icons/hicolor/256x256/apps/studium.png"
install -m644 "$ROOT/LICENSE" "$STAGE/usr/share/doc/studium/LICENSE"
install -m644 "$PDFIUM_LICENSE" "$STAGE/usr/share/doc/studium/PDFIUM-LICENSE"
for notice in "$ROOT"/crates/studium-app/assets/fonts/OFL-*.txt; do
  install -m644 "$notice" "$STAGE/usr/share/doc/studium/"
done

# --- .deb -----------------------------------------------------------------
# Without dpkg-deb the archive is written directly: debian-binary, then the
# control and data tar members, all stored uncompressed inside ar.
DEBROOT="$OUT/deb/studium"
rm -rf "$OUT/deb"
mkdir -p "$DEBROOT/DEBIAN"
cp -a "$STAGE/." "$DEBROOT/"

installed_size="$(du -sk --exclude=DEBIAN "$DEBROOT" | cut -f1)"
cat > "$DEBROOT/DEBIAN/control" <<EOF
Package: studium
Version: $VERSION
Architecture: amd64
Maintainer: definitelynotguru <definitelynotguru@users.noreply.github.com>
Installed-Size: $installed_size
Section: misc
Priority: optional
Depends: libc6, libgcc-s1
Recommends: fonts-dejavu-core
Description: Local-first research workspace for collecting, reading, and citing
 Studium collects papers, reads them in an asynchronous PDF and EPUB reader,
 annotates them, connects them in a knowledge graph, and formats citations.
 It ships a desktop application, a studium command-line tool, and a localhost
 HTTP API over the same engine. PDFium is bundled.
EOF

(cd "$DEBROOT" && find . -path ./DEBIAN -prune -o -type f -print | sed 's|^\./||' | sort | xargs md5sum > DEBIAN/md5sums)
(cd "$DEBROOT" && tar --owner=0 --group=0 --numeric-owner -cf - --exclude=./DEBIAN . | gzip -9n > "$OUT/deb/data.tar.gz")
(cd "$DEBROOT/DEBIAN" && tar -cf - . | gzip -9n > "$OUT/deb/control.tar.gz")
: > "$OUT/deb/debian-binary"
printf '2.0\n' > "$OUT/deb/debian-binary"
DEB="$OUT/studium_${VERSION}_amd64.deb"
rm -f "$DEB"
(cd "$OUT/deb" && ar rc "$DEB" debian-binary control.tar.gz data.tar.gz)
echo "built $DEB"

# --- AppImage -------------------------------------------------------------
# appimagetool is itself an AppImage; extract-and-run covers hosts without FUSE.
APPIMAGETOOL_VERSION="1.9.1"
APPIMAGETOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
RUNTIME_VERSION="20251108"
RUNTIME_SHA256="2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"
APPIMAGETOOL="$OUT/appimagetool"

verify() {
  local file="$1" expected="$2"
  local actual
  actual="$(sha256sum "$file" | cut -d' ' -f1)"
  if [ "$actual" != "$expected" ]; then
    echo "checksum mismatch for $file: got $actual" >&2
    rm -f "$file"
    exit 1
  fi
}

if [ -x "$APPIMAGETOOL" ] && [ "$(sha256sum "$APPIMAGETOOL" | cut -d' ' -f1)" != "$APPIMAGETOOL_SHA256" ]; then
  rm -f "$APPIMAGETOOL"
fi
if [ ! -x "$APPIMAGETOOL" ]; then
  curl -fsSL -o "$APPIMAGETOOL" \
    "https://github.com/AppImage/appimagetool/releases/download/${APPIMAGETOOL_VERSION}/appimagetool-x86_64.AppImage"
  verify "$APPIMAGETOOL" "$APPIMAGETOOL_SHA256"
  chmod +x "$APPIMAGETOOL"
fi

RUNTIME="$OUT/runtime-x86_64"
if [ -f "$RUNTIME" ] && [ "$(sha256sum "$RUNTIME" | cut -d' ' -f1)" != "$RUNTIME_SHA256" ]; then
  rm -f "$RUNTIME"
fi
if [ ! -f "$RUNTIME" ]; then
  curl -fsSL -o "$RUNTIME" "https://github.com/AppImage/type2-runtime/releases/download/${RUNTIME_VERSION}/runtime-x86_64"
  verify "$RUNTIME" "$RUNTIME_SHA256"
fi

APPDIR="$OUT/Studium.AppDir"
rm -rf "$APPDIR"
cp -a "$STAGE" "$APPDIR"
install -m644 "$ROOT/packaging/studium.desktop" "$APPDIR/studium.desktop"
install -m644 "$ROOT/packaging/icon.png" "$APPDIR/studium.png"
cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
here="$(dirname "$(readlink -f "$0")")"
export LD_LIBRARY_PATH="$here/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
if [ -n "${1:-}" ]; then
  exec "$here/usr/bin/studium" "$@"
fi
exec "$here/usr/bin/studium-app"
EOF
chmod +x "$APPDIR/AppRun"

if "$APPIMAGETOOL" --appimage-extract-and-run --version >/dev/null 2>&1; then
  APPIMAGETOOL_CMD=("$APPIMAGETOOL" --appimage-extract-and-run)
else
  APPIMAGETOOL_CMD=("$APPIMAGETOOL")
fi
ARCH=x86_64 "${APPIMAGETOOL_CMD[@]}" --runtime-file "$RUNTIME" "$APPDIR" \
  "$OUT/Studium-${VERSION}-x86_64.AppImage"
echo "built $OUT/Studium-${VERSION}-x86_64.AppImage"

(cd "$OUT" && sha256sum "studium_${VERSION}_amd64.deb" "Studium-${VERSION}-x86_64.AppImage" > SHA256SUMS.txt)
echo "built $OUT/SHA256SUMS.txt"
