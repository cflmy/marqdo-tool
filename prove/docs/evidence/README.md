# Evidence index

Executed evidence for this tree lives in [`../STATUS.md`](../STATUS.md). It
records the pinned toolchain and Mathlib identities, the exact commands run, the
observed results, the measured backend constraint on `RLIMIT_AS`, and the known
gaps against the release gates.

There is intentionally no `PASS` file here: status is derived from the commands
in `STATUS.md`, not from a checked-in verdict. A future release candidate should
add a same-SHA record (CI link, archive digest, clean-install transcript,
performance measurements) to this directory.
