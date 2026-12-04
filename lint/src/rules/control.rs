use std::collections::{BTreeMap, HashMap};

use crate::{
    alignment::{
        align_function, BodyOwner, BodyStatement, ControlKind, ControlLayout, JumpLayout,
        ReadableControlTree,
    },
    diagnostics::Diagnostic,
    input::SourceDocument,
    metrics::narrative_count,
    model::{AnalysisFunction, Carrier, MarkdownTree, NodeId, Span, StatementKind},
};

pub fn check_document(document: &SourceDocument) -> Vec<Diagnostic> {
    let Some(module) = &document.module else {
        return Vec::new();
    };
    let mut diagnostics = Vec::new();
    for function in &module.functions {
        diagnostics.extend(check_function(&document.markdown, function));
    }
    sort_diagnostics(&mut diagnostics);
    diagnostics
}

pub fn check_function(markdown: &MarkdownTree, analysis: &AnalysisFunction) -> Vec<Diagnostic> {
    let tree = align_function(markdown, analysis);
    if !tree.complete {
        return Vec::new();
    }
    check_aligned(markdown, &tree)
}

pub(crate) fn check_aligned(
    markdown: &MarkdownTree,
    tree: &ReadableControlTree,
) -> Vec<Diagnostic> {
    let Some(function) = tree.function else {
        return Vec::new();
    };
    let layout = FunctionLayout::new(markdown, function);
    let mut diagnostics = Vec::new();
    for control in &tree.controls {
        match control.kind {
            ControlKind::Branch => branch_rules(&layout, tree, control, &mut diagnostics),
            ControlKind::Loop => loop_rules(&layout, tree, control, &mut diagnostics),
        }
        nesting_rule(&layout, tree, control, &mut diagnostics);
        body_rule(&layout, tree, control, &mut diagnostics);
        end_rule(&layout, tree, control, &mut diagnostics);
    }
    for jump in &tree.jumps {
        jump_rule(&layout, tree, jump, &mut diagnostics);
    }
    sort_diagnostics(&mut diagnostics);
    diagnostics
}

fn sort_diagnostics(diagnostics: &mut [Diagnostic]) {
    diagnostics.sort_by(|left, right| (left.span, &left.id).cmp(&(right.span, &right.id)));
}

struct FunctionLayout<'a> {
    markdown: &'a MarkdownTree,
    items: HashMap<NodeId, NodeId>,
    next_ordered_item: HashMap<NodeId, NodeId>,
    last_carrier: HashMap<NodeId, NodeId>,
    prose: HashMap<NodeId, Vec<Span>>,
}

impl<'a> FunctionLayout<'a> {
    fn new(markdown: &'a MarkdownTree, function: NodeId) -> Self {
        let mut items = HashMap::new();
        let mut last_carrier = HashMap::new();
        for carrier in markdown
            .carriers
            .iter()
            .filter(|carrier| carrier.function == Some(function))
        {
            if let Some(item) = markdown.nearest(carrier.node, "item") {
                items.insert(carrier.node, item);
                last_carrier.insert(item, carrier.node);
            }
        }
        let mut next_ordered_item = HashMap::new();
        for (node, list) in markdown.nodes.iter().enumerate() {
            if list.kind == "list"
                && list.ordered == Some(true)
                && markdown.function_of(node) == Some(function)
            {
                let children = list
                    .children
                    .iter()
                    .filter(|&&node| markdown.nodes[node].kind == "item");
                next_ordered_item.extend(
                    children
                        .clone()
                        .zip(children.skip(1))
                        .map(|(&left, &right)| (left, right)),
                );
            }
        }
        let mut prose: HashMap<NodeId, Vec<Span>> = HashMap::new();
        for fragment in markdown.prose_fragments(function) {
            if narrative_count(&fragment.text) > 0 {
                if let Some(item) = markdown.nearest(fragment.node, "item") {
                    prose.entry(item).or_default().push(fragment.span);
                }
            }
        }
        Self {
            markdown,
            items,
            next_ordered_item,
            last_carrier,
            prose,
        }
    }

    fn item(&self, carrier: &Carrier) -> Option<NodeId> {
        self.items.get(&carrier.node).copied()
    }

