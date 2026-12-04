module

public import Mathlib.Data.Int.Basic
public import Mathlib.Data.Int.Lemmas
public import Mathlib.Tactic.Positivity
public import Mathlib.Tactic.Ring
public import Mathlib.Tactic.NormNum
public import Mathlib.Tactic.Linarith

/-!
Fixed base environment for `marqdo-prove`.

This module is the only trusted math import surface of the backend.  It is
deliberately small: integer definitions/lemmas plus the fixed tactic set used
by the bounded search driver.  Nothing in here accepts user text or user
tactics; the generator in `src/lean.rs` only emits typed expressions.
-/
