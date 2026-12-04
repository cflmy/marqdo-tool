use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{
    error::{io, LintError, Result},
    model::{AnalysisModule, ExecutionProjection, MarkdownTree, SourceSnapshot},
};

use super::{CheckDiagnostic, MarqdoRunner};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisStatus {
    Complete,
    AnalysisIncomplete,
}

#[derive(Debug, Clone)]
pub struct SourceDocument {
    pub source: SourceSnapshot,
    pub markdown: MarkdownTree,
    pub module: Option<AnalysisModule>,
}

#[derive(Debug)]
pub struct ProjectInput {
    pub entry: PathBuf,
    pub documents: Vec<SourceDocument>,
    pub analysis: Option<ExecutionProjection>,
    pub analysis_status: AnalysisStatus,
    pub artifact_digest: Option<String>,
    pub core_output: String,
    pub core_diagnostics: Vec<CheckDiagnostic>,
    pub notices: Vec<String>,
}

impl ProjectInput {
    pub fn load(entry: impl AsRef<Path>, runner: &MarqdoRunner, refs: bool) -> Result<Self> {
        let entry = fs::canonicalize(entry.as_ref()).map_err(|error| io(entry.as_ref(), error))?;
        let check = runner.check(&entry, refs)?;
        if !check.success {
            let source = SourceSnapshot::load(&entry)?;
            let markdown = MarkdownTree::empty(&source);
            return Ok(Self {
                entry,
                documents: vec![SourceDocument {
                    source,
                    markdown,
                    module: None,
                }],
                analysis: None,
                analysis_status: AnalysisStatus::AnalysisIncomplete,
                artifact_digest: None,
                core_output: check.output,
                core_diagnostics: check.diagnostics,
                notices: Vec::new(),
            });
        }
        let bytes = check.analysis_bytes;
        let artifact_digest = check.artifact_digest;
        let analysis = ExecutionProjection::from_bytes(&bytes).map_err(LintError::Protocol)?;
        let entry_module = analysis
            .entry_module()
            .ok_or_else(|| LintError::Protocol("Analysis 缺少 entry_module_id 对应模块".into()))?;
        let root_package = entry_module.package_instance_id.clone();
        let root = project_root(&entry);
        let entry_module_id = analysis.project.entry_module_id.clone();
        let mut documents = Vec::new();
        for module in analysis
            .modules
            .iter()
            .filter(|module| module.package_instance_id == root_package)
        {
            let path = if module.id == entry_module_id {
                entry.clone()
            } else {
                root.join(&module.relative_path)
            };
            let source = module.source_snapshot(path)?;
            let markdown = MarkdownTree::from_analysis(
                module.document.clone(),
                &module.units,
                &module.functions,
                &source,
            )?;
            for function in &module.functions {
                function.validate_source_spans(&source)?;
            }
            documents.push(SourceDocument {
                source,
                markdown,
                module: Some(module.clone()),
            });
        }
        if documents.is_empty() {
            return Err(LintError::Protocol(
                "Analysis 中没有入口项目根包的模块".into(),
            ));
        }
        documents.sort_by(|left, right| left.source.path.cmp(&right.source.path));
        Ok(Self {
            entry,
            documents,
            analysis: Some(analysis),
            analysis_status: AnalysisStatus::Complete,
            artifact_digest,
            core_output: String::new(),
            core_diagnostics: Vec::new(),
            notices: Vec::new(),
        })
    }
}

pub(crate) fn project_root(entry: &Path) -> PathBuf {
    let mut current = entry.parent().unwrap_or(Path::new("."));
    loop {
        if current.join("marqdo.yaml").is_file() {
            return current.to_path_buf();
        }
        let Some(parent) = current.parent() else {
            return entry.parent().unwrap_or(Path::new(".")).to_path_buf();
        };
        current = parent;
    }
}

#[allow(dead_code)]
pub(crate) fn artifact_sha256(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}
