//! Bounded knowledge slices: document, execution and hybrid.
//!
//! A slice returns exact original source pieces with their paths and spans. It
//! is reading material, never a runnable program and never a rewritten summary.
//! Planning (graph traversal) is separate from materialisation (source slices)
//! so traversal never needs to load unrelated document sources.

use crate::error::KnowledgeError;
use crate::model::{EdgeKind, NodeKind, Span};
use crate::storage::read::{ReadStore, StoredDocumentMeta, StoredNode};
use std::collections::{HashMap, HashSet};

/// Default slice byte budget (development specification §9).
pub const DEFAULT_SLICE_BUDGET: usize = 32 * 1024;
/// Hard upper bound regardless of user input.
pub const MAX_SLICE_BUDGET: usize = 1024 * 1024;
const MAX_SLICE_NODES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceMode {
    Document,
    Execution,
    Hybrid,
}

impl SliceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SliceMode::Document => "document",
            SliceMode::Execution => "execution",
            SliceMode::Hybrid => "hybrid",
        }
    }

    fn relations(self) -> Vec<EdgeKind> {
        match self {
            SliceMode::Document => vec![EdgeKind::Contains, EdgeKind::References],
            SliceMode::Execution => vec![EdgeKind::Calls, EdgeKind::Imports],
            SliceMode::Hybrid => vec![
                EdgeKind::Contains,
                EdgeKind::References,
                EdgeKind::Calls,
                EdgeKind::Imports,
            ],
        }
    }

    fn includes_module_context(self) -> bool {
        matches!(self, SliceMode::Execution | SliceMode::Hybrid)
    }
}

#[derive(Debug, Clone)]
pub struct SlicePolicy {
    pub mode: SliceMode,
    pub depth: usize,
    pub reverse: bool,
    pub byte_budget: usize,
}

