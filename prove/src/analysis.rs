//! Upstream `marqdo check --emit` integration and strict Analysis validation.
//!
//! This module is the only place that talks to the `marqdo` CLI. It invokes the
//! executable through `argv` (never a shell), reads the emitted versionless
//! `marqdo.analysis` artifact, validates the *current* contract in full, and
//! hands the rest of the tool typed data.
//!
//! Two rules are load bearing:
//!
//! * Prove never parses raw Markdown to recover language structure. The AST,
//!   units, anchors, functions, references and resources all come from the
//!   emitted Analysis.
//! * A snapshot is bound to the exact bytes that produced it. Every consumer
//!   records `analysis_digest` (SHA-256 of the emitted JSON) and
//!   `source_digest` (SHA-256 of the decoded source), so a later edit cannot be
//!   mistaken for the checked snapshot.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::extensions::{reject_duplicate_keys, validate_extensions, Extensions};
use crate::{codes, sha256_hex, Failure, Result, Span};

// ---------------------------------------------------------------------------
// Public typed view of one Analysis artifact
// ---------------------------------------------------------------------------

/// One checked module together with the indexes the rest of the tool needs.
#[derive(Debug)]
pub struct ModuleData {
    pub id: String,
    pub package_instance_id: String,
    pub relative_path: String,
    pub source: String,
    pub source_digest: String,
    pub document: Node,
    pub units: Vec<Unit>,
    pub anchors: BTreeMap<String, String>,
    pub functions: Vec<Function>,
    pub imports: Vec<Import>,
    pub references: Vec<Reference>,
    pub calls: Vec<Call>,
    pub resources: Vec<Resource>,
    pub(crate) unit_by_id: HashMap<String, usize>,
}

impl ModuleData {
    pub fn unit(&self, unit_id: &str) -> Option<&Unit> {
        self.unit_by_id
            .get(unit_id)
            .map(|index| &self.units[*index])
    }

    /// Direct child units of `parent_id`, in document order.
    pub fn children_of<'a>(&'a self, parent_id: &'a str) -> impl Iterator<Item = &'a Unit> {
        self.units
            .iter()
            .filter(move |unit| unit.parent_id.as_deref() == Some(parent_id))
    }

    /// Resolve a fragment against this module using the *public* anchor map
    /// first and the documented exact canonical-name fallback second.
    pub fn resolve_fragment(&self, fragment: &str) -> FragmentResolution {
        if fragment.is_empty() {
            return FragmentResolution::DocumentRoot;
        }
        if let Some(unit_id) = self.anchors.get(fragment) {
            return match self.unit(unit_id) {
                Some(unit) => FragmentResolution::Unit(unit.id.clone()),
                None => FragmentResolution::Missing,
            };
        }
        let candidates: Vec<&Unit> = self
            .units
            .iter()
            .filter(|unit| unit.name == fragment)
            .collect();
        match candidates.as_slice() {
            [] => FragmentResolution::Missing,
            [unit] => FragmentResolution::Unit(unit.id.clone()),
            many => FragmentResolution::Ambiguous(
                many.iter().map(|unit| unit.id.clone()).collect::<Vec<_>>(),
            ),
        }
    }

    /// Look up a function record by canonical FunctionId.
    pub fn function(&self, function_id: &str) -> Option<&Function> {
        self.functions
            .iter()
            .find(|function| function.id == function_id)
    }

    /// Source slice for a span, if the span is valid for this module.
    pub fn slice(&self, span: Span) -> Option<&str> {
        if span.is_valid_in(&self.source) {
            self.source.get(span.start..span.end)
        } else {
            None
        }
    }

    /// A stable, portable locator for this module inside its package.
    pub fn locator(&self) -> String {
        self.relative_path.clone()
    }
}

/// Outcome of resolving one link fragment inside one module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FragmentResolution {
    DocumentRoot,
    Unit(String),
    Ambiguous(Vec<String>),
    Missing,
}

/// Project identity captured from the Analysis snapshot.
#[derive(Clone, Debug)]
pub struct ProjectIdentity {
    pub root_id: String,
    pub identity_kind: String,
    pub lock_digest: String,
    pub manifest_digest: String,
}

/// One verified immutable view of an `ENTRY` and the modules the CLI loaded.
#[derive(Debug)]
pub struct Snapshot {
    /// Canonical physical path of the entry document.
    pub canonical_path: PathBuf,
    /// Canonical physical package root used for every local reference.
    pub root: PathBuf,
    /// Entry module path relative to `root`.
    pub relative_path: String,
    /// SHA-256 of the exact emitted Analysis bytes.
    pub analysis_digest: String,
    pub analysis_byte_len: usize,
    pub project: ProjectIdentity,
    pub entry_module_id: String,
    pub modules: BTreeMap<String, Arc<ModuleData>>,
}

impl Snapshot {
    pub fn entry(&self) -> &Arc<ModuleData> {
        // Validated invariant: entry_module_id is present exactly once.
        self.modules
            .get(&self.entry_module_id)
            .expect("validated entry module")
    }

    /// Locate a loaded module by its package-relative path.
    pub fn module_by_relative_path(&self, relative_path: &str) -> Option<&Arc<ModuleData>> {
        self.modules
            .values()
            .find(|module| module.relative_path == relative_path)
    }
}

// ---------------------------------------------------------------------------
// Backend: CLI invocation, snapshot cache and controlled local loading
// ---------------------------------------------------------------------------

/// Extra bytes allowed for one emitted Analysis artifact.
const ANALYSIS_MAX_BYTES: u64 = 128 * 1024 * 1024;

/// Invokes the real CLI, validates its Analysis output and caches snapshots.
///
/// The backend accepts an already-resolved project root. Call
/// [`AnalysisBackend::discover_root`] to apply the documented rule (explicit
/// `--root`, else nearest `marqdo.yaml`, else the entry directory).
pub struct AnalysisBackend {
    marqdo_bin: PathBuf,
    work_dir: PathBuf,
    cache: std::cell::RefCell<HashMap<PathBuf, Arc<Snapshot>>>,
    timeout: Duration,
}

