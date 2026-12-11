//! Candidate channels and weighted Reciprocal Rank Fusion.
//!
//! Channels produce ranked node candidates; identities are never fuzzy. Fusion
//! works on global node ranks (not raw channel scores) so different scales never
//! mix. Graph expansion runs after fusion with hard budgets and explicit
//! truncation reporting.

use super::fuzzy;
use crate::error::KnowledgeError;
use crate::model::{EdgeKind, EdgeState, NodeKey, NodeKind};
use crate::storage::read::{ReadStore, StoredNode};
use crate::text;
use std::collections::{HashMap, HashSet};

/// RRF constant from the development specification.
pub const RRF_K: f64 = 60.0;
/// Weight of the exact title/name channel in fusion.
pub const EXACT_WEIGHT: f64 = 1.5;
pub const LEXICAL_WEIGHT: f64 = 1.0;
pub const FUZZY_WEIGHT: f64 = 1.0;
pub const SEMANTIC_WEIGHT: f64 = 1.0;
/// Default graph expansion bounds.
pub const GRAPH_SEED_LIMIT: usize = 20;
pub const GRAPH_EDGES_PER_SEED: usize = 20;
pub const GRAPH_NODE_LIMIT: usize = 200;
pub const GRAPH_DECAY: f64 = 0.35;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchReason {
    pub channel: String,
    pub field: String,
}

#[derive(Debug, Clone)]
pub struct RankedNode {
    pub node_id: i64,
    pub rank: usize,
    pub unit_id: Option<i64>,
    pub field: String,
    pub matched_text: String,
}

#[derive(Debug, Clone)]
pub struct ChannelResult {
    pub channel: &'static str,
    pub ranked: Vec<RankedNode>,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
pub struct FusedHit {
    pub node_id: i64,
    pub score: f64,
    pub matches: Vec<MatchReason>,
    pub best_unit: Option<i64>,
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)] // one node is the common address hit
pub enum ExactResolution {
    Address(StoredNode),
    Candidates(Vec<StoredNode>),
    None,
}

/// Canonical address / exact-name lookup. Never fuzzy.
pub fn exact(store: &ReadStore, query: &str) -> Result<ExactResolution, KnowledgeError> {
    if let Some(key) = NodeKey::from_encoded(query) {
        if let Some(node) = store.node_by_key(key.as_str())? {
            return Ok(ExactResolution::Address(node));
        }
    }
    if let Some(node) = store.node_by_key(query)? {
        return Ok(ExactResolution::Address(node));
    }
    let aliases = store.aliases_for(query)?;
    if aliases.len() == 1 {
        return Ok(ExactResolution::Address(aliases[0].1.clone()));
    }
    if aliases.len() > 1 {
        let mut nodes: Vec<StoredNode> = aliases.into_iter().map(|(_, node)| node).collect();
        nodes.sort_by(|a, b| a.key.cmp(&b.key));
        return Ok(ExactResolution::Candidates(nodes));
    }
    let normalized = text::normalize(query);
    if normalized.is_empty() {
        return Ok(ExactResolution::None);
    }
    let nodes = store.nodes_by_exact_name(&normalized)?;
    match nodes.len() {
        0 => Ok(ExactResolution::None),
        1 => Ok(ExactResolution::Address(
            nodes.into_iter().next().expect("one"),
        )),
        _ => Ok(ExactResolution::Candidates(nodes)),
    }
}

