//! Bounded, versionless capability extensions on the Analysis boundary.
//!
//! The current `marqdo.analysis` contract allows an optional `extensions`
//! object on the Analysis root and on every diagnostic. The wrapper, identity
//! grammar, budgets and criticality rules are normative in the CLI
//! `spec/protocol-evolution.md`. Lint consumes no named capability today, so
//! every capability is "unknown" here: a non-critical one is skipped after the
//! wrapper and budget checks, and a critical one rejects the artifact instead
//! of being silently dropped.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// One capability record: `{critical, data}` with no other members.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionValue {
    pub critical: bool,
    pub data: Value,
}

pub type Extensions = BTreeMap<String, ExtensionValue>;

const MAX_EXTENSIONS: usize = 64;
const MAX_IDENTITY_BYTES: usize = 128;
const MAX_SEGMENT_BYTES: usize = 64;
const MAX_DATA_DEPTH: usize = 32;
const MAX_DATA_BYTES: usize = 256 * 1024;
const MAX_MAP_BYTES: usize = 1024 * 1024;
const MAX_JSON_DEPTH: usize = 256;

/// Validate one `extensions` map at a named mount point.
pub fn validate_extensions(mount: &str, extensions: &Extensions) -> Result<(), String> {
    if extensions.len() > MAX_EXTENSIONS {
        return Err(format!(
            "{mount}.extensions 含 {} 项，超过预算 {MAX_EXTENSIONS}；拒绝该 Analysis",
            extensions.len()
        ));
    }
    for (identity, value) in extensions {
        validate_identity(mount, identity)?;
        if value.critical {
            return Err(format!(
                "{mount}.extensions 含未识别的关键能力 {identity}（critical=true）；\
                 当前 marqdo-lint 无法保证其语义，拒绝该 Analysis。移除该能力或改用当前 CLI 支持的非关键能力"
            ));
        }
        let depth = json_depth(&value.data);
        if depth > MAX_DATA_DEPTH {
            return Err(format!(
                "{mount}.extensions[{identity}].data 嵌套深度 {depth} 超过预算 {MAX_DATA_DEPTH}；拒绝该 Analysis"
            ));
        }
        let encoded = serde_json::to_vec(&value.data)
            .map_err(|error| format!("{mount}.extensions[{identity}].data 无法编码：{error}"))?;
        if encoded.len() > MAX_DATA_BYTES {
            return Err(format!(
                "{mount}.extensions[{identity}].data 为 {} 字节，超过预算 {MAX_DATA_BYTES}；拒绝该 Analysis",
                encoded.len()
            ));
        }
    }
    let encoded = serde_json::to_vec(extensions)
        .map_err(|error| format!("{mount}.extensions 无法编码：{error}"))?;
    if encoded.len() > MAX_MAP_BYTES {
        return Err(format!(
            "{mount}.extensions 为 {} 字节，超过预算 {MAX_MAP_BYTES}；拒绝该 Analysis",
            encoded.len()
        ));
    }
    Ok(())
}

fn validate_identity(mount: &str, identity: &str) -> Result<(), String> {
    if identity.len() > MAX_IDENTITY_BYTES {
        return Err(format!(
            "{mount}.extensions 能力身份超过 {MAX_IDENTITY_BYTES} 字节：{identity:?}；拒绝该 Analysis"
        ));
    }
    let segments: Vec<&str> = identity.split('.').collect();
    if segments.len() < 2 {
        return Err(format!(
            "{mount}.extensions 能力身份至少需要两段：{identity:?}；拒绝该 Analysis"
        ));
    }
    for segment in segments {
        if segment.is_empty() || segment.len() > MAX_SEGMENT_BYTES {
            return Err(format!(
                "{mount}.extensions 能力身份段长非法：{identity:?}；拒绝该 Analysis"
            ));
        }
        let mut chars = segment.bytes();
        let first = chars.next().expect("non-empty segment");
        if !first.is_ascii_lowercase()
            || chars.any(|byte| {
                !(byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || byte == b'_'
                    || byte == b'-')
            })
        {
            return Err(format!(
                "{mount}.extensions 能力身份段 {segment:?} 不符合 ^[a-z][a-z0-9_-]*$；拒绝该 Analysis"
            ));
        }
    }
    Ok(())
}

