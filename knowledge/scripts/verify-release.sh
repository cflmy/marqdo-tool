#!/bin/sh
# Thin wrapper around the cold-install smoke test.
#
#   MARQDO_BIN=/path/to/marqdo scripts/verify-release.sh [ARCHIVE]
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
MARQDO=${MARQDO_BIN:?set MARQDO_BIN to the core marqdo binary}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
TARGET=${TARGET:-x86_64-unknown-linux-gnu}
ARCHIVE=${1:-"$ROOT/dist/marqdo-knowledge-$VERSION-$TARGET.tar.gz"}
MARQDO_BIN="$MARQDO" python3 "$ROOT/tools/release/smoke.py" \
    --archive "$ARCHIVE" \
    --evidence-out "$ROOT/dist/smoke-evidence.json"
