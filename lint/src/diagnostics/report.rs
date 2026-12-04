use serde::Serialize;

use crate::{
    config::EffectiveConfig,
    diagnostics::Diagnostic,
    engine::DocumentAnalysis,
    error::Result,
    input::{AnalysisStatus, SourceDocument},
    metrics::{FunctionNarrative, MEASUREMENT_VERSION},
    model::LineColumn,
    rules::Severity,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailOn {
    Never,
    Info,
    Warning,
    Error,
}

#[derive(Debug, Serialize)]
pub struct SourceReport {
    pub path: String,
    pub digest: String,
}

#[derive(Debug, Serialize)]
pub struct MetricsReport {
    pub narrative_ratio: Option<f64>,
    pub measurement_version: u8,
    pub functions: Vec<FunctionNarrative>,
}

#[derive(Debug, Serialize)]
pub struct DocumentReport {
    pub schema: &'static str,
    pub schema_version: u8,
    pub source: SourceReport,
    pub diagnostics: Vec<Diagnostic>,
    pub analysis_status: AnalysisStatus,
    pub metrics: MetricsReport,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub core_output: String,
    #[serde(skip)]
    locations: Vec<LineColumn>,
}

impl DocumentReport {
    pub fn new(
        document: &SourceDocument,
        mut analysis_status: AnalysisStatus,
        path: String,
        mut analysis: DocumentAnalysis,
        config: &EffectiveConfig,
        mut notices: Vec<String>,
        core_output: String,
    ) -> Result<Self> {
        if document.module.is_none() || !analysis.alignment_issues.is_empty() {
            analysis_status = AnalysisStatus::AnalysisIncomplete;
        }
        notices.append(&mut analysis.alignment_issues);
        config.apply(&path, &mut analysis.diagnostics);
        let locations = analysis
            .diagnostics
            .iter()
            .map(|diagnostic| document.source.line_column(diagnostic.span.start))
            .collect::<Result<Vec<_>>>()?;
        let narrative_ratio = (analysis_status == AnalysisStatus::Complete
            && analysis.metrics.len() == 1)
            .then(|| analysis.metrics[0].ratio)
            .flatten();
        Ok(Self {
            schema: "marqdo.lint",
            schema_version: 1,
            source: SourceReport {
                path,
                digest: document.source.digest.clone(),
            },
            diagnostics: analysis.diagnostics,
            analysis_status,
            metrics: MetricsReport {
                narrative_ratio,
                measurement_version: MEASUREMENT_VERSION,
                functions: analysis.metrics,
            },
            notices,
            core_output,
            locations,
        })
    }

    pub fn render_human(&self) -> String {
        let mut output = String::new();
        for notice in &self.notices {
            output.push_str(&format!("notice: {notice}\n"));
        }
        if !self.core_output.is_empty() {
            output.push_str(&self.core_output);
            output.push('\n');
        }
        for (index, diagnostic) in self.diagnostics.iter().enumerate() {
            let location = self.locations[index];
            output.push_str(&format!(
                "{}:{}:{}  {} {}\n  {}\n  损失：{}\n  建议：{}\n  修复：{}\n",
                self.source.path,
                location.line,
                location.column,
                severity_name(diagnostic.severity),
                diagnostic.id,
                diagnostic.message,
                diagnostic.reason,
                diagnostic.suggestion,
                match diagnostic.fix_safety {
                    crate::rules::FixSafety::Manual => "manual",
                    crate::rules::FixSafety::SafeOnly => "safe_only",
                    crate::rules::FixSafety::NotApplicable => "not_applicable",
                }
            ));
        }
        if self.diagnostics.is_empty()
            && self.analysis_status == AnalysisStatus::Complete
            && self.core_output.is_empty()
        {
            output.push_str(&format!("{}：未检测到 Lint 违规\n", self.source.path));
        }
        output
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Summary {
    pub files: usize,
    pub info: usize,
    pub warnings: usize,
    pub errors: usize,
    pub analysis_incomplete: usize,
}

#[derive(Debug, Serialize)]
pub struct RunReport<'a> {
    pub schema: &'static str,
    pub schema_version: u8,
    pub reports: &'a [DocumentReport],
    pub summary: Summary,
}

#[derive(Debug, Default)]
pub struct LintRun {
    pub reports: Vec<DocumentReport>,
}

impl LintRun {
    pub fn summary(&self) -> Summary {
        let mut summary = Summary {
            files: self.reports.len(),
            ..Summary::default()
        };
        for report in &self.reports {
            if report.analysis_status == AnalysisStatus::AnalysisIncomplete {
                summary.analysis_incomplete += 1;
            }
            for diagnostic in &report.diagnostics {
                match diagnostic.severity {
                    Severity::Info => summary.info += 1,
                    Severity::Warning => summary.warnings += 1,
                    Severity::Error => summary.errors += 1,
                }
            }
        }
        summary
    }

    pub fn render_human(&self) -> String {
        let mut output = self
            .reports
            .iter()
            .map(DocumentReport::render_human)
            .collect::<String>();
        let summary = self.summary();
        output.push_str(&format!(
            "检查 {} 个文件：{} info，{} warning，{} error，{} 个分析不完整\n",
            summary.files,
            summary.info,
            summary.warnings,
            summary.errors,
            summary.analysis_incomplete
        ));
        output
    }

    pub fn render_json(&self) -> Result<String> {
        if self.reports.len() == 1 {
            return serde_json::to_string_pretty(&self.reports[0])
                .map_err(|error| crate::error::LintError::Protocol(error.to_string()));
        }
        serde_json::to_string_pretty(&RunReport {
            schema: "marqdo.lint",
            schema_version: 1,
            reports: &self.reports,
            summary: self.summary(),
        })
        .map_err(|error| crate::error::LintError::Protocol(error.to_string()))
    }

    pub fn exit_code(&self, fail_on: FailOn) -> i32 {
        if self
            .reports
            .iter()
            .any(|report| report.analysis_status == AnalysisStatus::AnalysisIncomplete)
        {
            return 2;
        }
        let failed = self.reports.iter().any(|report| {
            report.diagnostics.iter().any(|diagnostic| {
                if diagnostic.id == "MQD-SAFETY-001" {
                    return true;
                }
                match (fail_on, diagnostic.severity) {
                    (FailOn::Never, _) => false,
                    (FailOn::Info, _) => true,
                    (FailOn::Warning, Severity::Warning | Severity::Error) => true,
                    (FailOn::Error, Severity::Error) => true,
                    _ => false,
                }
            })
        });
        i32::from(failed)
    }
}

fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Error => "error",
    }
}