/// Lexical channel over FTS5 BM25.
pub fn lexical(
    store: &ReadStore,
    query: &str,
    limit: usize,
) -> Result<ChannelResult, KnowledgeError> {
    let Some(fts_query) = text::fts_query(query) else {
        return Ok(ChannelResult {
            channel: "lexical",
            ranked: Vec::new(),
            truncated: false,
        });
    };
    let query_tokens = text::tokens(query);
    let hits = store.fts_search(&fts_query, limit)?;
    let truncated = hits.len() >= limit;
    let mut grouped: HashMap<i64, RankedNode> = HashMap::new();
    let mut unit_order: Vec<i64> = Vec::new();
    for (position, hit) in hits.iter().enumerate() {
        let unit = match store.search_unit(hit.unit_id)? {
            Some(unit) => unit,
            None => continue,
        };
        let field = detect_field(&unit, &query_tokens);
        let entry = RankedNode {
            node_id: hit.node_id,
            rank: position + 1,
            unit_id: Some(hit.unit_id),
            field,
            matched_text: String::new(),
        };
        unit_order.push(hit.unit_id);
        grouped
            .entry(hit.node_id)
            .and_modify(|existing| {
                if entry.rank < existing.rank {
                    *existing = entry.clone();
                }
            })
            .or_insert(entry);
    }
    let _ = unit_order;
    let mut nodes: Vec<RankedNode> = grouped.into_values().collect();
    nodes.sort_by(|a, b| a.rank.cmp(&b.rank).then(a.node_id.cmp(&b.node_id)));
    for (index, node) in nodes.iter_mut().enumerate() {
        node.rank = index + 1;
    }
    Ok(ChannelResult {
        channel: "lexical",
        ranked: nodes,
        truncated,
    })
}

fn detect_field(unit: &crate::storage::read::SearchUnitRow, tokens: &[String]) -> String {
    for (name, value) in unit.fields_for_matching() {
        let padded = format!(" {} ", value);
        if tokens
            .iter()
            .any(|token| padded.contains(&format!(" {token} ")))
        {
            return name.to_string();
        }
    }
    "body".to_string()
}

/// Fuzzy channel: gram recall then bounded edit-distance scoring.
pub fn fuzzy(
    store: &ReadStore,
    query: &str,
    limit: usize,
) -> Result<ChannelResult, KnowledgeError> {
    let grams = text::grams(query);
    let candidates = if grams.is_empty() {
        Vec::new()
    } else {
        store.gram_candidates(&grams, limit)?
    };
    // Short/typo fallbacks: single-character CJK probes and a bounded prefix
    // scan. They only recall candidates; edit distance still scores them.
    let mut fallback_nodes: Vec<(i64, Option<i64>, i64)> = Vec::new();
    let mut truncated = candidates.len() >= limit;
    if candidates.is_empty() {
        let single_chars = text::single_char_terms(query);
        if single_chars.len() == 1 && text::tokens(query).len() == 1 {
            // One-character CJK query: bounded exact-character candidates,
            // ordered deterministically. This is a limitation, not a full scan.
            let mut seen = std::collections::BTreeSet::new();
            for node_id_hit in store.single_char_candidates(&single_chars, limit)? {
                if seen.insert(node_id_hit.node_id) {
                    fallback_nodes.push((node_id_hit.node_id, None, 0));
                }
            }
            truncated = true;
            let mut ranked = Vec::new();
            for (index, (node_id, unit_id, _)) in fallback_nodes.into_iter().enumerate() {
                ranked.push(RankedNode {
                    node_id,
                    rank: index + 1,
                    unit_id,
                    field: "title".into(),
                    matched_text: String::new(),
                });
            }
            return Ok(ChannelResult {
                channel: "fuzzy",
                ranked,
                truncated,
            });
        }
        let mut seen = std::collections::BTreeSet::new();
        for ch in single_chars {
            for hit in store.single_char_candidates(&[ch], 64)? {
                if seen.insert(hit.node_id) {
                    fallback_nodes.push((hit.node_id, None, 0));
                }
            }
        }
        let normalized = text::normalize(query);
        let prefix: String = normalized.chars().take(2).collect();
        if !prefix.is_empty() {
            for hit in store.prefix_candidates(&prefix, 128)? {
                if seen.insert(hit.node_id) {
                    fallback_nodes.push((hit.node_id, None, 0));
                }
            }
        }
        truncated = true;
    }
    let mut seen_nodes: HashMap<i64, (i64, Option<i64>)> = HashMap::new();
    for candidate in &candidates {
        let entry = seen_nodes
            .entry(candidate.node_id)
            .or_insert((candidate.overlap, Some(candidate.unit_id)));
        if candidate.overlap > entry.0 {
            *entry = (candidate.overlap, Some(candidate.unit_id));
        }
    }
    for (node_id, unit_id, overlap) in fallback_nodes {
        seen_nodes.entry(node_id).or_insert((overlap, unit_id));
    }
    let mut scored: Vec<(RankedNode, f64)> = Vec::new();
    for (node_id, (overlap, unit_id)) in seen_nodes {
        let Some(node) = store.node_by_id(node_id)? else {
            continue;
        };
        if !node.searchable {
            continue;
        }
        if let Some(candidate) = fuzzy::score_candidate(&node, query, overlap, grams.len()) {
            let field = match unit_id {
                Some(unit_id) => match store.search_unit(unit_id)? {
                    Some(unit) => detect_field(&unit, &text::tokens(query)),
                    None => "title".into(),
                },
                None => "title".into(),
            };
            scored.push((
                RankedNode {
                    node_id,
                    rank: 0,
                    unit_id,
                    field,
                    matched_text: candidate.matched_text,
                },
                candidate.score,
            ));
        }
    }
    scored.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.node_id.cmp(&b.0.node_id))
    });
    let mut ranked: Vec<RankedNode> = Vec::with_capacity(scored.len());
    for (index, (mut node, _score)) in scored.into_iter().enumerate() {
        node.rank = index + 1;
        ranked.push(node);
    }
    Ok(ChannelResult {
        channel: "fuzzy",
        ranked,
        truncated,
    })
}

