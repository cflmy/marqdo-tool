//! End-to-end compile/check tests over the CLI-facing API.

use marqdo_knowledge::cli::{CheckArgs, CompileArgs, EmbeddingArgs};
use marqdo_knowledge::compiler;
use marqdo_knowledge::storage::read::ReadStore;
use std::path::{Path, PathBuf};

fn project(files: &[(&str, &str)]) -> PathBuf {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_path_buf();
    for (path, content) in files {
        let absolute = root.join(path);
        if let Some(parent) = absolute.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(absolute, content).unwrap();
    }
    std::mem::forget(temp);
    root
}

fn compile_args(root: &Path) -> CompileArgs {
    CompileArgs {
        root: root.to_path_buf(),
        exclude: Vec::new(),
        exclude_from: Vec::new(),
        rebuild: false,
        summary: false,
        json: true,
        embedding: EmbeddingArgs::default(),
    }
}

fn check_args(root: &Path) -> CheckArgs {
    CheckArgs {
        root: root.to_path_buf(),
        okf: false,
        json: true,
    }
}

fn envelope(output: &marqdo_knowledge::cli::Output) -> serde_json::Value {
    serde_json::from_str(&output.stdout).expect("machine envelope is valid JSON")
}

fn core_bin() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("MARQDO_TEST_BIN")?);
    path.is_file().then_some(path)
}

#[test]
fn plain_markdown_compiles_without_a_core_cli() {
    let root = project(&[
        (
            "notes.md",
            "# 笔记\n\n概率归一化是常见操作。\n\n参见[笔记](#笔记)。\n",
        ),
        ("dir/other.md", "# 其他\n\n内容。\n"),
    ]);
    let output = compiler::compile(&compile_args(&root), None).unwrap();
    assert_eq!(output.exit_code, 0);
    let value = envelope(&output);
    assert_eq!(value["schema"], "marqdo.knowledge.result");
    assert_eq!(value["command"], "compile");
    assert_eq!(value["success"], true);
    assert_eq!(value["payload"]["documents"], 2);
    assert_eq!(value["payload"]["mode"], "rebuild");
    assert!(value["snapshot_digest"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));
    assert!(root.join(".marqdo/knowledge.sqlite").is_file());
    let store = ReadStore::open(&root.join(".marqdo/knowledge.sqlite")).unwrap();
    store.integrity_check(true).unwrap();
    assert_eq!(store.build_meta().unwrap().core_identity, "native-only");
}

#[test]
fn exclude_from_file_is_recorded_and_applied() {
    let root = project(&[
        ("notes.md", "# 笔记\n\n普通知识。\n"),
        ("history/log.md", "# 历史\n\n不应进入普通检索。\n"),
    ]);
    std::fs::write(root.join("scope.txt"), "# ordinary scope\nhistory/**\n\n").unwrap();
    let mut args = compile_args(&root);
    args.exclude_from = vec![root.join("scope.txt")];
    let value = envelope(&compiler::compile(&args, None).unwrap());
    assert_eq!(value["payload"]["documents"], 1);
    assert_eq!(value["payload"]["scope"]["excludes"][0], "history/**");

    let store = ReadStore::open(&root.join(".marqdo/knowledge.sqlite")).unwrap();
    assert!(store.document_meta("notes.md").unwrap().is_some());
    assert!(store.document_meta("history/log.md").unwrap().is_none());
    let check = envelope(&compiler::check(&check_args(&root), None).unwrap());
    assert_eq!(check["payload"]["database"], "current");
}

#[test]
fn nested_scope_file_uses_root_relative_globs_with_or_without_bom() {
    let root = project(&[
        ("book/keep.md", "# Keep\n"),
        ("book/history/drop.md", "# Drop\n"),
        ("config/plain.scope", "history/**\n"),
        ("config/bom.scope", "\u{feff}history/**\r\n"),
    ]);
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_marqdo-knowledge"))
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap()
    };
    let absolute = root.join("config/bom.scope");
    let mut digests = Vec::new();
    for scope in ["config/plain.scope", absolute.to_str().unwrap()] {
        let output = run(&["compile", "book", "--exclude-from", scope, "--json"]);
        assert!(output.status.success(), "{:?}", output);
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["payload"]["documents"], 1);
        assert_eq!(
            value["payload"]["scope"]["excludes"],
            serde_json::json!(["history/**"])
        );
        digests.push(value["snapshot_digest"].clone());
    }
    assert_eq!(digests[0], digests[1]);
    let check = run(&["check", "book", "--json"]);
    assert!(check.status.success(), "{:?}", check);
    let value: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(value["payload"]["database"], "current");
}

