#![allow(dead_code)]

use std::path::PathBuf;

use marqdo_lint::{
    input::SourceDocument,
    model::{ExecutionProjection, MarkdownTree},
};

pub fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/current")
        .join(name)
}

pub fn analysis_value(stem: &str) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(fixture_path(&format!("{stem}.analysis.json"))).unwrap())
        .unwrap()
}

/// A retired versioned Analysis artifact, kept only as a fail-closed negative.
pub fn retired_analysis_bytes(stem: &str) -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/rc4")
            .join(format!("{stem}.analysis.json")),
    )
    .unwrap()
}

pub fn projection(stem: &str) -> ExecutionProjection {
    ExecutionProjection::from_json(analysis_value(stem)).unwrap()
}

pub fn document(stem: &str) -> SourceDocument {
    let projection = projection(stem);
    let module = projection.entry_module().unwrap().clone();
    let source = module
        .source_snapshot(fixture_path(&format!("{stem}.mq.md")))
        .unwrap();
    let markdown = MarkdownTree::from_analysis(
        module.document.clone(),
        &module.units,
        &module.functions,
        &source,
    )
    .unwrap();
    SourceDocument {
        source,
        markdown,
        module: Some(module),
    }
}

pub fn require_core() -> Option<PathBuf> {
    std::env::var_os("MARQDO_BIN").map(PathBuf::from)
}
