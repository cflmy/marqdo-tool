# Releasing marqdo-knowledge

This project is on the **beta** channel (`3.1.1-beta.N` on the current release line); current candidate `3.1.1-beta.3`. A beta release claims
only what the pipeline and recorded evidence establish. It does **not** claim
stable quality gates, and the development specification's §16 retrieval and
performance targets remain NOT RUN.

The procedure mirrors `cflmy/marqdo-cli` `docs/releasing.md`: freeze one release
SHA, run every gate on that exact SHA, build the archive from it, cold-install
that archive through a real core CLI, then tag. Never package a different
checkout.

## 1. Freeze the release SHA

1. `git status --porcelain` is clean, `Cargo.lock` is committed, all builds use
   `--locked`.
2. `Cargo.toml`, `packaging/tool.json` and `spec/knowledge.md` carry the same
   tool version (currently `3.1.1-beta.3`).
3. `CHANGELOG.md`, `docs/releases/<version>.md`, `docs/STATUS.md` and
   `docs/ci.md` describe the same facts. No "implemented" claim without a test
   or executed evidence; no NOT RUN item presented as passing.
4. The core CLI pin is unchanged or the Analysis fixtures were regenerated and
   re-validated against the new pin.

## 2. Gates on that SHA

```sh
scripts/ci.sh test                      # fmt, clippy -D warnings, locked tests
scripts/ci.sh minimum                   # Rust 1.89 MSRV check
MARQDO_BIN=/path/to/marqdo scripts/ci.sh core   # real Analysis boundary
cargo build --release --locked
```

GitHub Actions is the only authoritative build/test/release platform. A green
local run is not a substitute for the pipeline run recorded for the release
commit, and vice versa. The local candidate for `3.1.1-beta.3` ran these gates
against CLI `3.1.1-beta.3`; its publication status is recorded in
`docs/releases/3.1.1-beta.3.md` and is **UNVERIFIED** until a real public run
exists.

## 2.1 Multiple roots, scope files and Bundles

The candidate adds three contract-preserving capabilities that must be exercised
on the release SHA:

- `--exclude-from FILE` records the resolved globs in the same compile scope as
  `--exclude`; `check`/`query` replay that scope.
- A root containing several independent Marqdo project roots gets namespaced
  identities (`#scope=<path>`); documents stay root-relative.
- A published Bundle (`stdlib.json`, no `marqdo.yaml`) is analysed through a
  private temporary project root; source bytes are never modified.

## 3. Build and verify the archive

```sh
MARQDO_BIN=/path/to/marqdo scripts/ci.sh release
```

This runs the deterministic packager (`tools/release/package.py`: refuses a
dirty tree or mismatched `SOURCE_SHA`, emits
`dist/marqdo-knowledge-<version>-<target>.tar.gz`, `.sha256`, `FILES.sha256`,
`RELEASE_INFO.json`) and the smoke verifier (`tools/release/smoke.py`: checksum,
manifest, source SHA and version checks, then installs the archive into an
isolated `MARQDO_TOOL_HOME`, runs help/compile/query/check and removes the
tool). Two package runs from the same commit, binary and toolchain must produce
the same archive SHA-256.

Record the archive name and SHA-256 in the tag annotation and release page. Do
not commit build artifacts: `dist/` is ignored.

## 4. Tag and publish (beta, current policy)

Publishing is governed by [the release policy](../../../docs/RELEASE-POLICY.md):
the tag and release are created by GitHub Actions from the public source
projection, not by a local `git push --tags`. The public repository is
`cflmy/marqdo-tool`; knowledge lives under `knowledge/`.

1. Merge the candidate into `master` only after the public candidate CI and the
   internal required status (`github-actions/knowledge`) succeed.
2. Promote the exact gitlinks (knowledge -> Tool aggregate -> root), project
   `marqdo-tool` from the frozen root commit and let the public `main` CI pass.
3. Dispatch the public `release` workflow with `component=knowledge`, the
   version from `Cargo.toml`, the approved public CLI asset URL/SHA-256 from
   `scripts/public/approved-runtimes.json`, and `publish=false`. Verify the
   Linux, Windows and macOS build jobs plus the cold-install smoke.
4. Re-dispatch the same workflow with `publish=true` from the frozen public
   `main` commit. The publish job verifies the frozen assets, creates the
   `<component>-v<version>` tag at the dispatched commit, publishes the
   prerelease and reads every asset back anonymously. Tag and bytes are
   immutable; a changed tree requires a new version.
5. The root mirror workflow (protected Gitee environment) mirrors the same tag
   and bytes to Gitee; the Tool domain's public *source* remains GitHub-only.

Record the actual run/job ids, asset sizes and SHA-256 values in the responsible
GitHub Actions run and the internal Issue/PR comment; do not fabricate a tag,
release, asset or PASS.

## 5. Beta exit conditions for this repository

A beta release may be published with these documented gaps:

- real-model semantic quality and §16 retrieval/performance benchmarks NOT RUN;
- this local candidate is Linux x86_64 only; Windows/macOS require the public
  platform matrix and are NOT RUN until that run is recorded;
- upstream batch Analysis interface unavailable in the pinned core (per-entry
  Analysis is used);
- standard-library component modules still require the assembled Bundle when
  their imports cross component repositories;
- incremental compiles rewrite projection rows in one transaction (write-volume
  benchmark unmeasured);
- OKF bundle-root absolute links only have OKF semantics in `check --okf`;
- single-character CJK queries are bounded/truncated.

They must be published as limitations, never omitted. Stable promotion requires
the full acceptance matrix and quality/performance gates in the development
specification on the exact release SHA, plus independent consumer and cold
install evidence; this document does not authorize a stable release.