impl Default for SlicePolicy {
    fn default() -> Self {
        Self {
            mode: SliceMode::Document,
            depth: 1,
            reverse: false,
            byte_budget: DEFAULT_SLICE_BUDGET,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlannedPiece {
    pub node: StoredNode,
    pub relation: String,
    pub direction: String,
    /// Module context pieces contribute structure/imports, not duplicated text.
    pub include_text: bool,
}

#[derive(Debug, Clone)]
pub struct SlicePlan {
    pub seed: StoredNode,
    pub pieces: Vec<PlannedPiece>,
    pub truncated: bool,
    pub mode: SliceMode,
}

#[derive(Debug, Clone)]
pub struct SlicePiece {
    pub node: StoredNode,
    pub doc_path: Option<String>,
    pub span: Option<Span>,
    pub text: String,
    pub relation: String,
    pub direction: String,
    pub gap: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Slice {
    pub mode: SliceMode,
    pub seed: StoredNode,
    pub pieces: Vec<SlicePiece>,
    pub complete: bool,
    pub truncated: bool,
    pub returned_bytes: usize,
    pub byte_budget: usize,
}

/// Traverse the graph around the seed. Uses only node/edge rows.
pub fn plan(
    store: &ReadStore,
    seed: &StoredNode,
    documents: &HashMap<i64, StoredDocumentMeta>,
    policy: &SlicePolicy,
) -> Result<SlicePlan, KnowledgeError> {
    let relations = policy.mode.relations();
    let mut pieces: Vec<PlannedPiece> = Vec::new();
    let mut visited: HashSet<i64> = HashSet::new();
    visited.insert(seed.id);
    pieces.push(PlannedPiece {
        node: seed.clone(),
        relation: "seed".into(),
        direction: "self".into(),
        include_text: true,
    });
    let mut truncated = false;

    // Execution/hybrid slices include the owning module document for its imports
    // and context, but never duplicate its full text.
    let mut frontier: Vec<(i64, usize)> = Vec::new();
    if policy.mode.includes_module_context() {
        if let Some(doc_id) = seed.doc_id {
            if let Some(meta) = documents.get(&doc_id) {
                let key = crate::graph::identity::document_key(&meta.path);
                if let Some(document) = store.node_by_key(key.as_str())? {
                    if visited.insert(document.id) {
                        pieces.push(PlannedPiece {
                            node: document.clone(),
                            relation: "module".into(),
                            direction: "owner".into(),
                            include_text: false,
                        });
                        frontier.push((document.id, 1));
                    }
                }
            }
        }
    }
    frontier.push((seed.id, 0));

    while let Some((current, depth)) = frontier.pop() {
        if depth >= policy.depth {
            continue;
        }
        let mut neighbours = Vec::new();
        for kind in &relations {
            neighbours.extend(neighbours_of(store, current, *kind, policy.reverse)?);
        }
        neighbours.sort();
        neighbours.dedup_by(|a, b| a.0 == b.0);
        for (neighbour, relation, direction) in neighbours {
            if pieces.len() >= MAX_SLICE_NODES {
                truncated = true;
                break;
            }
            if !visited.insert(neighbour) {
                continue;
            }
            let Some(node) = store.node_by_id(neighbour)? else {
                continue;
            };
            if matches!(node.kind, NodeKind::Statement) {
                continue;
            }
            pieces.push(PlannedPiece {
                node,
                relation,
                direction,
                include_text: true,
            });
            if depth + 1 < policy.depth {
                frontier.push((neighbour, depth + 1));
            }
        }
    }
    // Deterministic order: seed, module context, then relation/direction/key.
    let mut rest: Vec<PlannedPiece> = pieces.split_off(1);
    let module: Vec<PlannedPiece> = rest
        .iter()
        .filter(|piece| piece.relation == "module")
        .cloned()
        .collect();
    rest.retain(|piece| piece.relation != "module");
    rest.sort_by(|a, b| {
        a.relation
            .cmp(&b.relation)
            .then(a.direction.cmp(&b.direction))
            .then(a.node.key.cmp(&b.node.key))
    });
    let mut ordered = vec![pieces.remove(0)];
    ordered.extend(module);
    ordered.extend(rest);
    Ok(SlicePlan {
        seed: seed.clone(),
        pieces: ordered,
        truncated,
        mode: policy.mode,
    })
}

/// Materialise exact source text with a deterministic byte budget.
pub fn materialize<F>(
    plan: SlicePlan,
    documents: &HashMap<i64, StoredDocumentMeta>,
    policy: &SlicePolicy,
    mut load_source: F,
) -> Result<Slice, KnowledgeError>
where
    F: FnMut(i64) -> Result<Option<Vec<u8>>, KnowledgeError>,
{
    let budget = policy.byte_budget.clamp(1, MAX_SLICE_BUDGET);
    let mut used = 0usize;
    let mut truncated = plan.truncated;
    let mut pieces = Vec::new();
    for planned in plan.pieces {
        let doc_path = planned
            .node
            .doc_id
            .and_then(|doc_id| documents.get(&doc_id).map(|meta| meta.path.clone()));
        let mut text = String::new();
        if planned.include_text {
            if let (Some(doc_id), Some(span)) = (planned.node.doc_id, planned.node.span) {
                if let Some(source) = load_source(doc_id)? {
                    if let Some(slice) = span.slice(&source) {
                        text = slice.to_string();
                    }
                }
            }
        }
        // Truncate the seed (or an oversized piece) on a UTF-8 boundary.
        if !text.is_empty() && used + text.len() > budget {
            let remaining = budget.saturating_sub(used);
            text = truncate_utf8(&text, remaining);
            truncated = true;
            if text.is_empty() {
                continue;
            }
        }
        used += text.len();
        let gap = if text.is_empty() {
            Some(match planned.node.kind {
                NodeKind::External => {
                    "external target: no local source is available (static closure gap)".to_string()
                }
                NodeKind::Document => "module context: imports only".to_string(),
                _ => "node has no source text".to_string(),
            })
        } else {
            None
        };
        let node_span = planned.node.span;
        pieces.push(SlicePiece {
            node: planned.node,
            doc_path,
            span: node_span,
            text,
            relation: planned.relation,
            direction: planned.direction,
            gap,
        });
        if used >= budget {
            truncated = true;
            break;
        }
    }
    let returned_bytes = pieces.iter().map(|piece| piece.text.len()).sum();
    Ok(Slice {
        mode: plan.mode,
        seed: plan.seed,
        pieces,
        complete: !truncated,
        truncated,
        returned_bytes,
        byte_budget: budget,
    })
}

fn neighbours_of(
    store: &ReadStore,
    node_id: i64,
    kind: EdgeKind,
    reverse: bool,
) -> Result<Vec<(i64, String, String)>, KnowledgeError> {
    let mut out = Vec::new();
    // Contains follows children only in slices: parent sections would duplicate
    // the entire descendant text. References are bidirectional; calls/imports
    // follow their direction unless --reverse is explicit.
    let outgoing = !reverse || kind == EdgeKind::References;
    let incoming = matches!(kind, EdgeKind::References) || (reverse && kind != EdgeKind::Contains);
    if outgoing {
        for edge in store.edges_from(&[node_id], &[kind])? {
            if edge.state.is_bound() {
                if let Some(target) = edge.target_id {
                    out.push((target, kind.as_str().to_string(), "out".to_string()));
                }
            }
        }
    }
    if incoming {
        for edge in store.edges_to(&[node_id], &[kind])? {
            if edge.state.is_bound() {
                out.push((edge.source_id, kind.as_str().to_string(), "in".to_string()));
            }
        }
    }
    let mut seen = HashSet::new();
    out.retain(|(id, _, _)| seen.insert(*id));
    Ok(out)
}

fn truncate_utf8(text: &str, budget: usize) -> String {
    if text.len() <= budget {
        return text.to_string();
    }
    let mut end = budget.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_truncation_never_splits_a_character() {
        let text = "量子力学";
        assert_eq!(truncate_utf8(text, 4), "量");
        assert_eq!(truncate_utf8(text, 3), "量");
        assert_eq!(truncate_utf8(text, 100), text);
    }

    #[test]
    fn slice_modes_map_to_the_four_relation_kinds() {
        assert_eq!(
            SliceMode::Document.relations(),
            vec![EdgeKind::Contains, EdgeKind::References]
        );
        assert_eq!(
            SliceMode::Execution.relations(),
            vec![EdgeKind::Calls, EdgeKind::Imports]
        );
        assert_eq!(SliceMode::Hybrid.relations().len(), 4);
        assert!(SliceMode::Execution.includes_module_context());
        assert!(!SliceMode::Document.includes_module_context());
    }
}
