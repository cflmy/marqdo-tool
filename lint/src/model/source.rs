use std::{
    fs,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use crate::error::{io, LintError, Result};

use super::{LineColumn, Span};

#[derive(Debug, Clone)]
pub struct SourceSnapshot {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub digest: String,
    line_starts: Vec<usize>,
}

impl SourceSnapshot {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let bytes = fs::read(path).map_err(|error| io(path, error))?;
        Self::new(path.to_path_buf(), bytes)
    }

    pub fn new(path: PathBuf, bytes: Vec<u8>) -> Result<Self> {
        std::str::from_utf8(&bytes).map_err(|source| LintError::Utf8 {
            path: path.clone(),
            source,
        })?;
        let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
        let mut line_starts = vec![0];
        for (index, byte) in bytes.iter().enumerate() {
            if *byte == b'\n' {
                line_starts.push(index + 1);
            }
        }
        Ok(Self {
            path,
            bytes,
            digest,
            line_starts,
        })
    }

    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.bytes).expect("SourceSnapshot 构造时已验证 UTF-8")
    }

    pub fn digest_hex(&self) -> &str {
        self.digest.trim_start_matches("sha256:")
    }

    pub fn slice(&self, span: Span) -> Result<&str> {
        span.validate(self.bytes.len())?;
        self.text().get(span.start..span.end).ok_or_else(|| {
            LintError::Protocol(format!(
                "span [{}, {}) 不在 UTF-8 字符边界",
                span.start, span.end
            ))
        })
    }

    pub fn line_column(&self, offset: usize) -> Result<LineColumn> {
        if offset > self.bytes.len() || !self.text().is_char_boundary(offset) {
            return Err(LintError::Protocol(format!("无效源码偏移 {offset}")));
        }
        let line_index = match self.line_starts.binary_search(&offset) {
            Ok(index) => index,
            Err(index) => index - 1,
        };
        let start = self.line_starts[line_index];
        let content_start = if line_index == 0 && self.bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
            3
        } else {
            start
        };
        let column = self.text()[content_start..offset.max(content_start)]
            .chars()
            .count()
            + 1;
        Ok(LineColumn {
            line: line_index + 1,
            column,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_and_columns_use_original_utf8_bytes() {
        let source = SourceSnapshot::new(
            PathBuf::from("unicode.mq.md"),
            "\u{feff}甲😀\n乙".as_bytes().to_vec(),
        )
        .unwrap();
        assert!(source.digest.starts_with("sha256:"));
        assert_eq!(
            source.line_column(3).unwrap(),
            LineColumn { line: 1, column: 1 }
        );
        assert_eq!(
            source.line_column(6).unwrap(),
            LineColumn { line: 1, column: 2 }
        );
        assert_eq!(
            source.line_column(11).unwrap(),
            LineColumn { line: 2, column: 1 }
        );
    }

    #[test]
    fn rejects_invalid_span_and_invalid_utf8() {
        let source = SourceSnapshot::new(PathBuf::from("x"), b"abc".to_vec()).unwrap();
        assert!(source.slice(Span::new(2, 4)).is_err());
        assert!(SourceSnapshot::new(PathBuf::from("x"), vec![0xff]).is_err());
    }
}
