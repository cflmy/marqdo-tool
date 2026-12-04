#!/usr/bin/env bash
# Identity of the released CLI used by the marqdo-view 0.3.0 acceptance gate.
#
# The pinned release is the current public-contract baseline:
#   marqdo 3.0.0-rc.6 (Analysis v3 / ADR-0069, Observation v1, CLI Tool revision 1)
# The script only downloads, unpacks and verifies the official archive; it never
# rebuilds or modifies the CLI.
set -euo pipefail

version=${VIEW_CLI_VERSION:-3.0.0-rc.6}
source_sha=${VIEW_CLI_SOURCE_SHA:-63776735e924ade279cdf59d5c733dc24bfdabbb}
binary_sha=${VIEW_CLI_BINARY_SHA256:-4f12e6b8a2edb327c0d9ab6165f74e8e88a01b05350527e3aade6f52d4f7a06c}
archive_sha=${VIEW_CLI_ARCHIVE_SHA256-8dc0b006302e03c23451b8ea9f8a0fcdae8bf67c80c546bee2434bf69755bfe3}
worker_sha=${VIEW_CLI_WORKER_SHA256:-aa9cbc0082674f3d21d6e6cd1ad3def41e08c07a147bbd24dd87f3d8a58b50fe}
stdlib_manifest_sha=${VIEW_STDLIB_MANIFEST_SHA256:-b7783cb5f32de7d7a1725354e8ae19f12a734bbd2992cf9ca084e6928b923305}
if [[ -v VIEW_CLI_VERSION || -v VIEW_CLI_SOURCE_SHA || -v VIEW_CLI_BINARY_SHA256 || -v VIEW_CLI_WORKER_SHA256 || -v VIEW_STDLIB_MANIFEST_SHA256 ]]; then
  [[ ${VIEW_CLI_VERSION:-} =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9.-]+)?$ &&
     ${VIEW_CLI_SOURCE_SHA:-} =~ ^[a-f0-9]{40}$ &&
     ${VIEW_CLI_BINARY_SHA256:-} =~ ^[a-f0-9]{64}$ &&
     ${VIEW_CLI_WORKER_SHA256:-} =~ ^[a-f0-9]{64}$ &&
     ${VIEW_STDLIB_MANIFEST_SHA256:-} =~ ^[a-f0-9]{64}$ ]] || {
    echo "error: incomplete View CLI candidate identity" >&2
    exit 2
  }
  archive_sha=${VIEW_CLI_ARCHIVE_SHA256:-}
fi
artifact="marqdo-$version-x86_64-unknown-linux-gnu"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

verify() {
  local binary="$1"
  local install
  install="$(dirname "$binary")"
  if [[ ! -f "$install/SOURCE_SHA" || "$(cat "$install/SOURCE_SHA")" != "$source_sha" ]]; then
    echo "error: expected the official marqdo $version installation ($source_sha)" >&2
    return 1
  fi
  "$root/verify-frozen-cli.sh" "$binary" -- "$binary_sha" >&2
  if [[ "$("$binary" --version)" != "marqdo $version" ]]; then
    echo "error: frozen marqdo version does not match $version" >&2
    return 1
  fi
  (
    cd "$install"
    printf '%s  %s\n' \
      "$worker_sha" marqdo-provider-worker \
      "$stdlib_manifest_sha" stdlib/stdlib.json | sha256sum --strict -c - >&2
  )
}

if [[ "${1:-}" == "metadata" && $# -eq 1 ]]; then
  case "$1" in
    metadata)
      printf 'version=%s\n' "$version"
      printf 'source_sha=%s\n' "$source_sha"
      printf 'binary_sha=%s\n' "$binary_sha"
      printf 'archive_sha=%s\n' "$archive_sha"
      printf 'artifact=%s\n' "$artifact"
      exit 0
      ;;
  esac
fi
if [[ $# != 2 ]]; then
  echo "usage: $0 fetch EMPTY_DIRECTORY | $0 verify /absolute/path/to/marqdo | $0 metadata" >&2
  exit 2
fi
case "$1" in
  fetch)
    if [[ -v VIEW_CLI_VERSION ]]; then
      echo "error: provide the frozen candidate installation directly" >&2
      exit 2
    fi
    mkdir -p "$2"
    destination="$(cd "$2" && pwd)"
    if [[ -n "$(ls -A "$destination")" ]]; then
      echo "error: frozen CLI destination must be empty: $destination" >&2
      exit 2
    fi
    archive="$destination/$artifact.tar.gz"
    curl -fsSL --retry 3 --connect-timeout 15 --max-time 90 \
      "https://github.com/cflmy/marqdo-cli/releases" -o "$archive"
    printf '%s  %s\n' "$archive_sha" "$archive" | sha256sum -c - >&2
    tar -xzf "$archive" -C "$destination"
    verify "$destination/$artifact/marqdo"
    printf '%s\n' "$destination/$artifact/marqdo"
    ;;
  verify)
    verify "$2"
    ;;
  *)
    echo "unknown frozen CLI operation: $1" >&2
    exit 2
    ;;
esac
