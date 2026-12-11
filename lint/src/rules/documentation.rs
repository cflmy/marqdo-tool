use crate::{
    diagnostics::Diagnostic,
    input::SourceDocument,
    metrics::{measure_module_function, FunctionNarrative, NarrativeConfig},
    model::MarkdownTree,
    rules::Severity,
};

pub fn check_documentation(document: &SourceDocument, config: NarrativeConfig) -> Vec<Diagnostic> {
    let Some(module) = &document.module else {
        return Vec::new();
    };
    let mut diagnostics = Vec::new();
    for function in &module.functions {
        if let Some(metrics) =
            measure_module_function(&document.markdown, function, &module.calls, config)
        {
            diagnostics.extend(check_function_documentation(
                &document.markdown,
                &metrics,
                config,
            ));
        }
    }
    diagnostics.sort_by(|left, right| {
        (left.span.start, left.span.end, &left.id).cmp(&(
            right.span.start,
            right.span.end,
            &right.id,
        ))
    });
    diagnostics
}

pub fn check_function_documentation(
    markdown: &MarkdownTree,
    metrics: &FunctionNarrative,
    config: NarrativeConfig,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    if metrics.coverage.entry_span.is_none() {
        diagnostics.push(
            Diagnostic::new("MQD-DOC-001", metrics.heading_span)
                .with_function(&metrics.function_name),
        );
    }
    if metrics.coverage_complete && metrics.coverage.result_span.is_none() {
        diagnostics.push(
            Diagnostic::new(
                "MQD-DOC-002",
                metrics
                    .coverage
                    .result_anchor_span
                    .unwrap_or(metrics.heading_span),
            )
            .with_function(&metrics.function_name),
        );
    }
    if let Some(ratio) = metrics.ratio {
        if ratio < config.threshold {
            let mut diagnostic = Diagnostic::new("MQD-DOC-003", metrics.heading_span)
                .with_function(&metrics.function_name)
                .with_message(format!(
                    "函数叙述占比 R={ratio:.3}，低于配置阈值 {:.3}",
                    config.threshold
                ));
            if metrics.is_trivial_short_function(config) {
                diagnostic.severity = Severity::Info;
            }
            diagnostics.push(diagnostic);
        }
    }
    if metrics.statement_count > config.short_function_threshold
        && (metrics.heading_segment_count == 0
            || metrics.heading_segment_count > metrics.statement_count)
    {
        let mut diagnostic = Diagnostic::new("MQD-DOC-004", metrics.heading_span)
            .with_function(&metrics.function_name);
        if metrics.heading_segment_count > 0 {
            for heading in markdown.headings.iter().filter(|heading| {
                heading.level > 2
                    && heading.function.is_some_and(|function| {
                        markdown.nodes[function].span == metrics.heading_span
                    })
            }) {
                diagnostic = diagnostic.with_related(markdown.nodes[heading.node].span);
            }
        }
        diagnostics.push(diagnostic);
    }
    diagnostics
}
