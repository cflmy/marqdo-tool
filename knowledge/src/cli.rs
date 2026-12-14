//! Command-line surface, argument validation and result rendering.
//!
//! Only three business subcommands exist: `compile`, `check` and `query`.
//! Argument parsing owns usage errors; rendering owns stdout/stderr so that the
//! compiler and query layers never print.

use crate::diagnostic::FULL_COMPILE_REPORT;
use crate::error::{KnowledgeError, EXIT_INPUT, EXIT_OK};
use crate::model::NodeKind;
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::fmt::Write as _;
use std::path::PathBuf;

/// Process-wide flags and the selected subcommand.
#[derive(Debug, Parser)]
#[command(
    name = "marqdo-knowledge",
    version,
    about = "Compile Markdown and Marqdo documents into a deterministic, queryable knowledge projection.",
    long_about = None,
    disable_help_subcommand = true,
    propagate_version = true,
    after_help = "Examples:\n  marqdo knowledge compile . --json\n  marqdo knowledge compile . --exclude-from docs/knowledge.scope --summary\n  marqdo knowledge query '如何判断量子态是否合法' --kind function\n  marqdo knowledge query '归一化检查' --format json --limit 5\n  marqdo knowledge query '<canonical-id>' --slice document\n  marqdo knowledge check . --okf --json\n  marqdo knowledge compile . --embedding-url http://127.0.0.1:8080/v1 --embedding-model MODEL --embedding-revision REV\n  marqdo knowledge query '消除向量模长影响' --semantic --embedding-url http://127.0.0.1:8080/v1 --embedding-model MODEL --embedding-revision REV"
)]
pub struct Cli {
    /// Core Marqdo binary used for static Analysis (`check --emit`).
    ///
    /// Normally supplied by `marqdo` through `MARQDO_BIN`. The explicit flag is
    /// a development/test override; this tool never scans `PATH` for a guessed
    /// core binary.
    #[arg(long, global = true, value_name = "PATH", env = "MARQDO_BIN")]
    pub marqdo_bin: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Compile a knowledge root into `.marqdo/knowledge.sqlite`.
    Compile(CompileArgs),
    /// Statically check sources (and an existing database) without writing.
    Check(CheckArgs),
    /// Query the compiled knowledge projection.
    Query(QueryArgs),
}

/// Embedding backend options shared by compile and query.
///
/// Semantic indexing is opt-in. No option here enables network access
/// implicitly and no credential is accepted on the command line.
#[derive(Debug, Clone, Args, Default)]
pub struct EmbeddingArgs {
    /// OpenAI-compatible embeddings endpoint, for example
    /// `http://127.0.0.1:8080/v1`.
    #[arg(long, value_name = "URL")]
    pub embedding_url: Option<String>,

    /// Embedding model identifier used for the index and query vectors.
    #[arg(long, value_name = "MODEL")]
    pub embedding_model: Option<String>,

    /// User-declared immutable model revision.
    #[arg(long, value_name = "REVISION")]
    pub embedding_revision: Option<String>,

    /// Explicitly permit a non-loopback (remote) embeddings endpoint. Remote
    /// endpoints must use TLS.
    #[arg(long)]
    pub allow_remote_embedding: bool,
}

#[derive(Debug, Args)]
pub struct CompileArgs {
    /// Knowledge root directory (default: current directory). A single
    /// Markdown file is accepted as a one-document scope.
    #[arg(value_name = "ROOT", default_value = ".")]
    pub root: PathBuf,

    /// Additional root-relative glob to exclude. Repeatable.
    #[arg(long, value_name = "GLOB")]
    pub exclude: Vec<String>,

    /// Read additional root-relative exclude globs from a UTF-8 file.
    ///
    /// FILE is absolute or relative to the working directory. A UTF-8 BOM
    /// at the start of the file is accepted.
    /// One glob per line; blank lines and lines starting with `#` are ignored.
    /// The resulting scope is recorded in the database exactly like `--exclude`.
    #[arg(long, value_name = "FILE")]
    pub exclude_from: Vec<PathBuf>,

