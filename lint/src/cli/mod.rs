use std::{collections::BTreeSet, fs, path::PathBuf};

use clap::{Parser, Subcommand, ValueEnum};
use walkdir::WalkDir;

use crate::{
    config::{LintConfig, Profile},
    diagnostics::{DocumentReport, FailOn, LintRun},
    engine::analyze_document,
    error::{io, LintError, Result},
    fix::fix_project,
    input::{MarqdoRunner, ProjectInput},
    rules,
};

#[derive(Debug, Parser)]
#[command(
    name = "marqdo-lint",
    version,
    about = "检查 Marqdo 可执行文档的阅读结构与说明"
)]
pub struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    #[arg(value_name = "PATH", default_value = ".")]
    paths: Vec<PathBuf>,
    #[arg(long, value_enum, default_value = "human", global = true)]
    format: OutputFormat,
    #[arg(long, value_enum)]
    profile: Option<ProfileArg>,
    #[arg(long, value_name = "FILE")]
    config: Option<PathBuf>,
    #[arg(long, value_enum, default_value = "warning")]
    fail_on: FailOnArg,
    #[arg(long, value_enum, value_name = "MODE")]
    fix: Option<FixMode>,
    #[arg(
        long,
        help = "显式核验未加载的本地引用；会改变 Analysis bytes，不能用于 run/call 绑定"
    )]
    refs: bool,
    #[arg(long, requires = "fix", help = "校验并显示修复差异")]
    dry_run: bool,
}