#[test]
fn summary_bounds_examples_and_full_json_keeps_each_diagnostic_once() {
    let root = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_marqdo-knowledge"))
            .current_dir(root.path())
            .args(args)
            .output()
            .unwrap()
    };
    for index in 0..4 {
        std::fs::write(
            root.path().join(format!("excluded-{index}.md")),
            "# Excluded",
        )
        .unwrap();
    }
    std::fs::write(root.path().join("keep.md"), "# Keep").unwrap();
    let compile_args = ["compile", ".", "--exclude", "excluded-*.md"];
    let success = run(&[compile_args.as_slice(), &["--summary", "--json"]].concat());
    assert_eq!(success.status.code(), Some(0));
    assert!(success.stderr.is_empty());
    let value: serde_json::Value = serde_json::from_slice(&success.stdout).unwrap();
    assert_eq!(value["diagnostics"], serde_json::json!([]));
    assert_eq!(value["truncated"], true);
    assert_eq!(value["payload"]["diagnostic_summary"]["warnings"], 4);
    let database = root.path().join(".marqdo/knowledge.sqlite");
    let published = std::fs::read(&database).unwrap();

    for index in 0..5 {
        std::fs::write(root.path().join(format!("invalid-{index}.md")), [0xff]).unwrap();
    }
    let summary = run(&[compile_args.as_slice(), &["--summary", "--json"]].concat());
    assert_eq!(summary.status.code(), Some(1));
    let value: serde_json::Value = serde_json::from_slice(&summary.stdout).unwrap();
    assert_eq!(value["schema"], "marqdo.knowledge.error");
    assert_eq!(value["error"]["code"], "knowledge.compilation_failed");
    assert_eq!(value["error"]["exit_code"], 1);
    let groups = &value["error"]["diagnostic_summary"]["groups"];
    assert_eq!(groups.as_array().unwrap().len(), 2);
    assert_eq!(groups[0]["code"], "knowledge.excluded_path");
    assert_eq!(groups[0]["count"], 4);
    assert_eq!(groups[1]["code"], "knowledge.invalid_utf8");
    assert_eq!(groups[1]["count"], 5);
    assert_eq!(groups[1]["examples"].as_array().unwrap().len(), 3);
    assert_eq!(groups[1]["examples"][0]["path"], "invalid-0.md");
    assert!(value["error"]["hints"][0]
        .as_str()
        .unwrap()
        .contains("without --summary and with --json"));
    assert!(!String::from_utf8(summary.stderr)
        .unwrap()
        .contains("invalid-0.md"));

    let human = run(&[compile_args.as_slice(), &["--summary"]].concat());
    assert_eq!(human.status.code(), Some(1));
    assert!(human.stdout.is_empty());
    let stderr = String::from_utf8(human.stderr).unwrap();
    assert!(stderr.contains("5 [knowledge.invalid_utf8]"));
    assert_eq!(stderr.matches("error [knowledge.invalid_utf8]").count(), 3);
    assert!(stderr.contains("without --summary and with --json"));

    let full = run(&[compile_args.as_slice(), &["--json"]].concat());
    assert_eq!(full.status.code(), Some(1));
    let value: serde_json::Value = serde_json::from_slice(&full.stdout).unwrap();
    let error = &value["error"];
    assert_eq!(error["hints"], serde_json::json!([]));
    assert_eq!(error["diagnostics"].as_array().unwrap().len(), 9);
    assert!(!String::from_utf8(full.stderr)
        .unwrap()
        .contains("invalid-0.md"));
    assert_eq!(std::fs::read(database).unwrap(), published);
}