    /// Explicit full rebuild. Required after a schema change; never implicit.
    #[arg(long)]
    pub rebuild: bool,

    /// Group diagnostics by code and show at most three examples per code.
    #[arg(long)]
    pub summary: bool,

    /// Emit the machine result envelope on stdout.
    #[arg(long)]
    pub json: bool,

    #[command(flatten)]
    pub embedding: EmbeddingArgs,
}

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Knowledge root directory (default: current directory).
    #[arg(value_name = "ROOT", default_value = ".")]
    pub root: PathBuf,

    /// Also validate OKF bundle structure and metadata rules.
    #[arg(long)]
    pub okf: bool,

    /// Emit the machine result envelope on stdout.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct QueryArgs {
    /// Query text, or a canonical node id when `--exact`/`--slice` is used.
    #[arg(value_name = "QUERY")]
    pub query: String,

    /// Knowledge root whose `.marqdo/knowledge.sqlite` is read (default: current
    /// directory).
    #[arg(long, value_name = "ROOT", default_value = ".")]
    pub root: PathBuf,

    /// Exact identity/unique-name resolution only; never fuzzy.
    #[arg(long, conflicts_with = "semantic")]
    pub exact: bool,

    /// Restrict returned hits to this node kind after candidate expansion.
    #[arg(long, value_name = "KIND")]
    pub kind: Option<String>,

    /// Maximum number of hits (1..=100).
    #[arg(long, value_name = "N")]
    pub limit: Option<usize>,

    /// Graph expansion depth for ranking (0 disables expansion; default 1).
    #[arg(long, value_name = "N")]
    pub depth: Option<usize>,

    /// Restrict graph expansion to a relation kind. Repeatable.
    #[arg(long, value_name = "KIND")]
    pub relation: Vec<String>,

    /// Traverse selected relations in reverse direction.
    #[arg(long)]
    pub reverse: bool,

    /// Return a bounded reading/dependency slice from a unique seed.
    #[arg(long, value_name = "KIND")]
    pub slice: Option<SliceKind>,

    /// Output format on stdout.
    #[arg(
        long,
        value_name = "FORMAT",
        default_value = "markdown",
        default_value_if("json", "true", "json")
    )]
    pub format: OutputFormat,

    /// Compatibility spelling for `--format json`.
    #[arg(long)]
    pub json: bool,

    /// Explicitly allow reading a stale snapshot instead of refusing it.
    #[arg(long)]
    pub snapshot: bool,

    /// Require the embedding channel (implies a network request to the
    /// configured endpoint).
    #[arg(long)]
    pub semantic: bool,

    #[command(flatten)]
    pub embedding: EmbeddingArgs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SliceKind {
    Document,
    Execution,
    Hybrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Markdown,
    Json,
}

/// Rendered outcome of a subcommand.
#[derive(Debug)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

impl Output {
    pub fn ok(stdout: String) -> Self {
        Self {
            stdout,
            stderr: String::new(),
            exit_code: EXIT_OK,
        }
    }

    pub fn with_diagnostics(mut self, diagnostics: &str) -> Self {
        self.stderr = diagnostics.to_string();
        self
    }
}

/// Parse argv, execute and render. Returns the process exit code.
pub fn run() -> i32 {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            // clap owns usage/help/version rendering and uses exit code 2.
            error.print().ok();
            return error.exit_code();
        }
    };
    match execute(&cli) {
        Ok(output) => {
            print!("{}", output.stdout);
            eprint!("{}", output.stderr);
            output.exit_code
        }
        Err(error) => {
            print_error(&cli.command, &error);
            error.exit_code
        }
    }
}

impl Command {
    pub fn machine_output(&self) -> bool {
        match self {
            Command::Compile(args) => args.json,
            Command::Check(args) => args.json,
            Command::Query(args) => args.format == OutputFormat::Json,
        }
    }
}

