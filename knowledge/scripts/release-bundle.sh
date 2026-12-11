#!/bin/sh
# Build this Tool's release bundle and archive it as deterministic tar.gz + zip
# through the single ecosystem release implementation (marqdo#110).
set -eu
KIT=${1:?usage: scripts/release-bundle.sh KIT_DIRECTORY}
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
test -n "$VERSION"
OUT="$ROOT/dist/release"
rm -rf "$OUT"
mkdir -p "$OUT"
cargo build --release --locked --manifest-path "$ROOT/Cargo.toml"
( cd "$ROOT" && SOURCE_SHA="$(git rev-parse HEAD)" OUT_DIR="$ROOT/dist/knowledge-package" sh scripts/package-release.sh >/dev/null )
PACKAGE=$(find "$ROOT/dist/knowledge-package" -maxdepth 1 -name '*.tar.gz' -print -quit)
test -n "$PACKAGE"
EXTRACT=$(mktemp -d)
tar -xzf "$PACKAGE" -C "$EXTRACT"
BUNDLE=$(find "$EXTRACT" -mindepth 1 -maxdepth 1 -type d -print -quit)
test -n "$BUNDLE"
python3 "$KIT/release.py" archive-dir \
  --input "$BUNDLE" \
  --name "marqdo-knowledge-$VERSION-x86_64-unknown-linux-gnu" \
  --output-dir "$OUT"
