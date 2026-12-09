#!/bin/sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
DEST=${1:-"$ROOT/.cache/tool-bundle"}
export CARGO_HOME=${CARGO_HOME:-"$ROOT/.cache/cargo-home"}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$ROOT/.cache/marqdo-lint-release-target"}
export TMPDIR=${TMPDIR:-"$ROOT/.cache/tmp"}

mkdir -p "$TMPDIR" "$DEST/bin"
python3 - "$ROOT/tool.json" <<'PYCHECK'
import json, sys
value = json.load(open(sys.argv[1]))
assert value["schema"] == "marqdo.cli-tool"
for retired in ("schema_version", "api_revision", "generation"):
    assert retired not in value, retired
requires = value["requires"]
assert set(requires) == {"protocols"}, requires
protocols = requires["protocols"]
assert protocols, "a Tool must declare the capabilities it actually consumes"
for identity, capability in protocols.items():
    assert identity != "marqdo.cli-tool", "a Tool cannot depend on its own boundary"
    features = capability["features"]
    assert features == sorted(set(features)), (identity, features)
PYCHECK
cargo test --locked --manifest-path "$ROOT/Cargo.toml"
cargo build --locked --release --manifest-path "$ROOT/Cargo.toml"
install -m 755 "$CARGO_TARGET_DIR/release/marqdo-lint" "$DEST/bin/marqdo-lint"
cp "$ROOT/tool.json" "$DEST/tool.json"
sha256sum "$DEST/bin/marqdo-lint"
printf 'tool.json sha256: '
sha256sum "$DEST/tool.json" | awk '{print $1}'
printf 'Tool bundle: %s\n' "$DEST"

# Real Tool install / dispatch / remove against the provided CLI. CI supplies
# MARQDO_BIN from the approved runtime; a developer run without it skips this
# gate explicitly instead of pretending it passed.
if [ -n "${MARQDO_BIN:-}" ]; then
  home="$ROOT/.cache/validation-tool-home"
  rm -rf "$home"
  mkdir -p "$home"
  MARQDO_TOOL_HOME="$home" "$MARQDO_BIN" tool install "$DEST/tool.json"
  MARQDO_TOOL_HOME="$home" "$MARQDO_BIN" tool list >/dev/null
  MARQDO_TOOL_HOME="$home" "$MARQDO_BIN" lint --help >/dev/null
  MARQDO_TOOL_HOME="$home" "$MARQDO_BIN" tool remove lint
  rm -rf "$home"
  printf 'tool install/dispatch/remove: PASS\n'
else
  printf 'tool install/dispatch/remove: UNVERIFIED (MARQDO_BIN not set)\n'
fi
