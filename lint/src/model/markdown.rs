use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{LintError, Result};

use super::{AnalysisFunction, AnalysisUnit, HeadingMode, SourceSnapshot, Span, UnitKind};

pub type NodeId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarrierKind {
    Code,
    Strong,
    Emph,
}

#[derive(Debug, Clone)]
pub struct MarkdownNode {
    pub kind: String,
    pub span: Span,
    pub literal: Option<String>,
    pub level: Option<u8>,
    pub setext: bool,
    pub ordered: Option<bool>,
    pub start: Option<i64>,
    pub tight: Option<bool>,
    pub task: Option<bool>,
    pub ticks: Option<usize>,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
}

#[derive(Debug, Clone)]
pub struct HeadingSegment {
    pub node: NodeId,
    pub unit_id: String,
    pub level: u8,
    pub mode: HeadingMode,
    pub name: String,
    pub function: Option<NodeId>,
}

#[derive(Debug, Clone)]
pub struct Carrier {
    pub node: NodeId,
    pub kind: CarrierKind,
    pub span: Span,
    pub payload_span: Span,
    pub payload: String,
    pub heading: Option<NodeId>,
    pub function: Option<NodeId>,
}

#[derive(Debug, Clone)]
pub struct ProseFragment {
    pub node: NodeId,
    pub span: Span,
    pub text: String,
    pub function: NodeId,
    pub heading: Option<NodeId>,
}

#[derive(Debug, Clone)]
pub struct MarkdownTree {
    pub nodes: Vec<MarkdownNode>,
    pub root: NodeId,
    pub headings: Vec<HeadingSegment>,
    pub carriers: Vec<Carrier>,
    node_functions: Vec<Option<NodeId>>,
    node_headings: Vec<Option<NodeId>>,
    node_modes: Vec<HeadingMode>,
    function_headings: HashMap<String, NodeId>,
    unit_headings: HashMap<String, NodeId>,
    unit_functions: HashMap<String, String>,
    heading_units: HashMap<NodeId, usize>,
}

#[derive(Debug, Deserialize)]
struct RawNode {
    kind: String,
    span: Span,
    #[serde(default)]
    literal: Option<String>,
    #[serde(default)]
    level: Option<u8>,
    #[serde(default)]
    setext: bool,
    #[serde(default)]
    ordered: Option<bool>,
    #[serde(default)]
    start: Option<i64>,
    #[serde(default)]
    tight: Option<bool>,
    #[serde(default)]
    task: Option<bool>,
    #[serde(default)]
    ticks: Option<usize>,
    #[serde(default)]
    children: Vec<RawNode>,
}

impl MarkdownTree {
    /// Empty container used only for an honest `analysis_incomplete` report
    /// after `check` failed.  It contains no document AST and therefore runs no
    /// document-dependent rules.
    pub fn empty(source: &SourceSnapshot) -> Self {
        let span = Span::new(0, source.bytes.len());
        Self {
            nodes: vec![MarkdownNode {
                kind: "document".into(),
                span,
                literal: None,
                level: None,
                setext: false,
                ordered: None,
                start: None,
                tight: None,
                task: None,
                ticks: None,
                parent: None,
                children: Vec::new(),
            }],
            root: 0,
            headings: Vec::new(),
            carriers: Vec::new(),
            node_functions: vec![None],
            node_headings: vec![None],
            node_modes: vec![HeadingMode::Knowledge],
            function_headings: HashMap::new(),
            unit_headings: HashMap::new(),
            unit_functions: HashMap::new(),
            heading_units: HashMap::new(),
        }
    }

    /// Build the Markdown container and carrier index from the public
    /// `modules[].document` projection plus the authoritative `units` list.
    /// No declaration syntax is parsed here: modes, names, section ranges and
    /// function ownership come only from Analysis.
    pub fn from_analysis(
        document: Value,
        units: &[AnalysisUnit],
        functions: &[AnalysisFunction],
        source: &SourceSnapshot,
    ) -> Result<Self> {
        let raw: RawNode = serde_json::from_value(document).map_err(|error| {
            LintError::Protocol(format!("modules[].document JSON 无效：{error}"))
        })?;
        Self::from_raw(raw, units, functions, source)
    }

