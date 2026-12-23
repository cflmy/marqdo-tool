//! `marqdo-prove` executable: argument handling, presentation and exit codes.
//!
//! Subcommands:
//! - `check` / `replay`: Knowledge H2 mathematical proof checking (Lean + Mathlib)
//! - `skill` / `emit` / `audit`: migrated 2.9+ SKILL control-plane proof pipeline
//!   using the embedded zero-Mathlib Lean 4 proof library
//! - `compose` / `compose-replay`: cross-module assume-guarantee composition
//! - `library`: inspect, compile-check, or export the embedded Lean 4 proof library
//! - `clean`: remove `.marqdo/prove` cache under a project root

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use marqdo_prove::prove::{self, CheckOptions, Invocation, ReplayOptions};
use marqdo_prove::skill::{self, SkillOptions};

const USAGE: &str = "\
marqdo-prove — static mathematical & SKILL control-plane proof checking for Marqdo

USAGE:
    marqdo-prove check ENTRY [--unit FRAGMENT] [--root DIR] [--out PATH] [--json]
    marqdo-prove replay ENTRY BUNDLE [--root DIR] [--json]
    marqdo-prove skill ENTRY [--all] [--max-files N] [--only FN]... [--allow-opaque FN]...
                             [--root DIR] [--emit DIR] [--require-lean] [--report-only]
                             [--no-cache] [--lean PATH] [--timeout SECS]
                             [--fault-inject offline-claim] [--json]
    marqdo-prove emit ENTRY [--root DIR] [--out DIR] [--only FN]... [--allow-opaque FN]... [--json]
    marqdo-prove audit ENTRY [--root DIR] [--only FN]... [--allow-opaque FN]... [--json]
    marqdo-prove compose ENTRY [--root DIR] [--out DIR] [--lean PATH] [--timeout SECS] [--json]
    marqdo-prove compose-replay CERT ENTRY [--root DIR] [--lean PATH] [--timeout SECS] [--json]
    marqdo-prove library [--check] [--export DIR] [--lean PATH] [--json]
    marqdo-prove clean [--root DIR]
    marqdo-prove --version
    marqdo-prove --build-info
    marqdo-prove --help
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exit = match run(&args) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("error: {message}");
            eprintln!();
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    ExitCode::from(exit)
}