    fn list(&self, item: NodeId) -> Option<NodeId> {
        self.markdown.nearest(item, "list")
    }

    fn is_item_head(&self, item: NodeId, carrier: &Carrier) -> bool {
        self.markdown.nodes[item]
            .children
            .first()
            .is_some_and(|first| {
                let paragraph = &self.markdown.nodes[*first];
                paragraph.kind == "paragraph" && paragraph.children.first() == Some(&carrier.node)
            })
    }

    fn has_prose(&self, item: NodeId, from: usize, to: usize) -> bool {
        self.prose.get(&item).is_some_and(|spans| {
            spans
                .iter()
                .any(|span| from <= span.start && span.end <= to)
        })
    }

    fn container(&self, carrier: &Carrier) -> Option<NodeId> {
        self.item(carrier)
            .or_else(|| self.markdown.nearest(carrier.node, "block_quote"))
    }
}

fn branch_rules(
    layout: &FunctionLayout<'_>,
    tree: &ReadableControlTree,
    control: &ControlLayout,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let arms: Vec<_> = control
        .arms
        .iter()
        .map(|arm| (&arm.carrier, layout.item(&arm.carrier)))
        .collect();
    let mut by_item: BTreeMap<NodeId, Vec<Span>> = BTreeMap::new();
    for &(carrier, item) in &arms {
        if let Some(item) = item {
            by_item.entry(item).or_default().push(carrier.span);
        }
    }
    let mut collision = false;
    for (item, heads) in by_item.into_iter().filter(|(_, heads)| heads.len() > 1) {
        collision = true;
        let mut diagnostic = Diagnostic::new("MQD-BRANCH-001", layout.markdown.nodes[item].span)
            .with_function(&tree.function_name);
        for head in heads {
            diagnostic = diagnostic.with_related(head);
        }
        diagnostics.push(diagnostic);
    }
    // Keep the existing diagnostic priority for a two-arm group in one item.
    if collision && arms.len() == 2 {
        return;
    }
    for &(carrier, item) in &arms {
        let valid = item.is_some_and(|item| {
            layout
                .list(item)
                .is_some_and(|list| layout.markdown.nodes[list].ordered == Some(true))
                && layout.is_item_head(item, carrier)
        });
        if !valid {
            let mut diagnostic =
                Diagnostic::new("MQD-BRANCH-002", carrier.span).with_function(&tree.function_name);
            if let Some(item) = item {
                diagnostic = diagnostic.with_related(layout.markdown.nodes[item].span);
            }
            diagnostics.push(diagnostic);
        }
    }
    for pair in arms.windows(2) {
        let [(left, Some(left_item)), (right, Some(right_item))] = pair else {
            continue;
        };
        if left_item != right_item && layout.next_ordered_item.get(left_item) != Some(right_item) {
            diagnostics.push(
                Diagnostic::new("MQD-BRANCH-003", left.span)
                    .with_related(right.span)
                    .with_function(&tree.function_name),
            );
        }
    }
    if control.arms.iter().any(|arm| !arm.body.is_empty()) {
        for (index, &(carrier, item)) in arms.iter().enumerate() {
            let Some(item) = item else { continue };
            let next = arms
                .get(index + 1)
                .map(|(head, _)| *head)
                .or(control.end.as_ref());
            let until = next.map_or(usize::MAX, |next| next.span.start);
            if !layout.has_prose(item, carrier.span.end, until) {
                diagnostics.push(
                    Diagnostic::new("MQD-BRANCH-004", carrier.span)
                        .with_related(layout.markdown.nodes[item].span)
                        .with_function(&tree.function_name),
                );
            }
        }
    }
}

fn loop_rules(
    layout: &FunctionLayout<'_>,
    tree: &ReadableControlTree,
    control: &ControlLayout,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let item = layout.item(&control.opener);
    let valid = item.is_some_and(|item| {
        layout
            .list(item)
            .is_some_and(|list| layout.markdown.nodes[list].ordered == Some(false))
            && layout.is_item_head(item, &control.opener)
    });
    if !valid {
        diagnostics.push(
            Diagnostic::new("MQD-LOOP-001", control.opener.span).with_function(&tree.function_name),
        );
    }
    let Some(item) = item else { return };
    if !control.body.is_empty() && !layout.has_prose(item, control.opener.span.end, usize::MAX) {
        diagnostics.push(
            Diagnostic::new("MQD-LOOP-002", control.opener.span)
                .with_related(layout.markdown.nodes[item].span)
                .with_function(&tree.function_name),
        );
    }
}

