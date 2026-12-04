mod marqdo;
mod project;

pub use marqdo::{CheckDiagnostic, CheckOutcome, MarqdoRunner, SemVer};
pub(crate) use project::project_root;
pub use project::{AnalysisStatus, ProjectInput, SourceDocument};
