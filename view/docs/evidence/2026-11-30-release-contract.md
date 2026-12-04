# View candidate 6af0489 — source-bound version and release contract

Date: 2026-11-30.
Repository: `cflmy/marqdo-view`.
Candidate commit: `6af0489f2bea6014fe67efd6bf759f8f516d2a75`
(branch `codex/issue-19-release-contract`).
Issues: [marqdo-view#19](https://github.com/cflmy/marqdo-view/issues/19)
(release-engineering slice), linked #15/#16/#17 (merged via PR #18).

Executed host: Linux x86_64, glibc 2.43, `rustc 1.100.0 (0ef1bc386
2026-11-09)`, Python 3.14.4.

## 1. Input identity used

* CLI: `marqdo` 3.0.0-rc.6 built from CLI candidate
  `0f87f856dba28e34bbd2743d23b8f9b1fe96424a` (CLI PR #27).
* Bundle: `marqdo-stdlib 0.2.0`,
  tree `sha256:db905508dde89763b9d43b47fc5d52c6a1d5445a91f3c86a550ced43e8aac9d7`.
* The published rc.6 archive was **not** downloaded in this run; the CLI input
  is a local candidate build. Published-artifact acceptance stays `UNVERIFIED`
  and is a consumer/root responsibility.

## 2. Source gates

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo clippy --all-targets --locked -- -D warnings` | PASS |
| `cargo test --locked` | PASS: 177 passed, 0 failed (67 lib + 53 contract + 46 integration + 11 security) |
| `MARQDO_BUILD_SOURCE_SHA=6af0489… bash scripts/package.sh` | PASS: bundle + `marqdo-view-0.3.0-x86_64-unknown-linux-gnu.tar.gz`, sha256 `162f09b629a5862a671cd9089b423b445bd0333e393d49a12e6ae773a64b8f36` |
| `marqdo tool install dist/marqdo-view/tool.json` | PASS (`view 0.3.0`, `marqdo-view`) |
| `marqdo view --version` | PASS: `marqdo-view 0.3.0 (source 6af0489f2bea6014fe67efd6bf759f8f516d2a75)` |
| `marqdo view export examples/circle-area.mq.md --embed --out DIR` | PASS: 1 page / 8 files, `executed: false`, manifest `sha256:e890b4ca…` |
| `marqdo tool remove view` | PASS |

The browser lane (`scripts/test-browser.sh`, real Chromium) and
`scripts/acceptance.sh` G01–G12 were **not** run in this environment; the
previous candidate PR #18 recorded their real-Chromium PASS on its own SHA.
`docs/RELEASE.md` records the release contract, platform matrix and the rule
that a Rust-only run cannot stand in for browser/export acceptance.

## 3. Delivered contract

* `build.rs` embeds `MARQDO_BUILD_SOURCE_SHA`; `--version` prints the long
  identity (`source <40-hex|dev>`) while `-V` keeps `marqdo-view 0.3.0`.
  Release records and MQDH can bind a View asset to the tested commit.
* `docs/RELEASE.md`: release identity, platform matrix (Linux x86_64 supported;
  macOS/Windows `UNVERIFIED`; Linux aarch64 `unsupported`), asset contract
  (bundle + tar.gz + `.sha256` + release record), immutable publication,
  same-SHA gates, maintainer-only publication (CI only notifies root reconcile),
  MQDH consumption contract (`--embed`, Observation-bound export, public
  Analysis 3/Observation 1, no private protocol) and known limitations.

No reader/export/execution behavior changed; no protocol/dependency change.

## 4. Not verified / limits

* Formal `0.3.0` tag/Release assets: **not created** (maintainer action after
  same-SHA CI; the archive above is a local candidate).
* MQDH same-candidate acceptance (View tag + SHA-256 + MQDH SHA): **UNVERIFIED**;
  consumer repository owns that evidence.
* Real-browser acceptance for this exact commit: **UNVERIFIED here** (CI
  browser lane must run on the candidate; not replaced by Rust tests).
* macOS/Windows: **UNVERIFIED**/unsupported.
* Published rc.6 archive consumption: **UNVERIFIED**.