fn body_opener(tree: &ReadableControlTree, owner: BodyOwner) -> &Carrier {
    let control = tree.control(owner.control);
    match owner.arm {
        Some(arm) => &control.arms[arm].carrier,
        None => &control.opener,
    }
}

fn nesting_rule(
    layout: &FunctionLayout<'_>,
    tree: &ReadableControlTree,
    control: &ControlLayout,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(parent) = control.parent else { return };
    let parent = body_opener(tree, parent);
    let nested = layout
        .item(parent)
        .zip(layout.item(&control.opener))
        .is_some_and(|(parent, item)| {
            item != parent && layout.markdown.is_descendant(item, parent)
        });
    if !nested {
        diagnostics.push(
            Diagnostic::new("MQD-LOOP-003", control.opener.span)
                .with_related(parent.span)
                .with_function(&tree.function_name),
        );
    }
}

fn end_rule(
    layout: &FunctionLayout<'_>,
    tree: &ReadableControlTree,
    control: &ControlLayout,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(end) = &control.end else { return };
    let detached = match control.kind {
        ControlKind::Branch => {
            let items: Vec<_> = control
                .arms
                .iter()
                .map(|arm| layout.item(&arm.carrier))
                .collect();
            let same_item =
                items.len() > 1 && items[0].is_some() && items.iter().all(|item| *item == items[0]);
            let ancestors = layout.markdown.ancestors(end.node);
            !same_item
                && items
                    .into_iter()
                    .flatten()
                    .filter_map(|item| layout.list(item))
                    .any(|list| ancestors.contains(&list))
        }
        ControlKind::Loop => layout
            .item(&control.opener)
            .is_some_and(|item| layout.last_carrier.get(&item) != Some(&end.node)),
    };
    if detached {
        diagnostics.push(
            Diagnostic::new("MQD-CTRL-001", end.span)
                .with_related(control.opener.span)
                .with_function(&tree.function_name),
        );
    }
}

fn body_rule(
    layout: &FunctionLayout<'_>,
    tree: &ReadableControlTree,
    control: &ControlLayout,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut check_body = |body: &[BodyStatement], opener: &Carrier| {
        let Some(item) = layout
            .item(opener)
            .filter(|&item| layout.is_item_head(item, opener))
        else {
            return;
        };
        for statement in body {
            if matches!(
                statement.kind,
                StatementKind::Assign | StatementKind::Expression | StatementKind::Return
            ) && !layout.markdown.is_descendant(statement.carrier.node, item)
            {
                diagnostics.push(
                    Diagnostic::new("MQD-LOOP-003", statement.carrier.span)
                        .with_message("执行语句位于其控制项的 Markdown 子树之外")
                        .with_related(opener.span)
                        .with_function(&tree.function_name),
                );
            }
        }
    };
    match control.kind {
        ControlKind::Branch => {
            for arm in &control.arms {
                check_body(&arm.body, &arm.carrier);
            }
        }
        ControlKind::Loop => check_body(&control.body, &control.opener),
    }
}

fn jump_rule(
    layout: &FunctionLayout<'_>,
    tree: &ReadableControlTree,
    jump: &JumpLayout,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let body = body_opener(tree, jump.parent);
    let target = &tree.control(jump.target_loop).opener;
    if let Some(opener) = [body, target].into_iter().find(|opener| {
        layout
            .container(opener)
            .is_some_and(|container| !layout.markdown.is_descendant(jump.carrier.node, container))
    }) {
        diagnostics.push(
            Diagnostic::new("MQD-LOOP-003", jump.carrier.span)
                .with_message("循环跳转位于所属分支臂或目标循环的 Markdown 容器之外")
                .with_related(opener.span)
                .with_function(&tree.function_name),
        );
    }
}
