//! Zero-Mathlib Lean 4 driver for the embedded `lean/skill-proof/` library.
//!
//! Embeds `MarqdoProof.lean`, `MarqdoModularProof.lean`, and `MarqdoEffects.lean`
//! directly into the binary via `include_str!`, compiles them into a
//! content-hashed cache directory via `lean -o` (zero Lake, zero Mathlib),
//! and judges generated SKILL and modular-composition Lean modules.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::sha256_hex;
use crate::skill::Verdict;

/// Embedded proof library sources (verified against `lean/skill-proof/` by
/// `scripts/check-proof-library.sh`).
pub const LIBRARY_SRC: &str = include_str!("../../lean/skill-proof/MarqdoProof.lean");
pub const MODULAR_LIBRARY_SRC: &str =
    include_str!("../../lean/skill-proof/MarqdoModularProof.lean");
pub const EFFECTS_LIBRARY_SRC: &str = include_str!("../../lean/skill-proof/MarqdoEffects.lean");

pub const LIBRARY_FILES: &[(&str, &str)] = &[
    ("MarqdoProof.lean", LIBRARY_SRC),
    ("MarqdoModularProof.lean", MODULAR_LIBRARY_SRC),
    ("MarqdoEffects.lean", EFFECTS_LIBRARY_SRC),
];

/// Combined SHA-256 digest of all three embedded proof library files.
pub fn library_bundle_sha256() -> String {
    let mut material = String::new();
    for (name, src) in LIBRARY_FILES {
        material.push_str(name);
        material.push('\0');
        material.push_str(&sha256_hex(src.as_bytes()));
        material.push('\n');
    }
    sha256_hex(material.as_bytes())
}

/// Discovered Lean 4 executable.
#[derive(Debug, Clone)]
pub struct Toolchain {
    pub lean: PathBuf,
    pub version: String,
}

impl Toolchain {
    /// Discovery order: explicit `--lean` -> `MARQDO_PROOF_LEAN` -> `PATH`.
    /// An explicit path that fails does NOT fall back.
    pub fn discover(explicit: Option<&Path>) -> Result<Option<Toolchain>, String> {
        if let Some(path) = explicit {
            return Self::from_path(path)
                .map(Some)
                .map_err(|err| format!("proof.lean_missing: {}: {err}", path.display()));
        }
        if let Ok(env_path) = std::env::var("MARQDO_PROOF_LEAN") {
            if !env_path.trim().is_empty() {
                return Self::from_path(Path::new(&env_path))
                    .map(Some)
                    .map_err(|err| {
                        format!("proof.lean_missing: MARQDO_PROOF_LEAN={env_path}: {err}")
                    });
            }
        }
        for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
            let candidate = dir.join(if cfg!(windows) { "lean.exe" } else { "lean" });
            if candidate.is_file() {
                return Self::from_path(&candidate).map(Some);
            }
        }
        Ok(None)
    }

    fn from_path(path: &Path) -> Result<Toolchain, String> {
        let out = Command::new(path)
            .arg("--version")
            .output()
            .map_err(|err| format!("cannot execute {}: {err}", path.display()))?;
        if !out.status.success() {
            return Err(format!(
                "{} --version exited with {}",
                path.display(),
                out.status
            ));
        }
        let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(Toolchain {
            lean: path.to_path_buf(),
            version,
        })
    }
}

/// Machine-readable metadata for `marqdo-prove library`.
#[derive(Debug, Clone, Serialize)]
pub struct LibraryReport {
    pub schema: &'static str,
    pub bundled: bool,
    pub mathlib_required: bool,
    pub bundle_sha256: String,
    pub modules: Vec<LibraryModuleInfo>,
    pub lean_toolchain: Option<String>,
    pub compiled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exported_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryModuleInfo {
    pub name: &'static str,
    pub sha256: String,
    pub bytes: usize,
}

/// Export all embedded proof library sources + `lakefile.toml` + `lean-toolchain`.
pub fn export_library(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|err| {
        format!(
            "cannot create library export directory {}: {err}",
            dir.display()
        )
    })?;
    for (name, src) in LIBRARY_FILES {
        std::fs::write(dir.join(name), src)
            .map_err(|err| format!("cannot write {}: {err}", dir.join(name).display()))?;
    }
    std::fs::write(
        dir.join("lakefile.toml"),
        "name = \"marqdo-skill-proof\"\nversion = \"0.1.0\"\ndefaultTargets = [\"MarqdoProof\", \"MarqdoModularProof\", \"MarqdoEffects\"]\n\n[[lean_lib]]\nname = \"MarqdoProof\"\n\n[[lean_lib]]\nname = \"MarqdoModularProof\"\n\n[[lean_lib]]\nname = \"MarqdoEffects\"\n",
    )
    .map_err(|err| format!("cannot write lakefile.toml: {err}"))?;
    std::fs::write(
        dir.join("lean-toolchain"),
        format!("{}\n", crate::LEAN_TOOLCHAIN),
    )
    .map_err(|err| format!("cannot write lean-toolchain: {err}"))?;
    Ok(())
}

