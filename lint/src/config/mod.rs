use std::{collections::BTreeMap, fs, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    diagnostics::Diagnostic,
    error::{io, LintError, Result},
    metrics::NarrativeConfig,
    model::Span,
    rules::{self, Severity},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Profile {
    #[default]
    Recommended,
    StrictDoc,
    Minimal,
    Migration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleLevel {
    Off,
    Info,
    Warning,
    Error,
}

impl RuleLevel {
    fn severity(self) -> Option<Severity> {
        match self {
            Self::Off => None,
            Self::Info => Some(Severity::Info),
            Self::Warning => Some(Severity::Warning),
            Self::Error => Some(Severity::Error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suppression {
    pub path: String,
    pub rule: String,
    pub reason: String,
    pub function: Option<String>,
    pub span: Option<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[serde(deny_unknown_fields)]
pub struct FixConfig {
    pub mode: String,
    pub require_semantic_equivalence: bool,
}

impl Default for FixConfig {
    fn default() -> Self {
        Self {
            mode: "safe-only".into(),
            require_semantic_equivalence: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[serde(deny_unknown_fields)]
pub struct LintConfig {
    pub schema_version: u32,
    pub profile: Profile,
    pub min_narrative_ratio: f64,
    pub short_function_max_statements: usize,
    pub rules: BTreeMap<String, RuleLevel>,
    #[serde(rename = "suppress", alias = "suppressions")]
    pub suppressions: Vec<Suppression>,
    pub fix: FixConfig,
}

impl Default for LintConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            profile: Profile::Recommended,
            min_narrative_ratio: 0.50,
            short_function_max_statements: 4,
            rules: BTreeMap::new(),
            suppressions: Vec::new(),
            fix: FixConfig::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct EffectiveConfig {
    pub profile: Profile,
    pub narrative: NarrativeConfig,
    pub levels: BTreeMap<String, RuleLevel>,
    pub suppressions: Vec<Suppression>,
    pub fix: FixConfig,
}

impl EffectiveConfig {
    pub fn apply(&self, path: &str, diagnostics: &mut Vec<Diagnostic>) {
        diagnostics.retain_mut(|diagnostic| {
            if diagnostic.id == "MQD-SAFETY-001" {
                return true;
            }
            if let Some(level) = self.levels.get(&diagnostic.id).copied() {
                let Some(severity) = level.severity() else {
                    return false;
                };
                diagnostic.severity = severity;
            }
            !self.is_suppressed(path, diagnostic)
        });
    }

    pub fn is_suppressed(&self, path: &str, diagnostic: &Diagnostic) -> bool {
        self.suppressions.iter().any(|suppression| {
            normalize_path(&suppression.path) == normalize_path(path)
                && suppression.rule == diagnostic.id
                && suppression
                    .function
                    .as_ref()
                    .is_none_or(|function| Some(function) == diagnostic.function.as_ref())
                && suppression.span.is_none_or(|span| span == diagnostic.span)
        })
    }
}

impl LintConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path).map_err(|error| io(path, error))?;
        let config: Self = toml::from_str(&text)
            .map_err(|error| LintError::Config(format!("{}：{error}", path.display())))?;
        config.validate()?;
        Ok(config)
    }

    pub fn discover(explicit: Option<&Path>) -> Result<Self> {
        if let Some(path) = explicit {
            return Self::load(path);
        }
        let path = Path::new("marqdo-lint.toml");
        if path.is_file() {
            Self::load(path)
        } else {
            Ok(Self::default())
        }
    }

    pub fn resolve(&self, profile_override: Option<Profile>) -> Result<EffectiveConfig> {
        self.validate()?;
        let profile = profile_override.unwrap_or(self.profile);
        let mut levels = BTreeMap::new();
        match profile {
            Profile::Recommended => {}
            Profile::StrictDoc => {
                for id in [
                    "MQD-DOC-002",
                    "MQD-DOC-004",
                    "MQD-BRANCH-004",
                    "MQD-LOOP-002",
                    "MQD-PROSE-002",
                    "MQD-PARAM-001",
                ] {
                    levels.insert(id.into(), RuleLevel::Warning);
                }
            }
            Profile::Minimal => {
                for id in [
                    "MQD-DOC-001",
                    "MQD-DOC-002",
                    "MQD-DOC-003",
                    "MQD-DOC-004",
                    "MQD-BRANCH-004",
                    "MQD-LOOP-002",
                    "MQD-PROSE-002",
                    "MQD-PARAM-001",
                    "MQD-STYLE-001",
                ] {
                    levels.insert(id.into(), RuleLevel::Off);
                }
            }
            Profile::Migration => {
                levels.insert("MQD-STYLE-001".into(), RuleLevel::Off);
                levels.insert("MQD-PROSE-001".into(), RuleLevel::Off);
                levels.insert("MQD-DOC-003".into(), RuleLevel::Info);
            }
        }
        for (id, level) in &self.rules {
            levels.insert(id.clone(), *level);
        }
        Ok(EffectiveConfig {
            profile,
            narrative: NarrativeConfig {
                threshold: self.min_narrative_ratio,
                short_function_threshold: self.short_function_max_statements,
            },
            levels,
            suppressions: self.suppressions.clone(),
            fix: self.fix.clone(),
        })
    }

    fn validate(&self) -> Result<()> {
        if self.schema_version != 1 {
            return Err(LintError::Config(format!(
                "只支持 schema_version=1，实际为 {}",
                self.schema_version
            )));
        }
        if !self.min_narrative_ratio.is_finite() || !(0.0..=1.0).contains(&self.min_narrative_ratio)
        {
            return Err(LintError::Config(
                "min_narrative_ratio 必须位于 0.0..=1.0".into(),
            ));
        }
        if self.short_function_max_statements == 0 {
            return Err(LintError::Config(
                "short_function_max_statements 必须大于零".into(),
            ));
        }
        for id in self.rules.keys() {
            if rules::find(id).is_none() {
                return Err(LintError::Config(format!("未知 Rule ID：{id}")));
            }
        }
        for suppression in &self.suppressions {
            if suppression.path.trim().is_empty() || suppression.reason.trim().is_empty() {
                return Err(LintError::Config(
                    "每条抑制必须具有非空 path 和 reason".into(),
                ));
            }
            if rules::find(&suppression.rule).is_none() {
                return Err(LintError::Config(format!(
                    "抑制使用未知 Rule ID：{}",
                    suppression.rule
                )));
            }
        }
        if self.fix.mode != "safe-only" || !self.fix.require_semantic_equivalence {
            return Err(LintError::Config(
                "修复仅支持 safe-only 且必须要求语义等价".into(),
            ));
        }
        Ok(())
    }
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_rule_ids_thresholds_and_suppression_reasons() {
        let mut config = LintConfig::default();
        config.rules.insert("UNKNOWN".into(), RuleLevel::Off);
        assert!(config.validate().is_err());
        let config = LintConfig {
            min_narrative_ratio: 2.0,
            ..LintConfig::default()
        };
        assert!(config.validate().is_err());
        let mut config = LintConfig::default();
        config.suppressions.push(Suppression {
            path: "index.mq.md".into(),
            rule: "MQD-DOC-001".into(),
            reason: " ".into(),
            function: None,
            span: None,
        });
        assert!(config.validate().is_err());
    }
}
