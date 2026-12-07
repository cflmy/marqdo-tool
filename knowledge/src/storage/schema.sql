-- marqdo-knowledge derived database schema (revision 1).
--
-- This file is private to the tool. It is not a public API and it is not a
-- knowledge format: delete the database and rebuild at any time.
--
-- Invariants enforced here:
-- * one build row (singleton) with schema revision and logical snapshot digest;
-- * one document row per root-relative path, exact UTF-8 source bytes;
-- * one node row per canonical key; spans are NULL together and ordered;
-- * one alias row per (alias, context); only unambiguous bindings;
-- * edges keep unresolved targets NULL and a non-NULL target only for
--   'resolved' state; every occurrence has its own row and source span;
-- * search index rows are derived from source structure only;
-- * every foreign key is enforced by the connection (PRAGMA foreign_keys=ON).

CREATE TABLE build (
    id                  INTEGER PRIMARY KEY CHECK (id = 1),
    schema_revision     INTEGER NOT NULL,
    application_id      INTEGER NOT NULL,
    tool_version        TEXT    NOT NULL,
    producer_version    TEXT    NOT NULL,
    core_identity       TEXT    NOT NULL,
    snapshot_digest     TEXT    NOT NULL,
    logical_digest      TEXT    NOT NULL,
    scope_json          TEXT    NOT NULL,
    options_json        TEXT    NOT NULL,
    index_config_json   TEXT    NOT NULL,
    embedding_json      TEXT,
    facts_cache_version INTEGER NOT NULL,
    rebuild_generation  INTEGER NOT NULL,
    complete            INTEGER NOT NULL CHECK (complete IN (0, 1))
);

CREATE TABLE documents (
    id                  INTEGER PRIMARY KEY,
    path                TEXT    NOT NULL UNIQUE,
    format              TEXT    NOT NULL CHECK (format IN ('plain_markdown', 'marqdo')),
    source_digest       TEXT    NOT NULL,
    source              BLOB    NOT NULL,
    title               TEXT    NOT NULL,
    front_matter_json   TEXT,
    document_role       TEXT    NOT NULL CHECK (document_role IN ('native', 'concept', 'index', 'log')),
    okf_json            TEXT,
    analysis_context_id TEXT,
    module_id           TEXT,
    facts_json          TEXT,
    facts_digest        TEXT,
    facts_cache_version INTEGER,
    diagnostic_status   TEXT    NOT NULL CHECK (diagnostic_status IN ('ok', 'warnings')),
    CHECK ((analysis_context_id IS NULL) = (module_id IS NULL)),
    CHECK ((facts_json IS NULL) = (facts_digest IS NULL))
);

CREATE TABLE nodes (
    id              INTEGER PRIMARY KEY,
    canonical_key   TEXT    NOT NULL UNIQUE,
    kind            TEXT    NOT NULL CHECK (kind IN (
                        'document', 'namespace', 'section', 'function',
                        'statement', 'resource', 'external')),
    doc_id          INTEGER REFERENCES documents(id) ON DELETE CASCADE,
    parent_id       INTEGER REFERENCES nodes(id) ON DELETE CASCADE,
    span_start      INTEGER,
    span_end        INTEGER,
    title           TEXT    NOT NULL,
    title_norm      TEXT    NOT NULL,
    symbol_norm     TEXT,
    content_digest  TEXT    NOT NULL,
    semantic_digest TEXT,
    searchable      INTEGER NOT NULL DEFAULT 1 CHECK (searchable IN (0, 1)),
    metadata_json   TEXT    NOT NULL,
    CHECK ((span_start IS NULL) = (span_end IS NULL)),
    CHECK (span_start IS NULL OR (span_start >= 0 AND span_end >= span_start)),
    CHECK (kind IN ('external', 'resource') OR doc_id IS NOT NULL)
);

CREATE INDEX nodes_doc ON nodes(doc_id);
CREATE INDEX nodes_parent ON nodes(parent_id);
CREATE INDEX nodes_kind ON nodes(kind);
CREATE INDEX nodes_title_norm ON nodes(title_norm);
CREATE INDEX nodes_symbol_norm ON nodes(symbol_norm);

CREATE TABLE aliases (
    id         INTEGER PRIMARY KEY,
    alias      TEXT    NOT NULL,
    context_id TEXT    NOT NULL DEFAULT '',
    node_id    INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    UNIQUE (alias, context_id)
);

CREATE INDEX aliases_node ON aliases(node_id);

