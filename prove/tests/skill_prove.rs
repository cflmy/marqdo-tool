//! Integration tests for the migrated 2.9+ SKILL proof pipeline, zero-Mathlib
//! proof library, knowledge links, divergence guardrail, and modular composition.
//!
//! Real-CLI tests read `MARQDO_BIN` and skip explicitly when unset. Lean-backed
//! tests read `MARQDO_PROOF_LEAN` or `PATH`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn cli() -> Option<PathBuf> {
    std::env::var_os("MARQDO_BIN").map(PathBuf::from)
}

fn lean() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("MARQDO_PROOF_LEAN") {
        let path = PathBuf::from(p.trim());
        if path.is_file() {
            return Some(path);
        }
    }
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join(if cfg!(windows) { "lean.exe" } else { "lean" }))
        .find(|p| p.is_file())
}

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_marqdo-prove")
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".tmp")
        .join("tests")
        .join("skill_prove")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch");
    dir
}

fn run_json(
    args: &[&str],
    marqdo: Option<&Path>,
    lean_bin: Option<&Path>,
) -> (i32, serde_json::Value) {
    let mut cmd = Command::new(bin());
    cmd.args(args);
    if let Some(m) = marqdo {
        cmd.env("MARQDO_BIN", m);
    }
    if let Some(l) = lean_bin {
        cmd.env("MARQDO_PROOF_LEAN", l);
    } else {
        cmd.env_remove("MARQDO_PROOF_LEAN");
        cmd.env("PATH", "");
    }
    let out = cmd.output().expect("run marqdo-prove");
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
        panic!(
            "expected JSON stdout, got `{stdout}` ({e}); stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (code, parsed)
}

#[test]
fn library_reports_embedded_zero_mathlib_modules() {
    let dir = scratch("library_export");
    let export_dir = dir.join("exported");
    let (code, report) = run_json(
        &[
            "library",
            "--export",
            export_dir.to_str().unwrap(),
            "--json",
        ],
        None,
        None,
    );
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["bundled"], true);
    assert_eq!(report["mathlib_required"], false);
    assert_eq!(report["modules"].as_array().map(Vec::len), Some(3));
    for name in [
        "MarqdoProof.lean",
        "MarqdoModularProof.lean",
        "MarqdoEffects.lean",
        "lakefile.toml",
        "lean-toolchain",
    ] {
        assert!(export_dir.join(name).is_file(), "missing exported {name}");
    }
}

#[test]
fn library_check_compiles_with_real_lean() {
    let Some(lean_bin) = lean() else {
        eprintln!("skipping: no lean binary");
        return;
    };
    let (code, report) = run_json(&["library", "--check", "--json"], None, Some(&lean_bin));
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["compiled"], true);
    assert_eq!(report["mathlib_required"], false);
}

#[test]
fn build_info_includes_skill_proof_library() {
    let (code, info) = run_json(&["--build-info"], None, None);
    assert_eq!(code, 0);
    assert_eq!(info["skill_proof_library"]["bundled"], true);
    assert_eq!(info["skill_proof_library"]["mathlib_required"], false);
    assert_eq!(
        info["skill_proof_library"]["modules"]
            .as_array()
            .map(Vec::len),
        Some(3)
    );
}

#[test]
fn approval_offline_checks_and_never_claims_proved() {
    let Some(marqdo) = cli() else {
        eprintln!("skipping: MARQDO_BIN not set");
        return;
    };
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/approval.mq.md");
    let emit_dir = scratch("approval_offline");
    let (code, report) = run_json(
        &[
            "skill",
            entry.to_str().unwrap(),
            "--emit",
            emit_dir.to_str().unwrap(),
            "--no-cache",
            "--json",
        ],
        Some(&marqdo),
        None,
    );
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["tier"], "offline");
    assert_eq!(report["status"], "checked", "{report}");
    let links_path = emit_dir.join("knowledge-links.json");
    assert!(links_path.is_file());
    let links: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&links_path).unwrap()).unwrap();
    for link in links["links"].as_array().unwrap() {
        assert_eq!(
            link["usable_as_proved"], false,
            "offline checked must never be usable_as_proved: {link}"
        );
    }
}

