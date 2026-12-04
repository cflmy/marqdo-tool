pub mod alignment;
pub mod cli;
pub mod config;
pub mod diagnostics;
pub mod engine;
pub mod error;
pub mod input;
pub mod metrics;
pub mod model;
pub mod rules;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub mod fix;
