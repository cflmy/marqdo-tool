use std::collections::{BTreeMap, BTreeSet};

use crate::{
    alignment::ReadableControlTree,
    diagnostics::Diagnostic,
    input::{CheckDiagnostic, SourceDocument},
    metrics::narrative_count,
    model::{
        effect_sites, statements, AnalysisCall, AnalysisFunction, Carrier, CarrierKind,
        HeadingMode, HeadingSegment, MarkdownTree, ProseFragment, ReferenceState, Span,
        StatementKind,
    },
};

pub fn check_ast_document(document: &SourceDocument) -> Vec<Diagnostic> {
    let markdown = &document.markdown;
    let mut diagnostics = prose_rule(markdown);
    diagnostics.extend(knowledge_rule(markdown));
    diagnostics.extend(reference_rules(document));
    diagnostics.extend(call_rules(document));
    diagnostics.extend(super::structure::check_document_structure(document));
    diagnostics
}

fn reference_rules(document: &SourceDocument) -> Vec<Diagnostic> {
    let Some(module) = &document.module else {
        return Vec::new();
    };
    let mut diagnostics = Vec::new();
    for reference in &module.references {
        let function = module
            .units
            .iter()
            .find(|unit| unit.id == reference.source_unit)
            .and_then(|unit| unit.function.as_deref())
            .and_then(|function_id| {
                module
                    .functions
                    .iter()
                    .find(|function| function.id == function_id)
                    .map(|function| function.local_name.as_str())
            });
        let diagnostic = match reference.state {
            ReferenceState::Missing => Some(
                Diagnostic::new("MQD-LINK-001", reference.span)
                    .with_message(format!("引用目标缺失：{}", reference.url)),
            ),
            ReferenceState::Ambiguous => Some(
                Diagnostic::new("MQD-LINK-001", reference.span).with_message(format!(
                    "引用目标有多个候选，不能任选其一：{}（{}）",
                    reference.url,
                    reference.candidates.join(", ")
                )),
            ),
            ReferenceState::Invalid => Some(
                Diagnostic::new("MQD-LINK-001", reference.span)
                    .with_message(format!("引用地址无效：{}", reference.url)),
            ),
            ReferenceState::OutsideScope => Some(
                Diagnostic::new("MQD-LINK-001", reference.span)
                    .with_message(format!("引用目标越出项目范围：{}", reference.url)),
            ),
            ReferenceState::NotLoaded => Some(
                Diagnostic::new("MQD-LINK-002", reference.span).with_message(format!(
                    "引用未在当前 Analysis 范围核验（未加载，不等于断链）：{}",
                    reference.url
                )),
            ),
            ReferenceState::External => Some(
                Diagnostic::new("MQD-LINK-003", reference.span)
                    .with_message(format!("外部引用不联网核验：{}", reference.url)),
            ),
            ReferenceState::Resolved => None,
        };
        let Some(mut diagnostic) = diagnostic else {
            continue;
        };
        if let Some(function) = function {
            diagnostic = diagnostic.with_function(function);
        }
        diagnostics.push(diagnostic);
    }
    diagnostics
}

fn call_rules(document: &SourceDocument) -> Vec<Diagnostic> {
    let Some(module) = &document.module else {
        return Vec::new();
    };
    let mut diagnostics = Vec::new();
    for call in &module.calls {
        if call.state != crate::model::CallState::Unresolved {
            continue;
        }
        let function = module
            .functions
            .iter()
            .find(|function| function.id == call.function)
            .map(|function| function.local_name.as_str());
        let reason = match call.reason {
            Some(crate::model::CallReason::Dynamic) => "动态调用",
            Some(crate::model::CallReason::Unbound) => "静态目标未绑定",
            None => "未绑定",
        };
        let mut diagnostic = Diagnostic::new("MQD-CALL-001", call.span)
            .with_message(format!("调用目标未静态绑定（{reason}）；这不是错误"));
        if let Some(function) = function {
            diagnostic = diagnostic.with_function(function);
        }
        diagnostics.push(diagnostic);
    }
    diagnostics
}

pub(crate) fn check_supplemental_function(
    markdown: &MarkdownTree,
    function: &AnalysisFunction,
    calls: &[AnalysisCall],
    tree: &ReadableControlTree,
) -> Vec<Diagnostic> {
    let mut diagnostics = effect_rule(markdown, function, calls);
    diagnostics.extend(parameter_rule(markdown, function));
    diagnostics.extend(style_rule(markdown, function, tree));
    diagnostics
}

pub fn check_entry_without_analysis(document: &SourceDocument) -> Vec<Diagnostic> {
    let markdown = &document.markdown;
    markdown
        .headings
        .iter()
        .filter(|heading| heading.function == Some(heading.node))
        .filter_map(|heading| check_entry_for_heading(markdown, heading))
        .collect()
}

