//! Validate the selected session result against a freshly loaded document.
//! The output is an owned reader projection, independent of the job.

use crate::{
    execution::{
        events::RunState,
        export_candidate::{counts_map, public_scalar_type, TerminalExportCandidate},
    },
    protocol::{
        observation_v1::{decode_snapshot, RunDisplayState, MAX_SNAPSHOT_BYTES},
        tool_v1,
    },
    reader::{
        assemble::DocumentService,
        media,
        model::PresentationModel,
        result_value::render_result_value,
        snapshot::{ExportResultOverlay, SnapshotContracts, SnapshotExecution, SnapshotSource},
        source::{sha256_hex, SafeRelativePath},
    },
    ViewError, ViewResult,
};
use serde::Deserialize;
use std::io::Read;
use std::path::Path;

pub const MAX_EXPORT_REQUEST: usize = 8 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportSelection {
    schema: String,
    schema_version: u32,
    pub run_id: String,
    document: String,
    analysis_digest: String,
    scope: Scope,
    include: Include,
    confirm_sensitive_output: bool,
    #[serde(default)]
    confirm_partial: bool,
    client_export_request_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Scope {
    Document,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Include {
    result_value: bool,
    stdout: bool,
    stderr: bool,
    observation_summary: bool,
    arguments: bool,
}

impl ExportSelection {
    pub fn parse(body: &[u8]) -> ViewResult<Self> {
        let invalid = || ViewError::ExportInvalid {
            detail: "invalid v1 static export request".into(),
        };
        let selection: Self = serde_json::from_slice(body).map_err(|_| invalid())?;
        let valid_token = |value: &str| {
            !value.is_empty()
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        };
        let path = SafeRelativePath::parse(&selection.document).map_err(|_| invalid())?;
        let digest = selection
            .analysis_digest
            .strip_prefix("sha256:")
            .ok_or_else(invalid)?;
        if selection.schema != "marqdo.view-static-export-request"
            || selection.schema_version != 1
            || !matches!(selection.scope, Scope::Document)
            || selection.document.len() > 1024
            || path.as_str() != selection.document
            || !selection.document.ends_with(".mq.md")
            || digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || !valid_token(&selection.run_id)
            || !valid_token(&selection.client_export_request_id)
        {
            return Err(invalid());
        }
        Ok(selection)
    }

    pub fn prepare(
        &self,
        service: &DocumentService,
        candidate: &TerminalExportCandidate,
    ) -> ViewResult<(PresentationModel, ExportResultOverlay)> {
        let changed = || ViewError::ExportSourceChanged {
            detail: "selected execution no longer matches the document".into(),
        };
        let invalid = || ViewError::ExportInvalid {
            detail: "missing confirmation for selected fields or partial result".into(),
        };
        if self.document != candidate.document || self.analysis_digest != candidate.analysis_digest
        {
            return Err(changed());
        }
        if (self.include.stdout
            || self.include.stderr
            || self.include.arguments
            || self.include.result_value
                && candidate.value.is_some()
                && !candidate.value_is_public_scalar)
            && !self.confirm_sensitive_output
        {
            return Err(invalid());
        }
        if (candidate.state != RunState::Succeeded
            || !candidate.output_complete
            || !candidate.result_complete
            || candidate.observation_truncated
            || candidate.observation_status == "truncated")
            && !self.confirm_partial
        {
            return Err(invalid());
        }
        let document = SafeRelativePath::parse(&self.document)?;
        let model = service.load(&document).map_err(|_| changed())?;
        let analysis = model.semantic.as_ref().ok_or_else(changed)?;
        if analysis.analysis_digest != candidate.analysis_digest
            || analysis.schema_version != candidate.analysis_version
            || analysis.project_root_id != candidate.project_root_id
            || analysis.module_id != candidate.module_id
            || analysis.lock_digest != candidate.lock_digest
            || sha256_hex(model.document.source.as_bytes()) != candidate.source_sha256
            || media::digests(&model.media) != candidate.media
            || !analysis
                .functions
                .iter()
                .any(|function| function.id == candidate.function_id)
        {
            return Err(changed());
        }
        let overlay = ExportResultOverlay {
            source: SnapshotSource {
                project_root_id: candidate.project_root_id.clone(),
                document: candidate.document.clone(),
                module_id: candidate.module_id.clone(),
                source_sha256: candidate.source_sha256.clone(),
                analysis_digest: candidate.analysis_digest.clone(),
                lock_digest: (!candidate.lock_digest.is_empty())
                    .then(|| candidate.lock_digest.clone()),
            },
            execution: SnapshotExecution {
                included: true,
                core_run_id: candidate.observation_run_id.clone(),
                target: candidate.function_id.clone(),
                core_version: candidate.core_version.clone(),
                status: candidate.state.data_value(),
                terminal_at: Some(candidate.terminal_at.clone()),
                observation_sha256: None,
                source_verified: true,
                observation_status: candidate.observation_status.clone(),
                capture_level: candidate.capture_level.clone(),
                result_complete: candidate.result_complete,
                output_complete: candidate.output_complete,
                observation_truncated: candidate.observation_truncated,
                parameters: if self.include.arguments {
                    "included"
                } else {
                    "omitted"
                },
                mode: candidate.mode.clone(),
                contracts: SnapshotContracts {
                    api_revision: tool_v1::API_REVISION,
                    analysis: candidate.analysis_version,
                    observation: tool_v1::OBSERVATION_REVISION,
                },
            },
            label: candidate.label.clone(),
            value: self
                .include
                .result_value
                .then(|| candidate.value_markup.clone())
                .flatten(),
            stdout: self.include.stdout.then(|| candidate.stdout.clone()),
            stderr: self.include.stderr.then(|| candidate.stderr.clone()),
            observation_counts: self
                .include
                .observation_summary
                .then(|| candidate.observation_counts.clone())
                .flatten(),
            arguments: self.include.arguments.then(|| candidate.arguments.clone()),
        };
        Ok((model, overlay))
    }
}

pub(crate) struct ObservationImport<'a> {
    pub path: &'a Path,
    pub run_id: &'a str,
    pub include_sensitive_result: bool,
}

impl ObservationImport<'_> {
    pub(crate) fn prepare(&self, model: &PresentationModel) -> ViewResult<ExportResultOverlay> {
        let invalid = |detail: &str| ViewError::ExportInvalid {
            detail: detail.into(),
        };
        let analysis = model
            .semantic
            .as_ref()
            .ok_or_else(|| ViewError::ExportSourceChanged {
                detail: "Observation export requires verified Analysis for the selected document"
                    .into(),
            })?;
        let metadata = std::fs::metadata(self.path)
            .map_err(|err| ViewError::io("read Observation snapshot metadata", err))?;
        if !metadata.is_file() || metadata.len() > MAX_SNAPSHOT_BYTES as u64 {
            return Err(invalid(
                "Observation snapshot must be a regular file of at most 16 MiB",
            ));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(self.path)
            .and_then(|file| {
                file.take(MAX_SNAPSHOT_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|err| ViewError::io("read Observation snapshot", err))?;
        let run = decode_snapshot(&bytes, analysis)?;
        if run.run_id != self.run_id {
            return Err(invalid(
                "Observation run.id does not match the selected --run-id",
            ));
        }
        if !run.source_verified || run.state != RunDisplayState::Succeeded || !run.output_complete {
            return Err(invalid(
                "Observation export requires a complete, successful, untruncated run",
            ));
        }
        let function = analysis
            .functions
            .iter()
            .find(|function| Some(function.id.as_str()) == run.root_function_id.as_deref())
            .ok_or_else(|| {
                invalid("Observation has no verifiable top-level function in this document")
            })?;
        if !run.matches_target(analysis, &function.id) {
            return Err(invalid(
                "Observation entry does not match its verified top-level function",
            ));
        }
        let mode = run
            .mode
            .ok_or_else(|| invalid("Observation has no execution mode"))?;
        let value = run
            .result_value
            .as_ref()
            .filter(|value| public_scalar_type(&value.ty) || self.include_sensitive_result)
            .map(|value| render_result_value(value, Some(analysis)));
        let result_complete = value.as_ref().is_none_or(|value| !value.clipped);
        Ok(ExportResultOverlay {
            source: SnapshotSource {
                project_root_id: analysis.project_root_id.clone(),
                document: analysis.relative_path.clone(),
                module_id: analysis.module_id.clone(),
                source_sha256: sha256_hex(model.document.source.as_bytes()),
                analysis_digest: analysis.analysis_digest.clone(),
                lock_digest: (!analysis.lock_digest.is_empty())
                    .then(|| analysis.lock_digest.clone()),
            },
            execution: SnapshotExecution {
                included: true,
                core_run_id: run.run_id.clone(),
                core_version: run.producer_version,
                target: function.id.clone(),
                status: RunState::Succeeded.data_value(),
                terminal_at: None,
                observation_sha256: Some(sha256_hex(&bytes)),
                source_verified: true,
                observation_status: "verified".into(),
                capture_level: run.capture_level.clone(),
                result_complete,
                output_complete: true,
                observation_truncated: false,
                parameters: "omitted",
                mode,
                contracts: SnapshotContracts {
                    api_revision: tool_v1::API_REVISION,
                    analysis: analysis.schema_version,
                    observation: tool_v1::OBSERVATION_REVISION,
                },
            },
            label: function.local_name.clone(),
            value,
            stdout: None,
            stderr: None,
            observation_counts: Some(counts_map(&run.counts)),
            arguments: None,
        })
    }
}
