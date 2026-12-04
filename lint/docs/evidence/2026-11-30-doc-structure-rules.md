# Lint candidate 457cbbd — document-structure rules and release boundary

Date: 2026-11-30.
Repository: `cflmy/marqdo-lint`.
Candidate commit: `457cbbd807aaea964fabe9802f9f8e7e10bdfa52`
(branch `codex/issue-13-14-doc-rules-and-release`).
Issues: [marqdo-lint#13](https://github.com/cflmy/marqdo-lint/issues/13),
[#14](https://github.com/cflmy/marqdo-lint/issues/14),
[#12](https://github.com/cflmy/marqdo-lint/issues/12),
[#11](https://github.com/cflmy/marqdo-lint/issues/11),
[#9](https://github.com/cflmy/marqdo-lint/issues/9).
Parent tickets: `marqdo#55` §13, `marqdo#56` §4/§7.

Executed host: Linux x86_64, glibc 2.43, `rustc 1.100.0 (0ef1bc386
2026-11-09)`, Python 3.14.4.

## 1. Input identity used for acceptance

The CLI-side document-structure contract is
[`marqdo-cli/spec/document-structure.md`](https://github.com/cflmy/marqdo-cli/blob/codex/issue-25-26-environment-document-contract/spec/document-structure.md)
on CLI candidate `0f87f856dba28e34bbd2743d23b8f9b1fe96424a`
(PR `marqdo-cli#27`, merged after this record; regression condition: re-run the
acceptance below against the merged CLI SHA and the published rc.6 archive).

Real CLI binary used for the Tool acceptance:
`marqdo` 3.0.0-rc.6 built from CLI candidate `0f87f856…`, with the pinned
ecosystem Bundle `marqdo-stdlib 0.2.0`,
tree digest `sha256:db905508dde89763b9d43b47fc5d52c6a1d5445a91f3c86a550ced43e8aac9d7`.
The published rc.6 release archive was **not** downloaded in this run; the
upstream tracking issue #11 remains `UNVERIFIED` for the public archive.

## 2. Source gates

| Command | Result |
|---|---|
| `./scripts/check-no-legacy.sh` | PASS (0 hits) |
| `cargo fmt --all -- --check` | PASS |
| `cargo clippy --all-targets --locked -- -D warnings` | PASS |
| `cargo test --locked` | PASS: 64 passed, 0 failed (9 suites) |
| `sh scripts/package-tool.sh <out>` | PASS; binary SHA-256 `d6443802f4cc2162a9f45833c354f8a5026fe1efe251a8e1b17e90759a8f01b9`, `tool.json` SHA-256 `e68f22425c697948db95fad2053280e03a59be4d95568a5955254cca710f6edc` |
| Real Tool install/run/remove via candidate CLI | PASS: `tool install` → `lint examples/nested/inventory.mq.md --format json` (exit 0, report `marqdo.lint` with `source/diagnostics/analysis_status/metrics`) → `tool remove lint` |

New-rule coverage lives in `src/rules/structure.rs` unit tests (valid root /
namespace / child projections are validated by the strict Analysis-3
deserializer): duplicate heading names across parents (2 findings), unique names
(0), project entry outside `index.mq.md` (1, manifest project), standalone
single-file document (0). `tests/cli.rs` now expects the 25-rule catalog.

## 3. Rule-to-issue mapping

| Rule | marqdo#55 section | Evidence |
|---|---|---|
| `MQD-ENTRY-001` | §6 project-level entry | Analysis `project.entry_module_id` + `identity_kind`/module count |
| `MQD-STRUCT-001` | §7 directory/nesting, §13.1 B structure | `units[].name/path/heading_span` |
| `MQD-REL-001` | §9.1 three relations | `references[].state/target_module` vs `imports[].resolved` |
| existing `MQD-LINK-*`/`MQD-CALL-*` | §13.1 D relations | unchanged, already covered by #12 |

`MQD-ENTRY-001` is `info` and is limited to projects (manifest or >1 module) so
single-file examples never fail. All three rules are `info`: no exit-code or
fail-on-warning regression for authors.

## 4. Release boundary (#9/#14)

`docs/RELEASE.md` records the platform matrix and asset contract:

* Linux x86_64 / glibc ≥ 2.39: `supported`, backed by the published `v0.2.0`
  assets (archive + `.sha256` + `release-manifest.json`) and the local gates
  above.
* macOS/Windows: `UNVERIFIED`/`unsupported` (no native runner or artifact).
* Assets: `<name>-<version>-x86_64-unknown-linux-gnu.tar.gz`, `.sha256`,
  `release-manifest.json`; immutable tag/assets; same-SHA CI required;
  publication is a maintainer action and `.woodpecker/release.yml` only
  notifies the root reconcile (no publish keys in repo CI).

Issue #9's requirement (same-SHA real CI + independent credential phase, no
secret-holding publish step in the repo workflow) is satisfied by the current
tree: the repo workflow has no publish step at all; the release notification
carries no package code or release token. Recommendation: close #9 after the
candidate CI is green.

## 5. Not verified / limits

- macOS/Windows native build/run: **UNVERIFIED** (no runner in this environment).
- Published rc.6 archive acceptance (issue #11): **UNVERIFIED**; CI image still
  ships rc.5. The repo accepts the same Analysis-3 field set from rc.4–rc.6, so
  this is a CI-image/infrastructure follow-up, not a rule change.
- Formal `v0.3.0` tag/release for the new rules: **not created**; publication
  needs maintainer approval after same-SHA CI. No release claim is made here.
- Independent application (qdagent/qdqc) trial: historical `UNVERIFIED`
  (unchanged).
