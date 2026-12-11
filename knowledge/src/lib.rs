//! `marqdo-knowledge` public library surface.
//!
//! The binary is a thin wrapper: [`run`] parses argv, dispatches the internal
//! layers and returns the process exit code. Library consumers (tests,
//! independent protocol consumers) use this crate's public modules; no module
//! exposes a second query or Analysis contract.

pub mod cli;
pub mod compiler;
pub mod diagnostic;
pub mod document;
pub mod embedding;
pub mod error;
pub mod graph;
pub mod model;
pub mod query;
pub mod storage;
pub mod text;

/// Run the command line. Returns the process exit code (0/1/2).
pub fn run() -> i32 {
    cli::run()
}
