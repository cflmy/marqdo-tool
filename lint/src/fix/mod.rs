//! Stage whitespace edits in a separate checkout layout before touching source files.

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use serde_json::Value;
use similar::TextDiff;
use tempfile::{tempdir, NamedTempFile};

use crate::{
    alignment::align_function,
    diagnostics::Diagnostic,
    error::{io, LintError, Result},
    input::{project_root, AnalysisStatus, MarqdoRunner, ProjectInput},
    model::Span,
};

type Candidates = BTreeMap<PathBuf, String>;

pub struct FixOutcome {
    pub changed: bool,
    pub diagnostic: Option<Diagnostic>,
}

pub fn fix_project(
    project: &ProjectInput,
    runner: &MarqdoRunner,
    dry_run: bool,
    output: &mut impl Write,
) -> Result<FixOutcome> {
    let candidates = project
        .documents
        .iter()
        .filter_map(|document| {
            let original = document.source.text();
            let candidate = whitespace_candidate(original);
            (candidate != original).then(|| (document.source.path.clone(), candidate))
        })
        .collect::<Candidates>();
    apply_candidates(project, runner, &candidates, dry_run, output)
}

fn apply_candidates(
    project: &ProjectInput,
    runner: &MarqdoRunner,
    candidates: &Candidates,
    dry_run: bool,
    output: &mut impl Write,
) -> Result<FixOutcome> {
    if candidates.is_empty() {
        return Ok(FixOutcome {
            changed: false,
            diagnostic: None,
        });
    }

    if let Err(error) = verify(project, runner, candidates) {
        return Ok(FixOutcome {
            changed: false,
            diagnostic: Some(
                Diagnostic::new("MQD-SAFETY-001", Span::new(0, 0))
                    .with_message(format!("自动修复已拒绝：{error}")),
            ),
        });
    }

    // Prepare every replacement before publishing any of them.
    let mut pending = Vec::new();
    for document in &project.documents {
        let path = &document.source.path;
        let Some(candidate) = candidates.get(path) else {
            continue;
        };
        let diff = TextDiff::from_lines(document.source.text(), candidate);
        writeln!(
            output,
            "{}",
            diff.unified_diff().header(
                &format!("{} (原文)", path.display()),
                &format!("{} (候选)", path.display()),
            )
        )
        .map_err(|error| io("diff 输出", error))?;
        if !dry_run {
            pending.push((path, prepare_replacement(path, candidate)?));
        }
    }
    ensure_sources_unchanged(project)?;
    for (path, file) in pending {
        file.persist(path).map_err(|error| io(path, error.error))?;
    }
    Ok(FixOutcome {
        changed: !dry_run,
        diagnostic: None,
    })
}

fn whitespace_candidate(original: &str) -> String {
    let mut candidate = String::with_capacity(original.len() + 1);
    for line in original.split_inclusive('\n') {
        let (content, ending) = if let Some(content) = line.strip_suffix("\r\n") {
            (content, "\r\n")
        } else if let Some(content) = line.strip_suffix('\n') {
            (content, "\n")
        } else {
            (line, "")
        };
        if !content.bytes().all(|byte| matches!(byte, b' ' | b'\t')) {
            candidate.push_str(content);
        }
        candidate.push_str(ending);
    }
    if !candidate.is_empty() && !candidate.ends_with('\n') {
        let ending = if original
            .lines()
            .next()
            .is_some_and(|line| original[line.len()..].starts_with("\r\n"))
        {
            "\r\n"
        } else {
            "\n"
        };
        candidate.push_str(ending);
    }
    candidate
}

fn verify(project: &ProjectInput, runner: &MarqdoRunner, candidates: &Candidates) -> Result<()> {
    require_complete(project)?;
    ensure_sources_unchanged(project)?;
    let root = project_root(&project.entry);
    let staged = tempdir().map_err(|error| io("修复验证目录", error))?;
    copy_project_metadata(&root, staged.path())?;

    for document in &project.documents {
        let path = &document.source.path;
        let shadow = staged.path().join(relative_to(path, &root)?);
        let parent = shadow.parent().expect("staging file has a parent");
        fs::create_dir_all(parent).map_err(|error| io(parent, error))?;
        let bytes = candidates
            .get(path)
            .map_or(document.source.bytes.as_slice(), |candidate| {
                candidate.as_bytes()
            });
        fs::write(&shadow, bytes).map_err(|error| io(&shadow, error))?;
    }

    let entry = staged.path().join(relative_to(&project.entry, &root)?);
    let checked = ProjectInput::load(entry, runner, false)?;
    require_complete(&checked)?;
    let original = project
        .analysis
        .as_ref()
        .expect("checked by require_complete");
    let revised = checked
        .analysis
        .as_ref()
        .expect("checked by require_complete");
    let changed_modules: Vec<_> = project
        .documents
        .iter()
        .filter(|document| candidates.contains_key(&document.source.path))
        .filter_map(|document| document.module.as_ref().map(|module| module.id.as_str()))
        .collect();
    if analysis_fingerprint(&original.raw, &changed_modules)
        != analysis_fingerprint(&revised.raw, &changed_modules)
    {
        return Err(refusal("Analysis 中的函数、绑定、资源或执行语义发生变化"));
    }

    for document in &project.documents {
        let path = &document.source.path;
        let Some(candidate_module) = document.module.as_ref() else {
            return Err(refusal("候选文档缺少 Analysis 模块"));
        };
        if !candidates.contains_key(path) {
            continue;
        }
        let revised_document = checked
            .documents
            .iter()
            .find(|candidate| {
                candidate
                    .module
                    .as_ref()
                    .is_some_and(|module| module.id == candidate_module.id)
            })
            .ok_or_else(|| refusal("候选文档缺少 Analysis 模块"))?;
        let mut before_ast = candidate_module.document.clone();
        let mut after_ast = revised_document
            .module
            .as_ref()
            .expect("checked by require_complete")
            .document
            .clone();
        strip_spans(&mut before_ast);
        strip_spans(&mut after_ast);
        if before_ast != after_ast || payloads(document) != payloads(revised_document) {
            return Err(refusal("Markdown 结构、文字或执行载荷发生变化"));
        }
    }
    ensure_sources_unchanged(project)
}

