#!/bin/sh
# Thin wrapper around the deterministic Python packager.
#
#   SOURCE_SHA=<40-hex> scripts/package-release.sh [--out-dir dist]
#
# Requires a clean tree matching HEAD, a locked release build in
# target/release/marqdo-knowledge and the version declared in Cargo.toml.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
SOURCE_SHA=${SOURCE_SHA:-$(git -C "$ROOT" rev-parse HEAD)}
OUT_DIR=${OUT_DIR:-dist}
python3 "$ROOT/tools/release/package.py" \
    --source-sha "$SOURCE_SHA" \
    --version "$VERSION" \
    --out-dir "$OUT_DIR"
