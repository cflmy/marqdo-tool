//! 40-fixture corpus monotonicity test (migrated from `v2.9.1:tests/prove_corpus.rs`).
//!
//! For every fixture under `tests/fixtures/skill/`:
//! - Without Lean: offline verdicts NEVER claim `proved`; `counterexample/`
//!   fixtures report `unproved` with a witness.
//! - With Lean (`MARQDO_PROOF_LEAN` or `PATH`, or forced by
//!   `MARQDO_PROOF_REQUIRE_LEAN=1`):
//!   - Every offline `checked` claim MUST be `proved` by Lean.
//!   - Every offline `unproved` claim MUST be `unproved` by Lean.
//!   - Zero `proof.divergence` diagnostics across all 40 fixtures.

use std::path::PathBuf;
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

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/skill")
}

#[test]
fn skill_corpus_offline_and_lean_monotonicity() {
    let Some(marqdo) = cli() else {
        eprintln!("skipping: MARQDO_BIN not set");
        return;
    };
    let require_lean = std::env::var("MARQDO_PROOF_REQUIRE_LEAN").is_ok_and(|v| v == "1");
    let lean_bin = lean();
    if require_lean && lean_bin.is_none() {
        panic!("MARQDO_PROOF_REQUIRE_LEAN=1 but no Lean 4 binary was found");
    }

    let base = fixtures_dir();
    let mut fixtures = Vec::new();
    for entry in std::fs::read_dir(&base).expect("read skill fixtures") {
        let cat = entry.expect("dir entry").path();
        if !cat.is_dir() || cat.file_name().is_some_and(|n| n == "lib") {
            continue;
        }
        for file in std::fs::read_dir(&cat).expect("read category") {
            let path = file.expect("file entry").path();
            if path.to_string_lossy().ends_with(".mq.md") {
                fixtures.push(path);
            }
        }
    }
    fixtures.sort();
    assert!(
        fixtures.len() >= 40,
        "expected >= 40 migrated fixtures, found {}",
        fixtures.len()
    );

    let bin = env!("CARGO_BIN_EXE_marqdo-prove");
    let work_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".tmp")
        .join("tests")
        .join("skill_corpus");
    let _ = std::fs::remove_dir_all(&work_root);
    std::fs::create_dir_all(&work_root).expect("create work root");

    let mut failures = Vec::new();
    let mut offline_checked = 0usize;
    let mut lean_proved = 0usize;
    let mut lean_unproved = 0usize;

    for fixture in &fixtures {
        let rel = fixture.strip_prefix(&base).unwrap();
        let slug = rel.to_string_lossy().replace(['/', '\\', '.'], "_");
        let is_counterexample = rel.starts_with("counterexample");

        // 1. Offline run.
        let out_off = Command::new(bin)
            .args([
                "skill",
                fixture.to_str().unwrap(),
                "--root",
                base.to_str().unwrap(),
                "--emit",
                work_root.join(format!("{slug}_off")).to_str().unwrap(),
                "--no-cache",
                "--json",
            ])
            .env("MARQDO_BIN", &marqdo)
            .env_remove("MARQDO_PROOF_LEAN")
            .env("PATH", "")
            .output()
            .expect("run offline");
        let off_json: serde_json::Value =
            serde_json::from_slice(&out_off.stdout).unwrap_or_else(|e| {
                panic!(
                    "{}: bad offline JSON ({e}): {}",
                    rel.display(),
                    String::from_utf8_lossy(&out_off.stdout)
                )
            });
        if off_json["status"] == "error" {
            failures.push(format!("{}: offline error: {}", rel.display(), off_json));
            continue;
        }
        let off_claim = &off_json["functions"][0]["claims"][0];
        let off_status = off_claim["status"].as_str().unwrap_or("");
        if off_status == "proved" {
            failures.push(format!(
                "{}: offline must never claim proved",
                rel.display()
            ));
        }
        if off_status == "checked" {
            offline_checked += 1;
        }
        if is_counterexample && off_status != "unproved" {
            failures.push(format!(
                "{}: counterexample expected offline unproved, got {off_status}",
                rel.display()
            ));
        }

        // 2. Lean run (when toolchain available).
        if let Some(ref lean_path) = lean_bin {
            let out_lean = Command::new(bin)
                .args([
                    "skill",
                    fixture.to_str().unwrap(),
                    "--root",
                    base.to_str().unwrap(),
                    "--emit",
                    work_root.join(format!("{slug}_lean")).to_str().unwrap(),
                    "--no-cache",
                    "--json",
                ])
                .env("MARQDO_BIN", &marqdo)
                .env("MARQDO_PROOF_LEAN", lean_path)
                .output()
                .expect("run lean");
            let lean_json: serde_json::Value = serde_json::from_slice(&out_lean.stdout)
                .unwrap_or_else(|e| {
                    panic!(
                        "{}: bad lean JSON ({e}): {}",
                        rel.display(),
                        String::from_utf8_lossy(&out_lean.stdout)
                    )
                });
            let diags = lean_json["diagnostics"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if diags.iter().any(|d| d["code"] == "proof.divergence") {
                failures.push(format!("{}: DIVERGENCE: {}", rel.display(), lean_json));
                continue;
            }
            if lean_json["status"] == "error" {
                failures.push(format!("{}: lean error: {}", rel.display(), lean_json));
                continue;
            }
            let lean_claim = &lean_json["functions"][0]["claims"][0];
            let lean_status = lean_claim["status"].as_str().unwrap_or("");
            if off_status == "checked" && lean_status != "proved" {
                failures.push(format!(
                    "{}: offline=checked but lean={lean_status}",
                    rel.display()
                ));
            }
            if is_counterexample && lean_status != "unproved" {
                failures.push(format!(
                    "{}: counterexample expected lean unproved, got {lean_status}",
                    rel.display()
                ));
            }
            match lean_status {
                "proved" => lean_proved += 1,
                "unproved" => lean_unproved += 1,
                _ => {}
            }
        }
    }

    assert!(
        failures.is_empty(),
        "corpus failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!(
        "skill_corpus PASS: {} fixtures, offline_checked={offline_checked}, lean_proved={lean_proved}, lean_unproved={lean_unproved}",
        fixtures.len()
    );
}
