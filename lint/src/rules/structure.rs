//! Document-level structure and navigation rules (issue #13, marqdo#55 §13.1).
//!
//! These rules read only the public Analysis revision 3 projection supplied by
//! one `check --emit`. They never parse Markdown, guess execution from text or
//! call another repository's private code. The facts they consume are the
//! `units[]` identity/mode projection, the `anchors[]` navigation names and the
//! `references[]`/`imports[]` relation split documented in
//! `spec/document-structure.md` (CLI).

use std::collections::BTreeMap;

use crate::{
    diagnostics::Diagnostic,
    input::{ProjectInput, SourceDocument},
    model::{AnalysisModule, IdentityKind, ReferenceState, Span, UnitKind},
};

/// Document-local structure/navigation diagnostics.
pub fn check_document_structure(document: &SourceDocument) -> Vec<Diagnostic> {
    let Some(module) = &document.module else {
        return Vec::new();
    };
    let mut diagnostics = duplicate_heading_name_rules(module);
    diagnostics.extend(level_jump_rules(module));
    diagnostics.extend(link_not_import_rules(module));
    diagnostics.extend(unused_import_rules(module));
    diagnostics.extend(entry_navigation_rules(module));
    diagnostics
}

/// Project-level entry rule.
///
/// The project-level entry convention (`index.mq.md`, marqdo#55 §6) is checked
/// only for real projects: a manifest-backed project or a multi-module load.
/// A standalone single-file document is not a project and is never warned
/// about its file name.
pub fn check_project(project: &ProjectInput) -> Vec<Diagnostic> {
    let Some(analysis) = &project.analysis else {
        return Vec::new();
    };
    let Some(entry) = analysis.entry_module() else {
        return Vec::new();
    };
    let is_project =
        analysis.project.identity_kind == IdentityKind::Manifest || analysis.modules.len() > 1;
    if !is_project || entry.relative_path == "index.mq.md" {
        return Vec::new();
    }
    vec![
        Diagnostic::new("MQD-ENTRY-001", Span::new(0, 0)).with_message(format!(
            "项目级入口约定为 `index.mq.md`，当前入口是 `{}`；导航入口名不改变执行语义，\
         但项目级入口应稳定为 `index.mq.md`，便于读者从同一位置进入（marqdo#55 §6）",
            entry.relative_path
        )),
    ]
}

/// A heading name that is legal in the language but ambiguous for readers.
///
/// The language allows the same canonical heading name under different
/// parents; anchors then get numbered suffixes (`name`, `name-2`, ...). That is
/// valid, but a cross-document reader cannot rely on a bare anchor. This info
/// rule asks the author to use a unique name or the full unit path when the
/// document is intended as navigation.
fn duplicate_heading_name_rules(module: &AnalysisModule) -> Vec<Diagnostic> {
    let mut by_name: BTreeMap<&str, Vec<&crate::model::AnalysisUnit>> = BTreeMap::new();
    for unit in &module.units {
        if unit.name.is_empty() || unit.path.is_empty() {
            continue;
        }
        by_name.entry(unit.name.as_str()).or_default().push(unit);
    }
    let mut diagnostics = Vec::new();
    for (name, units) in by_name {
        if units.len() < 2 {
            continue;
        }
        let paths = units
            .iter()
            .map(|unit| format!("`{}`", unit.path.join("/")))
            .collect::<Vec<_>>()
            .join("、");
        for unit in &units {
            let span = unit.heading_span.unwrap_or(unit.span);
            diagnostics.push(
                Diagnostic::new("MQD-STRUCT-001", span)
                    .with_message(format!("标题名 `{name}` 在多个作用域出现：{paths}")),
            );
        }
    }
    diagnostics
}

/// A heading that skips one or more levels below a real parent unit.
///
/// Top-level headings under the document root are exempt: using `##` as the
/// first heading is a valid style, not a jump from a parent unit.
fn level_jump_rules(module: &AnalysisModule) -> Vec<Diagnostic> {
    let mut by_id = BTreeMap::new();
    for unit in &module.units {
        by_id.insert(unit.id.as_str(), unit);
    }
    let mut diagnostics = Vec::new();
    for unit in &module.units {
        let Some(parent_id) = unit.parent_id.as_deref() else {
            continue;
        };
        let Some(parent) = by_id.get(parent_id) else {
            continue;
        };
        if parent.kind == UnitKind::Root {
            continue;
        }
        if unit.level > parent.level + 1 {
            let span = unit.heading_span.unwrap_or(unit.span);
            diagnostics.push(
                Diagnostic::new("MQD-STRUCT-002", span).with_message(format!(
                    "标题 `{}` 从父级 H{} 跳到 H{}",
                    unit.path.join("/"),
                    parent.level,
                    unit.level
                )),
            );
        }
    }
    diagnostics
}

