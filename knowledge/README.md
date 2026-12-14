# marqdo-knowledge

Deterministic, offline knowledge compiler for Markdown and Marqdo documents.

`marqdo-knowledge` turns a directory of existing `.md` / `.mq.md` files into a
single rebuildable SQLite projection: document structure, heading scopes,
links, imports, function identities and static calls. It is a separate CLI tool
dispatched by `marqdo` through the `marqdo.cli-tool` protocol; it never executes
knowledge, never fetches documents from the network and never rewrites source
files.

```sh
marqdo tool install ./dist/tool.json
cd my-knowledge
marqdo knowledge compile .
marqdo knowledge query '如何判断量子态是否合法' --kind function
marqdo knowledge query '概率归一化' --format markdown
marqdo knowledge check .
```

The only persistent artifact of normal use is `.marqdo/knowledge.sqlite`. It is
derived, can be deleted at any time and is rebuilt from the Markdown sources.
There is no project configuration file, no metadata sidecar, no node manifest
and no separate knowledge IR file.

`compile` records its explicit scope, and `check`/`query` verify freshness
against that recorded scope. This is also how execution history is kept out of
ordinary retrieval: exclude a nested history subtree from the normal compile and
compile the history directory as its own explicit root.

For a reviewed, long-lived scope, keep the globs in a plain UTF-8 file and pass
it explicitly; the resolved patterns are still recorded in the database:

```sh
marqdo knowledge compile project --exclude-from docs/knowledge.scope
```

Pass an absolute scope file path or one relative to the working directory.
Write one glob per line relative to the knowledge root. A UTF-8 BOM at the
start, blank lines and lines starting with `#` are ignored.

A knowledge root may contain several independent Marqdo project roots. The tool
maps each project-relative module path onto the selected root and namespaces
module, function and callable identities with `#scope=<project-root-relative
path>`, so one database can cover a workspace without cross-project binding.
Documents remain keyed by their root-relative path.

A published Std Bundle (`stdlib.json`, no `marqdo.yaml`) is analysed through a
private temporary project root generated from the Bundle metadata. Source bytes
are copied without modification and the temporary manifest is never written
into the Bundle:

```sh
marqdo knowledge compile /path/to/marqdo-stdlib-bundle
```

```sh
marqdo knowledge compile project --exclude 'history/**'   # ordinary knowledge
marqdo knowledge query '归一化' --root project            # history never leaks in
marqdo knowledge compile project/history                  # explicit history range
marqdo knowledge query '上次失败的原因' --root project/history
```


## Release

Current release candidate: **`3.1.1-beta.4`**. The latest published beta on this line is `3.1.1-beta.3`.
See [`CHANGELOG.md`](CHANGELOG.md) and
[`docs/releases/3.1.1-beta.4.md`](docs/releases/3.1.1-beta.4.md) for what is
included and what is explicitly NOT done. CI/CD configuration is described in
[`docs/ci.md`](docs/ci.md); the release procedure is in
[`docs/releasing.md`](docs/releasing.md).

The first stable-version gate is not claimed. The implemented vertical path is
compile/check/query over plain Markdown, the current versionless `marqdo.analysis` and OKF v0.3, with a
single rebuildable SQLite projection, exact/lexical/fuzzy/graph/semantic
channels, slices and explicit opt-in embeddings. [`docs/STATUS.md`](docs/STATUS.md)
is the authoritative capability matrix including **NOT RUN** items (real-model
semantic quality, performance benchmarks, non-Linux platforms, release-archive
cold install). **Do not infer unimplemented behavior from design documents.**

## Building

```sh
cargo build --release --locked
cargo test --workspace --locked
```

The release candidate platform is Linux x86_64. The core CLI used for static
analysis is an external dependency: this tool calls `$MARQDO_BIN` (or the
explicit `--marqdo-bin` development override) with `check ENTRY --emit PATH`.
Plain `.md` documents are parsed by this tool's own CommonMark/GFM projection;
`.mq.md` documents always use the core CLI's current public Analysis contract
(`marqdo.analysis`).

## Commands

```text
marqdo knowledge compile [ROOT] [--exclude GLOB ...] [--exclude-from FILE ...]
    [--rebuild] [--summary] [--json]
marqdo knowledge check [ROOT] [--okf] [--json]
marqdo knowledge query QUERY [--root ROOT] [--exact] [--kind KIND] [--limit N]
    [--depth N] [--relation KIND ...] [--reverse] [--slice document|execution|hybrid]
    [--format markdown|json] [--json] [--snapshot] [--semantic]
```

Use `compile --summary` for counts by diagnostic code and up to three
examples per code. Rerun with the same options, omit `--summary` and use
`--json` for the full diagnostic report. Existing scripts can use
`query --json` as a spelling of `query --format json`.

See [`spec/knowledge.md`](spec/knowledge.md) for the contract,
[`docs/architecture/OVERVIEW.md`](docs/architecture/OVERVIEW.md) for the
internal architecture and `docs/evidence/` for executed
evidence. Release verification: `MARQDO_BIN=/path/to/marqdo scripts/ci.sh release`.

## License

Apache-2.0. See [`LICENSE-APACHE`](LICENSE-APACHE).
