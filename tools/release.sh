#!/usr/bin/env bash
# Build and check every NIRUCHESS release asset locally (no CI artifacts):
#
#   tools/release.sh [OUTDIR]          default OUTDIR: dist
#
# - Linux x86_64 in a Debian 12 container (rust:1-bookworm), so the program
#   needs glibc 2.36 at most and runs on Debian 12 and 13, Arch and Void;
# - Windows x86_64 with mingw-w64 (x86_64-pc-windows-gnu), statically linked
#   against the C runtime.
#
# OUTDIR/release gets the assets to upload: the program and its files under
# flat names (niruchess, niruchess.desktop, niruchess.svg) with the nirux-app
# descriptor (what NIRUX stages as an app), the standalone Linux tarball and
# its .sha256, the Windows zip, and SHA256SUMS over all of them. nirurel
# seal (on the control host) adds zstd copies and signs SHA256SUMS.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
NAME=niruchess
OUT="${1:-dist}"
GLIBC_MAX=2.36
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[[ -n $VERSION ]] || { echo "release: no version in Cargo.toml" >&2; exit 1; }
grep -q "^## $VERSION " CHANGELOG.md || { echo "release: CHANGELOG.md has no entry for $VERSION" >&2; exit 1; }
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}"
rm -rf "$OUT"
mkdir -p "$OUT/release"

echo "release: Linux build in rust:1-bookworm"
mkdir -p target/bookworm-cargo
docker run --rm -v "$ROOT":/src -w /src -e CARGO_HOME=/src/target/bookworm-cargo rust:1-bookworm bash -c "
  set -e
  apt-get update -qq >/dev/null
  apt-get install -y -qq libasound2-dev libx11-dev libx11-xcb-dev pkg-config >/dev/null
  cargo build --release --locked --target-dir target/bookworm
  chown -R $(id -u):$(id -g) target"
lin=target/bookworm/release/$NAME
floor=$(objdump -T "$lin" | grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -V | tail -1)
[[ $(printf '%s\n%s\n' "$floor" "$GLIBC_MAX" | sort -V | tail -1) == "$GLIBC_MAX" ]] ||
  { echo "release: needs glibc $floor, more than $GLIBC_MAX" >&2; exit 1; }
"$lin" --version | grep -qx "$NAME $VERSION" || { echo "release: --version is wrong" >&2; exit 1; }
echo "release: Linux program needs glibc $floor"

echo "release: Windows build"
cargo build --release --locked --target x86_64-pc-windows-gnu
exe=target/x86_64-pc-windows-gnu/release/$NAME.exe
if x86_64-w64-mingw32-objdump -p "$exe" | grep -qiE 'DLL Name: (libgcc|libstdc|libwinpthread)'; then
  echo "release: the Windows program needs a mingw runtime DLL" >&2
  exit 1
fi

r="$OUT/release"
install -m 755 "$lin" "$r/$NAME"
install -m 644 assets/$NAME.desktop assets/$NAME.svg nirux-app "$r/"

tarball() { # DIR NAME.tar.gz: a reproducible tarball of DIR
  tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH" \
    -C "$(dirname "$1")" -czf "$2" "$(basename "$1")"
}

base=$NAME-$VERSION-x86_64-linux
d="$OUT/$base"
mkdir -p "$d"
install -m 755 "$lin" install.sh "$d/"
install -m 644 assets/$NAME.desktop assets/$NAME.svg README.md LICENSE CHANGELOG.md "$d/"
tarball "$d" "$r/$base.tar.gz"
(cd "$r" && sha256sum "$base.tar.gz" > "$base.tar.gz.sha256")

wbase=$NAME-$VERSION-windows-x86_64
w="$OUT/$wbase"
mkdir -p "$w"
cp "$exe" "$w/$NAME.exe"
sed 's/$/\r/' docs/README-WINDOWS.txt > "$w/README.txt"
sed 's/$/\r/' LICENSE > "$w/LICENSE.txt"
find "$w" -exec touch -d "@$SOURCE_DATE_EPOCH" {} +
(cd "$OUT" && zip -q -X -r "release/$wbase.zip" "$wbase")

# Everything in release/ is listed in SHA256SUMS (flat names, sorted).
(cd "$r" && find . -maxdepth 1 -type f ! -name SHA256SUMS -printf '%f\n' | LC_ALL=C sort | xargs sha256sum > SHA256SUMS)
(cd "$r" && sha256sum -c --quiet SHA256SUMS)
# nirux-app names only files that are release assets.
while read -r kind src _; do
  case $kind in ''|'#'*|post|pkg|needs|gendesktop) continue ;; esac
  [[ -f $r/$src ]] || { echo "release: nirux-app names $src, which is not an asset" >&2; exit 1; }
done < nirux-app
echo "release: $r"
ls -la "$r"
cat "$r/SHA256SUMS"
