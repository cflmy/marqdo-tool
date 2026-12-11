mod common;

use std::{fs, path::Path};

use marqdo_lint::{
    input::{AnalysisStatus, MarqdoRunner, ProjectInput},
    rules::check_document,
};

fn load(source: &str) -> Option<ProjectInput> {
    let binary = std::env::var("MARQDO_BIN").ok().or_else(|| {
        eprintln!("MARQDO_BIN 未设置，跳过冻结核心控制规则测试");
        None
    })?;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("case.mq.md");
    fs::write(&path, source).unwrap();
    let runner = MarqdoRunner::discover(Some(Path::new(&binary))).unwrap();
    Some(ProjectInput::load(path, &runner, false).unwrap())
}

fn load_example(path: &str) -> Option<ProjectInput> {
    let binary = std::env::var("MARQDO_BIN").ok().or_else(|| {
        eprintln!("MARQDO_BIN 未设置，跳过冻结核心控制规则测试");
        None
    })?;
    let runner = MarqdoRunner::discover(Some(Path::new(&binary))).unwrap();
    Some(
        ProjectInput::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join(path),
            &runner,
            false,
        )
        .unwrap(),
    )
}

fn ids(project: &ProjectInput) -> Vec<String> {
    let mut ids: Vec<_> = project
        .documents
        .iter()
        .flat_map(check_document)
        .map(|diagnostic| diagnostic.id)
        .collect();
    ids.sort();
    ids
}

fn assert_complete(project: &ProjectInput) {
    assert_eq!(
        project.analysis_status,
        AnalysisStatus::Complete,
        "{}",
        project.core_output
    );
}

fn assert_has(project: &ProjectInput, expected: &str) {
    assert_complete(project);
    assert!(
        ids(project).iter().any(|id| id == expected),
        "缺少 {expected}，实际为 {:?}",
        ids(project)
    );
}

fn assert_no_control_rules(project: &ProjectInput) {
    assert_complete(project);
    assert_eq!(ids(project), Vec::<String>::new());
}

#[test]
fn saved_rc4_analysis_passes_without_running_core() {
    for stem in ["branches", "inventory", "multi-arm", "loop-jumps"] {
        let document = common::document(stem);
        let module = document.module.as_ref().unwrap();
        for function in &module.functions {
            let tree = marqdo_lint::alignment::align_function(&document.markdown, function);
            assert!(tree.complete, "{stem}: {:?}", tree.issues);
        }
        let diagnostics = check_document(&document);
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| !diagnostic.id.starts_with("MQD-BRANCH")
                    && !diagnostic.id.starts_with("MQD-LOOP")
                    && diagnostic.id != "MQD-CTRL-001"),
            "{stem}: {diagnostics:?}"
        );
    }
}

#[test]
fn t01_and_t19_branch_siblings_pass_in_h2_and_h3_segments() {
    for heading in ["## @exec 判断", "## @exec 判断\n\n### 处理分支"] {
        let source = format!(
            "{heading}\n\n说明判断含义。\n\n`params(x: Int)`\n\n**结果 = 0**\n\n1. `if x > 0`：正数返回一。\n\n   **结果 = 1**\n\n2. `else`：其他返回零。\n\n   **结果 = 0**\n\n`end`\n\n*return 结果*\n"
        );
        let Some(project) = load(&source) else { return };
        assert_no_control_rules(&project);
    }
}

#[test]
fn t02_one_item_wrapping_whole_branch_is_branch_001() {
    let Some(project) = load_example("examples/bad/branch-single-item.mq.md") else {
        return;
    };
    assert_has(&project, "MQD-BRANCH-001");
    let document = &project.documents[0];
    let function = &document.module.as_ref().unwrap().functions[0];
    let tree = marqdo_lint::alignment::align_function(&document.markdown, function);
    let branch = tree
        .controls
        .iter()
        .find(|control| control.kind == marqdo_lint::alignment::ControlKind::Branch)
        .unwrap();
    let item = document
        .markdown
        .nearest(branch.opener.node, "item")
        .unwrap();
    let diagnostic = check_document(document)
        .into_iter()
        .find(|diagnostic| diagnostic.id == "MQD-BRANCH-001")
        .unwrap();
    assert_eq!(diagnostic.span, document.markdown.nodes[item].span);
    assert_eq!(diagnostic.related_spans.len(), 2);
}

