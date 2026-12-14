## 3.1.1-beta.4 (candidate)

- Restore `query --json` as a compatibility spelling for `--format json`.
  Both forms return the same JSON on success and failure.
- Add `compile --summary` with counts by diagnostic code and up to three
  examples per code. For a full JSON compile report, use `--json` without
  `--summary`. Failed compilation puts detailed diagnostics in
  `error.diagnostics`; `error.hints` carries command-level guidance.
- Accept a UTF-8 BOM in `--exclude-from` files. Patterns are relative to the
  selected knowledge root for both absolute and relative scope file paths.
- Accept Unicode manifest identities emitted by the CLI and validate them
  against the entry module's package instance. Report the specific range
  defect when rejecting a parameter span and point to regenerating Analysis
  with the current CLI.

## 3.1.1-beta.3 (2026-12-11)

- Compile multiple independent Marqdo project roots into one database: each
  project's module/function/callable identities are namespaced with
  `#scope=<project-root-relative path>`, so `root:default` and other shared
  identities cannot collide or bind across projects. Documents remain keyed by
  root-relative path.
- Map Analysis file-reference candidate paths through the same project-root
  mapping, so links inside a nested project resolve against the selected root.
- Add `--exclude-from FILE` for explicit, reviewed exclude lists. The resolved
  globs are recorded in the compile scope exactly like repeated `--exclude`, so
  `check` and `query` keep verifying the same source set.
- Compile a published Std Bundle without a user-written manifest: a root with
  `stdlib.json` and no `marqdo.yaml` is analysed through a private temporary
  project root (byte-identical sources; the temporary manifest is never written
  into the Bundle).

## 3.1.1-beta.2

- Accept schema-valid `None` literals: `literal` validation now requires
  `value` only for int/float/text/bool and rejects it for `none`, matching the
  public `marqdo.analysis` schema.
- Allow a nested Exec section unit to carry the owning FunctionId, matching
  `spec/analysis.md`.
- Fail closed with an actionable diagnostic when a knowledge root contains
  independent Marqdo project roots: compile each project root or add a root
  `marqdo.yaml`.
- `check` promotes definite broken references to error severity before
  computing `success`, so severity, `errors` and `success` agree; `compile`
  remains warning-only and still publishes.
- Treat directory links as `not_loaded` navigation instead of
  `reference_invalid`.
- Remove the retired `schema_version` member from the knowledge result/error
  envelopes and the public contract; the stable `schema` identity names the one
  current contract.

## 3.1.1-beta.1

- Adopt the CLI `3.1.1-beta.2` versionless public Analysis contract (ADR-0077):
  `check --emit` artifacts no longer carry `schema_version`; the reader rejects
  retired versioned artifacts with a regenerate/reinstall/rebuild hint and never
  probes or dual-reads.
- `tool.json` now uses `requires.protocols` and declares only the consumed
  `marqdo.analysis.document_ast` and `marqdo.analysis.function_signature`
  capabilities; the retired `api_revision`/`analysis` members are removed and
  `MARQDO_API_REVISION` is no longer read.
- Validate the bounded Analysis/diagnostic `extensions` wrapper, capability
  identity, criticality, duplicate keys and budgets; unknown non-critical
  capabilities are skipped, unknown critical ones reject the artifact.
- Regenerate both committed Analysis fixtures with the fixed `3.1.1-beta.2` CLI;
  the rc.4 / 3.1.0-beta.1 artifacts are retained only as retired negatives.

## 3.1.0-beta.3

- `check`/`query` verify freshness against the compile scope recorded in the
  build row instead of scanning the whole directory. An excluded history
  subtree stays excluded for discovery, rebuild and snapshot verification; a
  changed compile scope is reported as `knowledge.scope_changed`; malformed or
  mismatched recorded scopes fail closed.
- Nested knowledge roots inside a Marqdo project (for example an explicit
  `history/` range) map the core CLI's project-relative Analysis module paths
  onto the selected root; out-of-root modules are not indexed.
- Additive `payload.scope` (`single_file`, `excludes`, no machine paths) in
  `compile`/`check`/`query`; `--snapshot` results identify the stored snapshot
  digest they actually read.
- History-scope isolation tests (full-text, graph expansion, slices, semantic
  channel, rebuild/stale) and a real-core-CLI lazy `@exec` acceptance test; new
  captured `tests/fixtures/analysis/lazy-log.json` fixture.

## 3.1.0-beta.2