fn print_error(command: &Command, error: &KnowledgeError) {
    let name = match command {
        Command::Compile(_) => "compile",
        Command::Check(_) => "check",
        Command::Query(_) => "query",
    };
    let summary = matches!(command, Command::Compile(args) if args.summary);
    if command.machine_output() {
        let mut details = serde_json::json!({
            "code": error.code,
            "message": error.message,
            "hints": error.hints,
            "exit_code": error.exit_code,
        });
        if let Some(diagnostics) = &error.diagnostics {
            if summary {
                details["diagnostic_summary"] = serde_json::json!(diagnostics.summary());
                details["hints"] = serde_json::json!([FULL_COMPILE_REPORT]);
            } else {
                details["diagnostics"] = serde_json::json!(diagnostics);
            }
        }
        let envelope = serde_json::json!({
            "schema": "marqdo.knowledge.error",
            "command": name,
            "success": false,
            "error": details,
        });
        println!("{envelope:#}");
        if matches!(command, Command::Compile(_)) {
            eprintln!("marqdo-knowledge: {}: {}", error.code, error.message);
            return;
        }
    }
    eprintln!("marqdo-knowledge: {error}");
    if let Some(diagnostics) = &error.diagnostics {
        if summary {
            eprint!("{}", diagnostics.summary());
            eprintln!("  hint: {FULL_COMPILE_REPORT}");
        } else {
            eprint!("{}", crate::compiler::render_diagnostics(diagnostics));
        }
    }
}

/// Validate the arguments that clap cannot express, then dispatch.
fn execute(cli: &Cli) -> Result<Output, KnowledgeError> {
    match &cli.command {
        Command::Compile(args) => {
            validate_embedding(&args.embedding, false)?;
            let mut out = crate::compiler::compile(args, cli.marqdo_bin.as_deref())?;
            if !args.json {
                out.stdout = render_compile_human(&out.stdout)?;
            }
            Ok(out)
        }
        Command::Check(args) => {
            let mut out = crate::compiler::check(args, cli.marqdo_bin.as_deref())?;
            if !args.json {
                out.stdout = render_check_human(&out.stdout)?;
            }
            Ok(out)
        }
        Command::Query(args) => {
            validate_query(args)?;
            validate_embedding(&args.embedding, args.semantic)?;
            crate::query::run_query(args, cli.marqdo_bin.as_deref())
        }
    }
}

fn validate_query(args: &QueryArgs) -> Result<(), KnowledgeError> {
    if args.json && args.format != OutputFormat::Json {
        return Err(KnowledgeError::usage(
            "--json requires JSON output; remove --format markdown or use --format json",
        ));
    }
    if args.limit == Some(0) || args.limit.is_some_and(|n| n > 100) {
        return Err(KnowledgeError::usage(
            "--limit must be between 1 and 100 (default 10)",
        ));
    }
    if let Some(depth) = args.depth {
        if depth > 8 {
            return Err(KnowledgeError::usage(
                "--depth must be between 0 and 8 (default 1)",
            ));
        }
    }
    if let Some(kind) = &args.kind {
        kind.parse::<NodeKind>()
            .map_err(|message| KnowledgeError::usage(format!("--kind: {message}")))?;
    }
    for relation in &args.relation {
        relation
            .parse::<crate::model::EdgeKind>()
            .map_err(|message| KnowledgeError::usage(format!("--relation: {message}")))?;
    }
    if args.query.trim().is_empty() {
        return Err(KnowledgeError::usage("QUERY must not be empty"));
    }
    if args.query.len() > 4096 {
        return Err(KnowledgeError::usage(
            "QUERY exceeds the 4 KiB input budget",
        ));
    }
    if args.slice.is_some() && args.semantic {
        return Err(KnowledgeError::usage(
            "--slice and --semantic cannot be combined: a slice needs a unique seed",
        ));
    }
    Ok(())
}

fn validate_embedding(
    embedding: &EmbeddingArgs,
    semantic_required: bool,
) -> Result<(), KnowledgeError> {
    let configured = embedding.embedding_url.is_some()
        || embedding.embedding_model.is_some()
        || embedding.embedding_revision.is_some();
    if semantic_required && !configured {
        return Err(KnowledgeError::environment(
            crate::diagnostic::code::EMBEDDING_UNAVAILABLE,
            "semantic search requires --embedding-url, --embedding-model and --embedding-revision",
        ));
    }
    if configured
        && (embedding.embedding_url.is_none()
            || embedding.embedding_model.is_none()
            || embedding.embedding_revision.is_none())
    {
        return Err(KnowledgeError::usage(
            "--embedding-url, --embedding-model and --embedding-revision must be given together",
        ));
    }
    Ok(())
}