#[test]
fn t03_and_t25_plain_text_markers_never_become_branch_items() {
    let source = "## @exec 判断\n\n`params(x: Int)`\n\n**结果 = 0**\n\n1\\. 这段文字不是列表。\n\n`if x > 0`\n\n**结果 = 1**\n\n`else`\n\n**结果 = 0**\n\n`end`\n\n*return 结果*\n";
    let Some(project) = load(source) else { return };
    assert_has(&project, "MQD-BRANCH-002");
    let ids = ids(&project);
    assert!(!ids.contains(&"MQD-BRANCH-001".into()));
    assert!(!ids.contains(&"MQD-BRANCH-003".into()));
}

#[test]
fn t04_branch_opener_must_be_first_item_carrier() {
    let source = "## @exec 判断\n\n`params(x: Int)`\n\n**结果 = 0**\n\n1. **结果 = 0**\n\n   `if x > 0`：先初始化再判断。\n\n   **结果 = 1**\n\n2. `else`：其他保持零。\n\n`end`\n\n*return 结果*\n";
    let Some(project) = load(source) else { return };
    assert_has(&project, "MQD-BRANCH-002");
}

#[test]
fn t05_branch_arms_in_different_lists_are_not_siblings() {
    let source = "## @exec 判断\n\n`params(x: Int)`\n\n**结果 = 0**\n\n1. `if x > 0`：正数返回一。\n\n   **结果 = 1**\n\n这里把两个列表分开。\n\n1. `else`：其他返回零。\n\n   **结果 = 0**\n\n`end`\n\n*return 结果*\n";
    let Some(project) = load(source) else { return };
    assert_has(&project, "MQD-BRANCH-003");
}

#[test]
fn t06_loop_item_and_t08_branch_containing_loop_pass() {
    let Some(project) = load_example("examples/nested/inventory.mq.md") else {
        return;
    };
    assert_no_control_rules(&project);

    let source = "## @exec 循环\n\n`params()`\n\n**位置 = 0**\n\n- `while 位置 < 1`：每轮前进一步，到达一时终止。\n\n  **位置 = 位置 + 1**\n\n  `end`\n\n*return 位置*\n";
    let Some(project) = load(source) else { return };
    assert_no_control_rules(&project);
}

#[test]
fn t07_ordered_item_is_not_the_recommended_loop_container() {
    let source = "## @exec 循环\n\n`params()`\n\n**位置 = 0**\n\n1. `while 位置 < 1`：每轮前进一步。\n\n   **位置 = 位置 + 1**\n\n   `end`\n\n*return 位置*\n";
    let Some(project) = load(source) else { return };
    assert_has(&project, "MQD-LOOP-001");
}

#[test]
fn t09_loop_containing_branch_preserves_both_container_kinds() {
    let source = "## @exec 嵌套\n\n`params()`\n\n**位置 = 0**\n\n**结果 = 0**\n\n- `while 位置 < 1`：只处理一轮，随后终止。\n\n  1. `if 位置 == 0`：第一轮写入一。\n\n     **结果 = 1**\n\n  2. `else`：后续轮次写入零。\n\n     **结果 = 0**\n\n  `end`\n\n  **位置 = 位置 + 1**\n\n  `end`\n\n*return 结果*\n";
    let Some(project) = load(source) else { return };
    assert_no_control_rules(&project);
}

#[test]
fn t10_sequential_loops_remain_independent() {
    let source = "## @exec 两段循环\n\n`params()`\n\n**位置 = 0**\n\n- `while 位置 < 1`：第一段处理到一。\n\n  **位置 = 位置 + 1**\n\n  `end`\n\n- `while 位置 < 2`：第二段处理到二。\n\n  **位置 = 位置 + 1**\n\n  `end`\n\n*return 位置*\n";
    let Some(project) = load(source) else { return };
    assert_no_control_rules(&project);
    let module = project.documents[0].module.as_ref().unwrap();
    let loops = marqdo_lint::model::semantic_nodes(&module.functions[0].body)
        .filter(|node| node.get("kind").and_then(serde_json::Value::as_str) == Some("loop"))
        .count();
    assert_eq!(loops, 2);
}

#[test]
fn t11_and_t12_inert_code_regions_do_not_supply_control_or_hidden_statements() {
    let source = "## @exec 惰性代码\n\n`params(x: Int)`\n\n**结果 = 0**\n\n```text\nend\n**结果 = 99**\n```\n\n`if x > 0`\n\n    **结果 = 1**\n\n`else`\n\n**结果 = 0**\n\n`end`\n\n*return 结果*\n";
    let Some(project) = load(source) else { return };
    assert_complete(&project);
    let ids = ids(&project);
    assert!(!ids.contains(&"MQD-CTRL-001".into()));
    assert!(project.documents[0]
        .markdown
        .nodes
        .iter()
        .any(|node| node.kind == "code_block"
            && node
                .literal
                .as_deref()
                .is_some_and(|text| text.contains("end"))));
}

