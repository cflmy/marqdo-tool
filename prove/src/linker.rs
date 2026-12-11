//! Controlled multi-entry catalog, exact link resolution and dependency DAG.
//!
//! The linker is the only component that decides *which* local documents are
//! read besides the entry: every dependency link must resolve to a selected
//! Knowledge H2 (a theorem) or to an Exec H2 declaring a function (a program
//! model). It never guesses from names, never follows a link to an arbitrary
//! file, never leaves the explicit root, and never reads raw Markdown itself —
//! each new document is loaded through the real CLI's Analysis.
//!
//! Depth, breadth, file count and total source size are bounded. Cycles are
//! detected with the exact reference chain.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::analysis::{AnalysisBackend, FragmentResolution, Function, ModuleData, Snapshot, Unit};
use crate::document::{self, DependencyLink, Extraction, ProofUnit};
use crate::{codes, Diagnostic, Failure, Span};

/// A selected dependency target.
#[derive(Clone)]
pub enum DependencyTarget {
    /// Another selected Knowledge H2 that must itself be verified.
    Theorem {
        snapshot: Arc<Snapshot>,
        unit_id: String,
        proof_unit: Box<ProofUnit>,
    },
    /// An Exec H2 declaring a function used by formula model calls.
    Model {
        snapshot: Arc<Snapshot>,
        unit_id: String,
        function: Box<Function>,
    },
}

impl DependencyTarget {
    pub fn kind_name(&self) -> &'static str {
        match self {
            DependencyTarget::Theorem { .. } => "theorem",
            DependencyTarget::Model { .. } => "model",
        }
    }

    pub fn snapshot(&self) -> &Arc<Snapshot> {
        match self {
            DependencyTarget::Theorem { snapshot, .. }
            | DependencyTarget::Model { snapshot, .. } => snapshot,
        }
    }

    pub fn unit_id(&self) -> &str {
        match self {
            DependencyTarget::Theorem { unit_id, .. } | DependencyTarget::Model { unit_id, .. } => {
                unit_id
            }
        }
    }

    /// Portable locator: `<relative_path>#<canonical unit path joined by />`.
    pub fn locator(&self) -> String {
        let (snapshot, unit_id) = match self {
            DependencyTarget::Theorem {
                snapshot, unit_id, ..
            }
            | DependencyTarget::Model {
                snapshot, unit_id, ..
            } => (snapshot, unit_id),
        };
        snapshot
            .modules
            .values()
            .find_map(|module| {
                module
                    .unit(unit_id)
                    .map(|unit| format!("{}#{}", module.relative_path, unit.path.join("/")))
            })
            .unwrap_or_else(|| unit_id.clone())
    }
}

/// One dependency link resolved to its exact target.
#[derive(Clone)]
pub struct ResolvedDependency {
    pub link: DependencyLink,
    pub target: DependencyTarget,
}

/// One proof unit together with its document and resolved dependencies.
#[derive(Clone)]
pub struct LoadedUnit {
    pub snapshot: Arc<Snapshot>,
    pub module: Arc<ModuleData>,
    pub proof_unit: ProofUnit,
    pub dependencies: Vec<ResolvedDependency>,
    /// Diagnostics raised while resolving this unit's declared links. A unit
    /// with any diagnostic is never a candidate for verification.
    pub diagnostics: Vec<Diagnostic>,
}

impl LoadedUnit {
    /// Stable in-run key: canonical physical path plus unit id.
    pub fn internal_key(&self) -> (PathBuf, String) {
        (
            self.snapshot.canonical_path.clone(),
            self.proof_unit.unit_id.clone(),
        )
    }
}

/// The loaded dependency closure of one entry selection.
pub struct Closure {
    pub root: PathBuf,
    /// Units in dependency-first (topological) order.
    pub units: Vec<LoadedUnit>,
    pub documents: BTreeMap<PathBuf, Arc<Snapshot>>,
    pub diagnostics: Vec<Diagnostic>,
    /// Cycles as concrete reference chains.
    pub cycles: Vec<Vec<String>>,
}