#[test]
fn approval_proves_with_real_lean_and_caches() {
    let (Some(marqdo), Some(lean_bin)) = (cli(), lean()) else {
        eprintln!("skipping: MARQDO_BIN or lean not set");
        return;
    };
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/approval.mq.md");
    let emit_dir = scratch("approval_lean");
    let (code, report) = run_json(
        &[
            "skill",
            entry.to_str().unwrap(),
            "--emit",
            emit_dir.to_str().unwrap(),
            "--require-lean",
            "--no-cache",
            "--json",
        ],
        Some(&marqdo),
        Some(&lean_bin),
    );
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["status"], "proved", "{report}");
    assert_eq!(report["tier"], "lean");
    assert_eq!(report["cache_hit"], false);
    let links: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(emit_dir.join("knowledge-links.json")).unwrap(),
    )
    .unwrap();
    for link in links["links"].as_array().unwrap() {
        assert_eq!(link["status"], "proved", "{link}");
        assert_eq!(link["usable_as_proved"], true, "{link}");
    }

    // Second run hits cache without re-running Lean.
    let (code2, report2) = run_json(
        &[
            "skill",
            entry.to_str().unwrap(),
            "--emit",
            emit_dir.to_str().unwrap(),
            "--require-lean",
            "--json",
        ],
        Some(&marqdo),
        Some(&lean_bin),
    );
    assert_eq!(code2, 0, "{report2}");
    assert_eq!(report2["status"], "proved", "{report2}");
    assert_eq!(report2["cache_hit"], true);
}

#[test]
fn emit_is_byte_deterministic() {
    let Some(marqdo) = cli() else {
        eprintln!("skipping: MARQDO_BIN not set");
        return;
    };
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/approval.mq.md");
    let dir1 = scratch("det1");
    let dir2 = scratch("det2");
    let (c1, _) = run_json(
        &[
            "emit",
            entry.to_str().unwrap(),
            "--out",
            dir1.to_str().unwrap(),
            "--json",
        ],
        Some(&marqdo),
        None,
    );
    let (c2, _) = run_json(
        &[
            "emit",
            entry.to_str().unwrap(),
            "--out",
            dir2.to_str().unwrap(),
            "--json",
        ],
        Some(&marqdo),
        None,
    );
    assert_eq!(c1, 0);
    assert_eq!(c2, 0);
    let l1 = std::fs::read_to_string(dir1.join("Generated/approval.lean")).unwrap();
    let l2 = std::fs::read_to_string(dir2.join("Generated/approval.lean")).unwrap();
    assert_eq!(l1, l2, "emitted Lean must be byte-identical");
    let p1 = std::fs::read_to_string(dir1.join("plan.json")).unwrap();
    let p2 = std::fs::read_to_string(dir2.join("plan.json")).unwrap();
    assert_eq!(p1, p2, "emitted plan.json must be byte-identical");
}

#[test]
fn static_validation_catches_all_theorem_table_defects() {
    let Some(marqdo) = cli() else {
        eprintln!("skipping: MARQDO_BIN not set");
        return;
    };
    let dir = scratch("table_defects");
    let doc = dir.join("defects.mq.md");
    std::fs::write(
        &doc,
        r#"# 缺陷

## @exec 测

`params(结果: Int)`

| 定理 | 类型 | 结论 |
|---|---|---|
| 歧义 | Int | 结果 = 1 |

`x = 1`

| 定理 | 结论 |
|---|---|
| 错位 | 结果 = 1 |

`return x`

## @exec 重复

`params(n: Int)`

| 定理 | 结论 |
|---|---|
| 同名 | n > 0 |
| 同名 | n < 10 |
| 未知 | 不存在 > 0 |
| 谓词 | 未知谓词(轨迹) = 0 |

`return n`

## @exec 长度

`params(n: Int)`

`return n`
"#,
    )
    .unwrap();
    let (code, report) = run_json(
        &["audit", doc.to_str().unwrap(), "--json"],
        Some(&marqdo),
        None,
    );
    assert_eq!(code, 1, "{report}");
    let codes: Vec<&str> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["code"].as_str())
        .collect();
    for expected in [
        "proof.claim_ambiguous",
        "proof.claim_misplaced",
        "proof.claim_duplicate",
        "proof.claim_unknown_symbol",
        "proof.claim_unsupported",
        "proof.name_shadow",
    ] {
        assert!(
            codes.contains(&expected),
            "missing diagnostic `{expected}` in {codes:?}"
        );
    }
}