- Fix `edges` SQLite `CHECK` constraint so external URL links (`https://`, `http://`, `mailto:`, etc.) persist inert `external` nodes and `state = 'external'` edges during `compile` instead of failing with `knowledge.database_corrupt` (#26).
- Transparently upgrade legacy `.marqdo/knowledge.sqlite` files whose `edges` DDL predates external-edge support via atomic staged rebuild on incremental `compile`.

## 3.1.0-beta.1

- Release Knowledge on the Marqdo 3.1.0-beta.1 distribution line.

## 0.1.0-beta.4

- Release lane now builds the tool binary, packages deterministic `tar.gz`
  and `zip` archives through the single ecosystem release implementation
  (marqdo#110), publishes `release-evidence.json`, and runs in Woodpecker
  tag CI only. Archive payload is identical in both formats; the zip is a
  packaging convenience, not a Windows build.

# Changelog

All notable changes to `marqdo-knowledge`. The project follows SemVer for the
tool version; schema and protocol revisions are independent numbers. This beta
line makes no stable-version claim.

## 0.1.0-beta.3 — 2026-11-26

CI release-lane fix; no tool-behaviour changes. Supersedes beta.2, whose
tag-only lane failed before producing an archive.

### Fixed

- Woodpecker and GitHub tag-release lanes build `target/release/marqdo-knowledge`
  with `--locked` before invoking the deterministic packager.
- `tools/release/package.py` reports a corrective error instead of a traceback
  when the release binary is missing.

### Withdrawn

- `v0.1.0-beta.2` — tag-only release lane failed; no archive or Gitea release
  was produced. Use `v0.1.0-beta.3`.

## 0.1.0-beta.2 — 2026-11-26

Release-engineering beta; no tool-behaviour changes from beta.1. Supersedes
beta.1 for the release archive/pipeline.

### Added

- Deterministic Python packager (`tools/release/package.py`) with sorted entries,
  commit-timestamp mtimes, fixed uid/gid/modes, gzip without timestamp, and
  dirty-tree / SOURCE_SHA / version refusal.
- Per-file `FILES.sha256` manifest and expanded `RELEASE_INFO.json`.
- Cold-install smoke verifier (`tools/release/smoke.py`) with checksum, manifest,
  source-SHA and version checks plus install/help/compile/query/check/remove.
- `tools/ci/test_release_metadata.py` metadata-consistency CI gate.

### Changed

- Woodpecker and GitHub release lanes use the deterministic packager and smoke
  verifier; `scripts/package-release.sh` and `scripts/verify-release.sh` are thin
  wrappers. Release gates and the frozen-SHA procedure are documented in
  `docs/ci.md` and `docs/releasing.md`.

## 0.1.0-beta.1 — 2026-11-26

First beta. One derived SQLite artifact, three business commands, current public
Analysis v3 as the only Marqdo program-semantics input, OKF v0.3 recognition and
an explicit opt-in semantic channel.

### Added

- `compile`: deterministic discovery, exact UTF-8 source snapshot with content
  digests, plain CommonMark/GFM projection, real `marqdo check --emit` Analysis
  consumption, unified graph, single SQLite projection, atomic rebuild and
  transactional incremental update with digest-guarded facts reuse.
- `check`: static source/Analysis/reference checks, database structure and
  currentness checks, no knowledge-base writes, `--okf` conformance mode.
- `query`: exact canonical-id/alias/unique-name lookup, weighted FTS5 lexical
  search (CJK bigram segmentation), bounded fuzzy gram/edit-distance recall,
  weighted RRF fusion, budgeted graph expansion, document/execution/hybrid
  slices with exact source text and 32 KiB default budget, Markdown and JSON
  output, stale-snapshot refusal unless `--snapshot`.
- OKF v0.3: concept/`index.md`/`log.md` roles, metadata preservation, concept-id
  aliases, `resource` reference edges, `check --okf` conformance validation.
- Semantic channel: OpenAI-compatible `POST /embeddings`, explicit opt-in,
  loopback HTTP or TLS-only remote with `--allow-remote-embedding`, strict
  response validation and all-or-nothing vector publication.
- Packaging: `tool.json`, release archive script, cold-install verification
  script, CI workflow, mixed example, executed evidence records.
- Tests: 104 unit tests plus integration suites for compile, storage, query,
  OKF, embeddings, and the real core CLI boundary (139 tests total in the
  recorded run).

### Security

- No knowledge execution, plugin loading, foreign kernel, network document
  fetch or shell invocation.
- Root-confined filesystem access; symlinks skipped; traversal/absolute/drive/
  NUL paths rejected; referenced binaries never text-indexed.
- Offline by default; only an explicitly configured embedding endpoint performs
  network I/O. Credentials are read from the environment and never stored.
- Atomic publication and rollback; foreign or old databases are never silently
  overwritten or migrated.

### Known limitations (see docs/STATUS.md)

- Real-model semantic quality and the specification §16 retrieval/performance
  benchmarks are NOT RUN; no threshold is claimed.
- Linux x86_64 only.
- Incremental compiles avoid re-analysis but still rewrite the projection inside
  one transaction; the write-volume benchmark is unmeasured.
- OKF bundle-root absolute links are resolved by `check --okf`; `compile` keeps
  Native semantics.
- Single-character CJK queries use a bounded probe and may be truncated.
- No migration: schema revision changes require `compile --rebuild`.
