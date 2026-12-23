# Changelog

## 3.1.1-beta.2 (2026-12-23)

### Added

- Migrated the `v2.9.1` SKILL control-plane & modular composition proof
  pipeline into `src/skill/` (`ir`, `types`, `proof_check`, `lower`, `offline`,
  `emit`, `driver`, `cache`, `modular`), reusing the versionless 3.x
  `marqdo.analysis` contract with zero new Cargo dependencies.
- Added the bundled zero-Mathlib Lean 4 proof library under `lean/skill-proof/`
  (`MarqdoProof.lean`, `MarqdoModularProof.lean`, `MarqdoEffects.lean`,
  `lakefile.toml`, `lean-toolchain`, `README.md`), embedded via `include_str!`
  in `src/skill/driver.rs`, with `scripts/check-proof-library.sh`.
- Added CLI subcommands: `skill`, `emit`, `audit`, `compose`, `compose-replay`,
  `library` (`--check`, `--export DIR`), and `clean`.
- Typed `calls` (`Call`, `Callee`, `TargetOwner`) and exposed `imports` on
  `analysis::ModuleData` with strict cross-module target validation.
- Added actionable guidance in `check` when zero `@knowledge` targets exist
  but `@exec` theorem tables are present.
- Migrated 40 corpus fixtures under `tests/fixtures/skill/` plus new examples
  (`examples/approval.mq.md`, `examples/knowledge-proof.mq.md`,
  `examples/lib/{result,ticket}.mq.md`, `examples/modular-compose/`) and test
  suites (`tests/skill_prove.rs`, `tests/skill_corpus.rs`).
- Updated `scripts/package-tool.sh` to include `lean/skill-proof/`, run
  `scripts/check-proof-library.sh`, and smoke-test `library --json` and
  `skill examples/approval.mq.md --json`.

## 3.1.1-beta.1

### Changed

- 适配 CLI `3.1.1-beta.2` 的无版本公共协议（ADR-0077）：Analysis 只接受
  `schema: "marqdo.analysis"`，删除 `schema_version`/revision 读取与
  `MARQDO_API_REVISION` 环境检查。
- `tool.json` 改为 `requires.protocols`，只声明实际消费的
  `marqdo.analysis.document_ast` 与 `marqdo.analysis.function_signature`。
- 新增 Analysis 根与诊断扩展的 wrapper/身份/关键性/重复键/预算校验；旧版本
  成员与未知关键能力 fail closed。
- `--build-info` 报告命名能力而不是协议 revision。

## v0.1.0-beta.1 — beta of the first release (2026-11-26)

First **beta**. The proof pipeline is real and end-to-end on the recorded
environment, but the full release gates from `docs/DEVELOPMENT.md` §13–§14 are
not all satisfied. Treat this as an evaluated preview, not a stable release.

### Added

- `marqdo-prove check ENTRY` and `marqdo-prove replay ENTRY BUNDLE`.
- Real upstream integration: strict `marqdo.analysis` revision 3 consumption
  from `check --emit`; no raw-Markdown parsing, no compatibility reader.
- Proof-unit selection (Knowledge H2 + direct `### 证明依赖` + one direct
  display math goal), exact Markdown link resolution inside a controlled root,
  dependency DAG with cycle chains, and program-model alias binding.
- Restricted integer formula language with typed AST, exact diagnostics, bounds
  and deterministic Lean goal generation.
- Finite exact-integer program model bridge (`+ - *`, local rebinding, final
  return) mapped to `@[expose]` Lean definitions; mutation refutation.
- Fixed Lean 4.36 + Mathlib backend pinned by `lean/lean-toolchain` and
  `lean/lake-manifest.json`; bounded fixed search template.
- Independent verification: stock `lean4export` proof closure, official
  `con-leche --verified` kernel replay, freshly regenerated expected
  proposition, type alpha-equivalence, metavariable rejection, axiom allowlist.
- Content-addressed `marqdo.proof` revision 1 bundles (`manifest.json` +
  `proof.ndjson`), atomic publication, replay without search, stale and tamper
  rejection.
- `tool.json` bundle for `marqdo tool install` and `scripts/package-tool.sh`.
- Woodpecker CI lanes: Rust gates + tool packaging; manual real-CLI contract lane.
- 95 automated tests locally (69 unit + 3 analysis + 12 formula + 11 document)
  and 11 ignored Lean-backed acceptance tests; all executed and green on the
  recorded environment.

### Changed

- `docs/DEVELOPMENT.md` is the single maintained specification (moved from the
  repository root).
- Exit codes: 0 all requested targets verified or no target; 1 any unverified
  outcome (including refuted/unknown/unsupported/invalid/blocked/stale);
  2 engineering/contract/backend failure.

### Known limitations (beta, by design)

- No network/OS sandbox or cgroup memory cap for the Lean backend; wall-clock
  and CPU limits only. Address-space rlimits are unusable on the pinned Mathlib
  (measured: 6/9 GiB fail).
- Search is a fixed template, not a general prover; goals outside it return
  `unknown`.
- No real/complex/matrix/sum/existence/free-variable math; no loops, branches,
  calls, floats or `/` in program models.
- Premise non-emptiness is not proven; conditional propositions keep their full
  antecedent and can be vacuously true.
- No cross-Lean-version replay; a bundle requires the same pinned environment.
- No clean-machine release artifacts beyond the tool bundle; CI does not run the
  Lean acceptance suite on the shared runner.