fn run(args: &[String]) -> Result<u8, String> {
    let Some(command) = args.first() else {
        return Err("missing command".to_string());
    };
    match command.as_str() {
        "--version" | "-V" => {
            println!("{} {}", marqdo_prove::TOOL_NAME, env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        "--build-info" => {
            println!(
                "{}",
                serde_json::to_string_pretty(&marqdo_prove::build_info())
                    .map_err(|error| format!("cannot encode build info: {error}"))?
            );
            Ok(0)
        }
        "--help" | "-h" | "help" => {
            print!("{USAGE}");
            Ok(0)
        }
        "check" => {
            let options = parse_check(&args[1..])?;
            let json = options.json;
            let report = prove::run(Invocation::Check(options));
            Ok(emit(report, json))
        }
        "replay" => {
            let options = parse_replay(&args[1..])?;
            let json = options.json;
            let report = prove::run(Invocation::Replay(options));
            Ok(emit(report, json))
        }
        "skill" => {
            let options = parse_skill(&args[1..], true, "skill")?;
            if options.all {
                let agg = skill::run_all(&options);
                if options.json {
                    println!(
                        "{}",
                        serde_json::to_string(&agg).map_err(|e| format!("encode error: {e}"))?
                    );
                } else {
                    println!("status: {}", agg["status"].as_str().unwrap_or("error"));
                }
                let status = parse_verdict_str(agg["status"].as_str().unwrap_or("error"));
                Ok(if options.report_only {
                    0
                } else {
                    status.exit_code(options.require_lean)
                })
            } else {
                let report = skill::run_file(&options);
                if options.json {
                    println!(
                        "{}",
                        serde_json::to_string(&report).map_err(|e| format!("encode error: {e}"))?
                    );
                } else {
                    print!("{}", report.render_text());
                }
                Ok(if options.report_only {
                    0
                } else {
                    report.status.exit_code(options.require_lean)
                })
            }
        }
        "emit" => {
            let options = parse_skill(&args[1..], false, "emit")?;
            let report = skill::run_file(&options);
            if options.json {
                println!(
                    "{}",
                    serde_json::to_string(&report).map_err(|e| format!("encode error: {e}"))?
                );
            } else {
                print!("{}", report.render_text());
            }
            Ok(if report.status == skill::Verdict::Error {
                1
            } else {
                0
            })
        }
        "audit" => {
            let options = parse_skill(&args[1..], false, "audit")?;
            let report = skill::run_file(&options);
            if options.json {
                println!(
                    "{}",
                    serde_json::to_string(&report).map_err(|e| format!("encode error: {e}"))?
                );
            } else {
                print!("{}", report.render_text());
            }
            Ok(if report.status == skill::Verdict::Error {
                1
            } else {
                0
            })
        }
        "compose" => {
            let (entry, root, out, lean, timeout, json) = parse_compose(&args[1..])?;
            match skill::run_compose(
                &entry,
                root.as_deref(),
                out.as_deref(),
                lean.as_deref(),
                timeout,
            ) {
                Ok(value) => {
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string(&value)
                                .map_err(|e| format!("encode error: {e}"))?
                        );
                    } else {
                        println!("{}", serde_json::to_string_pretty(&value).unwrap());
                    }
                    Ok(if value["status"] == "ok" { 0 } else { 1 })
                }
                Err(msg) => {
                    if json {
                        println!("{}", serde_json::json!({"status": "error", "error": msg}));
                    } else {
                        eprintln!("error: {msg}");
                    }
                    Ok(1)
                }
            }
        }
        "compose-replay" => {
            let (cert, entry, root, lean, timeout, json) = parse_compose_replay(&args[1..])?;
            match skill::run_compose_replay(
                &cert,
                &entry,
                root.as_deref(),
                lean.as_deref(),
                timeout,
            ) {
                Ok(value) => {
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string(&value)
                                .map_err(|e| format!("encode error: {e}"))?
                        );
                    } else {
                        println!("{}", serde_json::to_string_pretty(&value).unwrap());
                    }
                    Ok(0)
                }
                Err(msg) => {
                    if json {
                        println!("{}", serde_json::json!({"status": "error", "error": msg}));
                    } else {
                        eprintln!("error: {msg}");
                    }
                    Ok(1)
                }
            }
        }
        "library" => {
            let (check, export, lean_path, json) = parse_library(&args[1..])?;
            let lean = match skill::driver::Toolchain::discover(lean_path.as_deref()) {
                Ok(tc) => tc,
                Err(err) => {
                    let report = serde_json::json!({
                        "schema": "marqdo.proof-library",
                        "bundled": true,
                        "mathlib_required": false,
                        "error": err,
                    });
                    if json {
                        println!("{report}");
                    } else {
                        eprintln!("error: {err}");
                    }
                    return Ok(1);
                }
            };
            let report = skill::driver::library_status(lean.as_ref(), check, export.as_deref());
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&report).map_err(|e| format!("encode error: {e}"))?
                );
            } else {
                println!(
                    "proof-library: bundled=true mathlib=false bundle_sha256={}",
                    report.bundle_sha256
                );
                for m in &report.modules {
                    println!("  {} ({} bytes, sha256:{})", m.name, m.bytes, m.sha256);
                }
                if let Some(tc) = &report.lean_toolchain {
                    println!("lean: {tc} (compiled={})", report.compiled);
                } else {
                    println!("lean: not found (compiled=false)");
                }
                if let Some(dir) = &report.exported_to {
                    println!("exported: {dir}");
                }
                if let Some(err) = &report.error {
                    eprintln!("error: {err}");
                }
            }
            Ok(if report.error.is_some() { 1 } else { 0 })
        }
        "clean" => {
            let root = parse_clean(&args[1..])?;
            let count = skill::clean(root.as_deref().unwrap_or(Path::new(".")))?;
            println!("removed {count} cached prove entry(ies)");
            Ok(0)
        }
        other => Err(format!("unknown command `{other}`")),
    }
}

fn parse_verdict_str(s: &str) -> skill::Verdict {
    match s {
        "proved" => skill::Verdict::Proved,
        "checked" => skill::Verdict::Checked,
        "unverified" => skill::Verdict::Unverified,
        "rejected" => skill::Verdict::Rejected,
        "unproved" => skill::Verdict::Unproved,
        _ => skill::Verdict::Error,
    }
}