pub(crate) fn check_entry_for_heading(
    markdown: &MarkdownTree,
    heading: &HeadingSegment,
) -> Option<Diagnostic> {
    let first = markdown
        .carriers
        .iter()
        .find(|carrier| carrier.function == Some(heading.node));
    let has_entry = markdown
        .prose_fragments(heading.node)
        .iter()
        .any(|fragment| {
            narrative_count(&fragment.text) > 0
                && first.is_none_or(|carrier| fragment.span.end <= carrier.span.start)
        });
    (!has_entry).then(|| {
        Diagnostic::new("MQD-DOC-001", markdown.nodes[heading.node].span)
            .with_function(&heading.name)
    })
}

pub fn check_heading_boundary(
    document: &SourceDocument,
    core: &[CheckDiagnostic],
) -> Vec<Diagnostic> {
    let markdown = &document.markdown;
    let on_line = |diagnostic: &CheckDiagnostic, carrier: &Carrier| {
        diagnostic.file.as_deref() == Some(document.source.path.as_path())
            && document
                .source
                .line_column(carrier.span.start)
                .ok()
                .map(|point| point.line)
                == diagnostic.line
    };
    let mut diagnostics = Vec::new();
    for unclosed in core
        .iter()
        .filter(|diagnostic| diagnostic.code == "sem.unclosed_control")
    {
        let Some(opener) = markdown
            .carriers
            .iter()
            .find(|carrier| on_line(unclosed, carrier))
        else {
            continue;
        };
        let Some(function) = opener.function else {
            continue;
        };
        let related = core
            .iter()
            .filter(|diagnostic| {
                matches!(
                    diagnostic.code.as_str(),
                    "sem.unmatched_else"
                        | "sem.unmatched_else_if"
                        | "sem.unmatched_end"
                        | "sem.break_outside_loop"
                        | "sem.continue_outside_loop"
                )
            })
            .find_map(|diagnostic| {
                markdown.carriers.iter().find(|carrier| {
                    carrier.span.start > opener.span.start
                        && carrier.function == Some(function)
                        && carrier.heading != opener.heading
                        && on_line(diagnostic, carrier)
                })
            });
        if let Some((related, heading)) =
            related.and_then(|carrier| Some((carrier, markdown.heading(carrier.heading?)?)))
        {
            let name = &markdown
                .heading(function)
                .expect("indexed function heading")
                .name;
            diagnostics.push(
                Diagnostic::new("MQD-KNOW-001", markdown.nodes[heading.node].span)
                    .with_message("核心报告控制块未闭合，后续标题段的控制载体无法关联到该控制块")
                    .with_related(opener.span)
                    .with_related(related.span)
                    .with_function(name),
            );
        }
    }
    diagnostics
}

fn prose_rule(markdown: &MarkdownTree) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for carrier in &markdown.carriers {
        let Some(function) = carrier.function else {
            continue;
        };
        let Some(paragraph) = markdown.nearest(carrier.node, "paragraph") else {
            continue;
        };
        let paragraph_span = markdown.nodes[paragraph].span;
        let prose = markdown.prose_fragments(function);
        let before = prose.iter().any(|fragment| {
            paragraph_span.contains(fragment.span)
                && fragment.span.end <= carrier.span.start
                && narrative_count(&fragment.text) > 0
        });
        let after = prose.iter().any(|fragment| {
            paragraph_span.contains(fragment.span)
                && fragment.span.start >= carrier.span.end
                && narrative_count(&fragment.text) > 0
        });
        if before && after {
            let function_name = markdown
                .heading(function)
                .map(|heading| heading.name.as_str())
                .unwrap_or_default();
            diagnostics.push(
                Diagnostic::new("MQD-PROSE-001", carrier.span)
                    .with_related(paragraph_span)
                    .with_function(function_name),
            );
        }
    }
    diagnostics
}

fn knowledge_rule(markdown: &MarkdownTree) -> Vec<Diagnostic> {
    markdown
        .headings
        .windows(3)
        .filter_map(|window| {
            let [before, heading, after] = window else {
                return None;
            };
            let function = heading.function?;
            if heading.level <= 2
                || heading.mode != HeadingMode::Knowledge
                || before.mode != HeadingMode::Exec
                || after.mode != HeadingMode::Exec
                || before.function != Some(function)
                || after.function != Some(function)
                || ![before.node, after.node].iter().all(|node| {
                    markdown
                        .carriers
                        .iter()
                        .any(|carrier| carrier.heading == Some(*node))
                })
            {
                return None;
            }
            // A single plain paragraph between two executable sections is better
            // kept inline. A real knowledge section may hold rich, inert content.
            let body: Vec<_> = markdown.nodes[markdown.root]
                .children
                .iter()
                .copied()
                .skip_while(|node| *node != heading.node)
                .skip(1)
                .take_while(|node| *node != after.node)
                .collect();
            let [node] = body.as_slice() else { return None };
            let paragraph = &markdown.nodes[*node];
            if paragraph.kind != "paragraph"
                || !paragraph.children.iter().all(|child| {
                    matches!(markdown.nodes[*child].kind.as_str(), "text" | "soft_break")
                })
            {
                return None;
            }
            let name = &markdown.heading(function)?.name;
            Some(
                Diagnostic::new("MQD-KNOW-001", markdown.nodes[heading.node].span)
                    .with_function(name),
            )
        })
        .collect()
}

