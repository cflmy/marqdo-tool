//! `marqdo-prove` library: compile selected Marqdo knowledge propositions to a
//! fixed Lean 4 + Mathlib backend, verify them through an independent replay
//! path, and publish content-addressed proof bundles.
//!
//! The public surface of this crate is intentionally small: [`prove::run`] is
//! the single workflow entry point used by the executable, plus the typed
//! result/report types. Every other module is an internal component with a
//! one-directional dependency order:
//!
//! ```text
//! analysis -> document -> linker -> formula/model -> lean -> certificate
//!                              \-------------------/
//!                                  prove orchestrates
//! ```
//!
//! No component may build a second Markdown parser, a second Lean kernel, or a
//! second proof-validation route. See `docs/DEVELOPMENT.md` for the normative
//! specification this code implements.

pub mod analysis;
pub mod certificate;
pub mod document;
pub mod extensions;
pub mod formula;
pub mod lean;
pub mod linker;
pub mod model;
pub mod prove;
pub mod skill;

use serde::{Deserialize, Serialize};

/// Tool identity recorded in proof bundles and reported by `--version`.
pub const TOOL_NAME: &str = "marqdo-prove";
/// Version of the proof bundle contract emitted by this build.
pub const PROOF_SCHEMA: &str = "marqdo.proof";
pub const PROOF_SCHEMA_VERSION: u64 = 1;
/// Stable public Analysis identity this build consumes (no protocol version).
pub const ANALYSIS_PROTOCOL: &str = "marqdo.analysis";
/// Named `marqdo.analysis` capabilities this build actually consumes.
pub const ANALYSIS_FEATURES: &[&str] = &[
    "marqdo.analysis.document_ast",
    "marqdo.analysis.function_signature",
];

/// Build-time source commit, embedded by the release build.
pub const BUILD_SOURCE_SHA: Option<&str> = option_env!("MARQDO_BUILD_SOURCE_SHA");
/// Pinned Lean toolchain identity (see `lean/` and `docs/RELEASE.md`).
pub const LEAN_TOOLCHAIN: &str = "leanprover/lean4:v4.36.0";
/// Pinned Mathlib revision (see `lean/` and `docs/RELEASE.md`).
pub const MATHLIB_REVISION: &str = "fc4f59e577feb1a4956671bc04ac18aaaf8cd842";

/// Offline machine-readable build/platform report (`--build-info`).
///
/// Schema `marqdo.build-info` version 1. It reads build-time identity and
/// process platform facts only: no document, no Lean invocation, no network,
/// no absolute host path and no credential.
pub fn build_info() -> serde_json::Value {
    serde_json::json!({
        "schema": "marqdo.build-info",
        "schema_version": 1,
        "product": TOOL_NAME,
        "version": env!("CARGO_PKG_VERSION"),
        "source_sha": BUILD_SOURCE_SHA,
        "platform": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "family": std::env::consts::FAMILY,
        },
        "protocols": {
            "marqdo.analysis": {
                "features": ANALYSIS_FEATURES,
            },
            "marqdo.proof": {
                "identity": PROOF_SCHEMA,
                "format_version": PROOF_SCHEMA_VERSION,
            },
        },
        "backend": {
            "kind": "lean4+mathlib",
            "lean_toolchain": LEAN_TOOLCHAIN,
            "mathlib_revision": MATHLIB_REVISION,
            "bundled": false,
            "discovery": "MARQDO_PROVE_LEAN_ROOT / MARQDO_PROVE_LEAN_BIN_DIR",
        },
        "skill_proof_library": {
            "bundled": true,
            "mathlib_required": false,
            "bundle_sha256": skill::driver::library_bundle_sha256(),
            "modules": skill::driver::LIBRARY_FILES
                .iter()
                .map(|(name, src)| serde_json::json!({
                    "name": name,
                    "sha256": sha256_hex(src.as_bytes()),
                }))
                .collect::<Vec<_>>(),
            "discovery": "--lean / MARQDO_PROOF_LEAN / PATH",
        },
    })
}

/// Hard limits. They are finite, documented and exercised by the negative
/// tests; the defaults mirror `docs/DEVELOPMENT.md` §13.1.
pub mod limits {
    pub const MAX_DOCUMENTS: usize = 128;
    pub const MAX_UNITS: usize = 512;
    pub const MAX_DEPTH: usize = 64;
    pub const MAX_SOURCE_BYTES: u64 = 16 * 1024 * 1024;
    pub const MAX_GOAL_BYTES: usize = 64 * 1024;
    pub const MAX_FORMULA_TOKENS: usize = 4096;
    pub const MAX_AST_DEPTH: usize = 128;
    pub const MAX_INT_DIGITS: usize = 4096;
    pub const MAX_VARS: usize = 16;
    pub const MAX_EXPONENT: u32 = 16;
    pub const MAX_LITERAL_DIGITS: usize = 4096;
    /// Wall clock budget for one Lean proof-search process.
    pub const PROOF_WALL_SECS: u64 = 30;
    /// Wall clock budget for one whole `check`/`replay` invocation.
    pub const TASK_WALL_SECS: u64 = 300;
    /// Wall clock budget for one upstream `marqdo check --emit` invocation.
    pub const CLI_TIMEOUT_SECS: u64 = 30;
    /// Maximum accepted proof payload size.
    pub const MAX_PROOF_BYTES: u64 = 128 * 1024 * 1024;
    /// Maximum size of one local `.mq.md` opened while extending the catalog.
    pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
}

