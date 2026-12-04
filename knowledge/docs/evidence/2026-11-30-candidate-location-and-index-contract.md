# Knowledge candidate 3bd9336 — candidate location, evidence status and structure index contract

Date: 2026-11-30.
Repository: `cflmy/marqdo-knowledge`.
Candidate commit: `3bd93363a14243ebc954b382a8a7c41d9bdecc96`
(branch `codex/issue-14-13-location-and-index-contract`).
Issues: [marqdo-knowledge#14](https://github.com/cflmy/marqdo-knowledge/issues/14)
(P1 slice), [#12](https://github.com/cflmy/marqdo-knowledge/issues/12),
[#13](https://github.com/cflmy/marqdo-knowledge/issues/13),
[#7](https://github.com/cflmy/marqdo-knowledge/issues/7),
[#11](https://github.com/cflmy/marqdo-knowledge/issues/11).
Parent tickets: `marqdo#55` §14, `marqdo#56` §2/§4.

Executed host: Linux x86_64, glibc 2.43, `rustc 1.100.0 (0ef1bc386
2026-11-09)`, Python 3.14.4.

## 1. Input identity

* Core CLI: `marqdo` 3.0.0-rc.6 built from CLI candidate
  `0f87f856dba28e34bbd2743d23b8f9b1fe96424a` (CLI PR `#27`; merged after this
  record — regression condition: re-run with the merged CLI SHA/published rc.6
  archive).
* Bundle: `marqdo-stdlib 0.2.0`,
  tree digest `sha256:db905508dde89763b9d43b47fc5d52c6a1d5445a91f3c86a550ced43e8aac9d7`.
* Document-structure contract used as design input:
  `marqdo-cli/spec/document-structure.md` at the same CLI candidate.
* The published rc.6 归档 (`8dc0b006…`) was **not** downloaded here; the
  upstream tracking issue #11 remains `UNVERIFIED` for the public artifact.

## 2. Source gates

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | PASS |
| `cargo test --workspace --locked` | PASS: 140 passed, 0 failed |
| `MARQDO_BIN=<candidate> sh scripts/ci.sh core` | PASS (real-ClI .mq.md tests + workspace tests + example check) |
| `MARQDO_BIN=<candidate> sh scripts/ci.sh release` | PASS: archive `marqdo-knowledge-0.1.0-beta.3-x86_64-unknown-linux-gnu.tar.gz`, sha256 `aeb8288279881542ef1fcd0cf1ebf2e5bc80b9ab0b864d36e7cb28e33f26f007`, smoke `OK` |

Release smoke payload (`dist/RELEASE_INFO.json` smoke summary):

```json
{"archive": "marqdo-knowledge-0.1.0-beta.3-x86_64-unknown-linux-gnu.tar.gz",
 "archive_sha256": "aeb8288279881542ef1fcd0cf1ebf2e5bc80b9ab0b864d36e7cb28e33f26f007",
 "core": "marqdo 3.0.0-rc.6", "database": "current", "documents": 5,
 "query_hits": 4, "schema": "marqdo.knowledge.smoke", "schema_version": 1,
 "source_sha": "3bd93363a14243ebc954b382a8a7c41d9bdecc96",
 "version": "0.1.0-beta.3"}
```

This is a local candidate archive, not a published release.

## 3. Delivered contract (P1 of #14 + #12)

Every query hit now returns two additive optional objects (schema_version stays
1; consumers ignore unknown fields):

* `location`: `module_id`, `unit_id`, `unit_kind`, `anchors[]`, `path[]`,
  `level`, `mode`, `nature`, exact `span`. Built from public Analysis
  `units[]`/`anchors[]` (or this tool's plain-Markdown heading facts); upstream
  identity stays `null` when the document has none and is never fabricated.
* `evidence`: `status` (`current`/`stale`), `source_digest`,
  `snapshot_digest`. `status` follows the database input manifest; a snapshot
  query reports `stale`.
* `nature` is always `unspecified` for now: the current public inputs do not
  declare normative/explanatory/experimental/historical status, and Knowledge
  does not invent metadata syntax.
* `related[].relation` keeps `contains/references/imports/calls`; a Markdown
  link remains a `references` edge and never becomes an import or execution
  dependency.

`spec/knowledge.md` §3.1.1 documents the candidate/evidence contract and §4.1
documents the document-structure index semantics (entry vs navigation,
units/anchors/spans, link≠import≠call, `index.mq.md`, nature,
candidate→exact-read boundary). `tests/query.rs` asserts the fields on a real
compiled project (`hits_return_a_stable_location_and_evidence_status`).

The `graph` unit-node metadata now records `module_id`, `unit_kind`, `anchors`
and `nature` so query assembly needs no second parse and no extra source read.

## 4. Issue mapping

| Issue item | This candidate |
|---|---|
| #14 P1 index semantics contract | spec §4.1 |
| #14 P1 candidate location/evidence schema | spec §3.1.1 + query JSON + test |
| #14 §2 entry/navigation distinction | `entry_module_id` documented; no directory scan; navigation is not executable |
| #14 §3 relation separation | existing edge vocabulary documented; no link→import upgrade |
| #14 §4 nature/authority | `nature: unspecified`, never inferred |
| #14 §5 candidate→exact read | `location` carries module/unit/anchor/span/digest; body reading stays CLI public capability |
| #12 exact refs + freshness | `location` + `evidence.status/current` |
| #13 release evidence | release lane PASS above (local candidate) |
| #7 immutable release transaction | existing package/verify entry exercised; recommendation: close after candidate CI |
| #11 rc.6 upstream | local candidate only; published artifact `UNVERIFIED` |

## 5. Not verified / limits

* macOS/Windows native lanes: **UNVERIFIED** (no runner).
* Published rc.6 archive consumption (#11): **UNVERIFIED**; requires the
  published asset and CI-image refresh.
* Retrieval quality metrics (Recall/MRR/RSS), real-model semantic quality:
  **UNVERIFIED** (unchanged from beta.3 STATUS).
* Formal release/tag for this candidate: **not created**; publication needs
  maintainer approval after same-SHA CI.
* #14 P2/P3 (navigation/authority annotation coverage, cold-start evaluation)
  remain open; this candidate only lands P1 + the #12 contract.
