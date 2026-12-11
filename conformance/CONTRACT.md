# Conformance contract

This repository targets the exact versions below. It makes no "latest version
works" claim. Unknown/newer protocol versions fail closed.

| Contract | Version used here | Required by |
|---|---|---|
| Marqdo Core CLI | `3.1.1-beta.2` (public source `97fc603d…`; frozen binary SHA recorded in `evidence/`) | all |
| Language semantics | RFC-LANG-0002 / ADR-0052 (one Markdown→program mapping) | `.mq.md` fixtures |
| Markdown profile | `marqdo.md.v1` | all documents |
| Plugin ABI | C ABI v1 (`MQ_ABI_MAJOR=1`, host target triple recorded in `plugin/build/plugin.yaml`) | `plugin/` |
| Plugin package manifest | `plugin.yaml` ABI v1 | `plugin/` |
| Value Wire | `wire_version: 1`, type-tagged JSON | plugin and foreign payloads |
| Foreign kernel descriptor | `kernel.json` v1 (`wire_version: 1`) | `kernel/` |
| Resource provider manifest | `marqdo.provider` schema v2, `transport: worker`, `abi: c-abi-1` | `provider/` |
| Resource provider worker protocol | ADR-0035 framed JSON (host ↔ helper) + C ABI v1 (helper ↔ library) | `provider/` |
| Analysis | current Analysis (`marqdo check --emit`) | `tool/` |
| Observation | current `marqdo.observation` (`run --output jsonl`, `run --observation-file`) | `tool/`, `tests/reference_apps.py` |
| CLI Tool Protocol | `marqdo.cli-tool` (`requires.protocols`, no version member) | `tool/` |

## Platform matrix

| Lane | Status |
|---|---|
| Linux x86_64 (glibc) | **supported** — the mandatory conformance lane |
| macOS arm64/x86_64 | **unverified** by this repository unless `tests/run_all.py` is run there with a native build |
| Windows x86_64 | **unsupported** for plugin/provider C ABI in this fixture; the pure `.mq.md`, kernel and tool cases are portable but not claimed until run |

`plugin/build.sh` and `provider/build.sh` build for the *host* target
and write that target triple + artifact SHA-256 into the generated manifest;
the committed manifests contain zero digests and are templates only.

## Hash and identity rules

* Artifact SHA-256 is **integrity**, not publisher identity or a signature.
* `marqdo.lock` pins the pure-library Git commit by full 40-character SHA; the
  consumer never resolves a branch or "latest".
* The plugin/provider manifests are matched against the static descriptor and
  the loaded artifact; a changed byte fails before the entry function runs.
* Analysis/Observation evidence is consumed as public JSON only; no private
  Rust IR is linked or copied. The retired Analysis v2/v3 switch, Trace and
  Execution Events formats are rejected, not adapted.

## Grants and failure behaviour

| Extension | Explicit grant | Without grant | Without manifest |
|---|---|---|---|
| `.mq.md` package | none beyond project mode | n/a | unresolved import (static error) |
| Plugin | `--allow-plugin demo.ext` (+ `--plugin`) | `permission.denied` | `symbol.unknown` |
| Foreign kernel | `--allow-foreign` (+ `--kernel`) | `permission.denied` | `kernel.unavailable` |
| Provider | `--allow-provider demo.sensor` (+ `--provider`) | `permission.denied` | `resource.unsupported` |
| Tool | none (tool runs as its own process) | n/a | command is unknown |

`pure`/`strict` modes reject extension flags and third-party execution; this
repository never claims `strict` L2 or an OS sandbox for worker transports.

## Environment assumptions

Linux x86_64 with glibc, Python 3 (stdlib only), a C compiler (`cc`), Git and
OpenSSL's CLI for the ephemeral TLS fixture. The cases use loopback only.
The pinned Git consumer creates its source repository locally. The Agent
consumer stages a path dependency and runs the normal lock and sync path.
The foreign kernel is a POSIX shell script. The suite consumes an extracted
release archive with `marqdo`, `marqdo-provider-worker` and `stdlib/`.