#[test]
fn query_json_flag_uses_the_existing_format_for_results_and_errors() {
    let root = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_marqdo-knowledge"))
            .current_dir(root.path())
            .args(args)
            .output()
            .unwrap()
    };

    let missing = run(&["query", "Sample", "--json"]);
    let canonical = run(&["query", "Sample", "--format", "json"]);
    assert_eq!(missing.status.code(), Some(2));
    assert_eq!(missing.stdout, canonical.stdout);
    assert_eq!(missing.stderr, canonical.stderr);

    std::fs::write(root.path().join("sample.md"), "# Sample").unwrap();
    assert!(run(&["compile"]).status.success());
    let alias = run(&["query", "Sample", "--json"]);
    let canonical = run(&["query", "Sample", "--format", "json"]);
    assert_eq!(alias.status.code(), Some(0));
    assert_eq!(alias.stdout, canonical.stdout);
    assert_eq!(alias.stderr, canonical.stderr);

    let conflicting = run(&["query", "Sample", "--json", "--format", "markdown"]);
    assert_eq!(conflicting.status.code(), Some(2));
    assert!(String::from_utf8(conflicting.stderr)
        .unwrap()
        .contains("remove --format markdown or use --format json"));
}

#[test]
fn exclude_from_file_rejects_unsafe_patterns() {
    let root = project(&[("notes.md", "# 笔记\n\n内容。\n")]);
    std::fs::write(root.join("scope.txt"), "../escape/**\n").unwrap();
    let mut args = compile_args(&root);
    args.exclude_from = vec![root.join("scope.txt")];
    assert!(compiler::compile(&args, None).is_err());
}