    fn from_raw(
        raw: RawNode,
        units: &[AnalysisUnit],
        functions: &[AnalysisFunction],
        source: &SourceSnapshot,
    ) -> Result<Self> {
        if raw.kind != "document" {
            return Err(LintError::Protocol(
                "modules[].document 根节点不是 document".into(),
            ));
        }
        let mut nodes = Vec::new();
        let root = flatten(raw, None, &mut nodes);
        for node in &nodes {
            node.span.validate(source.bytes.len())?;
            source.slice(node.span)?;
        }
        let count = nodes.len();
        let mut tree = Self {
            nodes,
            root,
            headings: Vec::new(),
            carriers: Vec::new(),
            node_functions: vec![None; count],
            node_headings: vec![None; count],
            node_modes: vec![HeadingMode::Knowledge; count],
            function_headings: HashMap::new(),
            unit_headings: HashMap::new(),
            unit_functions: HashMap::new(),
            heading_units: HashMap::new(),
        };
        tree.index_units(units, functions)?;
        tree.index_regions_and_carriers(units, source)?;
        Ok(tree)
    }

    fn index_units(
        &mut self,
        units: &[AnalysisUnit],
        functions: &[AnalysisFunction],
    ) -> Result<()> {
        let function_unit_to_id: HashMap<&str, &str> = functions
            .iter()
            .map(|function| (function.unit_id.as_str(), function.id.as_str()))
            .collect();
        let units_by_id: HashMap<&str, &AnalysisUnit> =
            units.iter().map(|unit| (unit.id.as_str(), unit)).collect();
        for unit in units.iter().filter(|unit| unit.kind != UnitKind::Root) {
            let mut cursor = Some(unit);
            let mut owner = None;
            while let Some(current) = cursor {
                if current.kind == UnitKind::Function {
                    owner = function_unit_to_id.get(current.id.as_str()).copied();
                    break;
                }
                cursor = current
                    .parent_id
                    .as_deref()
                    .and_then(|id| units_by_id.get(id).copied());
            }
            if let Some(owner) = owner {
                self.unit_functions
                    .insert(unit.id.clone(), owner.to_string());
            }
        }
        for (index, unit) in units
            .iter()
            .enumerate()
            .filter(|(_, unit)| unit.kind != UnitKind::Root)
        {
            let heading_span = unit.heading_span.ok_or_else(|| {
                LintError::Protocol(format!("unit {} 缺少 heading_span", unit.id))
            })?;
            let node = self.heading_node_at(heading_span).ok_or_else(|| {
                LintError::Protocol(format!(
                    "unit {} 的 heading_span 无法唯一对应 document heading",
                    unit.id
                ))
            })?;
            self.unit_headings.insert(unit.id.clone(), node);
            self.heading_units.insert(node, index);
            if unit.kind == UnitKind::Function {
                let function_id = function_unit_to_id.get(unit.id.as_str()).ok_or_else(|| {
                    LintError::Protocol(format!("function unit {} 缺少 function 记录", unit.id))
                })?;
                self.function_headings
                    .insert((*function_id).to_string(), node);
            }
        }
        Ok(())
    }

