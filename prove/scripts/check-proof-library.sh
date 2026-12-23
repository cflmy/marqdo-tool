#!/bin/sh
# Verify embedded zero-Mathlib proof library sources match lean/skill-proof/*.lean,
# print their SHA-256 digests, and optionally compile all three with `lean -o`.
# Usage: scripts/check-proof-library.sh [LEAN_BIN]
set -eu

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$repo_root"

LEAN_BIN="${1:-${MARQDO_PROOF_LEAN:-lean}}"
LIB_DIR="lean/skill-proof"
DRIVER="src/skill/driver.rs"

for name in MarqdoProof.lean MarqdoModularProof.lean MarqdoEffects.lean; do
  path="$LIB_DIR/$name"
  if [ ! -f "$path" ]; then
    echo "error: missing proof library file $path" >&2
    exit 1
  fi
  if [ -f "$DRIVER" ]; then
    if ! grep -q "include_str!(\"../../lean/skill-proof/$name\")" "$DRIVER"; then
      echo "error: $DRIVER does not embed $path via include_str!" >&2
      exit 1
    fi
  fi
  if command -v sha256sum >/dev/null 2>&1; then
    sha=$(sha256sum "$path" | cut -d' ' -f1)
  else
    sha=$(shasum -a 256 "$path" | cut -d' ' -f1)
  fi
  echo "$name sha256: $sha"
done

if command -v "$LEAN_BIN" >/dev/null 2>&1; then
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  for name in MarqdoProof.lean MarqdoModularProof.lean MarqdoEffects.lean; do
    cp "$LIB_DIR/$name" "$tmp/$name"
    stem="${name%.lean}"
    if ! output=$(cd "$tmp" && "$LEAN_BIN" -o "$stem.olean" "$name" 2>&1); then
      echo "error: $name failed to compile with $LEAN_BIN" >&2
      echo "$output" >&2
      exit 1
    fi
    if [ -n "$output" ]; then
      echo "error: $name produced warnings/output with $LEAN_BIN:" >&2
      echo "$output" >&2
      exit 1
    fi
    echo "$name compiles cleanly with $LEAN_BIN"
  done
else
  echo "UNVERIFIED: $LEAN_BIN not found; skipped Lean compilation check"
fi