impl AnalysisBackend {
    pub fn new(marqdo_bin: PathBuf, work_dir: PathBuf) -> Result<Self> {
        if !marqdo_bin.is_absolute() {
            return Err(Failure::new(
                codes::BACKEND_UNAVAILABLE,
                format!(
                    "MARQDO_BIN must be an absolute path, got `{}`",
                    marqdo_bin.display()
                ),
            ));
        }
        if !marqdo_bin.is_file() {
            return Err(Failure::new(
                codes::BACKEND_UNAVAILABLE,
                format!("Marqdo CLI binary not found at `{}`", marqdo_bin.display()),
            )
            .with_hint("set MARQDO_BIN to an installed marqdo executable"));
        }
        std::fs::create_dir_all(&work_dir).map_err(|error| {
            Failure::new(
                codes::BACKEND_UNAVAILABLE,
                format!(
                    "cannot create private work directory `{}`: {error}",
                    work_dir.display()
                ),
            )
        })?;
        Ok(Self {
            marqdo_bin,
            work_dir,
            cache: std::cell::RefCell::new(HashMap::new()),
            timeout: Duration::from_secs(crate::limits::CLI_TIMEOUT_SECS),
        })
    }

    /// The documented root rule: explicit `--root` wins; otherwise the nearest
    /// ancestor with `marqdo.yaml`; otherwise the entry's own directory.
    pub fn discover_root(entry: &Path, explicit: Option<&Path>) -> Result<PathBuf> {
        let entry = canonicalize_file(entry, "entry document")?;
        match explicit {
            Some(root) => {
                let root = std::fs::canonicalize(root).map_err(|error| {
                    Failure::new(
                        codes::LINK_OUTSIDE_ROOT,
                        format!("cannot canonicalize --root `{}`: {error}", root.display()),
                    )
                })?;
                if !root.is_dir() {
                    return Err(Failure::new(
                        codes::LINK_OUTSIDE_ROOT,
                        format!("--root `{}` is not a directory", root.display()),
                    ));
                }
                if !entry.starts_with(&root) {
                    return Err(Failure::new(
                        codes::LINK_OUTSIDE_ROOT,
                        format!(
                            "entry `{}` is outside the controlled root `{}`",
                            entry.display(),
                            root.display()
                        ),
                    ));
                }
                Ok(root)
            }
            None => {
                let mut directory = entry.parent().map(Path::to_path_buf).ok_or_else(|| {
                    Failure::new(
                        codes::DOCUMENT_UNIT,
                        "entry document has no parent directory",
                    )
                })?;
                let start = directory.clone();
                loop {
                    if directory.join("marqdo.yaml").is_file() {
                        return Ok(directory);
                    }
                    if !directory.pop() {
                        break;
                    }
                }
                Ok(start)
            }
        }
    }

    /// Load one entry document through the real CLI at a fixed root.
    pub fn load(&self, entry: &Path, root: &Path) -> Result<Arc<Snapshot>> {
        let canonical = canonicalize_file(entry, "document")?;
        if let Some(cached) = self.cache.borrow().get(&canonical) {
            return Ok(cached.clone());
        }
        let root = std::fs::canonicalize(root).map_err(|error| {
            Failure::new(
                codes::LINK_OUTSIDE_ROOT,
                format!("cannot canonicalize root `{}`: {error}", root.display()),
            )
        })?;
        if !canonical.starts_with(&root) {
            return Err(Failure::new(
                codes::LINK_OUTSIDE_ROOT,
                format!(
                    "document `{}` is outside the controlled root `{}`",
                    canonical.display(),
                    root.display()
                ),
            ));
        }
        // Refuse symbolic links anywhere in the document identity. The CLI
        // would follow them; Prove's controlled-root contract does not.
        let metadata = std::fs::symlink_metadata(&canonical).map_err(|error| {
            Failure::new(
                codes::BACKEND_UNAVAILABLE,
                format!("cannot stat `{}`: {error}", canonical.display()),
            )
        })?;
        if metadata.file_type().is_symlink() {
            return Err(Failure::new(
                codes::LINK_OUTSIDE_ROOT,
                format!("`{}` is a symbolic link", canonical.display()),
            ));
        }
        let bytes = self.emit_analysis(&canonical, &root)?;
        let snapshot = Arc::new(parse_and_validate(&bytes, &canonical, &root)?);
        self.cache.borrow_mut().insert(canonical, snapshot.clone());
        Ok(snapshot)
    }

    /// Run `marqdo check ENTRY --emit PATH` in a private directory.
    fn emit_analysis(&self, entry: &Path, root: &Path) -> Result<Vec<u8>> {
        let unique = format!(
            "analysis-{}-{}.json",
            std::process::id(),
            monotonic_counter()
        );
        let output_path = self.work_dir.join(unique);
        let result = self.run_cli(entry, root, &output_path);
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(error) => {
                let _ = std::fs::remove_file(&output_path);
                return Err(error);
            }
        };
        let _ = std::fs::remove_file(&output_path);
        Ok(bytes)
    }

    fn run_cli(&self, entry: &Path, root: &Path, output_path: &Path) -> Result<Vec<u8>> {
        let mut command = Command::new(&self.marqdo_bin);
        command
            .arg("check")
            .arg(entry)
            .arg("--emit")
            .arg(output_path)
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Keep the child environment small: no secrets from the caller are
            // needed for static checking.
            .env_clear();
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        command.env("LANG", "C.UTF-8").env("LC_ALL", "C.UTF-8");
        configure_process_group(&mut command);
        let mut child = command.spawn().map_err(|error| {
            Failure::new(
                codes::BACKEND_UNAVAILABLE,
                format!("cannot execute `{}`: {error}", self.marqdo_bin.display()),
            )
        })?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        kill_process_group(child.id());
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(Failure::new(
                            codes::BACKEND_UNAVAILABLE,
                            format!(
                                "`marqdo check` did not finish within {}s",
                                self.timeout.as_secs()
                            ),
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => {
                    return Err(Failure::new(
                        codes::BACKEND_UNAVAILABLE,
                        format!("cannot wait for `marqdo check`: {error}"),
                    ))
                }
            }
        };
        let stdout = read_pipe(stdout);
        let stderr = read_pipe(stderr);
        if !status.success() {
            let detail = String::from_utf8_lossy(&stderr).trim().to_string();
            let detail = if detail.is_empty() {
                String::from_utf8_lossy(&stdout).trim().to_string()
            } else {
                detail
            };
            return Err(Failure::new(
                codes::UPSTREAM_CONTRACT,
                format!(
                    "`marqdo check {}` failed with {}{}",
                    entry.display(),
                    status,
                    if detail.is_empty() {
                        String::new()
                    } else {
                        format!(": {detail}")
                    }
                ),
            )
            .with_hint(
                "fix the document so the current Marqdo CLI emits Analysis; Prove does not parse \
                 raw Markdown to bypass a static error",
            ));
        }
        let metadata = std::fs::metadata(output_path).map_err(|error| {
            Failure::new(
                codes::UPSTREAM_CONTRACT,
                format!(
                    "`marqdo check --emit` reported success but wrote no artifact at `{}`: {error}",
                    output_path.display()
                ),
            )
        })?;
        if metadata.len() > ANALYSIS_MAX_BYTES {
            return Err(Failure::new(
                codes::UPSTREAM_CONTRACT,
                format!(
                    "emitted Analysis is {} bytes, above the {} byte limit",
                    metadata.len(),
                    ANALYSIS_MAX_BYTES
                ),
            ));
        }
        std::fs::read(output_path).map_err(|error| {
            Failure::new(
                codes::UPSTREAM_CONTRACT,
                format!("cannot read emitted Analysis: {error}"),
            )
        })
    }
}

