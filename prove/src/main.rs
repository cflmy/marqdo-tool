//! `marqdo-prove` executable: argument handling, presentation and exit codes.
//!
//! Two business commands only: `check` and `replay`. `--help` / `--version` are
//! ordinary CLI metadata. No other sub-commands, compatibility flags or legacy
//! protocols exist.

use std::path::PathBuf;
use std::process::ExitCode;

use marqdo_prove::prove::{self, CheckOptions, Invocation, ReplayOptions};

const USAGE: &str = "\
marqdo-prove — static, link-driven mathematical proof checking for Marqdo documents

USAGE:
    marqdo-prove check ENTRY [--unit FRAGMENT] [--root DIR] [--out PATH] [--json]
    marqdo-prove replay ENTRY BUNDLE [--root DIR] [--json]
    marqdo-prove --version
    marqdo-prove --build-info
    marqdo-prove --help

CHECK
    Extract every selected Knowledge H2 proof unit of ENTRY, load declared
    local theorem/program-model dependencies, prove the bounded integer
    propositions on the fixed Lean 4 + Mathlib backend, verify through an
    independent replay path and publish content-addressed proof bundles.

    --unit FRAGMENT   only the exact anchor/heading name FRAGMENT of ENTRY
    --root DIR        explicit controlled local document root (must contain ENTRY)
    --out PATH        export a verified proof bundle to PATH
    --json            machine-readable single JSON object on stdout

REPLAY
    Re-verify a saved proof bundle against the current sources and the fixed
    environment without running proof search, without network access and
    without trusting any stored `.olean`.

EXIT CODES
    0  every requested target was verified (or there was no target)
    1  at least one requested target was not verified (refuted/unknown/
       unsupported/invalid/blocked/stale)
    2  engineering failure, command line error, upstream contract or backend
       unavailable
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
        other => Err(format!("unknown command `{other}`")),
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
        // Diagnostics are part of the textual rendering; progress and
        // engineering detail stay on stderr without polluting JSON stdout.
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

fn require_value(args: &[String], index: usize, flag: &str) -> Result<String, String> {
    args.get(index)
        .filter(|value| !value.starts_with('-') || value.as_str() == "-")
        .cloned()
        .ok_or_else(|| format!("{flag} requires a value"))
}
