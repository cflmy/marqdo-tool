//! Adapter for the core CLI's current public Analysis contract.
//!
//! `marqdo check ENTRY --emit PATH` emits the current `marqdo.analysis`. This
//! module owns the only reader of that artefact. It performs closed-shape and
//! semantic validation (development specification U06) and converts accepted
//! modules into the tool's `DocumentFacts`. Nothing here re-parses Marqdo
//! semantics, re-binds a resolved reference, guesses a dynamic call target or
//! silently accepts an older shape.

use super::ast::AstNode;
use super::core_cli::{AnalysisBytes, CoreCli, CoreIdentity};
use super::extensions::{reject_duplicate_keys, validate_extensions, Extensions};
use super::markdown;
use super::{
    AnalysisFacts, AnalysisReferenceFact, AnchorFact, CallFact, DocumentFacts, FunctionFact,
    ImportFact, ReferenceFact, ResourceFact, UnitFact, UnitKind,
};
use crate::diagnostic::{code, Diagnostic, DiagnosticSet, Severity};
use crate::model::{edge_state_from_analysis, sha256_hex, sha256_prefixed, EdgeState, Span};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

pub const ANALYSIS_SCHEMA: &str = "marqdo.analysis";
pub const MARKDOWN_PROFILE: &str = "marqdo.md.v1";
const MAX_EXPRESSION_DEPTH: usize = 256;
const MAX_MODULES: usize = 100_000;
const MAX_AST_NODES: usize = 2_000_000;
/// Recovery path shared by identity and span defects. Analysis is produced by
/// the core CLI; a consumer must never try to repair these fields in place.
const ANALYSIS_REGENERATE_HINT: &str =
    "regenerate Analysis with the current Marqdo CLI and rerun the compile";

