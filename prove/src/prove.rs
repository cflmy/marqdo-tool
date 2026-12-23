//! Single orchestration of `check` and `replay` (docs/DEVELOPMENT.md §9–§10).
//!
//! This is the only place that orders the workflow: Analysis snapshot, proof
//! unit extraction, link closure and topological order, formula/model
//! preparation, cache lookup and independent replay, bounded search, refutation
//! attempt, proof bundle publication and report assembly.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use num_bigint::BigInt;
use serde::Serialize;

use crate::analysis::{AnalysisBackend, Snapshot};
use crate::certificate::{
    Bundle, BundleManifest, CacheIdentity, CacheStore, DeclaredDependency, ModelBinding,
    ProofPayload, SourceBinding, TargetIdentity, ToolIdentity, ALLOWED_AXIOMS, PAYLOAD_FILE,
};
use crate::document::{self, Extraction, ProofUnit};
use crate::formula::{self, FormulaError, FormulaErrorKind, Goal};
use crate::lean::{Attempt, Evidence, LeanBackend, ModelSource, ProofAttempt};
use crate::linker::{Closure, DependencyTarget, Linker, LoadedUnit};
use crate::model::{self, ModelDef};
use crate::{
    codes, sha256_hex, Diagnostic, Freshness, Outcome, Result, RunStatus, Scope, Severity, Span,
};

pub const RESULT_SCHEMA: &str = "marqdo.prove.result";
pub const RESULT_SCHEMA_VERSION: u64 = 1;

#[derive(Clone, Debug)]
pub struct CheckOptions {
    pub entry: PathBuf,
    pub unit: Option<String>,
    pub root: Option<PathBuf>,
    pub out: Option<PathBuf>,
    pub json: bool,
}

#[derive(Clone, Debug)]
pub struct ReplayOptions {
    pub entry: PathBuf,
    pub bundle: PathBuf,
    pub root: Option<PathBuf>,
    pub json: bool,
}

#[derive(Clone, Debug)]
pub enum Invocation {
    Check(CheckOptions),
    Replay(ReplayOptions),
}