#[test]
fn t20_cross_heading_control_is_incomplete_and_never_visually_repaired() {
    let source = "## @exec 跨段\n\n`params(x: Int)`\n\n`if x > 0`\n\n### 另一段\n\n**结果 = 1**\n\n`end`\n\n*return 结果*\n";
    let Some(project) = load(source) else { return };
    assert_eq!(project.analysis_status, AnalysisStatus::AnalysisIncomplete);
    assert!(ids(&project).is_empty());
    assert!(project.core_output.contains("sem.unclosed_control"));
}

#[test]
fn t26_task_checkbox_and_t32_legacy_keywordless_items_add_no_control_semantics() {
    let source = "## @exec 旧版外观\n\n- [ ] 这只是待办，不是 while 条件。\n\n1. 这段文字没有 if 关键字。\n\n   **结果 = 1**\n\n2. 这段文字也没有 else 关键字。\n\n   **结果 = 0**\n\n*return 结果*\n";
    let Some(project) = load(source) else { return };
    assert_no_control_rules(&project);
    let module = project.documents[0].module.as_ref().unwrap();
    assert!(
        !marqdo_lint::model::semantic_nodes(&module.functions[0].body).any(|node| {
            matches!(
                node.get("kind").and_then(serde_json::Value::as_str),
                Some("branch" | "loop")
            )
        })
    );
}

#[test]
fn semantic_nesting_outside_the_parent_list_is_loop_003() {
    let source = "## @exec 错位嵌套\n\n`params(启用: Bool)`\n\n**位置 = 0**\n\n**结果 = 0**\n\n1. `if 启用`：启用后处理。\n\n2. `else`：未启用也保持确定结果。\n\n- `while 位置 < 1`：视觉上脱离了父分支。\n\n  **位置 = 位置 + 1**\n\n  **结果 = 位置**\n\n  `end`\n\n`end`\n\n*return 结果*\n";
    let Some(project) = load(source) else { return };
    assert_has(&project, "MQD-LOOP-003");
}

#[test]
fn branch_loop_and_end_diagnostics_are_reported_independently() {
    let missing_prose = "## @exec 分支说明\n\n`params(x: Int)`\n\n**结果 = 0**\n\n1. `if x > 0`\n\n   **结果 = 1**\n\n2. `else`\n\n   **结果 = 0**\n\n`end`\n\n*return 结果*\n";
    let Some(project) = load(missing_prose) else {
        return;
    };
    assert_has(&project, "MQD-BRANCH-004");

    let missing_loop_prose = "## @exec 循环说明\n\n`params()`\n\n**位置 = 0**\n\n- `while 位置 < 1`\n\n  **位置 = 位置 + 1**\n\n  `end`\n\n*return 位置*\n";
    let Some(project) = load(missing_loop_prose) else {
        return;
    };
    assert_has(&project, "MQD-LOOP-002");

    let detached_end = "## @exec 循环结束\n\n`params()`\n\n**位置 = 0**\n\n- `while 位置 < 1`：每轮前进一步。\n\n  **位置 = 位置 + 1**\n\n`end`\n\n*return 位置*\n";
    let Some(project) = load(detached_end) else {
        return;
    };
    assert_has(&project, "MQD-CTRL-001");

    let branch_end_in_list = "## @exec 分支结束\n\n`params(x: Int)`\n\n**结果 = 0**\n\n1. `if x > 0`：正数返回一。\n\n   **结果 = 1**\n\n2. `else`：其他返回零。\n\n   **结果 = 0**\n\n   `end`\n\n*return 结果*\n";
    let Some(project) = load(branch_end_in_list) else {
        return;
    };
    assert_has(&project, "MQD-CTRL-001");
}

#[test]
fn prose_before_first_carrier_does_not_form_a_branch_head() {
    let Some(project) = load("## @exec choose\n\n**x = 0**\n\n1. Check the input.\n\n   `if true`\n\n   **x = 1**\n\n`end`\n\n*return x*\n") else { return };
    assert_complete(&project);
    assert_has(&project, "MQD-BRANCH-002");
}