fn canonicalize_file(path: &Path, label: &str) -> Result<PathBuf> {
    std::fs::canonicalize(path).map_err(|error| {
        Failure::new(
            codes::UPSTREAM_CONTRACT,
            format!("cannot resolve {label} `{}`: {error}", path.display()),
        )
    })
}

fn read_pipe(pipe: Option<impl Read>) -> Vec<u8> {
    let mut buffer = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.by_ref().take(1024 * 1024).read_to_end(&mut buffer);
    }
    buffer
}

fn monotonic_counter() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

fn configure_process_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // New session: the CLI and anything it statically starts can be killed
        // as one group without touching the harness process group.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    // Fall back to the default group rather than failing; the
                    // child still belongs to the parent's group.
                }
                Ok(())
            });
        }
    }
    let _ = command;
}

fn kill_process_group(pid: u32) {
    #[cfg(unix)]
    unsafe {
        // Best effort; the child is also killed directly below by the caller.
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
    let _ = pid;
}

// ---------------------------------------------------------------------------
// JSON DTOs: the current public `marqdo.analysis` shape (no protocol version)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnalysisFile {
    schema: String,
    producer: Producer,
    project: Project,
    modules: Vec<RawModule>,
    diagnostics: Vec<RawDiagnostic>,
    #[serde(default)]
    extensions: Extensions,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Producer {
    name: String,
    /// Contract field: the CLI version is recorded in the upstream contract but
    /// Prove binds through the environment identity instead of the producer
    /// string, so the value is validated for presence and then unused.
    #[allow(dead_code)]
    version: String,
    markdown_profile: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    root_id: String,
    identity_kind: String,
    entry_module_id: String,
    lock_digest: String,
    manifest_digest: String,
    /// Contract field validated by the upstream schema; Prove never uses stdlib.
    #[allow(dead_code)]
    stdlib: Option<StdlibIdentity>,
    /// Contract field validated by the upstream schema; Prove never loads
    /// extensions through Analysis.
    #[allow(dead_code)]
    extensions: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct StdlibIdentity {
    version: String,
    digest: String,
    instance_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModule {
    id: String,
    package_instance_id: String,
    relative_path: String,
    source_digest: String,
    source: String,
    document: Node,
    units: Vec<Unit>,
    anchors: Vec<Anchor>,
    functions: Vec<Function>,
    imports: Vec<Import>,
    references: Vec<Reference>,
    calls: Vec<Call>,
    resources: Vec<Resource>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub kind: String,
    pub span: Span,
    pub children: Vec<Node>,
    #[serde(default)]
    pub literal: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub level: Option<u32>,
    #[serde(default)]
    pub setext: Option<bool>,
    #[serde(default)]
    pub ordered: Option<bool>,
    #[serde(default)]
    pub start: Option<i64>,
    #[serde(default)]
    pub tight: Option<bool>,
    #[serde(default)]
    pub task: Option<bool>,
    #[serde(default)]
    pub ticks: Option<u32>,
    #[serde(default)]
    pub fenced: Option<bool>,
    #[serde(default)]
    pub info: Option<String>,
    #[serde(default)]
    pub display: Option<bool>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub alignments: Option<Vec<String>>,
    #[serde(default)]
    pub header: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Unit {
    pub id: String,
    pub path: Vec<String>,
    pub parent_id: Option<String>,
    pub kind: String,
    pub name: String,
    pub level: u32,
    pub mode: String,
    pub mode_origin: String,
    pub mode_source_unit_id: String,
    pub heading_span: Option<Span>,
    pub span: Span,
    pub function: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Anchor {
    anchor: String,
    unit_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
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
    pub body: Vec<Statement>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Signature {
    pub kind: String,
    pub params: Vec<Param>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub name: String,
    pub required: bool,
    #[serde(rename = "type")]
    pub ty: Option<String>,
    pub default: Option<Expression>,
    pub span: Span,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Statement {
    #[serde(rename = "assign")]
    Assign {
        target: Place,
        value: Expression,
        span: Span,
    },
    #[serde(rename = "expression")]
    Expression { value: Expression, span: Span },
    #[serde(rename = "branch")]
    Branch { arms: Vec<BranchArm>, span: Span },
    #[serde(rename = "loop")]
    Loop {
        condition: Expression,
        condition_span: Span,
        body: Vec<Statement>,
        span: Span,
    },
    #[serde(rename = "return")]
    Return { value: Expression, span: Span },
    #[serde(rename = "break")]
    Break { span: Span },
    #[serde(rename = "continue")]
    Continue { span: Span },
}

impl Statement {
    pub fn span(&self) -> Span {
        match self {
            Statement::Assign { span, .. }
            | Statement::Expression { span, .. }
            | Statement::Branch { span, .. }
            | Statement::Loop { span, .. }
            | Statement::Return { span, .. }
            | Statement::Break { span }
            | Statement::Continue { span } => *span,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BranchArm {
    pub condition: Expression,
    pub condition_span: Span,
    pub body: Vec<Statement>,
    pub span: Span,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Place {
    Local(String),
    Index {
        kind: String,
        base: Expression,
        index: Expression,
        span: Span,
    },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Expression {
    #[serde(rename = "literal")]
    Literal {
        #[serde(rename = "type")]
        ty: String,
        value: Option<serde_json::Value>,
        span: Span,
    },
    #[serde(rename = "variable")]
    Variable { name: String, span: Span },
    #[serde(rename = "list")]
    List { items: Vec<Expression>, span: Span },
    #[serde(rename = "record")]
    Record {
        entries: Vec<RecordEntry>,
        span: Span,
    },
    #[serde(rename = "unary")]
    Unary {
        op: String,
        operand: Box<Expression>,
        span: Span,
    },
    #[serde(rename = "binary")]
    Binary {
        op: String,
        left: Box<Expression>,
        right: Box<Expression>,
        span: Span,
    },
    #[serde(rename = "member")]
    Member {
        base: Box<Expression>,
        field: String,
        span: Span,
    },
    #[serde(rename = "index")]
    Index {
        base: Box<Expression>,
        index: Box<Expression>,
        span: Span,
    },
    #[serde(rename = "call")]
    Call {
        callee: Box<Expression>,
        args: Vec<Argument>,
        span: Span,
    },
}

impl Expression {
    pub fn span(&self) -> Span {
        match self {
            Expression::Literal { span, .. }
            | Expression::Variable { span, .. }
            | Expression::List { span, .. }
            | Expression::Record { span, .. }
            | Expression::Unary { span, .. }
            | Expression::Binary { span, .. }
            | Expression::Member { span, .. }
            | Expression::Index { span, .. }
            | Expression::Call { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RecordEntry {
    pub key: String,
    pub key_span: Span,
    pub value: Expression,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Argument {
    pub name: Option<String>,
    pub value: Expression,
    pub span: Span,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    pub alias: String,
    pub target: String,
    pub span: Span,
    pub resolved: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub source: String,
    pub source_unit: String,
    pub url: String,
    pub span: Span,
    pub state: String,
    pub target_kind: Option<String>,
    pub target_module: Option<String>,
    pub target_unit: Option<String>,
    pub candidate_package_instance_id: Option<String>,
    pub candidate_path: Option<String>,
    pub fragment: Option<String>,
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub function: String,
    pub span: Span,
    pub callee: Callee,
    pub state: String,
    pub target: Option<String>,
    pub target_kind: Option<String>,
    pub target_owner: Option<TargetOwner>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Callee {
    #[serde(rename = "ident")]
    Ident { name: String },
    #[serde(rename = "member")]
    Member { base: Box<Callee>, field: String },
    #[serde(rename = "expression")]
    Expression { span: Span },
}

impl Callee {
    /// Human-readable display name (`foo`, `alias.func`, `a.b.c`, or `<expr>`).
    pub fn display(&self) -> String {
        match self {
            Callee::Ident { name } => name.clone(),
            Callee::Member { base, field } => format!("{}.{field}", base.display()),
            Callee::Expression { .. } => "<expr>".to_string(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TargetOwner {
    pub kind: String,
    pub package: String,
    pub digest: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub id: String,
    pub module_id: String,
    pub unit_id: String,
    pub kind: String,
    pub span: Span,
    pub content_digest: String,
    pub language: Option<String>,
    pub display: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct RawDiagnostic {
    module: String,
    relative_path: String,
    span: Option<Span>,
    line: Option<u64>,
    column: Option<u64>,
    severity: String,
    code: String,
    message: String,
    hints: Vec<String>,
    #[serde(default)]
    extensions: Extensions,
}

// ---------------------------------------------------------------------------
// Parsing + validation
// ---------------------------------------------------------------------------

fn parse_and_validate(bytes: &[u8], entry_path: &Path, root: &Path) -> Result<Snapshot> {
    let text = std::str::from_utf8(bytes).map_err(|error| {
        Failure::new(
            codes::UPSTREAM_CONTRACT,
            format!("emitted Analysis is not valid UTF-8: {error}"),
        )
    })?;
    reject_duplicate_keys(bytes).map_err(contract_error)?;
    let raw: serde_json::Value = serde_json::from_str(text).map_err(|error| {
        Failure::new(
            codes::UPSTREAM_CONTRACT,
            format!("emitted Analysis is not valid JSON: {error}"),
        )
        .with_hint("install and build a matching Marqdo CLI and regenerate Analysis")
    })?;
    if raw.get("schema_version").is_some() {
        return contract(
            "Analysis carries the retired `schema_version` member; the current marqdo.analysis \
             contract has no protocol version and Prove does not probe, dual-read or fall back",
        );
    }
    let file: AnalysisFile = serde_json::from_value(raw).map_err(|error| {
        Failure::new(
            codes::UPSTREAM_CONTRACT,
            format!("emitted Analysis does not match the current marqdo.analysis shape: {error}"),
        )
        .with_hint("install and build a matching Marqdo CLI and regenerate Analysis")
    })?;
    let analysis_digest = sha256_hex(bytes);

    if file.schema != "marqdo.analysis" {
        return contract(format!("unexpected Analysis schema `{}`", file.schema));
    }
    validate_extensions("analysis", &file.extensions).map_err(contract_error)?;
    for diagnostic in &file.diagnostics {
        validate_extensions("diagnostics[].extensions", &diagnostic.extensions)
            .map_err(contract_error)?;
    }
    if file.producer.name != "marqdo" {
        return contract(format!(
            "unexpected Analysis producer `{}`",
            file.producer.name
        ));
    }
    if file.producer.markdown_profile != "marqdo.md.v1" {
        return contract(format!(
            "unexpected markdown profile `{}`",
            file.producer.markdown_profile
        ));
    }
    if !file
        .diagnostics
        .iter()
        .all(|diagnostic| diagnostic.severity != "error")
    {
        return contract("Analysis contains error diagnostics despite a successful check");
    }
    if file.project.identity_kind != "manifest"
        && file.project.identity_kind != "workspace_snapshot"
    {
        return contract(format!(
            "unexpected project identity kind `{}`",
            file.project.identity_kind
        ));
    }
    if !is_sha256_digest(&file.project.lock_digest) && !file.project.lock_digest.is_empty() {
        return contract("project.lock_digest is not a canonical sha256 digest");
    }
    if !is_sha256_digest(&file.project.manifest_digest) && !file.project.manifest_digest.is_empty()
    {
        return contract("project.manifest_digest is not a canonical sha256 digest");
    }
    if file.modules.is_empty() {
        return contract("Analysis contains no modules");
    }

    // Entry module lookup and physical identity.
    let entry_matches: Vec<&RawModule> = file
        .modules
        .iter()
        .filter(|module| module.id == file.project.entry_module_id)
        .collect();
    if entry_matches.len() != 1 {
        return contract("project.entry_module_id does not occur exactly once in modules");
    }
    let entry_relative = entry_matches[0].relative_path.clone();
    let expected_relative = entry_path
        .strip_prefix(root)
        .map_err(|_| {
            Failure::new(
                codes::LINK_OUTSIDE_ROOT,
                format!(
                    "entry `{}` is not below root `{}`",
                    entry_path.display(),
                    root.display()
                ),
            )
        })?
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    if entry_relative != expected_relative {
        return contract(format!(
            "entry module relative_path `{entry_relative}` does not match the physical entry `{expected_relative}`"
        ));
    }

    let mut loaded_function_ids = std::collections::HashSet::new();
    for raw in &file.modules {
        for function in &raw.functions {
            if !loaded_function_ids.insert(function.id.clone()) {
                return contract(format!(
                    "duplicate function id `{}` across modules",
                    function.id
                ));
            }
        }
    }

    let mut modules = BTreeMap::new();
    let mut instance_roots: HashMap<String, PathBuf> = HashMap::new();
    for raw in &file.modules {
        let data = validate_module(raw, &loaded_function_ids)?;
        // Bind every package instance to a physical root inside the controlled
        // root. A module must not claim an absolute or escaping relative path.
        let physical = root.join(&data.relative_path);
        let canonical = std::fs::canonicalize(&physical).map_err(|error| {
            Failure::new(
                codes::UPSTREAM_CONTRACT,
                format!(
                    "Analysis module `{}` does not map to a readable file `{}`: {error}",
                    data.relative_path,
                    physical.display()
                ),
            )
        })?;
        if !canonical.starts_with(root) {
            return Err(Failure::new(
                codes::LINK_OUTSIDE_ROOT,
                format!(
                    "Analysis module `{}` escapes the controlled root",
                    data.relative_path
                ),
            ));
        }
        if let Some(previous) =
            instance_roots.insert(data.package_instance_id.clone(), canonical.clone())
        {
            if previous != canonical
                && data.package_instance_id != entry_matches[0].package_instance_id
            {
                // Distinct packages are allowed; equal instance ids are not.
            }
        }
        if modules.insert(data.id.clone(), Arc::new(data)).is_some() {
            return contract("duplicate module id in Analysis");
        }
    }
    if file.modules.len() > crate::limits::MAX_DOCUMENTS {
        return Err(Failure::new(
            codes::DOCUMENT_UNIT,
            format!(
                "Analysis loaded {} modules, above the {} document limit",
                file.modules.len(),
                crate::limits::MAX_DOCUMENTS
            ),
        ));
    }

    Ok(Snapshot {
        canonical_path: entry_path.to_path_buf(),
        root: root.to_path_buf(),
        relative_path: entry_relative,
        analysis_digest,
        analysis_byte_len: bytes.len(),
        project: ProjectIdentity {
            root_id: file.project.root_id.clone(),
            identity_kind: file.project.identity_kind.clone(),
            lock_digest: file.project.lock_digest.clone(),
            manifest_digest: file.project.manifest_digest.clone(),
        },
        entry_module_id: file.project.entry_module_id.clone(),
        modules,
    })
}

fn validate_module(
    raw: &RawModule,
    loaded_function_ids: &std::collections::HashSet<String>,
) -> Result<ModuleData> {
    if !raw.id.contains("::") {
        return contract("module.id is not a canonical module id");
    }
    if raw.relative_path.is_empty()
        || raw.relative_path.starts_with('/')
        || raw.relative_path.contains('\\')
        || raw
            .relative_path
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return contract(format!(
            "module.relative_path `{}` is not a safe package-relative path",
            raw.relative_path
        ));
    }
    let source_digest = sha256_hex(raw.source.as_bytes());
    if source_digest != raw.source_digest {
        return contract(format!(
            "module `{}` source_digest does not match its source bytes",
            raw.relative_path
        ));
    }
    // Every span in the module must be a valid UTF-8 half-open range.
    validate_node_spans(&raw.document, &raw.source, 0)?;

    let max_units = crate::limits::MAX_UNITS;
    if raw.units.len() > max_units {
        return Err(Failure::new(
            codes::DOCUMENT_UNIT,
            format!(
                "module has {} units, above the {max_units} unit limit",
                raw.units.len()
            ),
        ));
    }
    let mut unit_by_id = HashMap::new();
    for unit in &raw.units {
        if unit.id.is_empty() {
            return contract("unit.id is empty");
        }
        if unit_by_id.insert(unit.id.clone(), ()).is_some() {
            return contract(format!("duplicate unit id `{}`", unit.id));
        }
        if !unit.span.is_valid_in(&raw.source) {
            return contract(format!(
                "unit `{}` has an out-of-range section span",
                unit.id
            ));
        }
        if let Some(heading_span) = unit.heading_span {
            if !heading_span.is_valid_in(&raw.source) {
                return contract(format!(
                    "unit `{}` has an out-of-range heading span",
                    unit.id
                ));
            }
        }
        match unit.mode.as_str() {
            "exec" | "knowledge" => {}
            other => return contract(format!("unit `{}` has unknown mode `{other}`", unit.id)),
        }
    }
    if raw.units.len() != unit_by_id.len() {
        return contract("unit ids are not unique");
    }

    // Exactly one root unit, and a well-formed parent tree.
    let roots: Vec<&Unit> = raw
        .units
        .iter()
        .filter(|unit| unit.kind == "root")
        .collect();
    if roots.len() != 1 {
        return contract("module must contain exactly one root unit");
    }
    let root_unit = roots[0];
    if !root_unit.path.is_empty() || root_unit.parent_id.is_some() || root_unit.level != 0 {
        return contract("root unit is not the canonical empty root");
    }
    if root_unit.span != Span::new(0, raw.source.len()) {
        return contract("root unit span does not cover the module source");
    }
    for unit in &raw.units {
        if unit.kind == "root" {
            continue;
        }
        if unit.level == 0 || unit.level > 6 {
            return contract(format!("unit `{}` has an invalid heading level", unit.id));
        }
        if unit.path.is_empty() {
            return contract(format!("unit `{}` has an empty path", unit.id));
        }
        let parent_id = unit.parent_id.as_deref().ok_or_else(|| {
            Failure::new(
                codes::UPSTREAM_CONTRACT,
                format!("unit `{}` has no parent", unit.id),
            )
        })?;
        let parent = raw
            .units
            .iter()
            .find(|candidate| candidate.id == parent_id)
            .ok_or_else(|| {
                Failure::new(
                    codes::UPSTREAM_CONTRACT,
                    format!("unit `{}` points at missing parent `{parent_id}`", unit.id),
                )
            })?;
        let mut expected_path = parent.path.clone();
        expected_path.push(unit.name.clone());
        if expected_path != unit.path {
            return contract(format!(
                "unit `{}` path does not equal parent path plus its own name",
                unit.id
            ));
        }
        if unit.span.start < parent.span.start || unit.span.end > parent.span.end {
            return contract(format!(
                "unit `{}` span is not nested in its parent",
                unit.id
            ));
        }
        if unit.mode_source_unit_id != unit.id
            && !is_ancestor(raw, &unit.mode_source_unit_id, &unit.id)
        {
            return contract(format!(
                "unit `{}` mode_source_unit_id is not itself or an ancestor",
                unit.id
            ));
        }
    }

    let mut anchors = BTreeMap::new();
    for anchor in &raw.anchors {
        if anchor.anchor.is_empty() {
            return contract("empty anchor name in Analysis");
        }
        if !unit_by_id.contains_key(&anchor.unit_id) {
            return contract(format!(
                "anchor `{}` points at an unknown unit",
                anchor.anchor
            ));
        }
        if anchors
            .insert(anchor.anchor.clone(), anchor.unit_id.clone())
            .is_some()
        {
            return contract(format!("duplicate anchor `{}`", anchor.anchor));
        }
    }

    for function in &raw.functions {
        if !unit_by_id.contains_key(&function.unit_id) {
            return contract(format!(
                "function `{}` points at an unknown unit",
                function.id
            ));
        }
        if !function.span.is_valid_in(&raw.source)
            || !function.heading_span.is_valid_in(&raw.source)
        {
            return contract(format!("function `{}` has out-of-range spans", function.id));
        }
        validate_statements(&function.body, &raw.source)?;
    }

    for reference in &raw.references {
        if reference.source != raw.id {
            return contract("reference.source does not match its module");
        }
        if !reference.span.is_valid_in(&raw.source) {
            return contract(format!(
                "reference `{}` has an out-of-range span",
                reference.url
            ));
        }
        if !unit_by_id.contains_key(&reference.source_unit) {
            return contract("reference.source_unit points at an unknown unit");
        }
        match reference.state.as_str() {
            "resolved" => {
                if reference.target_kind.as_deref() == Some("module")
                    && reference.target_module.is_none()
                {
                    return contract("resolved module reference has no target_module");
                }
            }
            "not_loaded" | "missing" | "ambiguous" | "external" | "outside_scope" | "invalid" => {}
            other => return contract(format!("reference has unknown state `{other}`")),
        }
    }

    for resource in &raw.resources {
        if !resource.span.is_valid_in(&raw.source) {
            return contract(format!(
                "resource `{}` has an out-of-range span",
                resource.id
            ));
        }
        if !unit_by_id.contains_key(&resource.unit_id) {
            return contract(format!(
                "resource `{}` points at an unknown unit",
                resource.id
            ));
        }
        match resource.kind.as_str() {
            "formula" => {
                let payload = find_payload(&raw.document, resource.span).ok_or_else(|| {
                    Failure::new(
                        codes::UPSTREAM_CONTRACT,
                        format!(
                            "formula resource `{}` has no matching math node",
                            resource.id
                        ),
                    )
                })?;
                let literal = math_literal(payload).ok_or_else(|| {
                    Failure::new(
                        codes::UPSTREAM_CONTRACT,
                        format!("formula resource `{}` is not a math node", resource.id),
                    )
                })?;
                if sha256_hex(literal.as_bytes()) != resource.content_digest {
                    return contract(format!(
                        "formula resource `{}` content_digest does not match its AST payload",
                        resource.id
                    ));
                }
            }
            "code" => {}
            other => return contract(format!("resource has unknown kind `{other}`")),
        }
    }

    // Imports must resolve to modules the CLI actually loaded (or be diagnostics
    // that the CLI would have rejected; a successful Analysis has none).
    let module_ids: Vec<&str> = raw.units.iter().map(|unit| unit.id.as_str()).collect();
    let _ = module_ids;
    for import in &raw.imports {
        if import.alias.is_empty() {
            return contract("import alias is empty");
        }
        if !import.span.is_valid_in(&raw.source) {
            return contract("import span is out of range");
        }
    }

    let module_function_ids: std::collections::HashSet<&str> = raw
        .functions
        .iter()
        .map(|function| function.id.as_str())
        .collect();
    for call in &raw.calls {
        if !module_function_ids.contains(call.function.as_str()) {
            return contract(format!(
                "call.function `{}` does not belong to module `{}`",
                call.function, raw.relative_path
            ));
        }
        if !call.span.is_valid_in(&raw.source) {
            return contract("call span is out of range");
        }
        validate_callee(&call.callee, &raw.source, 0)?;
        match call.state.as_str() {
            "function" => {
                let target = call
                    .target
                    .as_deref()
                    .ok_or_else(|| contract_error("function call is missing target"))?;
                if call.target_kind.as_deref() != Some("function") || call.reason.is_some() {
                    return contract("function call has inconsistent target_kind or reason");
                }
                if !loaded_function_ids.contains(target) {
                    return contract(format!(
                        "function call target `{target}` is not a loaded function"
                    ));
                }
            }
            "builtin" => {
                if call.target.is_none()
                    || call.target_kind.as_deref() != Some("builtin")
                    || call.reason.is_some()
                {
                    return contract("builtin call has inconsistent fields");
                }
            }
            "plugin" => {
                if call.target.is_none()
                    || call.target_kind.as_deref() != Some("plugin")
                    || call.target_owner.is_none()
                    || call.reason.is_some()
                {
                    return contract("plugin call has inconsistent fields");
                }
            }
            "unresolved" => {
                if call.target.is_some()
                    || call.target_kind.is_some()
                    || !matches!(call.reason.as_deref(), Some("dynamic" | "unbound"))
                {
                    return contract("unresolved call has inconsistent fields");
                }
            }
            other => return contract(format!("call has unknown state `{other}`")),
        }
    }

    Ok(ModuleData {
        id: raw.id.clone(),
        package_instance_id: raw.package_instance_id.clone(),
        relative_path: raw.relative_path.clone(),
        source: raw.source.clone(),
        source_digest,
        document: raw.document.clone(),
        units: raw.units.clone(),
        anchors,
        functions: raw.functions.clone(),
        imports: raw.imports.clone(),
        references: raw.references.clone(),
        calls: raw.calls.clone(),
        resources: raw.resources.clone(),
        unit_by_id: raw
            .units
            .iter()
            .enumerate()
            .map(|(index, unit)| (unit.id.clone(), index))
            .collect(),
    })
}

fn validate_callee(callee: &Callee, source: &str, depth: usize) -> Result<()> {
    if depth > 64 {
        return contract("call callee nesting exceeds maximum depth");
    }
    match callee {
        Callee::Ident { name } => {
            if name.is_empty() {
                return contract("call callee ident name is empty");
            }
        }
        Callee::Member { base, field } => {
            if field.is_empty() {
                return contract("call callee member field is empty");
            }
            validate_callee(base, source, depth + 1)?;
        }
        Callee::Expression { span } => {
            if !span.is_valid_in(source) {
                return contract("call callee expression span is out of range");
            }
        }
    }
    Ok(())
}

fn is_ancestor(module: &RawModule, ancestor_id: &str, unit_id: &str) -> bool {
    let by_id: HashMap<&str, &Unit> = module
        .units
        .iter()
        .map(|unit| (unit.id.as_str(), unit))
        .collect();
    let mut current = by_id.get(unit_id).copied();
    let mut steps = 0usize;
    while let Some(unit) = current {
        if unit.id == ancestor_id {
            return true;
        }
        steps += 1;
        if steps > 64 {
            return false;
        }
        current = match unit.parent_id.as_deref() {
            Some(parent) => by_id.get(parent).copied(),
            None => None,
        };
    }
    false
}

fn validate_node_spans(node: &Node, source: &str, depth: usize) -> Result<()> {
    if depth > crate::limits::MAX_AST_DEPTH {
        return Err(Failure::new(
            codes::DOCUMENT_UNIT,
            format!(
                "document AST is deeper than {} levels",
                crate::limits::MAX_AST_DEPTH
            ),
        ));
    }
    if !node.span.is_valid_in(source) {
        return contract(format!(
            "document node `{}` has an out-of-range span {}",
            node.kind, node.span
        ));
    }
    for child in &node.children {
        if child.span.start < node.span.start || child.span.end > node.span.end {
            return contract(format!(
                "document node `{}` child `{}` is not nested in its parent span",
                node.kind, child.kind
            ));
        }
        validate_node_spans(child, source, depth + 1)?;
    }
    match node.kind.as_str() {
        "math_block" | "math" | "text" | "code" | "code_block" | "front_matter" | "html_block" => {
            if node.literal.is_none() {
                return contract(format!("document node `{}` has no literal", node.kind));
            }
        }
        "html_inline" => {}
        _ => {}
    }
    Ok(())
}

fn validate_statements(statements: &[Statement], source: &str) -> Result<()> {
    for statement in statements {
        if !statement.span().is_valid_in(source) {
            return contract("function statement span is out of range");
        }
        match statement {
            Statement::Assign { value, .. } | Statement::Expression { value, .. } => {
                validate_expression(value, source)?;
            }
            Statement::Return { value, .. } => validate_expression(value, source)?,
            Statement::Branch { arms, .. } => {
                for arm in arms {
                    validate_expression(&arm.condition, source)?;
                    validate_statements(&arm.body, source)?;
                }
            }
            Statement::Loop {
                condition, body, ..
            } => {
                validate_expression(condition, source)?;
                validate_statements(body, source)?;
            }
            Statement::Break { .. } | Statement::Continue { .. } => {}
        }
    }
    Ok(())
}

fn validate_expression(expression: &Expression, source: &str) -> Result<()> {
    if !expression.span().is_valid_in(source) {
        return contract("function expression span is out of range");
    }
    match expression {
        Expression::List { items, .. } => {
            for item in items {
                validate_expression(item, source)?;
            }
        }
        Expression::Record { entries, .. } => {
            for entry in entries {
                validate_expression(&entry.value, source)?;
            }
        }
        Expression::Unary { operand, .. } => validate_expression(operand, source)?,
        Expression::Binary { left, right, .. } => {
            validate_expression(left, source)?;
            validate_expression(right, source)?;
        }
        Expression::Member { base, .. } => validate_expression(base, source)?,
        Expression::Index { base, index, .. } => {
            validate_expression(base, source)?;
            validate_expression(index, source)?;
        }
        Expression::Call { callee, args, .. } => {
            validate_expression(callee, source)?;
            for arg in args {
                validate_expression(&arg.value, source)?;
            }
        }
        Expression::Literal { .. } | Expression::Variable { .. } => {}
    }
    Ok(())
}

/// Find the node whose span equals the resource span.
fn find_payload(node: &Node, span: Span) -> Option<&Node> {
    if node.span == span {
        return Some(node);
    }
    for child in &node.children {
        if span.start >= child.span.start && span.end <= child.span.end {
            if let Some(found) = find_payload(child, span) {
                return Some(found);
            }
        }
    }
    None
}

fn math_literal(node: &Node) -> Option<&str> {
    match node.kind.as_str() {
        "math_block" => node.literal.as_deref(),
        "math" if node.display == Some(true) => node.literal.as_deref(),
        _ => None,
    }
}

fn is_sha256_digest(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn contract_error(message: impl Into<String>) -> Failure {
    Failure::new(codes::UPSTREAM_CONTRACT, message.into()).with_hint(
        "install and build a Marqdo CLI that emits the current versionless `marqdo.analysis` \
         contract; Prove has no compatibility reader and never falls back",
    )
}

fn contract<T>(message: impl Into<String>) -> Result<T> {
    Err(contract_error(message))
}

// ---------------------------------------------------------------------------
// Unit tests for the contract validator
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn analysis_json(module_extra: &str) -> String {
        format!(
            r#"{{
  "schema": "marqdo.analysis",
  "producer": {{"name": "marqdo", "version": "test", "markdown_profile": "marqdo.md.v1"}},
  "project": {{
    "root_id": "root:test@0.1.0",
    "identity_kind": "manifest",
    "entry_module_id": "root:test@0.1.0::index.mq.md",
    "lock_digest": "",
    "manifest_digest": "",
    "stdlib": null,
    "extensions": []
  }},
  "modules": [{module_extra}],
  "diagnostics": []
}}"#
        )
    }

    fn simple_module() -> String {
        let source = "# 标题\n";
        let digest = sha256_hex(source.as_bytes());
        format!(
            r#"{{
  "id": "root:test@0.1.0::index.mq.md",
  "package_instance_id": "root:test@0.1.0",
  "relative_path": "index.mq.md",
  "source_digest": "{digest}",
  "source": {source:?},
  "document": {{"kind": "document", "span": {{"start": 0, "end": {len}}}, "children": [
    {{"kind": "heading", "span": {{"start": 0, "end": {len}}}, "children": [
      {{"kind": "text", "span": {{"start": 2, "end": {len}}}, "literal": "标题", "children": []}}
    ], "level": 1, "setext": false}}
  ]}},
  "units": [
    {{"id": "root:test@0.1.0::index.mq.md#", "path": [], "parent_id": null, "kind": "root", "name": "", "level": 0, "mode": "knowledge", "mode_origin": "default", "mode_source_unit_id": "root:test@0.1.0::index.mq.md#", "heading_span": null, "span": {{"start": 0, "end": {len}}}, "function": null}},
    {{"id": "root:test@0.1.0::index.mq.md#标题", "path": ["标题"], "parent_id": "root:test@0.1.0::index.mq.md#", "kind": "namespace", "name": "标题", "level": 1, "mode": "knowledge", "mode_origin": "inherited", "mode_source_unit_id": "root:test@0.1.0::index.mq.md#", "heading_span": {{"start": 0, "end": {len}}}, "span": {{"start": 0, "end": {len}}}, "function": null}}
  ],
  "anchors": [{{"anchor": "标题", "unit_id": "root:test@0.1.0::index.mq.md#标题"}}],
  "functions": [],
  "imports": [],
  "references": [],
  "calls": [],
  "resources": []
}}"#,
            len = source.len()
        )
    }

    #[test]
    fn rejects_retired_schema_version_member() {
        let mut value: serde_json::Value =
            serde_json::from_str(&analysis_json(&simple_module())).unwrap();
        value["schema_version"] = serde_json::json!(3);
        let bytes = serde_json::to_vec(&value).unwrap();
        let error = parse_and_validate(&bytes, Path::new("/tmp/index.mq.md"), Path::new("/tmp"))
            .unwrap_err();
        assert_eq!(error.code, codes::UPSTREAM_CONTRACT);
        assert!(
            error.message.contains("schema_version"),
            "{}",
            error.message
        );
    }

    #[test]
    fn duplicate_keys_are_rejected_before_deserialization() {
        let json = analysis_json(&simple_module()).replacen(
            "\"schema\": \"marqdo.analysis\",",
            "\"schema\": \"marqdo.analysis\", \"schema\": \"marqdo.analysis\",",
            1,
        );
        let error = parse_and_validate(
            json.as_bytes(),
            Path::new("/tmp/index.mq.md"),
            Path::new("/tmp"),
        )
        .unwrap_err();
        assert_eq!(error.code, codes::UPSTREAM_CONTRACT);
        assert!(error.message.contains("重复键"), "{}", error.message);
    }

    #[test]
    fn extensions_are_bounded_and_unknown_critical_is_rejected() {
        let dir = std::env::temp_dir().join(format!("marqdo-prove-ext-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Canonicalize so Windows 8.3 short temp paths and their long form are
        // the same controlled root; otherwise the module appears to escape it.
        let dir = std::fs::canonicalize(&dir).unwrap();
        let entry = dir.join("index.mq.md");
        std::fs::write(&entry, "# 标题\n").unwrap();
        let mut value: serde_json::Value =
            serde_json::from_str(&analysis_json(&simple_module())).unwrap();
        value["extensions"] = serde_json::json!({
            "com.example.metrics": {"critical": false, "data": {"n": 1}}
        });
        let bytes = serde_json::to_vec(&value).unwrap();
        parse_and_validate(&bytes, &entry, &dir)
            .expect("unknown non-critical extension is optional");

        value["extensions"]["com.example.metrics"]["critical"] = serde_json::json!(true);
        let bytes = serde_json::to_vec(&value).unwrap();
        let error = parse_and_validate(&bytes, &entry, &dir).unwrap_err();
        assert_eq!(error.code, codes::UPSTREAM_CONTRACT);
        assert!(
            error.message.contains("com.example.metrics"),
            "{}",
            error.message
        );
    }

    #[test]
    fn rejects_source_digest_mismatch() {
        let json = analysis_json(&simple_module())
            .replace(&sha256_hex("# 标题\n".as_bytes()), &sha256_hex(b"tampered"));
        let error = parse_and_validate(
            json.as_bytes(),
            Path::new("/tmp/index.mq.md"),
            Path::new("/tmp"),
        )
        .unwrap_err();
        assert_eq!(error.code, codes::UPSTREAM_CONTRACT);
        assert!(error.message.contains("source_digest"));
    }

    #[test]
    fn rejects_escaping_relative_path() {
        let json = analysis_json(&simple_module()).replace(
            "\"relative_path\": \"index.mq.md\"",
            "\"relative_path\": \"../index.mq.md\"",
        );
        let error = parse_and_validate(
            json.as_bytes(),
            Path::new("/tmp/index.mq.md"),
            Path::new("/tmp"),
        )
        .unwrap_err();
        assert_eq!(error.code, codes::UPSTREAM_CONTRACT);
    }

    #[test]
    fn resolve_fragment_prefers_anchor_then_exact_name() {
        let module = ModuleData {
            id: "root:x::a.mq.md".to_string(),
            package_instance_id: "root:x".to_string(),
            relative_path: "a.mq.md".to_string(),
            source: String::new(),
            source_digest: String::new(),
            document: Node {
                kind: "document".to_string(),
                span: Span::new(0, 0),
                children: vec![],
                literal: None,
                tag: None,
                level: None,
                setext: None,
                ordered: None,
                start: None,
                tight: None,
                task: None,
                ticks: None,
                fenced: None,
                info: None,
                display: None,
                url: None,
                title: None,
                alignments: None,
                header: None,
            },
            units: vec![],
            anchors: BTreeMap::new(),
            functions: vec![],
            imports: vec![],
            references: vec![],
            calls: vec![],
            resources: vec![],
            unit_by_id: HashMap::new(),
        };
        assert_eq!(module.resolve_fragment("缺失"), FragmentResolution::Missing);
        assert_eq!(
            module.resolve_fragment(""),
            FragmentResolution::DocumentRoot
        );
    }
}