fn json_depth(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(json_depth).max().unwrap_or(0),
        Value::Object(map) => 1 + map.values().map(json_depth).max().unwrap_or(0),
        _ => 1,
    }
}

/// Reject duplicate object keys anywhere in the raw JSON document.
///
/// The wrapper maps are keyed by capability identity; a repeated identity must
/// be rejected, never "last value wins". Checking the raw bytes also protects
/// the closed core records and diagnostic extensions before `serde_json`
/// collapses duplicate keys. Decoded keys are compared, so `"a"` and
/// `"\u0061"` are the same key.
pub fn reject_duplicate_keys(bytes: &[u8]) -> Result<(), String> {
    let mut scanner = Scanner {
        bytes,
        index: 0,
        path: Vec::new(),
    };
    scanner.skip_whitespace();
    scanner
        .value(0)
        .map_err(|error| format!("Analysis JSON 拒绝：{error}；{}", hint()))?;
    scanner.skip_whitespace();
    if scanner.index != bytes.len() {
        return Err(format!(
            "Analysis JSON 在顶层值之后仍有额外内容；{}",
            hint()
        ));
    }
    Ok(())
}

fn hint() -> &'static str {
    "请用当前 marqdo CLI 重新生成 Analysis；当前合同只接受唯一键"
}

struct Scanner<'a> {
    bytes: &'a [u8],
    index: usize,
    path: Vec<String>,
}