fn copy_project_metadata(root: &Path, destination: &Path) -> Result<()> {
    for name in ["marqdo.yaml", "marqdo.lock"] {
        let file = root.join(name);
        match fs::read(&file) {
            Ok(bytes) => {
                fs::write(destination.join(name), bytes).map_err(|error| io(&file, error))?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(io(&file, error)),
        }
    }
    Ok(())
}

fn require_complete(project: &ProjectInput) -> Result<()> {
    if project.analysis_status != AnalysisStatus::Complete || project.analysis.is_none() {
        return Err(refusal("无法取得完整的 Analysis revision 3"));
    }
    for document in &project.documents {
        let Some(module) = &document.module else {
            return Err(refusal("文档缺少 Analysis 模块"));
        };
        if module
            .functions
            .iter()
            .any(|function| !align_function(&document.markdown, function).complete)
        {
            return Err(refusal("公开 document/units 与 Analysis 无法完整对齐"));
        }
    }
    Ok(())
}

fn analysis_fingerprint(analysis: &Value, changed_modules: &[&str]) -> Value {
    let mut normalized = analysis.clone();
    // A workspace snapshot root_id is itself a digest of the source digests.
    if let Some(project) = normalized["project"].as_object_mut() {
        if project.get("identity_kind").and_then(Value::as_str) == Some("workspace_snapshot") {
            project.remove("root_id");
        }
    }
    if let Some(modules) = normalized["modules"].as_array_mut() {
        for module in modules {
            if module["id"]
                .as_str()
                .is_some_and(|id| changed_modules.contains(&id))
            {
                let module = module.as_object_mut().expect("module id is a field");
                for field in ["source_digest", "source", "document", "units", "anchors"] {
                    module.remove(field);
                }
            }
        }
    }
    if let Some(diagnostics) = normalized["diagnostics"].as_array_mut() {
        for diagnostic in diagnostics.iter_mut().filter_map(Value::as_object_mut) {
            diagnostic.remove("line");
            diagnostic.remove("column");
        }
    }
    strip_spans(&mut normalized);
    normalized
}

fn strip_spans(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|key, field| {
                let position = matches!(
                    key.as_str(),
                    "span" | "heading_span" | "condition_span" | "key_span"
                );
                let span = field.as_object().is_some_and(|object| {
                    object.len() == 2
                        && object.get("start").and_then(Value::as_u64).is_some()
                        && object.get("end").and_then(Value::as_u64).is_some()
                });
                !(position && (span || field.is_null()))
            });
            fields.values_mut().for_each(strip_spans);
        }
        Value::Array(values) => values.iter_mut().for_each(strip_spans),
        _ => {}
    }
}

fn relative_to<'a>(path: &'a Path, root: &Path) -> Result<&'a Path> {
    path.strip_prefix(root)
        .map_err(|_| refusal("源码不在可重建的项目根目录中"))
}

fn ensure_sources_unchanged(project: &ProjectInput) -> Result<()> {
    for document in &project.documents {
        let path = &document.source.path;
        if fs::read(path).map_err(|error| io(path, error))? != document.source.bytes {
            return Err(refusal("验证期间源码已发生变化"));
        }
    }
    Ok(())
}

fn payloads(document: &crate::input::SourceDocument) -> Vec<(crate::model::CarrierKind, String)> {
    document
        .markdown
        .carriers
        .iter()
        .map(|carrier| (carrier.kind, carrier.payload.clone()))
        .collect()
}

fn prepare_replacement(path: &Path, candidate: &str) -> Result<NamedTempFile> {
    let mut file = NamedTempFile::new_in(path.parent().expect("canonical path has parent"))
        .map_err(|error| io(path, error))?;
    let metadata = fs::metadata(path).map_err(|error| io(path, error))?;
    file.write_all(candidate.as_bytes())
        .map_err(|error| io(path, error))?;
    file.as_file()
        .set_permissions(metadata.permissions())
        .map_err(|error| io(path, error))?;
    file.as_file().sync_all().map_err(|error| io(path, error))?;
    Ok(file)
}

fn refusal(message: &str) -> LintError {
    LintError::UnsafeFix(message.into())
}