fn emit(report: prove::Report, json: bool) -> u8 {
    let status = report.status();
    if json {
        match serde_json::to_string(&report) {
            Ok(text) => println!("{text}"),
            Err(error) => {
                eprintln!("error: cannot serialize the result report: {error}");
                return 2;
            }
        }
    } else {
        print!("{}", report.render_text());
    }
    status.exit_code() as u8
}

fn parse_check(args: &[String]) -> Result<CheckOptions, String> {
    let mut entry: Option<PathBuf> = None;
    let mut unit = None;
    let mut root = None;
    let mut out = None;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--unit" => {
                index += 1;
                unit = Some(require_value(args, index, "--unit")?);
            }
            "--root" => {
                index += 1;
                root = Some(PathBuf::from(require_value(args, index, "--root")?));
            }
            "--out" => {
                index += 1;
                out = Some(PathBuf::from(require_value(args, index, "--out")?));
            }
            "--json" => json = true,
            flag if flag.starts_with('-') => {
                return Err(format!("unknown check option `{flag}`"));
            }
            value => {
                if entry.is_some() {
                    return Err(format!("unexpected extra argument `{value}`"));
                }
                entry = Some(PathBuf::from(value));
            }
        }
        index += 1;
    }
    let entry = entry.ok_or_else(|| "check requires an ENTRY document".to_string())?;
    Ok(CheckOptions {
        entry,
        unit,
        root,
        out,
        json,
    })
}

fn parse_replay(args: &[String]) -> Result<ReplayOptions, String> {
    let mut positional: Vec<String> = Vec::new();
    let mut root = None;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--root" => {
                index += 1;
                root = Some(PathBuf::from(require_value(args, index, "--root")?));
            }
            "--json" => json = true,
            flag if flag.starts_with('-') => {
                return Err(format!("unknown replay option `{flag}`"));
            }
            value => positional.push(value.to_string()),
        }
        index += 1;
    }
    if positional.len() != 2 {
        return Err("replay requires ENTRY and BUNDLE positional arguments".to_string());
    }
    Ok(ReplayOptions {
        entry: PathBuf::from(&positional[0]),
        bundle: PathBuf::from(&positional[1]),
        root,
        json,
    })
}

fn parse_skill(args: &[String], judge: bool, name: &str) -> Result<SkillOptions, String> {
    let mut opts = SkillOptions {
        judge,
        ..SkillOptions::default()
    };
    let mut entry: Option<PathBuf> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--root" => {
                index += 1;
                opts.root = Some(PathBuf::from(require_value(args, index, "--root")?));
            }
            "--emit" | "--out" => {
                index += 1;
                opts.emit_dir = Some(PathBuf::from(require_value(args, index, arg)?));
            }
            "--only" => {
                index += 1;
                opts.only.push(require_value(args, index, "--only")?);
            }
            "--allow-opaque" => {
                index += 1;
                opts.allow_opaque
                    .push(require_value(args, index, "--allow-opaque")?);
            }
            "--lean" => {
                index += 1;
                opts.lean = Some(PathBuf::from(require_value(args, index, "--lean")?));
            }
            "--timeout" => {
                index += 1;
                let secs: u64 = require_value(args, index, "--timeout")?
                    .parse()
                    .map_err(|_| "--timeout requires an integer number of seconds".to_string())?;
                opts.timeout = Duration::from_secs(secs.max(1));
            }
            "--max-files" => {
                index += 1;
                opts.max_files = require_value(args, index, "--max-files")?
                    .parse()
                    .map_err(|_| "--max-files requires a positive integer".to_string())?;
            }
            "--fault-inject" => {
                index += 1;
                let mode = require_value(args, index, "--fault-inject")?;
                if mode == "offline-claim" {
                    opts.fault_inject_offline_claim = true;
                } else {
                    return Err(format!("unknown --fault-inject mode `{mode}`"));
                }
            }
            "--all" => opts.all = true,
            "--require-lean" => opts.require_lean = true,
            "--report-only" => opts.report_only = true,
            "--no-cache" => opts.no_cache = true,
            "--json" => opts.json = true,
            flag if flag.starts_with('-') => {
                return Err(format!("unknown {name} option `{flag}`"));
            }
            value => {
                if entry.is_some() {
                    return Err(format!("unexpected extra argument `{value}`"));
                }
                entry = Some(PathBuf::from(value));
            }
        }
        index += 1;
    }
    opts.entry = entry.ok_or_else(|| format!("{name} requires an ENTRY path"))?;
    if !opts.all && opts.entry.is_dir() {
        return Err(format!(
            "`{}` is a directory; pass `--all` to check every `.mq.md` under it",
            opts.entry.display()
        ));
    }
    Ok(opts)
}

