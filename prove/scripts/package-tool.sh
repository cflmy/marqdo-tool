#!/bin/sh
# Assemble the installable Marqdo CLI Tool bundle for `marqdo tool install`.
#
# The bundle contains the executable, the tool manifest and the pinned Lean
# backend project. The Lean toolchain/Mathlib build is a *prerequisite* because
# shipping a multi-gigabyte toolchain inside every tool bundle would duplicate
# the fixed environment; see README.md §Fixed backend for the pinned setup.
set -eu

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
out=${1:-"$repo_root/dist/marqdo-prove-tool"}

python3 - "$repo_root/tool.json" <<'PYCHECK'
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

export MARQDO_BUILD_SOURCE_SHA=$(git -C "$repo_root" rev-parse HEAD)
cargo test --locked --manifest-path "$repo_root/Cargo.toml"
cargo build --release --locked --manifest-path "$repo_root/Cargo.toml"

rm -rf "$out"
mkdir -p "$out/bin" "$out/lean"
cp "$repo_root/target/release/marqdo-prove" "$out/bin/marqdo-prove"
cp "$repo_root/tool.json" "$out/tool.json"
cp -R "$repo_root/lean/MarqdoProof" "$out/lean/"
cp "$repo_root/lean/MarqdoProof.lean" "$out/lean/"
cp -R "$repo_root/lean/skill-proof" "$out/lean/"
cp "$repo_root/lean/lakefile.toml" "$out/lean/"
cp "$repo_root/lean/lake-manifest.json" "$out/lean/"
cp "$repo_root/lean/lean-toolchain" "$out/lean/"
echo "bundle assembled at $out"
echo "install with: marqdo tool install $out/tool.json"

"$repo_root/scripts/check-proof-library.sh"

if [ -n "${MARQDO_BIN:-}" ]; then
  home="$repo_root/.tmp/validation-tool-home"
  rm -rf "$home"
  mkdir -p "$home"
  MARQDO_TOOL_HOME="$home" "$MARQDO_BIN" tool install "$out/tool.json"
  MARQDO_TOOL_HOME="$home" "$MARQDO_BIN" tool list >/dev/null
  MARQDO_TOOL_HOME="$home" "$MARQDO_BIN" prove --build-info >/dev/null
  MARQDO_TOOL_HOME="$home" "$MARQDO_BIN" prove library --json >/dev/null
  if [ -f "$repo_root/examples/approval.mq.md" ]; then
    MARQDO_TOOL_HOME="$home" "$MARQDO_BIN" prove skill "$repo_root/examples/approval.mq.md" --json >/dev/null
  fi
  MARQDO_TOOL_HOME="$home" "$MARQDO_BIN" tool remove prove
  rm -rf "$home"
  printf 'tool install/dispatch/remove: PASS\n'
else
  printf 'tool install/dispatch/remove: UNVERIFIED (MARQDO_BIN not set)\n'
fi
