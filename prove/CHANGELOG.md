# Changelog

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
