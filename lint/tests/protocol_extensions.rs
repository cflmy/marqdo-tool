//! Boundary tests for versionless capability extensions on `marqdo.analysis`.

mod common;

use marqdo_lint::model::ExecutionProjection;
use serde_json::json;

fn with_root_extensions(capability: &str, critical: bool) -> serde_json::Value {
    let mut raw = common::analysis_value("branches");
    raw["extensions"] = json!({});
    raw["extensions"][capability] = json!({"critical": critical, "data": {"metric": 1}});
    raw
}

#[test]
fn unknown_non_critical_extension_is_skipped_without_changing_core() {
    let raw = with_root_extensions("com.example.metrics", false);
    let projection =
        ExecutionProjection::from_json(raw).expect("non-critical extension is optional");
    assert_eq!(projection.modules.len(), 1);
    assert!(projection.raw["extensions"]["com.example.metrics"]["critical"] == json!(false));
}

#[test]
fn unknown_critical_extension_rejects_the_analysis() {
    let raw = with_root_extensions("com.example.metrics", true);
    let error = ExecutionProjection::from_json(raw).unwrap_err();
    assert!(error.contains("com.example.metrics"), "{error}");
    assert!(error.contains("关键能力"), "{error}");
}

#[test]
fn invalid_wrapper_or_identity_is_rejected() {
    let mut extra_member = with_root_extensions("com.example.metrics", false);
    extra_member["extensions"]["com.example.metrics"]["note"] = json!("extra");
    assert!(ExecutionProjection::from_json(extra_member).is_err());

    let mut bad_flag = with_root_extensions("com.example.metrics", false);
    bad_flag["extensions"]["com.example.metrics"]["critical"] = json!("false");
    assert!(ExecutionProjection::from_json(bad_flag).is_err());

    let mut bad_identity = with_root_extensions("Com.Example", false);
    assert!(ExecutionProjection::from_json(bad_identity.clone()).is_err());
    bad_identity["extensions"] = json!({"single": {"critical": false, "data": {}}});
    assert!(ExecutionProjection::from_json(bad_identity).is_err());
}

#[test]
fn duplicate_capability_or_core_key_is_rejected_on_raw_bytes() {
    let duplicate_capability = br#"{
      "schema": "marqdo.analysis",
      "producer": {"name": "marqdo", "version": "3.1.1-beta.2", "markdown_profile": "marqdo.md.v1"},
      "project": {"root_id": "sha256:0000000000000000000000000000000000000000000000000000000000000000", "identity_kind": "workspace_snapshot", "entry_module_id": "root:default::a.mq.md", "lock_digest": "", "manifest_digest": "", "stdlib": null, "extensions": []},
      "modules": [],
      "diagnostics": [],
      "extensions": {
        "com.example.a": {"critical": false, "data": {}},
        "com.example.a": {"critical": false, "data": {}}
      }
    }"#;
    let error = ExecutionProjection::from_bytes(duplicate_capability).unwrap_err();
    assert!(error.contains("重复键"), "{error}");

    let duplicate_core = br#"{"schema":"marqdo.analysis","schema":"marqdo.analysis"}"#;
    let error = ExecutionProjection::from_bytes(duplicate_core).unwrap_err();
    assert!(error.contains("重复键"), "{error}");
}

#[test]
fn extension_budget_is_enforced() {
    let mut raw = common::analysis_value("branches");
    let mut map = serde_json::Map::new();
    for index in 0..65 {
        map.insert(
            format!("com.example.metric{index}"),
            json!({"critical": false, "data": {}}),
        );
    }
    raw["extensions"] = serde_json::Value::Object(map);
    let error = ExecutionProjection::from_json(raw).unwrap_err();
    assert!(error.contains("超过预算"), "{error}");

    let mut oversized = common::analysis_value("branches");
    oversized["extensions"] = json!({
        "com.example.blob": {"critical": false, "data": {"blob": "x".repeat(300 * 1024)}}
    });
    let error = ExecutionProjection::from_json(oversized).unwrap_err();
    assert!(error.contains("超过预算"), "{error}");
}

#[test]
fn diagnostic_extensions_follow_the_same_rules() {
    let mut raw = common::analysis_value("branches");
    let module = raw["modules"][0]["id"].as_str().unwrap().to_string();
    let mut diagnostic = json!({
        "module": module,
        "relative_path": "branches.mq.md",
        "span": null,
        "line": null,
        "column": null,
        "severity": "warning",
        "code": "test.guidance",
        "message": "example",
        "hints": []
    });
    diagnostic["extensions"] = json!({
        "marqdo.diagnostic.guidance": {"critical": false, "data": {"reason": "example"}}
    });
    raw["diagnostics"] = json!([diagnostic]);
    ExecutionProjection::from_json(raw.clone()).expect("non-critical diagnostic extension");

    raw["diagnostics"][0]["extensions"]["marqdo.diagnostic.guidance"]["critical"] = json!(true);
    let error = ExecutionProjection::from_json(raw).unwrap_err();
    assert!(error.contains("marqdo.diagnostic.guidance"), "{error}");
}
