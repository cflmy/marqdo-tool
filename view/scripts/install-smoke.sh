#!/usr/bin/env bash
# Install the built bundle with a frozen marqdo CLI into an isolated tool home,
# then prove the command is served by this program (not by the Core).
#
# The frozen CLI is the current versionless Tool baseline: it injects
# MARQDO_BIN only. There is no tool API revision variable and no legacy
# MARQDO_PROTOCOL_* negotiation variable.
#
# Usage: MARQDO_BIN=/abs/path/marqdo scripts/install-smoke.sh [tool.json]
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
manifest="${1:-$repo_root/dist/marqdo-view/tool.json}"

: "${MARQDO_BIN:?set MARQDO_BIN to the frozen marqdo binary}"

if [[ ! -x "$MARQDO_BIN" ]]; then
  echo "error: MARQDO_BIN is not executable: $MARQDO_BIN" >&2
  exit 1
fi
before="$(sha256sum "$MARQDO_BIN" | cut -d' ' -f1)"

# The packaged manifest must declare the current versionless contracts.
python3 - "$manifest" <<'PY'
import json
import sys

tool = json.load(open(sys.argv[1]))
assert tool["schema"] == "marqdo.cli-tool", tool
for retired in ("schema_version", "api_revision", "generation", "compatibility"):
    assert retired not in tool, f"retired {retired} member present"
requires = tool["requires"]
assert set(requires) == {"protocols"}, requires
protocols = requires["protocols"]
assert set(protocols) == {"marqdo.analysis", "marqdo.observation"}, protocols
for identity, capability in protocols.items():
    features = capability.get("features", [])
    assert features == sorted(set(features)), (identity, features)
print("manifest: PASS (versionless marqdo.analysis + marqdo.observation capabilities)")
PY

mkdir -p "$repo_root/dist"
tool_home="$(mktemp -d "$repo_root/dist/smoke-tool-home.XXXXXX")"
cleanup() {
  rm -rf "$tool_home"
}
trap cleanup EXIT

export MARQDO_TOOL_HOME="$tool_home"
"$MARQDO_BIN" tool install "$manifest" >/dev/null
"$MARQDO_BIN" tool list | grep -q '^view '
help="$("$MARQDO_BIN" view --help)"
grep -q 'marqdo-view' <<<"$help"
grep -q 'export' <<<"$help"
grep -q 'verify' <<<"$help"
version="$("$MARQDO_BIN" view --version)"
grep -q 'marqdo-view' <<<"$version"

# Prove the current dispatch environment contract: the CLI injects
# MARQDO_API_REVISION=1 (and MARQDO_BIN), never the retired negotiation vars.
probe_dir="$tool_home/probe"
mkdir -p "$probe_dir/bin"
cat >"$probe_dir/bin/api-probe" <<'PROBE'
#!/usr/bin/env bash
printf 'MARQDO_API_REVISION=%s\n' "${MARQDO_API_REVISION:-<unset>}"
printf 'MARQDO_BIN=%s\n' "${MARQDO_BIN:-<unset>}"
printf 'retired=%s\n' "${MARQDO_PROTOCOL_ANALYSIS:-}${MARQDO_PROTOCOL_TRACE:-}${MARQDO_TOOL_PROTOCOL:-}"
PROBE
chmod 755 "$probe_dir/bin/api-probe"
cat >"$probe_dir/tool.json" <<'PROBE_JSON'
{
  "schema": "marqdo.cli-tool",
  "name": "api-probe",
  "version": "0.0.1",
  "command": "api-probe",
  "entrypoint": "bin/api-probe",
  "requires": {}
}
PROBE_JSON
"$MARQDO_BIN" tool install "$probe_dir/tool.json" >/dev/null
probe="$("$MARQDO_BIN" api-probe)"
grep -qx 'MARQDO_API_REVISION=<unset>' <<<"$probe"
grep -q '^MARQDO_BIN=/' <<<"$probe"
grep -qx 'retired=' <<<"$probe"
"$MARQDO_BIN" tool remove api-probe >/dev/null

after="$(sha256sum "$MARQDO_BIN" | cut -d' ' -f1)"
if [[ "$before" != "$after" ]]; then
  echo "error: frozen core binary changed during install smoke test" >&2
  exit 1
fi

echo "install-smoke: PASS (view installed/dispatched, no api revision injected, core sha256 $before unchanged, tool home $tool_home)"