/// Imports whose resolved module is never named by a call target or a link.
fn unused_import_rules(module: &AnalysisModule) -> Vec<Diagnostic> {
    if module.imports.is_empty() {
        return Vec::new();
    }
    let mut diagnostics = Vec::new();
    for import in &module.imports {
        let Some(resolved) = import.resolved.as_deref() else {
            continue;
        };
        let prefix = format!("{resolved}::");
        let used_by_call = module.calls.iter().any(|call| {
            call.target
                .as_deref()
                .is_some_and(|target| target.starts_with(&prefix))
        });
        let used_by_link = module
            .references
            .iter()
            .any(|reference| reference.target_module.as_deref() == Some(resolved));
        if !used_by_call && !used_by_link {
            diagnostics.push(
                Diagnostic::new("MQD-REL-002", import.span).with_message(format!(
                    "import `{}`（{}）未在 calls 或 references 中使用",
                    import.alias, import.target
                )),
            );
        }
    }
    diagnostics
}

/// Entry modules should link to the modules they import for navigation.
///
/// Only `index.mq.md` entries are checked: other documents may import purely
/// for calls. This is an informational navigation gap, not a call-relation
/// error.
fn entry_navigation_rules(module: &AnalysisModule) -> Vec<Diagnostic> {
    if !module.relative_path.ends_with("index.mq.md") {
        return Vec::new();
    }
    let linked: std::collections::BTreeSet<&str> = module
        .references
        .iter()
        .filter_map(|reference| reference.target_module.as_deref())
        .collect();
    let mut diagnostics = Vec::new();
    for import in &module.imports {
        let Some(resolved) = import.resolved.as_deref() else {
            continue;
        };
        if !linked.contains(resolved) {
            diagnostics.push(
                Diagnostic::new("MQD-NAV-001", import.span).with_message(format!(
                    "入口 import `{}`（{}）没有导航链接",
                    import.alias, import.target
                )),
            );
        }
    }
    diagnostics
}