#[test]
fn a_branch_body_outside_its_item_is_a_layout_mismatch() {
    let Some(project) =
        load("## @exec choose\n\n**x = 0**\n\n1. `if true`\n\n**x = 1**\n\n`end`\n\n*return x*\n")
    else {
        return;
    };
    assert_complete(&project);
    assert_has(&project, "MQD-LOOP-003");
}

fn core_available() -> bool {
    std::env::var_os("MARQDO_BIN").is_some()
}

#[test]
fn current_branch_rules_anchor_each_affected_arm() {
    if !core_available() {
        return;
    }
    let good = include_str!("fixtures/control/multi-arm.mq.md");
    assert_no_control_rules(&load(good).unwrap());
    for (source, rule, anchor, related) in [
        (
            good.replace("3. `else if false`", "   `else if false`"),
            "MQD-BRANCH-001",
            "2. `else if true`",
            "`else if false`",
        ),
        (
            good.replace("3. `else if false`", "3. 先解释 `else if false`"),
            "MQD-BRANCH-002",
            "`else if false`",
            "3. 先解释",
        ),
        (
            good.replace(
                "3. `else if false`",
                "3. 提供阅读间隔。\n4. `else if false`",
            ),
            "MQD-BRANCH-003",
            "`else if true`",
            "`else if false`",
        ),
        (
            good.replace(
                "3. `else if false`",
                "\n这里结束前一个列表。\n\n1. `else if false`",
            ),
            "MQD-BRANCH-003",
            "`else if true`",
            "`else if false`",
        ),
        (
            good.replace("：最后一个条件。", ""),
            "MQD-BRANCH-004",
            "`else if false`",
            "3. `else if false`",
        ),
        (
            good.replace("   *return 3*", "\n*return 3*\n"),
            "MQD-LOOP-003",
            "*return 3*",
            "`else if false`",
        ),
        (
            good.replace("\n`end`", "\n   `end`"),
            "MQD-CTRL-001",
            "`end`",
            "`if false`",
        ),
    ] {
        let project = load(&source).unwrap();
        assert_complete(&project);
        let document = &project.documents[0];
        let diagnostics = check_document(document);
        assert!(
            diagnostics.iter().any(|diagnostic| {
                diagnostic.id == rule
                    && document
                        .source
                        .slice(diagnostic.span)
                        .unwrap()
                        .starts_with(anchor)
                    && diagnostic
                        .related_spans
                        .iter()
                        .any(|span| document.source.slice(*span).unwrap().starts_with(related))
            }),
            "未找到 {rule} 的 {anchor} / {related}: {diagnostics:?}"
        );
        if rule == "MQD-CTRL-001" {
            assert_eq!(
                diagnostics
                    .iter()
                    .filter(|diagnostic| diagnostic.id == rule)
                    .count(),
                1
            );
        }
    }
}

#[test]
fn current_jump_rules_check_the_arm_container_and_carrier_style() {
    if !core_available() {
        return;
    }
    let good = include_str!("fixtures/control/loop-jumps.mq.md");
    assert_no_control_rules(&load(good).unwrap());
    let styled = good
        .replace("     `continue`", "     *continue*")
        .replace("`else if true`", "**else if true**");
    let detached = "## @exec main\n\n根据条件停止扫描。\n\n`while true`\n\n1. `if false`：忽略本轮。\n\n   `continue`\n\n2. `else if true`：结束扫描。\n\n*break*\n\n`end`\n\n`end`\n\n*return 1*\n";
    let config = marqdo_lint::config::LintConfig::default()
        .resolve(None)
        .unwrap();
    for (source, expected) in [
        (
            styled.as_str(),
            vec![
                ("MQD-STYLE-001", "*continue*"),
                ("MQD-STYLE-001", "**else if true**"),
            ],
        ),
        (
            detached,
            vec![("MQD-LOOP-003", "*break*"), ("MQD-STYLE-001", "*break*")],
        ),
    ] {
        let project = load(source).unwrap();
        assert_complete(&project);
        let document = &project.documents[0];
        let result = marqdo_lint::engine::analyze_document(document, &config);
        assert!(
            result.alignment_issues.is_empty(),
            "{:?}",
            result.alignment_issues
        );
        let diagnostics = result.diagnostics;
        for (id, payload) in expected {
            assert!(
                diagnostics.iter().any(|diagnostic| {
                    diagnostic.id == id
                        && document.source.slice(diagnostic.span).unwrap() == payload
                }),
                "缺少 {id} {payload}: {diagnostics:?}"
            );
        }
        if source == styled {
            assert_eq!(result.metrics[0].statement_count, 9);
        }
        assert!(!result.metrics[0].has_explicit_effects);
    }
}
