use std::{fs, path::Path};

use marqdo_lint::{
    input::{AnalysisStatus, MarqdoRunner, ProjectInput},
    metrics::{measure_document, NarrativeConfig, NarrativeStatus},
    rules::{check_documentation, Severity},
};

fn load(source: &str) -> Option<ProjectInput> {
    let binary = std::env::var("MARQDO_BIN").ok().or_else(|| {
        eprintln!("MARQDO_BIN 未设置，跳过冻结核心叙述规则测试");
        None
    })?;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("case.mq.md");
    fs::write(&path, source).unwrap();
    let runner = MarqdoRunner::discover(Some(Path::new(&binary))).unwrap();
    Some(ProjectInput::load(path, &runner, false).unwrap())
}

fn metrics(project: &ProjectInput) -> Vec<marqdo_lint::metrics::FunctionNarrative> {
    assert_eq!(
        project.analysis_status,
        AnalysisStatus::Complete,
        "{}",
        project.core_output
    );
    measure_document(&project.documents[0], NarrativeConfig::default())
}

fn diagnostics(project: &ProjectInput) -> Vec<marqdo_lint::diagnostics::Diagnostic> {
    assert_eq!(
        project.analysis_status,
        AnalysisStatus::Complete,
        "{}",
        project.core_output
    );
    check_documentation(&project.documents[0], NarrativeConfig::default())
}

#[test]
fn t14_t15_and_t24_unicode_nfc_counts_use_code_points_not_utf8_bytes() {
    let decomposed = "## @exec Unicode\n\nCafe\u{301}， 处理 😀\n\n`params(x: Int)`\n\n**结果 = x**\n\n*return 结果*\n";
    let composed =
        "## @exec Unicode\n\nCafé， 处理 😀\n\n`params(x: Int)`\n\n**结果 = x**\n\n*return 结果*\n";
    let Some(first) = load(decomposed) else {
        return;
    };
    let Some(second) = load(composed) else { return };
    let first = metrics(&first);
    let second = metrics(&second);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].n, 7);
    assert_eq!(first[0].e, 29);
    assert_eq!(first[0].ratio, Some(7.0 / 36.0));
    assert_eq!(first[0].measurement_version, 1);
    assert_eq!((first[0].n, first[0].e), (second[0].n, second[0].e));

    let english =
        "## @exec English\n\nEnglish prose\n\n`params(x: Int)`\n\n**结果 = x**\n\n*return 结果*\n";
    let Some(english) = load(english) else { return };
    assert_eq!(metrics(&english)[0].n, 12);
}

#[test]
fn t13_t21_and_t22_knowledge_and_tables_cannot_inflate_the_main_ratio() {
    let base = "## @exec 计算\n\n计算结果。\n\n`params(x: Int)`\n\n**结果 = x**\n\n返回结果。\n\n*return 结果*\n";
    let knowledge = "## @knowledge 资料\n\n**大量** `惰性` 内容不参与执行，也不增加叙述。\n\n## @exec 计算\n\n计算结果。\n\n`params(x: Int)`\n\n**结果 = x**\n\n返回结果。\n\n*return 结果*\n";
    let table = "## @exec 计算\n\n计算结果。\n\n`params(x: Int)`\n\n| 列甲 | 列乙 |\n| --- | --- |\n| 很长的表格资料 | 其他数据 |\n\n**结果 = x**\n\n返回结果。\n\n*return 结果*\n";
    let Some(base) = load(base) else { return };
    let Some(knowledge) = load(knowledge) else {
        return;
    };
    let Some(table) = load(table) else { return };
    let base = metrics(&base);
    let knowledge = metrics(&knowledge);
    let table = metrics(&table);
    assert_eq!((base[0].n, base[0].e), (knowledge[0].n, knowledge[0].e));
    assert_eq!((base[0].n, base[0].e), (table[0].n, table[0].e));
    assert_eq!(base[0].statement_count, table[0].statement_count);
    assert_eq!(base[0].table_n, 0);
    assert!(table[0].table_n > 0);
}

#[test]
fn doc_001_and_doc_002_check_explanation_existence_and_position() {
    let missing_entry = "## @exec 缺少入口\n\n`params(x: Int)`\n\n**结果 = x**\n\n返回整数结果。\n\n*return 结果*\n";
    let Some(project) = load(missing_entry) else {
        return;
    };
    assert!(diagnostics(&project)
        .iter()
        .any(|diagnostic| diagnostic.id == "MQD-DOC-001"));

    let missing_result = "## @exec 缺少结果\n\n计算输入并返回。\n\n`params(x: Int)`\n\n**结果 = x**\n\n*return 结果*\n";
    let Some(project) = load(missing_result) else {
        return;
    };
    assert!(diagnostics(&project)
        .iter()
        .any(|diagnostic| diagnostic.id == "MQD-DOC-002"));

    let covered = "## @exec 已说明\n\n计算输入并返回。\n\n`params(x: Int)`\n\n**结果 = x**\n\n返回整数结果，没有单位。\n\n*return 结果*\n";
    let Some(project) = load(covered) else { return };
    assert!(!diagnostics(&project)
        .iter()
        .any(|diagnostic| { matches!(diagnostic.id.as_str(), "MQD-DOC-001" | "MQD-DOC-002") }));
}