/// A Markdown link to a loaded module that the document never imports.
///
/// A link is a static reference; it never loads, imports or executes the
/// target (marqdo#55 §9.1). Readers and AI agents can mistake a resolved link
/// for an available executable entry, so the rule states the relation
/// explicitly. Fragment-only links are not covered: they address a unit inside
/// the same module.
fn link_not_import_rules(module: &AnalysisModule) -> Vec<Diagnostic> {
    if module.references.is_empty() {
        return Vec::new();
    }
    let imported = module
        .imports
        .iter()
        .filter_map(|import| import.resolved.clone())
        .collect::<Vec<_>>();
    let mut diagnostics = Vec::new();
    for reference in &module.references {
        let Some(target) = reference.target_module.as_deref() else {
            continue;
        };
        if target == module.id || reference.state != ReferenceState::Resolved {
            continue;
        }
        if imported.iter().any(|import| import == target) {
            continue;
        }
        diagnostics.push(
            Diagnostic::new("MQD-REL-001", reference.span).with_message(format!(
                "链接目标 `{}` 未被 import；链接只是静态引用，不会加载或执行目标模块",
                reference.url
            )),
        );
    }
    diagnostics
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ExecutionProjection, MarkdownTree};
    use serde_json::json;

    pub(super) fn analysis_with_units(namespaces: &[(&str, &[&str])]) -> serde_json::Value {
        // One namespace per entry with the given child heading names. Every
        // unit gets a valid span so the projection passes the strict
        // Analysis-3 validator; the rules read identity/name/path only.
        let source = "# @knowledge 甲\n\n## @exec main\n\n`return 1`\n";
        let digest = {
            use sha2::Digest;
            let mut hasher = sha2::Sha256::new();
            hasher.update(source.as_bytes());
            format!("{:x}", hasher.finalize())
        };
        let module_id = "root:default::index.mq.md";
        let root_id = format!("{module_id}#");
        let mut units = vec![json!({
            "id": root_id,
            "path": [],
            "parent_id": null,
            "kind": "root",
            "name": "",
            "level": 0,
            "mode": "knowledge",
            "mode_origin": "default",
            "mode_source_unit_id": root_id,
            "heading_span": null,
            "span": {"start": 0, "end": source.len()},
            "function": null
        })];
        for (namespace, children) in namespaces {
            let namespace_id = format!("{module_id}#{namespace}");
            units.push(json!({
                "id": namespace_id,
                "path": [namespace],
                "parent_id": root_id,
                "kind": "namespace",
                "name": namespace,
                "level": 1,
                "mode": "knowledge",
                "mode_origin": "explicit",
                "mode_source_unit_id": namespace_id,
                "heading_span": {"start": 0, "end": 0},
                "span": {"start": 0, "end": source.len()},
                "function": null
            }));
            for child in *children {
                let id = format!("{module_id}#{namespace}/{child}");
                units.push(json!({
                    "id": id,
                    "path": [namespace, child],
                    "parent_id": namespace_id,
                    "kind": "knowledge",
                    "name": child,
                    "level": 2,
                    "mode": "knowledge",
                    "mode_origin": "inherited",
                    "mode_source_unit_id": namespace_id,
                    "heading_span": {"start": 0, "end": 0},
                    "span": {"start": 0, "end": source.len()},
                    "function": null
                }));
            }
        }
        json!({
            "schema": "marqdo.analysis",
            "schema_version": 3,
            "producer": {"name": "marqdo", "version": "3.0.0-rc.6", "markdown_profile": "marqdo.md.v1"},
            "project": {
                "root_id": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
                "identity_kind": "workspace_snapshot",
                "entry_module_id": module_id,
                "lock_digest": "",
                "manifest_digest": "",
                "stdlib": null,
                "extensions": []
            },
            "modules": [{
                "id": module_id,
                "package_instance_id": "root:default",
                "relative_path": "index.mq.md",
                "source_digest": digest,
                "source": source,
                "document": {"kind": "document", "span": {"start": 0, "end": source.len()}, "children": []},
                "units": units,
                "anchors": [],
                "functions": [],
                "imports": [],
                "references": [],
                "calls": [],
                "resources": []
            }],
            "diagnostics": []
        })
    }

    fn document_with(raw: serde_json::Value) -> SourceDocument {
        let projection = ExecutionProjection::from_json(raw).unwrap();
        let module = projection.entry_module().unwrap().clone();
        let source = module
            .source_snapshot(std::path::PathBuf::from("index.mq.md"))
            .unwrap();
        // Structure rules only need the Analysis units; no Markdown alignment.
        SourceDocument {
            markdown: MarkdownTree::empty(&source),
            source,
            module: Some(module),
        }
    }

    #[test]
    fn duplicate_heading_names_are_reported_once_per_unit() {
        let document = document_with(analysis_with_units(&[("甲", &["说明"]), ("乙", &["说明"])]));
        // The projection is valid at the language level (different parents are
        // allowed), so the rule reports both headings.
        let diagnostics = check_document_structure(&document);
        assert_eq!(
            diagnostics
                .iter()
                .filter(|d| d.id == "MQD-STRUCT-001")
                .count(),
            2
        );
    }

    #[test]
    fn unique_heading_names_produce_no_structure_diagnostic() {
        let document = document_with(analysis_with_units(&[("甲", &["说明", "背景"])]));
        assert!(check_document_structure(&document).is_empty());
    }

    #[test]
    fn project_entry_outside_index_is_reported_for_multi_module_projects() {
        let mut raw = analysis_with_units(&[("甲", &["说明"])]);
        raw["project"]["entry_module_id"] = json!("root:default::other.mq.md");
        raw["project"]["identity_kind"] = json!("manifest");
        raw["project"]["root_id"] = json!("root:default@0.1.0");
        raw["modules"][0]["id"] = json!("root:default::other.mq.md");
        raw["modules"][0]["relative_path"] = json!("other.mq.md");
        let projection = ExecutionProjection::from_json(raw.clone()).unwrap();
        let project = ProjectInput {
            entry: std::path::PathBuf::from("other.mq.md"),
            documents: Vec::new(),
            analysis: Some(projection),
            analysis_status: crate::input::AnalysisStatus::Complete,
            artifact_digest: None,
            core_output: String::new(),
            core_diagnostics: Vec::new(),
            notices: Vec::new(),
        };
        let diagnostics = check_project(&project);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].id, "MQD-ENTRY-001");
    }

    #[test]
    fn single_file_standalone_document_is_not_a_project_entry_violation() {
        let projection =
            ExecutionProjection::from_json(analysis_with_units(&[("甲", &["说明"])])).unwrap();
        let project = ProjectInput {
            entry: std::path::PathBuf::from("index.mq.md"),
            documents: Vec::new(),
            analysis: Some(projection),
            analysis_status: crate::input::AnalysisStatus::Complete,
            artifact_digest: None,
            core_output: String::new(),
            core_diagnostics: Vec::new(),
            notices: Vec::new(),
        };
        assert!(check_project(&project).is_empty());
    }
}

