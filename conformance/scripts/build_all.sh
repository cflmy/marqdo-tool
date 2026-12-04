#!/usr/bin/env bash
# Build every native fixture for the host target and generate complete
# manifests. Requires: cc, git, python3 (Linux x86_64 glibc).
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
"$here/plugin/build.sh"
"$here/provider/build.sh"
"$here/kernel/build.sh"
echo "all native fixtures built"
