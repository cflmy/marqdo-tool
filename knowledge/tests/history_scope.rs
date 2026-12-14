//! History/experience range isolation over the existing compile/check/query
//! contract (marqdo-tool-knowledge#28).
//!
//! A normal project may contain a nested history subtree. The caller selects
//! the normal scope with `compile --exclude`; the compiled snapshot records that
//! scope and `check`/`query` verify freshness against the recorded scope, not
//! the whole directory. History is compiled as its own explicit root. These
//! tests prove the range stays isolated across full-text, graph expansion,
//! slices and the opt-in semantic channel, and that history snapshots are
//! reported stale after modify/delete instead of being served as current
//! evidence.

use marqdo_knowledge::cli::{
    CheckArgs, CompileArgs, EmbeddingArgs, OutputFormat, QueryArgs, SliceKind,
};
use marqdo_knowledge::compiler;
use marqdo_knowledge::query;
use marqdo_knowledge::storage::read::ReadStore;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const HISTORY_EXCLUDE: &[&str] = &["history/**"];
/// Word that only exists in project A's history document.
const A_HISTORY_WORD: &str = "沉积癸";
/// Word that only exists in project A's normal documents.
const A_NORMAL_WORD: &str = "向量模长";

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

/// Project A: normal knowledge plus a nested history subtree. The same title
/// (`归一化`) exists in both ranges, and each range has a unique word.
fn project_a() -> PathBuf {
    project(&[
        (
            "normal/common.md",
            "# 归一化\n\n普通知识：消除向量模长影响是常见写法。\n\n旧案入口：[历史记录](../history/2026-12-08-session.md)。\n",
        ),
        (
            "normal/calc.md",
            "# 计算力\n\n## 计算公式\n\n合外力等于质量与加速度的乘积。\n",
        ),
        (
            "history/2026-12-08-session.md",
            "# 归一化\n\n历史同名候选，独有词：沉积癸。\n\n## 旧方法\n\n先检查模长，再缩放。\n",
        ),
    ])
}

/// Project B mirrors A but with different content, so a hit from B can never be
/// mistaken for A's.
fn project_b() -> PathBuf {
    project(&[
        (
            "normal/common.md",
            "# 归一化\n\nB 项目普通知识，独有词：项目乙标记。\n",
        ),
        (
            "history/2026-12-08-session.md",
            "# 归一化\n\nB 项目历史候选，独有词：项目乙沉积。\n",
        ),
    ])
}

fn excludes(patterns: &[&str]) -> Vec<String> {
    patterns
        .iter()
        .map(|pattern| (*pattern).to_string())
        .collect()
}

fn compile(root: &Path, exclude: &[&str], rebuild: bool) -> serde_json::Value {
    let output = compiler::compile(
        &CompileArgs {
            root: root.to_path_buf(),
            exclude: excludes(exclude),
            exclude_from: Vec::new(),
            rebuild,
            summary: false,
            json: true,
            embedding: EmbeddingArgs::default(),
        },
        None,
    )
    .unwrap();
    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    serde_json::from_str(&output.stdout).expect("compile envelope is valid JSON")
}

fn compile_with_embedding(
    root: &Path,
    exclude: &[&str],
    embedding: EmbeddingArgs,
) -> serde_json::Value {
    let output = compiler::compile(
        &CompileArgs {
            root: root.to_path_buf(),
            exclude: excludes(exclude),
            exclude_from: Vec::new(),
            rebuild: false,
            summary: false,
            json: true,
            embedding,
        },
        None,
    )
    .unwrap();
    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    serde_json::from_str(&output.stdout).expect("compile envelope is valid JSON")
}

