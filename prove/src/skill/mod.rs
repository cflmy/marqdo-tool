//! Migrated 2.9+ SKILL control-plane proof pipeline powered by the bundled
//! zero-Mathlib Lean 4 proof library (`lean/skill-proof/`).
//!
//! Three core guarantees:
//! 1. Honesty: offline `checked` is never reported as Lean `proved`.
//! 2. Monotonicity: if offline decides `checked` or `unproved` and Lean
//!    disagrees, the command fails loudly with `proof.divergence`.
//! 3. Zero execution: operates purely on versionless `marqdo.analysis`.

pub mod cache;
pub mod driver;
pub mod emit;
pub mod ir;
pub mod lower;
pub mod modular;
pub mod offline;
pub mod proof_check;
pub mod types;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::analysis::AnalysisBackend;
use crate::sha256_hex;

/// Verification tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Lean,
    Offline,
    None,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Lean => "lean",
            Tier::Offline => "offline",
            Tier::None => "none",
        }
    }
}

/// Honest status ladder: `error > unproved > rejected > unverified > checked > proved`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Proved,
    Checked,
    Unverified,
    Unproved,
    Rejected,
    Error,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Proved => "proved",
            Verdict::Checked => "checked",
            Verdict::Unverified => "unverified",
            Verdict::Unproved => "unproved",
            Verdict::Rejected => "rejected",
            Verdict::Error => "error",
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            Verdict::Proved => 0,
            Verdict::Checked => 1,
            Verdict::Unverified => 2,
            Verdict::Rejected => 3,
            Verdict::Unproved => 4,
            Verdict::Error => 5,
        }
    }

    pub fn worst(a: Verdict, b: Verdict) -> Verdict {
        if a.rank() >= b.rank() {
            a
        } else {
            b
        }
    }

    pub fn exit_code(self, require_lean: bool) -> u8 {
        match self {
            Verdict::Error | Verdict::Unproved => 1,
            Verdict::Rejected | Verdict::Unverified | Verdict::Checked if require_lean => 2,
            _ => 0,
        }
    }
}

/// CLI options for `skill`, `emit`, and `audit`.
#[derive(Debug, Clone)]
pub struct SkillOptions {
    pub entry: PathBuf,
    pub root: Option<PathBuf>,
    pub all: bool,
    pub max_files: usize,
    pub only: Vec<String>,
    pub allow_opaque: Vec<String>,
    pub emit_dir: Option<PathBuf>,
    pub require_lean: bool,
    pub report_only: bool,
    pub no_cache: bool,
    pub lean: Option<PathBuf>,
    pub timeout: Duration,
    pub judge: bool,
    pub fault_inject_offline_claim: bool,
    pub json: bool,
}

