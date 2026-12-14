# Status

Current candidate: [`3.1.1-beta.4`](releases/3.1.1-beta.4.md). The baseline below records beta.3.
Evidence-based: this file lists what the code does and what was actually
executed. Anything not listed as verified is **NOT RUN** and must not be claimed
as passing.

## Current baseline (2026-12-09)

| Item | Value |
| --- | --- |
| Knowledge version | `3.1.1-beta.3` (published beta baseline) |
| Upstream CLI | Marqdo `3.1.1-beta.3`, public source `92d7829e23001acdae9e6896f95cdc9101db55f5` |
| Analysis contract | `marqdo.analysis` with no protocol version; consumes `document_ast` and `function_signature` |
| Tool manifest | `requires.protocols` only; no `schema_version`, `api_revision` or `analysis` |
| Fixtures | `tests/fixtures/analysis/*.json` regenerated with the fixed beta.2 CLI; `retired/` holds fail-closed negatives |
| Executed gates | fmt/clippy/test + real-CLI core lane + package/cold-install; exact commands and counts in the component PR |

## Historical release state (superseded 2026-12-09)

> Historical note: the block below records the internal `0.1.0-beta` line. The
> current independent release line is `3.1.0-beta.N`; the latest published
> public prerelease before this candidate was `knowledge-v3.1.1-beta.2`
> (GitHub, 2026-12-11); the previous line was `knowledge-v3.1.1-beta.1`. Per-candidate and per-release evidence is recorded in
> the responsible Issue/PR and in `docs/releases/`, not duplicated here.

- Channel: **beta** (`0.1.0-beta.3`), Linux x86_64. Not a stable claim.
- Release: <https://github.com/cflmy/marqdo-tool/releases>
  (prerelease; tag commit `3edad237cfa92fc59822cfa13dd5480c3fac6532`; published
  archive SHA-256
  `feaa99701c01123c6eab3e804226dbb4096c3272b1e4f917c421233948198c55`).
- Release notes: [`releases/0.1.0-beta.3.md`](releases/0.1.0-beta.3.md);
  release evidence: `evidence/2026-11-26-beta.3-release.md`.
- `v0.1.0-beta.2` was withdrawn (release lane failed before packaging); its tag
  was deleted.
- CI/CD: [`.woodpecker/main.yml`](../.woodpecker/main.yml),
  [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) and
  [`scripts/ci.sh`](../scripts/ci.sh); procedure in [`ci.md`](ci.md) and
  [`releasing.md`](releasing.md).
- Archive: built by the deterministic release lane from the frozen source SHA
  with `SOURCE_SHA`, `FILES.sha256`, `RELEASE_INFO.json`, a SHA-256 sidecar and
  `dist/smoke-evidence.json`; the tag annotation records the exact archive hash.
- beta.2 contains release-engineering changes only (deterministic packaging,
  manifest, smoke evidence, metadata CI gate); tool behaviour and schema are
  unchanged from beta.1.

## Baselines

- Development specification: `marqdo-knowledge-development.md` (outside this
  repository).
- Core CLI integration: `cflmy/marqdo-cli` `3.1.0-beta.1`
  (`823d62b25383eef06a8ff321a1ecfc4280dfbdfe`) for the issue #28 candidate,
  `marqdo.analysis` revision 3, `marqdo.cli-tool` revision 1, tool API
  revision 1. Historical rc.4 pin remains the reference for the original
  Analysis fixture.
- Committed Analysis fixtures: `tests/fixtures/analysis/mechanics.json`
  (real rc.4 binary) and `tests/fixtures/analysis/lazy-log.json` (real
  `3.1.0-beta.1` binary; lazy top-level `@exec` layout, zero functions);
  provenance in that directory's README.

## Implemented and tested

