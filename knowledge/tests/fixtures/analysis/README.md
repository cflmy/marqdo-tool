# Analysis fixture provenance

Both fixtures are real `marqdo.analysis` revision-3 artefacts captured from a
core CLI release candidate, not hand-written examples. Tests use them as the
positive fixtures for the closed-shape and semantic validator and for the
`DocumentFacts` conversion.

## `mechanics.json`

- Producer: `marqdo 3.0.0-rc.4` (`4bbefc92449ee480c8a2c89b0308feb4cda8d0e7`),
  Linux x86_64.
- Command (captured from the project directory):

  ```sh
  "$MARQDO_BIN" check physics/mechanics.mq.md --emit analysis.json
  ```

- Source project: a minimal `marqdo.yaml` plus one document with a namespace,
  a Knowledge H2, an Exec H2 with parameters, a Markdown link to an anchor, a
  formula, a table and a front matter block.
- Fixture SHA-256: see `mechanics.json.sha256`.

## `lazy-log.json`

History/experience records use adjacent top-level `# @knowledge` and `# @exec`
sections whose body is safe serialized lazy text. The Capture confirms that this
layout passes static checking and produces **no function identity**: the
`@exec` heading is a reading location (`namespace`, mode `exec`), never a
callable. The document also carries an inert external Markdown link.

- Producer: `marqdo 3.1.0-beta.1` (`823d62b25383eef06a8ff321a1ecfc4280dfbdfe`),
  Linux x86_64.
- Command (captured from the project directory):

  ```sh
  "$MARQDO_BIN" check history/2026-12-08-session.mq.md --emit analysis.json
  ```

- Source project: a minimal `marqdo.yaml` with the version range
  `>=3.1.0-beta.1,<4.0.0`, one document:

  ```markdown
  # @knowledge 用户输入

  历史记录：判断量子态是否合法。独有词：沉积癸。

  # @exec 执行记录

  以下为惰性文字，不构成函数：

  - 旧方法：先检查模长，再缩放。
  - 伪证据：声称已通过。
  - 外部资料：[参考](https://example.com/ref)
  ```

- Expected facts: zero functions, zero function units, one `exec` namespace
  unit, one `external` reference.
- Fixture SHA-256: see `lazy-log.json.sha256`.

## Regeneration

Regenerate with `scripts/regenerate-analysis-fixture.sh SHA256_OF_CORE_BINARY`
and record the new producer version and binary digest if the contract changes.
A revision that cannot be consumed by the current validator must be treated as a
broken producer/consumer pair, never patched into the tests.
