mod analysis;
mod extensions;
mod markdown;
mod source;
mod span;

pub use analysis::{
    semantic_nodes, AnalysisAnchor, AnalysisCall, AnalysisDiagnostic, AnalysisFunction,
    AnalysisImport, AnalysisModule, AnalysisParam, AnalysisProject, AnalysisReference,
    AnalysisResource, AnalysisSignature, AnalysisUnit, CallReason, CallState, CallTargetKind,
    CallTargetOwner, ExecutionProjection, ExtensionIdentity, HeadingMode, IdentityKind, ModeOrigin,
    Producer, ReferenceState, ReferenceTargetKind, ResourceKind, SignatureKind, StdlibIdentity,
    UnitKind,
};
pub use extensions::{validate_extensions, ExtensionValue, Extensions};
pub use markdown::{
    Carrier, CarrierKind, HeadingSegment, MarkdownNode, MarkdownTree, NodeId, ProseFragment,
};
pub use source::SourceSnapshot;
pub use span::{LineColumn, Span};

pub use analysis::node_span;
pub(crate) use analysis::{body, effect_sites, span_value, statements, Statement, StatementKind};
