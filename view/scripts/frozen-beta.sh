#!/usr/bin/env bash
# Identity of the released CLI used by the marqdo-view acceptance gate.
#
# The pinned release is the current public-contract baseline:
#   marqdo 3.1.1-beta.2 (versionless marqdo.analysis / marqdo.observation, ADR-0077)
# The script only downloads, unpacks and verifies the official archive; it never
# rebuilds or modifies the CLI.
set -euo pipefail

version=${VIEW_CLI_VERSION:-3.1.1-beta.2}
source_sha=${VIEW_CLI_SOURCE_SHA:-97fc603da8cb0fa4bd62a161ba7e869331c89102}
binary_sha=${VIEW_CLI_BINARY_SHA256:-d69e37c95a24bb38a0264746697d930581e15e4e8db7ecee7804348bd17fb674}
archive_sha=${VIEW_CLI_ARCHIVE_SHA256-8d1f903441c19857b295e9ee0b6e20df777d8d549ef2183e2af6054bcccb4567}
worker_sha=${VIEW_CLI_WORKER_SHA256:-f35161f99e205fedb2a645d50dada3bcca926d0697c6a6d7cf26096a4b2d1974}
stdlib_manifest_sha=${VIEW_STDLIB_MANIFEST_SHA256:-bc73a1195851e2c0414211c031cffa5c124ee81f4aa5258904b0576eb0c7e627}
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
