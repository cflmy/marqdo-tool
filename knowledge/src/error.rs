//! Unified error type and process exit semantics.
//!
//! Exit codes are part of the public contract:
//! * `0` success (an empty search result is still success);
//! * `1` input knowledge/validation failure (invalid source, definite broken
//!   link, negative check result);
//! * `2` usage, protocol, database absence/old schema, I/O and hard resource
//!   budget failures.
//!
//! Errors never carry source text, secrets or machine absolute paths in their
//! public message.

use crate::diagnostic::{code, DiagnosticSet};
use std::fmt;

pub const EXIT_OK: i32 = 0;
pub const EXIT_INPUT: i32 = 1;
pub const EXIT_USAGE: i32 = 2;

/// A fatal knowledge error with a stable code and an exit class.
#[derive(Debug)]
pub struct KnowledgeError {
    pub code: &'static str,
    pub message: String,
    pub hints: Vec<String>,
    /// Diagnostics collected before a compilation failed.
    pub diagnostics: Option<DiagnosticSet>,
    /// `1` for invalid knowledge/input, `2` for usage/protocol/environment.
    pub exit_code: i32,
}

impl KnowledgeError {
    pub fn usage(message: impl Into<String>) -> Self {
        Self {
            code: code::USAGE,
            message: message.into(),
            hints: Vec::new(),
            diagnostics: None,
            exit_code: EXIT_USAGE,
        }
    }

    pub fn input(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hints: Vec::new(),
            diagnostics: None,
            exit_code: EXIT_INPUT,
        }
    }

    pub fn environment(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hints: Vec::new(),
            diagnostics: None,
            exit_code: EXIT_USAGE,
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            code: code::INTERNAL,
            message: message.into(),
            hints: Vec::new(),
            diagnostics: None,
            exit_code: EXIT_USAGE,
        }
    }

    pub fn not_implemented(what: &str) -> Self {
        Self {
            code: code::NOT_IMPLEMENTED,
            message: format!("{what} is not implemented in this build"),
            hints: vec!["see docs/STATUS.md for the current capability matrix".to_string()],
            diagnostics: None,
            exit_code: EXIT_USAGE,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hints.push(hint.into());
        self
    }

    pub fn with_exit_code(mut self, exit_code: i32) -> Self {
        self.exit_code = exit_code;
        self
    }
}

impl fmt::Display for KnowledgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)?;
        for hint in &self.hints {
            write!(f, "\n  hint: {hint}")?;
        }
        Ok(())
    }
}

impl std::error::Error for KnowledgeError {}

impl From<std::io::Error> for KnowledgeError {
    fn from(error: std::io::Error) -> Self {
        KnowledgeError::environment(code::IO, error.to_string())
    }
}
