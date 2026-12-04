//! Semantic channel: OpenAI-compatible embeddings.
//!
//! Semantic search is an explicit opt-in. The default query path never performs
//! network I/O, never reads embeddings and never downloads a model. A query
//! embedding is requested only with `--semantic`, and only against the endpoint
//! and model recorded in the build metadata.
//!
//! The transport itself is implemented by the embedding client module; this
//! module fuses stored vectors with the lexical/fuzzy channels.

use crate::error::KnowledgeError;
use crate::query::search::{ChannelResult, RankedNode};
use crate::storage::read::ReadStore;

/// Maximum number of stored vectors scanned by the exact cosine scan.
pub const MAX_VECTOR_SCAN: usize = 50_000;

/// Run the semantic channel against stored vectors with the query embedding.
pub fn channel(
    store: &ReadStore,
    query_vector: &[f32],
    model_digest: &str,
    dimension: usize,
    limit: usize,
) -> Result<ChannelResult, KnowledgeError> {
    if query_vector.len() != dimension {
        return Err(KnowledgeError::environment(
            crate::diagnostic::code::EMBEDDING_CONFIG_MISMATCH,
            "query embedding dimension does not match the compiled index",
        ));
    }
    let rows = store.embeddings(model_digest, MAX_VECTOR_SCAN)?;
    if rows.is_empty() {
        return Err(KnowledgeError::environment(
            crate::diagnostic::code::EMBEDDING_UNAVAILABLE,
            "the semantic index is empty; recompile with embedding options",
        ));
    }
    let truncated = rows.len() >= MAX_VECTOR_SCAN;
    let mut best: std::collections::HashMap<i64, (f64, i64)> = std::collections::HashMap::new();
    for row in &rows {
        if row.vector.len() != dimension {
            return Err(KnowledgeError::environment(
                crate::diagnostic::code::EMBEDDING_CONFIG_MISMATCH,
                "stored vector dimension does not match the compiled index",
            ));
        }
        let Some(score) = crate::embedding::cosine(query_vector, &row.vector) else {
            continue;
        };
        let entry = best.entry(row.node_id).or_insert((f64::MIN, row.unit_id));
        if score > entry.0 {
            *entry = (score, row.unit_id);
        }
    }
    let scored: Vec<(i64, Option<i64>, f64)> = best
        .into_iter()
        .map(|(node_id, (score, unit_id))| (node_id, Some(unit_id), score))
        .collect();
    let mut result = ranked_from_scores(scored, limit);
    result.truncated |= truncated;
    Ok(result)
}

/// Candidate ordering helper used by the vector scan.
pub fn ranked_from_scores(scores: Vec<(i64, Option<i64>, f64)>, limit: usize) -> ChannelResult {
    let mut nodes: Vec<(RankedNode, f64)> = scores
        .into_iter()
        .map(|(node_id, unit_id, score)| {
            (
                RankedNode {
                    node_id,
                    rank: 0,
                    unit_id,
                    field: "semantic".into(),
                    matched_text: String::new(),
                },
                score,
            )
        })
        .collect();
    nodes.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.node_id.cmp(&b.0.node_id))
    });
    nodes.truncate(limit);
    let truncated = nodes.len() >= limit;
    let mut ranked = Vec::with_capacity(nodes.len());
    for (index, (mut node, _)) in nodes.into_iter().enumerate() {
        node.rank = index + 1;
        ranked.push(node);
    }
    ChannelResult {
        channel: "semantic",
        ranked,
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_channel_ordering_is_deterministic() {
        let channel = ranked_from_scores(vec![(2, Some(20), 0.9), (1, Some(10), 0.8)], 10);
        assert_eq!(channel.ranked[0].node_id, 2);
        assert_eq!(channel.ranked[1].node_id, 1);
    }
}