fn check(root: &Path) -> serde_json::Value {
    let output = compiler::check(
        &CheckArgs {
            root: root.to_path_buf(),
            okf: false,
            json: true,
        },
        None,
    )
    .unwrap();
    serde_json::from_str(&output.stdout).expect("check envelope is valid JSON")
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

fn query(root: &Path, text: &str) -> serde_json::Value {
    let output = query::run_query(&query_args(root, text), None).unwrap();
    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    serde_json::from_str(&output.stdout).expect("query envelope is valid JSON")
}

fn query_with(args: QueryArgs) -> serde_json::Value {
    let output = query::run_query(&args, None).unwrap();
    assert_eq!(output.exit_code, 0, "{}", output.stderr);
    serde_json::from_str(&output.stdout).expect("query envelope is valid JSON")
}

fn stale_query(root: &Path, text: &str) -> marqdo_knowledge::error::KnowledgeError {
    query::run_query(&query_args(root, text), None).expect_err("a stale snapshot is refused")
}

fn source_paths(value: &serde_json::Value) -> Vec<String> {
    value["hits"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|hit| hit["source"]["path"].as_str().map(str::to_string))
        .collect()
}

fn hit_ids(value: &serde_json::Value) -> Vec<String> {
    value["hits"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|hit| hit["id"].as_str().map(str::to_string))
        .collect()
}

fn database_paths(root: &Path) -> Vec<String> {
    let store = ReadStore::open(&root.join(".marqdo/knowledge.sqlite")).unwrap();
    let mut paths: Vec<String> = store
        .documents()
        .unwrap()
        .into_iter()
        .map(|document| document.path)
        .collect();
    paths.sort();
    paths
}

#[test]
fn normal_scope_never_indexes_or_returns_history_candidates() {
    let a = project_a();
    let compiled = compile(&a, HISTORY_EXCLUDE, false);
    assert_eq!(compiled["payload"]["documents"], 2);
    assert_eq!(
        compiled["payload"]["scope"],
        serde_json::json!({"single_file": null, "excludes": ["history/**"]})
    );
    // The derived projection covers only the normal range.
    assert_eq!(
        database_paths(&a),
        vec!["normal/calc.md".to_string(), "normal/common.md".to_string()]
    );

    // A history-only word must not surface through full-text/fuzzy recall.
    let leaked = query(&a, A_HISTORY_WORD);
    assert!(
        leaked["hits"].as_array().unwrap().is_empty(),
        "history-only word leaked into the normal scope: {leaked:?}"
    );

    // Same title in both ranges: the normal scope only returns normal sources.
    let normal = query(&a, "归一化");
    assert!(!normal["hits"].as_array().unwrap().is_empty());
    for path in source_paths(&normal) {
        assert!(
            path.starts_with("normal/"),
            "normal query returned an out-of-scope source `{path}`"
        );
    }

    // The explicit history scope is the only way to see the history candidate.
    let history_root = a.join("history");
    let history_compiled = compile(&history_root, &[], false);
    assert_eq!(history_compiled["payload"]["documents"], 1);
    let history = query(&history_root, A_HISTORY_WORD);
    let history_hits = history["hits"].as_array().unwrap();
    assert!(!history_hits.is_empty());
    assert!(history_hits
        .iter()
        .all(|hit| hit["source"]["path"] == "2026-12-08-session.md"));
    for id in hit_ids(&history) {
        assert!(!hit_ids(&normal).iter().any(|normal_id| normal_id == &id));
    }
    assert_eq!(
        history["payload"]["scope"],
        serde_json::json!({"single_file": null, "excludes": []})
    );

    // Project B's history never appears in project A's answers.
    let b = project_b();
    compile(&b, HISTORY_EXCLUDE, false);
    compile(&b.join("history"), &[], false);
    let b_history = query(&b.join("history"), "项目乙沉积");
    assert!(!b_history["hits"].as_array().unwrap().is_empty());
    assert!(b_history["hits"]
        .as_array()
        .unwrap()
        .iter()
        .all(|hit| hit["source"]["path"] == "2026-12-08-session.md"));
    assert!(query(&a, A_HISTORY_WORD)["hits"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn check_and_query_follow_the_recorded_scope() {
    let a = project_a();
    compile(&a, HISTORY_EXCLUDE, false);

    let checked = check(&a);
    assert_eq!(checked["success"], true, "{checked:?}");
    assert_eq!(checked["payload"]["database"], "current");
    assert_eq!(checked["payload"]["documents"], 1 + 1);
    assert_eq!(
        checked["payload"]["scope"]["excludes"],
        serde_json::json!(["history/**"])
    );

    let normal = query(&a, A_NORMAL_WORD);
    assert_eq!(normal["current"], true);
    assert_eq!(
        normal["payload"]["scope"],
        serde_json::json!({"single_file": null, "excludes": ["history/**"]})
    );

    // Changing an excluded history document must not invalidate the normal
    // projection: discovery, rebuild and snapshot verification share the scope.
    std::fs::write(
        a.join("history/2026-12-08-session.md"),
        "# 归一化\n\n历史同名候选，独有词：沉积癸。\n\n追加历史内容。\n",
    )
    .unwrap();
    let checked = check(&a);
    assert_eq!(checked["success"], true);
    assert_eq!(checked["payload"]["database"], "current");
    let normal = query(&a, A_NORMAL_WORD);
    assert_eq!(normal["current"], true);
    assert!(query(&a, A_HISTORY_WORD)["hits"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn history_scope_returns_exact_location_evidence_and_stale_status() {
    let a = project_a();
    let history_root = a.join("history");
    let source_bytes = std::fs::read(history_root.join("2026-12-08-session.md")).unwrap();
    let source_digest = marqdo_knowledge::model::sha256_prefixed(&source_bytes);
    compile(&history_root, &[], false);

    let value = query(&history_root, A_HISTORY_WORD);
    assert_eq!(value["current"], true);
    assert_eq!(value["payload"]["scope"]["excludes"], serde_json::json!([]));
    let hit = value["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|hit| hit["location"].is_object())
        .expect("a structured unit hit");
    assert!(hit["id"].as_str().is_some_and(|id| !id.is_empty()));
    assert_eq!(hit["source"]["path"], "2026-12-08-session.md");
    assert_eq!(hit["source"]["digest"], source_digest);
    let span = &hit["source"]["span"];
    assert!(span["start"].as_u64().unwrap() < span["end"].as_u64().unwrap());
    assert!(hit["location"]["path"].is_array());
    assert!(hit["location"]["span"]["start"].as_u64().is_some());
    assert_eq!(hit["location"]["nature"], "unspecified");
    assert_eq!(hit["role"], "concept");
    assert_eq!(hit["evidence"]["status"], "current");
    assert_eq!(hit["evidence"]["source_digest"], source_digest);
    assert!(hit["evidence"]["snapshot_digest"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));

    // Modify the history source: the old snapshot is no longer current evidence.
    std::fs::write(
        history_root.join("2026-12-08-session.md"),
        "# 归一化\n\n历史候选已修订，移除独有词。\n",
    )
    .unwrap();
    let error = stale_query(&history_root, "归一化");
    assert_eq!(
        error.code,
        marqdo_knowledge::diagnostic::code::DATABASE_STALE
    );
    assert_eq!(error.exit_code, 2);
    let mut args = query_args(&history_root, "归一化");
    args.snapshot = true;
    let snapshot = query_with(args);
    assert_eq!(snapshot["current"], false);
    assert_eq!(snapshot["payload"]["snapshot"], true);
    assert!(snapshot["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|diagnostic| diagnostic["code"] == "knowledge.snapshot_stale"));
    for hit in snapshot["hits"].as_array().unwrap() {
        assert_eq!(hit["evidence"]["status"], "stale");
        assert_eq!(hit["evidence"]["snapshot_digest"], value["snapshot_digest"]);
    }
    // An explicit rebuild makes the new source current again.
    compile(&history_root, &[], true);
    let rebuilt = query(&history_root, "归一化");
    assert_eq!(rebuilt["current"], true);
    assert!(rebuilt["hits"]
        .as_array()
        .unwrap()
        .iter()
        .all(|hit| hit["evidence"]["status"] == "current"));
    assert!(query(&history_root, A_HISTORY_WORD)["hits"]
        .as_array()
        .unwrap()
        .is_empty());

    // Deleting a history source leaves the stored snapshot stale, not current.
    std::fs::remove_file(history_root.join("2026-12-08-session.md")).unwrap();
    let error = stale_query(&history_root, "归一化");
    assert_eq!(
        error.code,
        marqdo_knowledge::diagnostic::code::DATABASE_STALE
    );
}

#[test]
fn rebuild_keeps_the_recorded_scope_and_reports_a_scope_change() {
    let a = project_a();
    compile(&a, HISTORY_EXCLUDE, false);
    assert!(query(&a, A_HISTORY_WORD)["hits"]
        .as_array()
        .unwrap()
        .is_empty());

    let rebuilt = compile(&a, HISTORY_EXCLUDE, true);
    assert_eq!(
        rebuilt["payload"]["scope"]["excludes"],
        serde_json::json!(["history/**"])
    );
    assert_eq!(rebuilt["payload"]["documents"], 2);
    assert!(query(&a, A_HISTORY_WORD)["hits"]
        .as_array()
        .unwrap()
        .is_empty());

    // A caller that explicitly recompiles without the exclusion changes the
    // range; the warning makes the replaced projection explicit instead of
    // silently mixing the two scopes.
    let widened = compile(&a, &[], false);
    assert_eq!(
        widened["payload"]["scope"]["excludes"],
        serde_json::json!([])
    );
    assert_eq!(widened["payload"]["documents"], 3);
    assert!(widened["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|diagnostic| diagnostic["code"] == "knowledge.scope_changed"));
}

#[test]
fn graph_expansion_and_slices_never_reach_excluded_history() {
    let a = project_a();
    let compiled = compile(&a, HISTORY_EXCLUDE, false);
    // A link into the excluded subtree stays an explicit `not_loaded` state and
    // is not turned into a resolved or executable edge.
    assert!(compiled["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|diagnostic| {
            diagnostic["code"] == "knowledge.reference_not_loaded"
                && diagnostic["path"] == "normal/common.md"
        }));
    // `not_loaded` is a warning, not a definite broken link, so check passes.
    assert_eq!(check(&a)["success"], true);

    let mut expanded = query_args(&a, A_NORMAL_WORD);
    expanded.depth = Some(2);
    expanded.relation = vec!["references".to_string(), "contains".to_string()];
    let expanded = query_with(expanded);
    assert_eq!(expanded["current"], true);
    for path in source_paths(&expanded) {
        assert!(
            path.starts_with("normal/"),
            "out-of-scope hit source `{path}`"
        );
    }
    for hit in expanded["hits"].as_array().unwrap() {
        for related in hit["related"].as_array().unwrap() {
            let id = related["id"].as_str().unwrap_or_default();
            assert!(!id.contains("history"), "out-of-scope related node `{id}`");
        }
    }

    // Slices from a normal seed only materialize compiled documents.
    let seed = expanded["hits"][0]["id"].as_str().unwrap().to_string();
    for kind in [SliceKind::Document, SliceKind::Execution, SliceKind::Hybrid] {
        let mut args = query_args(&a, &seed);
        args.exact = true;
        args.slice = Some(kind);
        let value = query_with(args);
        assert_eq!(value["current"], true);
        let slice = &value["payload"]["slice"];
        for piece in slice["pieces"].as_array().unwrap() {
            if let Some(path) = piece["source"]["path"].as_str() {
                assert!(
                    path.starts_with("normal/"),
                    "slice reached an out-of-scope source `{path}`"
                );
            }
            assert!(!piece["text"]
                .as_str()
                .unwrap_or_default()
                .contains(A_HISTORY_WORD));
        }
        assert!(!slice["seed"]["id"].as_str().unwrap().contains("history"));
    }
}

#[test]
fn single_file_scope_is_used_for_verification_and_mismatches_fail_closed() {
    let a = project_a();
    let single = a.join("normal/calc.md");
    compile(&single, &[], false);

    // The database lives beside the single file; `check`/`query` rediscover the
    // recorded single-file scope instead of scanning the whole directory.
    let checked = check(&a.join("normal"));
    assert_eq!(checked["success"], true, "{checked:?}");
    assert_eq!(checked["payload"]["scope"]["single_file"], "calc.md");
    let value = query(&a.join("normal"), "合外力");
    assert_eq!(value["current"], true);
    assert_eq!(value["payload"]["scope"]["single_file"], "calc.md");

    // A different requested root file cannot silently reuse that database.
    let error = query::run_query(&query_args(&a.join("normal/common.md"), "合外力"), None)
        .expect_err("a different single-file root is a scope mismatch");
    assert_eq!(
        error.code,
        marqdo_knowledge::diagnostic::code::SCOPE_MISMATCH
    );
    assert_eq!(error.exit_code, 2);
}

// ---------------------------------------------------------------------------
// Opt-in semantic channel
// ---------------------------------------------------------------------------

struct MockServer {
    port: u16,
    requests: Arc<AtomicUsize>,
}

impl MockServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                counter.fetch_add(1, Ordering::SeqCst);
                let response = handle(&mut stream);
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self { port, requests }
    }

    fn embed_args(&self) -> EmbeddingArgs {
        EmbeddingArgs {
            embedding_url: Some(format!("http://127.0.0.1:{}/v1", self.port)),
            embedding_model: Some("mock-embed".into()),
            embedding_revision: Some("r1".into()),
            allow_remote_embedding: false,
        }
    }

    fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

fn handle(stream: &mut TcpStream) -> String {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let read = stream.read(&mut chunk).unwrap_or(0);
        if read == 0 {
            return error_response(400);
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(position) = find_subsequence(&buffer, b"\r\n\r\n") {
            break position + 4;
        }
    };
    let header = String::from_utf8_lossy(&buffer[..header_end]).to_string();
    let content_length = header
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    while buffer.len() < header_end + content_length {
        let read = stream.read(&mut chunk).unwrap_or(0);
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let body = String::from_utf8_lossy(
        &buffer[header_end..(header_end + content_length).min(buffer.len())],
    );
    let value: serde_json::Value = match serde_json::from_str(&body) {
        Ok(value) => value,
        Err(_) => return error_response(400),
    };
    let inputs = value["input"].as_array().cloned().unwrap_or_default();
    // Deterministic vectors: history-only text is a separate direction from
    // ordinary knowledge text, so a leak would be visible as a hit.
    let data: Vec<serde_json::Value> = inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            let text = input.as_str().unwrap_or_default();
            let vector = if text.contains(A_HISTORY_WORD) {
                vec![1.0, 0.0, 0.0]
            } else {
                vec![0.0, 1.0, 0.0]
            };
            serde_json::json!({"index": index, "embedding": vector})
        })
        .collect();
    let body = serde_json::json!({"model": "mock-embed", "data": data}).to_string();
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
        body.len(),
        body
    )
}

fn error_response(status: u16) -> String {
    let body = serde_json::json!({"error": "bad request"}).to_string();
    format!(
        "HTTP/1.1 {status} Error\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
        body.len(),
        body
    )
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[test]
fn semantic_channel_only_embeds_and_recalls_the_recorded_scope() {
    let server = MockServer::start();
    let a = project_a();
    compile_with_embedding(&a, HISTORY_EXCLUDE, server.embed_args());
    assert!(server.requests() > 0, "the opt-in embedding channel ran");

    let mut args = query_args(&a, A_HISTORY_WORD);
    args.semantic = true;
    args.embedding = server.embed_args();
    let value = query_with(args);
    for path in source_paths(&value) {
        assert!(
            path.starts_with("normal/"),
            "semantic query returned an out-of-scope source `{path}`"
        );
    }
    for hit in value["hits"].as_array().unwrap() {
        assert!(!hit["snippet"]
            .as_str()
            .unwrap_or_default()
            .contains(A_HISTORY_WORD));
    }
    // Excluded history text never reached the embedding endpoint either: every
    // vector in the normal projection belongs to a compiled normal unit.
    let store = ReadStore::open(&a.join(".marqdo/knowledge.sqlite")).unwrap();
    let model_digest = store.build_meta().unwrap().embedding.unwrap()["model_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let vectors = store.embeddings(&model_digest, 10_000).unwrap();
    assert!(!vectors.is_empty());
    assert!(vectors.len() as u64 <= store.search_unit_count().unwrap());
}