/// A half-open UTF-8 byte range in a single document source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn is_valid_in(&self, source: &str) -> bool {
        self.start <= self.end
            && self.end <= source.len()
            && source.is_char_boundary(self.start)
            && source.is_char_boundary(self.end)
    }
}

impl std::fmt::Display for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

/// Stable diagnostic codes. The strings are part of the user contract.
pub mod codes {
    pub const DOCUMENT_GOAL_COUNT: &str = "document.goal_count";
    pub const DOCUMENT_DEPENDENCIES_SHAPE: &str = "document.dependencies_shape";
    pub const DOCUMENT_UNIT: &str = "document.unit";
    pub const FORMULA_FREE_VARIABLE: &str = "formula.free_variable";
    pub const FORMULA_UNSUPPORTED: &str = "formula.unsupported";
    pub const FORMULA_SYNTAX: &str = "formula.syntax";
    pub const LINK_MISSING: &str = "link.missing";
    pub const LINK_AMBIGUOUS: &str = "link.ambiguous";
    pub const LINK_CYCLE: &str = "link.cycle";
    pub const LINK_OUTSIDE_ROOT: &str = "link.outside_root";
    pub const LINK_INVALID: &str = "link.invalid";
    pub const LINK_CONTEXT_CONFLICT: &str = "link.context_conflict";
    pub const MODEL_UNSUPPORTED: &str = "model.unsupported";
    pub const MODEL_UNBOUND_ALIAS: &str = "model.unbound_alias";
    pub const PROOF_BUDGET: &str = "proof.budget";
    pub const PROOF_UNTRUSTED_AXIOM: &str = "proof.untrusted_axiom";
    pub const PROOF_TARGET_MISMATCH: &str = "proof.target_mismatch";
    pub const PROOF_REPLAY_FAILED: &str = "proof.replay_failed";
    pub const CERTIFICATE_STALE: &str = "certificate.stale";
    pub const CERTIFICATE_INVALID: &str = "certificate.invalid";
    pub const UPSTREAM_CONTRACT: &str = "upstream.contract";
    pub const BACKEND_UNAVAILABLE: &str = "backend.unavailable";
    pub const BACKEND_ISOLATION: &str = "backend.isolation";
    pub const REPORT_NO_TARGETS: &str = "report.no_targets";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

/// A user-facing diagnostic: stable code, owner span when known, and an action.
#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    pub span: Option<Span>,
    pub hint: Option<String>,
}

impl Diagnostic {
    pub fn error(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code,
            message: message.into(),
            span: None,
            hint: None,
        }
    }

    pub fn warning(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            code,
            message: message.into(),
            span: None,
            hint: None,
        }
    }

    pub fn at(mut self, span: Span) -> Self {
        self.span = Some(span);
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// Logical outcome of one requested target. `error` (engine failure) is a
/// process-level condition, not a target outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Verified,
    Refuted,
    Unknown,
    Unsupported,
    Invalid,
    Blocked,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Verified => "verified",
            Outcome::Refuted => "refuted",
            Outcome::Unknown => "unknown",
            Outcome::Unsupported => "unsupported",
            Outcome::Invalid => "invalid",
            Outcome::Blocked => "blocked",
        }
    }
}

/// Whether the stored evidence still binds the current sources/environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    Current,
    Stale,
    Unavailable,
}

impl Freshness {
    pub fn as_str(self) -> &'static str {
        match self {
            Freshness::Current => "current",
            Freshness::Stale => "stale",
            Freshness::Unavailable => "unavailable",
        }
    }
}

/// Scope of a verified result. `runtime` is deliberately absent: the program
/// bridge models a finite exact-integer subset, never a real runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Mathematical,
    ProgramModel,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Mathematical => "mathematical",
            Scope::ProgramModel => "program_model",
        }
    }
}

/// Maximum outcome status of a whole run, used for the process exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunStatus {
    /// Every requested target verified, or no target at all.
    Success,
    /// At least one requested target was not verified.
    Unverified,
    /// Engineering failure: CLI/Lean/isolation/IO/upstream contract.
    Failure,
}

impl RunStatus {
    pub fn exit_code(self) -> i32 {
        match self {
            RunStatus::Success => 0,
            RunStatus::Unverified => 1,
            RunStatus::Failure => 2,
        }
    }
}

/// Failure raised by a component before a per-target outcome exists.
#[derive(Clone, Debug)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
}

impl Failure {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Failure {}

pub type Result<T> = std::result::Result<T, Failure>;

/// Lowercase hex SHA-256 of raw bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    hex_lower(&digest)
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
}

#[cfg(test)]
mod build_info_tests {
    use super::*;

    #[test]
    fn build_info_is_one_current_offline_document() {
        let value = build_info();
        assert_eq!(value["schema"], "marqdo.build-info");
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["product"], TOOL_NAME);
        assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            value["protocols"]["marqdo.analysis"]["features"],
            serde_json::json!(ANALYSIS_FEATURES)
        );
        assert_eq!(
            value["protocols"]["marqdo.proof"]["format_version"],
            PROOF_SCHEMA_VERSION
        );
        assert_eq!(value["backend"]["bundled"], false);
        assert!(value["platform"]["os"].is_string());
        assert!(value["backend"]["lean_toolchain"].is_string());
        if let Some(sha) = value["source_sha"].as_str() {
            assert_eq!(sha.len(), 40);
            assert!(sha
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase()));
        } else {
            assert!(value["source_sha"].is_null());
        }
        let text = serde_json::to_string(&value).unwrap();
        for forbidden in ["/root/", "\\Users\\", "token", "api_key", "password"] {
            assert!(
                !text.contains(forbidden),
                "build-info leaked {forbidden}: {text}"
            );
        }
    }
}