/// Weighted RRF over channels. Direct hits keep their fused score; the best
/// search unit per node is kept for snippet selection.
pub fn fuse(channels: &[ChannelResult]) -> Vec<FusedHit> {
    let mut fused: HashMap<i64, FusedHit> = HashMap::new();
    for channel in channels {
        let weight = channel_weight(channel.channel);
        for ranked in &channel.ranked {
            let contribution = weight / (RRF_K + ranked.rank as f64);
            let entry = fused.entry(ranked.node_id).or_insert_with(|| FusedHit {
                node_id: ranked.node_id,
                score: 0.0,
                matches: Vec::new(),
                best_unit: None,
            });
            entry.score += contribution;
            if entry.best_unit.is_none() {
                entry.best_unit = ranked.unit_id;
            }
            let reason = MatchReason {
                channel: channel.channel.to_string(),
                field: ranked.field.clone(),
            };
            if !entry.matches.contains(&reason) {
                entry.matches.push(reason);
            }
        }
    }
    let mut hits: Vec<FusedHit> = fused.into_values().collect();
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.node_id.cmp(&b.node_id))
    });
    hits
}

fn channel_weight(channel: &str) -> f64 {
    match channel {
        "exact" => EXACT_WEIGHT,
        "lexical" => LEXICAL_WEIGHT,
        "fuzzy" => FUZZY_WEIGHT,
        "semantic" => SEMANTIC_WEIGHT,
        _ => 1.0,
    }
}

