# Prove candidate 4e02400 — offline build-info and release platform matrix

Date: 2026-11-30.
Repository: `cflmy/marqdo-prove`.
Candidate commit: `4e024002332cdb6ea301f7599d365321658bd213`
(branch `codex/issue-9-8-buildinfo-and-release`).
Issues: [marqdo-prove#9](https://github.com/cflmy/marqdo-prove/issues/9),
[#8](https://github.com/cflmy/marqdo-prove/issues/8),
[#5](https://github.com/cflmy/marqdo-prove/issues/5),
[#7](https://github.com/cflmy/marqdo-prove/issues/7).
Parent tickets: `marqdo#56` §2/§4/§7/§11.2.

Executed host: Linux x86_64, glibc 2.43, `rustc 1.100.0 (0ef1bc386
2026-11-09)`, Python 3.14.4.

## 1. Input identity

* Core CLI: `marqdo` 3.0.0-rc.6 built from CLI candidate
  `0f87f856dba28e34bbd2743d23b8f9b1fe96424a` (PR `marqdo-cli#27`; merged after
  this record).
* Fixed proof backend: Lean `leanprover/lean4:v4.36.0` + Mathlib
  `fc4f59e577feb1a4956671bc04ac18aaaf8cd842` (pinned in `lean/`). The backend is
  **not installed in this environment**; Lean-backed acceptance remains
  `UNVERIFIED` here and must run on the dedicated backend runner.

## 2. Source gates

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo clippy --all-targets --locked -- -D warnings` | PASS |
| `cargo test --locked` | PASS: 96 passed, 0 failed, 11 ignored (Lean e2e, backend absent) |
| `MARQDO_BUILD_SOURCE_SHA=4e02400… sh scripts/package-tool.sh <out>` | PASS; bundle assembled (release build 12.97s) |
| `marqdo tool install <bundle>/tool.json` | PASS: installed `prove` 0.1.0-beta.1 (`marqdo.prove`) |
| `marqdo prove --build-info` via real CLI dispatch | PASS: `marqdo.build-info` v1 with `source_sha=4e024002…`, platform linux/x86_64, protocols analysis 3 / cli_tool_api 1 / proof_schema 1 |
| `marqdo tool remove prove` | PASS: command removed |

`--version` remains the stable text line `marqdo-prove 0.1.0-beta.1`.

## 3. Delivered contract

`marqdo-prove --build-info` emits one offline document:

```json
{
  "schema": "marqdo.build-info",
  "schema_version": 1,
  "product": "marqdo-prove",
  "version": "0.1.0-beta.1",
  "source_sha": "4e024002332cdb6ea301f7599d365321658bd213",
  "platform": {"os": "linux", "arch": "x86_64", "family": "unix"},
  "protocols": {"analysis": 3, "cli_tool_api": 1, "proof_schema": 1},
  "backend": {
    "kind": "lean4+mathlib",
    "lean_toolchain": "leanprover/lean4:v4.36.0",
    "mathlib_revision": "fc4f59e577feb1a4956671bc04ac18aaaf8cd842",
    "bundled": false,
    "discovery": "MARQDO_PROVE_LEAN_ROOT / MARQDO_PROVE_LEAN_BIN_DIR"
  }
}
```

It opens no document, starts no Lean process, accesses no network and prints no
absolute path or credential (unit test enforces the rule). Release builds embed
`MARQDO_BUILD_SOURCE_SHA`, so a release record can bind the report to the tag
commit. `docs/RELEASE.md` now records the platform matrix, the "package build is
not proof acceptance" rule and the rc.6 candidate as upstream input.

## 4. Issue mapping

| Issue item | This candidate |
|---|---|
| #9 asset identity + diagnostics | `--build-info` v1 + `source_sha` embedding; tool bundle/package lane unchanged |
| #9 platform matrix | docs/RELEASE.md §2.1: Linux supported beta; macOS/Windows UNVERIFIED/unsupported; Linux aarch64 unsupported |
| #9 same-SHA release evidence | release build embeds the commit; proof-acceptance evidence still requires the Lean backend runner (`UNVERIFIED` here) |
| #5 independent release boundary | repo CI has no publish step; `release-beta.sh` is a local, reviewed maintainer action with transient credentials; recommendation: close #5 after candidate CI |
| #7 upstream | local candidate CLI used; published rc.6 archive not downloaded (`UNVERIFIED`) |
| #8 bounded replay | replay remains implemented and bundle-digest-bound; end-to-end replay with Lean is `UNVERIFIED` here (backend absent) |

## 5. Not verified / limits

* Lean-backed proof search/verification and bundle replay: **UNVERIFIED** in this
  environment (no pinned Lean/Mathlib installation). The 11 ignored e2e tests
  are exactly that lane; they must run on the dedicated backend runner.
* macOS/Windows native build/run: **UNVERIFIED**.
* Published rc.6 archive acceptance (#7): **UNVERIFIED**.
* Formal beta.2 tag/release: **not created**; publication remains a reviewed
  maintainer action. No release claim is made here.