// ---------------------------------------------------------------------------
// Report types (the JSON projection of the same internal result object)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct DiagnosticReport {
    pub code: String,
    pub severity: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl From<&Diagnostic> for DiagnosticReport {
    fn from(diagnostic: &Diagnostic) -> Self {
        Self {
            code: diagnostic.code.to_string(),
            severity: diagnostic.severity.as_str().to_string(),
            message: diagnostic.message.clone(),
            span: diagnostic.span,
            hint: diagnostic.hint.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct StatementReport {
    pub literal: String,
    pub normalized: String,
    pub lean: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct SourceReport {
    pub module_id: String,
    pub locator: String,
    pub unit_id: String,
    pub section_span: Span,
    pub goal_span: Span,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal_payload_span: Option<Span>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DependencyReport {
    pub kind: String,
    pub link_text: String,
    pub locator: String,
    pub unit_id: String,
    pub binding: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct CertificateReport {
    pub cache_key: String,
    pub directory: String,
    pub payload_sha256: String,
    pub outcome: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct TargetReport {
    pub unit_id: String,
    pub locator: String,
    pub title: String,
    pub outcome: String,
    pub scope: String,
    pub freshness: String,
    pub statement: StatementReport,
    pub source: SourceReport,
    pub premises: Vec<String>,
    pub declared_dependencies: Vec<DependencyReport>,
    pub used_dependencies: Vec<String>,
    pub transitive_dependencies: Vec<String>,
    pub axioms: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<CertificateReport>,
    pub diagnostics: Vec<DiagnosticReport>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub schema: String,
    pub schema_version: u64,
    pub command: String,
    pub entry: String,
    pub root: String,
    pub status: String,
    pub targets: Vec<TargetReport>,
    pub diagnostics: Vec<DiagnosticReport>,
}

impl Report {
    pub fn status(&self) -> RunStatus {
        match self.status.as_str() {
            "failure" => RunStatus::Failure,
            "unverified" => RunStatus::Unverified,
            _ => {
                if self
                    .targets
                    .iter()
                    .all(|target| target.outcome == "verified")
                {
                    RunStatus::Success
                } else {
                    RunStatus::Unverified
                }
            }
        }
    }

    pub fn render_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("entry: {}\n", self.entry));
        out.push_str(&format!("root: {}\n", self.root));
        if self.targets.is_empty() {
            out.push_str("no targets: no selected Knowledge H2 with a `证明依赖` heading\n");
        }
        for target in &self.targets {
            out.push_str(&format!(
                "\n{}  {}  ({}, {})\n",
                target.outcome, target.title, target.scope, target.freshness
            ));
            out.push_str(&format!(
                "  source: {} ({})\n",
                target.source.locator, target.source.unit_id
            ));
            out.push_str(&format!("  statement: {}\n", target.statement.normalized));
            if !target.premises.is_empty() {
                out.push_str(&format!(
                    "  premises: {} (non-emptiness not proven)\n",
                    target.premises.join("; ")
                ));
            }
            if target.declared_dependencies.is_empty() {
                out.push_str("  declared dependencies: none\n");
            } else {
                out.push_str("  declared dependencies:\n");
                for dependency in &target.declared_dependencies {
                    out.push_str(&format!(
                        "    - {} {} ({})\n",
                        dependency.kind, dependency.locator, dependency.link_text
                    ));
                }
            }
            if !target.used_dependencies.is_empty() {
                out.push_str(&format!(
                    "  used dependencies: {}\n",
                    target.used_dependencies.join(", ")
                ));
                let unused: Vec<&str> = target
                    .declared_dependencies
                    .iter()
                    .map(|dependency| dependency.locator.as_str())
                    .filter(|locator| !target.used_dependencies.iter().any(|used| used == locator))
                    .collect();
                if !unused.is_empty() {
                    out.push_str(&format!("  declared but not used: {}\n", unused.join(", ")));
                }
            }
            if !target.axioms.is_empty() {
                out.push_str(&format!("  axioms: {}\n", target.axioms.join(", ")));
            }
            if let Some(certificate) = &target.certificate {
                out.push_str(&format!(
                    "  certificate: {} ({})\n",
                    certificate.cache_key, certificate.directory
                ));
            }
            for diagnostic in &target.diagnostics {
                out.push_str(&format!(
                    "  {} [{}] {}\n",
                    diagnostic.severity, diagnostic.code, diagnostic.message
                ));
            }
        }
        let verified = self
            .targets
            .iter()
            .filter(|target| target.outcome == "verified")
            .count();
        out.push_str(&format!(
            "\nsummary: {} target(s), {} verified\n",
            self.targets.len(),
            verified
        ));
        for diagnostic in &self.diagnostics {
            out.push_str(&format!(
                "{} [{}] {}\n",
                diagnostic.severity, diagnostic.code, diagnostic.message
            ));
        }
        out
    }
}

fn failure_report(command: &str, entry: &Path, root: &Path, failure: &crate::Failure) -> Report {
    Report {
        schema: RESULT_SCHEMA.to_string(),
        schema_version: RESULT_SCHEMA_VERSION,
        command: command.to_string(),
        entry: entry.display().to_string(),
        root: root.display().to_string(),
        status: "failure".to_string(),
        targets: Vec::new(),
        diagnostics: vec![DiagnosticReport {
            code: failure.code.to_string(),
            severity: "error".to_string(),
            message: failure.message.clone(),
            span: None,
            hint: failure.hint.clone(),
        }],
    }
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

pub fn run(invocation: Invocation) -> Report {
    match invocation {
        Invocation::Check(options) => run_check(options),
        Invocation::Replay(options) => run_replay(options),
    }
}

fn marqdo_bin() -> Result<PathBuf> {
    let bin = std::env::var_os("MARQDO_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            // Tool installs always inject an absolute MARQDO_BIN; a developer build
            // may rely on PATH, which we resolve explicitly here.
            PathBuf::from("marqdo")
        });
    if bin.is_absolute() {
        return Ok(bin);
    }
    if let Some(path) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&path) {
            let candidate = directory.join(&bin);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(crate::Failure::new(
        codes::BACKEND_UNAVAILABLE,
        "cannot find the real `marqdo` CLI; set MARQDO_BIN to its absolute path",
    ))
}

struct Context {
    root: PathBuf,
    linker: Linker,
    cache: CacheStore,
    lean: Option<Arc<LeanBackend>>,
}

impl Context {
    fn lean(&mut self) -> Result<Arc<LeanBackend>> {
        if self.lean.is_none() {
            self.lean = Some(Arc::new(LeanBackend::discover()?));
        }
        Ok(self.lean.as_ref().expect("just initialized").clone())
    }
}

fn open_context(entry: &Path, explicit_root: Option<&Path>) -> Result<Context> {
    let bin = marqdo_bin()?;
    let root = AnalysisBackend::discover_root(entry, explicit_root)?;
    let cache = CacheStore::new(&root);
    std::fs::create_dir_all(cache.work_dir()).map_err(|error| {
        crate::Failure::new(
            codes::BACKEND_UNAVAILABLE,
            format!("cannot create private work directory: {error}"),
        )
    })?;
    let backend = AnalysisBackend::new(bin, cache.work_dir().join("analysis"))?;
    let linker = Linker::new(backend, root.clone())?;
    Ok(Context {
        root,
        linker,
        cache,
        lean: None,
    })
}

// ---------------------------------------------------------------------------
// check
// ---------------------------------------------------------------------------

fn run_check(options: CheckOptions) -> Report {
    let mut context = match open_context(&options.entry, options.root.as_deref()) {
        Ok(context) => context,
        Err(failure) => {
            return failure_report(
                "check",
                &options.entry,
                options.root.as_deref().unwrap_or(Path::new(".")),
                &failure,
            )
        }
    };
    let root = context.root.clone();
    match check_inner(&mut context, &options) {
        Ok(report) => report,
        Err(failure) => failure_report("check", &options.entry, &root, &failure),
    }
}

fn check_inner(context: &mut Context, options: &CheckOptions) -> Result<Report> {
    let entry = context.linker.load_document(&options.entry)?;
    let extraction = context.linker.extract_units(&entry);
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    // Selection.
    let mut selected: Vec<(String, ProofUnit)> = Vec::new();
    if let Some(fragment) = &options.unit {
        match document::resolve_selection(entry.entry(), fragment) {
            Ok(unit_id) => {
                let mut found = false;
                for candidate in &extraction {
                    match candidate {
                        Extraction::Unit(unit) if unit.unit_id == unit_id => {
                            selected.push((unit.unit_id.clone(), unit.clone()));
                            found = true;
                        }
                        Extraction::Invalid(diagnostic)
                            if (diagnostic.code == codes::DOCUMENT_DEPENDENCIES_SHAPE
                                || diagnostic.code == codes::DOCUMENT_GOAL_COUNT) =>
                        {
                            diagnostics.push(diagnostic.clone());
                        }
                        _ => {}
                    }
                }
                if !found {
                    diagnostics.push(Diagnostic::error(
                        codes::DOCUMENT_UNIT,
                        format!("`--unit {fragment}` did not select a proof target"),
                    ));
                    return Ok(empty_report(
                        context,
                        "check",
                        &entry,
                        RunStatus::Unverified,
                        diagnostics,
                    ));
                }
            }
            Err(diagnostic) => {
                diagnostics.push(diagnostic);
                return Ok(empty_report(
                    context,
                    "check",
                    &entry,
                    RunStatus::Unverified,
                    diagnostics,
                ));
            }
        }
    } else {
        for candidate in &extraction {
            match candidate {
                Extraction::Unit(unit) => selected.push((unit.unit_id.clone(), unit.clone())),
                Extraction::Invalid(diagnostic) => diagnostics.push(diagnostic.clone()),
            }
        }
    }
    if selected.is_empty() {
        if crate::skill::proof_check::has_exec_theorem_tables(entry.entry()) {
            diagnostics.push(
                Diagnostic::warning(
                    codes::REPORT_NO_TARGETS,
                    "no `@knowledge` H2 with `### 证明依赖` found, but this document has `@exec` theorem tables",
                )
                .with_hint(format!(
                    "run `marqdo prove skill {}` to verify `@exec` theorem tables with the zero-Mathlib proof library",
                    options.entry.display()
                )),
            );
        }
        return Ok(empty_report(
            context,
            "check",
            &entry,
            RunStatus::Success,
            diagnostics,
        ));
    }
    // Dependency closure.
    let selection: Vec<String> = selected
        .iter()
        .map(|(unit_id, _)| unit_id.clone())
        .collect();
    let closure = context.linker.resolve_closure(&entry, &selection)?;
    diagnostics.extend(closure.diagnostics.iter().cloned());

    // Prepare every closure unit (formula + program model validation).
    let nodes = prepare_closure(&closure, &mut diagnostics);
    // Process in dependency-first order.
    let mut outcomes: HashMap<usize, UnitResult> = HashMap::new();
    let indices: Vec<usize> = (0..nodes.len()).collect();
    for index in indices {
        let result = process_node(context, &nodes, &mut outcomes, index);
        outcomes.insert(index, result);
    }
    // Report selected entry units in document order.
    let mut targets = Vec::new();
    for (unit_id, _) in &selected {
        let Some(index) = nodes.iter().position(|node| {
            node.loaded.snapshot.canonical_path == entry.canonical_path
                && node.loaded.proof_unit.unit_id == *unit_id
        }) else {
            continue;
        };
        let Some(result) = outcomes.get(&index) else {
            continue;
        };
        targets.push(build_target_report(context, &nodes, &nodes[index], result));
    }
    // Export requested bundles.
    if let Some(out) = &options.out {
        export_bundles(context, &nodes, &outcomes, out, &targets)?;
    }
    let has_error_diagnostic = diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error);
    let status =
        if !has_error_diagnostic && targets.iter().all(|target| target.outcome == "verified") {
            RunStatus::Success
        } else {
            RunStatus::Unverified
        };
    let report = Report {
        schema: RESULT_SCHEMA.to_string(),
        schema_version: RESULT_SCHEMA_VERSION,
        command: "check".to_string(),
        entry: entry.canonical_path.display().to_string(),
        root: context.root.display().to_string(),
        status: match status {
            RunStatus::Success => "success",
            _ => "unverified",
        }
        .to_string(),
        targets,
        diagnostics: diagnostics.iter().map(DiagnosticReport::from).collect(),
    };
    Ok(report)
}

fn empty_report(
    context: &mut Context,
    command: &str,
    entry: &Arc<Snapshot>,
    status: RunStatus,
    diagnostics: Vec<Diagnostic>,
) -> Report {
    let status = if status == RunStatus::Success
        && diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    {
        RunStatus::Unverified
    } else {
        status
    };
    Report {
        schema: RESULT_SCHEMA.to_string(),
        schema_version: RESULT_SCHEMA_VERSION,
        command: command.to_string(),
        entry: entry.canonical_path.display().to_string(),
        root: context.root.display().to_string(),
        status: match status {
            RunStatus::Success => "success",
            RunStatus::Unverified => "unverified",
            RunStatus::Failure => "failure",
        }
        .to_string(),
        targets: Vec::new(),
        diagnostics: diagnostics.iter().map(DiagnosticReport::from).collect(),
    }
}

// ---------------------------------------------------------------------------
// closure preparation
// ---------------------------------------------------------------------------

struct PreparedModel {
    definition: ModelDef,
    link_text: String,
    source: ModelSource,
    unit_path: Vec<String>,
}

struct PreparedNode {
    loaded: LoadedUnit,
    goal: Option<Goal>,
    formula_error: Option<Diagnostic>,
    prepared_outcome: Outcome,
    models: Vec<PreparedModel>,
    alias_map: BTreeMap<String, String>,
    statement_source: String,
    theorem_key: String,
    scope: Scope,
    theorem_dependencies: Vec<usize>,
    model_documents: Vec<String>,
    prepared_error: Option<Diagnostic>,
}

struct UnitResult {
    outcome: Outcome,
    freshness: Freshness,
    scope: Scope,
    evidence: Option<Evidence>,
    manifest: Option<BundleManifest>,
    diagnostics: Vec<Diagnostic>,
    used: Vec<String>,
    transitive: Vec<String>,
    axioms: Vec<String>,
    certificate: Option<CertificateReport>,
}

fn prepare_closure(closure: &Closure, diagnostics: &mut Vec<Diagnostic>) -> Vec<PreparedNode> {
    let mut nodes: Vec<PreparedNode> = closure
        .units
        .iter()
        .map(|loaded| {
            let unit = &loaded.proof_unit;
            let theorem_key = theorem_key(
                &loaded.snapshot.relative_path,
                &unit.path,
                &unit.goal.digest,
            );
            PreparedNode {
                loaded: loaded.clone(),
                goal: None,
                formula_error: None,
                prepared_outcome: Outcome::Invalid,
                models: Vec::new(),
                alias_map: BTreeMap::new(),
                statement_source: String::new(),
                theorem_key,
                scope: Scope::Mathematical,
                theorem_dependencies: Vec::new(),
                model_documents: Vec::new(),
                prepared_error: None,
            }
        })
        .collect();
    let index_of: HashMap<(PathBuf, String), usize> = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            (
                (
                    node.loaded.snapshot.canonical_path.clone(),
                    node.loaded.proof_unit.unit_id.clone(),
                ),
                index,
            )
        })
        .collect();
    for node in nodes.iter_mut() {
        if let Some(diagnostic) = node.loaded.diagnostics.first() {
            node.prepared_error = Some(diagnostic.clone());
            continue;
        }
        let loaded = node.loaded.clone();
        let goal_span = loaded
            .proof_unit
            .goal
            .payload_span
            .unwrap_or(loaded.proof_unit.goal.block_span);
        match formula::parse(&loaded.proof_unit.goal.literal, goal_span) {
            Ok(goal) => node.goal = Some(goal),
            Err(error) => {
                let diagnostic = formula_diagnostic(&loaded, &error);
                diagnostics.push(diagnostic.clone());
                node.formula_error = Some(diagnostic.clone());
                node.prepared_error = Some(diagnostic);
                node.prepared_outcome = if error.kind == FormulaErrorKind::Unsupported {
                    Outcome::Unsupported
                } else {
                    Outcome::Invalid
                };
                continue;
            }
        }
        // Resolve theorem dependency indices and program model definitions.
        for dependency in &loaded.dependencies {
            match &dependency.target {
                DependencyTarget::Theorem {
                    snapshot, unit_id, ..
                } => {
                    let key = (snapshot.canonical_path.clone(), unit_id.clone());
                    match index_of.get(&key) {
                        Some(index) => node.theorem_dependencies.push(*index),
                        None => {
                            node.prepared_error = Some(
                                Diagnostic::error(
                                    codes::LINK_INVALID,
                                    format!(
                                        "dependency `{}` was not part of the resolved closure",
                                        dependency.link.url
                                    ),
                                )
                                .at(dependency.link.link_span),
                            );
                            break;
                        }
                    }
                }
                DependencyTarget::Model {
                    snapshot, function, ..
                } => {
                    let module = snapshot
                        .modules
                        .values()
                        .find(|module| module.function(&function.id).is_some());
                    let Some(module) = module else {
                        node.prepared_error = Some(
                            Diagnostic::error(
                                codes::LINK_CONTEXT_CONFLICT,
                                format!(
                                    "program model target `{}` is not in its module",
                                    dependency.link.url
                                ),
                            )
                            .at(dependency.link.link_span),
                        );
                        break;
                    };
                    match model::build_model(function, module) {
                        Ok(definition) => {
                            let module_name = model::lean_module_name(&definition);
                            let source = ModelSource {
                                module_name: module_name.clone(),
                                lean_name: definition.lean_name.clone(),
                                source: format!(
                                    "module\n\npublic import MarqdoProof.Basic\n\n{}\n",
                                    definition.lean_definition()
                                ),
                                key: definition.key.clone(),
                            };
                            if !node.alias_map.contains_key(&dependency.link.text) {
                                node.alias_map.insert(
                                    dependency.link.text.clone(),
                                    definition.lean_name.clone(),
                                );
                            }
                            let unit_path = snapshot
                                .modules
                                .values()
                                .find(|module| module.function(&function.id).is_some())
                                .and_then(|module| module.unit(&function.unit_id))
                                .map(|unit| unit.path.clone())
                                .unwrap_or_default();
                            node.models.push(PreparedModel {
                                definition,
                                link_text: dependency.link.text.clone(),
                                source,
                                unit_path,
                            });
                        }
                        Err(diagnostic) => {
                            node.prepared_error = Some(Diagnostic {
                                severity: Severity::Error,
                                code: diagnostic.code,
                                message: format!(
                                    "program model `{}` is unsupported: {}",
                                    dependency.link.url, diagnostic.message
                                ),
                                span: Some(dependency.link.link_span),
                                hint: diagnostic.hint,
                            });
                            break;
                        }
                    }
                    node.model_documents.push(snapshot.relative_path.clone());
                }
            }
        }
        if node.prepared_error.is_some() {
            continue;
        }
        // Math alias validation: every model link must be used exactly as the
        // formula's `\operatorname{...}` alias and every alias must be bound.
        if let Some(goal) = &node.goal {
            let used = goal.used_aliases();
            for alias in &used {
                if !node.alias_map.contains_key(alias) {
                    node.prepared_error = Some(Diagnostic::error(
                        codes::MODEL_UNBOUND_ALIAS,
                        format!(
                            "formula calls `\\operatorname{{{alias}}}(...)` but no dependency link is \
                             bound to a program model with that alias"
                        ),
                    )
                    .at(goal.span)
                    .with_hint(
                        "add `- [alias](doc.mq.md#exec-heading)` whose link text is exactly the \
                         ASCII function alias",
                    ));
                    break;
                }
            }
            if node.prepared_error.is_none() {
                for model in &node.models {
                    if !used.contains(&model.link_text) {
                        node.prepared_error = Some(
                            Diagnostic::error(
                                codes::MODEL_UNBOUND_ALIAS,
                                format!(
                                "program model link `{}` is declared but the formula never calls \
                                 `\\operatorname{{{}}}(...)`",
                                model.link_text, model.link_text
                            ),
                            )
                            .at(node.loaded.proof_unit.goal.block_span),
                        );
                        break;
                    }
                }
                let mut aliases = BTreeMap::new();
                for model in &node.models {
                    aliases.insert(model.link_text.clone(), model.definition.lean_name.clone());
                }
                match goal.lean_prop(&aliases) {
                    Ok(source) => {
                        node.statement_source = source;
                        node.scope = if node.models.is_empty() {
                            Scope::Mathematical
                        } else {
                            Scope::ProgramModel
                        };
                    }
                    Err(error) => {
                        node.prepared_error = Some(formula_diagnostic(&node.loaded, &error));
                    }
                }
            }
        }
    }
    nodes
}

fn formula_diagnostic(loaded: &LoadedUnit, error: &FormulaError) -> Diagnostic {
    let span = error.offset.and_then(|offset| {
        let goal = &loaded.proof_unit.goal;
        goal.payload_span.map(|payload| {
            let start = payload.start + offset;
            if start <= payload.end && start <= loaded.module.source.len() {
                Span::new(start, start.min(payload.end))
            } else {
                goal.block_span
            }
        })
    });
    let span = span.unwrap_or(loaded.proof_unit.goal.block_span);
    let severity = Severity::Error;
    let mut diagnostic = Diagnostic {
        severity,
        code: error.code(),
        message: error.message.clone(),
        span: Some(span),
        hint: error.hint.clone(),
    };
    if diagnostic.message.is_empty() {
        diagnostic.message = "invalid goal formula".to_string();
    }
    diagnostic
}

// ---------------------------------------------------------------------------
// node processing: cache, search, refutation
// ---------------------------------------------------------------------------

fn process_node(
    context: &mut Context,
    nodes: &[PreparedNode],
    outcomes: &mut HashMap<usize, UnitResult>,
    index: usize,
) -> UnitResult {
    let (theorem_key, scope) = {
        let node = &nodes[index];
        (node.theorem_key.clone(), node.scope)
    };
    if let Some(diagnostic) = nodes[index].prepared_error.clone() {
        let outcome = nodes[index].prepared_outcome;
        return simple_result(outcome, scope, vec![diagnostic]);
    }
    // Blocked dependencies: every declared theorem dependency must be verified.
    let mut blocked: Vec<Diagnostic> = Vec::new();
    for dependency in &nodes[index].loaded.dependencies {
        if let DependencyTarget::Theorem {
            snapshot, unit_id, ..
        } = &dependency.target
        {
            let found = nodes.iter().position(|node| {
                node.loaded.snapshot.canonical_path == snapshot.canonical_path
                    && node.loaded.proof_unit.unit_id == *unit_id
            });
            match found.and_then(|found| outcomes.get(&found)) {
                Some(result) if result.outcome == Outcome::Verified => {}
                Some(result) => blocked.push(
                    Diagnostic::error(
                        codes::LINK_MISSING,
                        format!(
                            "dependency `{}` has outcome `{}`; it cannot be used as an axiom",
                            dependency.link.url,
                            result.outcome.as_str()
                        ),
                    )
                    .at(dependency.link.link_span),
                ),
                None => blocked.push(
                    Diagnostic::error(
                        codes::LINK_MISSING,
                        format!(
                            "dependency `{}` was not verified in this run",
                            dependency.link.url
                        ),
                    )
                    .at(dependency.link.link_span),
                ),
            }
        }
    }
    if !blocked.is_empty() {
        let mut result = simple_result(Outcome::Blocked, scope, blocked);
        result.freshness = Freshness::Unavailable;
        return result;
    }
    // The backend identity is part of the cache identity; discover it first.
    let lean = match context.lean() {
        Ok(lean) => lean,
        Err(failure) => {
            return simple_result(
                Outcome::Invalid,
                scope,
                vec![Diagnostic::error(failure.code, failure.message)],
            )
        }
    };
    let environment_id = lean.identity().environment_id.clone();
    // Cache identity over current sources, dependencies and environment.
    let cache_key = match compute_cache_key(nodes, index, &environment_id) {
        Ok(key) => key,
        Err(diagnostic) => return simple_result(Outcome::Invalid, scope, vec![diagnostic]),
    };
    let theorem_name = format!("marqdoTarget_{theorem_key}");
    let expected_name = format!("marqdoExpected_{theorem_key}");
    let model_sources: Vec<ModelSource> = nodes[index]
        .models
        .iter()
        .map(|model| model.source.clone())
        .collect();
    // Cache hit: still replay independently, never trust the stored flag.
    if let Some(bundle) = context.cache.lookup(&cache_key) {
        return replay_cached(
            context,
            nodes,
            index,
            &bundle,
            &theorem_name,
            &expected_name,
            &model_sources,
            scope,
        );
    }
    // Fresh proof search.
    let dependency_names: Vec<String> = nodes[index]
        .theorem_dependencies
        .iter()
        .map(|dependency| format!("marqdoTarget_{}", nodes[*dependency].theorem_key))
        .collect();
    let imports: Vec<String> = nodes[index]
        .theorem_dependencies
        .iter()
        .map(|dependency| {
            format!(
                "MarqdoProof.Generated.Target_{}",
                nodes[*dependency].theorem_key
            )
        })
        .collect();
    // Ensure every dependency artifact is importable.
    for dependency in &nodes[index].theorem_dependencies {
        let module = format!(
            "MarqdoProof.Generated.Target_{}",
            nodes[*dependency].theorem_key
        );
        if !lean.build_olean_path(&module).is_file() {
            let artifact = context
                .cache
                .artifacts_dir()
                .join(format!("{module}.olean"));
            match std::fs::read(&artifact) {
                Ok(bytes) => {
                    if let Err(failure) = lean.install_olean(&module, &bytes) {
                        return simple_result(
                            Outcome::Invalid,
                            scope,
                            vec![Diagnostic::error(failure.code, failure.message)],
                        );
                    }
                }
                Err(_) => {
                    return simple_result(
                        Outcome::Invalid,
                        scope,
                        vec![Diagnostic::error(
                            codes::BACKEND_UNAVAILABLE,
                            format!(
                                "cached dependency artifact `{module}` is missing; delete \
                                 `.marqdo/prove` and re-run `check`"
                            ),
                        )],
                    );
                }
            }
        }
    }
    let variable_names: Vec<String> = (0..nodes[index]
        .goal
        .as_ref()
        .map(|goal| goal.vars.len())
        .unwrap_or(0))
        .map(|index| format!("mqx{index}"))
        .collect();
    let hint_terms = build_hint_terms(nodes, index, &variable_names);
    let attempt = ProofAttempt {
        key: theorem_key.clone(),
        statement_source: nodes[index].statement_source.clone(),
        refuted: false,
        witnesses: Vec::new(),
        model_sources: model_sources.clone(),
        imports,
        dependency_names,
        hint_terms,
        variable_names: variable_names.clone(),
    };
    match lean.attempt_proof(&attempt) {
        Ok(Attempt::Proved(evidence)) => publish_success(
            context,
            nodes,
            index,
            scope,
            Outcome::Verified,
            evidence,
            &theorem_key,
            &theorem_name,
            &expected_name,
            &cache_key,
        ),
        Ok(Attempt::Exhausted { detail }) => {
            // Sound refutation path: find a bounded counterexample candidate and
            // let Lean prove the negation.
            let candidates = counterexample_candidates(nodes[index].goal.as_ref());
            let mut exhausted = false;
            for (trial, witnesses) in candidates.into_iter().enumerate() {
                let _ = trial;
                let refute = ProofAttempt {
                    key: theorem_key.clone(),
                    statement_source: nodes[index].statement_source.clone(),
                    refuted: true,
                    witnesses: witnesses.iter().map(|value| value.to_string()).collect(),
                    model_sources: model_sources.clone(),
                    imports: Vec::new(),
                    dependency_names: Vec::new(),
                    hint_terms: Vec::new(),
                    variable_names: variable_names.clone(),
                };
                match lean.attempt_proof(&refute) {
                    Ok(Attempt::Proved(evidence)) => {
                        return publish_success(
                            context,
                            nodes,
                            index,
                            scope,
                            Outcome::Refuted,
                            evidence,
                            &theorem_key,
                            &theorem_name,
                            &expected_name,
                            &cache_key,
                        )
                    }
                    Ok(Attempt::Exhausted { .. }) => exhausted = true,
                    Err(failure) => {
                        return simple_result(
                            Outcome::Invalid,
                            scope,
                            vec![Diagnostic::error(failure.code, failure.message)],
                        )
                    }
                }
            }
            let _ = exhausted;
            simple_result(
                Outcome::Unknown,
                scope,
                vec![Diagnostic::error(
                    codes::PROOF_BUDGET,
                    format!("bounded proof strategy could not decide the goal: {detail}"),
                )
                .at(nodes[index].loaded.proof_unit.goal.block_span)
                .with_hint(
                    "add a verified theorem dependency or split the target into a smaller explicit \
                     proposition; `unknown` is not a refutation",
                )],
            )
        }
        Err(failure) => simple_result(
            Outcome::Invalid,
            scope,
            vec![Diagnostic::error(failure.code, failure.message)],
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn replay_cached(
    context: &mut Context,
    nodes: &[PreparedNode],
    index: usize,
    bundle: &Bundle,
    theorem_name: &str,
    expected_name: &str,
    model_sources: &[ModelSource],
    scope: Scope,
) -> UnitResult {
    let lean = match context.lean() {
        Ok(lean) => lean,
        Err(failure) => {
            return simple_result(
                Outcome::Invalid,
                scope,
                vec![Diagnostic::error(failure.code, failure.message)],
            )
        }
    };
    let refuted = bundle.manifest.target.outcome == "refuted";
    let result = lean.verify_payload(
        &nodes[index].theorem_key,
        &nodes[index].statement_source,
        refuted,
        model_sources,
        &bundle.payload,
        theorem_name,
        expected_name,
    );
    match result {
        Ok(evidence) => {
            // Install the artifact so later searches can import this theorem.
            let module = format!("MarqdoProof.Generated.Target_{}", nodes[index].theorem_key);
            let artifact = context
                .cache
                .artifacts_dir()
                .join(format!("{module}.olean"));
            if let Ok(bytes) = std::fs::read(&artifact) {
                let _ = lean.install_olean(&module, &bytes);
            }
            let mut diagnostics = Vec::new();
            if bundle.manifest.target.statement_literal
                != nodes[index].loaded.proof_unit.goal.literal
            {
                diagnostics.push(Diagnostic::error(
                    codes::CERTIFICATE_INVALID,
                    "cached bundle statement does not match the current source formula",
                ));
                return simple_result(Outcome::Invalid, scope, diagnostics);
            }
            let outcome = if refuted {
                Outcome::Refuted
            } else {
                Outcome::Verified
            };
            UnitResult {
                outcome,
                freshness: Freshness::Current,
                scope,
                used: map_project_decls(context, nodes, &evidence.used_project_decls),
                transitive: map_project_decls(context, nodes, &evidence.project_decls),
                axioms: evidence.axioms.clone(),
                certificate: Some(CertificateReport {
                    cache_key: bundle.manifest.cache_key.clone(),
                    directory: bundle.directory.display().to_string(),
                    payload_sha256: bundle.manifest.proof.sha256.clone(),
                    outcome: bundle.manifest.target.outcome.clone(),
                }),
                evidence: Some(evidence),
                manifest: Some(bundle.manifest.clone()),
                diagnostics,
            }
        }
        Err(failure) => simple_result(
            Outcome::Invalid,
            scope,
            vec![Diagnostic::error(failure.code, failure.message).with_hint(
                "the cached proof no longer replays against the current sources/environment; \
                 delete `.marqdo/prove` and re-run `check`",
            )],
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn publish_success(
    context: &mut Context,
    nodes: &[PreparedNode],
    index: usize,
    scope: Scope,
    outcome: Outcome,
    evidence: Evidence,
    theorem_key: &str,
    theorem_name: &str,
    expected_name: &str,
    cache_key: &str,
) -> UnitResult {
    let manifest = match build_manifest(
        context,
        nodes,
        index,
        scope,
        outcome,
        &evidence,
        theorem_key,
        theorem_name,
        expected_name,
        cache_key,
    ) {
        Ok(manifest) => manifest,
        Err(failure) => {
            return simple_result(
                Outcome::Invalid,
                scope,
                vec![Diagnostic::error(failure.code, failure.message)],
            )
        }
    };
    if let Err(failure) = context.cache.publish(&manifest, &evidence.payload) {
        return simple_result(
            Outcome::Invalid,
            scope,
            vec![Diagnostic::error(failure.code, failure.message)],
        );
    }
    // Persist the compiled `.olean` as a local rebuild-free cache so dependent
    // searches can import the verified theorem without re-running its search.
    if let Ok(lean) = context.lean() {
        let module = format!(
            "MarqdoProof.Generated.{}_{}",
            if outcome == Outcome::Refuted {
                "Refute"
            } else {
                "Target"
            },
            theorem_key
        );
        if let Ok(bytes) = lean.read_olean(&module) {
            let artifacts = context.cache.artifacts_dir();
            let _ = std::fs::create_dir_all(&artifacts);
            let _ = std::fs::write(artifacts.join(format!("{module}.olean")), bytes);
        }
    }
    UnitResult {
        outcome,
        freshness: Freshness::Current,
        scope,
        used: map_project_decls(context, nodes, &evidence.used_project_decls),
        transitive: map_project_decls(context, nodes, &evidence.project_decls),
        axioms: evidence.axioms.clone(),
        certificate: Some(CertificateReport {
            cache_key: manifest.cache_key.clone(),
            directory: context
                .cache
                .bundle_dir(&manifest.cache_key)
                .display()
                .to_string(),
            payload_sha256: manifest.proof.sha256.clone(),
            outcome: manifest.target.outcome.clone(),
        }),
        evidence: Some(evidence),
        manifest: Some(manifest),
        diagnostics: Vec::new(),
    }
}

fn simple_result(outcome: Outcome, scope: Scope, diagnostics: Vec<Diagnostic>) -> UnitResult {
    UnitResult {
        outcome,
        freshness: if outcome == Outcome::Verified {
            Freshness::Current
        } else {
            Freshness::Unavailable
        },
        scope,
        evidence: None,
        manifest: None,
        diagnostics,
        used: Vec::new(),
        transitive: Vec::new(),
        axioms: Vec::new(),
        certificate: None,
    }
}

// ---------------------------------------------------------------------------
// identity, hints, counterexamples, manifests
// ---------------------------------------------------------------------------

fn compute_cache_key(
    nodes: &[PreparedNode],
    index: usize,
    environment_id: &str,
) -> std::result::Result<String, Diagnostic> {
    let mut memo: HashMap<usize, String> = HashMap::new();
    let mut visiting: BTreeSet<usize> = BTreeSet::new();
    compute_cache_key_rec(nodes, index, environment_id, &mut memo, &mut visiting)
}

fn compute_cache_key_rec(
    nodes: &[PreparedNode],
    index: usize,
    environment_id: &str,
    memo: &mut HashMap<usize, String>,
    visiting: &mut BTreeSet<usize>,
) -> std::result::Result<String, Diagnostic> {
    if let Some(key) = memo.get(&index) {
        return Ok(key.clone());
    }
    if !visiting.insert(index) {
        return Err(Diagnostic::error(
            codes::LINK_CYCLE,
            "dependency cycle prevents a cache identity",
        ));
    }
    let node = &nodes[index];
    let mut sources = vec![(
        node.loaded.snapshot.relative_path.clone(),
        node.loaded.module.source_digest.clone(),
        node.loaded.snapshot.analysis_digest.clone(),
    )];
    let mut declared = Vec::new();
    let mut models = Vec::new();
    for dependency in &node.loaded.dependencies {
        match &dependency.target {
            DependencyTarget::Theorem {
                snapshot, unit_id, ..
            } => {
                let dependency_index = nodes.iter().position(|candidate| {
                    candidate.loaded.snapshot.canonical_path == snapshot.canonical_path
                        && candidate.loaded.proof_unit.unit_id == *unit_id
                });
                let Some(dependency_index) = dependency_index else {
                    return Err(Diagnostic::error(
                        codes::LINK_INVALID,
                        format!("dependency `{}` is not in the closure", dependency.link.url),
                    ));
                };
                let dependency_key =
                    compute_cache_key_rec(nodes, dependency_index, environment_id, memo, visiting)?;
                sources.push((
                    nodes[dependency_index]
                        .loaded
                        .snapshot
                        .relative_path
                        .clone(),
                    nodes[dependency_index].loaded.module.source_digest.clone(),
                    nodes[dependency_index]
                        .loaded
                        .snapshot
                        .analysis_digest
                        .clone(),
                ));
                declared.push((
                    "theorem".to_string(),
                    nodes[dependency_index]
                        .loaded
                        .snapshot
                        .relative_path
                        .clone(),
                    unit_id.clone(),
                    dependency_key,
                ));
            }
            DependencyTarget::Model {
                snapshot, function, ..
            } => {
                if let Some(model) = node
                    .models
                    .iter()
                    .find(|model| model.definition.function_id == function.id)
                {
                    models.push((
                        model.definition.function_id.clone(),
                        model.definition.digest.clone(),
                    ));
                    declared.push((
                        "model".to_string(),
                        snapshot.relative_path.clone(),
                        function.unit_id.clone(),
                        model.definition.key.clone(),
                    ));
                    sources.push((
                        snapshot.relative_path.clone(),
                        snapshot.entry().source_digest.clone(),
                        snapshot.analysis_digest.clone(),
                    ));
                }
            }
        }
    }
    visiting.remove(&index);
    let identity = CacheIdentity {
        target_locator: node.loaded.snapshot.relative_path.clone(),
        target_unit_id: node.loaded.proof_unit.unit_id.clone(),
        goal_digest: node.loaded.proof_unit.goal.digest.clone(),
        scope: node.scope.as_str().to_string(),
        sources,
        environment_id: environment_id.to_string(),
        declared,
        models,
    };
    let key = identity.cache_key();
    memo.insert(index, key.clone());
    Ok(key)
}

fn build_hint_terms(
    nodes: &[PreparedNode],
    index: usize,
    variable_names: &[String],
) -> Vec<String> {
    let mut terms: Vec<String> = variable_names
        .iter()
        .map(|name| format!("sq_nonneg {name}"))
        .collect();
    for dependency in &nodes[index].theorem_dependencies {
        let dep = &nodes[*dependency];
        let Some(goal) = dep.goal.as_ref() else {
            continue;
        };
        if !goal.premises().is_empty() {
            continue;
        }
        let arity = goal.vars.len();
        if arity == 0 || arity > variable_names.len() {
            continue;
        }
        let application = format!(
            "marqdoTarget_{} {}",
            dep.theorem_key,
            variable_names[..arity].join(" ")
        );
        if !terms.contains(&application) {
            terms.push(application);
        }
    }
    terms
}

/// Bounded counterexample candidates, in a deterministic order.
///
/// A candidate is kept when the proposition is *not known true* at that
/// assignment. `evaluate` cannot see through program-model calls (it returns
/// `None`), so those assignments are kept as candidates too and Lean's `decide`
/// is the authority that accepts or rejects the negation. This is why a
/// modified program model can still be refuted, without executing it in Rust.
fn counterexample_candidates(goal: Option<&Goal>) -> Vec<Vec<BigInt>> {
    let Some(goal) = goal else {
        return Vec::new();
    };
    const VALUES: [i64; 10] = [0, 1, -1, 2, -2, 3, -3, 5, -5, 10];
    if goal.vars.is_empty() {
        return match goal.evaluate(&[]) {
            Some(true) => Vec::new(),
            _ => vec![Vec::new()],
        };
    }
    if goal.vars.len() > 2 {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    let mut budget = 16usize;
    for first in VALUES {
        for second in VALUES {
            if budget == 0 {
                break;
            }
            let values: Vec<BigInt> = if goal.vars.len() == 1 {
                vec![BigInt::from(first)]
            } else {
                vec![BigInt::from(first), BigInt::from(second)]
            };
            if goal.evaluate(&values) == Some(true) {
                if goal.vars.len() == 1 {
                    break;
                }
                continue;
            }
            candidates.push(values);
            budget -= 1;
            if goal.vars.len() == 1 {
                break;
            }
        }
        if budget == 0 {
            break;
        }
    }
    candidates
}

// ---------------------------------------------------------------------------
// manifest construction
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn build_manifest(
    context: &mut Context,
    nodes: &[PreparedNode],
    index: usize,
    scope: Scope,
    outcome: Outcome,
    evidence: &Evidence,
    theorem_key: &str,
    theorem_name: &str,
    expected_name: &str,
    cache_key: &str,
) -> Result<BundleManifest> {
    let node = &nodes[index];
    let lean = context.lean()?;
    let environment = lean.identity().clone();
    let mut sources: BTreeMap<String, SourceBinding> = BTreeMap::new();
    let mut add_source =
        |locator: String, module_id: String, source_digest: String, analysis_digest: String| {
            sources.entry(locator.clone()).or_insert(SourceBinding {
                locator,
                module_id,
                source_digest,
                analysis_digest,
            });
        };
    add_source(
        node.loaded.snapshot.relative_path.clone(),
        node.loaded.module.id.clone(),
        node.loaded.module.source_digest.clone(),
        node.loaded.snapshot.analysis_digest.clone(),
    );
    let mut declared_dependencies = Vec::new();
    for dependency in &node.loaded.dependencies {
        match &dependency.target {
            DependencyTarget::Theorem {
                snapshot, unit_id, ..
            } => {
                let dependency_node = nodes.iter().find(|candidate| {
                    candidate.loaded.snapshot.canonical_path == snapshot.canonical_path
                        && candidate.loaded.proof_unit.unit_id == *unit_id
                });
                let Some(dependency_node) = dependency_node else {
                    continue;
                };
                add_source(
                    snapshot.relative_path.clone(),
                    dependency_node.loaded.module.id.clone(),
                    dependency_node.loaded.module.source_digest.clone(),
                    snapshot.analysis_digest.clone(),
                );
                declared_dependencies.push(DeclaredDependency {
                    kind: "theorem".to_string(),
                    locator: format!(
                        "{}#{}",
                        snapshot.relative_path,
                        dependency_node.loaded.proof_unit.path.join("/")
                    ),
                    unit_id: unit_id.clone(),
                    link_text: dependency.link.text.clone(),
                    binding: format!("marqdoTarget_{}", dependency_node.theorem_key),
                });
            }
            DependencyTarget::Model {
                snapshot, function, ..
            } => {
                add_source(
                    snapshot.relative_path.clone(),
                    snapshot.entry().id.clone(),
                    snapshot.entry().source_digest.clone(),
                    snapshot.analysis_digest.clone(),
                );
                let model = node
                    .models
                    .iter()
                    .find(|model| model.definition.function_id == function.id);
                if let Some(model) = model {
                    declared_dependencies.push(DeclaredDependency {
                        kind: "model".to_string(),
                        locator: format!("{}#{}", snapshot.relative_path, function.unit_id),
                        unit_id: function.unit_id.clone(),
                        link_text: dependency.link.text.clone(),
                        binding: model.definition.key.clone(),
                    });
                }
            }
        }
    }
    let mut sorted_declared = declared_dependencies;
    sorted_declared.sort_by(|left, right| {
        (left.kind.clone(), left.locator.clone()).cmp(&(right.kind.clone(), right.locator.clone()))
    });
    let model_bindings: Vec<ModelBinding> = node
        .models
        .iter()
        .map(|model| ModelBinding {
            unit_id: model.definition.unit_id.clone(),
            locator: model.definition.locator.clone(),
            function_id: model.definition.function_id.clone(),
            lean_name: model.definition.lean_name.clone(),
            digest: model.definition.digest.clone(),
            module_name: model.source.module_name.clone(),
            semantics: model.definition.semantics.clone(),
        })
        .collect();
    let goal = node
        .goal
        .as_ref()
        .ok_or_else(|| crate::Failure::new(codes::DOCUMENT_GOAL_COUNT, "missing parsed goal"))?;
    let manifest = BundleManifest {
        schema: crate::PROOF_SCHEMA.to_string(),
        schema_version: crate::PROOF_SCHEMA_VERSION,
        tool: ToolIdentity {
            name: crate::TOOL_NAME.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        },
        target: TargetIdentity {
            unit_id: node.loaded.proof_unit.unit_id.clone(),
            unit_path: node.loaded.proof_unit.path.clone(),
            locator: node.loaded.snapshot.relative_path.clone(),
            scope: scope.as_str().to_string(),
            outcome: outcome.as_str().to_string(),
            statement_literal: node.loaded.proof_unit.goal.literal.clone(),
            statement_normalized: goal.normal(),
            statement_lean: node.statement_source.clone(),
            goal_span: node.loaded.proof_unit.goal.block_span,
            goal_payload_span: node.loaded.proof_unit.goal.payload_span,
            goal_digest: node.loaded.proof_unit.goal.digest.clone(),
            premises: goal.premises(),
            theorem_name: theorem_name.to_string(),
            expected_name: expected_name.to_string(),
            model_definitions: model_bindings,
        },
        sources: sources.into_values().collect(),
        environment,
        declared_dependencies: sorted_declared,
        used_dependencies: map_project_decls(context, nodes, &evidence.used_project_decls),
        transitive_dependencies: map_project_decls(context, nodes, &evidence.project_decls),
        axioms: evidence.axioms.clone(),
        proof: ProofPayload {
            file: PAYLOAD_FILE.to_string(),
            bytes: evidence.payload.len() as u64,
            sha256: sha256_hex(&evidence.payload),
            export_format: "lean4export-3.1.0".to_string(),
            target_decl: theorem_name.to_string(),
            expected_decl: expected_name.to_string(),
        },
        cache_key: cache_key.to_string(),
    };
    let _ = theorem_key;
    Ok(manifest)
}

/// Map internal Lean declaration names back to portable unit locators.
fn map_project_decls(
    context: &mut Context,
    nodes: &[PreparedNode],
    decls: &[String],
) -> Vec<String> {
    let mut mapped = BTreeSet::new();
    let index_by_key: HashMap<String, &PreparedNode> = nodes
        .iter()
        .map(|node| (node.theorem_key.clone(), node))
        .collect();
    for decl in decls {
        if let Some(key) = decl.strip_prefix("marqdoTarget_") {
            if let Some(node) = index_by_key.get(key) {
                mapped.insert(format!(
                    "{}#{}",
                    node.loaded.snapshot.relative_path,
                    node.loaded.proof_unit.path.join("/")
                ));
            }
            continue;
        }
        if let Some(key) = decl.strip_prefix("marqdoModel_") {
            for node in nodes {
                if let Some(model) = node.models.iter().find(|model| {
                    model.definition.key == key || model.definition.lean_name == *decl
                }) {
                    mapped.insert(format!(
                        "{}#{}",
                        model.definition.locator,
                        model.unit_path.join("/")
                    ));
                }
            }
        }
    }
    let _ = context;
    mapped.into_iter().collect()
}

// ---------------------------------------------------------------------------
// report assembly + bundle export
// ---------------------------------------------------------------------------

fn build_target_report(
    _context: &mut Context,
    nodes: &[PreparedNode],
    node: &PreparedNode,
    result: &UnitResult,
) -> TargetReport {
    let goal = node.goal.as_ref();
    let certificate = result.certificate.clone();
    let declared_dependencies = node
        .loaded
        .dependencies
        .iter()
        .map(|dependency| {
            let binding = match &dependency.target {
                DependencyTarget::Theorem {
                    snapshot, unit_id, ..
                } => nodes
                    .iter()
                    .find(|candidate| {
                        candidate.loaded.snapshot.canonical_path == snapshot.canonical_path
                            && candidate.loaded.proof_unit.unit_id == *unit_id
                    })
                    .map(|candidate| format!("marqdoTarget_{}", candidate.theorem_key))
                    .unwrap_or_default(),
                DependencyTarget::Model { function, .. } => node
                    .models
                    .iter()
                    .find(|model| model.definition.function_id == function.id)
                    .map(|model| model.definition.key.clone())
                    .unwrap_or_default(),
            };
            DependencyReport {
                kind: dependency.target.kind_name().to_string(),
                link_text: dependency.link.text.clone(),
                locator: dependency.target.locator(),
                unit_id: dependency.target.unit_id().to_string(),
                binding,
            }
        })
        .collect();
    TargetReport {
        unit_id: node.loaded.proof_unit.unit_id.clone(),
        locator: node.loaded.snapshot.relative_path.clone(),
        title: node.loaded.proof_unit.title.clone(),
        outcome: result.outcome.as_str().to_string(),
        scope: result.scope.as_str().to_string(),
        freshness: result.freshness.as_str().to_string(),
        statement: StatementReport {
            literal: node.loaded.proof_unit.goal.literal.clone(),
            normalized: goal
                .map(Goal::normal)
                .unwrap_or_else(|| node.loaded.proof_unit.goal.literal.clone()),
            lean: node.statement_source.clone(),
        },
        source: SourceReport {
            module_id: node.loaded.module.id.clone(),
            locator: node.loaded.snapshot.relative_path.clone(),
            unit_id: node.loaded.proof_unit.unit_id.clone(),
            section_span: node.loaded.proof_unit.section_span,
            goal_span: node.loaded.proof_unit.goal.block_span,
            goal_payload_span: node.loaded.proof_unit.goal.payload_span,
        },
        premises: goal.map(Goal::premises).unwrap_or_default(),
        declared_dependencies,
        used_dependencies: result.used.clone(),
        transitive_dependencies: result.transitive.clone(),
        axioms: result.axioms.clone(),
        certificate,
        diagnostics: result
            .diagnostics
            .iter()
            .map(DiagnosticReport::from)
            .collect(),
    }
}

fn export_bundles(
    context: &mut Context,
    nodes: &[PreparedNode],
    outcomes: &HashMap<usize, UnitResult>,
    out: &Path,
    targets: &[TargetReport],
) -> Result<()> {
    if targets.len() == 1 {
        let target = &targets[0];
        if target.outcome != "verified" {
            return Err(crate::Failure::new(
                codes::CERTIFICATE_INVALID,
                "--out requires every requested target to be verified; no bundle was exported",
            ));
        }
        let index = nodes
            .iter()
            .position(|node| {
                node.loaded.snapshot.relative_path == target.locator
                    && node.loaded.proof_unit.unit_id == target.unit_id
            })
            .ok_or_else(|| {
                crate::Failure::new(
                    codes::CERTIFICATE_INVALID,
                    "cannot locate the verified target",
                )
            })?;
        let result = outcomes.get(&index).ok_or_else(|| {
            crate::Failure::new(
                codes::CERTIFICATE_INVALID,
                "target has no verification result",
            )
        })?;
        let manifest = result.manifest.as_ref().ok_or_else(|| {
            crate::Failure::new(codes::CERTIFICATE_INVALID, "target has no proof manifest")
        })?;
        let evidence = result.evidence.as_ref().ok_or_else(|| {
            crate::Failure::new(codes::CERTIFICATE_INVALID, "target has no proof payload")
        })?;
        let bundle = Bundle {
            directory: context.cache.bundle_dir(&manifest.cache_key),
            manifest: manifest.clone(),
            payload: evidence.payload.clone(),
        };
        return bundle.write_to(out);
    }
    if targets.iter().any(|target| target.outcome != "verified") {
        return Err(crate::Failure::new(
            codes::CERTIFICATE_INVALID,
            "--out requires every requested target to be verified; no bundle was exported",
        ));
    }
    std::fs::create_dir_all(out).map_err(|error| {
        crate::Failure::new(
            codes::CERTIFICATE_INVALID,
            format!("cannot create --out directory: {error}"),
        )
    })?;
    for target in targets {
        let index = nodes
            .iter()
            .position(|node| {
                node.loaded.snapshot.relative_path == target.locator
                    && node.loaded.proof_unit.unit_id == target.unit_id
            })
            .ok_or_else(|| {
                crate::Failure::new(
                    codes::CERTIFICATE_INVALID,
                    "cannot locate the verified target",
                )
            })?;
        let result = outcomes.get(&index).ok_or_else(|| {
            crate::Failure::new(
                codes::CERTIFICATE_INVALID,
                "target has no verification result",
            )
        })?;
        let manifest = result.manifest.as_ref().ok_or_else(|| {
            crate::Failure::new(codes::CERTIFICATE_INVALID, "target has no proof manifest")
        })?;
        let evidence = result.evidence.as_ref().ok_or_else(|| {
            crate::Failure::new(codes::CERTIFICATE_INVALID, "target has no proof payload")
        })?;
        let bundle = Bundle {
            directory: context.cache.bundle_dir(&manifest.cache_key),
            manifest: manifest.clone(),
            payload: evidence.payload.clone(),
        };
        let directory = out.join(&manifest.cache_key);
        if directory.exists() {
            std::fs::remove_dir_all(&directory).map_err(|error| {
                crate::Failure::new(
                    codes::CERTIFICATE_INVALID,
                    format!("cannot replace exported bundle: {error}"),
                )
            })?;
        }
        bundle.write_to(&directory)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// replay
// ---------------------------------------------------------------------------

fn run_replay(options: ReplayOptions) -> Report {
    let mut context = match open_context(&options.entry, options.root.as_deref()) {
        Ok(context) => context,
        Err(failure) => {
            return failure_report(
                "replay",
                &options.entry,
                options.root.as_deref().unwrap_or(Path::new(".")),
                &failure,
            )
        }
    };
    let root = context.root.clone();
    match replay_inner(&mut context, &options) {
        Ok(report) => report,
        Err(failure) => failure_report("replay", &options.entry, &root, &failure),
    }
}

fn replay_inner(context: &mut Context, options: &ReplayOptions) -> Result<Report> {
    let bundle = Bundle::load(&options.bundle)?;
    let entry = context.linker.load_document(&options.entry)?;
    let extraction = context.linker.extract_units(&entry);
    // The bundle target must be a selected unit of the current entry document.
    if bundle.manifest.target.locator != entry.relative_path {
        return Ok(empty_report(
            context,
            "replay",
            &entry,
            RunStatus::Unverified,
            vec![Diagnostic::error(
                codes::CERTIFICATE_STALE,
                format!(
                    "bundle target `{}` is not the replay entry `{}`",
                    bundle.manifest.target.locator, entry.relative_path
                ),
            )],
        ));
    }
    let unit = extraction.iter().find_map(|candidate| match candidate {
        Extraction::Unit(unit) if unit.unit_id == bundle.manifest.target.unit_id => Some(unit),
        _ => None,
    });
    let Some(unit) = unit else {
        return Ok(empty_report(
            context,
            "replay",
            &entry,
            RunStatus::Unverified,
            vec![Diagnostic::error(
                codes::DOCUMENT_UNIT,
                format!(
                    "bundle target unit `{}` does not exist in the current entry",
                    bundle.manifest.target.unit_id
                ),
            )],
        ));
    };
    let closure = context
        .linker
        .resolve_closure(&entry, std::slice::from_ref(&unit.unit_id))?;
    let mut diagnostics = closure.diagnostics.clone();
    let nodes = prepare_closure(&closure, &mut diagnostics);
    let Some(index) = nodes.iter().position(|node| {
        node.loaded.snapshot.relative_path == entry.relative_path
            && node.loaded.proof_unit.unit_id == bundle.manifest.target.unit_id
    }) else {
        return Ok(empty_report(
            context,
            "replay",
            &entry,
            RunStatus::Unverified,
            vec![Diagnostic::error(
                codes::DOCUMENT_UNIT,
                "bundle target unit is not part of the current dependency closure",
            )],
        ));
    };
    if let Some(diagnostic) = nodes[index].prepared_error.clone() {
        return Ok(empty_report(
            context,
            "replay",
            &entry,
            RunStatus::Unverified,
            vec![diagnostic],
        ));
    }
    // Recompute the content identity from the current sources/environment.
    let lean = context.lean()?;
    let environment_id = lean.identity().environment_id.clone();
    let current_key = match compute_cache_key(&nodes, index, &environment_id) {
        Ok(key) => key,
        Err(diagnostic) => {
            return Ok(empty_report(
                context,
                "replay",
                &entry,
                RunStatus::Unverified,
                vec![diagnostic],
            ))
        }
    };
    if current_key != bundle.manifest.cache_key {
        diagnostics.push(Diagnostic::error(
            codes::CERTIFICATE_STALE,
            format!(
                "bundle is stale: expected cache key {}, current sources/environment give {}",
                bundle.manifest.cache_key, current_key
            ),
        ));
        let report = Report {
            schema: RESULT_SCHEMA.to_string(),
            schema_version: RESULT_SCHEMA_VERSION,
            command: "replay".to_string(),
            entry: entry.canonical_path.display().to_string(),
            root: context.root.display().to_string(),
            status: "unverified".to_string(),
            targets: Vec::new(),
            diagnostics: diagnostics.iter().map(DiagnosticReport::from).collect(),
        };
        return Ok(report);
    }
    let model_sources: Vec<ModelSource> = nodes[index]
        .models
        .iter()
        .map(|model| model.source.clone())
        .collect();
    let refuted = bundle.manifest.target.outcome == "refuted";
    let theorem_name = format!("marqdoTarget_{}", nodes[index].theorem_key);
    let expected_name = format!("marqdoExpected_{}", nodes[index].theorem_key);
    let verified = lean.verify_payload(
        &nodes[index].theorem_key,
        &nodes[index].statement_source,
        refuted,
        &model_sources,
        &bundle.payload,
        &theorem_name,
        &expected_name,
    );
    let result = match verified {
        Ok(evidence) => UnitResult {
            outcome: if refuted {
                Outcome::Refuted
            } else {
                Outcome::Verified
            },
            freshness: Freshness::Current,
            scope: nodes[index].scope,
            used: map_project_decls(context, &nodes, &evidence.used_project_decls),
            transitive: map_project_decls(context, &nodes, &evidence.project_decls),
            axioms: evidence.axioms.clone(),
            certificate: Some(CertificateReport {
                cache_key: bundle.manifest.cache_key.clone(),
                directory: bundle.directory.display().to_string(),
                payload_sha256: bundle.manifest.proof.sha256.clone(),
                outcome: bundle.manifest.target.outcome.clone(),
            }),
            evidence: Some(evidence),
            manifest: Some(bundle.manifest.clone()),
            diagnostics: Vec::new(),
        },
        Err(failure) => {
            diagnostics.push(Diagnostic::error(
                codes::PROOF_REPLAY_FAILED,
                format!("bundle payload did not replay: {}", failure.message),
            ));
            simple_result(Outcome::Invalid, nodes[index].scope, Vec::new())
        }
    };
    let target = build_target_report(context, &nodes, &nodes[index], &result);
    Ok(Report {
        schema: RESULT_SCHEMA.to_string(),
        schema_version: RESULT_SCHEMA_VERSION,
        command: "replay".to_string(),
        entry: entry.canonical_path.display().to_string(),
        root: context.root.display().to_string(),
        status: if target.outcome == "verified" {
            "success"
        } else {
            "unverified"
        }
        .to_string(),
        targets: vec![target],
        diagnostics: diagnostics.iter().map(DiagnosticReport::from).collect(),
    })
}

/// Content key of one theorem: structured source identity plus goal digest.
pub fn theorem_key(locator: &str, path: &[String], goal_digest: &str) -> String {
    let material = format!(
        "marqdo-prove/theorem/v1\u{0}{}\u{0}{}\u{0}{}",
        locator,
        path.join("\u{1f}"),
        goal_digest
    );
    sha256_hex(material.as_bytes())[..20].to_string()
}

/// Allowed axioms for reports/tests.
pub fn allowed_axioms() -> &'static [&'static str] {
    &ALLOWED_AXIOMS
}