#[derive(Debug, Clone)]
pub struct GraphRelated {
    pub relation: String,
    pub direction: String,
    pub node_id: i64,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct GraphHit {
    pub node_id: i64,
    pub score: f64,
    pub depth: usize,
    pub related: Vec<GraphRelated>,
}

#[derive(Debug, Clone)]
pub struct Expansion {
    pub hits: Vec<GraphHit>,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
pub struct ExpandOptions {
    pub depth: usize,
    pub relations: Vec<EdgeKind>,
    pub reverse: bool,
}

impl Default for ExpandOptions {
    fn default() -> Self {
        Self {
            depth: 1,
            relations: Vec::new(),
            reverse: false,
        }
    }
}

/// Bounded graph expansion from high-ranked seeds.
pub fn expand(
    store: &ReadStore,
    seeds: &[(i64, f64)],
    options: &ExpandOptions,
) -> Result<Expansion, KnowledgeError> {
    if options.depth == 0 {
        return Ok(Expansion {
            hits: Vec::new(),
            truncated: false,
        });
    }
    let relations: Vec<EdgeKind> = if options.relations.is_empty() {
        vec![
            EdgeKind::References,
            EdgeKind::Contains,
            EdgeKind::Calls,
            EdgeKind::Imports,
        ]
    } else {
        options.relations.clone()
    };
    let direct: HashSet<i64> = seeds.iter().map(|(id, _)| *id).collect();
    let mut best: HashMap<i64, GraphHit> = HashMap::new();
    let mut truncated = false;
    let mut edges_visited = 0usize;
    let mut visited_total = 0usize;
    for (seed_index, (seed, seed_score)) in seeds.iter().take(GRAPH_SEED_LIMIT).enumerate() {
        let mut frontier: Vec<(i64, usize, f64)> = vec![(*seed, 0, *seed_score)];
        let mut seed_edges = 0usize;
        while let Some((current, depth, contribution)) = frontier.pop() {
            if depth >= options.depth {
                continue;
            }
            let next_contribution = contribution * GRAPH_DECAY;
            for kind in &relations {
                let neighbours = neighbours(store, current, *kind, options.reverse)?;
                for (neighbour, direction) in neighbours {
                    edges_visited += 1;
                    seed_edges += 1;
                    if seed_edges > GRAPH_EDGES_PER_SEED
                        || edges_visited > GRAPH_EDGES_PER_SEED * 10
                    {
                        truncated = true;
                        break;
                    }
                    if direct.contains(&neighbour) {
                        continue;
                    }
                    let title = store
                        .node_by_id(neighbour)?
                        .map(|node| node.title)
                        .unwrap_or_default();
                    let related = GraphRelated {
                        relation: kind.as_str().to_string(),
                        direction: direction.clone(),
                        node_id: neighbour,
                        title: title.clone(),
                    };
                    let entry = best.entry(neighbour).or_insert_with(|| {
                        visited_total += 1;
                        GraphHit {
                            node_id: neighbour,
                            score: 0.0,
                            depth: depth + 1,
                            related: Vec::new(),
                        }
                    });
                    if next_contribution > entry.score {
                        entry.score = next_contribution;
                        entry.depth = depth + 1;
                        entry.related = vec![related];
                    }
                    if visited_total >= GRAPH_NODE_LIMIT {
                        truncated = true;
                        break;
                    }
                    if depth + 1 < options.depth {
                        frontier.push((neighbour, depth + 1, next_contribution));
                    }
                }
                if seed_edges > GRAPH_EDGES_PER_SEED {
                    break;
                }
            }
            let _ = seed_index;
        }
    }
    let mut hits: Vec<GraphHit> = best.into_values().collect();
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.node_id.cmp(&b.node_id))
    });
    Ok(Expansion { hits, truncated })
}

fn neighbours(
    store: &ReadStore,
    node_id: i64,
    kind: EdgeKind,
    reverse: bool,
) -> Result<Vec<(i64, String)>, KnowledgeError> {
    let mut out = Vec::new();
    let outgoing = !reverse || kind == EdgeKind::Contains;
    let incoming = reverse || matches!(kind, EdgeKind::Contains | EdgeKind::References);
    if outgoing {
        for edge in store.edges_from(&[node_id], &[kind])? {
            if edge.state.is_bound() {
                if let Some(target) = edge.target_id {
                    out.push((target, format!("{}_out", kind.as_str())));
                }
            }
        }
    }
    if incoming {
        for edge in store.edges_to(&[node_id], &[kind])? {
            if edge.state.is_bound() {
                out.push((edge.source_id, format!("{}_in", kind.as_str())));
            }
        }
    }
    let mut seen = HashSet::new();
    out.retain(|(id, _)| seen.insert(*id));
    out.sort();
    Ok(out)
}

