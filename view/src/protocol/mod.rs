//! Public protocol adapters consumed by View.
//!
//! These modules are a **consumer** of the published CLI formats, never a
//! second publisher or implementation of them. Each public boundary has
//! exactly one current decoder and one domain projection:
//! Analysis (`marqdo.analysis`) and Observation (`marqdo.observation`), both
//! versionless with named capability extensions.
//! Retired formats are rejected, never decoded through a fallback.

pub mod analysis_v3;
pub mod extensions;
pub mod observation_v1;
pub mod tool_v1;
pub mod value_wire_v1;