#[cfg(test)]
mod additional_tests {
    use super::*;
    use crate::model::ExecutionProjection;

    fn document_with(raw: serde_json::Value) -> SourceDocument {
        let projection = ExecutionProjection::from_json(raw).unwrap();
        let module = projection.entry_module().unwrap().clone();
        let source = module
            .source_snapshot(std::path::PathBuf::from("index.mq.md"))
            .unwrap();
        SourceDocument {
            markdown: crate::model::MarkdownTree::empty(&source),
            source,
            module: Some(module),
        }
    }

    #[test]
    fn heading_level_jumps_below_a_real_parent_are_reported() {
        let mut raw = super::tests::analysis_with_units(&[("甲", &["说明"])]);
        let module_id = raw["modules"][0]["id"].as_str().unwrap().to_string();
        let parent_id = format!("{module_id}#甲/说明");
        let namespace_id = format!("{module_id}#甲");
        let source_len = raw["modules"][0]["source"].as_str().unwrap().len();
        raw["modules"][0]["units"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": format!("{parent_id}/子"),
                "path": ["甲", "说明", "子"],
                "parent_id": parent_id,
                "kind": "section",
                "name": "子",
                "level": 4,
                "mode": "knowledge",
                "mode_origin": "inherited",
                "mode_source_unit_id": namespace_id,
                "heading_span": {"start": 0, "end": 0},
                "span": {"start": 0, "end": source_len},
                "function": null
            }));
        let diagnostics = check_document_structure(&document_with(raw));
        let jump: Vec<_> = diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.id == "MQD-STRUCT-002")
            .collect();
        assert_eq!(jump.len(), 1, "{diagnostics:?}");
    }

    #[test]
    fn unused_imports_are_reported() {
        let mut raw = super::tests::analysis_with_units(&[("甲", &["说明"])]);
        let module_id = raw["modules"][0]["id"].as_str().unwrap().to_string();
        let imported = format!("{module_id}::dep.mq.md");
        raw["modules"][0]["imports"] = serde_json::json!([{
            "alias": "dep",
            "target": "./dep.mq.md",
            "span": {"start": 0, "end": 0},
            "resolved": imported,
        }]);
        let diagnostics = check_document_structure(&document_with(raw));
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.id == "MQD-REL-002"),
            "{diagnostics:?}"
        );
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::*;
    use crate::model::{AnalysisImport, AnalysisReference, ExecutionProjection, ReferenceState};

    fn entry_module() -> AnalysisModule {
        let raw = super::tests::analysis_with_units(&[("甲", &["说明"])]);
        let projection = ExecutionProjection::from_json(raw).unwrap();
        projection.entry_module().unwrap().clone()
    }

    fn import(alias: &str, target: &str, resolved: &str) -> AnalysisImport {
        AnalysisImport {
            alias: alias.to_string(),
            target: target.to_string(),
            span: Span::new(0, 0),
            resolved: Some(resolved.to_string()),
        }
    }

    fn link(target_module: &str) -> AnalysisReference {
        AnalysisReference {
            source: "root:default::index.mq.md".to_string(),
            source_unit: "root:default::index.mq.md#".to_string(),
            url: "./dep.mq.md".to_string(),
            span: Span::new(0, 0),
            state: ReferenceState::Resolved,
            target_kind: Some(crate::model::ReferenceTargetKind::Module),
            target_module: Some(target_module.to_string()),
            target_unit: None,
            candidate_package_instance_id: None,
            candidate_path: None,
            fragment: None,
            candidates: Vec::new(),
        }
    }

    #[test]
    fn entry_imports_without_navigation_links_are_reported() {
        let mut module = entry_module();
        module.imports = vec![import("dep", "./dep.mq.md", "root:default::dep.mq.md")];
        module.references = Vec::new();
        let diagnostics = entry_navigation_rules(&module);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].id, "MQD-NAV-001");
    }

    #[test]
    fn entry_imports_linked_from_the_body_are_not_reported() {
        let mut module = entry_module();
        module.imports = vec![import("dep", "./dep.mq.md", "root:default::dep.mq.md")];
        module.references = vec![link("root:default::dep.mq.md")];
        assert!(entry_navigation_rules(&module).is_empty());
    }

    #[test]
    fn non_entry_modules_are_not_checked() {
        let mut module = entry_module();
        module.relative_path = "docs/guide.mq.md".to_string();
        module.imports = vec![import("dep", "./dep.mq.md", "root:default::dep.mq.md")];
        module.references = Vec::new();
        assert!(entry_navigation_rules(&module).is_empty());
    }
}