    fn heading_node_at(&self, span: Span) -> Option<NodeId> {
        let matches: Vec<_> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.kind == "heading" && node.span == span)
            .map(|(node, _)| node)
            .collect();
        (matches.len() == 1).then_some(matches[0])
    }

    fn index_regions_and_carriers(
        &mut self,
        units: &[AnalysisUnit],
        source: &SourceSnapshot,
    ) -> Result<()> {
        let mut current_heading = None;
        let mut current_function = None;
        let mut current_mode = HeadingMode::Knowledge;
        let root_children = self.nodes[self.root].children.clone();
        for child in root_children {
            if self.nodes[child].kind == "heading" {
                let unit_index = self.heading_units.get(&child).copied().ok_or_else(|| {
                    LintError::Protocol(format!(
                        "document heading 字节 [{}, {}) 没有对应 unit",
                        self.nodes[child].span.start, self.nodes[child].span.end
                    ))
                })?;
                let unit = &units[unit_index];
                current_heading = Some(child);
                current_mode = unit.mode;
                current_function = match unit.kind {
                    UnitKind::Function => Some(child),
                    UnitKind::Section => self
                        .unit_functions
                        .get(&unit.id)
                        .and_then(|id| self.function_headings.get(id).copied()),
                    _ => None,
                };
                self.headings.push(HeadingSegment {
                    node: child,
                    unit_id: unit.id.clone(),
                    level: unit.level,
                    mode: unit.mode,
                    name: unit.name.clone(),
                    function: current_function,
                });
                self.node_headings[child] = current_heading;
                self.node_functions[child] = current_function;
                self.node_modes[child] = current_mode;
                continue;
            }
            self.assign_region(child, current_heading, current_function, current_mode);
            if current_mode == HeadingMode::Exec && current_function.is_some() {
                self.collect_carriers(child, current_heading, current_function, source)?;
            }
        }
        self.carriers.sort_by_key(|carrier| carrier.span.start);
        Ok(())
    }

    fn assign_region(
        &mut self,
        node: NodeId,
        heading: Option<NodeId>,
        function: Option<NodeId>,
        mode: HeadingMode,
    ) {
        self.node_headings[node] = heading;
        self.node_functions[node] = function;
        self.node_modes[node] = mode;
        let children = self.nodes[node].children.clone();
        for child in children {
            self.assign_region(child, heading, function, mode);
        }
    }

    fn collect_carriers(
        &mut self,
        node: NodeId,
        heading: Option<NodeId>,
        function: Option<NodeId>,
        source: &SourceSnapshot,
    ) -> Result<()> {
        let kind = self.nodes[node].kind.as_str();
        let carrier_kind = match kind {
            "code" => Some(CarrierKind::Code),
            "strong" => Some(CarrierKind::Strong),
            "emph" => Some(CarrierKind::Emph),
            _ => None,
        };
        if let Some(carrier_kind) = carrier_kind {
            let payload = if carrier_kind == CarrierKind::Code {
                self.nodes[node].literal.clone().unwrap_or_default()
            } else {
                self.nodes[node]
                    .children
                    .iter()
                    .filter_map(|child| {
                        let child = &self.nodes[*child];
                        matches!(child.kind.as_str(), "text" | "code")
                            .then(|| child.literal.clone().unwrap_or_default())
                    })
                    .collect()
            };
            let span = self.nodes[node].span;
            let payload_span = if carrier_kind == CarrierKind::Code {
                let ticks = self.nodes[node].ticks.unwrap_or(1);
                Span::new(
                    span.start.saturating_add(ticks).min(span.end),
                    span.end.saturating_sub(ticks).max(span.start),
                )
            } else {
                let children = self.nodes[node].children.iter().filter_map(|child| {
                    let child = &self.nodes[*child];
                    matches!(child.kind.as_str(), "text" | "code").then_some(child.span)
                });
                let mut spans = children;
                let first = spans.next().unwrap_or(span);
                let last = spans.next_back().unwrap_or(first);
                Span::new(first.start, last.end)
            };
            source.slice(span)?;
            self.carriers.push(Carrier {
                node,
                kind: carrier_kind,
                span,
                payload_span,
                payload,
                heading,
                function,
            });
            return Ok(());
        }
        if matches!(kind, "paragraph" | "list" | "item" | "block_quote") {
            let children = self.nodes[node].children.clone();
            for child in children {
                self.collect_carriers(child, heading, function, source)?;
            }
        }
        Ok(())
    }

    pub fn function_of(&self, node: NodeId) -> Option<NodeId> {
        self.node_functions.get(node).copied().flatten()
    }

    pub fn heading_of(&self, node: NodeId) -> Option<NodeId> {
        self.node_headings.get(node).copied().flatten()
    }

    pub fn mode_of(&self, node: NodeId) -> HeadingMode {
        self.node_modes
            .get(node)
            .copied()
            .unwrap_or(HeadingMode::Knowledge)
    }

    pub fn heading(&self, node: NodeId) -> Option<&HeadingSegment> {
        self.headings.iter().find(|heading| heading.node == node)
    }

    pub fn heading_for_unit(&self, unit_id: &str) -> Option<NodeId> {
        self.unit_headings.get(unit_id).copied()
    }

    pub fn function_heading(&self, function_id: &str) -> Option<NodeId> {
        self.function_headings.get(function_id).copied()
    }

    pub fn function_segment(&self, function_id: &str) -> Option<&HeadingSegment> {
        let node = self.function_heading(function_id)?;
        self.heading(node)
    }

    pub fn ancestors(&self, mut node: NodeId) -> Vec<NodeId> {
        let mut result = Vec::new();
        while let Some(parent) = self.nodes[node].parent {
            result.push(parent);
            node = parent;
        }
        result
    }

    pub fn nearest(&self, node: NodeId, kind: &str) -> Option<NodeId> {
        self.ancestors(node)
            .into_iter()
            .find(|ancestor| self.nodes[*ancestor].kind == kind)
    }

    pub fn item_carriers(&self, item: NodeId) -> Vec<&Carrier> {
        self.carriers
            .iter()
            .filter(|carrier| self.nearest(carrier.node, "item") == Some(item))
            .collect()
    }

    pub fn first_carrier_in_item(&self, item: NodeId) -> Option<&Carrier> {
        self.item_carriers(item)
            .into_iter()
            .min_by_key(|c| c.span.start)
    }

    pub fn is_descendant(&self, node: NodeId, ancestor: NodeId) -> bool {
        node == ancestor || self.ancestors(node).contains(&ancestor)
    }

    pub fn prose_fragments(&self, function: NodeId) -> Vec<ProseFragment> {
        let mut fragments = Vec::new();
        for node in 0..self.nodes.len() {
            if self.nodes[node].kind == "text"
                && self.function_of(node) == Some(function)
                && self.mode_of(node) == HeadingMode::Exec
                && !self.has_carrier_ancestor(node)
                && !self.has_inert_ancestor(node)
                && !self.has_heading_ancestor(node)
            {
                if let Some(text) = self.nodes[node].literal.clone() {
                    fragments.push(ProseFragment {
                        node,
                        span: self.nodes[node].span,
                        text,
                        function,
                        heading: self.heading_of(node),
                    });
                }
            }
        }
        fragments
    }

    fn has_carrier_ancestor(&self, node: NodeId) -> bool {
        self.ancestors(node).into_iter().any(|ancestor| {
            matches!(
                self.nodes[ancestor].kind.as_str(),
                "strong" | "emph" | "code"
            )
        })
    }

    fn has_inert_ancestor(&self, node: NodeId) -> bool {
        self.ancestors(node).into_iter().any(|ancestor| {
            matches!(
                self.nodes[ancestor].kind.as_str(),
                "table"
                    | "strikethrough"
                    | "code_block"
                    | "math"
                    | "math_block"
                    | "html_block"
                    | "html_inline"
            )
        })
    }

    fn has_heading_ancestor(&self, node: NodeId) -> bool {
        self.ancestors(node)
            .into_iter()
            .any(|ancestor| self.nodes[ancestor].kind == "heading")
    }
}

fn flatten(raw: RawNode, parent: Option<NodeId>, nodes: &mut Vec<MarkdownNode>) -> NodeId {
    let id = nodes.len();
    nodes.push(MarkdownNode {
        kind: raw.kind,
        span: raw.span,
        literal: raw.literal,
        level: raw.level,
        setext: raw.setext,
        ordered: raw.ordered,
        start: raw.start,
        tight: raw.tight,
        task: raw.task,
        ticks: raw.ticks,
        parent,
        children: Vec::new(),
    });
    for child in raw.children {
        let child = flatten(child, Some(id), nodes);
        nodes[id].children.push(child);
    }
    id
}