CREATE TABLE edges (
    id           INTEGER PRIMARY KEY,
    source_id    INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    target_id    INTEGER REFERENCES nodes(id) ON DELETE CASCADE,
    kind         TEXT    NOT NULL CHECK (kind IN ('contains', 'references', 'imports', 'calls')),
    origin       TEXT    NOT NULL CHECK (origin IN ('document', 'analysis')),
    raw_target   TEXT    NOT NULL,
    span_start   INTEGER,
    span_end     INTEGER,
    doc_id       INTEGER REFERENCES documents(id) ON DELETE CASCADE,
    state        TEXT    NOT NULL CHECK (state IN (
                    'resolved', 'not_loaded', 'missing', 'ambiguous',
                    'external', 'out_of_scope', 'invalid', 'dynamic',
                    'unresolved')),
    context_id   TEXT,
    CHECK ((span_start IS NULL) = (span_end IS NULL)),
    CHECK (span_start IS NULL OR (span_start >= 0 AND span_end >= span_start)),
    CHECK ((target_id IS NOT NULL) = (state IN ('resolved', 'external')))
);

CREATE INDEX edges_source ON edges(source_id, kind);
CREATE INDEX edges_target ON edges(target_id, kind);
CREATE INDEX edges_doc ON edges(doc_id);
CREATE INDEX edges_kind ON edges(kind);

CREATE TABLE contexts (
    id                INTEGER PRIMARY KEY,
    context_id        TEXT    NOT NULL UNIQUE,
    entry_module_id   TEXT    NOT NULL,
    root_id           TEXT    NOT NULL,
    identity_kind     TEXT    NOT NULL,
    manifest_digest   TEXT    NOT NULL,
    lock_digest       TEXT    NOT NULL,
    stdlib_digest     TEXT,
    producer_version  TEXT    NOT NULL,
    analysis_digest   TEXT    NOT NULL,
    extensions_json   TEXT    NOT NULL
);

CREATE TABLE inputs (
    path   TEXT    NOT NULL,
    kind   TEXT    NOT NULL CHECK (kind IN ('document', 'manifest', 'lock', 'asset')),
    digest TEXT    NOT NULL,
    size   INTEGER NOT NULL CHECK (size >= 0),
    UNIQUE (path, kind)
);

CREATE TABLE diagnostics (
    id         INTEGER PRIMARY KEY,
    code       TEXT    NOT NULL,
    severity   TEXT    NOT NULL CHECK (severity IN ('error', 'warning')),
    path       TEXT,
    span_start INTEGER,
    span_end   INTEGER,
    message    TEXT    NOT NULL,
    hints_json TEXT    NOT NULL,
    CHECK ((span_start IS NULL) = (span_end IS NULL)),
    CHECK (span_start IS NULL OR (span_start >= 0 AND span_end >= span_start))
);

CREATE TABLE search_units (
    id         INTEGER PRIMARY KEY,
    node_id    INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    doc_id     INTEGER NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    span_start INTEGER NOT NULL,
    span_end   INTEGER NOT NULL,
    title      TEXT    NOT NULL,
    body       TEXT    NOT NULL,
    symbols    TEXT    NOT NULL,
    metadata   TEXT    NOT NULL,
    formula    TEXT    NOT NULL,
    tabular    TEXT    NOT NULL,
    links      TEXT    NOT NULL,
    CHECK (span_end >= span_start)
);

CREATE INDEX search_units_node ON search_units(node_id);
CREATE INDEX search_units_doc ON search_units(doc_id);

CREATE VIRTUAL TABLE search_fts USING fts5(
    title,
    body,
    symbols,
    metadata,
    formula,
    tabular,
    links,
    content = 'search_units',
    content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TABLE grams (
    norm_gram       TEXT    NOT NULL,
    search_unit_id  INTEGER NOT NULL REFERENCES search_units(id) ON DELETE CASCADE,
    field           TEXT    NOT NULL CHECK (field IN ('title', 'symbols', 'metadata', 'body')),
    UNIQUE (norm_gram, search_unit_id, field)
);

CREATE INDEX grams_lookup ON grams(norm_gram);

CREATE TABLE embeddings (
    search_unit_id INTEGER PRIMARY KEY REFERENCES search_units(id) ON DELETE CASCADE,
    content_digest TEXT    NOT NULL,
    model_digest   TEXT    NOT NULL,
    dimension      INTEGER NOT NULL CHECK (dimension > 0),
    vector         BLOB    NOT NULL
);