/// Human rendering is intentionally thin: the command layer already produced
/// structured facts and this function only formats them.
fn render_compile_human(json_text: &str) -> Result<String, KnowledgeError> {
    let value: serde_json::Value = serde_json::from_str(json_text)
        .map_err(|_| KnowledgeError::internal("compile report is not valid JSON"))?;
    let payload = value.get("payload").cloned().unwrap_or_default();
    let mut text = String::new();
    let docs = payload
        .get("documents")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let nodes = payload.get("nodes").and_then(|v| v.as_u64()).unwrap_or(0);
    let edges = payload.get("edges").and_then(|v| v.as_u64()).unwrap_or(0);
    let mode = payload
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("compiled");
    writeln!(
        text,
        "compiled {docs} document(s), {nodes} node(s), {edges} edge(s) ({mode})"
    )
    .map_err(|_| KnowledgeError::internal("formatting failed"))?;
    if let Some(digest) = value.get("snapshot_digest").and_then(|v| v.as_str()) {
        writeln!(text, "snapshot: {digest}")
            .map_err(|_| KnowledgeError::internal("formatting failed"))?;
    }
    let errors = payload.get("errors").and_then(|v| v.as_u64()).unwrap_or(0);
    let warnings = payload
        .get("warnings")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    if errors + warnings > 0 {
        writeln!(
            text,
            "diagnostics: {errors} error(s), {warnings} warning(s)"
        )
        .map_err(|_| KnowledgeError::internal("formatting failed"))?;
    }
    Ok(text)
}

fn render_check_human(json_text: &str) -> Result<String, KnowledgeError> {
    let value: serde_json::Value = serde_json::from_str(json_text)
        .map_err(|_| KnowledgeError::internal("check report is not valid JSON"))?;
    let payload = value.get("payload").cloned().unwrap_or_default();
    let documents = payload
        .get("documents")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let errors = payload.get("errors").and_then(|v| v.as_u64()).unwrap_or(0);
    let warnings = payload
        .get("warnings")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let database = payload
        .get("database")
        .and_then(|v| v.as_str())
        .unwrap_or("absent");
    let mut text = String::new();
    writeln!(
        text,
        "checked {documents} document(s): {errors} error(s), {warnings} warning(s)"
    )
    .map_err(|_| KnowledgeError::internal("formatting failed"))?;
    writeln!(text, "database: {database}")
        .map_err(|_| KnowledgeError::internal("formatting failed"))?;
    Ok(text)
}

/// Exit code helper for commands that produce knowledge diagnostics.
pub fn exit_code_for(errors: usize, _warnings: usize) -> i32 {
    if errors > 0 {
        EXIT_INPUT
    } else {
        EXIT_OK
    }
}

/// Parse and validate a `--kind` value at the command boundary.
pub fn parse_kind(value: &str) -> Result<NodeKind, String> {
    value.parse::<NodeKind>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn three_business_subcommands_only() {
        let command = Cli::command();
        let names: Vec<_> = command.get_subcommands().map(|c| c.get_name()).collect();
        assert_eq!(names, vec!["compile", "check", "query"]);
    }

    #[test]
    fn query_rejects_exact_with_semantic() {
        use clap::Parser as _;
        let err = Cli::try_parse_from(["marqdo-knowledge", "query", "x", "--exact", "--semantic"])
            .unwrap_err();
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn limit_and_kind_are_validated() {
        use clap::Parser as _;
        let cli =
            Cli::try_parse_from(["marqdo-knowledge", "query", "量子", "--limit", "101"]).unwrap();
        assert!(validate_query(match &cli.command {
            Command::Query(args) => args,
            _ => unreachable!(),
        })
        .is_err());
    }
}
