//! Current CLI Tool product identity.
//!
//! A CLI Tool declares the public protocol capabilities it consumes in
//! `tool.json` (`requires.protocols`). The installed registration injects only
//! `MARQDO_BIN`; there is no tool API revision environment variable, no
//! negotiation and no protocol version member. The product SemVer range is a
//! product support gate for the language/runtime features View relies on,
//! never a protocol selector.

use crate::error::{ViewError, ViewResult};
use semver::Version;

/// Product range this View build consumes. The versionless public protocol
/// contract starts at CLI `3.1.1-beta.2` (ADR-0077); older products emit the
/// retired versioned artifacts and are rejected by the current reader.
pub const PRODUCT_RANGE: &str = ">=3.1.1-beta.2,<4.0.0";

/// Lowest compatible product version (inclusive).
pub const MIN_PRODUCT: &str = "3.1.1-beta.2";

/// Environment variable injected by the CLI Tool registration.
pub const ENV_MARQDO_BIN: &str = "MARQDO_BIN";

#[derive(Debug, Clone)]
pub struct CoreVersion {
    pub version: Version,
    /// Exact `marqdo --version` first line, kept for evidence output.
    pub raw: String,
}

/// Parse the output of `marqdo --version` (`marqdo 3.1.1-beta.2`).
pub fn parse_version_output(output: &str) -> ViewResult<CoreVersion> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .ok_or_else(|| ViewError::ProtocolIncompatible {
            detail: "core printed no version text".to_string(),
        })?;
    let token = line
        .split_whitespace()
        .last()
        .ok_or_else(|| ViewError::ProtocolIncompatible {
            detail: format!("cannot parse core version from {line:?}"),
        })?;
    let version = Version::parse(token).map_err(|err| ViewError::ProtocolIncompatible {
        detail: format!("core version {token:?} is not SemVer: {err}"),
    })?;
    Ok(CoreVersion {
        version,
        raw: line.to_string(),
    })
}

/// True when `version` is inside the supported product range.
pub fn product_is_compatible(version: &Version) -> bool {
    let min = Version::parse(MIN_PRODUCT).expect("MIN_PRODUCT is valid SemVer");
    version.major == 3 && version >= &min
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_official_version_line() {
        let version = parse_version_output("marqdo 3.1.1-beta.2\n").unwrap();
        assert_eq!(version.version.to_string(), "3.1.1-beta.2");
        assert!(product_is_compatible(&version.version));
    }

    #[test]
    fn rejects_retired_and_future_product_lines() {
        for accepted in ["3.1.1-beta.2", "3.1.1", "3.2.0-beta.1", "3.1.1-beta.10"] {
            assert!(
                product_is_compatible(&Version::parse(accepted).unwrap()),
                "{accepted} must be accepted"
            );
        }
        for rejected in ["2.9.1", "3.1.0-beta.1", "3.1.1-beta.1", "4.0.0"] {
            assert!(
                !product_is_compatible(&Version::parse(rejected).unwrap()),
                "{rejected} must be rejected"
            );
        }
    }
}