// ---------------------------------------------------------------------------
// Contract types (closed; every object rejects unknown fields)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub schema: String,
    pub producer: Producer,
    pub project: Project,
    pub modules: Vec<Module>,
    pub diagnostics: Vec<AnalysisDiagnostic>,
    #[serde(default)]
    pub extensions: Extensions,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Producer {
    pub name: String,
    pub version: String,
    pub markdown_profile: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub root_id: String,
    pub identity_kind: IdentityKind,
    pub entry_module_id: String,
    pub lock_digest: String,
    pub manifest_digest: String,
    pub stdlib: Option<StdlibIdentity>,
    pub extensions: Vec<ExtensionIdentity>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityKind {
    Manifest,
    WorkspaceSnapshot,
}

impl IdentityKind {
    pub fn as_str(self) -> &'static str {
        match self {
            IdentityKind::Manifest => "manifest",
            IdentityKind::WorkspaceSnapshot => "workspace_snapshot",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StdlibIdentity {
    pub version: String,
    pub digest: String,
    pub instance_id: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionIdentity {
    pub kind: ExtensionKind,
    pub name: String,
    pub version: String,
    pub logical_owner: String,
    pub source: String,
    pub manifest_digest: String,
    pub artifact_digest: String,
    pub selected_target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionKind {
    Plugin,
    Kernel,
    Provider,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    pub id: String,
    pub package_instance_id: String,
    pub relative_path: String,
    pub source_digest: String,
    pub source: String,
    pub document: AstNode,
    pub units: Vec<Unit>,
    pub anchors: Vec<Anchor>,
    pub functions: Vec<Function>,
    pub imports: Vec<Import>,
    pub references: Vec<Reference>,
    pub calls: Vec<Call>,
    pub resources: Vec<Resource>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unit {
    pub id: String,
    pub path: Vec<String>,
    pub parent_id: Option<String>,
    pub kind: UnitKindA,
    pub name: String,
    pub level: u8,
    pub mode: Mode,
    pub mode_origin: ModeOrigin,
    pub mode_source_unit_id: String,
    pub heading_span: Option<Span>,
    pub span: Span,
    pub function: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitKindA {
    Root,
    Namespace,
    Function,
    Knowledge,
    Section,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Exec,
    Knowledge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeOrigin {
    Default,
    Explicit,
    Inherited,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub anchor: String,
    pub unit_id: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Function {
    pub id: String,
    pub unit_id: String,
    pub local_name: String,
    pub namespace: Option<String>,
    pub span: Span,
    pub heading_span: Span,
    pub signature: Signature,
    pub effects: Vec<String>,
    pub body: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Signature {
    pub kind: SignatureKind,
    pub params: Vec<Param>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureKind {
    Explicit,
    Inferred,
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub name: String,
    pub required: bool,
    #[serde(rename = "type")]
    pub type_name: Option<String>,
    pub default: Option<serde_json::Value>,
    pub span: Span,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    pub alias: String,
    pub target: String,
    pub span: Span,
    pub resolved: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub source: String,
    pub source_unit: String,
    pub url: String,
    pub span: Span,
    pub state: RefState,
    pub target_kind: Option<TargetKind>,
    pub target_module: Option<String>,
    pub target_unit: Option<String>,
    pub candidate_package_instance_id: Option<String>,
    pub candidate_path: Option<String>,
    pub fragment: Option<String>,
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefState {
    Resolved,
    NotLoaded,
    Missing,
    Ambiguous,
    External,
    OutsideScope,
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Module,
    File,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub function: String,
    pub span: Span,
    pub callee: serde_json::Value,
    pub state: CallState,
    pub target: Option<String>,
    pub target_kind: Option<CallTargetKind>,
    pub target_owner: Option<TargetOwner>,
    pub reason: Option<CallReason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallState {
    Function,
    Builtin,
    Plugin,
    Unresolved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallTargetKind {
    Function,
    Builtin,
    Plugin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallReason {
    Dynamic,
    Unbound,
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct TargetOwner {
    pub kind: OwnerKind,
    pub package: String,
    pub digest: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerKind {
    Plugin,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub id: String,
    pub module_id: String,
    pub unit_id: String,
    pub kind: ResourceKind,
    pub span: Span,
    pub content_digest: String,
    pub language: Option<String>,
    pub display: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    Formula,
    Code,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisDiagnostic {
    pub module: String,
    pub relative_path: String,
    pub span: Option<Span>,
    pub line: Option<u64>,
    pub column: Option<u64>,
    pub severity: Severity,
    pub code: String,
    pub message: String,
    pub hints: Vec<String>,
    #[serde(default)]
    pub extensions: Extensions,
}

// ---------------------------------------------------------------------------
// Batch and conversion results
// ---------------------------------------------------------------------------

/// Identity of one Analysis preparation context (one entry).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectContext {
    pub context_id: String,
    pub entry_module_id: String,
    pub root_id: String,
    pub identity_kind: String,
    pub manifest_digest: String,
    pub lock_digest: String,
    pub stdlib_digest: Option<String>,
    pub producer_version: String,
    pub analysis_digest: String,
    pub extensions: serde_json::Value,
}

impl ProjectContext {
    fn from_artifact(artifact: &Artifact, analysis_digest: &str) -> Self {
        let extensions = serde_json::to_value(
            artifact
                .project
                .extensions
                .iter()
                .map(|extension| {
                    serde_json::json!({
                        "kind": format!("{:?}", extension.kind).to_lowercase(),
                        "name": extension.name,
                        "version": extension.version,
                        "logical_owner": extension.logical_owner,
                        "source": extension.source,
                        "manifest_digest": extension.manifest_digest,
                        "artifact_digest": extension.artifact_digest,
                        "selected_target": extension.selected_target,
                    })
                })
                .collect::<Vec<_>>(),
        )
        .unwrap_or(serde_json::Value::Null);
        let stdlib_digest = artifact
            .project
            .stdlib
            .as_ref()
            .map(|stdlib| stdlib.digest.clone());
        let identity = serde_json::json!({
            "entry_module_id": artifact.project.entry_module_id,
            "root_id": artifact.project.root_id,
            "identity_kind": artifact.project.identity_kind.as_str(),
            "manifest_digest": artifact.project.manifest_digest,
            "lock_digest": artifact.project.lock_digest,
            "stdlib_digest": stdlib_digest,
            "producer_version": artifact.producer.version,
            "extensions": extensions,
        });
        let context_id = sha256_prefixed(identity.to_string().as_bytes());
        Self {
            context_id,
            entry_module_id: artifact.project.entry_module_id.clone(),
            root_id: artifact.project.root_id.clone(),
            identity_kind: artifact.project.identity_kind.as_str().to_string(),
            manifest_digest: artifact.project.manifest_digest.clone(),
            lock_digest: artifact.project.lock_digest.clone(),
            stdlib_digest,
            producer_version: artifact.producer.version.clone(),
            analysis_digest: analysis_digest.to_string(),
            extensions,
        }
    }
}

/// One accepted module plus the contexts that produced it.
#[derive(Debug, Clone)]
pub struct ModuleFacts {
    pub module_id: String,
    pub package_instance_id: String,
    pub source: String,
    /// Lowercase hex SHA-256 of the exact module source.
    pub source_digest_hex: String,
    pub context_ids: Vec<String>,
    pub facts: DocumentFacts,
}

#[derive(Debug)]
pub struct AnalysisBatch {
    pub core: CoreIdentity,
    pub producer_version: String,
    pub contexts: Vec<ProjectContext>,
    pub modules: Vec<ModuleFacts>,
    pub diagnostics: DiagnosticSet,
    /// Entries whose Analysis invocation or validation failed.
    pub failed_entries: Vec<String>,
}

impl AnalysisBatch {
    pub fn module_for_path(&self, rel_path: &str) -> Option<&ModuleFacts> {
        self.modules
            .iter()
            .find(|module| module.facts.rel_path == rel_path)
    }
}

/// Run the core CLI for every entry candidate and build a merged, validated
/// batch. Entries are invoked in sorted order for deterministic diagnostics.
pub fn analyze_core(root: &std::path::Path, entries: &[String], core: &CoreCli) -> AnalysisBatch {
    let mut diagnostics = DiagnosticSet::new();
    let mut contexts: Vec<ProjectContext> = Vec::new();
    let mut modules: Vec<ModuleFacts> = Vec::new();
    let mut failed_entries = Vec::new();
    let mut producer_version = String::new();
    let mut entries: Vec<&String> = entries.iter().collect();
    entries.sort();

    for entry in entries {
        let emitted: AnalysisBytes = match core.emit_analysis(root, entry) {
            Ok(bytes) => bytes,
            Err(error) => {
                failed_entries.push(entry.clone());
                diagnostics.push(
                    Diagnostic::error(error.code, error.message)
                        .with_path(entry.as_str())
                        .with_hint("fix the document so the core CLI can emit Analysis"),
                );
                continue;
            }
        };
        let analysis_digest = sha256_prefixed(&emitted.bytes);
        let artifact = match parse_and_validate(&emitted.bytes) {
            Ok(artifact) => artifact,
            Err(problems) => {
                failed_entries.push(entry.clone());
                diagnostics.extend(problems.into_iter().map(|mut diagnostic| {
                    if diagnostic.path.is_none() {
                        diagnostic.path = Some(entry.clone());
                    }
                    diagnostic
                }));
                continue;
            }
        };
        if producer_version.is_empty() {
            producer_version = artifact.producer.version.clone();
        }
        let mapping = project_path_mapping(&artifact, entry);
        let scope_key = mapping_scope_key(&mapping);
        let mut artifact = artifact;
        namespace_artifact(&mut artifact, &scope_key);
        let context = ProjectContext::from_artifact(&artifact, &analysis_digest);
        // Artifact level warnings are preserved for the compile report.
        for diagnostic in &artifact.diagnostics {
            diagnostics.push(Diagnostic {
                code: diagnostic.code.clone(),
                severity: diagnostic.severity,
                path: Some(diagnostic.relative_path.clone()),
                span: diagnostic.span,
                message: diagnostic.message.clone(),
                hints: diagnostic.hints.clone(),
            });
        }

        // The core CLI reports paths relative to the Marqdo project root. The
        // selected knowledge root may be a subdirectory of that project (for
        // example an explicitly selected `history/` range), so project-relative
        // paths are mapped onto the selected root here; modules outside the
        // selected root stay unindexed instead of being re-bound.
        for module in &artifact.modules {
            let Some(module_path) = module_path_under_root(&module.relative_path, &mapping) else {
                continue;
            };
            match module_to_facts(&artifact, module, &context, &module_path, &mapping) {
                Ok(facts) => merge_module(
                    &mut modules,
                    &mut diagnostics,
                    ModuleFacts {
                        module_id: module.id.clone(),
                        package_instance_id: module.package_instance_id.clone(),
                        source: module.source.clone(),
                        source_digest_hex: sha256_hex(module.source.as_bytes()),
                        context_ids: vec![context.context_id.clone()],
                        facts,
                    },
                ),
                Err(problems) => diagnostics.merge(problems),
            }
        }
        // Store every context (deduplicated by id) even if all its modules were
        // already present from another entry.
        if !contexts
            .iter()
            .any(|existing| existing.context_id == context.context_id)
        {
            contexts.push(context);
        }
    }

    AnalysisBatch {
        core: core.identity.clone(),
        producer_version,
        contexts,
        modules,
        diagnostics,
        failed_entries,
    }
}

fn merge_module(
    modules: &mut Vec<ModuleFacts>,
    diagnostics: &mut DiagnosticSet,
    candidate: ModuleFacts,
) {
    if let Some(existing) = modules
        .iter_mut()
        .find(|module| module.module_id == candidate.module_id)
    {
        if existing.source_digest_hex != candidate.source_digest_hex {
            diagnostics.push(
                Diagnostic::error(
                    code::ANALYSIS_CONTEXT_CONFLICT,
                    format!(
                        "module identity `{}` reports different sources in one compilation; \
                         compile each Marqdo project root separately or add a root marqdo.yaml",
                        candidate.module_id
                    ),
                )
                .with_path(&candidate.facts.rel_path),
            );
            return;
        }
        for context_id in &candidate.context_ids {
            if !existing.context_ids.contains(context_id) {
                existing.context_ids.push(context_id.clone());
            }
        }
        return;
    }
    if let Some(existing) = modules
        .iter()
        .find(|module| module.facts.rel_path == candidate.facts.rel_path)
    {
        if existing.source_digest_hex != candidate.source_digest_hex
            || existing.module_id != candidate.module_id
        {
            diagnostics.push(
                Diagnostic::error(
                    code::ANALYSIS_CONTEXT_CONFLICT,
                    format!(
                        "two Analysis contexts map different modules to `{}`; \
                         compile each Marqdo project root separately or add a root marqdo.yaml",
                        candidate.facts.rel_path
                    ),
                )
                .with_path(&candidate.facts.rel_path),
            );
            return;
        }
    }
    modules.push(candidate);
}

// ---------------------------------------------------------------------------
// Parsing and semantic validation
// ---------------------------------------------------------------------------

/// Parse and fully validate one emitted artifact. Returns all problems found,
/// not just the first, so a bad producer is easy to diagnose.
pub fn parse_and_validate(bytes: &[u8]) -> Result<Artifact, DiagnosticSet> {
    let mut problems = DiagnosticSet::new();
    if let Err(message) = reject_duplicate_keys(bytes) {
        problems.push(Diagnostic::error(
            code::ANALYSIS_INVALID,
            format!("Analysis artifact is rejected: {message}"),
        ));
        return Err(problems);
    }
    let value: serde_json::Value = match serde_json::from_slice(bytes) {
        Ok(value) => value,
        Err(error) => {
            problems.push(Diagnostic::error(
                code::ANALYSIS_INVALID,
                format!("Analysis artifact is not valid JSON: {error}"),
            ));
            return Err(problems);
        }
    };
    if value.get("schema_version").is_some() {
        problems.push(
            Diagnostic::error(
                code::ANALYSIS_UNSUPPORTED,
                "Analysis artifact carries the retired `schema_version` member; the current \
                 marqdo.analysis contract has no protocol version and is never dual-read",
            )
            .with_hint("regenerate Analysis with the current marqdo CLI, reinstall the knowledge Tool and rebuild"),
        );
        return Err(problems);
    }
    let artifact: Artifact = match serde_json::from_value(value) {
        Ok(artifact) => artifact,
        Err(error) => {
            problems.push(Diagnostic::error(
                code::ANALYSIS_INVALID,
                format!("Analysis artifact does not match the current marqdo.analysis closed shape: {error}"),
            ));
            return Err(problems);
        }
    };
    for issue in validate_semantics(&artifact) {
        problems.push(issue);
    }
    if problems.has_errors() {
        problems.sorted();
        return Err(problems);
    }
    Ok(artifact)
}

fn error(message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(code::ANALYSIS_INVALID, message)
}

fn validate_semantics(artifact: &Artifact) -> Vec<Diagnostic> {
    let mut issues = Vec::new();
    if artifact.schema != ANALYSIS_SCHEMA {
        issues.push(error(format!(
            "schema must be `{ANALYSIS_SCHEMA}`, found `{}`",
            artifact.schema
        )));
    }
    if let Err(message) = validate_extensions("analysis", &artifact.extensions) {
        issues.push(Diagnostic::error(code::ANALYSIS_INVALID, message));
    }
    for diagnostic in &artifact.diagnostics {
        if let Err(message) =
            validate_extensions("diagnostics[].extensions", &diagnostic.extensions)
        {
            issues.push(Diagnostic::error(code::ANALYSIS_INVALID, message));
        }
    }
    if artifact.producer.name != "marqdo" {
        issues.push(error("producer.name must be `marqdo`"));
    }
    if artifact.producer.markdown_profile != MARKDOWN_PROFILE {
        issues.push(error(format!(
            "producer.markdown_profile must be `{MARKDOWN_PROFILE}`"
        )));
    }
    if artifact.producer.version.trim().is_empty() {
        issues.push(error("producer.version must not be empty"));
    }
    validate_project(artifact, &mut issues);
    if artifact.modules.len() > MAX_MODULES {
        issues.push(Diagnostic::error(
            code::BUDGET_EXCEEDED,
            format!(
                "Analysis reports {} modules, above the {MAX_MODULES} module budget",
                artifact.modules.len()
            ),
        ));
    }

    let mut ids = HashSet::new();
    let mut previous_id: Option<&str> = None;
    for module in &artifact.modules {
        if !ids.insert(module.id.as_str()) {
            issues.push(
                error(format!("duplicate module id `{}`", module.id))
                    .with_path(&module.relative_path),
            );
        }
        if let Some(previous) = previous_id {
            if previous > module.id.as_str() {
                issues.push(
                    error("modules are not sorted by canonical id")
                        .with_path(&module.relative_path),
                );
            }
        }
        previous_id = Some(module.id.as_str());
        validate_module(artifact, module, &mut issues);
    }
    if !artifact
        .modules
        .iter()
        .any(|module| module.id == artifact.project.entry_module_id)
    {
        issues.push(error(format!(
            "project.entry_module_id `{}` does not occur exactly once in modules",
            artifact.project.entry_module_id
        )));
    }
    validate_artifact_diagnostics(artifact, &ids, &mut issues);
    issues
}

fn validate_project(artifact: &Artifact, issues: &mut Vec<Diagnostic>) {
    let project = &artifact.project;
    let expected_identity = match project.identity_kind {
        IdentityKind::Manifest if !valid_manifest_root_id(&project.root_id) => {
            Some("`identity_kind: manifest` requires `root:<project.name>@<project.version>`")
        }
        IdentityKind::WorkspaceSnapshot if !crate::model::is_sha256_prefixed(&project.root_id) => {
            Some("`identity_kind: workspace_snapshot` requires a `sha256:` content snapshot")
        }
        _ => None,
    };
    if let Some(expected) = expected_identity {
        issues.push(root_identity_error(expected));
    } else if project.identity_kind == IdentityKind::Manifest
        && artifact.modules.iter().any(|module| {
            module.id == project.entry_module_id && module.package_instance_id != project.root_id
        })
    {
        issues.push(root_identity_error(
            "the manifest identity differs from the entry module's package instance",
        ));
    }
    for (name, digest) in [
        ("lock_digest", &project.lock_digest),
        ("manifest_digest", &project.manifest_digest),
    ] {
        if !digest.is_empty() && !crate::model::is_sha256_prefixed(digest) {
            issues.push(error(format!("project.{name} is not a `sha256:` digest")));
        }
    }
    if let Some(stdlib) = &project.stdlib {
        if stdlib.version.trim().is_empty() || stdlib.instance_id.trim().is_empty() {
            issues.push(error(
                "project.stdlib version/instance_id must not be empty",
            ));
        }
        if !crate::model::is_sha256_prefixed(&stdlib.digest) {
            issues.push(error("project.stdlib.digest is not a `sha256:` digest"));
        }
    }
    for extension in &project.extensions {
        for (name, digest) in [
            ("manifest_digest", &extension.manifest_digest),
            ("artifact_digest", &extension.artifact_digest),
        ] {
            if !crate::model::is_sha256_prefixed(digest) {
                issues.push(error(format!(
                    "extension `{}` {name} is not a `sha256:` digest",
                    extension.name
                )));
            }
        }
        if extension.name.trim().is_empty()
            || extension.version.trim().is_empty()
            || extension.logical_owner.trim().is_empty()
            || extension.source.trim().is_empty()
            || extension.selected_target.trim().is_empty()
        {
            issues.push(error("extension identity fields must not be empty"));
        }
    }
}

fn root_identity_error(reason: &str) -> Diagnostic {
    error(format!("invalid project.root_id: {reason}")).with_hint(ANALYSIS_REGENERATE_HINT)
}

fn valid_manifest_root_id(root_id: &str) -> bool {
    let Some(rest) = root_id.strip_prefix("root:") else {
        return false;
    };
    // The CLI emits `root:<project.name>@<project.version>` verbatim: it
    // preserves Unicode spelling, does not require ASCII or SemVer, and allows
    // an '@' inside either manifest part. Only the empty parts that
    // `Manifest::validate` rejects are invalid here.
    rest.match_indices('@').any(|(separator, _)| {
        !rest[..separator].trim().is_empty() && !rest[separator + 1..].trim().is_empty()
    })
}

fn validate_module(artifact: &Artifact, module: &Module, issues: &mut Vec<Diagnostic>) {
    let path = module.relative_path.clone();
    macro_rules! push {
        ($diagnostic:expr) => {
            issues.push($diagnostic.with_path(path.clone()))
        };
    }
    if crate::document::discovery::validate_relative_path(&module.relative_path).is_err() {
        push!(error(
            "module.relative_path is not a safe root-relative path"
        ));
    }
    if module.package_instance_id.trim().is_empty() {
        push!(error("module.package_instance_id must not be empty"));
    }
    if module.id != format!("{}::{}", module.package_instance_id, module.relative_path) {
        push!(error(format!(
            "module.id `{}` is not package_instance_id::relative_path",
            module.id
        )));
    }
    if !crate::model::is_sha256_hex(&module.source_digest) {
        push!(error(
            "module.source_digest must be 64 lowercase hex characters"
        ));
    }
    let computed = sha256_hex(module.source.as_bytes());
    if computed != module.source_digest {
        push!(error(
            "module.source_digest does not match the module source bytes"
        ));
    }
    let source = module.source.as_bytes();
    if module.document.kind != super::ast::AstKind::Document {
        push!(error("module.document must be a document node"));
    }
    if module.document.span != Span::new(0, source.len() as u64) {
        push!(error(
            "module.document span must cover the whole module source"
        ));
    }
    if let Err(message) = module.document.validate(source, super::MAX_AST_DEPTH) {
        push!(error(format!("module.document is invalid: {message}")));
    }
    count_ast_nodes(&module.document, &mut 0u64, issues, &path);

    let mut unit_index: HashMap<&str, usize> = HashMap::new();
    for (index, unit) in module.units.iter().enumerate() {
        if unit_index.insert(unit.id.as_str(), index).is_some() {
            push!(error(format!("duplicate unit id `{}`", unit.id)));
        }
    }
    if module.units.is_empty()
        || module.units[0].kind != UnitKindA::Root
        || module.units[0].span != Span::new(0, source.len() as u64)
    {
        push!(error(
            "units must start with one root unit covering the whole source"
        ));
    }
    if module
        .units
        .iter()
        .filter(|unit| unit.kind == UnitKindA::Root)
        .count()
        != 1
    {
        push!(error("there must be exactly one root unit"));
    }
    let mut anchor_names = HashSet::new();
    for anchor in &module.anchors {
        if !anchor_names.insert(anchor.anchor.as_str()) {
            push!(error(format!("duplicate anchor `{}`", anchor.anchor)));
        }
        if !unit_index.contains_key(anchor.unit_id.as_str()) {
            push!(error(format!(
                "anchor `{}` names an unknown unit",
                anchor.anchor
            )));
        }
    }
    for (index, unit) in module.units.iter().enumerate() {
        validate_unit(module, index, unit, &unit_index, source, issues, &path);
    }
    validate_units_are_ordered(module, source, issues, &path);
    validate_functions(module, &unit_index, source, issues, &path);
    for import in &module.imports {
        check_span(import.span, source, &path, "import", issues);
        if let Some(resolved) = &import.resolved {
            if !resolved.contains("::") {
                push!(error("resolved import target is not a canonical module id"));
            }
        }
    }
    validate_references(module, &unit_index, source, issues, &path);
    validate_calls(module, source, issues, &path);
    validate_resources(module, &unit_index, source, issues, &path);
    let _ = artifact;
}

fn count_ast_nodes(node: &AstNode, count: &mut u64, issues: &mut Vec<Diagnostic>, path: &str) {
    *count += 1;
    if *count > MAX_AST_NODES as u64 {
        issues.push(
            error(format!(
                "document AST exceeds the {MAX_AST_NODES} node budget"
            ))
            .with_path(path),
        );
        return;
    }
    for child in &node.children {
        count_ast_nodes(child, count, issues, path);
    }
}

fn check_span(span: Span, source: &[u8], path: &str, what: &str, issues: &mut Vec<Diagnostic>) {
    if !span.on_utf8_boundaries(source) {
        issues.push(
            error(format!(
                "{what} span {} is outside the source or splits a UTF-8 character",
                span
            ))
            .with_path(path),
        );
    }
}

fn validate_unit(
    module: &Module,
    index: usize,
    unit: &Unit,
    unit_index: &HashMap<&str, usize>,
    source: &[u8],
    issues: &mut Vec<Diagnostic>,
    path: &str,
) {
    check_span(unit.span, source, path, "unit", issues);
    if let Some(heading) = unit.heading_span {
        check_span(heading, source, path, "unit heading", issues);
        if !unit.span.contains(heading) {
            issues.push(
                error(format!(
                    "unit `{}` section span does not contain its heading",
                    unit.name
                ))
                .with_path(path),
            );
        }
    }
    if index == 0 {
        if unit.path != Vec::<String>::new()
            || unit.parent_id.is_some()
            || unit.kind != UnitKindA::Root
            || unit.level != 0
            || !unit.name.is_empty()
            || unit.heading_span.is_some()
            || unit.function.is_some()
            || unit.mode != Mode::Knowledge
            || unit.mode_origin != ModeOrigin::Default
            || unit.mode_source_unit_id != unit.id
        {
            issues.push(error("root unit has inconsistent root fields").with_path(path));
        }
        return;
    }
    if unit.path.is_empty() {
        issues
            .push(error(format!("non-root unit `{}` has an empty path", unit.id)).with_path(path));
    }
    if !(1..=6).contains(&unit.level) {
        issues.push(error(format!("unit `{}` has an invalid level", unit.id)).with_path(path));
    }
    if unit.heading_span.is_none() {
        issues.push(
            error(format!("non-root unit `{}` has no heading span", unit.id)).with_path(path),
        );
    }
    let Some(parent_id) = &unit.parent_id else {
        issues.push(error(format!("non-root unit `{}` has no parent", unit.id)).with_path(path));
        return;
    };
    let Some(parent_index) = unit_index.get(parent_id.as_str()) else {
        issues.push(error(format!("unit `{}` names an unknown parent", unit.id)).with_path(path));
        return;
    };
    let parent = &module.units[*parent_index];
    if unit.path.len() != parent.path.len() + 1 || unit.path[..parent.path.len()] != parent.path[..]
    {
        issues.push(
            error(format!(
                "unit `{}` path is not parent.path + its own name",
                unit.id
            ))
            .with_path(path),
        );
    }
    match unit.kind {
        UnitKindA::Function => {
            if unit.function.is_none() {
                issues.push(
                    error(format!("function unit `{}` has no function id", unit.id))
                        .with_path(path),
                );
            }
            if unit.mode != Mode::Exec {
                issues.push(
                    error(format!("function unit `{}` must be in exec mode", unit.id))
                        .with_path(path),
                );
            }
        }
        UnitKindA::Section => {
            // A nested Exec section belongs to the enclosing Exec H2 function;
            // the Analysis contract explicitly allows `function` here.
            if unit.function.is_some() && unit.mode != Mode::Exec {
                issues.push(
                    error(format!(
                        "section unit `{}` owns a function outside exec mode",
                        unit.id
                    ))
                    .with_path(path),
                );
            }
        }
        _ => {
            if unit.function.is_some() {
                issues.push(
                    error(format!("non-function unit `{}` owns a function", unit.id))
                        .with_path(path),
                );
            }
        }
    }
    // Mode source must be the unit itself or an ancestor.
    let mut cursor = Some(index);
    let mut found = false;
    let mut guard = 0usize;
    while let Some(current) = cursor {
        guard += 1;
        if guard > module.units.len() + 1 {
            issues.push(error("unit parent chain contains a cycle").with_path(path));
            break;
        }
        if module.units[current].id == unit.mode_source_unit_id {
            found = true;
            break;
        }
        cursor = module.units[current]
            .parent_id
            .as_ref()
            .and_then(|parent| unit_index.get(parent.as_str()).copied());
    }
    if !found {
        issues.push(
            error(format!(
                "unit `{}` mode source is not itself or an ancestor",
                unit.id
            ))
            .with_path(path),
        );
    }
}

fn validate_units_are_ordered(
    module: &Module,
    source: &[u8],
    issues: &mut Vec<Diagnostic>,
    path: &str,
) {
    let mut last_start = 0u64;
    for (index, unit) in module.units.iter().enumerate() {
        let start = unit
            .heading_span
            .map(|span| span.start)
            .unwrap_or(unit.span.start);
        if index > 0 && start < last_start {
            issues.push(error("units are not in document order").with_path(path));
            break;
        }
        last_start = start;
        if !unit.span.on_utf8_boundaries(source) {
            break;
        }
    }
}

fn validate_functions(
    module: &Module,
    unit_index: &HashMap<&str, usize>,
    source: &[u8],
    issues: &mut Vec<Diagnostic>,
    path: &str,
) {
    let mut function_ids = HashSet::new();
    let mut unit_functions: HashMap<&str, &str> = HashMap::new();
    for function in &module.functions {
        if !function_ids.insert(function.id.as_str()) {
            issues.push(error(format!("duplicate function id `{}`", function.id)).with_path(path));
        }
        let Some(unit_index_value) = unit_index.get(function.unit_id.as_str()) else {
            issues.push(
                error(format!("function `{}` names an unknown unit", function.id)).with_path(path),
            );
            continue;
        };
        let unit = &module.units[*unit_index_value];
        if unit.kind != UnitKindA::Function
            || unit.function.as_deref() != Some(function.id.as_str())
        {
            issues.push(
                error(format!(
                    "function `{}` is not the function of its unit",
                    function.id
                ))
                .with_path(path),
            );
        }
        if unit_functions
            .insert(unit.id.as_str(), function.id.as_str())
            .is_some()
        {
            issues.push(error(format!("unit `{}` has several functions", unit.id)).with_path(path));
        }
        if !unit.span.contains(function.span) || !function.span.contains(function.heading_span) {
            issues.push(
                error(format!(
                    "function `{}` span is not inside its unit section",
                    function.id
                ))
                .with_path(path),
            );
        }
        if Some(function.heading_span) != unit.heading_span {
            issues.push(
                error(format!(
                    "function `{}` heading span differs from its unit heading",
                    function.id
                ))
                .with_path(path),
            );
        }
        check_span(function.span, source, path, "function", issues);
        check_span(
            function.heading_span,
            source,
            path,
            "function heading",
            issues,
        );
        if function.effects.len() != 1 || function.effects[0] != "unknown" {
            issues.push(
                error(format!(
                    "function `{}` effects must be the conservative [\"unknown\"]",
                    function.id
                ))
                .with_path(path),
            );
        }
        let mut params = HashSet::new();
        for param in &function.signature.params {
            if !param.span.on_utf8_boundaries(source) {
                let reason = if param.span.start > param.span.end {
                    "has its end before its start".to_string()
                } else if param.span.end > source.len() as u64 {
                    format!("is outside the {}-byte module source", source.len())
                } else {
                    let offending = if !module.source.is_char_boundary(param.span.start as usize) {
                        param.span.start
                    } else {
                        param.span.end
                    };
                    format!("splits a UTF-8 character at byte {offending}")
                };
                issues.push(
                    error(format!("parameter span {} {reason}", param.span))
                        .with_path(path)
                        .with_hint(ANALYSIS_REGENERATE_HINT),
                );
            }
            if !params.insert(param.name.as_str()) {
                issues.push(
                    error(format!(
                        "function `{}` has duplicate parameter `{}`",
                        function.id, param.name
                    ))
                    .with_path(path),
                );
            }
            if let Some(default) = &param.default {
                if let Err(message) = validate_expression(default, source, 0) {
                    issues.push(
                        error(format!(
                            "function `{}` parameter `{}` default is invalid: {message}",
                            function.id, param.name
                        ))
                        .with_path(path),
                    );
                }
            }
        }
        for statement in &function.body {
            if let Err(message) = validate_statement(statement, source, 0) {
                issues.push(
                    error(format!(
                        "function `{}` body is invalid: {message}",
                        function.id
                    ))
                    .with_path(path),
                );
                break;
            }
        }
    }
    for unit in &module.units {
        if unit.kind == UnitKindA::Function && !unit_functions.contains_key(unit.id.as_str()) {
            issues.push(
                error(format!("function unit `{}` has no function", unit.id)).with_path(path),
            );
        }
    }
}

fn validate_references(
    module: &Module,
    unit_index: &HashMap<&str, usize>,
    source: &[u8],
    issues: &mut Vec<Diagnostic>,
    path: &str,
) {
    let module_id = module.id.as_str();
    for reference in &module.references {
        if reference.source != module_id {
            issues.push(error("reference source is not this module").with_path(path));
        }
        if !unit_index.contains_key(reference.source_unit.as_str()) {
            issues.push(error("reference source_unit is unknown").with_path(path));
        }
        check_span(reference.span, source, path, "reference", issues);
        if reference
            .fragment
            .as_deref()
            .is_some_and(|fragment| fragment.contains('\0'))
        {
            issues.push(error("reference fragment contains a NUL byte").with_path(path));
        }
        if let Some(candidate_path) = &reference.candidate_path {
            if crate::document::discovery::validate_relative_path(candidate_path).is_err() {
                issues.push(
                    error("reference candidate_path is not a safe relative path").with_path(path),
                );
            }
        }
        match reference.state {
            RefState::Resolved => match reference.target_kind {
                Some(TargetKind::Module) => {
                    if reference.target_module.is_none() {
                        issues.push(
                            error("resolved module reference has no target_module").with_path(path),
                        );
                    }
                    if reference.fragment.as_deref().is_some_and(|f| !f.is_empty())
                        && reference.target_unit.is_none()
                    {
                        issues.push(
                            error("resolved fragment reference has no target_unit").with_path(path),
                        );
                    }
                }
                Some(TargetKind::File) => {
                    if reference.target_module.is_some() {
                        issues.push(
                            error("resolved file reference unexpectedly names a module")
                                .with_path(path),
                        );
                    }
                }
                None => issues.push(error("resolved reference has no target_kind").with_path(path)),
            },
            RefState::NotLoaded => {
                if reference.target_module.is_some()
                    || reference.target_unit.is_some()
                    || reference.target_kind.is_some()
                {
                    issues.push(
                        error("not_loaded reference must not claim a resolved target")
                            .with_path(path),
                    );
                }
            }
            RefState::Ambiguous => {
                if reference.target_unit.is_some() || reference.candidates.len() < 2 {
                    issues.push(
                        error("ambiguous reference must list two or more candidates and no target")
                            .with_path(path),
                    );
                }
            }
            RefState::Missing | RefState::External | RefState::OutsideScope | RefState::Invalid => {
                if reference.target_unit.is_some() {
                    issues.push(
                        error("unresolved reference must not have a target unit").with_path(path),
                    );
                }
            }
        }
        if reference.state != RefState::Resolved && reference.candidates.len() > 64 {
            issues.push(error("reference candidate list exceeds 64 entries").with_path(path));
        }
    }
}

fn validate_calls(module: &Module, source: &[u8], issues: &mut Vec<Diagnostic>, path: &str) {
    let functions: HashSet<&str> = module.functions.iter().map(|f| f.id.as_str()).collect();
    for call in &module.calls {
        if !functions.contains(call.function.as_str()) {
            issues.push(error("call owner is not a function of this module").with_path(path));
        }
        check_span(call.span, source, path, "call", issues);
        if let Err(message) = validate_callee(&call.callee, source, 0) {
            issues.push(error(format!("call callee is invalid: {message}")).with_path(path));
        }
        match call.state {
            CallState::Function => {
                if call.target.as_deref().is_none_or(str::is_empty)
                    || call.target_kind != Some(CallTargetKind::Function)
                {
                    issues.push(error("function call has no function target").with_path(path));
                }
            }
            CallState::Builtin => {
                if call.target.as_deref().is_none_or(str::is_empty)
                    || call.target_kind != Some(CallTargetKind::Builtin)
                {
                    issues.push(error("builtin call has no builtin target").with_path(path));
                }
            }
            CallState::Plugin => {
                if call.target.as_deref().is_none_or(str::is_empty)
                    || call.target_kind != Some(CallTargetKind::Plugin)
                    || call.target_owner.is_none()
                {
                    issues.push(error("plugin call has no plugin target/owner").with_path(path));
                }
                if let Some(owner) = &call.target_owner {
                    if !crate::model::is_sha256_prefixed(&owner.digest) || owner.package.is_empty()
                    {
                        issues
                            .push(error("plugin target_owner identity is invalid").with_path(path));
                    }
                }
            }
            CallState::Unresolved => {
                if call.target.is_some()
                    || call.target_kind.is_some()
                    || call.target_owner.is_some()
                {
                    issues.push(error("unresolved call must not claim a target").with_path(path));
                }
                if call.reason.is_none() {
                    issues.push(
                        error("unresolved call must state a dynamic/unbound reason")
                            .with_path(path),
                    );
                }
            }
        }
    }
}

fn validate_resources(
    module: &Module,
    unit_index: &HashMap<&str, usize>,
    source: &[u8],
    issues: &mut Vec<Diagnostic>,
    path: &str,
) {
    let mut ids = HashSet::new();
    for resource in &module.resources {
        if !ids.insert(resource.id.as_str()) {
            issues.push(error(format!("duplicate resource id `{}`", resource.id)).with_path(path));
        }
        if !resource.id.starts_with(&format!("{}#resource:", module.id)) {
            issues.push(
                error(format!("resource id `{}` is not module-local", resource.id)).with_path(path),
            );
        }
        if resource.module_id != module.id {
            issues.push(error("resource module_id is not this module").with_path(path));
        }
        if !unit_index.contains_key(resource.unit_id.as_str()) {
            issues.push(error("resource unit_id is unknown").with_path(path));
        }
        check_span(resource.span, source, path, "resource", issues);
        if !crate::model::is_sha256_hex(&resource.content_digest) {
            issues.push(error("resource content_digest must be 64 lowercase hex").with_path(path));
        }
        match resource.kind {
            ResourceKind::Formula => {
                if resource.language.is_some() || resource.display.is_none() {
                    issues.push(
                        error("formula resource must have display and no language").with_path(path),
                    );
                }
            }
            ResourceKind::Code => {
                if resource.display.is_some() {
                    issues.push(error("code resource must not have display").with_path(path));
                }
            }
        }
    }
}

fn validate_artifact_diagnostics(
    artifact: &Artifact,
    module_ids: &HashSet<&str>,
    issues: &mut Vec<Diagnostic>,
) {
    for diagnostic in &artifact.diagnostics {
        if diagnostic.severity == Severity::Error {
            issues.push(
                error(format!(
                    "successful Analysis must not contain error diagnostics (found `{}`)",
                    diagnostic.code
                ))
                .with_path(&diagnostic.relative_path),
            );
        }
        if diagnostic.message.trim().is_empty() {
            issues.push(
                error("Analysis diagnostic message is empty").with_path(&diagnostic.relative_path),
            );
        }
        if !module_ids.contains(diagnostic.module.as_str()) {
            issues.push(
                error("Analysis diagnostic names an unknown module")
                    .with_path(&diagnostic.relative_path),
            );
        }
        if let Some(span) = diagnostic.span {
            if let Some(module) = artifact
                .modules
                .iter()
                .find(|module| module.id == diagnostic.module)
            {
                if !span.on_utf8_boundaries(module.source.as_bytes()) {
                    issues.push(
                        error("Analysis diagnostic span is invalid")
                            .with_path(&module.relative_path),
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Expression / statement semantic validation
// ---------------------------------------------------------------------------

fn span_value(value: &serde_json::Value, source: &[u8], what: &str) -> Result<Span, String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{what} span must be an object"))?;
    if object.len() != 2 || !object.contains_key("start") || !object.contains_key("end") {
        return Err(format!("{what} span must contain exactly start and end"));
    }
    let start = object["start"]
        .as_u64()
        .ok_or_else(|| format!("{what} span start must be a non-negative integer"))?;
    let end = object["end"]
        .as_u64()
        .ok_or_else(|| format!("{what} span end must be a non-negative integer"))?;
    let span = Span::new(start, end);
    if !span.on_utf8_boundaries(source) {
        return Err(format!("{what} span {span} is outside the source"));
    }
    Ok(span)
}

fn require_keys(value: &serde_json::Value, allowed: &[&str], what: &str) -> Result<(), String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{what} must be an object"))?;
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{what} has unknown attribute `{key}`"));
        }
    }
    for key in allowed {
        if !object.contains_key(*key) {
            return Err(format!("{what} is missing required attribute `{key}`"));
        }
    }
    Ok(())
}

fn validate_statement(
    value: &serde_json::Value,
    source: &[u8],
    depth: usize,
) -> Result<(), String> {
    if depth > MAX_EXPRESSION_DEPTH {
        return Err("statement nesting exceeds the depth budget".to_string());
    }
    let object = value
        .as_object()
        .ok_or_else(|| "statement must be an object".to_string())?;
    let kind = object
        .get("kind")
        .and_then(|kind| kind.as_str())
        .ok_or_else(|| "statement kind is missing".to_string())?;
    match kind {
        "assign" => {
            require_keys(
                value,
                &["kind", "target", "value", "span"],
                "assign statement",
            )?;
            span_value(&object["span"], source, "assign statement")?;
            validate_place(&object["target"], source, depth)?;
            validate_expression(&object["value"], source, depth)?;
        }
        "expression" => {
            require_keys(value, &["kind", "value", "span"], "expression statement")?;
            span_value(&object["span"], source, "expression statement")?;
            validate_expression(&object["value"], source, depth)?;
        }
        "branch" => {
            require_keys(value, &["kind", "arms", "span"], "branch statement")?;
            span_value(&object["span"], source, "branch statement")?;
            let arms = object["arms"]
                .as_array()
                .ok_or_else(|| "branch arms must be an array".to_string())?;
            if arms.is_empty() {
                return Err("branch must have at least one arm".to_string());
            }
            for arm in arms {
                require_keys(
                    arm,
                    &["condition", "condition_span", "body", "span"],
                    "branch arm",
                )?;
                span_value(&arm["span"], source, "branch arm")?;
                validate_expression(&arm["condition"], source, depth + 1)?;
                span_value(&arm["condition_span"], source, "branch condition")?;
                validate_body(&arm["body"], source, depth + 1)?;
            }
        }
        "loop" => {
            require_keys(
                value,
                &["kind", "condition", "condition_span", "body", "span"],
                "loop statement",
            )?;
            span_value(&object["span"], source, "loop statement")?;
            validate_expression(&object["condition"], source, depth)?;
            span_value(&object["condition_span"], source, "loop condition")?;
            validate_body(&object["body"], source, depth + 1)?;
        }
        "return" => {
            require_keys(value, &["kind", "value", "span"], "return statement")?;
            span_value(&object["span"], source, "return statement")?;
            validate_expression(&object["value"], source, depth)?;
        }
        "break" | "continue" => {
            require_keys(value, &["kind", "span"], "control statement")?;
            span_value(&object["span"], source, "control statement")?;
        }
        other => return Err(format!("unknown statement kind `{other}`")),
    }
    Ok(())
}

fn validate_body(value: &serde_json::Value, source: &[u8], depth: usize) -> Result<(), String> {
    let statements = value
        .as_array()
        .ok_or_else(|| "statement body must be an array".to_string())?;
    for statement in statements {
        validate_statement(statement, source, depth + 1)?;
    }
    Ok(())
}

fn validate_place(value: &serde_json::Value, source: &[u8], depth: usize) -> Result<(), String> {
    if value.is_string() {
        if value.as_str().is_none_or(str::is_empty) {
            return Err("assignment target must not be empty".to_string());
        }
        return Ok(());
    }
    require_keys(value, &["kind", "base", "index", "span"], "index place")?;
    let object = value.as_object().expect("checked");
    if object["kind"] != "index" {
        return Err("place kind must be `index`".to_string());
    }
    span_value(&object["span"], source, "place")?;
    validate_expression(&object["base"], source, depth)?;
    validate_expression(&object["index"], source, depth)
}

fn validate_expression(
    value: &serde_json::Value,
    source: &[u8],
    depth: usize,
) -> Result<(), String> {
    if depth > MAX_EXPRESSION_DEPTH {
        return Err("expression nesting exceeds the depth budget".to_string());
    }
    let object = value
        .as_object()
        .ok_or_else(|| "expression must be an object".to_string())?;
    let kind = object
        .get("kind")
        .and_then(|kind| kind.as_str())
        .ok_or_else(|| "expression kind is missing".to_string())?;
    match kind {
        "literal" => {
            let object = value
                .as_object()
                .ok_or_else(|| "literal expression must be an object".to_string())?;
            for key in object.keys() {
                if !["kind", "type", "value", "span"].contains(&key.as_str()) {
                    return Err(format!("literal expression has unknown attribute `{key}`"));
                }
            }
            for key in ["kind", "type", "span"] {
                if !object.contains_key(key) {
                    return Err(format!(
                        "literal expression is missing required attribute `{key}`"
                    ));
                }
            }
            span_value(&object["span"], source, "literal expression")?;
            match object["type"].as_str() {
                Some("int") => {
                    let text = object["value"]
                        .as_str()
                        .ok_or_else(|| "int literal value must be a decimal string".to_string())?;
                    if text.is_empty()
                        || !text
                            .strip_prefix('-')
                            .unwrap_or(text)
                            .bytes()
                            .all(|byte| byte.is_ascii_digit())
                    {
                        return Err("int literal value must be a decimal string".to_string());
                    }
                }
                Some("float") => {
                    let number = object["value"]
                        .as_f64()
                        .ok_or_else(|| "float literal value must be a finite number".to_string())?;
                    if !number.is_finite() {
                        return Err("float literal must be finite".to_string());
                    }
                }
                Some("text") => {
                    if !object["value"].is_string() {
                        return Err("text literal value must be a string".to_string());
                    }
                }
                Some("bool") => {
                    if !object["value"].is_boolean() {
                        return Err("bool literal value must be a boolean".to_string());
                    }
                }
                Some("none") => {
                    // The public schema forbids `value` for `none`.
                    if object.contains_key("value") {
                        return Err("none literal must not carry a value".to_string());
                    }
                }
                Some(other) => return Err(format!("unknown literal type `{other}`")),
                None => return Err("literal type is missing".to_string()),
            }
        }
        "variable" => {
            require_keys(value, &["kind", "name", "span"], "variable expression")?;
            span_value(&object["span"], source, "variable expression")?;
            if object["name"].as_str().is_none_or(str::is_empty) {
                return Err("variable name must not be empty".to_string());
            }
        }
        "list" => {
            require_keys(value, &["kind", "items", "span"], "list expression")?;
            span_value(&object["span"], source, "list expression")?;
            for item in object["items"]
                .as_array()
                .ok_or_else(|| "list items must be an array".to_string())?
            {
                validate_expression(item, source, depth + 1)?;
            }
        }
        "record" => {
            require_keys(value, &["kind", "entries", "span"], "record expression")?;
            span_value(&object["span"], source, "record expression")?;
            for entry in object["entries"]
                .as_array()
                .ok_or_else(|| "record entries must be an array".to_string())?
            {
                require_keys(entry, &["key", "key_span", "value"], "record entry")?;
                if entry["key"].as_str().is_none_or(str::is_empty) {
                    return Err("record key must not be empty".to_string());
                }
                span_value(&entry["key_span"], source, "record key")?;
                validate_expression(&entry["value"], source, depth + 1)?;
            }
        }
        "unary" => {
            require_keys(
                value,
                &["kind", "op", "operand", "span"],
                "unary expression",
            )?;
            span_value(&object["span"], source, "unary expression")?;
            match object["op"].as_str() {
                Some("not" | "neg" | "pos") => {}
                _ => return Err("unknown unary operator".to_string()),
            }
            validate_expression(&object["operand"], source, depth + 1)?;
        }
        "binary" => {
            require_keys(
                value,
                &["kind", "op", "left", "right", "span"],
                "binary expression",
            )?;
            span_value(&object["span"], source, "binary expression")?;
            const OPS: [&str; 15] = [
                "or",
                "and",
                "eq",
                "ne",
                "lt",
                "le",
                "gt",
                "ge",
                "add",
                "sub",
                "mul",
                "div",
                "floor_div",
                "mod",
                "pow",
            ];
            if !object["op"].as_str().is_some_and(|op| OPS.contains(&op)) {
                return Err("unknown binary operator".to_string());
            }
            validate_expression(&object["left"], source, depth + 1)?;
            validate_expression(&object["right"], source, depth + 1)?;
        }
        "member" => {
            require_keys(
                value,
                &["kind", "base", "field", "span"],
                "member expression",
            )?;
            span_value(&object["span"], source, "member expression")?;
            if object["field"].as_str().is_none_or(str::is_empty) {
                return Err("member field must not be empty".to_string());
            }
            validate_expression(&object["base"], source, depth + 1)?;
        }
        "index" => {
            require_keys(
                value,
                &["kind", "base", "index", "span"],
                "index expression",
            )?;
            span_value(&object["span"], source, "index expression")?;
            validate_expression(&object["base"], source, depth + 1)?;
            validate_expression(&object["index"], source, depth + 1)?;
        }
        "call" => {
            require_keys(
                value,
                &["kind", "callee", "args", "span"],
                "call expression",
            )?;
            span_value(&object["span"], source, "call expression")?;
            validate_expression(&object["callee"], source, depth + 1)?;
            for argument in object["args"]
                .as_array()
                .ok_or_else(|| "call args must be an array".to_string())?
            {
                require_keys(argument, &["name", "value", "span"], "call argument")?;
                span_value(&argument["span"], source, "call argument")?;
                if let Some(name) = argument["name"].as_str() {
                    if name.is_empty() {
                        return Err("argument name must not be empty".to_string());
                    }
                } else if !argument["name"].is_null() {
                    return Err("argument name must be a string or null".to_string());
                }
                validate_expression(&argument["value"], source, depth + 1)?;
            }
        }
        other => return Err(format!("unknown expression kind `{other}`")),
    }
    Ok(())
}

fn validate_callee(value: &serde_json::Value, source: &[u8], depth: usize) -> Result<(), String> {
    if depth > MAX_EXPRESSION_DEPTH {
        return Err("callee nesting exceeds the depth budget".to_string());
    }
    let object = value
        .as_object()
        .ok_or_else(|| "callee must be an object".to_string())?;
    match object.get("kind").and_then(|kind| kind.as_str()) {
        Some("ident") => {
            require_keys(value, &["kind", "name"], "identifier callee")?;
            if object["name"].as_str().is_none_or(str::is_empty) {
                return Err("callee name must not be empty".to_string());
            }
        }
        Some("member") => {
            require_keys(value, &["kind", "base", "field"], "member callee")?;
            if object["field"].as_str().is_none_or(str::is_empty) {
                return Err("callee field must not be empty".to_string());
            }
            validate_callee(&object["base"], source, depth + 1)?;
        }
        Some("expression") => {
            require_keys(value, &["kind", "span"], "expression callee")?;
            span_value(&object["span"], source, "expression callee")?;
        }
        Some(other) => return Err(format!("unknown callee kind `{other}`")),
        None => return Err("callee kind is missing".to_string()),
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Conversion into DocumentFacts
// ---------------------------------------------------------------------------

/// How an Analysis artifact's project-relative paths map onto the selected
/// knowledge root.
///
/// The core CLI reports module paths relative to the Marqdo project root, which
/// may be the knowledge root itself (Direct), a descendant of it
/// (ProjectRelative), or an ancestor of it (RootRelative). The knowledge root
/// is never assumed to equal one project root: a workspace can contain several
/// independent project roots.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ProjectPathMapping {
    Direct,
    ProjectRelative(String),
    RootRelative(String),
}

fn project_path_mapping(artifact: &Artifact, entry_rel: &str) -> ProjectPathMapping {
    let Some(entry_module) = artifact
        .modules
        .iter()
        .find(|module| module.id == artifact.project.entry_module_id)
    else {
        return ProjectPathMapping::Direct;
    };
    let entry = entry_rel.trim_matches('/');
    let module_rel = entry_module.relative_path.trim_matches('/');
    if entry == module_rel {
        return ProjectPathMapping::Direct;
    }
    if let Some(prefix) = entry.strip_suffix(module_rel) {
        let prefix = prefix.trim_end_matches('/');
        if !prefix.is_empty() {
            return ProjectPathMapping::ProjectRelative(prefix.to_string());
        }
    }
    if let Some(prefix) = module_rel.strip_suffix(entry) {
        let prefix = prefix.trim_end_matches('/');
        if !prefix.is_empty() {
            return ProjectPathMapping::RootRelative(prefix.to_string());
        }
    }
    // Unrecognised shape: keep the reported path rather than inventing a
    // prefix. A true mismatch is reported by the existing source checks.
    ProjectPathMapping::Direct
}

fn mapping_scope_key(mapping: &ProjectPathMapping) -> String {
    match mapping {
        ProjectPathMapping::ProjectRelative(prefix) => prefix.clone(),
        ProjectPathMapping::Direct | ProjectPathMapping::RootRelative(_) => String::new(),
    }
}

/// Namespace every identity that belongs to one project root.
///
/// The core CLI uses `root:default` for projects without a manifest. Two such
/// projects in one knowledge root therefore report the same module, function
/// and callable identities. The scope suffix is derived from the project-root
/// path relative to the knowledge root, so identities stay deterministic and
/// two independent projects cannot bind to each other's functions.
fn namespace_artifact(artifact: &mut Artifact, scope: &str) {
    if scope.is_empty() {
        return;
    }
    let old_root = artifact.project.root_id.clone();
    if old_root.is_empty() {
        return;
    }
    // Module/function identities use the module-id prefix, which is
    // `root:default` for projects without a manifest even when `root_id` is a
    // content snapshot digest. Namespace the identity prefix, not the digest.
    let old_id_root = artifact
        .project
        .entry_module_id
        .split_once("::")
        .map(|(prefix, _)| prefix.to_string())
        .unwrap_or_else(|| old_root.clone());
    let new_id_root = format!("{old_id_root}#scope={scope}");
    let rewrite = |value: &mut String| {
        if let Some(rest) = value.strip_prefix(&old_id_root) {
            *value = format!("{new_id_root}{rest}");
        }
    };
    artifact.project.root_id = format!("{old_root}#scope={scope}");
    rewrite(&mut artifact.project.entry_module_id);
    for module in &mut artifact.modules {
        rewrite(&mut module.id);
        rewrite(&mut module.package_instance_id);
        for unit in &mut module.units {
            rewrite(&mut unit.id);
            if let Some(parent) = &mut unit.parent_id {
                rewrite(parent);
            }
            if let Some(function) = &mut unit.function {
                rewrite(function);
            }
        }
        for function in &mut module.functions {
            rewrite(&mut function.id);
            rewrite(&mut function.unit_id);
        }
        for anchor in &mut module.anchors {
            rewrite(&mut anchor.unit_id);
        }
        for import in &mut module.imports {
            if let Some(resolved) = &mut import.resolved {
                rewrite(resolved);
            }
        }
        for reference in &mut module.references {
            rewrite(&mut reference.source_unit);
            if let Some(target) = &mut reference.target_module {
                rewrite(target);
            }
            if let Some(target) = &mut reference.target_unit {
                rewrite(target);
            }
            if let Some(target) = &mut reference.candidate_package_instance_id {
                rewrite(target);
            }
            for candidate in &mut reference.candidates {
                rewrite(candidate);
            }
        }
        for call in &mut module.calls {
            rewrite(&mut call.function);
            if let Some(target) = &mut call.target {
                rewrite(target);
            }
            if let Some(owner) = &mut call.target_owner {
                rewrite(&mut owner.package);
            }
        }
        for resource in &mut module.resources {
            rewrite(&mut resource.id);
            rewrite(&mut resource.module_id);
            rewrite(&mut resource.unit_id);
        }
    }
}

/// Map one project-relative module path onto the knowledge root.
fn module_path_under_root(module_path: &str, mapping: &ProjectPathMapping) -> Option<String> {
    match mapping {
        ProjectPathMapping::Direct => Some(module_path.to_string()),
        ProjectPathMapping::ProjectRelative(prefix) => Some(format!("{prefix}/{module_path}")),
        ProjectPathMapping::RootRelative(prefix) => module_path
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('/'))
            .map(str::to_string),
    }
}

fn module_to_facts(
    artifact: &Artifact,
    module: &Module,
    context: &ProjectContext,
    rel_path: &str,
    mapping: &ProjectPathMapping,
) -> Result<DocumentFacts, DiagnosticSet> {
    let path = rel_path.to_string();
    let mut problems = DiagnosticSet::new();
    let unit_index: HashMap<&str, usize> = module
        .units
        .iter()
        .enumerate()
        .map(|(index, unit)| (unit.id.as_str(), index))
        .collect();

    // Units and deterministic occurrence indices for duplicate paths.
    let mut occurrences: HashMap<Vec<String>, u32> = HashMap::new();
    let mut units: Vec<UnitFact> = Vec::with_capacity(module.units.len());
    for unit in &module.units {
        let occurrence = {
            let counter = occurrences.entry(unit.path.clone()).or_insert(0);
            let value = *counter;
            *counter += 1;
            value
        };
        units.push(UnitFact {
            path: unit.path.clone(),
            kind: match unit.kind {
                UnitKindA::Root => UnitKind::Root,
                UnitKindA::Namespace => UnitKind::Namespace,
                UnitKindA::Function => UnitKind::Function,
                UnitKindA::Knowledge => UnitKind::Knowledge,
                UnitKindA::Section => UnitKind::Section,
            },
            name: unit.name.clone(),
            level: unit.level,
            span: unit.span,
            heading_span: unit.heading_span,
            parent: unit
                .parent_id
                .as_ref()
                .and_then(|parent| unit_index.get(parent.as_str()).copied()),
            function_id: unit.function.clone(),
            unit_id: Some(unit.id.clone()),
            mode: match unit.mode {
                Mode::Exec => "exec".to_string(),
                Mode::Knowledge => "knowledge".to_string(),
            },
            occurrence,
        });
    }

    let anchors: Vec<AnchorFact> = module
        .anchors
        .iter()
        .filter_map(|anchor| {
            unit_index
                .get(anchor.unit_id.as_str())
                .map(|unit| AnchorFact {
                    anchor: anchor.anchor.clone(),
                    unit: *unit,
                })
        })
        .collect();

    let mut functions = Vec::with_capacity(module.functions.len());
    for function in &module.functions {
        let Some(unit) = unit_index.get(function.unit_id.as_str()).copied() else {
            problems.push(
                Diagnostic::error(code::ANALYSIS_INVALID, "function unit is unknown")
                    .with_path(&path),
            );
            continue;
        };
        functions.push(FunctionFact {
            function_id: function.id.clone(),
            unit,
            local_name: function.local_name.clone(),
            namespace: function.namespace.clone(),
            span: function.span,
            heading_span: function.heading_span,
            signature: serde_json::to_value(&function.signature).unwrap_or(serde_json::Value::Null),
            effects: function.effects.clone(),
            body: serde_json::Value::Array(function.body.clone()),
        });
    }

    let imports: Vec<ImportFact> = module
        .imports
        .iter()
        .map(|import| ImportFact {
            alias: import.alias.clone(),
            target: import.target.clone(),
            span: import.span,
            unit: markdown::innermost_unit(&units, import.span),
            resolved: import.resolved.clone(),
        })
        .collect();

    let references: Vec<ReferenceFact> = module
        .references
        .iter()
        .map(|reference| ReferenceFact {
            url: reference.url.clone(),
            span: reference.span,
            unit: unit_index
                .get(reference.source_unit.as_str())
                .copied()
                .unwrap_or_else(|| markdown::innermost_unit(&units, reference.span)),
            is_image: false,
            title: None,
            analysis: Some(AnalysisReferenceFact {
                state: edge_state_from_analysis(match reference.state {
                    RefState::Resolved => "resolved",
                    RefState::NotLoaded => "not_loaded",
                    RefState::Missing => "missing",
                    RefState::Ambiguous => "ambiguous",
                    RefState::External => "external",
                    RefState::OutsideScope => "outside_scope",
                    RefState::Invalid => "invalid",
                })
                .unwrap_or(EdgeState::Invalid),
                target_kind: reference.target_kind.map(|kind| match kind {
                    TargetKind::Module => "module".to_string(),
                    TargetKind::File => "file".to_string(),
                }),
                target_module: reference.target_module.clone(),
                target_unit: reference.target_unit.clone(),
                candidate_package_instance_id: reference.candidate_package_instance_id.clone(),
                candidate_path: reference
                    .candidate_path
                    .as_deref()
                    .and_then(|candidate| module_path_under_root(candidate, mapping)),
                fragment: reference.fragment.clone(),
                candidates: reference.candidates.clone(),
            }),
        })
        .collect();

    let calls: Vec<CallFact> = module
        .calls
        .iter()
        .map(|call| CallFact {
            function_id: call.function.clone(),
            span: call.span,
            callee: call.callee.clone(),
            state: match call.state {
                CallState::Function => "function",
                CallState::Builtin => "builtin",
                CallState::Plugin => "plugin",
                CallState::Unresolved => "unresolved",
            }
            .to_string(),
            target: call.target.clone(),
            target_kind: call.target_kind.map(|kind| {
                match kind {
                    CallTargetKind::Function => "function",
                    CallTargetKind::Builtin => "builtin",
                    CallTargetKind::Plugin => "plugin",
                }
                .to_string()
            }),
            target_owner: call
                .target_owner
                .as_ref()
                .map(|owner| serde_json::to_value(owner).unwrap_or(serde_json::Value::Null)),
            reason: call.reason.map(|reason| {
                match reason {
                    CallReason::Dynamic => "dynamic",
                    CallReason::Unbound => "unbound",
                }
                .to_string()
            }),
        })
        .collect();

    let resources: Vec<ResourceFact> = module
        .resources
        .iter()
        .map(|resource| ResourceFact {
            id: resource.id.clone(),
            kind: match resource.kind {
                ResourceKind::Formula => "formula",
                ResourceKind::Code => "code",
            }
            .to_string(),
            span: resource.span,
            content_digest: resource.content_digest.clone(),
            language: resource.language.clone(),
            display: resource.display,
            unit: unit_index
                .get(resource.unit_id.as_str())
                .copied()
                .unwrap_or_else(|| markdown::innermost_unit(&units, resource.span)),
        })
        .collect();

    let mut diagnostics = DiagnosticSet::new();
    let blocks = markdown::searchable_blocks(&module.document, &units);
    let front_matter = markdown::front_matter_fact(&module.document, &mut diagnostics, &path);
    let okf = super::okf::analyze(&path, front_matter.as_ref(), &mut diagnostics);
    let document_title = document_title(&units, &path);

    let stdlib_digest = artifact
        .project
        .stdlib
        .as_ref()
        .map(|stdlib| stdlib.digest.clone());
    let analysis = AnalysisFacts {
        module_id: module.id.clone(),
        package_instance_id: module.package_instance_id.clone(),
        context_id: context.context_id.clone(),
        entry_module_id: context.entry_module_id.clone(),
        root_id: context.root_id.clone(),
        identity_kind: context.identity_kind.clone(),
        manifest_digest: context.manifest_digest.clone(),
        lock_digest: context.lock_digest.clone(),
        stdlib_digest,
        producer_version: context.producer_version.clone(),
        analysis_digest: context.analysis_digest.clone(),
        extensions: context.extensions.clone(),
    };

    let mut all = problems;
    all.merge(diagnostics);
    Ok(DocumentFacts {
        rel_path: path.clone(),
        format: super::DocumentFormat::Marqdo,
        source_digest: sha256_prefixed(module.source.as_bytes()),
        document_title,
        ast: module.document.clone(),
        units,
        anchors,
        functions,
        imports,
        references,
        calls,
        resources,
        blocks,
        front_matter,
        okf,
        analysis: Some(analysis),
        diagnostics: all,
    })
}

fn document_title(units: &[UnitFact], rel_path: &str) -> String {
    if let Some(h1) = units
        .iter()
        .find(|unit| unit.kind == UnitKind::Namespace && !unit.name.is_empty())
    {
        return h1.name.clone();
    }
    let file = rel_path.rsplit('/').next().unwrap_or(rel_path);
    for suffix in [".mq.md", ".md"] {
        if let Some(stem) = file.strip_suffix(suffix) {
            return stem.to_string();
        }
    }
    file.to_string()
}

/// Entry candidates for a snapshot: every discovered `.mq.md`, sorted.
pub fn entry_candidates(files: &[super::SourceFile]) -> Vec<String> {
    let mut entries: Vec<String> = files
        .iter()
        .filter(|file| file.format == super::DocumentFormat::Marqdo)
        .map(|file| file.rel_path.clone())
        .collect();
    entries.sort();
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../tests/fixtures/analysis/mechanics.json");
    const LAZY_FIXTURE: &str = include_str!("../../tests/fixtures/analysis/lazy-log.json");
    const RETIRED_FIXTURE: &str =
        include_str!("../../tests/fixtures/analysis/retired/mechanics.json");

    fn valid() -> Artifact {
        parse_and_validate(FIXTURE.as_bytes()).expect("committed Analysis fixture must validate")
    }

    fn tampered(mut mutate: impl FnMut(&mut serde_json::Value)) -> serde_json::Value {
        let mut value: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        mutate(&mut value);
        value
    }

    fn expect_invalid(value: serde_json::Value) -> DiagnosticSet {
        let bytes = serde_json::to_vec(&value).unwrap();
        parse_and_validate(&bytes).expect_err("tampered artifact must be rejected")
    }

    #[test]
    fn committed_fixture_parses_and_validates() {
        let artifact = valid();
        assert_eq!(artifact.schema, ANALYSIS_SCHEMA);
        assert_eq!(artifact.modules.len(), 1);
        assert!(artifact.modules[0]
            .functions
            .iter()
            .any(|function| function.local_name == "计算力"));
        assert!(artifact.modules[0]
            .references
            .iter()
            .any(|reference| reference.state == RefState::Resolved));
    }

    #[test]
    fn project_identity_must_match_its_kind_and_entry_module() {
        for (root_id, reason) in [
            ("root:@0.1.0", "requires"),
            ("root:different@0.1.0", "entry module"),
            (
                "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "requires",
            ),
        ] {
            let problems = expect_invalid(tampered(|value| {
                value["project"]["root_id"] = serde_json::json!(root_id);
            }));
            let diagnostic = problems
                .iter()
                .find(|diagnostic| diagnostic.message.contains("project.root_id"))
                .unwrap();
            assert_eq!(diagnostic.code, code::ANALYSIS_INVALID);
            assert!(diagnostic.message.contains(reason));
            assert!(diagnostic.hints[0].contains("regenerate Analysis with the current Marqdo CLI"));
        }
    }

    #[test]
    fn parameter_span_diagnostic_reports_the_actual_range_failure() {
        let artifact = valid();
        let source = &artifact.modules[0].source;
        let (multibyte, _) = source
            .char_indices()
            .find(|(_, ch)| !ch.is_ascii())
            .unwrap();
        for (start, end, reason) in [
            (multibyte + 1, multibyte + 1, "splits a UTF-8 character"),
            (source.len(), source.len() + 1, "is outside the"),
            (source.len(), 0, "has its end before its start"),
        ] {
            let problems = expect_invalid(tampered(|value| {
                value["modules"][0]["functions"][0]["signature"]["params"][0]["span"] =
                    serde_json::json!({"start": start, "end": end});
            }));
            let diagnostic = problems
                .iter()
                .find(|diagnostic| diagnostic.message.starts_with("parameter span"))
                .unwrap();
            assert_eq!(diagnostic.code, code::ANALYSIS_INVALID);
            assert_eq!(diagnostic.path.as_deref(), Some("physics/mechanics.mq.md"));
            assert!(diagnostic.message.contains(reason));
            assert!(diagnostic.hints[0].contains("regenerate Analysis with the current Marqdo CLI"));
        }
    }

    #[test]
    fn nested_root_project_paths_are_mapped_onto_the_selected_root() {
        let mut value: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let module_id = "root:demo@0.1.0::history/physics/mechanics.mq.md";
        value["modules"][0]["relative_path"] = serde_json::json!("history/physics/mechanics.mq.md");
        value["modules"][0]["id"] = serde_json::json!(module_id);
        value["project"]["entry_module_id"] = serde_json::json!(module_id);
        let artifact: Artifact = serde_json::from_value(value).unwrap();

        // Root == project root: the reported path is already root-relative.
        let direct = project_path_mapping(&artifact, "history/physics/mechanics.mq.md");
        assert_eq!(direct, ProjectPathMapping::Direct);
        assert_eq!(
            module_path_under_root("history/physics/mechanics.mq.md", &direct).as_deref(),
            Some("history/physics/mechanics.mq.md")
        );
        // Root == explicitly selected `history/` subdirectory of the project.
        let mapping = project_path_mapping(&artifact, "physics/mechanics.mq.md");
        assert_eq!(
            mapping,
            ProjectPathMapping::RootRelative("history".to_string())
        );
        assert_eq!(
            module_path_under_root("history/physics/mechanics.mq.md", &mapping).as_deref(),
            Some("physics/mechanics.mq.md")
        );
        // A project module outside the selected root is never re-bound.
        assert_eq!(module_path_under_root("normal/other.mq.md", &mapping), None);
    }

    #[test]
    fn independent_package_subdirectory_is_mapped_onto_the_selected_root() {
        let mut value: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let module_id = "root:default::index.mq.md";
        value["modules"][0]["relative_path"] = serde_json::json!("index.mq.md");
        value["modules"][0]["id"] = serde_json::json!(module_id);
        value["project"]["entry_module_id"] = serde_json::json!(module_id);
        let artifact: Artifact = serde_json::from_value(value).unwrap();

        // An independent package root inside the selected root is mapped onto
        // `a/index.mq.md` and namespaced so its `root:default` identity cannot
        // collide with another package.
        let mapping = project_path_mapping(&artifact, "a/index.mq.md");
        assert_eq!(
            mapping,
            ProjectPathMapping::ProjectRelative("a".to_string())
        );
        assert_eq!(
            module_path_under_root("index.mq.md", &mapping).as_deref(),
            Some("a/index.mq.md")
        );
    }

    #[test]
    fn namespace_artifact_rewrites_every_project_identity() {
        let mut artifact = valid();
        let old_root = artifact.project.root_id.clone();
        namespace_artifact(&mut artifact, "pkg/a");
        let new_root = format!("{old_root}#scope=pkg/a");
        assert_eq!(artifact.project.root_id, new_root);
        assert!(artifact.project.entry_module_id.starts_with(&new_root));
        for module in &artifact.modules {
            assert!(module.id.starts_with(&new_root));
            assert!(module.package_instance_id.starts_with(&new_root));
            for unit in &module.units {
                assert!(unit.id.starts_with(&new_root));
            }
            for function in &module.functions {
                assert!(function.id.starts_with(&new_root));
                assert!(function.unit_id.starts_with(&new_root));
            }
            for resource in &module.resources {
                assert!(resource.id.starts_with(&new_root));
                assert!(resource.module_id.starts_with(&new_root));
                assert!(resource.unit_id.starts_with(&new_root));
            }
        }
    }

    #[test]
    fn committed_lazy_log_fixture_has_no_function_identity() {
        // A history/experience record uses adjacent top-level `# @knowledge`
        // and `# @exec` sections with lazy prose. The real Analysis artifact
        // proves the `@exec` heading is only a reading location, never a
        // callable; the external Markdown link stays an inert state.
        let artifact = parse_and_validate(LAZY_FIXTURE.as_bytes())
            .expect("committed lazy-log fixture must validate");
        assert_eq!(artifact.modules.len(), 1);
        let context = ProjectContext::from_artifact(&artifact, "sha256:test");
        let facts = module_to_facts(
            &artifact,
            &artifact.modules[0],
            &context,
            &artifact.modules[0].relative_path,
            &ProjectPathMapping::Direct,
        )
        .unwrap();
        assert!(
            facts.functions.is_empty(),
            "lazy @exec prose must not become a function identity"
        );
        assert!(facts
            .units
            .iter()
            .all(|unit| unit.kind != UnitKind::Function));
        assert!(
            facts
                .units
                .iter()
                .any(|unit| unit.kind == UnitKind::Namespace && unit.mode == "exec"),
            "the lazy @exec heading stays an addressable reading location"
        );
        assert!(facts.references.iter().any(|reference| reference
            .analysis
            .as_ref()
            .is_some_and(|analysis| analysis.state == EdgeState::External)));
    }

    #[test]
    fn conversion_preserves_upstream_states_and_is_one_node_per_function_unit() {
        let artifact = valid();
        let context = ProjectContext::from_artifact(&artifact, "sha256:test");
        let facts = module_to_facts(
            &artifact,
            &artifact.modules[0],
            &context,
            &artifact.modules[0].relative_path,
            &ProjectPathMapping::Direct,
        )
        .unwrap();
        assert_eq!(facts.units.len(), 4);
        let function_unit = facts
            .units
            .iter()
            .position(|unit| unit.kind == UnitKind::Function)
            .unwrap();
        assert_eq!(facts.functions.len(), 1);
        assert_eq!(facts.functions[0].unit, function_unit);
        assert!(facts.units[function_unit].function_id.is_some());
        assert!(facts
            .references
            .iter()
            .all(|reference| reference.analysis.is_some()));
    }

    #[test]
    fn retired_committed_artifact_is_rejected() {
        let problems = parse_and_validate(RETIRED_FIXTURE.as_bytes()).unwrap_err();
        let diagnostic = problems
            .iter()
            .find(|diagnostic| diagnostic.code == code::ANALYSIS_UNSUPPORTED)
            .expect("retired committed fixture is unsupported");
        assert!(diagnostic.message.contains("schema_version"));
    }

    #[test]
    fn retired_schema_version_member_is_rejected() {
        let problems = expect_invalid(tampered(|value| {
            value["schema_version"] = serde_json::json!(3);
        }));
        let diagnostic = problems
            .iter()
            .find(|diagnostic| diagnostic.code == code::ANALYSIS_UNSUPPORTED)
            .expect("retired version member is unsupported");
        assert!(diagnostic.message.contains("schema_version"));
        assert!(diagnostic
            .hints
            .iter()
            .any(|hint| hint.contains("regenerate")));
    }

    #[test]
    fn duplicate_keys_and_extensions_fail_closed() {
        let duplicate = FIXTURE.replacen(
            "\"schema\": \"marqdo.analysis\",",
            "\"schema\": \"marqdo.analysis\", \"schema\": \"marqdo.analysis\",",
            1,
        );
        let problems = parse_and_validate(duplicate.as_bytes()).unwrap_err();
        assert!(problems
            .iter()
            .any(|diagnostic| diagnostic.message.contains("重复键")));

        let mut optional = tampered(|value| {
            value["extensions"] = serde_json::json!({
                "com.example.metrics": {"critical": false, "data": {"n": 1}}
            });
        });
        parse_and_validate(&serde_json::to_vec(&optional).unwrap())
            .expect("unknown non-critical extension is optional");

        optional["extensions"]["com.example.metrics"]["critical"] = serde_json::json!(true);
        let problems = parse_and_validate(&serde_json::to_vec(&optional).unwrap()).unwrap_err();
        assert!(problems
            .iter()
            .any(|diagnostic| diagnostic.message.contains("com.example.metrics")));
    }

    #[test]
    fn source_digest_mismatch_is_rejected() {
        let problems = expect_invalid(tampered(|value| {
            value["modules"][0]["source_digest"] = serde_json::json!("0".repeat(64));
        }));
        assert!(problems
            .iter()
            .any(|diagnostic| diagnostic.message.contains("source_digest does not match")));
    }

    #[test]
    fn span_outside_source_is_rejected() {
        let problems = expect_invalid(tampered(|value| {
            value["modules"][0]["units"][1]["span"]["end"] = serde_json::json!(999_999);
        }));
        assert!(problems
            .iter()
            .any(|diagnostic| diagnostic.message.contains("outside the source")));
    }

    #[test]
    fn missing_required_field_is_rejected() {
        let problems = expect_invalid(tampered(|value| {
            value["modules"][0]
                .as_object_mut()
                .unwrap()
                .remove("anchors");
        }));
        assert!(problems
            .iter()
            .any(|diagnostic| diagnostic.code == code::ANALYSIS_INVALID));
    }

    #[test]
    fn unknown_field_is_rejected() {
        let problems = expect_invalid(tampered(|value| {
            value["modules"][0]["surprise"] = serde_json::json!(true);
        }));
        assert!(problems
            .iter()
            .any(|diagnostic| diagnostic.code == code::ANALYSIS_INVALID));
    }

    #[test]
    fn error_diagnostics_are_rejected() {
        let problems = expect_invalid(tampered(|value| {
            value["diagnostics"] = serde_json::json!([{
                "module": "root:demo@0.1.0::physics/mechanics.mq.md",
                "relative_path": "physics/mechanics.mq.md",
                "span": {"start": 0, "end": 1},
                "line": 1,
                "column": 1,
                "severity": "error",
                "code": "sem.bad",
                "message": "bad",
                "hints": []
            }]);
        }));
        assert!(problems.iter().any(|diagnostic| diagnostic
            .message
            .contains("must not contain error diagnostics")));
    }

    #[test]
    fn resolved_reference_without_target_is_rejected() {
        let problems = expect_invalid(tampered(|value| {
            value["modules"][0]["references"][0]["target_unit"] = serde_json::json!(null);
        }));
        assert!(problems
            .iter()
            .any(|diagnostic| diagnostic.message.contains("target_unit")));
    }

    #[test]
    fn duplicate_module_identity_is_rejected() {
        let problems = expect_invalid(tampered(|value| {
            let module = value["modules"][0].clone();
            value["modules"] = serde_json::json!([module.clone(), module]);
        }));
        assert!(problems
            .iter()
            .any(|diagnostic| diagnostic.message.contains("duplicate module id")));
    }

    #[test]
    fn expression_validation_rejects_unknown_kinds_and_bad_spans() {
        let source = b"x";
        let bad_kind = serde_json::json!({
            "kind": "magic", "span": {"start": 0, "end": 1}
        });
        assert!(validate_expression(&bad_kind, source, 0).is_err());
        let bad_span = serde_json::json!({
            "kind": "variable", "name": "x", "span": {"start": 1, "end": 9}
        });
        assert!(validate_expression(&bad_span, source, 0).is_err());
        let good = serde_json::json!({
            "kind": "binary", "op": "add",
            "left": {"kind": "literal", "type": "int", "value": "1", "span": {"start": 0, "end": 1}},
            "right": {"kind": "variable", "name": "x", "span": {"start": 0, "end": 1}},
            "span": {"start": 0, "end": 1}
        });
        assert!(validate_expression(&good, source, 0).is_ok());
    }

    #[test]
    fn none_literal_matches_the_public_schema() {
        let source = b"";
        let ok = serde_json::json!({
            "kind": "literal", "type": "none", "span": {"start": 0, "end": 0}
        });
        assert!(validate_expression(&ok, source, 0).is_ok());
        // The schema's `none` branch forbids carrying a value.
        let bad = serde_json::json!({
            "kind": "literal", "type": "none", "value": null,
            "span": {"start": 0, "end": 0}
        });
        assert!(validate_expression(&bad, source, 0).is_err());
    }

    #[test]
    fn entry_candidates_are_sorted_and_marqdo_only() {
        use crate::document::{DocumentFormat, SourceFile};
        let files = vec![
            SourceFile {
                rel_path: "b.mq.md".into(),
                abs_path: "b".into(),
                format: DocumentFormat::Marqdo,
                text: String::new(),
                digest: "sha256:x".into(),
            },
            SourceFile {
                rel_path: "a.md".into(),
                abs_path: "a".into(),
                format: DocumentFormat::PlainMarkdown,
                text: String::new(),
                digest: "sha256:y".into(),
            },
            SourceFile {
                rel_path: "a.mq.md".into(),
                abs_path: "c".into(),
                format: DocumentFormat::Marqdo,
                text: String::new(),
                digest: "sha256:z".into(),
            },
        ];
        assert_eq!(entry_candidates(&files), vec!["a.mq.md", "b.mq.md"]);
    }

    #[test]
    fn unicode_manifest_identity_is_accepted_verbatim() {
        // The CLI emits `root:<project.name>@<project.version>` without
        // transliterating or rejecting non-ASCII names. Renaming every
        // identity in a real artifact must still validate.
        let renamed = FIXTURE.replace("root:demo@0.1.0", "root:读数统计@0.1.0");
        let artifact =
            parse_and_validate(renamed.as_bytes()).expect("Unicode manifest identity is valid");
        assert_eq!(artifact.project.root_id, "root:读数统计@0.1.0");
        assert_eq!(
            artifact.project.entry_module_id,
            "root:读数统计@0.1.0::physics/mechanics.mq.md"
        );
        assert!(artifact.modules[0].id.starts_with("root:读数统计@0.1.0::"));
    }

    #[test]
    fn manifest_identity_shape_does_not_assume_ascii_or_semver() {
        for accepted in [
            "root:读数统计@0.1.0",
            "root:读数统计@下一版",
            "root:读@数@1.0",
            "root:@读数@1.0",
            "root:读数统计@v1-预览",
        ] {
            assert!(
                valid_manifest_root_id(accepted),
                "CLI-compatible manifest identity {accepted:?} must be accepted"
            );
        }
        for rejected in [
            "",
            "root:",
            "root:读数统计",
            "root:@",
            "root:读数统计@ ",
            "root: @0.1.0",
            &format!("sha256:{}", "a".repeat(64)),
        ] {
            assert!(
                !valid_manifest_root_id(rejected),
                "identity {rejected:?} must be rejected for `identity_kind: manifest`"
            );
        }
    }
}