| Area | State | Evidence |
|---|---|---|
| Deterministic discovery, boundaries, budgets, snapshot digests | implemented | `src/document/discovery.rs` tests |
| Plain CommonMark/GFM projection with exact UTF-8 byte spans | implemented | `src/document/markdown.rs` tests |
| Analysis v3 closed-shape + semantic validation, tamper negatives | implemented | `src/document/analysis.rs` tests, committed real fixture |
| Core CLI process boundary, timeout, temp artifact, sanitisation | implemented | `tests/core_cli.rs` against real rc.4 binary |
| Unified graph, identities, exact reference resolution, statements/resources | implemented | `src/graph/*` tests |
| Single SQLite projection, constraints, atomic rebuild, transactional update, foreign-db refusal | implemented | `src/storage/*` tests, `tests/storage.rs` |
| Derived FTS5 (CJK bigram) + gram + embedding indexes | implemented | `tests/storage.rs`, `tests/embedding.rs` |
| Compile command incl. digest-based incremental facts reuse and conservative re-analysis bound | implemented | `tests/compile.rs` |
| Compile summaries and full JSON diagnostics, UTF-8 BOM in scope files, and `query --json` compatibility | implemented | `tests/compile.rs`, [command contract](../spec/knowledge.md#2-commands) |
| Unicode manifest identities and actionable parameter span rejection | implemented | Real CLI test in `tests/compile.rs`, invalid Analysis fixtures in `src/document/analysis.rs` |
| Multiple independent Marqdo project roots in one database, namespaced identities and project-relative path mapping | implemented | `tests/compile.rs` (`independent_project_roots_share_one_database_without_identity_collisions`), `src/document/analysis.rs` tests |
| `--exclude-from FILE` explicit scope input, recorded and replayed by `check`/`query` | implemented | `tests/compile.rs` (`exclude_from_file_*`) |
| Published Bundle (`stdlib.json`, no `marqdo.yaml`) analysed through a private temporary project root | implemented | `tests/compile.rs` (`published_bundle_without_manifest_uses_a_private_analysis_root`) |
| Check command (sources, references, database structure/currentness) | implemented | `tests/compile.rs`, `tests/query.rs` |
| Exact / lexical / fuzzy / graph query, weighted RRF, bounded expansion | implemented | `src/query/*` tests, `tests/query.rs` |
| Candidate location + evidence status (module/unit/anchor/span/digest, current/stale, `nature: unspecified`) | implemented | `tests/query.rs`, `spec/knowledge.md` §3.1.1/§4.1 |
| Document role in query hits (`entry`/`index`/`log`/`document`/`concept`, additive) | implemented | `tests/query.rs` (`hits_expose_entry_navigation_and_concept_roles`), `spec/knowledge.md` §3.1.1/§4.1 |
| Recorded-scope verification: `check`/`query` use the compile scope (`--exclude`, single file) for discovery and freshness; nested history roots compile independently; history isolation across full-text/graph/slice/semantic; lazy `@exec` has no callable identity | implemented | `tests/history_scope.rs`, `tests/history_core.rs`, `tests/fixtures/analysis/lazy-log.json`, `spec/knowledge.md` §5.1 |
| First-round deterministic quality metrics (5-doc fixture: hit@1/hit@3/MRR, navigation role, stale refusal) | implemented | `tests/quality.rs`, `docs/QUALITY.md`（固定 fixture；非生产基准） |
| Document / execution / hybrid slices with 32 KiB budget | implemented | `tests/query.rs`, `src/query/slice.rs` |
| OKF v0.3 metadata recognition, reserved roles, concept aliases, `check --okf` conformance | implemented | `tests/okf.rs` |
| Explicit OpenAI-compatible semantic channel with all-or-nothing indexing | implemented | `tests/embedding.rs` (local mock protocol server) |
| Real `marqdo tool install` / dispatch / compile / query / check / remove (T01) | verified | cold install in isolated `MARQDO_TOOL_HOME` on 2026-11-26 with rc.4, both from a staged directory and from the built release archive |
| Packaging (`tool.json`, release archive script), CI workflow | implemented | `packaging/tool.json`, `scripts/package-release.sh`, `.github/workflows/ci.yml` |

## NOT RUN / not verified

| Item | Reason |
|---|---|
| Real-model semantic quality benchmark (§8.3/§16) | Requires a pinned open model revision and weights; only a protocol mock ran here. No semantic quality claim is made. |
| §16 retrieval/performance benchmarks (Recall@10, MRR, latency, RSS) | Frozen multi-domain dataset and reference hardware not available in this environment; no threshold claimed. |
| Windows/macOS native testing | Release candidate platform is Linux x86_64 only. |
| Upstream batch `--documents` Analysis interface (U01) | Current upstream exposes per-entry `check --emit`; this tool invokes it per `.mq.md` entry and merges contexts, as the specification permits for the development stage. |
| Release archive native install on other platforms | Archive was built and cold-installed on Linux x86_64 only. |
| Automatic CI publication of the Gitea release | The Woodpecker instance did not inject the repository token into tag pipelines; the tag lane records build/smoke evidence and a publish-skipped notice, and the prerelease was published from the same tagged SHA by a reviewed local invocation. |
| GitHub Actions run for the issue #28 candidate | The candidate branch must be projected to the public repo and a real run/job recorded before it can move past component-candidate state; until then this item is UNVERIFIED. |
| Version-freeze reproducibility of `RELEASE_INFO.json` | It contains build metadata (`built_at_utc`, rustc/cargo versions); the archive SHA is recorded by the pipeline, not reproducible byte-for-byte from the same commit. |
| Incremental write-granularity benchmark | Incremental compiles reuse facts (no re-analysis for plain-only edits) but rewrite the projection inside one transaction; the specification's write-count benchmark has not been run. |

## Known limitations (explicit, not hidden)

- **OKF root-absolute links** (`/path.md`) are given OKF semantics only in
  `check --okf`; `compile` has no `--okf` flag and keeps Native semantics, so a
  root-absolute link in a compiled OKF bundle is reported `out_of_scope` rather
  than resolved. Relative OKF links and `resource` fields are resolved in both.
- **Incremental write granularity**: rows for the whole projection are rewritten
  in the transaction. Semantics are equal to a full build and Analysis is not
  re-run when only plain documents changed, but the write-volume benchmark is
  unmeasured.
- **Semantic quality**: only the protocol, validation, storage, reuse and fusion
  are tested; retrieval quality depends entirely on the user-supplied model.
- **Exact single-character CJK queries** use a bounded title/symbol/body probe
  and report truncation; they are not a complete index scan.
- **Recorded verification scope**: `check`/`query` verify against the scope
  recorded by the last `compile`; there is no separate flag to widen or narrow
  the verification range. Changing the range requires a new `compile` (which
  reports `knowledge.scope_changed` and replaces the projection).
- **No migration**: any schema revision change requires `compile --rebuild`.

## Reproduce

```sh
scripts/cargo.sh fmt --all -- --check
scripts/cargo.sh clippy --all-targets -- -D warnings
scripts/cargo.sh test --workspace --locked
scripts/cargo.sh build --release --locked
# Optional real-core integration lane:
MARQDO_TEST_BIN=/path/to/marqdo cargo test --test core_cli --test history_core
# Full local release verification (requires real marqdo):
MARQDO_BIN=/path/to/marqdo scripts/verify-release.sh
```
