# CI/CD for marqdo-knowledge

GitHub Actions is the only authoritative build, test, release and artifact
platform. Woodpecker and the internal Gitea CI are retired for this line; they
must not be used as release gates. Internal Gitea remains the source and merge
authority.

Configurations:

- `.github/workflows/ci.yml` — component checks on push, pull request and
  manual dispatch; a tag run builds the deterministic Linux archive.
- `scripts/ci.sh` — the same lanes locally (`test`, `minimum`, `core`,
  `release`, `all`).
- `tools/release/package.py` — deterministic archive, `SOURCE_SHA`,
  `FILES.sha256`, `RELEASE_INFO.json`, SHA-256 sidecar.
- `tools/release/smoke.py` — checksum/manifest/version verification and cold
  install in an isolated `MARQDO_TOOL_HOME` (install, help, compile/query/check,
  remove; writes `dist/smoke-evidence.json`).
- `tools/ci/test_release_metadata.py` — version/fact consistency gate.
- `scripts/package-release.sh` / `scripts/verify-release.sh` — thin wrappers for
  the Python tooling.

## Pinned core boundary

The current candidate is verified against CLI `3.1.1-beta.3`, public source
`92d7829e23001acdae9e6896f95cdc9101db55f5`. The local core lane uses an
explicit `MARQDO_BIN`; it does not scan `PATH` for a guessed binary. The
committed Analysis fixtures under `tests/fixtures/analysis/` remain the offline
contract evidence; regenerating them requires recording the producing CLI
identity.

The minimum supported Rust is 1.89 (`rust-version` in `Cargo.toml`).

## Gates executed by CI

| Gate | Command |
|---|---|
| release metadata consistency | `python3 tools/ci/test_release_metadata.py` |
| formatting | `cargo fmt --all -- --check` |
| lints | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| unit + integration tests | `cargo test --workspace --locked` |
| real core CLI boundary | `MARQDO_TEST_BIN=<real core> cargo test --workspace --locked` |
| minimum Rust | `cargo +1.89 check --locked --workspace --all-targets` |
| release build | `cargo build --release --locked` |
| deterministic package + cold install | `tools/release/package.py ... && tools/release/smoke.py --archive ...` |

A green local run is evidence for the executed gates only. It is not a
substitute for the public GitHub Actions run for the exact release commit.

## Platform scope and publication

- The local/tagged `ci.yml` archive is Linux x86_64. Windows x86_64 and macOS
  arm64 artifacts require the public platform matrix and are **NOT RUN** until
  that matrix succeeds for the exact candidate.
- Public release publication is performed by the governed Tool release workflow
  in `cflmy/marqdo-tool` with `component=knowledge` and `publish=true`. The tag
  is `<component>-v<version>` at the frozen public commit; assets are read back
  anonymously after publication.
- Gitee mirrors the same tag and bytes through the root `mirror.yml`; object
  storage and the root/website index are separate synchronization facts.
- Do not create a local tag or GitHub Release as a substitute. Without a real
  public workflow run and anonymous read-back, the candidate remains
  `UNVERIFIED`.

## Not gated by CI (explicit non-claims)

- Real-model semantic quality benchmark (§8.3/§16) — needs a pinned model and
  weights, not available to this repository's CI.
- Retrieval/performance benchmarks (§16) — need a frozen multi-domain dataset
  and reference hardware.
- Windows/macOS native builds in this local environment — the local candidate is
  Linux x86_64 only.
- Upstream batch `--documents` Analysis interface (U01) — the pinned core
  exposes per-entry `check --emit`; this beta invokes it per entry.
- Incremental write-volume benchmark.

These are recorded as NOT RUN in [`STATUS.md`](STATUS.md). A green pipeline is
evidence for the executed gates only; it is not evidence for those items.

## Local reproduction

```sh
# Fast lane
scripts/ci.sh test
# MSRV lane (installs 1.89 through rustup when absent)
scripts/ci.sh minimum
# Real Analysis lane: use an existing built core, or clone/build the pin
MARQDO_BIN=/path/to/marqdo scripts/ci.sh core
# Full release lane (build, package, cold-install smoke)
MARQDO_BIN=/path/to/marqdo scripts/ci.sh release
```

The release archive records `SOURCE_SHA`, `RELEASE_INFO.json` (version,
channel, target, contract identities, core baseline, rustc/cargo) and the
archive SHA-256. Checksums are integrity evidence, not publisher authentication.