#[test]
fn independent_project_roots_share_one_database_without_identity_collisions() {
    let Some(bin) = core_bin() else {
        eprintln!("skip: MARQDO_TEST_BIN is not set");
        return;
    };
    let root = project(&[
        (
            "a/index.mq.md",
            "# @exec a\n\n## 平方\n\n`params(x: Int)`\n\n**结果 = x * x**\n\n*return 结果*\n",
        ),
        (
            "b/index.mq.md",
            "# @exec b\n\n## 立方\n\n`params(x: Int)`\n\n**结果 = x * x * x**\n\n*return 结果*\n",
        ),
    ]);
    let output = compiler::compile(&compile_args(&root), Some(&bin)).unwrap();
    let value = envelope(&output);
    assert_eq!(value["success"], true, "{}", output.stderr);
    assert_eq!(value["payload"]["documents"], 2);

    let store = ReadStore::open(&root.join(".marqdo/knowledge.sqlite")).unwrap();
    let contexts = store.contexts().unwrap();
    assert_eq!(contexts.len(), 2);
    assert!(contexts
        .iter()
        .all(|context| context.root_id.contains("#scope=")));
    for (path, scope) in [("a/index.mq.md", "#scope=a"), ("b/index.mq.md", "#scope=b")] {
        let facts = store
            .load_facts(path)
            .unwrap()
            .expect("analysed facts")
            .facts;
        assert!(
            facts
                .functions
                .iter()
                .all(|function| function.function_id.contains(scope)),
            "functions in {path} must be namespaced by {scope}: {:?}",
            facts
                .functions
                .iter()
                .map(|function| &function.function_id)
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn unicode_manifest_identity_and_parameter_pass_the_real_cli_boundary() {
    let Some(bin) = core_bin() else {
        eprintln!("skip: MARQDO_TEST_BIN is not set");
        return;
    };
    let root = project(&[
        (
            "marqdo.yaml",
            "project:\n  name: 读数统计\n  version: 0.1.0\n  entry: index.mq.md\n",
        ),
        (
            "index.mq.md",
            "# @exec 统计\n\n## 读数汇总\n\n`params(读数)`\n\n`return 读数`\n",
        ),
    ]);
    let compile = compiler::compile(&compile_args(&root), Some(&bin)).unwrap();
    assert_eq!(envelope(&compile)["payload"]["documents"], 1);
    let check = compiler::check(&check_args(&root), Some(&bin)).unwrap();
    assert_eq!(check.exit_code, 0, "{}", check.stderr);
    assert_eq!(envelope(&check)["payload"]["database"], "current");
    let query = std::process::Command::new(env!("CARGO_BIN_EXE_marqdo-knowledge"))
        .current_dir(&root)
        .arg("--marqdo-bin")
        .arg(bin)
        .args(["query", "读数汇总", "--kind", "function", "--json"])
        .output()
        .unwrap();
    assert!(query.status.success(), "{query:?}");
    let value: serde_json::Value = serde_json::from_slice(&query.stdout).unwrap();
    let callable = &value["hits"][0]["callable"];
    assert!(callable["function_id"]
        .as_str()
        .unwrap()
        .starts_with("root:读数统计@0.1.0::"));
    assert_eq!(callable["signature"]["params"][0]["name"], "读数");
}

#[test]
fn nested_project_file_references_are_mapped_onto_the_selected_root() {
    let Some(bin) = core_bin() else {
        eprintln!("skip: MARQDO_TEST_BIN is not set");
        return;
    };
    let root = project(&[
        (
            "proj/marqdo.yaml",
            "project:\n  name: nested\n  version: 0.1.0\ndependencies: {}\n",
        ),
        (
            "proj/providers/custom.mq.md",
            "# @exec custom\n\n## 运行\n\n`params() `\n\n*return 1*\n",
        ),
        (
            "proj/docs/guide.mq.md",
            "# 指引\n\n参见[providers/custom.mq.md](../providers/custom.mq.md)。\n",
        ),
    ]);
    let output = compiler::compile(&compile_args(&root), Some(&bin)).unwrap();
    let value = envelope(&output);
    assert_eq!(value["success"], true, "{}", output.stderr);
    let check = compiler::check(&check_args(&root), Some(&bin)).unwrap();
    let check_value = envelope(&check);
    assert_eq!(check_value["payload"]["database"], "current");
    assert_eq!(check.exit_code, 0, "{}", check.stderr);
}

#[test]
fn published_bundle_without_manifest_uses_a_private_analysis_root() {
    let Some(bin) = core_bin() else {
        eprintln!("skip: MARQDO_TEST_BIN is not set");
        return;
    };
    let root = project(&[
        (
            "stdlib.json",
            "{\"name\":\"marqdo-stdlib\",\"version\":\"0.0.0\"}",
        ),
        (
            "a.mq.md",
            "# @exec a\n\n## 平方\n\n`params(x: Int)`\n\n**结果 = x * x**\n\n*return 结果*\n",
        ),
        (
            "sub/b.mq.md",
            "---\nimport:\n  a: \"../a.mq.md\"\n---\n\n# @exec b\n\n## 双倍平方\n\n`params(x: Int)`\n\n**结果 = a.平方(x=x) * 2**\n\n*return 结果*\n",
        ),
    ]);
    let output = compiler::compile(&compile_args(&root), Some(&bin)).unwrap();
    let value = envelope(&output);
    assert_eq!(value["success"], true, "{}", output.stderr);
    assert_eq!(value["payload"]["documents"], 2);
    // The temporary manifest is never written into the source tree.
    assert!(!root.join("marqdo.yaml").exists());
    let store = ReadStore::open(&root.join(".marqdo/knowledge.sqlite")).unwrap();
    let facts = store
        .load_facts("sub/b.mq.md")
        .unwrap()
        .expect("analysed facts")
        .facts;
    assert!(facts
        .functions
        .iter()
        .any(|function| function.local_name == "双倍平方"));
}

#[test]
fn incremental_compile_reuses_unchanged_documents_and_increments_generation() {
    let root = project(&[("doc.md", "# 标题\n\n第一版内容。\n")]);
    let first = compiler::compile(&compile_args(&root), None).unwrap();
    let first = envelope(&first);
    assert_eq!(first["payload"]["mode"], "rebuild");
    let first_digest = first["snapshot_digest"].as_str().unwrap().to_string();
    assert_eq!(first["payload"]["rebuild_generation"], 1);

    let second = compiler::compile(&compile_args(&root), None).unwrap();
    let second = envelope(&second);
    assert_eq!(second["payload"]["mode"], "incremental");
    assert_eq!(second["snapshot_digest"], first_digest);
    // A no-op compile keeps the generation counter stable.
    assert_eq!(second["payload"]["rebuild_generation"], 1);

    std::fs::write(root.join("doc.md"), "# 标题\n\n第二版内容。\n").unwrap();
    let third = compiler::compile(&compile_args(&root), None).unwrap();
    let third = envelope(&third);
    assert_ne!(third["snapshot_digest"], first_digest);
    assert_eq!(third["payload"]["rebuild_generation"], 2);
    let store = ReadStore::open(&root.join(".marqdo/knowledge.sqlite")).unwrap();
    let query = marqdo_knowledge::text::fts_query("二版").unwrap();
    assert!(!store.fts_search(&query, 5).unwrap().is_empty());
    let old = marqdo_knowledge::text::fts_query("一版").unwrap();
    assert!(store.fts_search(&old, 5).unwrap().is_empty());
}

#[test]
fn rebuild_replaces_the_artifact_explicitly() {
    let root = project(&[("doc.md", "# 标题\n\n内容。\n")]);
    compiler::compile(&compile_args(&root), None).unwrap();
    let mut args = compile_args(&root);
    args.rebuild = true;
    let value = envelope(&compiler::compile(&args, None).unwrap());
    assert_eq!(value["payload"]["mode"], "rebuild");
    assert_eq!(value["payload"]["rebuild_generation"], 2);
}

#[test]
fn check_reports_absent_then_current_database() {
    let root = project(&[("doc.md", "# 标题\n\n内容。\n")]);
    let absent = envelope(&compiler::check(&check_args(&root), None).unwrap());
    assert_eq!(absent["payload"]["database"], "absent");
    assert_eq!(absent["success"], true);

    compiler::compile(&compile_args(&root), None).unwrap();
    let current = compiler::check(&check_args(&root), None).unwrap();
    let value = envelope(&current);
    assert_eq!(value["payload"]["database"], "current");
    assert_eq!(current.exit_code, 0);

    std::fs::write(root.join("doc.md"), "# 标题\n\n改变。\n").unwrap();
    let stale = compiler::check(&check_args(&root), None).unwrap();
    let value = envelope(&stale);
    assert_eq!(value["payload"]["database"], "stale");
    assert_eq!(stale.exit_code, 1);
}

#[test]
fn check_fails_on_a_definite_broken_link() {
    let root = project(&[("doc.md", "# 标题\n\n[x](missing.md)\n")]);
    let output = compiler::check(&check_args(&root), None).unwrap();
    assert_eq!(output.exit_code, 1);
    let value = envelope(&output);
    assert_eq!(value["success"], false);
    let diagnostics = value["diagnostics"].as_array().unwrap();
    assert!(diagnostics
        .iter()
        .any(|diagnostic| diagnostic["code"] == "knowledge.reference_missing"));
}

#[test]
fn mixed_project_uses_real_analysis_when_available() {
    let Some(core) = core_bin() else {
        eprintln!("skip: MARQDO_TEST_BIN is not set");
        return;
    };
    let root = project(&[
        (
            "marqdo.yaml",
            "project:\n  name: demo\n  version: 0.1.0\n  marqdo: \">=3.1.1-beta.2,<4.0.0\"\ndependencies: {}\n",
        ),
        (
            "physics/mechanics.mq.md",
            "---\ntype: Theory\ntitle: 经典力学\n---\n\n# 经典力学\n\n## @knowledge 牛顿第二定律\n\n合外力等于质量与加速度的乘积。\n\n计算入口：[计算力](#计算力)。\n\n## @exec 计算力\n\n`params(m, a)`\n\n依据[牛顿第二定律](#牛顿第二定律)。\n\n`return m * a`\n",
        ),
        (
            "notes.md",
            "# 笔记\n\n概率归一化。\n\n参见[经典力学](physics/mechanics.mq.md#经典力学)。\n",
        ),
    ]);
    let output = compiler::compile(&compile_args(&root), Some(&core)).unwrap();
    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    let value = envelope(&output);
    assert_eq!(value["payload"]["documents"], 2);
    let store = ReadStore::open(&root.join(".marqdo/knowledge.sqlite")).unwrap();
    let meta = store.build_meta().unwrap();
    assert!(meta.producer_version.starts_with('3'));
    assert!(meta.core_identity.starts_with("marqdo@"));
    assert_eq!(store.contexts().unwrap().len(), 1);
    // The Exec function is a real callable node with an upstream FunctionId.
    let exact = store
        .nodes_by_exact_name(&marqdo_knowledge::text::normalize("计算力"))
        .unwrap();
    let function = exact
        .iter()
        .find(|node| node.kind == marqdo_knowledge::model::NodeKind::Function)
        .expect("function node");
    let metadata = &function.metadata;
    assert_eq!(metadata["callable"], true);
    assert!(metadata["function_id"]
        .as_str()
        .unwrap()
        .contains("::经典力学.计算力"));
    // Plain Markdown link into the Marqdo module resolves to the anchored unit.
    let hints = store
        .aliases_for(metadata["function_id"].as_str().unwrap())
        .unwrap();
    assert!(!hints.is_empty());
    let check = compiler::check(&check_args(&root), Some(&core)).unwrap();
    assert_eq!(check.exit_code, 0, "{}", check.stderr);
}

#[test]
fn compile_persists_external_url_edges_and_preserves_out_of_scope_control() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("policy.md"),
        "# 采购政策\n\n\
         参考外部标准 [ISO 9001](https://example.invalid/iso9001)、\
         [内网文档](http://example.invalid/spec) 与 [联系邮箱](mailto:ops@example.invalid)。\n\
         同时记录越界链接 [secret](../secret.md)。\n",
    )
    .unwrap();

    let output = compiler::compile(&compile_args(&root), None).unwrap();
    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    let value = envelope(&output);
    assert_eq!(value["success"], true);
    assert_eq!(value["payload"]["documents"], 1);

    let db_path = root.join(".marqdo/knowledge.sqlite");
    let store = ReadStore::open(&db_path).unwrap();
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let external_edges: i64 = conn
        .query_row(
            "SELECT count(*) FROM edges WHERE state = 'external' AND target_id IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(external_edges, 3, "three external URL references persisted");
    let out_of_scope_edges: i64 = conn
        .query_row(
            "SELECT count(*) FROM edges WHERE state = 'out_of_scope' AND target_id IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(out_of_scope_edges, 1, "out-of-scope edge keeps NULL target");
    drop(conn);
    drop(store);

    // Check reports only the out-of-scope warning and succeeds on the external URLs.
    let check = compiler::check(&check_args(&root), None).unwrap();
    let check_env = envelope(&check);
    let codes: Vec<&str> = check_env["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["code"].as_str())
        .collect();
    assert!(codes.contains(&"knowledge.reference_out_of_scope"));
}

#[test]
fn incremental_compile_upgrades_legacy_edges_check_constraint_for_external_links() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("note.md"), "# 初始文档\n\n暂无外链。\n").unwrap();

    let first = compiler::compile(&compile_args(&root), None).unwrap();
    assert_eq!(first.exit_code, 0, "{}", first.stderr);

    // Simulate a legacy database produced before #26 whose `edges` DDL had
    // `CHECK ((target_id IS NOT NULL) = (state = 'resolved'))`.
    let db_path = root.join(".marqdo/knowledge.sqlite");
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             ALTER TABLE edges RENAME TO edges_new;
             CREATE TABLE edges (
                 id           INTEGER PRIMARY KEY,
                 source_id    INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
                 target_id    INTEGER REFERENCES nodes(id) ON DELETE CASCADE,
                 kind         TEXT    NOT NULL CHECK (kind IN ('contains', 'references', 'imports', 'calls')),
                 origin       TEXT    NOT NULL CHECK (origin IN ('document', 'analysis')),
                 raw_target   TEXT    NOT NULL,
                 span_start   INTEGER,
                 span_end     INTEGER,
                 doc_id       INTEGER REFERENCES documents(id) ON DELETE CASCADE,
                 state        TEXT    NOT NULL CHECK (state IN (
                                 'resolved', 'not_loaded', 'missing', 'ambiguous',
                                 'external', 'out_of_scope', 'invalid', 'dynamic',
                                 'unresolved')),
                 context_id   TEXT,
                 CHECK ((span_start IS NULL) = (span_end IS NULL)),
                 CHECK (span_start IS NULL OR (span_start >= 0 AND span_end >= span_start)),
                 CHECK ((target_id IS NOT NULL) = (state = 'resolved'))
             );
             INSERT INTO edges SELECT * FROM edges_new;
             DROP TABLE edges_new;
             CREATE INDEX edges_source ON edges(source_id, kind);
             CREATE INDEX edges_target ON edges(target_id, kind);
             CREATE INDEX edges_doc ON edges(doc_id);
             CREATE INDEX edges_kind ON edges(kind);
             PRAGMA foreign_keys = ON;",
        )
        .unwrap();
    }

    // Add an external link and run non-rebuild compile: must transparently rebuild and succeed.
    std::fs::write(
        root.join("note.md"),
        "# 初始文档\n\n新增外链 [Spec](https://example.invalid/spec)。\n",
    )
    .unwrap();
    let second = compiler::compile(&compile_args(&root), None).unwrap();
    assert_eq!(second.exit_code, 0, "{}", second.stderr);
    let value = envelope(&second);
    assert_eq!(value["payload"]["mode"], "rebuild");
}
