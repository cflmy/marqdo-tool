//! Fuzzy candidate scoring.
//!
//! The inverted gram index decides which candidates are *recalled*; this module
//! scores only those bounded candidates with normalised edit distance. It never
//! scans the whole corpus and never changes node identity or binding.

use crate::storage::read::StoredNode;
use crate::text;

/// One scored fuzzy candidate.
#[derive(Debug, Clone)]
pub struct ScoredCandidate {
    pub node: StoredNode,
    pub score: f64,
    /// Best matching candidate text (for the match reason).
    pub matched_text: String,
    pub overlap: i64,
    pub query_grams: usize,
}

/// Score a recalled node against the query.
pub fn score_candidate(
    node: &StoredNode,
    query: &str,
    overlap: i64,
    query_grams: usize,
) -> Option<ScoredCandidate> {
    let normalized_query = text::normalize(query);
    if normalized_query.is_empty() {
        return None;
    }
    let mut best_similarity = text::best_window_similarity(&normalized_query, &node.title);
    let mut matched_text = node.title.clone();
    if let Some(local) = node
        .metadata
        .get("local_name")
        .and_then(|value| value.as_str())
    {
        let similarity = text::similarity(&normalized_query, local);
        if similarity > best_similarity {
            best_similarity = similarity;
            matched_text = local.to_string();
        }
    }
    if let Some(symbol) = &node.symbol_norm {
        let similarity = text::similarity(&normalized_query, symbol);
        if similarity > best_similarity {
            best_similarity = similarity;
            matched_text = symbol.clone();
        }
    }
    if let Some(path) = node.metadata.get("path").and_then(|path| path.as_array()) {
        let joined = path
            .iter()
            .filter_map(|segment| segment.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let similarity = text::similarity(&normalized_query, &joined);
        if similarity > best_similarity {
            best_similarity = similarity;
            matched_text = joined;
        }
    }
    let overlap_ratio = if query_grams == 0 {
        0.0
    } else {
        (overlap as f64 / query_grams as f64).min(1.0)
    };
    // Recall signal (shared grams) plus precision signal (bounded edit
    // distance). Both are ranking signals, never identity. A body-only shared
    // gram must still be recallable (typo-in-body case), so overlap dominates.
    // Shared grams alone are not enough when the title is unrelated; a strong
    // near-spelling always qualifies, and a high shared-gram ratio qualifies
    // even for a body-only typo where the title differs.
    if best_similarity < 0.2 && overlap_ratio < 0.6 {
        return None;
    }
    let score = 0.7 * overlap_ratio + 0.3 * best_similarity;
    if score < 0.15 {
        return None;
    }
    Some(ScoredCandidate {
        node: node.clone(),
        score,
        matched_text,
        overlap,
        query_grams,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::NodeKind;

    fn node(title: &str, local: Option<&str>) -> StoredNode {
        StoredNode {
            id: 1,
            key: "k".into(),
            kind: NodeKind::Function,
            doc_id: Some(1),
            parent_id: None,
            span: None,
            title: title.into(),
            title_norm: text::normalize(title),
            symbol_norm: local.map(text::normalize),
            content_digest: "sha256:x".into(),
            semantic_digest: None,
            searchable: true,
            metadata: local
                .map(|local| serde_json::json!({"local_name": local}))
                .unwrap_or(serde_json::Value::Null),
        }
    }

    #[test]
    fn typo_candidate_still_scores() {
        let candidate = node("归一化检查", Some("normalize_check"));
        let scored = score_candidate(&candidate, "归一化检差", 3, 7).unwrap();
        assert!(scored.score > 0.2);
        assert!(scored.matched_text.contains("归一化"));
    }

    #[test]
    fn unrelated_candidate_is_dropped() {
        let candidate = node("完全不同的主题", None);
        assert!(score_candidate(&candidate, "quantum", 1, 4).is_none());
    }
}
