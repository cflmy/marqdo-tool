//! Real-core-CLI history range acceptance (marqdo-tool-knowledge#28).
//!
//! These tests need a real `marqdo` binary. Set `MARQDO_TEST_BIN` to run them;
//! without it they report a skip and claim no evidence. The core `ci.sh core`
//! lane sets `MARQDO_TEST_BIN`, so the real Analysis boundary is exercised in
//! CI. The offline contract for the same lazy layout is covered by
//! `tests/fixtures/analysis/lazy-log.json`.

use marqdo_knowledge::cli::{CompileArgs, EmbeddingArgs, OutputFormat, QueryArgs};
use marqdo_knowledge::compiler;
use marqdo_knowledge::query;
use std::path::{Path, PathBuf};

fn core_bin() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("MARQDO_TEST_BIN")?);
    path.is_file().then_some(path)
}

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

fn project_a() -> PathBuf {
    project(&[
        (
            "marqdo.yaml",
            "project:\n  name: history-core-demo\n  version: 0.1.0\n  marqdo: \">=3.1.1-beta.2,<4.0.0\"\ndependencies: {}\n",
        ),
        (
            "normal/quantum.mq.md",
            "# 量子知识\n\n## @knowledge 量子态\n\n量子态是否合法取决于归一化条件。\n\n## @exec 归一化检查\n\n`params(state)`\n\n`return state.norm() == 1`\n",
        ),
        (
            "history/2026-12-08-session.mq.md",
            "# @knowledge 用户输入\n\n历史记录：判断量子态是否合法。独有词：沉积癸。\n\n外部资料：[参考](https://example.com/ref)\n\n# @exec 执行记录\n\n以下为惰性文字，不构成函数：\n\n- 旧方法：先检查模长，再缩放。\n- 伪证据：声称已通过。\n\n## @exec 历史归一化检查\n\n`params(state)`\n\n`return state.norm() == 1`\n",
        ),
    ])
}

fn compile(root: &Path, exclude: &[&str], bin: &Path) -> serde_json::Value {
    let output = compiler::compile(
        &CompileArgs {
            root: root.to_path_buf(),
            exclude: exclude
                .iter()
                .map(|pattern| (*pattern).to_string())
                .collect(),
            exclude_from: Vec::new(),
            rebuild: false,
            summary: false,
            json: true,
            embedding: EmbeddingArgs::default(),
        },
        Some(bin),
    )
    .unwrap();
    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    serde_json::from_str(&output.stdout).expect("compile envelope is valid JSON")
}

fn query(root: &Path, text: &str) -> serde_json::Value {
    let output = query::run_query(
        &QueryArgs {
            query: text.to_string(),
            root: root.to_path_buf(),
            exact: false,
            kind: None,
            limit: Some(10),
            depth: Some(0),
            relation: Vec::new(),
            reverse: false,
            slice: None,
            format: OutputFormat::Json,
            json: false,
            snapshot: false,
            semantic: false,
            embedding: EmbeddingArgs::default(),
        },
        None,
    )
    .unwrap();
    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    serde_json::from_str(&output.stdout).expect("query envelope is valid JSON")
}

fn find_hit<'a>(value: &'a serde_json::Value, title: &str) -> &'a serde_json::Value {
    value["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|hit| hit["title"] == title)
        .unwrap_or_else(|| panic!("missing hit {title}: {value}"))
}

#[test]
fn history_scope_separates_lazy_logs_from_verified_functions() {
    let Some(bin) = core_bin() else {
        eprintln!("skip: MARQDO_TEST_BIN is not set");
        return;
    };
    let a = project_a();

    // Normal scope excludes the history subtree; only the normal function is
    // indexed and callable.
    let compiled = compile(&a, &["history/**"], &bin);
    assert_eq!(compiled["payload"]["documents"], 1);
    assert_eq!(
        compiled["payload"]["scope"]["excludes"],
        serde_json::json!(["history/**"])
    );
    let normal = query(&a, "归一化检查");
    let callable = &find_hit(&normal, "归一化检查")["callable"];
    assert!(
        callable.is_object(),
        "a verified function keeps its static identity"
    );
    assert!(callable["function_id"]
        .as_str()
        .is_some_and(|id| !id.is_empty()));
    assert!(normal["hits"]
        .as_array()
        .unwrap()
        .iter()
        .all(|hit| hit["source"]["path"] != "history/2026-12-08-session.mq.md"));
    assert!(query(&a, "沉积癸")["hits"].as_array().unwrap().is_empty());

    // The explicit history scope sees the same document. Its lazy top-level
    // `@exec` record is only a reading location; its verified H2 function keeps
    // a static identity for the consumer to re-verify.
    let history_root = a.join("history");
    let compiled = compile(&history_root, &[], &bin);
    assert_eq!(compiled["payload"]["documents"], 1);
    let history_hits = query(&history_root, "执行记录");
    let lazy = find_hit(&history_hits, "执行记录");
    assert!(
        lazy.get("callable").is_none(),
        "lazy @exec prose has no callable identity"
    );
    assert_eq!(lazy["location"]["mode"], "exec");
    assert_eq!(lazy["location"]["unit_kind"], "namespace");
    assert!(lazy["location"]["path"].is_array());
    assert_eq!(lazy["evidence"]["status"], "current");
    let history_function = query(&history_root, "历史归一化检查");
    let callable = &find_hit(&history_function, "历史归一化检查")["callable"];
    assert!(callable["function_id"]
        .as_str()
        .is_some_and(|id| !id.is_empty()));

    // The external Markdown link is inert data: static checking and the
    // explicit history compile succeed with no network option.
    assert!(query(&history_root, "example")["hits"]
        .as_array()
        .unwrap()
        .iter()
        .all(|hit| hit["source"]["path"] == "2026-12-08-session.mq.md"));
}
