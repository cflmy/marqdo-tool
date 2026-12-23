# Marqdo SKILL Proof Library (zero Mathlib)

Self-contained Lean 4 proof library migrated from Marqdo `v2.9.1` and extended
for 3.x `std:core` results and basic pure-`Int` lemmas.

- `MarqdoProof.lean`: `Val`, `mqTruth`, `mqAccess`, arithmetic/comparison/list
  helpers, branch contradiction lemmas, `result.*` and `std:core` result
  constructors, and pure-`Int` lemmas.
- `MarqdoModularProof.lean`: assume-guarantee contract composition rules,
  bridge necessity counterexample, and partial `Exit` sequencing lemmas.
- `MarqdoEffects.lean`: abstract stateful ABI outcomes, failure preservation,
  and fuel-bounded loop semantics.

Zero external dependencies (no Mathlib, no `lake update`, no `sorry`, no
custom axioms). `marqdo-prove` embeds all three files directly and compiles
them with `lean -o` into a content-hashed cache directory.