#[test]
fn rejects_loop_and_recursion_and_allows_opaque() {
    let Some(marqdo) = cli() else {
        eprintln!("skipping: MARQDO_BIN not set");
        return;
    };
    let dir = scratch("subset");
    let doc = dir.join("subset.mq.md");
    std::fs::write(
        &doc,
        r#"# 子集

## @exec 循环

`params(n: Int)`

`while n > 0`

`n = n - 1`

`end`

`return n`

## @exec 递归

`params(n: Int)`

`if n <= 0`

`return 0`

`else`

`return 递归(n=n - 1)`

`end`
"#,
    )
    .unwrap();
    let (_, report) = run_json(
        &["audit", doc.to_str().unwrap(), "--json"],
        Some(&marqdo),
        None,
    );
    let mut rejected_codes = Vec::new();
    for f in report["functions"].as_array().unwrap() {
        assert_eq!(f["verdict"], "rejected", "{f}");
        for r in f["rejected"].as_array().unwrap() {
            rejected_codes.push(r["code"].as_str().unwrap().to_string());
        }
    }
    assert!(rejected_codes.contains(&"proof.while".to_string()));
    assert!(rejected_codes.contains(&"proof.recursion".to_string()));

    let (code2, report2) = run_json(
        &[
            "audit",
            doc.to_str().unwrap(),
            "--allow-opaque",
            "循环",
            "--allow-opaque",
            "递归",
            "--json",
        ],
        Some(&marqdo),
        None,
    );
    assert_eq!(code2, 0, "{report2}");
    for f in report2["functions"].as_array().unwrap() {
        assert_ne!(f["verdict"], "rejected", "{f}");
    }
}

#[test]
fn fault_inject_offline_claim_triggers_divergence_guardrail() {
    let (Some(marqdo), Some(lean_bin)) = (cli(), lean()) else {
        eprintln!("skipping: MARQDO_BIN or lean not set");
        return;
    };
    let dir = scratch("divergence");
    let doc = dir.join("false.mq.md");
    std::fs::write(
        &doc,
        r#"# 反例

## @exec 假命题

`params(n: Int)`

| 定理 | 结论 | 策略 |
|---|---|---|
| 假的 | 长度(轨迹) = 5 | auto |

`return n`
"#,
    )
    .unwrap();
    let (code, report) = run_json(
        &[
            "skill",
            doc.to_str().unwrap(),
            "--fault-inject",
            "offline-claim",
            "--no-cache",
            "--emit",
            dir.join("out").to_str().unwrap(),
            "--json",
        ],
        Some(&marqdo),
        Some(&lean_bin),
    );
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["status"], "error", "{report}");
    let codes: Vec<&str> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["code"].as_str())
        .collect();
    assert!(codes.contains(&"proof.divergence"), "{report}");
}

#[test]
fn modular_compose_and_replay_with_real_lean() {
    let (Some(marqdo), Some(lean_bin)) = (cli(), lean()) else {
        eprintln!("skipping: MARQDO_BIN or lean not set");
        return;
    };
    let dir = scratch("compose");
    let example_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/modular-compose");
    let caller_copy = dir.join("caller.mq.md");
    let callee_copy = dir.join("callee.mq.md");
    std::fs::copy(example_dir.join("caller.mq.md"), &caller_copy).unwrap();
    std::fs::copy(example_dir.join("callee.mq.md"), &callee_copy).unwrap();
    let out_dir = dir.join("composed");

    let (code, report) = run_json(
        &[
            "compose",
            caller_copy.to_str().unwrap(),
            "--root",
            dir.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
            "--json",
        ],
        Some(&marqdo),
        Some(&lean_bin),
    );
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["status"], "ok", "{report}");
    let cert_path = report["certificates"][0]["certificate"].as_str().unwrap();

    // Replay on unmodified sources passes.
    let (rc, replay) = run_json(
        &[
            "compose-replay",
            cert_path,
            caller_copy.to_str().unwrap(),
            "--root",
            dir.to_str().unwrap(),
            "--json",
        ],
        Some(&marqdo),
        Some(&lean_bin),
    );
    assert_eq!(rc, 0, "{replay}");
    assert_eq!(replay["status"], "replayed");

    // Mutate callee source -> replay MUST fail closed.
    let orig = std::fs::read_to_string(&callee_copy).unwrap();
    std::fs::write(&callee_copy, format!("{orig}\n注释变动\n")).unwrap();
    let (rc2, replay2) = run_json(
        &[
            "compose-replay",
            cert_path,
            caller_copy.to_str().unwrap(),
            "--root",
            dir.to_str().unwrap(),
            "--json",
        ],
        Some(&marqdo),
        Some(&lean_bin),
    );
    assert_eq!(rc2, 1, "{replay2}");
    assert_eq!(replay2["status"], "error");
}

#[test]
fn check_hints_skill_command_when_exec_theorem_tables_present() {
    let Some(marqdo) = cli() else {
        eprintln!("skipping: MARQDO_BIN not set");
        return;
    };
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/approval.mq.md");
    let (code, report) = run_json(
        &["check", entry.to_str().unwrap(), "--json"],
        Some(&marqdo),
        None,
    );
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["targets"].as_array().map(Vec::len), Some(0));
    let hint = report["diagnostics"][0]["hint"].as_str().unwrap_or("");
    assert!(hint.contains("marqdo prove skill"), "{report}");
}