impl Closure {
    pub fn unit(&self, path: &Path, unit_id: &str) -> Option<&LoadedUnit> {
        self.units
            .iter()
            .find(|unit| unit.snapshot.canonical_path == path && unit.proof_unit.unit_id == unit_id)
    }
}

/// Multi-entry catalog bound to one controlled local root.
pub struct Linker {
    backend: AnalysisBackend,
    root: PathBuf,
    documents: BTreeMap<PathBuf, Arc<Snapshot>>,
    extraction_cache: BTreeMap<PathBuf, BTreeMap<String, Extraction>>,
    stats: CatalogStats,
}

#[derive(Default)]
struct CatalogStats {
    documents: usize,
    source_bytes: u64,
}

/// Limits for one catalog walk.
#[derive(Clone, Copy, Debug)]
pub struct CatalogLimits {
    pub documents: usize,
    pub units: usize,
    pub depth: usize,
    pub source_bytes: u64,
}

impl Default for CatalogLimits {
    fn default() -> Self {
        Self {
            documents: crate::limits::MAX_DOCUMENTS,
            units: crate::limits::MAX_UNITS,
            depth: crate::limits::MAX_DEPTH,
            source_bytes: crate::limits::MAX_SOURCE_BYTES,
        }
    }
}

impl Linker {
    pub fn new(backend: AnalysisBackend, root: PathBuf) -> Result<Self, Failure> {
        let root = std::fs::canonicalize(&root).map_err(|error| {
            Failure::new(
                codes::LINK_OUTSIDE_ROOT,
                format!(
                    "cannot canonicalize the controlled root `{}`: {error}",
                    root.display()
                ),
            )
        })?;
        Ok(Self {
            backend,
            root,
            documents: BTreeMap::new(),
            extraction_cache: BTreeMap::new(),
            stats: CatalogStats::default(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn backend(&self) -> &AnalysisBackend {
        &self.backend
    }

    /// Load the entry document (or `--root`-bounded path).
    pub fn load_document(&mut self, path: &Path) -> Result<Arc<Snapshot>, Failure> {
        let canonical = std::fs::canonicalize(path).map_err(|error| {
            Failure::new(
                codes::LINK_MISSING,
                format!("cannot resolve document `{}`: {error}", path.display()),
            )
        })?;
        if !canonical.starts_with(&self.root) {
            return Err(Failure::new(
                codes::LINK_OUTSIDE_ROOT,
                format!(
                    "document `{}` is outside the controlled root `{}`",
                    canonical.display(),
                    self.root.display()
                ),
            ));
        }
        if let Some(existing) = self.documents.get(&canonical) {
            return Ok(existing.clone());
        }
        let snapshot = self.backend.load(&canonical, &self.root)?;
        self.stats.documents += 1;
        self.stats.source_bytes += snapshot
            .modules
            .values()
            .map(|module| module.source.len() as u64)
            .sum::<u64>();
        if self.stats.documents > CatalogLimits::default().documents {
            return Err(Failure::new(
                codes::LINK_MISSING,
                format!(
                    "catalog loaded more than {} documents",
                    CatalogLimits::default().documents
                ),
            ));
        }
        if self.stats.source_bytes > CatalogLimits::default().source_bytes {
            return Err(Failure::new(
                codes::LINK_MISSING,
                format!(
                    "catalog source bytes exceed the {} byte budget",
                    CatalogLimits::default().source_bytes
                ),
            ));
        }
        self.documents.insert(canonical, snapshot.clone());
        Ok(snapshot)
    }

    /// Extract proof units for one entry snapshot (public frontend for the
    /// orchestration layer; results include invalid candidates).
    pub fn extract_units(&mut self, snapshot: &Arc<Snapshot>) -> Vec<Extraction> {
        let path = snapshot.canonical_path.clone();
        let module = snapshot.entry().clone();
        document::extract(&module)
            .into_iter()
            .inspect(|extraction| {
                if let Extraction::Invalid(diagnostic) = extraction {
                    self.extraction_cache
                        .entry(path.clone())
                        .or_default()
                        .insert(
                            format!("invalid@{}", diagnostic.span.map(|s| s.start).unwrap_or(0)),
                            extraction.clone(),
                        );
                }
            })
            .collect()
    }

    /// Extract proof units for one loaded module, cached per document.
    fn extraction(&mut self, module: &ModuleData, path: &Path) -> BTreeMap<String, Extraction> {
        if let Some(cached) = self.extraction_cache.get(path) {
            return cached.clone();
        }
        let mut map = BTreeMap::new();
        for extraction in document::extract(module) {
            let unit_id = match &extraction {
                Extraction::Unit(unit) => unit.unit_id.clone(),
                Extraction::Invalid(_) => continue,
            };
            map.insert(unit_id, extraction);
        }
        self.extraction_cache
            .insert(path.to_path_buf(), map.clone());
        map
    }

    /// Resolve the transitive dependency closure for the selected entry units.
    ///
    /// `selection` is the explicit list of entry unit ids (empty = every
    /// extracted proof unit). Returns units in dependency-first order.
    pub fn resolve_closure(
        &mut self,
        entry: &Arc<Snapshot>,
        selection: &[String],
    ) -> Result<Closure, Failure> {
        let entry_path = entry.canonical_path.clone();
        let extraction = self.extraction(entry.entry(), &entry_path);
        let mut diagnostics: Vec<Diagnostic> = Vec::new();

        // Selected entry units.
        let mut roots: Vec<String> = Vec::new();
        if selection.is_empty() {
            for (unit_id, extraction) in &extraction {
                match extraction {
                    Extraction::Unit(_) => roots.push(unit_id.clone()),
                    Extraction::Invalid(diagnostic) => diagnostics.push(diagnostic.clone()),
                }
            }
        } else {
            let available: BTreeSet<&String> = extraction.keys().collect();
            for unit_id in selection {
                if available.contains(unit_id) {
                    roots.push(unit_id.clone());
                } else {
                    diagnostics.push(Diagnostic::error(
                        codes::DOCUMENT_UNIT,
                        format!("selected unit `{unit_id}` is not a valid proof unit of the entry"),
                    ));
                }
            }
        }

        let mut loader = ClosureLoader {
            linker: self,
            documents: BTreeMap::new(),
            units: HashMap::new(),
            diagnostics,
        };
        loader.documents.insert(entry_path.clone(), entry.clone());
        for unit_id in roots {
            loader.load_unit(entry.clone(), &unit_id, 0)?;
        }
        let ClosureLoader {
            documents,
            units,
            mut diagnostics,
            ..
        } = loader;
        let mut closure = Closure {
            root: self.root.clone(),
            units: Vec::new(),
            documents,
            diagnostics: Vec::new(),
            cycles: Vec::new(),
        };
        // Topological order with three-colour DFS over theorem dependencies.
        let mut order: Vec<(PathBuf, String)> = Vec::new();
        let mut state: HashMap<(PathBuf, String), u8> = HashMap::new();
        let mut stack: Vec<(PathBuf, String)> = Vec::new();
        let keys: Vec<(PathBuf, String)> = units.keys().cloned().collect();
        // Deterministic start order: document path, then unit id.
        let mut keys = keys;
        keys.sort();
        for key in keys {
            visit(
                &units,
                &key,
                &mut state,
                &mut order,
                &mut stack,
                &mut closure.cycles,
            );
        }
        let mut loaded: Vec<LoadedUnit> = Vec::new();
        for key in order {
            if let Some(unit) = units.get(&key) {
                loaded.push(unit.clone());
            }
        }
        // Any unit not reached by the DFS (should not happen) is appended in a
        // deterministic order rather than silently dropped.
        let mut remaining: Vec<(PathBuf, String)> = units.keys().cloned().collect();
        remaining.sort();
        for key in remaining {
            if !loaded.iter().any(|unit| unit.internal_key() == key) {
                if let Some(unit) = units.get(&key) {
                    loaded.push(unit.clone());
                }
            }
        }
        diagnostics.extend(
            std::mem::take(&mut closure.cycles)
                .into_iter()
                .map(|cycle| {
                    Diagnostic::error(
                codes::LINK_CYCLE,
                format!("dependency cycle: {}", cycle.join(" -> ")),
            )
            .with_hint(
                "remove the cycle; first-release knowledge is a DAG, mathematical induction is \
                 not expressed through file dependencies",
            )
                }),
        );
        closure.diagnostics.extend(diagnostics);
        closure.units = loaded;
        Ok(closure)
    }

    /// Resolve one link in one loaded module.
    fn resolve_link(
        &mut self,
        source_path: &Path,
        source: &Arc<Snapshot>,
        module: &Arc<ModuleData>,
        link: &DependencyLink,
    ) -> std::result::Result<ResolvedDependency, Diagnostic> {
        let reference = module
            .references
            .iter()
            .find(|reference| reference.span == link.link_span)
            .ok_or_else(|| {
                Diagnostic::error(
                    codes::LINK_INVALID,
                    format!(
                        "link `{}` has no matching reference record in the current Analysis",
                        link.url
                    ),
                )
                .at(link.link_span)
            })?;
        match reference.state.as_str() {
            "resolved" => {
                let target_module_id = reference.target_module.clone().ok_or_else(|| {
                    link_error(
                        link,
                        codes::LINK_INVALID,
                        "resolved link has no target module",
                    )
                })?;
                let target_module = source.modules.get(&target_module_id).cloned().ok_or_else(|| {
                    link_error(
                        link,
                        codes::LINK_CONTEXT_CONFLICT,
                        format!("link target module `{target_module_id}` is not in the loaded snapshot"),
                    )
                })?;
                let Some(target_unit_id) = reference.target_unit.clone() else {
                    return Err(link_error(
                        link,
                        codes::LINK_INVALID,
                        "dependency link must address a Knowledge H2 or Exec H2, not the document root",
                    ));
                };
                let target = self.classify_target(
                    source.clone(),
                    target_module,
                    &target_unit_id,
                    link,
                    source_path,
                )?;
                Ok(ResolvedDependency {
                    link: link.clone(),
                    target,
                })
            }
            "not_loaded" => {
                let candidate_path = reference.candidate_path.clone().ok_or_else(|| {
                    link_error(
                        link,
                        codes::LINK_INVALID,
                        "local link has no package-relative path",
                    )
                })?;
                validate_relative_path(&candidate_path)
                    .map_err(|message| link_error(link, codes::LINK_INVALID, message))?;
                if reference.candidate_package_instance_id.as_deref()
                    != Some(module.package_instance_id.as_str())
                {
                    return Err(link_error(
                        link,
                        codes::LINK_INVALID,
                        "cross-package dependency links are not supported in the first release; \
                         provide a local document inside the controlled root",
                    ));
                }
                let physical = self.root.join(&candidate_path);
                let snapshot = self
                    .load_document(&physical)
                    .map_err(|failure| link_error(link, failure.code, failure.message))?;
                let target_module = snapshot
                    .module_by_relative_path(&candidate_path)
                    .cloned()
                    .or_else(|| {
                        snapshot
                            .modules
                            .values()
                            .find(|candidate| candidate.relative_path == candidate_path)
                            .cloned()
                    })
                    .ok_or_else(|| {
                        link_error(
                            link,
                            codes::LINK_CONTEXT_CONFLICT,
                            format!("loaded document `{candidate_path}` does not expose that module path"),
                        )
                    })?;
                // Verify context compatibility (same root, same lock/manifest).
                if snapshot.project.identity_kind != source.project.identity_kind
                    || snapshot.project.lock_digest != source.project.lock_digest
                    || snapshot.project.manifest_digest != source.project.manifest_digest
                {
                    return Err(link_error(
                        link,
                        codes::LINK_CONTEXT_CONFLICT,
                        format!("document `{candidate_path}` has an incompatible project context"),
                    ));
                }
                let fragment = reference.fragment.clone().unwrap_or_default();
                let target_unit_id = match target_module.resolve_fragment(&fragment) {
                    FragmentResolution::Unit(unit_id) => unit_id,
                    FragmentResolution::DocumentRoot => {
                        return Err(link_error(
                            link,
                            codes::LINK_INVALID,
                            "dependency link must include a non-empty heading fragment",
                        ))
                    }
                    FragmentResolution::Missing => {
                        return Err(link_error(
                            link,
                            codes::LINK_MISSING,
                            format!(
                                "`{candidate_path}` has no anchor or exact heading name `{fragment}`"
                            ),
                        ))
                    }
                    FragmentResolution::Ambiguous(candidates) => {
                        return Err(link_error(
                            link,
                            codes::LINK_AMBIGUOUS,
                            format!(
                                "fragment `{fragment}` in `{candidate_path}` matches multiple units: {}",
                                candidates.join(", ")
                            ),
                        ))
                    }
                };
                let target_path = snapshot.canonical_path.clone();
                let target = self.classify_target(
                    snapshot,
                    target_module,
                    &target_unit_id,
                    link,
                    &target_path,
                )?;
                Ok(ResolvedDependency {
                    link: link.clone(),
                    target,
                })
            }
            "missing" => Err(link_error(
                link,
                codes::LINK_MISSING,
                format!("dependency target `{}` does not exist", link.url),
            )),
            "ambiguous" => Err(link_error(
                link,
                codes::LINK_AMBIGUOUS,
                format!(
                    "dependency target `{}` matches multiple exact headings: {}",
                    link.url,
                    reference.candidates.join(", ")
                ),
            )),
            "outside_scope" => Err(link_error(
                link,
                codes::LINK_OUTSIDE_ROOT,
                format!("dependency link `{}` escapes the controlled root", link.url),
            )),
            "invalid" => Err(link_error(
                link,
                codes::LINK_INVALID,
                format!(
                    "dependency link `{}` is not a valid local document link",
                    link.url
                ),
            )),
            "external" => Err(link_error(
                link,
                codes::LINK_INVALID,
                format!(
                    "dependency link `{}` is external; Prove never fetches remote knowledge",
                    link.url
                ),
            )),
            other => Err(link_error(
                link,
                codes::LINK_INVALID,
                format!("link has unknown Analysis state `{other}`"),
            )),
        }
    }

    fn classify_target(
        &mut self,
        snapshot: Arc<Snapshot>,
        module: Arc<ModuleData>,
        target_unit_id: &str,
        link: &DependencyLink,
        target_path: &Path,
    ) -> std::result::Result<DependencyTarget, Diagnostic> {
        let unit = module.unit(target_unit_id).ok_or_else(|| {
            link_error(
                link,
                codes::LINK_CONTEXT_CONFLICT,
                format!("resolved target unit `{target_unit_id}` is not in the target module"),
            )
        })?;
        if unit.kind == "function" {
            if unit.mode != "exec" || unit.level != 2 {
                return Err(link_error(
                    link,
                    codes::LINK_INVALID,
                    format!(
                        "`{}` is an Exec section but not a function declaration",
                        link.url
                    ),
                ));
            }
            let function = module
                .functions
                .iter()
                .find(|function| function.unit_id == unit.id)
                .ok_or_else(|| {
                    link_error(
                        link,
                        codes::LINK_CONTEXT_CONFLICT,
                        format!("Exec H2 `{}` has no function record", link.url),
                    )
                })?;
            return Ok(DependencyTarget::Model {
                snapshot,
                unit_id: unit.id.clone(),
                function: Box::new(function.clone()),
            });
        }
        if unit.kind != "knowledge" || unit.level != 2 {
            return Err(link_error(
                link,
                codes::LINK_INVALID,
                format!(
                    "dependency link `{}` must select a Knowledge H2 (theorem) or an Exec H2 \
                     (program model), not `{}`",
                    link.url, unit.kind
                ),
            ));
        }
        let extraction = self.extraction(&module, target_path);
        match extraction.get(&unit.id) {
            Some(Extraction::Unit(proof_unit)) => Ok(DependencyTarget::Theorem {
                snapshot,
                unit_id: unit.id.clone(),
                proof_unit: Box::new(proof_unit.clone()),
            }),
            Some(Extraction::Invalid(diagnostic)) => Err(Diagnostic {
                severity: crate::Severity::Error,
                code: diagnostic.code,
                message: format!(
                    "dependency target `{}` is not a valid proof unit: {}",
                    link.url, diagnostic.message
                ),
                span: Some(link.link_span),
                hint: diagnostic.hint.clone(),
            }),
            None => Err(link_error(
                link,
                codes::LINK_INVALID,
                format!(
                    "dependency target `{}` is a Knowledge H2 without a direct `证明依赖` heading; \
                     it is not a selected theorem",
                    link.url
                ),
            )),
        }
    }
}

struct ClosureLoader<'a> {
    linker: &'a mut Linker,
    documents: BTreeMap<PathBuf, Arc<Snapshot>>,
    units: HashMap<(PathBuf, String), LoadedUnit>,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> ClosureLoader<'a> {
    fn load_unit(
        &mut self,
        snapshot: Arc<Snapshot>,
        unit_id: &str,
        depth: usize,
    ) -> Result<(), Failure> {
        let key = (snapshot.canonical_path.clone(), unit_id.to_string());
        if self.units.contains_key(&key) {
            return Ok(());
        }
        let limits = CatalogLimits::default();
        if depth > limits.depth {
            self.diagnostics.push(Diagnostic::error(
                codes::PROOF_BUDGET,
                format!("dependency chain is deeper than {} levels", limits.depth),
            ));
            return Ok(());
        }
        if self.units.len() >= limits.units {
            self.diagnostics.push(Diagnostic::error(
                codes::PROOF_BUDGET,
                format!("catalog contains more than {} proof units", limits.units),
            ));
            return Ok(());
        }
        let path = snapshot.canonical_path.clone();
        let module = snapshot.entry().clone();
        let extraction = self.linker.extraction(&module, &path);
        let proof_unit = match extraction.get(unit_id) {
            Some(Extraction::Unit(unit)) => unit.clone(),
            Some(Extraction::Invalid(diagnostic)) => {
                self.diagnostics.push(diagnostic.clone());
                return Ok(());
            }
            None => {
                self.diagnostics.push(Diagnostic::error(
                    codes::DOCUMENT_UNIT,
                    format!(
                        "unit `{unit_id}` is not a proof unit in `{}`",
                        module.relative_path
                    ),
                ));
                return Ok(());
            }
        };
        // Reserve the slot before recursing so cycles terminate.
        self.units.insert(
            key.clone(),
            LoadedUnit {
                snapshot: snapshot.clone(),
                module: module.clone(),
                proof_unit: proof_unit.clone(),
                dependencies: Vec::new(),
                diagnostics: Vec::new(),
            },
        );
        self.documents.insert(path.clone(), snapshot.clone());
        let mut resolved = Vec::new();
        let mut unit_diagnostics = Vec::new();
        for link in &proof_unit.dependencies.links {
            match self.linker.resolve_link(&path, &snapshot, &module, link) {
                Ok(dependency) => {
                    let dependency_key = dependency.target.snapshot().canonical_path.clone();
                    self.documents
                        .insert(dependency_key.clone(), dependency.target.snapshot().clone());
                    let recurse = match &dependency.target {
                        DependencyTarget::Theorem {
                            snapshot: target_snapshot,
                            unit_id: target_unit_id,
                            ..
                        } => Some((target_snapshot.clone(), target_unit_id.clone())),
                        DependencyTarget::Model { .. } => None,
                    };
                    resolved.push(dependency);
                    if let Some((target_snapshot, target_unit_id)) = recurse {
                        self.load_unit(target_snapshot, &target_unit_id, depth + 1)?;
                    }
                }
                Err(diagnostic) => {
                    self.diagnostics.push(diagnostic.clone());
                    unit_diagnostics.push(diagnostic);
                }
            }
        }
        if let Some(entry) = self.units.get_mut(&key) {
            entry.dependencies = resolved;
            entry.diagnostics = unit_diagnostics;
        }
        Ok(())
    }
}

fn visit(
    units: &HashMap<(PathBuf, String), LoadedUnit>,
    key: &(PathBuf, String),
    state: &mut HashMap<(PathBuf, String), u8>,
    order: &mut Vec<(PathBuf, String)>,
    stack: &mut Vec<(PathBuf, String)>,
    cycles: &mut Vec<Vec<String>>,
) {
    match state.get(key) {
        Some(2) => return,
        Some(1) => {
            // Cycle: report the concrete chain from the first occurrence.
            if let Some(position) = stack.iter().position(|candidate| candidate == key) {
                let mut chain: Vec<String> = stack[position..]
                    .iter()
                    .map(|(_, unit_id)| unit_id.clone())
                    .collect();
                chain.push(key.1.clone());
                if !cycles.contains(&chain) {
                    cycles.push(chain);
                }
            }
            return;
        }
        _ => {}
    }
    state.insert(key.clone(), 1);
    stack.push(key.clone());
    if let Some(unit) = units.get(key) {
        for dependency in &unit.dependencies {
            if let DependencyTarget::Theorem {
                snapshot, unit_id, ..
            } = &dependency.target
            {
                let child = (snapshot.canonical_path.clone(), unit_id.clone());
                visit(units, &child, state, order, stack, cycles);
            }
        }
    }
    stack.pop();
    state.insert(key.clone(), 2);
    order.push(key.clone());
}

fn link_error(link: &DependencyLink, code: &'static str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(code, message)
        .at(link.link_span)
        .with_hint(
            "fix the dependency link so it points at exactly one selected unit inside the root",
        )
}

/// Validate one package-relative candidate path from an Analysis reference.
pub fn validate_relative_path(path: &str) -> std::result::Result<(), String> {
    if path.is_empty() {
        return Err("link target path is empty".to_string());
    }
    if path.starts_with('/') || path.starts_with('\\') || path.contains('\\') {
        return Err(format!(
            "link target path `{path}` is absolute or uses a platform separator"
        ));
    }
    if let Some((before, _)) = path.split_once(':') {
        let scheme = before;
        if !scheme.contains('/')
            && (scheme.len() == 1
                || scheme
                    .chars()
                    .next()
                    .is_some_and(|first| first.is_ascii_alphabetic()))
        {
            return Err(format!(
                "link target path `{path}` uses an absolute, drive or URI prefix"
            ));
        }
    }
    if path.len() > 4096 {
        return Err("link target path is too long".to_string());
    }
    if path.contains('\0') {
        return Err("link target path contains a NUL byte".to_string());
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(format!(
                "link target path `{path}` contains an empty or traversal segment"
            ));
        }
    }
    Ok(())
}

/// Human-readable reference to a unit for diagnostics/reports.
pub fn display_unit(snapshot: &Snapshot, unit: &Unit) -> String {
    format!("{}#{}", snapshot.relative_path, unit.path.join("/"))
}

/// Source span of a unit's heading for diagnostics.
pub fn unit_span(unit: &Unit) -> Span {
    unit.heading_span.unwrap_or(unit.span)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_path_validation_rejects_unsafe_candidates() {
        assert!(validate_relative_path("algebra.mq.md").is_ok());
        assert!(validate_relative_path("sub/notes.mq.md").is_ok());
        assert!(validate_relative_path("../outside.mq.md").is_err());
        assert!(validate_relative_path("sub/../x.mq.md").is_err());
        assert!(validate_relative_path("./x.mq.md").is_err());
        assert!(validate_relative_path("a//b.mq.md").is_err());
        assert!(validate_relative_path("/etc/passwd").is_err());
        assert!(validate_relative_path("C:/x.mq.md").is_err());
        assert!(validate_relative_path("x\\y.mq.md").is_err());
        assert!(validate_relative_path("x\u{0}y").is_err());
    }
}