#[derive(Debug, Subcommand)]
enum Command {
    Explain {
        #[arg(value_name = "RULE_ID")]
        rule: String,
    },
    Rules,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Human,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ProfileArg {
    Recommended,
    StrictDoc,
    Minimal,
    Migration,
}

impl From<ProfileArg> for Profile {
    fn from(value: ProfileArg) -> Self {
        match value {
            ProfileArg::Recommended => Self::Recommended,
            ProfileArg::StrictDoc => Self::StrictDoc,
            ProfileArg::Minimal => Self::Minimal,
            ProfileArg::Migration => Self::Migration,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum FailOnArg {
    Never,
    Info,
    Warning,
    Error,
}

impl From<FailOnArg> for FailOn {
    fn from(value: FailOnArg) -> Self {
        match value {
            FailOnArg::Never => Self::Never,
            FailOnArg::Info => Self::Info,
            FailOnArg::Warning => Self::Warning,
            FailOnArg::Error => Self::Error,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum FixMode {
    Safe,
}

pub fn run() -> Result<i32> {
    let cli = Cli::parse();
    if let Some(command) = cli.command {
        return match command {
            Command::Explain { rule } => explain(&rule, cli.format),
            Command::Rules => list_rules(cli.format),
        };
    }
    let config = LintConfig::discover(cli.config.as_deref())?;
    let effective = config.resolve(cli.profile.map(Into::into))?;
    let entries = discover_entries(&cli.paths)?;
    let runner = MarqdoRunner::discover(None)?;
    let mut run = LintRun::default();
    let mut inspected = BTreeSet::new();
    for entry in entries {
        if inspected.contains(&entry) {
            continue;
        }
        let mut project = ProjectInput::load(&entry, &runner, cli.refs)?;
        let refusal = if cli.fix.is_some() {
            let outcome = fix_project(
                &project,
                &runner,
                cli.dry_run,
                &mut std::io::stderr().lock(),
            )?;
            if outcome.changed {
                project = ProjectInput::load(&entry, &runner, cli.refs)?;
            }
            outcome.diagnostic
        } else {
            None
        };
        for (index, document) in project.documents.iter().enumerate() {
            if !inspected.insert(document.source.path.clone()) {
                continue;
            }
            let path = logical_path(&project, index);
            let mut analysis = analyze_document(document, &effective);
            if document.source.path == project.entry {
                analysis.diagnostics.extend(refusal.clone());
                analysis.diagnostics.extend(rules::check_heading_boundary(
                    document,
                    &project.core_diagnostics,
                ));
                analysis.diagnostics.extend(rules::check_project(&project));
                analysis
                    .diagnostics
                    .sort_by(|left, right| (left.span, &left.id).cmp(&(right.span, &right.id)));
            }
            run.reports.push(DocumentReport::new(
                document,
                project.analysis_status,
                path,
                analysis,
                &effective,
                project.notices.clone(),
                if document.source.path == project.entry {
                    project.core_output.clone()
                } else {
                    String::new()
                },
            )?);
        }
    }
    run.reports
        .sort_by(|left, right| left.source.path.cmp(&right.source.path));
    match cli.format {
        OutputFormat::Human => print!("{}", run.render_human()),
        OutputFormat::Json => println!("{}", run.render_json()?),
    }
    Ok(run.exit_code(cli.fail_on.into()))
}

fn explain(id: &str, format: OutputFormat) -> Result<i32> {
    let rule = rules::find(id).ok_or_else(|| LintError::Config(format!("未知 Rule ID：{id}")))?;
    match format {
        OutputFormat::Human => println!(
            "{}\n级别：{:?}\n{}\n损失：{}\n建议：{}\n依据：{}\n修复：{:?}",
            rule.id,
            rule.default_severity,
            rule.summary,
            rule.reason,
            rule.suggestion,
            rule.evidence,
            rule.fix_safety
        ),
        OutputFormat::Json => println!(
            "{}",
            serde_json::to_string_pretty(rule)
                .map_err(|error| LintError::Protocol(error.to_string()))?
        ),
    }
    Ok(0)
}

fn list_rules(format: OutputFormat) -> Result<i32> {
    match format {
        OutputFormat::Human => {
            for rule in rules::CATALOG {
                println!("{}  {:?}  {}", rule.id, rule.default_severity, rule.summary);
            }
        }
        OutputFormat::Json => println!(
            "{}",
            serde_json::to_string_pretty(rules::CATALOG)
                .map_err(|error| LintError::Protocol(error.to_string()))?
        ),
    }
    Ok(0)
}

fn discover_entries(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut entries = BTreeSet::new();
    for path in paths {
        if path.is_file() {
            entries.insert(path.clone());
            continue;
        }
        if !path.is_dir() {
            return Err(LintError::Config(format!(
                "输入路径不存在或不是普通文件/目录：{}",
                path.display()
            )));
        }
        let index = path.join("index.mq.md");
        if index.is_file() {
            entries.insert(index);
            continue;
        }
        for entry in WalkDir::new(path)
            .follow_links(false)
            .into_iter()
            .filter_entry(|entry| {
                !matches!(
                    entry.file_name().to_str(),
                    Some(".git" | ".cache" | "target")
                )
            })
        {
            let entry = entry.map_err(|error| LintError::Config(error.to_string()))?;
            if entry.file_type().is_file()
                && entry
                    .path()
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(".mq.md"))
            {
                entries.insert(entry.path().to_path_buf());
            }
        }
    }
    if entries.is_empty() {
        return Err(LintError::Config("没有找到 .mq.md 输入".into()));
    }
    let mut entries = entries
        .into_iter()
        .map(|path| fs::canonicalize(&path).map_err(|error| io(path, error)))
        .collect::<Result<Vec<_>>>()?;
    // Load conventional entry points before modules that they may already cover.
    entries.sort_by_key(|path| {
        (
            path.file_name().is_none_or(|name| name != "index.mq.md"),
            path.clone(),
        )
    });
    entries.dedup();
    Ok(entries)
}

fn logical_path(project: &ProjectInput, index: usize) -> String {
    let document = &project.documents[index];
    let cwd = std::env::current_dir().ok();
    cwd.and_then(|cwd| {
        document
            .source
            .path
            .strip_prefix(cwd)
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
    })
    .or_else(|| {
        document
            .module
            .as_ref()
            .map(|module| module.relative_path.clone())
    })
    .unwrap_or_else(|| document.source.path.to_string_lossy().into_owned())
}
