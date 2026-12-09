mod common;

use std::{fs, path::Path};

use common::{document, require_core};
use marqdo_lint::{
    alignment::{
        align_function, statement_count, ArmRole, BodyOwner, JumpKind, ReadableControlTree,
    },
    input::{AnalysisStatus, MarqdoRunner, ProjectInput},
    model::ExecutionProjection,
};
use serde_json::{json, Value};

fn frozen(
    stem: &str,
) -> (
    marqdo_lint::model::MarkdownTree,
    marqdo_lint::model::AnalysisFunction,
) {
    let document = document(stem);
    let module = document.module.as_ref().unwrap();
    let analysis = module.functions[0].clone();
    (document.markdown, analysis)
}

#[test]
fn four_arms_have_unique_spans_and_share_one_end() {
    let (markdown, analysis) = frozen("multi-arm");
    let tree = align_function(&markdown, &analysis);
    assert!(tree.complete, "{:?}", tree.issues);
    let [branch] = tree.controls.as_slice() else {
        panic!("expected a single branch group")
    };
    assert_eq!(branch.end.as_ref().unwrap().payload, "end");
    assert_eq!(
        branch
            .arms
            .iter()
            .map(|arm| (arm.role, arm.analysis_index))
            .collect::<Vec<_>>(),
        vec![
            (ArmRole::If, Some(0)),
            (ArmRole::ElseIf, Some(1)),
            (ArmRole::ElseIf, Some(2)),
            (ArmRole::Else, Some(3))
        ]
    );
    assert_eq!(statement_count(&analysis), 5);
}

#[test]
fn jumps_match_the_nearest_loop_and_children_match_their_actual_arm() {
    let (markdown, analysis) = frozen("loop-jumps");
    let tree = align_function(&markdown, &analysis);
    assert!(tree.complete, "{:?}", tree.issues);
    assert_eq!(tree.controls.len(), 4);
    assert_eq!(
        tree.controls[2].parent,
        Some(BodyOwner {
            control: 1,
            arm: Some(1)
        })
    );
    assert_eq!(
        tree.controls[3].parent,
        Some(BodyOwner {
            control: 1,
            arm: Some(2)
        })
    );
    assert_eq!(
        tree.jumps
            .iter()
            .map(|jump| (jump.kind, jump.target_loop))
            .collect::<Vec<_>>(),
        [
            (JumpKind::Continue, 0),
            (JumpKind::Break, 2),
            (JumpKind::Continue, 3),
            (JumpKind::Break, 0)
        ]
    );
    assert_eq!(
        tree.jumps.last().unwrap().parent,
        BodyOwner {
            control: 1,
            arm: Some(2)
        }
    );
    assert_eq!(statement_count(&analysis), 9);
}

#[test]
fn rejects_duplicate_and_reordered_arms_and_missing_nonempty_fallback() {
    let (markdown, analysis) = frozen("multi-arm");
    for mutate in [
        |arms: &mut Vec<Value>| arms[2]["condition_span"] = arms[1]["condition_span"].clone(),
        |arms: &mut Vec<Value>| arms.swap(1, 2),
        |arms: &mut Vec<Value>| {
            arms.pop();
        },
    ] {
        let mut invalid = analysis.clone();
        mutate(invalid.body[0]["arms"].as_array_mut().unwrap());
        let tree = align_function(&markdown, &invalid);
        assert!(!tree.complete);
        assert!(tree.issues[0].contains("分支臂"), "{:?}", tree.issues);
    }
}

#[test]
fn rejects_a_jump_projected_in_the_wrong_body() {
    let (markdown, mut analysis) = frozen("loop-jumps");
    let arms = &mut analysis.body[0]["body"][0]["arms"];
    let jump = arms[0]["body"].as_array_mut().unwrap().remove(0);
    arms[1]["body"].as_array_mut().unwrap().insert(0, jump);
    let tree = align_function(&markdown, &analysis);
    assert!(!tree.complete);
    assert!(tree.issues[0].contains("所属语句体"), "{:?}", tree.issues);
}

fn live_alignment(runner: &MarqdoRunner, source: &str) -> ReadableControlTree {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("case.mq.md");
    fs::write(&file, source).unwrap();
    let project = ProjectInput::load(file, runner, false).unwrap();
    assert_eq!(
        project.analysis_status,
        AnalysisStatus::Complete,
        "{}",
        project.core_output
    );
    let document = &project.documents[0];
    let tree = align_function(
        &document.markdown,
        &document.module.as_ref().unwrap().functions[0],
    );
    assert!(tree.complete, "{:?}", tree.issues);
    tree
}

#[test]
fn separate_else_and_if_payloads_open_nested_groups() {
    let Some(binary) = require_core() else {
        return;
    };
    let runner = MarqdoRunner::discover(Some(Path::new(&binary))).unwrap();
    let source =
        "## @exec main\n\n`if false`\n\n`else` `if true`\n\n*return 1*\n\n`end`\n\n`end`\n";
    let tree = live_alignment(&runner, source);
    let [outer, inner] = tree.controls.as_slice() else {
        panic!("expected two groups")
    };
    assert_ne!(
        outer.end.as_ref().unwrap().span,
        inner.end.as_ref().unwrap().span
    );
    assert_eq!(
        inner.parent,
        Some(BodyOwner {
            control: 0,
            arm: Some(1)
        })
    );
}

#[test]
fn saved_artifact_has_one_analysis_revision() {
    let projection = ExecutionProjection::from_json(common::analysis_value("multi-arm")).unwrap();
    assert!(projection.raw.get("schema_version").is_none());
    assert_eq!(projection.modules[0].functions[0].effects, vec!["unknown"]);
    assert_eq!(
        projection.modules[0].units[0].kind,
        marqdo_lint::model::UnitKind::Root
    );
    let _ = json!(null);
}
