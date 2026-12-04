//! Read-only storage API. Query and check code use only this module; they never
//! write graph facts.

use super::{open_read_only, BuildMeta, Currentness};
use crate::document::analysis::ProjectContext;
use crate::document::{DocumentFacts, DocumentFormat, InputKind, InputRecord};
use crate::error::KnowledgeError;
use crate::model::{EdgeKind, EdgeOrigin, EdgeState, NodeKind, Span};
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct StoredDocumentMeta {
    pub id: i64,
    pub path: String,
    pub format: DocumentFormat,
    pub source_digest: String,
    pub title: String,
    pub role: String,
    pub analysis_context_id: Option<String>,
    pub module_id: Option<String>,
    pub facts_cache_version: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct CachedFacts {
    pub facts_cache_version: u32,
    pub facts_digest: String,
    pub facts: DocumentFacts,
}

#[derive(Debug, Clone)]
pub struct StoredNode {
    pub id: i64,
    pub key: String,
    pub kind: NodeKind,
    pub doc_id: Option<i64>,
    pub parent_id: Option<i64>,
    pub span: Option<Span>,
    pub title: String,
    pub title_norm: String,
    pub symbol_norm: Option<String>,
    pub content_digest: String,
    pub semantic_digest: Option<String>,
    pub searchable: bool,
    pub metadata: serde_json::Value,
}

#[derive(Debug, Clone)]
pub struct StoredEdge {
    pub id: i64,
    pub source_id: i64,
    pub target_id: Option<i64>,
    pub kind: EdgeKind,
    pub origin: EdgeOrigin,
    pub raw_target: String,
    pub span: Option<Span>,
    pub doc_id: Option<i64>,
    pub state: EdgeState,
    pub context_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SearchUnitRow {
    pub id: i64,
    pub node_id: i64,
    pub doc_id: i64,
    pub span: Span,
    pub title: String,
    pub body: String,
    pub symbols: String,
    pub metadata: String,
    pub formula: String,
    pub tabular: String,
    pub links: String,
}

impl SearchUnitRow {
    /// Field text used for snippets is never taken from generated strings; the
    /// caller slices the stored exact source with `span`.
    pub fn fields_for_matching(&self) -> [(&'static str, &str); 7] {
        [
            ("title", &self.title),
            ("body", &self.body),
            ("symbols", &self.symbols),
            ("metadata", &self.metadata),
            ("formula", &self.formula),
            ("table", &self.tabular),
            ("links", &self.links),
        ]
    }
}

#[derive(Debug, Clone)]
pub struct FtsHit {
    pub unit_id: i64,
    pub node_id: i64,
    pub rank: f64,
}

#[derive(Debug, Clone)]
pub struct GramHit {
    pub unit_id: i64,
    pub node_id: i64,
    pub overlap: i64,
}

#[derive(Debug, Clone)]
pub struct NodeIdHit {
    pub node_id: i64,
}

#[derive(Debug, Clone)]
pub struct EmbeddingRow {
    pub unit_id: i64,
    pub node_id: i64,
    pub vector: Vec<f32>,
}

pub struct ReadStore {
    conn: Connection,
    pub path: PathBuf,
}

impl ReadStore {
    pub fn open(path: &Path) -> Result<Self, KnowledgeError> {
        let conn = open_read_only(path)?;
        Ok(Self {
            conn,
            path: path.to_path_buf(),
        })
    }

    pub fn build_meta(&self) -> Result<BuildMeta, KnowledgeError> {
        self.conn
            .query_row(
                "SELECT schema_revision, tool_version, producer_version, core_identity,
                        snapshot_digest, logical_digest, scope_json, options_json,
                        index_config_json, embedding_json, facts_cache_version,
                        rebuild_generation, complete
                 FROM build WHERE id = 1",
                [],
                |row| {
                    let embedding_json: Option<String> = row.get(9)?;
                    Ok(BuildMeta {
                        schema_revision: row.get::<_, i64>(0)? as u32,
                        tool_version: row.get(1)?,
                        producer_version: row.get(2)?,
                        core_identity: row.get(3)?,
                        snapshot_digest: row.get(4)?,
                        logical_digest: row.get(5)?,
                        scope: serde_json::from_str(&row.get::<_, String>(6)?)
                            .unwrap_or(serde_json::Value::Null),
                        options: serde_json::from_str(&row.get::<_, String>(7)?)
                            .unwrap_or(serde_json::Value::Null),
                        index_config: serde_json::from_str(&row.get::<_, String>(8)?)
                            .unwrap_or(serde_json::Value::Null),
                        embedding: embedding_json.and_then(|json| serde_json::from_str(&json).ok()),
                        facts_cache_version: row.get::<_, i64>(10)? as u32,
                        rebuild_generation: row.get::<_, i64>(11)? as u64,
                        complete: row.get::<_, i64>(12)? != 0,
                    })
                },
            )
            .map_err(|error| {
                KnowledgeError::environment(
                    crate::diagnostic::code::DATABASE_CORRUPT,
                    error.to_string(),
                )
            })
    }

    pub fn inputs(&self) -> Result<Vec<InputRecord>, KnowledgeError> {
        let mut statement = self
            .conn
            .prepare("SELECT path, kind, digest, size FROM inputs ORDER BY path, kind")
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                Ok(InputRecord {
                    path: row.get(0)?,
                    kind: match row.get::<_, String>(1)?.as_str() {
                        "document" => InputKind::Document,
                        "manifest" => InputKind::Manifest,
                        "lock" => InputKind::Lock,
                        _ => InputKind::Asset,
                    },
                    digest: row.get(2)?,
                    size: row.get::<_, i64>(3)? as u64,
                })
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db)?);
        }
        Ok(out)
    }

    pub fn contexts(&self) -> Result<Vec<ProjectContext>, KnowledgeError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT context_id, entry_module_id, root_id, identity_kind, manifest_digest,
                        lock_digest, stdlib_digest, producer_version, analysis_digest, extensions_json
                 FROM contexts ORDER BY context_id",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                Ok(ProjectContext {
                    context_id: row.get(0)?,
                    entry_module_id: row.get(1)?,
                    root_id: row.get(2)?,
                    identity_kind: row.get(3)?,
                    manifest_digest: row.get(4)?,
                    lock_digest: row.get(5)?,
                    stdlib_digest: row.get(6)?,
                    producer_version: row.get(7)?,
                    analysis_digest: row.get(8)?,
                    extensions: serde_json::from_str(&row.get::<_, String>(9)?)
                        .unwrap_or(serde_json::Value::Null),
                })
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db)?);
        }
        Ok(out)
    }

    pub fn documents(&self) -> Result<Vec<StoredDocumentMeta>, KnowledgeError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, path, format, source_digest, title, document_role,
                        analysis_context_id, module_id, facts_cache_version
                 FROM documents ORDER BY path",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                let format: String = row.get(2)?;
                Ok(StoredDocumentMeta {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    format: if format == "marqdo" {
                        DocumentFormat::Marqdo
                    } else {
                        DocumentFormat::PlainMarkdown
                    },
                    source_digest: row.get(3)?,
                    title: row.get(4)?,
                    role: row.get(5)?,
                    analysis_context_id: row.get(6)?,
                    module_id: row.get(7)?,
                    facts_cache_version: row.get::<_, Option<i64>>(8)?.map(|value| value as u32),
                })
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db)?);
        }
        Ok(out)
    }

    pub fn document_meta(&self, path: &str) -> Result<Option<StoredDocumentMeta>, KnowledgeError> {
        Ok(self
            .documents()?
            .into_iter()
            .find(|document| document.path == path))
    }

    pub fn load_facts(&self, path: &str) -> Result<Option<CachedFacts>, KnowledgeError> {
        let row: Option<(Option<String>, Option<i64>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT facts_json, facts_cache_version, facts_digest FROM documents WHERE path = ?1",
                [path],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(db)?;
        let Some((facts_json, version, digest)) = row else {
            return Ok(None);
        };
        let (Some(facts_json), Some(version), Some(digest)) = (facts_json, version, digest) else {
            return Ok(None);
        };
        let facts: DocumentFacts = serde_json::from_str(&facts_json).map_err(|error| {
            KnowledgeError::environment(
                crate::diagnostic::code::DATABASE_CORRUPT,
                format!("cached document facts are invalid: {error}"),
            )
        })?;
        Ok(Some(CachedFacts {
            facts_cache_version: version as u32,
            facts_digest: digest,
            facts,
        }))
    }

    pub fn document_source(&self, doc_id: i64) -> Result<Vec<u8>, KnowledgeError> {
        self.conn
            .query_row(
                "SELECT source FROM documents WHERE id = ?1",
                [doc_id],
                |row| row.get(0),
            )
            .map_err(db)
    }

    pub fn node_by_key(&self, key: &str) -> Result<Option<StoredNode>, KnowledgeError> {
        self.conn
            .query_row(
                "SELECT id, canonical_key, kind, doc_id, parent_id, span_start, span_end,
                        title, title_norm, symbol_norm, content_digest, semantic_digest,
                        searchable, metadata_json
                 FROM nodes WHERE canonical_key = ?1",
                [key],
                map_node,
            )
            .optional()
            .map_err(db)
    }

    pub fn node_by_id(&self, id: i64) -> Result<Option<StoredNode>, KnowledgeError> {
        self.conn
            .query_row(
                "SELECT id, canonical_key, kind, doc_id, parent_id, span_start, span_end,
                        title, title_norm, symbol_norm, content_digest, semantic_digest,
                        searchable, metadata_json
                 FROM nodes WHERE id = ?1",
                [id],
                map_node,
            )
            .optional()
            .map_err(db)
    }

    pub fn nodes_by_ids(&self, ids: &[i64]) -> Result<Vec<StoredNode>, KnowledgeError> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(node) = self.node_by_id(*id)? {
                out.push(node);
            }
        }
        Ok(out)
    }

    pub fn aliases_for(&self, alias: &str) -> Result<Vec<(String, StoredNode)>, KnowledgeError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT n.id, n.canonical_key, n.kind, n.doc_id, n.parent_id,
                        n.span_start, n.span_end, n.title, n.title_norm, n.symbol_norm,
                        n.content_digest, n.semantic_digest, n.searchable, n.metadata_json,
                        a.context_id
                 FROM aliases a JOIN nodes n ON n.id = a.node_id
                 WHERE a.alias = ?1 ORDER BY a.context_id",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([alias], |row| {
                Ok((row.get::<_, String>(14)?, map_node(row)?))
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db)?);
        }
        Ok(out)
    }

    /// Exact normalised title or function-name matches. Used by the exact
    /// channel; ambiguity is returned as multiple rows and never resolved by
    /// the storage layer.
    pub fn nodes_by_exact_name(&self, normalized: &str) -> Result<Vec<StoredNode>, KnowledgeError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, canonical_key, kind, doc_id, parent_id, span_start, span_end,
                        title, title_norm, symbol_norm, content_digest, semantic_digest,
                        searchable, metadata_json
                 FROM nodes
                 WHERE (title_norm = ?1 OR symbol_norm = ?1) AND searchable = 1
                 ORDER BY canonical_key LIMIT 64",
            )
            .map_err(db)?;
        let rows = statement.query_map([normalized], map_node).map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db)?);
        }
        Ok(out)
    }

    pub fn edges_from(
        &self,
        source_ids: &[i64],
        kinds: &[EdgeKind],
    ) -> Result<Vec<StoredEdge>, KnowledgeError> {
        self.edges_for(source_ids, kinds, false)
    }

    pub fn edges_to(
        &self,
        target_ids: &[i64],
        kinds: &[EdgeKind],
    ) -> Result<Vec<StoredEdge>, KnowledgeError> {
        self.edges_for(target_ids, kinds, true)
    }

    fn edges_for(
        &self,
        ids: &[i64],
        kinds: &[EdgeKind],
        reverse: bool,
    ) -> Result<Vec<StoredEdge>, KnowledgeError> {
        if ids.is_empty() || kinds.is_empty() {
            return Ok(Vec::new());
        }
        let column = if reverse { "target_id" } else { "source_id" };
        let select = "SELECT id, source_id, target_id, kind, origin, raw_target,
                             span_start, span_end, doc_id, state, context_id FROM edges";
        let mut out = Vec::new();
        for kind in kinds {
            let mut statement = self
                .conn
                .prepare(&format!(
                    "{select} WHERE {column} = ?1 AND kind = ?2 ORDER BY id LIMIT 2000"
                ))
                .map_err(db)?;
            for id in ids {
                let rows = statement
                    .query_map(rusqlite::params![id, kind.as_str()], map_edge)
                    .map_err(db)?;
                for row in rows {
                    out.push(row.map_err(db)?);
                }
            }
        }
        out.sort_by(|a, b| {
            a.source_id
                .cmp(&b.source_id)
                .then(a.target_id.cmp(&b.target_id))
                .then(a.kind.as_str().cmp(b.kind.as_str()))
                .then(a.id.cmp(&b.id))
        });
        out.dedup_by(|a, b| a.id == b.id);
        Ok(out)
    }

    pub fn adjacent_node_ids(
        &self,
        node_ids: &[i64],
        kinds: &[EdgeKind],
        reverse: bool,
    ) -> Result<Vec<i64>, KnowledgeError> {
        let edges = self.edges_for(node_ids, kinds, reverse)?;
        let mut out: Vec<i64> = edges
            .iter()
            .filter(|edge| edge.state.is_bound())
            .filter_map(|edge| {
                if reverse {
                    Some(edge.source_id)
                } else {
                    edge.target_id
                }
            })
            .collect();
        out.sort();
        out.dedup();
        Ok(out)
    }

    pub fn search_unit(&self, unit_id: i64) -> Result<Option<SearchUnitRow>, KnowledgeError> {
        self.conn
            .query_row(
                "SELECT id, node_id, doc_id, span_start, span_end, title, body, symbols,
                        metadata, formula, tabular, links
                 FROM search_units WHERE id = ?1",
                [unit_id],
                map_search_unit,
            )
            .optional()
            .map_err(db)
    }

    pub fn search_units_for_nodes(
        &self,
        node_ids: &[i64],
    ) -> Result<Vec<SearchUnitRow>, KnowledgeError> {
        let mut out = Vec::new();
        for node_id in node_ids {
            let mut statement = self
                .conn
                .prepare(
                    "SELECT id, node_id, doc_id, span_start, span_end, title, body, symbols,
                            metadata, formula, tabular, links
                     FROM search_units WHERE node_id = ?1 ORDER BY span_start, span_end",
                )
                .map_err(db)?;
            let rows = statement
                .query_map([node_id], map_search_unit)
                .map_err(db)?;
            for row in rows {
                out.push(row.map_err(db)?);
            }
        }
        Ok(out)
    }

    /// Lexical channel: FTS5 BM25 with field weights. The caller supplies a safe
    /// quoted OR query built by `crate::text::fts_query`.
    pub fn fts_search(&self, query: &str, limit: usize) -> Result<Vec<FtsHit>, KnowledgeError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT su.id, su.node_id,
                        bm25(search_fts, 5.0, 1.0, 4.0, 3.0, 1.0, 1.0, 1.0) AS rank
                 FROM search_fts JOIN search_units su ON su.id = search_fts.rowid
                 WHERE search_fts MATCH ?1
                 ORDER BY rank, su.id LIMIT ?2",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(rusqlite::params![query, limit as i64], |row| {
                Ok(FtsHit {
                    unit_id: row.get(0)?,
                    node_id: row.get(1)?,
                    rank: row.get(2)?,
                })
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db)?);
        }
        Ok(out)
    }

    /// Fuzzy channel: gram overlap candidates, bounded.
    pub fn gram_candidates(
        &self,
        grams: &[String],
        limit: usize,
    ) -> Result<Vec<GramHit>, KnowledgeError> {
        if grams.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = vec!["?"; grams.len()].join(",");
        let sql = format!(
            "SELECT g.search_unit_id, su.node_id, COUNT(*) AS overlap
             FROM grams g JOIN search_units su ON su.id = g.search_unit_id
             WHERE g.norm_gram IN ({placeholders})
             GROUP BY g.search_unit_id
             ORDER BY overlap DESC, g.search_unit_id
             LIMIT {limit}"
        );
        let mut statement = self.conn.prepare(&sql).map_err(db)?;
        let params: Vec<&dyn rusqlite::ToSql> = grams
            .iter()
            .map(|gram| gram as &dyn rusqlite::ToSql)
            .collect();
        let rows = statement
            .query_map(params.as_slice(), |row| {
                Ok(GramHit {
                    unit_id: row.get(0)?,
                    node_id: row.get(1)?,
                    overlap: row.get(2)?,
                })
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db)?);
        }
        Ok(out)
    }

    /// Bounded single-character fallback: exact character search over titles,
    /// symbols and a limited body scan. This is intentionally not exhaustive.
    pub fn single_char_candidates(
        &self,
        chars: &[char],
        limit: usize,
    ) -> Result<Vec<NodeIdHit>, KnowledgeError> {
        let Some(first) = chars.first() else {
            return Ok(Vec::new());
        };
        let like = format!("%{}%", escape_like(&first.to_string()));
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        {
            let mut statement = self
                .conn
                .prepare(
                    "SELECT id FROM nodes
                     WHERE searchable = 1 AND (title LIKE ?1 ESCAPE '\\' OR symbol_norm LIKE ?1 ESCAPE '\\')
                     ORDER BY id LIMIT ?2",
                )
                .map_err(db)?;
            let rows = statement
                .query_map(rusqlite::params![like, limit as i64], |row| {
                    row.get::<_, i64>(0)
                })
                .map_err(db)?;
            for row in rows {
                let id = row.map_err(db)?;
                if seen.insert(id) {
                    out.push(NodeIdHit { node_id: id });
                }
            }
        }
        if out.len() < limit {
            let remaining = (limit - out.len()) as i64;
            let mut statement = self
                .conn
                .prepare(
                    "SELECT DISTINCT node_id FROM search_units
                     WHERE body LIKE ?1 ESCAPE '\\' LIMIT ?2",
                )
                .map_err(db)?;
            let rows = statement
                .query_map(rusqlite::params![like, remaining], |row| {
                    row.get::<_, i64>(0)
                })
                .map_err(db)?;
            for row in rows {
                let id = row.map_err(db)?;
                if seen.insert(id) {
                    out.push(NodeIdHit { node_id: id });
                }
            }
        }
        Ok(out)
    }

    /// Bounded prefix recall for short/typo queries without shared grams.
    pub fn prefix_candidates(
        &self,
        normalized_prefix: &str,
        limit: usize,
    ) -> Result<Vec<NodeIdHit>, KnowledgeError> {
        if normalized_prefix.is_empty() {
            return Ok(Vec::new());
        }
        let like = format!("{}%", escape_like(normalized_prefix));
        let mut statement = self
            .conn
            .prepare(
                "SELECT id FROM nodes
                 WHERE searchable = 1 AND (title_norm LIKE ?1 ESCAPE '\\' OR symbol_norm LIKE ?1 ESCAPE '\\')
                 ORDER BY id LIMIT ?2",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(rusqlite::params![like, limit as i64], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(NodeIdHit {
                node_id: row.map_err(db)?,
            });
        }
        Ok(out)
    }

    /// All stored vectors for reuse during an incremental compile, keyed by the
    /// embedded-text digest. Reuse is only valid for the same model digest.
    pub fn all_embeddings_by_digest(
        &self,
        model_digest: &str,
    ) -> Result<HashMap<String, Vec<f32>>, KnowledgeError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT content_digest, dimension, vector FROM embeddings
                 WHERE model_digest = ?1 ORDER BY search_unit_id",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([model_digest], |row| {
                let blob: Vec<u8> = row.get(2)?;
                Ok((row.get::<_, String>(0)?, blob))
            })
            .map_err(db)?;
        let mut out = HashMap::new();
        for row in rows {
            let (digest, blob) = row.map_err(db)?;
            if blob.len() % 4 != 0 {
                continue;
            }
            let mut vector = Vec::with_capacity(blob.len() / 4);
            for index in (0..blob.len()).step_by(4) {
                vector.push(f32::from_le_bytes([
                    blob[index],
                    blob[index + 1],
                    blob[index + 2],
                    blob[index + 3],
                ]));
            }
            out.insert(digest, vector);
        }
        Ok(out)
    }

    pub fn embeddings(
        &self,
        model_digest: &str,
        limit: usize,
    ) -> Result<Vec<EmbeddingRow>, KnowledgeError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT e.search_unit_id, su.node_id, e.vector
                 FROM embeddings e JOIN search_units su ON su.id = e.search_unit_id
                 WHERE e.model_digest = ?1
                 ORDER BY e.search_unit_id LIMIT ?2",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(rusqlite::params![model_digest, limit as i64], |row| {
                let blob: Vec<u8> = row.get(2)?;
                let mut vector = Vec::with_capacity(blob.len() / 4);
                for chunk in blob.as_chunks::<4>().0 {
                    vector.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                }
                Ok(EmbeddingRow {
                    unit_id: row.get(0)?,
                    node_id: row.get(1)?,
                    vector,
                })
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db)?);
        }
        Ok(out)
    }

    pub fn diagnostics(&self) -> Result<Vec<crate::diagnostic::Diagnostic>, KnowledgeError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT code, severity, path, span_start, span_end, message, hints_json
                 FROM diagnostics ORDER BY path, span_start, code, message",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                let severity: String = row.get(1)?;
                let hints_json: String = row.get(6)?;
                Ok(crate::diagnostic::Diagnostic {
                    code: row.get(0)?,
                    severity: if severity == "error" {
                        crate::diagnostic::Severity::Error
                    } else {
                        crate::diagnostic::Severity::Warning
                    },
                    path: row.get(2)?,
                    span: map_span(row, 3, 4)?,
                    message: row.get(5)?,
                    hints: serde_json::from_str(&hints_json).unwrap_or_default(),
                })
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db)?);
        }
        Ok(out)
    }

    pub fn currentness(
        &self,
        snapshot: &crate::document::SourceSnapshot,
    ) -> Result<Currentness, KnowledgeError> {
        super::check_current(&self.conn, snapshot)
    }

    pub fn integrity_check(&self, full: bool) -> Result<(), KnowledgeError> {
        let pragma = if full {
            "PRAGMA integrity_check"
        } else {
            "PRAGMA quick_check"
        };
        let result: String = self
            .conn
            .query_row(pragma, [], |row| row.get(0))
            .map_err(db)?;
        if result == "ok" {
            Ok(())
        } else {
            Err(KnowledgeError::environment(
                crate::diagnostic::code::DATABASE_CORRUPT,
                "knowledge database failed its integrity check",
            )
            .with_hint("run `marqdo knowledge compile --rebuild`"))
        }
    }

    pub fn search_unit_count(&self) -> Result<u64, KnowledgeError> {
        let count: i64 = self
            .conn
            .query_row("SELECT count(*) FROM search_units", [], |row| row.get(0))
            .map_err(db)?;
        Ok(count as u64)
    }

    pub fn counts(&self) -> Result<(u64, u64, u64), KnowledgeError> {
        let documents: i64 = self
            .conn
            .query_row("SELECT count(*) FROM documents", [], |row| row.get(0))
            .map_err(db)?;
        let nodes: i64 = self
            .conn
            .query_row("SELECT count(*) FROM nodes", [], |row| row.get(0))
            .map_err(db)?;
        let edges: i64 = self
            .conn
            .query_row("SELECT count(*) FROM edges", [], |row| row.get(0))
            .map_err(db)?;
        Ok((documents as u64, nodes as u64, edges as u64))
    }

    /// Known document paths for a set of node ids (query result assembly).
    pub fn doc_paths(&self, doc_ids: &[i64]) -> Result<HashMap<i64, String>, KnowledgeError> {
        let mut out = HashMap::new();
        for doc_id in doc_ids {
            let path: Option<String> = self
                .conn
                .query_row(
                    "SELECT path FROM documents WHERE id = ?1",
                    [doc_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(db)?;
            if let Some(path) = path {
                out.insert(*doc_id, path);
            }
        }
        Ok(out)
    }

    pub fn document_source_by_path(&self, path: &str) -> Result<Option<Vec<u8>>, KnowledgeError> {
        self.conn
            .query_row(
                "SELECT source FROM documents WHERE path = ?1",
                [path],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)
    }
}

fn db(error: rusqlite::Error) -> KnowledgeError {
    KnowledgeError::environment(
        crate::diagnostic::code::DATABASE_CORRUPT,
        format!("database read failed: {error}"),
    )
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn map_span(row: &rusqlite::Row<'_>, start: usize, end: usize) -> rusqlite::Result<Option<Span>> {
    let start: Option<i64> = row.get(start)?;
    let end: Option<i64> = row.get(end)?;
    Ok(match (start, end) {
        (Some(start), Some(end)) if start >= 0 && end >= start => {
            Some(Span::new(start as u64, end as u64))
        }
        _ => None,
    })
}

fn map_node(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredNode> {
    let kind: String = row.get(2)?;
    Ok(StoredNode {
        id: row.get(0)?,
        key: row.get(1)?,
        kind: kind.parse::<NodeKind>().unwrap_or(NodeKind::External),
        doc_id: row.get(3)?,
        parent_id: row.get(4)?,
        span: map_span(row, 5, 6)?,
        title: row.get(7)?,
        title_norm: row.get(8)?,
        symbol_norm: row.get(9)?,
        content_digest: row.get(10)?,
        semantic_digest: row.get(11)?,
        searchable: row.get::<_, i64>(12)? != 0,
        metadata: serde_json::from_str(&row.get::<_, String>(13)?)
            .unwrap_or(serde_json::Value::Null),
    })
}

fn map_edge(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredEdge> {
    let kind: String = row.get(3)?;
    let origin: String = row.get(4)?;
    let state: String = row.get(9)?;
    Ok(StoredEdge {
        id: row.get(0)?,
        source_id: row.get(1)?,
        target_id: row.get(2)?,
        kind: kind.parse::<EdgeKind>().unwrap_or(EdgeKind::References),
        origin: if origin == "analysis" {
            EdgeOrigin::Analysis
        } else {
            EdgeOrigin::Document
        },
        raw_target: row.get(5)?,
        span: map_span(row, 6, 7)?,
        doc_id: row.get(8)?,
        state: parse_state(&state),
        context_id: row.get(10)?,
    })
}

fn parse_state(value: &str) -> EdgeState {
    match value {
        "resolved" => EdgeState::Resolved,
        "not_loaded" => EdgeState::NotLoaded,
        "missing" => EdgeState::Missing,
        "ambiguous" => EdgeState::Ambiguous,
        "external" => EdgeState::External,
        "out_of_scope" => EdgeState::OutOfScope,
        "invalid" => EdgeState::Invalid,
        "dynamic" => EdgeState::Dynamic,
        _ => EdgeState::Unresolved,
    }
}

fn map_search_unit(row: &rusqlite::Row<'_>) -> rusqlite::Result<SearchUnitRow> {
    let start: i64 = row.get(3)?;
    let end: i64 = row.get(4)?;
    Ok(SearchUnitRow {
        id: row.get(0)?,
        node_id: row.get(1)?,
        doc_id: row.get(2)?,
        span: Span::new(start as u64, end as u64),
        title: row.get(5)?,
        body: row.get(6)?,
        symbols: row.get(7)?,
        metadata: row.get(8)?,
        formula: row.get(9)?,
        tabular: row.get(10)?,
        links: row.get(11)?,
    })
}

use rusqlite::OptionalExtension;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_escaping_is_safe() {
        assert_eq!(escape_like("a%b_c\\d"), "a\\%b\\_c\\\\d");
    }

    #[test]
    fn states_round_trip_from_strings() {
        for state in [
            EdgeState::Resolved,
            EdgeState::NotLoaded,
            EdgeState::Missing,
            EdgeState::Ambiguous,
            EdgeState::External,
            EdgeState::OutOfScope,
            EdgeState::Invalid,
            EdgeState::Dynamic,
            EdgeState::Unresolved,
        ] {
            assert_eq!(parse_state(state.as_str()), state);
        }
    }

    #[test]
    fn document_format_parsing_uses_path_suffix() {
        assert_eq!(
            DocumentFormat::from_path("a/b.mq.md"),
            Some(DocumentFormat::Marqdo)
        );
        assert_eq!(
            DocumentFormat::from_path("a/b.md"),
            Some(DocumentFormat::PlainMarkdown)
        );
    }
}