/// Filter and order final hits: direct hits first, then graph neighbours, then
/// apply `--kind` and `--limit`.
pub fn finalize(
    store: &ReadStore,
    fused: Vec<FusedHit>,
    expansion: &Expansion,
    kind: Option<NodeKind>,
    limit: usize,
) -> Result<Vec<FinalHit>, KnowledgeError> {
    let mut final_hits: Vec<FinalHit> = Vec::new();
    let direct_ids: HashSet<i64> = fused.iter().map(|hit| hit.node_id).collect();
    for hit in &fused {
        let Some(node) = store.node_by_id(hit.node_id)? else {
            continue;
        };
        if let Some(kind) = kind {
            if node.kind != kind {
                continue;
            }
        }
        if !node.searchable {
            continue;
        }
        final_hits.push(FinalHit {
            node,
            score: hit.score,
            direct: true,
            matches: hit.matches.clone(),
            best_unit: hit.best_unit,
            related: Vec::new(),
            depth: 0,
        });
    }
    for hit in &expansion.hits {
        if direct_ids.contains(&hit.node_id) {
            continue;
        }
        let Some(node) = store.node_by_id(hit.node_id)? else {
            continue;
        };
        if let Some(kind) = kind {
            if node.kind != kind {
                continue;
            }
        }
        if matches!(
            node.kind,
            NodeKind::External | NodeKind::Statement | NodeKind::Document
        ) {
            continue;
        }
        final_hits.push(FinalHit {
            node,
            score: hit.score,
            direct: false,
            matches: vec![MatchReason {
                channel: "graph".into(),
                field: "relation".into(),
            }],
            best_unit: None,
            related: hit.related.clone(),
            depth: hit.depth,
        });
    }
    final_hits.sort_by(|a, b| {
        b.direct
            .cmp(&a.direct)
            .then(
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(a.node.key.cmp(&b.node.key))
    });
    final_hits.truncate(limit);
    Ok(final_hits)
}

#[derive(Debug, Clone)]
pub struct FinalHit {
    pub node: StoredNode,
    pub score: f64,
    pub direct: bool,
    pub matches: Vec<MatchReason>,
    pub best_unit: Option<i64>,
    pub related: Vec<GraphRelated>,
    pub depth: usize,
}

/// Build the exact channel from an exact resolution.
pub fn exact_channel(resolution: &ExactResolution) -> ChannelResult {
    let ranked = match resolution {
        ExactResolution::Address(node) => vec![RankedNode {
            node_id: node.id,
            rank: 1,
            unit_id: None,
            field: "address".into(),
            matched_text: node.title.clone(),
        }],
        ExactResolution::Candidates(nodes) => nodes
            .iter()
            .enumerate()
            .map(|(index, node)| RankedNode {
                node_id: node.id,
                rank: index + 1,
                unit_id: None,
                field: "title".into(),
                matched_text: node.title.clone(),
            })
            .collect(),
        ExactResolution::None => Vec::new(),
    };
    ChannelResult {
        channel: "exact",
        ranked,
        truncated: false,
    }
}

/// State name for a stored edge (used by slices).
pub fn state_is_bound(state: EdgeState) -> bool {
    state != EdgeState::Missing
        && state != EdgeState::Invalid
        && state != EdgeState::OutOfScope
        && state != EdgeState::Dynamic
        && state != EdgeState::Unresolved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rrf_prefers_agreement_across_channels() {
        let lexical = ChannelResult {
            channel: "lexical",
            ranked: vec![
                RankedNode {
                    node_id: 1,
                    rank: 1,
                    unit_id: None,
                    field: "title".into(),
                    matched_text: String::new(),
                },
                RankedNode {
                    node_id: 2,
                    rank: 2,
                    unit_id: None,
                    field: "body".into(),
                    matched_text: String::new(),
                },
            ],
            truncated: false,
        };
        let fuzzy = ChannelResult {
            channel: "fuzzy",
            ranked: vec![RankedNode {
                node_id: 2,
                rank: 1,
                unit_id: None,
                field: "title".into(),
                matched_text: String::new(),
            }],
            truncated: false,
        };
        let fused = fuse(&[lexical, fuzzy]);
        // Node 2 appears in both channels and should win.
        assert_eq!(fused[0].node_id, 2);
        assert!(fused[0].score > fused[1].score);
        assert_eq!(fused[0].matches.len(), 2);
    }

    #[test]
    fn exact_addresses_rank_first() {
        let node = crate::storage::read::StoredNode {
            id: 7,
            key: "k".into(),
            kind: NodeKind::Section,
            doc_id: Some(1),
            parent_id: None,
            span: None,
            title: "t".into(),
            title_norm: "t".into(),
            symbol_norm: None,
            content_digest: "sha256:x".into(),
            semantic_digest: None,
            searchable: true,
            metadata: serde_json::Value::Null,
        };
        let channel = exact_channel(&ExactResolution::Address(node));
        assert_eq!(channel.ranked[0].node_id, 7);
        assert_eq!(channel.ranked[0].field, "address");
    }

    #[test]
    fn expansion_direction_flags_are_consistent() {
        assert!(state_is_bound(EdgeState::Resolved));
        assert!(state_is_bound(EdgeState::External));
        assert!(!state_is_bound(EdgeState::Unresolved));
    }
}