fn effect_rule(
    markdown: &MarkdownTree,
    analysis: &AnalysisFunction,
    calls: &[AnalysisCall],
) -> Vec<Diagnostic> {
    let carriers = function_carriers(markdown, analysis);
    let prose = markdown
        .function_segment(&analysis.id)
        .map(|heading| markdown.prose_fragments(heading.node))
        .unwrap_or_default();
    let anchors: BTreeSet<_> = effect_sites(analysis, calls)
        .filter_map(|span| carriers.iter().find(|carrier| carrier.span.contains(span)))
        .filter(|carrier| !has_nearby_prose(markdown, &carriers, &prose, carrier))
        .map(|carrier| carrier.span)
        .collect();
    anchors
        .into_iter()
        .map(|span| Diagnostic::new("MQD-PROSE-002", span).with_function(&analysis.local_name))
        .collect()
}

fn parameter_rule(markdown: &MarkdownTree, analysis: &AnalysisFunction) -> Vec<Diagnostic> {
    if analysis.signature.kind != crate::model::SignatureKind::Explicit {
        return Vec::new();
    }
    if analysis.signature.params.is_empty() {
        return Vec::new();
    }
    let carriers = function_carriers(markdown, analysis);
    let Some(signature) = carriers.first() else {
        return Vec::new();
    };
    let Some(function) = signature.function else {
        return Vec::new();
    };
    let prose = markdown.prose_fragments(function);
    if has_nearby_prose(markdown, &carriers, &prose, signature) {
        return Vec::new();
    }
    analysis
        .signature
        .params
        .iter()
        .map(|param| param.span)
        .map(|span| {
            Diagnostic::new("MQD-PARAM-001", span)
                .with_related(signature.span)
                .with_function(&analysis.local_name)
        })
        .collect()
}

fn style_rule(
    markdown: &MarkdownTree,
    analysis: &AnalysisFunction,
    tree: &ReadableControlTree,
) -> Vec<Diagnostic> {
    let carriers = function_carriers(markdown, analysis);
    let mut expected: BTreeMap<Span, CarrierKind> = statements(&analysis.body)
        .filter_map(|statement| {
            let kind = match statement.kind {
                StatementKind::Assign => CarrierKind::Strong,
                StatementKind::Return => CarrierKind::Emph,
                _ => return None,
            };
            Some((statement.span, kind))
        })
        .collect();
    if analysis.signature.kind == crate::model::SignatureKind::Explicit {
        if let Some(signature) = carriers.first() {
            expected.insert(signature.span, CarrierKind::Code);
        }
    }
    for control in &tree.controls {
        expected.insert(control.opener.span, CarrierKind::Code);
        expected.extend(
            control
                .arms
                .iter()
                .skip(1)
                .map(|arm| (arm.carrier.span, CarrierKind::Code)),
        );
        if let Some(carrier) = &control.end {
            expected.insert(carrier.span, CarrierKind::Code);
        }
    }
    expected.extend(
        tree.jumps
            .iter()
            .map(|jump| (jump.carrier.span, CarrierKind::Code)),
    );
    carriers
        .iter()
        .filter_map(|carrier| {
            let expected_kind = expected.get(&carrier.span)?;
            if carrier.kind == *expected_kind {
                return None;
            }
            Some(Diagnostic::new("MQD-STYLE-001", carrier.span).with_function(&analysis.local_name))
        })
        .collect()
}

fn function_carriers<'a>(
    markdown: &'a MarkdownTree,
    analysis: &AnalysisFunction,
) -> Vec<&'a Carrier> {
    let Some(function) = markdown.function_heading(&analysis.id) else {
        return Vec::new();
    };
    let mut carriers: Vec<_> = markdown
        .carriers
        .iter()
        .filter(|carrier| carrier.function == Some(function))
        .collect();
    carriers.sort_by_key(|carrier| carrier.span.start);
    carriers
}

fn has_nearby_prose(
    markdown: &MarkdownTree,
    carriers: &[&Carrier],
    prose: &[ProseFragment],
    anchor: &Carrier,
) -> bool {
    let Some(index) = carriers
        .iter()
        .position(|carrier| carrier.node == anchor.node)
    else {
        return false;
    };
    let before_start = index
        .checked_sub(1)
        .map(|previous| carriers[previous].span.end)
        .unwrap_or_else(|| {
            anchor
                .function
                .map(|function| markdown.nodes[function].span.end)
                .unwrap_or(0)
        });
    let after_end = carriers
        .get(index + 1)
        .map(|next| next.span.start)
        .unwrap_or(usize::MAX);
    prose.iter().any(|fragment| {
        fragment.heading == anchor.heading
            && narrative_count(&fragment.text) > 0
            && ((fragment.span.start >= before_start && fragment.span.end <= anchor.span.start)
                || (fragment.span.start >= anchor.span.end && fragment.span.end <= after_end))
    })
}
