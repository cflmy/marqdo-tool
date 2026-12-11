mod report;

pub use report::{DocumentReport, FailOn, LintRun, MetricsReport, RunReport, Summary};

use serde::{Deserialize, Serialize};

use crate::{
    model::Span,
    rules::{self, FixSafety, Severity},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub id: String,
    pub severity: Severity,
    pub span: Span,
    #[serde(default)]
    pub related_spans: Vec<Span>,
    pub message: String,
    pub reason: String,
    pub suggestion: String,
    pub fix_safety: FixSafety,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
}

impl Diagnostic {
    pub fn new(id: &str, span: Span) -> Self {
        let spec = rules::find(id).expect("诊断必须使用已登记 Rule ID");
        Self {
            id: id.to_string(),
            severity: spec.default_severity,
            span,
            related_spans: Vec::new(),
            message: spec.summary.to_string(),
            reason: spec.reason.to_string(),
            suggestion: spec.suggestion.to_string(),
            fix_safety: spec.fix_safety,
            function: None,
        }
    }

    pub fn with_related(mut self, span: Span) -> Self {
        self.related_spans.push(span);
        self
    }

    pub fn with_function(mut self, function: &str) -> Self {
        self.function = Some(function.to_string());
        self
    }

    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }
}
