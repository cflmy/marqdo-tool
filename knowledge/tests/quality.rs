//! First-round retrieval/navigation quality口径 over a fixed plain-Markdown
//! fixture (issue #14 P3).
//!
//! This is a small deterministic regression set, not a benchmark claim: it
//! records the executable metrics (hit@1/hit@3/MRR, navigation role hit, stale
//! rejection) for the current compiler/query implementation on the same
//! fixture in CI. Real recall/latency/RSS thresholds remain unclaimed until a
//! larger, representative corpus and real measurements exist.

use marqdo_knowledge::cli::{CompileArgs, EmbeddingArgs, OutputFormat, QueryArgs};
use marqdo_knowledge::compiler;
use marqdo_knowledge::query;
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

fn compile(root: &Path) {
    compiler::compile(
        &CompileArgs {
            root: root.to_path_buf(),
            exclude: Vec::new(),
            exclude_from: Vec::new(),
            rebuild: false,
            summary: false,
            json: true,
            embedding: EmbeddingArgs::default(),
        },
        None,
    )
    .unwrap();
}

fn query_args(root: &Path, text: &str) -> QueryArgs {
    QueryArgs {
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
    }
}

fn run(root: &Path, text: &str) -> serde_json::Value {
    let output = query::run_query(&query_args(root, text), None).unwrap();
    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    serde_json::from_str(&output.stdout).unwrap()
}

fn quality_project() -> PathBuf {
    project(&[
        (
            "index.md",
            "# 知识入口\n\n导航：[归一化](math/normalization.md) · [矩阵](math/matrix.md) · [缓存](systems/cache.md) · [时区](time/timezone.md)。\n",
        ),
        (
            "math/normalization.md",
            "# 归一化\n\n## 归一化动机\n\n消除向量模长影响，归一化是常见操作。\n",
        ),
        (
            "math/matrix.md",
            "# 线性代数\n\n## 矩阵分解\n\n把矩阵分解为若干结构化的因子。\n",
        ),
        (
            "systems/cache.md",
            "# 缓存\n\n## 缓存失效\n\nTTL 到期或显式失效都会删除条目。\n",
        ),
        (
            "time/timezone.md",
            "# 时间\n\n## 时区转换\n\nIANA 时区之间的转换需要处理夏令时。\n",
        ),
    ])
}

#[test]
fn first_round_quality_metrics_on_the_fixed_fixture() {
    let root = quality_project();
    compile(&root);

    // (query, expected source path) — unique titles make the target checkable.
    let cases = [
        ("归一化动机", "math/normalization.md"),
        ("矩阵分解", "math/matrix.md"),
        ("缓存失效", "systems/cache.md"),
        ("时区转换", "time/timezone.md"),
        ("知识入口", "index.md"),
    ];
    let mut hit_at_1 = 0usize;
    let mut hit_at_3 = 0usize;
    let mut reciprocal_rank = 0.0f64;
    for (text, expected) in cases {
        let value = run(&root, text);
        let hits = value["hits"].as_array().cloned().unwrap_or_default();
        let rank = hits
            .iter()
            .position(|hit| hit["source"]["path"] == expected)
            .map(|index| index + 1);
        match rank {
            Some(1) => {
                hit_at_1 += 1;
                hit_at_3 += 1;
                reciprocal_rank += 1.0;
            }
            Some(rank) if rank <= 3 => {
                hit_at_3 += 1;
                reciprocal_rank += 1.0 / rank as f64;
            }
            Some(rank) => reciprocal_rank += 1.0 / rank as f64,
            None => {}
        }
    }
    let total = cases.len();
    let mrr = reciprocal_rank / total as f64;
    // The navigation document must be identifiable as an index role.
    let navigation = run(&root, "知识入口");
    let navigation_role = navigation["hits"]
        .as_array()
        .and_then(|hits| {
            hits.iter()
                .find(|hit| hit["source"]["path"] == "index.md")
                .map(|hit| hit["role"].as_str().unwrap_or("unknown").to_string())
        })
        .unwrap_or_else(|| "missing".to_string());

    // Stale source must be refused unless the caller explicitly permits it.
    std::fs::write(
        root.join("math/normalization.md"),
        "# 归一化\n\n## 归一化动机\n\n内容已变化。\n",
    )
    .unwrap();
    let stale_error = query::run_query(&query_args(&root, "归一化动机"), None).unwrap_err();
    assert_eq!(stale_error.code, "knowledge.database_stale");
    let mut snapshot_args = query_args(&root, "归一化动机");
    snapshot_args.snapshot = true;
    let snapshot = query::run_query(&snapshot_args, None).unwrap();
    let snapshot: serde_json::Value = serde_json::from_str(&snapshot.stdout).unwrap();
    let stale_marked = snapshot["current"] == serde_json::Value::Bool(false)
        && snapshot["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| diagnostic["code"] == "knowledge.snapshot_stale");

    println!(
        "QUALITY_METRICS {}",
        serde_json::json!({
            "fixture_documents": 5,
            "queries": total,
            "hit_at_1": hit_at_1,
            "hit_at_3": hit_at_3,
            "mrr": (mrr * 1000.0).round() / 1000.0,
            "navigation_role": navigation_role,
            "stale_refused": stale_error.code == "knowledge.database_stale",
            "stale_marked_with_snapshot": stale_marked,
        })
    );

    assert_eq!(
        hit_at_3, total,
        "every query must find its target in the top 3"
    );
    assert_eq!(
        hit_at_1, total,
        "unique titles must rank first on this fixture"
    );
    assert_eq!(navigation_role, "index");
    assert!(stale_error.code == "knowledge.database_stale");
    assert!(stale_marked);
}
