#!/usr/bin/env bash
# G12: current documentation must describe the versionless protocol baseline.
# Historical sections may name retired members only when they are explicitly
# marked as historical/superseded; they are never rewritten by this gate.
#
# Checked files: README.md, COMPATIBILITY.md, docs/STATUS.md, docs/ACCEPTANCE.md,
# CHANGELOG.md.
#
# Usage: scripts/check-docs.sh
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

fail=0
hit() {
  printf 'FAIL[%s] %s\n' "$1" "$2"
  fail=1
}

baseline='3\.1\.1-beta\.1'
historical='历史|historical|superseded|被取代|0\.3\.0|rc\.6|retired|退役'
retired_member='api_revision|MARQDO_API_REVISION|schema_version'

for file in README.md COMPATIBILITY.md docs/STATUS.md; do
  [[ -f "$file" ]] || { hit "missing doc" "$file"; continue; }
  grep -q 'marqdo\.analysis' "$file" || hit "contract drift" "$file: no marqdo.analysis baseline"
  grep -qE "$baseline" "$file" || hit "version drift" "$file: no current View 3.1.1-beta.1"
done

for file in README.md COMPATIBILITY.md docs/STATUS.md docs/ACCEPTANCE.md; do
  [[ -f "$file" ]] || { hit "missing doc" "$file"; continue; }
  while IFS=: read -r line text; do
    [[ -z "$line" ]] && continue
    # Historical text, explicit absence statements, negative tests and View's
    # own record formats may name a retired member.
    if grep -qE "$historical" <<<"$text"; then continue; fi
    if grep -qE 'there is no|无版本|不注入|不读取|不尝试|拒绝|负例|negative|view\.acceptance|view-config|view-run-events' <<<"$text"; then continue; fi
    hit "retired member as current capability" "$file:$line: $text"
  done < <(grep -nE "$retired_member" "$file" || true)
done

grep -q 'marqdo\.observation' COMPATIBILITY.md || hit "contract drift" "COMPATIBILITY.md: no marqdo.observation row"
grep -q 'requires\.protocols' COMPATIBILITY.md || hit "contract drift" "COMPATIBILITY.md: no requires.protocols row"
grep -q '>=3\.1\.1-beta\.2,<4\.0\.0' COMPATIBILITY.md \
  || hit "product range drift" "COMPATIBILITY.md: expected >=3.1.1-beta.2,<4.0.0"

grep -q '^## 3\.1\.1-beta\.1' CHANGELOG.md \
  || hit "CHANGELOG current entry" "CHANGELOG.md: no 3.1.1-beta.1 entry"

if [[ "$fail" -ne 0 ]]; then
  cat >&2 <<'EOF'

check-docs: FAIL
  Update the current docs to the versionless baseline:
    * static: `check --emit` produces `marqdo.analysis` with no version member;
    * runtime: `marqdo.observation` JSONL / atomic snapshot with no version member;
    * Tool: `marqdo.cli-tool` with `requires.protocols`, no api revision;
    * product range >=3.1.1-beta.2,<4.0.0.
  Retired members are allowed only in explicitly historical/superseded text.
EOF
  exit 1
fi

echo "check-docs: PASS (README/COMPATIBILITY/STATUS/ACCEPTANCE/CHANGELOG describe the versionless baseline)"