impl Scanner<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.index).copied()
    }

    fn bump(&mut self) -> Result<u8, String> {
        let byte = self.peek().ok_or_else(|| "JSON 意外结束".to_string())?;
        self.index += 1;
        Ok(byte)
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.index += 1;
        }
    }

    fn expect(&mut self, expected: u8) -> Result<(), String> {
        self.skip_whitespace();
        if self.peek() != Some(expected) {
            return Err(format!(
                "JSON 在 {} 处期望 {:?}，实际为 {:?}",
                self.location(),
                expected as char,
                self.peek().map(char::from)
            ));
        }
        self.index += 1;
        Ok(())
    }

    fn location(&self) -> String {
        if self.path.is_empty() {
            "$".to_string()
        } else {
            format!("$.{}", self.path.join("."))
        }
    }

    fn value(&mut self, depth: usize) -> Result<(), String> {
        if depth > MAX_JSON_DEPTH {
            return Err(format!(
                "JSON 嵌套超过 {MAX_JSON_DEPTH} 层（{}）",
                self.location()
            ));
        }
        self.skip_whitespace();
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(|_| ()),
            Some(b't') => self.literal(b"true"),
            Some(b'f') => self.literal(b"false"),
            Some(b'n') => self.literal(b"null"),
            Some(b'-' | b'0'..=b'9') => self.number(),
            other => Err(format!(
                "JSON 在 {} 处出现非法值起始 {:?}",
                self.location(),
                other.map(char::from)
            )),
        }
    }

    fn object(&mut self, depth: usize) -> Result<(), String> {
        self.index += 1;
        let mut keys = std::collections::HashSet::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.index += 1;
            return Ok(());
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(format!("JSON 对象 {} 的键必须是字符串", self.location()));
            }
            let key = self.string()?;
            if !keys.insert(key.clone()) {
                return Err(format!("JSON 对象 {} 重复键 {key:?}", self.location()));
            }
            self.path.push(key);
            self.expect(b':')?;
            self.value(depth + 1)?;
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.index += 1;
                    self.path.pop();
                }
                Some(b'}') => {
                    self.index += 1;
                    self.path.pop();
                    return Ok(());
                }
                other => {
                    return Err(format!(
                        "JSON 对象 {} 期望 ',' 或 '}}'，实际为 {:?}",
                        self.location(),
                        other.map(char::from)
                    ))
                }
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<(), String> {
        self.index += 1;
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.index += 1;
            return Ok(());
        }
        let mut item = 0usize;
        loop {
            self.path.push(item.to_string());
            self.value(depth + 1)?;
            self.path.pop();
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.index += 1;
                    item += 1;
                }
                Some(b']') => {
                    self.index += 1;
                    return Ok(());
                }
                other => {
                    return Err(format!(
                        "JSON 数组 {} 期望 ',' 或 ']'，实际为 {:?}",
                        self.location(),
                        other.map(char::from)
                    ))
                }
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        let start = self.index;
        if self.bump()? != b'"' {
            return Err("JSON 字符串必须以 '\"' 开始".to_string());
        }
        loop {
            match self.bump()? {
                b'"' => break,
                b'\\' => {
                    self.bump()?;
                }
                byte if byte < 0x20 => {
                    return Err(format!(
                        "JSON 字符串在 {} 处含未转义控制字符",
                        self.location()
                    ))
                }
                _ => {}
            }
        }
        serde_json::from_slice::<String>(&self.bytes[start..self.index])
            .map_err(|error| format!("JSON 字符串在 {} 处无效：{error}", self.location()))
    }

    fn literal(&mut self, literal: &[u8]) -> Result<(), String> {
        if self.bytes[self.index..].starts_with(literal) {
            self.index += literal.len();
            Ok(())
        } else {
            Err(format!("JSON 在 {} 处出现非法字面量", self.location()))
        }
    }

    fn number(&mut self) -> Result<(), String> {
        let start = self.index;
        if self.peek() == Some(b'-') {
            self.index += 1;
        }
        while matches!(
            self.peek(),
            Some(b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
        ) {
            self.index += 1;
        }
        if start == self.index {
            return Err(format!("JSON 在 {} 处缺少数字", self.location()));
        }
        // The duplicate-key scanner does not re-implement number validation;
        // serde_json performs the authoritative parse immediately after.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn duplicate_keys_at_any_depth_are_rejected() {
        let bytes = br#"{"a":{"b":1,"b":2}}"#;
        let error = reject_duplicate_keys(bytes).unwrap_err();
        assert!(error.contains("重复键"), "{error}");
        assert!(error.contains("\"b\""), "{error}");
    }

    #[test]
    fn escaped_duplicate_keys_are_rejected() {
        // The scanner decodes both keys to "a" and must reject.
        let bytes = br#"{"a":1,"\u0061":2}"#;
        assert!(reject_duplicate_keys(bytes).is_err());
        // Distinct keys stay valid.
        assert!(reject_duplicate_keys(br#"{"a":1,"b":2}"#).is_ok());
    }

    #[test]
    fn identity_grammar_and_criticality_fail_closed() {
        let mut map = Extensions::new();
        map.insert(
            "com.example.metrics".into(),
            ExtensionValue {
                critical: false,
                data: json!({"n": 1}),
            },
        );
        assert!(validate_extensions("analysis", &map).is_ok());

        let mut critical = Extensions::new();
        critical.insert(
            "com.example.metrics".into(),
            ExtensionValue {
                critical: true,
                data: json!({}),
            },
        );
        let error = validate_extensions("analysis", &critical).unwrap_err();
        assert!(error.contains("com.example.metrics"), "{error}");
        assert!(error.contains("关键能力"), "{error}");

        let mut invalid = Extensions::new();
        invalid.insert(
            "Bad.Identity".into(),
            ExtensionValue {
                critical: false,
                data: json!({}),
            },
        );
        assert!(validate_extensions("analysis", &invalid).is_err());
    }
}