impl Default for SkillOptions {
    fn default() -> Self {
        Self {
            entry: PathBuf::new(),
            root: None,
            all: false,
            max_files: 200,
            only: Vec::new(),
            allow_opaque: Vec::new(),
            emit_dir: None,
            require_lean: false,
            report_only: false,
            no_cache: false,
            lean: None,
            timeout: Duration::from_secs(120),
            judge: true,
            fault_inject_offline_claim: false,
            json: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ClaimReport {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub premise: Option<String>,
    pub conclusion: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tactic: Option<String>,
    pub status: Verdict,
    pub decided_by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FunctionReport {
    pub name: String,
    pub id: String,
    pub verdict: Verdict,
    pub tier: Tier,
    pub ops: Vec<(String, String)>,
    pub inlined: Vec<String>,
    pub rejected: Vec<DiagOut>,
    pub claims: Vec<ClaimReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiagOut {
    pub code: String,
    pub severity: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkillReport {
    pub schema: &'static str,
    pub schema_version: u32,
    pub entry: String,
    pub status: Verdict,
    pub tier: Tier,
    pub source_sha256: String,
    pub analysis_digest: String,
    pub library_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toolchain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emitted_dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub knowledge_links: Option<String>,
    pub functions: Vec<FunctionReport>,
    pub diagnostics: Vec<DiagOut>,
    pub cache_hit: bool,
}

impl SkillReport {
    pub fn render_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "entry: {}\nstatus: {} (tier: {}, library: {})\n",
            self.entry,
            self.status.as_str(),
            self.tier.as_str(),
            &self.library_sha256[..12.min(self.library_sha256.len())]
        ));
        if let Some(tc) = &self.toolchain {
            out.push_str(&format!("toolchain: {tc}\n"));
        }
        if let Some(dir) = &self.emitted_dir {
            out.push_str(&format!("artifacts: {dir}\n"));
        }
        for fun in &self.functions {
            out.push_str(&format!(
                "\n{}  {}  (tier: {}, ops: {}, claims: {})\n",
                fun.verdict.as_str(),
                fun.name,
                fun.tier.as_str(),
                fun.ops.len(),
                fun.claims.len()
            ));
            for claim in &fun.claims {
                out.push_str(&format!(
                    "  [{}] {} ({}): {}\n",
                    claim.status.as_str(),
                    claim.id,
                    claim.decided_by,
                    claim.conclusion
                ));
                if let Some(ev) = &claim.evidence {
                    out.push_str(&format!("    evidence: {ev}\n"));
                }
            }
            for r in &fun.rejected {
                out.push_str(&format!("  rejected [{}] {}\n", r.code, r.message));
            }
        }
        for diag in &self.diagnostics {
            out.push_str(&format!(
                "{} [{}] {}\n",
                diag.severity, diag.code, diag.message
            ));
        }
        out
    }
}

/// Run `marqdo-prove skill` / `emit` / `audit` for a single file.
pub fn run_file(options: &SkillOptions) -> SkillReport {
    let lib_sha = driver::library_bundle_sha256();
    let marqdo = match find_marqdo_bin() {
        Ok(bin) => bin,
        Err(msg) => return error_report(&options.entry, &lib_sha, "backend.unavailable", msg),
    };
    let root = match AnalysisBackend::discover_root(&options.entry, options.root.as_deref()) {
        Ok(r) => r,
        Err(f) => return error_report(&options.entry, &lib_sha, f.code, f.message),
    };
    let work_dir = root.join(".marqdo/prove/skill-work");
    let backend = match AnalysisBackend::new(marqdo, work_dir.join("analysis")) {
        Ok(b) => b,
        Err(f) => return error_report(&options.entry, &lib_sha, f.code, f.message),
    };
    let snapshot = match backend.load(&options.entry, &root) {
        Ok(s) => s,
        Err(f) => return error_report(&options.entry, &lib_sha, f.code, f.message),
    };

    let lowered_mod = lower::lower_snapshot(&snapshot, &options.only, &options.allow_opaque);
    let plan = lowered_mod.plan;
    let plan_json = plan.to_stable_json();
    let plan_sha = sha256_hex(plan_json.as_bytes());
    let stem = emit::stem_of(&plan.module);
    let (lean_name, lean_src) = emit::emit_module(&plan, &stem);
    let module_sha = sha256_hex(lean_src.as_bytes());

    let mut diagnostics: Vec<DiagOut> = lowered_mod.diagnostics.iter().map(diag_out).collect();
    let mut functions = Vec::new();
    for item in &lowered_mod.lowered {
        for td in &item.table_diagnostics {
            diagnostics.push(diag_out(td));
        }
        match &item.plan {
            Some(fn_plan) => {
                let typed = types::typecheck(fn_plan, true);
                for td in &typed.diagnostics {
                    diagnostics.push(diag_out(td));
                }
                let claims = fn_plan
                    .claims
                    .iter()
                    .map(|c| ClaimReport {
                        id: c.id.clone(),
                        premise: c.premise.clone(),
                        conclusion: c.conclusion.clone(),
                        tactic: c.tactic.clone(),
                        status: Verdict::Unverified,
                        decided_by: "none".into(),
                        source_line: Some(c.line),
                        evidence: None,
                    })
                    .collect();
                functions.push(FunctionReport {
                    name: item.display.clone(),
                    id: item.id.clone(),
                    verdict: Verdict::Unverified,
                    tier: Tier::None,
                    ops: fn_plan
                        .ops
                        .iter()
                        .map(|op| (op.id.clone(), op.effect.clone()))
                        .collect(),
                    inlined: fn_plan.inlined.clone(),
                    rejected: Vec::new(),
                    claims,
                });
            }
            None => {
                functions.push(FunctionReport {
                    name: item.display.clone(),
                    id: item.id.clone(),
                    verdict: Verdict::Rejected,
                    tier: Tier::None,
                    ops: Vec::new(),
                    inlined: Vec::new(),
                    rejected: item.rejected.iter().map(diag_out).collect(),
                    claims: Vec::new(),
                });
            }
        }
    }

    // Write deterministic artifacts (`plan.json` + `Generated/<stem>.lean`).
    let artifact_dir = options.emit_dir.clone().unwrap_or_else(|| {
        root.join(".marqdo/prove/skill")
            .join(&plan.source_sha256[..8.min(plan.source_sha256.len())])
    });
    let generated_dir = artifact_dir.join("Generated");
    let generated_path = generated_dir.join(&lean_name);
    if let Err(err) = std::fs::create_dir_all(&generated_dir)
        .and_then(|_| std::fs::write(artifact_dir.join("plan.json"), &plan_json))
        .and_then(|_| std::fs::write(&generated_path, &lean_src))
    {
        return error_report(
            &options.entry,
            &lib_sha,
            "backend.io",
            format!(
                "cannot write artifacts to {}: {err}",
                artifact_dir.display()
            ),
        );
    }

    if !options.judge {
        let status = aggregate_status(&functions, &diagnostics);
        return SkillReport {
            schema: "marqdo.skill-prove",
            schema_version: 1,
            entry: snapshot.canonical_path.display().to_string(),
            status,
            tier: Tier::None,
            source_sha256: plan.source_sha256,
            analysis_digest: plan.analysis_digest,
            library_sha256: lib_sha,
            toolchain: None,
            emitted_dir: Some(artifact_dir.display().to_string()),
            knowledge_links: None,
            functions,
            diagnostics,
            cache_hit: false,
        };
    }

    // 1. Run offline symbolic execution (F1–F5) first — never emits `proved`.
    let mut offline_claims: Vec<(String, String, Verdict, Option<String>)> = Vec::new();
    for item in &lowered_mod.lowered {
        let Some(fn_plan) = &item.plan else {
            continue;
        };
        let paths = offline::execute(fn_plan);
        let fun_report = functions.iter_mut().find(|f| f.id == fn_plan.id);
        if let Some(fr) = fun_report {
            for claim in &mut fr.claims {
                let verdict = if options.fault_inject_offline_claim {
                    offline::OfflineVerdict::Checked { cases: 1 }
                } else {
                    offline::check_claim(&paths, claim.premise.as_deref(), &claim.conclusion)
                };
                match verdict {
                    offline::OfflineVerdict::Checked { cases } => {
                        claim.status = Verdict::Checked;
                        claim.decided_by = "trace".into();
                        claim.evidence = Some(format!("offline checked across {cases} path(s)"));
                    }
                    offline::OfflineVerdict::Unproved { counterexample } => {
                        claim.status = Verdict::Unproved;
                        claim.decided_by = "trace".into();
                        claim.evidence = counterexample.map(|ce| {
                            let vars = ce
                                .assignments
                                .iter()
                                .map(|(k, v)| format!("{k} = {v}"))
                                .collect::<Vec<_>>()
                                .join(", ");
                            if vars.is_empty() {
                                ce.detail
                            } else {
                                format!("counterexample: {vars} ({})", ce.detail)
                            }
                        });
                    }
                    offline::OfflineVerdict::Unverified { reason } => {
                        claim.status = Verdict::Unverified;
                        claim.decided_by = "trace".into();
                        claim.evidence = Some(reason);
                    }
                }
                offline_claims.push((
                    fr.name.clone(),
                    claim.id.clone(),
                    claim.status,
                    claim.evidence.clone(),
                ));
            }
            if !fr.claims.is_empty() {
                fr.verdict = fr
                    .claims
                    .iter()
                    .map(|c| c.status)
                    .fold(Verdict::Checked, Verdict::worst);
                fr.tier = Tier::Offline;
            } else {
                fr.verdict = Verdict::Checked;
                fr.tier = Tier::Offline;
            }
        }
    }

    // 2. Discover Lean 4 toolchain (optional unless `--require-lean`).
    let lean = match driver::Toolchain::discover(options.lean.as_deref()) {
        Ok(tc) => tc,
        Err(msg) => {
            return error_report(&options.entry, &lib_sha, "proof.lean_missing", msg);
        }
    };

    let Some(lean) = lean else {
        let cert = build_certificate(
            &plan,
            &plan_sha,
            &lib_sha,
            "offline",
            &module_sha,
            &functions,
            Vec::new(),
        );
        let _ = cache::store(&artifact_dir, &cert);
        let klinks = cache::write_knowledge_links(&artifact_dir, &plan, &cert).ok();
        let status = aggregate_status(&functions, &diagnostics);
        return SkillReport {
            schema: "marqdo.skill-prove",
            schema_version: 1,
            entry: snapshot.canonical_path.display().to_string(),
            status,
            tier: Tier::Offline,
            source_sha256: plan.source_sha256,
            analysis_digest: plan.analysis_digest,
            library_sha256: lib_sha,
            toolchain: None,
            emitted_dir: Some(artifact_dir.display().to_string()),
            knowledge_links: klinks,
            functions,
            diagnostics,
            cache_hit: false,
        };
    };

    // 3. Check content-addressed cache (only skip Lean if key matches AND no fault injection).
    let key = cache::cache_key(
        &plan.source_sha256,
        &plan_sha,
        &lib_sha,
        &lean.version,
        env!("CARGO_PKG_VERSION"),
    );
    if !options.no_cache && !options.fault_inject_offline_claim {
        if let Some(cached) = cache::load(&artifact_dir, &key) {
            for fr in &mut functions {
                if fr.verdict == Verdict::Rejected {
                    continue;
                }
                for claim in &mut fr.claims {
                    if let Some(rec) = cached
                        .claims
                        .iter()
                        .find(|r| r.function == fr.name && r.id == claim.id)
                    {
                        claim.status = rec.status;
                        claim.decided_by = rec.decided_by.clone();
                        claim.source_line = rec.source_line.or(claim.source_line);
                    }
                }
                fr.verdict = fr
                    .claims
                    .iter()
                    .map(|c| c.status)
                    .fold(Verdict::Proved, Verdict::worst);
                fr.tier = Tier::Lean;
            }
            let klinks = cache::write_knowledge_links(&artifact_dir, &plan, &cached).ok();
            let status = aggregate_status(&functions, &diagnostics);
            return SkillReport {
                schema: "marqdo.skill-prove",
                schema_version: 1,
                entry: snapshot.canonical_path.display().to_string(),
                status,
                tier: Tier::Lean,
                source_sha256: plan.source_sha256,
                analysis_digest: plan.analysis_digest,
                library_sha256: lib_sha,
                toolchain: Some(lean.version),
                emitted_dir: Some(artifact_dir.display().to_string()),
                knowledge_links: klinks,
                functions,
                diagnostics,
                cache_hit: true,
            };
        }
    }

    // 4. Compile embedded zero-Mathlib proof library into content-hashed cache.
    let (lib_dir, _) = match driver::ensure_library(&work_dir, &lean) {
        Ok(res) => res,
        Err(msg) => return error_report(&options.entry, &lib_sha, "proof.library_failed", msg),
    };

    // 5. Run Lean 4 kernel check & enforce monotonicity guardrail!
    let lean_outcome =
        match driver::check_module(&lean, &lib_dir, &generated_path, &lean_src, options.timeout) {
            Ok(o) => o,
            Err(msg) => return error_report(&options.entry, &lib_sha, "proof.lean_failed", msg),
        };

    let mut divergence = false;
    for fr in &mut functions {
        if fr.verdict == Verdict::Rejected {
            continue;
        }
        let mut any_lean_claim = false;
        for claim in &mut fr.claims {
            let offline_status = offline_claims
                .iter()
                .find(|(fn_name, cid, _, _)| fn_name == &fr.name && cid == &claim.id)
                .map(|(_, _, st, _)| *st)
                .unwrap_or(Verdict::Unverified);
            if let Some(lc) = lean_outcome
                .claims
                .iter()
                .find(|c| c.function == fr.name && c.claim == claim.id)
            {
                any_lean_claim = true;
                // Monotonicity guardrail: offline must NEVER beat Lean!
                if offline_status == Verdict::Checked && lc.status == Verdict::Unproved {
                    divergence = true;
                    diagnostics.push(DiagOut {
                        code: "proof.divergence".into(),
                        severity: "error".into(),
                        message: format!(
                            "monotonicity violation on `{}.{}`: offline claimed `checked`, Lean reported `unproved` ({})",
                            fr.name, claim.id, lc.detail
                        ),
                        hint: Some("tighten the offline fragment or inspect the generated Lean proof".into()),
                    });
                } else if offline_status == Verdict::Unproved && lc.status == Verdict::Proved {
                    divergence = true;
                    diagnostics.push(DiagOut {
                        code: "proof.divergence".into(),
                        severity: "error".into(),
                        message: format!(
                            "monotonicity violation on `{}.{}`: offline reported `unproved`, Lean proved it",
                            fr.name, claim.id
                        ),
                        hint: Some("tighten offline refutation so it never rejects a valid theorem".into()),
                    });
                }
                claim.status = lc.status;
                claim.decided_by = "lean".into();
                claim.source_line = lc.source_line.or(claim.source_line);
                if !lc.detail.is_empty() {
                    claim.evidence = match &claim.evidence {
                        Some(prev)
                            if offline_status == Verdict::Unproved
                                && lc.status == Verdict::Unproved =>
                        {
                            Some(format!("{prev}; lean: {}", lc.detail))
                        }
                        _ => Some(lc.detail.clone()),
                    };
                }
            }
        }
        if any_lean_claim {
            fr.verdict = fr
                .claims
                .iter()
                .map(|c| c.status)
                .fold(Verdict::Proved, Verdict::worst);
            fr.tier = Tier::Lean;
        } else if fr.claims.is_empty() && lean_outcome.status == Verdict::Proved {
            fr.verdict = Verdict::Proved;
            fr.tier = Tier::Lean;
        }
    }

    if lean_outcome.status == Verdict::Error {
        diagnostics.push(DiagOut {
            code: "proof.lean_error".into(),
            severity: "error".into(),
            message: format!(
                "Lean reported a compilation error: {}",
                lean_outcome
                    .log
                    .lines()
                    .take(20)
                    .collect::<Vec<_>>()
                    .join(" | ")
            ),
            hint: None,
        });
    }

    let cert = build_certificate(
        &plan,
        &plan_sha,
        &lib_sha,
        &lean.version,
        &module_sha,
        &functions,
        lean_outcome.span_map,
    );
    if !divergence {
        let _ = cache::store(&artifact_dir, &cert);
    }
    let klinks = cache::write_knowledge_links(&artifact_dir, &plan, &cert).ok();
    let status = if divergence || lean_outcome.status == Verdict::Error {
        Verdict::Error
    } else {
        aggregate_status(&functions, &diagnostics)
    };

    SkillReport {
        schema: "marqdo.skill-prove",
        schema_version: 1,
        entry: snapshot.canonical_path.display().to_string(),
        status,
        tier: Tier::Lean,
        source_sha256: plan.source_sha256,
        analysis_digest: plan.analysis_digest,
        library_sha256: lib_sha,
        toolchain: Some(lean.version),
        emitted_dir: Some(artifact_dir.display().to_string()),
        knowledge_links: klinks,
        functions,
        diagnostics,
        cache_hit: false,
    }
}

/// Run `marqdo-prove skill --all` on a directory.
pub fn run_all(options: &SkillOptions) -> serde_json::Value {
    let mut files = Vec::new();
    collect_mq_files(&options.entry, options.max_files, &mut files);
    files.sort();
    let mut reports = Vec::new();
    let mut worst = Verdict::Proved;
    for file in files {
        let mut opts = options.clone();
        opts.entry = file;
        opts.all = false;
        let report = run_file(&opts);
        worst = Verdict::worst(worst, report.status);
        reports.push(report);
    }
    serde_json::json!({
        "kind": "prove-all",
        "status": worst.as_str(),
        "files": reports,
    })
}

fn collect_mq_files(dir: &Path, max_files: usize, out: &mut Vec<PathBuf>) {
    if out.len() >= max_files {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= max_files {
            break;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if matches!(
            name,
            "target" | "dist" | "node_modules" | ".git" | ".marqdo" | ".lake"
        ) {
            continue;
        }
        if path.is_dir() {
            collect_mq_files(&path, max_files, out);
        } else if name.ends_with(".mq.md") {
            out.push(path);
        }
    }
}

pub fn run_compose(
    entry: &Path,
    root: Option<&Path>,
    out_dir: Option<&Path>,
    lean_path: Option<&Path>,
    timeout: Duration,
) -> Result<serde_json::Value, String> {
    let lean = driver::Toolchain::discover(lean_path)?.ok_or_else(|| {
        "proof.lean_missing: compose requires Lean 4 (set MARQDO_PROOF_LEAN or --lean)".to_string()
    })?;
    let marqdo = find_marqdo_bin()?;
    let root = AnalysisBackend::discover_root(entry, root).map_err(|e| e.message)?;
    let work_dir = root.join(".marqdo/prove/skill-work");
    let backend = AnalysisBackend::new(marqdo, work_dir.join("analysis")).map_err(|e| e.message)?;
    let snapshot = backend.load(entry, &root).map_err(|e| e.message)?;
    let out = out_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root.join(".marqdo/prove/composed"));
    modular::compose(&snapshot, &out, &lean, timeout)
}

pub fn run_compose_replay(
    certificate: &Path,
    entry: &Path,
    root: Option<&Path>,
    lean_path: Option<&Path>,
    timeout: Duration,
) -> Result<serde_json::Value, String> {
    let lean = driver::Toolchain::discover(lean_path)?.ok_or_else(|| {
        "proof.lean_missing: compose-replay requires Lean 4 (set MARQDO_PROOF_LEAN or --lean)"
            .to_string()
    })?;
    let marqdo = find_marqdo_bin()?;
    let root = AnalysisBackend::discover_root(entry, root).map_err(|e| e.message)?;
    let work_dir = root.join(".marqdo/prove/skill-work");
    let backend = AnalysisBackend::new(marqdo, work_dir.join("analysis")).map_err(|e| e.message)?;
    let snapshot = backend.load(entry, &root).map_err(|e| e.message)?;
    modular::replay(&snapshot, certificate, &lean, timeout)
}

pub fn clean(root: &Path) -> Result<usize, String> {
    let target = root.join(".marqdo/prove");
    if !target.exists() {
        return Ok(0);
    }
    let count = std::fs::read_dir(&target)
        .map_err(|e| format!("cannot read {}: {e}", target.display()))?
        .count();
    std::fs::remove_dir_all(&target)
        .map_err(|e| format!("cannot remove {}: {e}", target.display()))?;
    Ok(count)
}

fn build_certificate(
    plan: &ir::Plan,
    plan_sha: &str,
    lib_sha: &str,
    toolchain: &str,
    module_sha: &str,
    functions: &[FunctionReport],
    span_map: Vec<(u32, u32)>,
) -> cache::Certificate {
    let key = cache::cache_key(
        &plan.source_sha256,
        plan_sha,
        lib_sha,
        toolchain,
        env!("CARGO_PKG_VERSION"),
    );
    let mut claims = Vec::new();
    let mut status = if toolchain == "offline" {
        Verdict::Checked
    } else {
        Verdict::Proved
    };
    for fr in functions {
        if fr.verdict == Verdict::Rejected {
            status = Verdict::worst(status, Verdict::Rejected);
            continue;
        }
        status = Verdict::worst(status, fr.verdict);
        for c in &fr.claims {
            claims.push(cache::ClaimRecord {
                id: c.id.clone(),
                function: fr.name.clone(),
                function_id: fr.id.clone(),
                unit_id: plan
                    .functions
                    .iter()
                    .find(|f| f.id == fr.id)
                    .map(|f| f.unit_id.clone())
                    .unwrap_or_default(),
                status: c.status,
                decided_by: c.decided_by.clone(),
                source_line: c.source_line,
            });
        }
    }
    cache::Certificate {
        key,
        status,
        tier: if toolchain == "offline" {
            "offline"
        } else {
            "lean"
        },
        source_sha256: plan.source_sha256.clone(),
        analysis_digest: plan.analysis_digest.clone(),
        library_sha256: lib_sha.to_string(),
        toolchain: toolchain.to_string(),
        module_sha256: module_sha.to_string(),
        claims,
        span_map,
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

fn aggregate_status(functions: &[FunctionReport], diagnostics: &[DiagOut]) -> Verdict {
    let mut worst = if diagnostics.iter().any(|d| d.severity == "error") {
        Verdict::Error
    } else {
        Verdict::Proved
    };
    if functions.is_empty() && worst == Verdict::Proved {
        return Verdict::Checked;
    }
    for fun in functions {
        worst = Verdict::worst(worst, fun.verdict);
    }
    worst
}

fn diag_out(d: &crate::Diagnostic) -> DiagOut {
    DiagOut {
        code: d.code.to_string(),
        severity: d.severity.as_str().to_string(),
        message: d.message.clone(),
        hint: d.hint.clone(),
    }
}

fn error_report(entry: &Path, lib_sha: &str, code: &str, message: String) -> SkillReport {
    SkillReport {
        schema: "marqdo.skill-prove",
        schema_version: 1,
        entry: entry.display().to_string(),
        status: Verdict::Error,
        tier: Tier::None,
        source_sha256: String::new(),
        analysis_digest: String::new(),
        library_sha256: lib_sha.to_string(),
        toolchain: None,
        emitted_dir: None,
        knowledge_links: None,
        functions: Vec::new(),
        diagnostics: vec![DiagOut {
            code: code.to_string(),
            severity: "error".into(),
            message,
            hint: None,
        }],
        cache_hit: false,
    }
}

fn find_marqdo_bin() -> Result<PathBuf, String> {
    let bin = std::env::var_os("MARQDO_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(if cfg!(windows) {
                "marqdo.exe"
            } else {
                "marqdo"
            })
        });
    if bin.is_absolute() {
        return Ok(bin);
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(&bin);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err("cannot find `marqdo` CLI; set MARQDO_BIN to its absolute path".into())
}
