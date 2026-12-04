# Analysis fixture provenance

`mechanics.json` is a real `marqdo.analysis` revision-3 artefact captured from
the upstream release candidate, not a hand-written example. Tests use it as the
positive fixture for the closed-shape and semantic validator and for the
`DocumentFacts` conversion.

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
- Regenerate with `scripts/regenerate-analysis-fixture.sh SHA256_OF_CORE_BINARY`
  and record the new producer version and binary digest if the contract changes.
  A revision that cannot be consumed by the current validator must be treated as
  a broken producer/consumer pair, never patched into the tests.