/// Compile all three embedded proof library modules into a content-hashed
/// cache directory via `lean -o` (zero Lake, zero Mathlib).
pub fn ensure_library(cache_root: &Path, lean: &Toolchain) -> Result<(PathBuf, String), String> {
    let lib_sha = library_bundle_sha256();
    let dir = cache_root.join(format!("library-{}", &lib_sha[..12]));
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("cannot create library cache {}: {err}", dir.display()))?;
    for (name, src) in LIBRARY_FILES {
        let stem = name.strip_suffix(".lean").unwrap_or(name);
        let src_path = dir.join(name);
        let olean_path = dir.join(format!("{stem}.olean"));
        if olean_path.is_file() {
            continue;
        }
        std::fs::write(&src_path, src)
            .map_err(|err| format!("cannot write {}: {err}", src_path.display()))?;
        let out = Command::new(&lean.lean)
            .current_dir(&dir)
            .arg("-o")
            .arg(&olean_path)
            .arg(&src_path)
            .output()
            .map_err(|err| format!("cannot compile {name}: {err}"))?;
        if !out.status.success() || !olean_path.is_file() {
            return Err(format!(
                "failed to compile {name}:\n{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    Ok((dir, lib_sha))
}

/// Inspect (and optionally check-compile / export) the embedded proof library.
pub fn library_status(
    lean: Option<&Toolchain>,
    check_compile: bool,
    export_dir: Option<&Path>,
) -> LibraryReport {
    let modules = LIBRARY_FILES
        .iter()
        .map(|(name, src)| LibraryModuleInfo {
            name,
            sha256: sha256_hex(src.as_bytes()),
            bytes: src.len(),
        })
        .collect();
    let mut error = None;
    let mut compiled = false;
    let mut exported_to = None;

    if let Some(dir) = export_dir {
        match export_library(dir) {
            Ok(()) => exported_to = Some(dir.display().to_string()),
            Err(err) => error = Some(err),
        }
    }
    if check_compile && error.is_none() {
        match lean {
            Some(tc) => {
                let tmp = std::env::temp_dir()
                    .join(format!("marqdo-skill-lib-check-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&tmp);
                match ensure_library(&tmp, tc) {
                    Ok(_) => compiled = true,
                    Err(err) => error = Some(err),
                }
                let _ = std::fs::remove_dir_all(&tmp);
            }
            None => {
                error = Some("Lean 4 toolchain not found; set MARQDO_PROOF_LEAN or --lean".into());
            }
        }
    }

    LibraryReport {
        schema: "marqdo.proof-library",
        bundled: true,
        mathlib_required: false,
        bundle_sha256: library_bundle_sha256(),
        modules,
        lean_toolchain: lean.map(|tc| tc.version.clone()),
        compiled,
        exported_to,
        error,
    }
}

/// Per-theorem outcome returned by Lean checking.
#[derive(Debug, Clone)]
pub struct ClaimOutcome {
    pub theorem: String,
    pub function: String,
    pub claim: String,
    pub status: Verdict,
    pub source_line: Option<u32>,
    pub detail: String,
}

/// Module-level Lean check result.
#[derive(Debug, Clone)]
pub struct LeanOutcome {
    pub status: Verdict,
    pub claims: Vec<ClaimOutcome>,
    pub log: String,
    pub span_map: Vec<(u32, u32)>,
}

/// Compile one self-contained Lean module against `import_root` (used by
/// modular assume-guarantee composition and replay).
pub fn compile_import_module(
    lean: &Toolchain,
    src: &Path,
    olean: &Path,
    import_root: &Path,
    timeout: Duration,
) -> Result<(), String> {
    let original = std::fs::read(src).map_err(|e| format!("cannot read {}: {e}", src.display()))?;
    let mut command = Command::new(&lean.lean);
    command
        .current_dir(import_root)
        .env("LEAN_PATH", import_root)
        .arg("-o")
        .arg(olean)
        .arg(src);
    let (log, status, timed_out) = run_with_timeout(&mut command, timeout)?;
    if timed_out {
        return Err(format!("proof.compose_timeout: {}", src.display()));
    }
    if status != Some(0) || !olean.is_file() {
        return Err(format!("proof.compose_lean_failed: {log}"));
    }
    if std::fs::read(src).map_err(|e| e.to_string())? != original {
        return Err("proof.compose_source_race: Lean source changed during verification".into());
    }
    Ok(())
}

/// Judge a generated SKILL Lean module with the Lean 4 kernel.
pub fn check_module(
    lean: &Toolchain,
    lib_dir: &Path,
    generated: &Path,
    generated_src: &str,
    timeout: Duration,
) -> Result<LeanOutcome, String> {
    let span_map = span_map_of(generated_src);
    let mut cmd = Command::new(&lean.lean);
    cmd.env("LEAN_PATH", lib_dir).arg(generated);
    let (log, code, timed_out) = run_with_timeout(&mut cmd, timeout)?;
    if timed_out {
        return Ok(LeanOutcome {
            status: Verdict::Error,
            claims: Vec::new(),
            log: format!("timeout after {}s\n{log}", timeout.as_secs()),
            span_map,
        });
    }

    let theorems = theorem_spans(generated_src);
    let mut claims = Vec::new();
    let mut any_unproved = false;
    let mut any_error = false;
    for (line_no, kind, message) in parse_lean_errors(&log) {
        let info = theorems
            .iter()
            .find(|t| line_no >= t.start && line_no <= t.end);
        let (theorem, claim, source_line) = match info {
            Some(t) => (
                t.name.clone(),
                t.claim.clone(),
                t.source_line.or_else(|| map_to_source(line_no, &span_map)),
            ),
            None => (
                String::new(),
                String::new(),
                map_to_source(line_no, &span_map),
            ),
        };
        let function = if theorem.is_empty() {
            String::new()
        } else {
            function_of_theorem(&theorem, &claim)
        };
        let status = match kind {
            ErrorKind::Unsolved => {
                any_unproved = true;
                Verdict::Unproved
            }
            ErrorKind::Other => {
                any_error = true;
                Verdict::Error
            }
        };
        claims.push(ClaimOutcome {
            theorem,
            function,
            claim,
            status,
            source_line,
            detail: message,
        });
    }

    for t in &theorems {
        if claims.iter().any(|c| c.theorem == t.name) {
            continue;
        }
        let (status, detail) = if t.has_sorry {
            (
                Verdict::Unverified,
                "tactic none: theorem scaffold emitted without proof".to_string(),
            )
        } else {
            (Verdict::Proved, String::new())
        };
        claims.push(ClaimOutcome {
            theorem: t.name.clone(),
            function: function_of_theorem(&t.name, &t.claim),
            claim: t.claim.clone(),
            status,
            source_line: t.source_line,
            detail,
        });
    }
    claims.sort_by(|a, b| a.theorem.cmp(&b.theorem));

    let status = if any_error || (code.unwrap_or(-1) != 0 && !any_unproved) {
        Verdict::Error
    } else if any_unproved {
        Verdict::Unproved
    } else {
        Verdict::Proved
    };
    Ok(LeanOutcome {
        status,
        claims,
        log,
        span_map,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ErrorKind {
    Unsolved,
    Other,
}

fn run_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
) -> Result<(String, Option<i32>, bool), String> {
    use std::io::Read;
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|err| format!("spawn lean failed: {err}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            if let Some(mut s) = child.stdout.take() {
                let _ = s.read_to_end(&mut stdout);
            }
            if let Some(mut s) = child.stderr.take() {
                let _ = s.read_to_end(&mut stderr);
            }
            let mut log = String::from_utf8_lossy(&stdout).to_string();
            log.push_str(&String::from_utf8_lossy(&stderr));
            return Ok((log, status.code(), false));
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok((String::new(), None, true));
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn parse_lean_errors(log: &str) -> Vec<(u32, ErrorKind, String)> {
    let mut out = Vec::new();
    for line in log.lines() {
        let Some(col_idx) = line.find(": error") else {
            continue;
        };
        let pos = &line[..col_idx];
        let message = line[col_idx..].trim_start_matches(": ").to_string();
        let fields: Vec<&str> = pos.rsplit(':').collect();
        let line_no: u32 = if let Ok(col) = fields[0].parse::<u32>() {
            fields.get(1).and_then(|s| s.parse().ok()).unwrap_or(col)
        } else {
            continue;
        };
        let kind = if message.contains("unsolved goals")
            || message.contains("omega could not prove")
            || message.contains("could not synthesize")
        {
            ErrorKind::Unsolved
        } else {
            ErrorKind::Other
        };
        out.push((line_no, kind, message));
    }
    out
}

pub fn span_map_of(src: &str) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for (idx, line) in src.lines().enumerate() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("-- mq: ") {
            if let Some(n) = rest.split(':').next().and_then(|s| s.parse::<u32>().ok()) {
                out.push(((idx + 1) as u32, n));
            }
        }
    }
    out
}

fn map_to_source(lean_line: u32, span_map: &[(u32, u32)]) -> Option<u32> {
    span_map
        .iter()
        .rev()
        .find(|(l, _)| *l <= lean_line)
        .map(|(_, m)| *m)
}

fn function_of_theorem(theorem: &str, claim: &str) -> String {
    let raw = theorem.trim_matches(['«', '»']);
    if !claim.is_empty() {
        let suffix = format!(".{claim}");
        if let Some(prefix) = raw.strip_suffix(&suffix) {
            return prefix.to_string();
        }
    }
    raw.split('.').next().unwrap_or(raw).to_string()
}

#[derive(Debug, Clone)]
pub struct TheoremInfo {
    pub name: String,
    pub start: u32,
    pub end: u32,
    pub claim: String,
    pub source_line: Option<u32>,
    pub has_sorry: bool,
}

pub fn theorem_spans(src: &str) -> Vec<TheoremInfo> {
    let lines: Vec<&str> = src.lines().collect();
    let mut out = Vec::new();
    let mut current: Option<(String, u32, String, Option<u32>)> = None;
    let mut pending: Option<(String, Option<u32>)> = None;
    for (idx, line) in lines.iter().enumerate() {
        let line_no = (idx + 1) as u32;
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("-- 定理 ") {
            let head = rest.split('（').next().unwrap_or(rest).trim().to_string();
            let mq = rest
                .rsplit_once("mq: ")
                .and_then(|(_, n)| n.trim_end_matches('）').trim().parse().ok());
            pending = Some((head, mq));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("theorem ") {
            if let Some((name, start, claim, mq)) = current.take() {
                out.push(theorem_info(src, name, start, line_no - 1, claim, mq));
            }
            if let Some(name) = rest.split_whitespace().next() {
                let (claim, mq) = pending.take().unwrap_or_default();
                current = Some((name.to_string(), line_no, claim, mq));
            }
        } else if current.is_some()
            && !trimmed.is_empty()
            && !line.starts_with(' ')
            && !line.starts_with('\t')
            && !trimmed.starts_with("--")
        {
            let (name, start, claim, mq) = current.take().unwrap();
            out.push(theorem_info(
                src,
                name,
                start,
                line_no.saturating_sub(1),
                claim,
                mq,
            ));
        }
    }
    if let Some((name, start, claim, mq)) = current {
        out.push(theorem_info(
            src,
            name,
            start,
            lines.len() as u32,
            claim,
            mq,
        ));
    }
    out
}

fn theorem_info(
    src: &str,
    name: String,
    start: u32,
    end: u32,
    claim: String,
    source_line: Option<u32>,
) -> TheoremInfo {
    let has_sorry = src
        .lines()
        .skip(start.saturating_sub(1) as usize)
        .take(end.saturating_sub(start) as usize + 1)
        .any(|l| l.contains("sorry"));
    TheoremInfo {
        name,
        start,
        end,
        claim,
        source_line,
        has_sorry,
    }
}