#[test]
fn t23_trivial_short_functions_only_receive_info_ratio_diagnostics() {
    let source = "## @exec 短函数\n\n`params(x: Int)`\n\n**结果 = x**\n\n*return 结果*\n";
    let Some(project) = load(source) else { return };
    let diagnostics = diagnostics(&project);
    let ratio = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.id == "MQD-DOC-003")
        .unwrap();
    assert_eq!(ratio.severity, Severity::Info);
    assert!(!diagnostics
        .iter()
        .any(|diagnostic| diagnostic.id == "MQD-DOC-004"));
}

#[test]
fn long_functions_use_warning_ratio_and_h3_reading_sections() {
    let assignments = "**甲 = x**\n\n**乙 = 甲**\n\n**丙 = 乙**\n\n**丁 = 丙**\n\n**结果 = 丁**";
    let without_section =
        format!("## @exec 长函数\n\n`params(x: Int)`\n\n{assignments}\n\n*return 结果*\n");
    let with_section = format!(
        "## @exec 长函数\n\n计算并返回结果。\n\n`params(x: Int)`\n\n### 计算阶段\n\n{assignments}\n\n返回整数结果。\n\n*return 结果*\n"
    );
    let Some(long) = load(&without_section) else {
        return;
    };
    let Some(sectioned) = load(&with_section) else {
        return;
    };
    let long_diagnostics = diagnostics(&long);
    assert_eq!(
        long_diagnostics
            .iter()
            .find(|diagnostic| diagnostic.id == "MQD-DOC-003")
            .unwrap()
            .severity,
        Severity::Warning
    );
    assert!(long_diagnostics
        .iter()
        .any(|diagnostic| diagnostic.id == "MQD-DOC-004"));
    assert!(!diagnostics(&sectioned)
        .iter()
        .any(|diagnostic| diagnostic.id == "MQD-DOC-004"));

    let sectioned_metrics = metrics(&sectioned);
    assert_eq!(sectioned_metrics[0].heading_segment_count, 1);
    assert_eq!(sectioned_metrics[0].n, 13);
}

#[test]
fn carrier_markup_replacement_is_metric_and_doc_rule_neutral() {
    let sources = [
        "## @exec 载体\n\n计算输入。\n\n`params(x: Int)`\n\n**结果 = x**\n\n返回结果。\n\n*return 结果*\n",
        "## @exec 载体\n\n计算输入。\n\n`params(x: Int)`\n\n*结果 = x*\n\n返回结果。\n\n`return 结果`\n",
        "## @exec 载体\n\n计算输入。\n\n`params(x: Int)`\n\n`结果 = x`\n\n返回结果。\n\n**return 结果**\n",
    ];
    let mut expected = None;
    for source in sources {
        let Some(project) = load(source) else { return };
        let current_metrics = metrics(&project);
        let current_rules: Vec<_> = diagnostics(&project)
            .into_iter()
            .map(|diagnostic| (diagnostic.id, diagnostic.severity))
            .collect();
        let current = (
            current_metrics[0].n,
            current_metrics[0].e,
            current_metrics[0].statement_count,
            current_rules,
        );
        if let Some(expected) = &expected {
            assert_eq!(&current, expected);
        } else {
            expected = Some(current);
        }
    }
}

#[test]
fn zero_denominator_is_explicitly_not_applicable() {
    let source = "## @exec 空函数\n";
    let Some(project) = load(source) else { return };
    let metrics = metrics(&project);
    assert_eq!(metrics.len(), 1);
    assert_eq!((metrics[0].n, metrics[0].e), (0, 0));
    assert_eq!(metrics[0].ratio, None);
    assert_eq!(metrics[0].status, NarrativeStatus::NotApplicable);
    assert!(!diagnostics(&project)
        .iter()
        .any(|diagnostic| diagnostic.id == "MQD-DOC-003"));
}

#[test]
fn repeated_long_prose_is_reported_conservatively_as_coverage_data() {
    let source = "## @exec 重复\n\n这是完全重复且足够长的说明。\n\n这是完全重复且足够长的说明。\n\n`params(x: Int)`\n\n**结果 = x**\n\n返回结果。\n\n*return 结果*\n";
    let Some(project) = load(source) else { return };
    let metrics = metrics(&project);
    assert_eq!(metrics[0].coverage.repeated_prose_spans.len(), 1);
}