#[allow(clippy::type_complexity)]
fn parse_compose(
    args: &[String],
) -> Result<
    (
        PathBuf,
        Option<PathBuf>,
        Option<PathBuf>,
        Option<PathBuf>,
        Duration,
        bool,
    ),
    String,
> {
    let mut entry = None;
    let mut root = None;
    let mut out = None;
    let mut lean = None;
    let mut timeout = Duration::from_secs(120);
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => {
                index += 1;
                root = Some(PathBuf::from(require_value(args, index, "--root")?));
            }
            "--out" => {
                index += 1;
                out = Some(PathBuf::from(require_value(args, index, "--out")?));
            }
            "--lean" => {
                index += 1;
                lean = Some(PathBuf::from(require_value(args, index, "--lean")?));
            }
            "--timeout" => {
                index += 1;
                let secs: u64 = require_value(args, index, "--timeout")?
                    .parse()
                    .map_err(|_| "--timeout requires seconds".to_string())?;
                timeout = Duration::from_secs(secs.max(1));
            }
            "--json" => json = true,
            flag if flag.starts_with('-') => {
                return Err(format!("unknown compose option `{flag}`"))
            }
            value => {
                if entry.is_some() {
                    return Err(format!("unexpected extra argument `{value}`"));
                }
                entry = Some(PathBuf::from(value));
            }
        }
        index += 1;
    }
    Ok((
        entry.ok_or_else(|| "compose requires an ENTRY document".to_string())?,
        root,
        out,
        lean,
        timeout,
        json,
    ))
}

#[allow(clippy::type_complexity)]
fn parse_compose_replay(
    args: &[String],
) -> Result<
    (
        PathBuf,
        PathBuf,
        Option<PathBuf>,
        Option<PathBuf>,
        Duration,
        bool,
    ),
    String,
> {
    let mut positional = Vec::new();
    let mut root = None;
    let mut lean = None;
    let mut timeout = Duration::from_secs(120);
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => {
                index += 1;
                root = Some(PathBuf::from(require_value(args, index, "--root")?));
            }
            "--lean" => {
                index += 1;
                lean = Some(PathBuf::from(require_value(args, index, "--lean")?));
            }
            "--timeout" => {
                index += 1;
                let secs: u64 = require_value(args, index, "--timeout")?
                    .parse()
                    .map_err(|_| "--timeout requires seconds".to_string())?;
                timeout = Duration::from_secs(secs.max(1));
            }
            "--json" => json = true,
            flag if flag.starts_with('-') => {
                return Err(format!("unknown compose-replay option `{flag}`"));
            }
            value => positional.push(PathBuf::from(value)),
        }
        index += 1;
    }
    if positional.len() != 2 {
        return Err("compose-replay requires CERT and ENTRY arguments".to_string());
    }
    Ok((
        positional[0].clone(),
        positional[1].clone(),
        root,
        lean,
        timeout,
        json,
    ))
}

fn parse_library(
    args: &[String],
) -> Result<(bool, Option<PathBuf>, Option<PathBuf>, bool), String> {
    let mut check = false;
    let mut export = None;
    let mut lean = None;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--check" => check = true,
            "--export" => {
                index += 1;
                export = Some(PathBuf::from(require_value(args, index, "--export")?));
            }
            "--lean" => {
                index += 1;
                lean = Some(PathBuf::from(require_value(args, index, "--lean")?));
            }
            "--json" => json = true,
            flag => return Err(format!("unknown library option `{flag}`")),
        }
        index += 1;
    }
    Ok((check, export, lean, json))
}

fn parse_clean(args: &[String]) -> Result<Option<PathBuf>, String> {
    let mut root = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => {
                index += 1;
                root = Some(PathBuf::from(require_value(args, index, "--root")?));
            }
            flag => return Err(format!("unknown clean option `{flag}`")),
        }
        index += 1;
    }
    Ok(root)
}

fn require_value(args: &[String], index: usize, flag: &str) -> Result<String, String> {
    args.get(index)
        .filter(|value| !value.starts_with('-') || value.as_str() == "-")
        .cloned()
        .ok_or_else(|| format!("{flag} requires a value"))
}
