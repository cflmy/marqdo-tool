//! Normalised document AST projection.
//!
//! One shape is used for both input profiles: the core CLI's public
//! `modules[].document` (Marqdo) and this tool's own projection of plain
//! CommonMark/GFM. The shape is closed: unknown node kinds, unknown attributes
//! and missing required attributes are rejected instead of being silently
//! dropped. Spans are half-open UTF-8 byte offsets into the document's exact
//! source.

use crate::model::Span;
use serde::{Deserialize, Serialize};

/// Node kinds from the public Markdown profile. `other` preserves unmodelled
/// parser nodes inertly with their `tag`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AstKind {
    Document,
    FrontMatter,
    BlockQuote,
    List,
    Item,
    Heading,
    Paragraph,
    Text,
    Strong,
    Emph,
    Strikethrough,
    Code,
    CodeBlock,
    Math,
    MathBlock,
    Link,
    Image,
    Table,
    TableRow,
    TableCell,
    ThematicBreak,
    SoftBreak,
    LineBreak,
    HtmlBlock,
    HtmlInline,
    Other,
}

impl AstKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AstKind::Document => "document",
            AstKind::FrontMatter => "front_matter",
            AstKind::BlockQuote => "block_quote",
            AstKind::List => "list",
            AstKind::Item => "item",
            AstKind::Heading => "heading",
            AstKind::Paragraph => "paragraph",
            AstKind::Text => "text",
            AstKind::Strong => "strong",
            AstKind::Emph => "emph",
            AstKind::Strikethrough => "strikethrough",
            AstKind::Code => "code",
            AstKind::CodeBlock => "code_block",
            AstKind::Math => "math",
            AstKind::MathBlock => "math_block",
            AstKind::Link => "link",
            AstKind::Image => "image",
            AstKind::Table => "table",
            AstKind::TableRow => "table_row",
            AstKind::TableCell => "table_cell",
            AstKind::ThematicBreak => "thematic_break",
            AstKind::SoftBreak => "soft_break",
            AstKind::LineBreak => "line_break",
            AstKind::HtmlBlock => "html_block",
            AstKind::HtmlInline => "html_inline",
            AstKind::Other => "other",
        }
    }

    pub fn is_block(self) -> bool {
        matches!(
            self,
            AstKind::BlockQuote
                | AstKind::List
                | AstKind::Item
                | AstKind::Heading
                | AstKind::Paragraph
                | AstKind::CodeBlock
                | AstKind::MathBlock
                | AstKind::Table
                | AstKind::TableRow
                | AstKind::TableCell
                | AstKind::ThematicBreak
                | AstKind::HtmlBlock
                | AstKind::FrontMatter
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    None,
    Left,
    Center,
    Right,
}

impl Alignment {
    pub fn as_str(self) -> &'static str {
        match self {
            Alignment::None => "none",
            Alignment::Left => "left",
            Alignment::Center => "center",
            Alignment::Right => "right",
        }
    }
}

/// One normalised AST node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AstNode {
    pub kind: AstKind,
    pub span: Span,
    pub children: Vec<AstNode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub literal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setext: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordered: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tight: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticks: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fenced: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignments: Option<Vec<Alignment>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<bool>,
}

impl AstNode {
    pub fn new(kind: AstKind, span: Span) -> Self {
        Self {
            kind,
            span,
            children: Vec::new(),
            literal: None,
            tag: None,
            level: None,
            setext: None,
            ordered: None,
            start: None,
            tight: None,
            task: None,
            ticks: None,
            fenced: None,
            info: None,
            display: None,
            url: None,
            title: None,
            alignments: None,
            header: None,
        }
    }

    pub fn with_literal(mut self, literal: impl Into<String>) -> Self {
        self.literal = Some(literal.into());
        self
    }

    pub fn with_children(mut self, children: Vec<AstNode>) -> Self {
        self.children = children;
        self
    }

    /// Concatenate inert inline literals (text, inline code, math, links text)
    /// in document order. Never includes URLs or generated text.
    pub fn inline_text(&self, out: &mut String) {
        match self.kind {
            AstKind::Text | AstKind::Code | AstKind::Math | AstKind::HtmlInline => {
                if let Some(literal) = &self.literal {
                    out.push_str(literal);
                }
            }
            AstKind::SoftBreak | AstKind::LineBreak => out.push('\n'),
            _ => {}
        }
        for child in &self.children {
            child.inline_text(out);
        }
    }

    /// Normalised heading name: NFC, collapsed Unicode whitespace, trimmed.
    pub fn normalized_name(&self) -> String {
        let mut text = String::new();
        self.inline_text(&mut text);
        normalize_heading_name(&text)
    }

    /// Validate structural invariants that JSON Schema cannot express: span
    /// bounds, UTF-8 boundaries, depth and the attributes required per kind.
    pub fn validate(&self, source: &[u8], max_depth: usize) -> Result<(), String> {
        self.validate_inner(source, 0, max_depth)
    }

    fn validate_inner(&self, source: &[u8], depth: usize, max_depth: usize) -> Result<(), String> {
        if depth > max_depth {
            return Err(format!(
                "document AST depth exceeds the {max_depth} level budget"
            ));
        }
        if self.span.start > self.span.end || self.span.end > source.len() as u64 {
            return Err(format!(
                "{} span {} is outside the {}-byte source",
                self.kind.as_str(),
                self.span,
                source.len()
            ));
        }
        if !self.span.on_utf8_boundaries(source) {
            return Err(format!(
                "{} span {} does not lie on UTF-8 boundaries",
                self.kind.as_str(),
                self.span
            ));
        }
        self.validate_attributes()?;
        for child in &self.children {
            child.validate_inner(source, depth + 1, max_depth)?;
        }
        Ok(())
    }

    fn validate_attributes(&self) -> Result<(), String> {
        let kind = self.kind.as_str();
        let require = |present: bool, name: &str| {
            if present {
                Ok(())
            } else {
                Err(format!(
                    "{kind} node is missing required attribute `{name}`"
                ))
            }
        };
        match self.kind {
            AstKind::FrontMatter
            | AstKind::Text
            | AstKind::MathBlock
            | AstKind::HtmlBlock
            | AstKind::HtmlInline => require(self.literal.is_some(), "literal"),
            AstKind::Code => {
                require(self.literal.is_some(), "literal")?;
                require(self.ticks.is_some(), "ticks")
            }
            AstKind::CodeBlock => {
                require(self.fenced.is_some(), "fenced")?;
                require(self.literal.is_some(), "literal")?;
                if self.fenced == Some(true) {
                    require(self.info.is_some(), "info")
                } else {
                    Ok(())
                }
            }
            AstKind::Math => {
                require(self.display.is_some(), "display")?;
                require(self.literal.is_some(), "literal")
            }
            AstKind::Heading => {
                match self.level {
                    Some(1..=6) => {}
                    _ => return Err(format!("{kind} node has invalid level {:?}", self.level)),
                }
                require(self.setext.is_some(), "setext")
            }
            AstKind::Link | AstKind::Image => {
                require(self.url.is_some(), "url")?;
                require(self.title.is_some(), "title")
            }
            AstKind::List => {
                require(self.ordered.is_some(), "ordered")?;
                require(self.tight.is_some(), "tight")?;
                if self.ordered == Some(true) && self.start.is_none() {
                    return Err(format!("{kind} node is missing required attribute `start`"));
                }
                Ok(())
            }
            AstKind::Table => require(self.alignments.is_some(), "alignments"),
            AstKind::TableRow => require(self.header.is_some(), "header"),
            AstKind::Other => require(self.tag.is_some(), "tag"),
            _ => Ok(()),
        }
    }

    /// Depth-first walk with the node's depth.
    pub fn walk<'a>(&'a self, depth: usize, visit: &mut dyn FnMut(&'a AstNode, usize)) {
        visit(self, depth);
        for child in &self.children {
            child.walk(depth + 1, visit);
        }
    }

    /// Find every link/image node in document order:
    /// (url, span, title, is_image).
    pub fn links(&self) -> Vec<(&str, Span, Option<&str>, bool)> {
        let mut out = Vec::new();
        self.collect_links(&mut out);
        out
    }

    fn collect_links<'a>(&'a self, out: &mut Vec<(&'a str, Span, Option<&'a str>, bool)>) {
        if matches!(self.kind, AstKind::Link | AstKind::Image) {
            if let Some(url) = &self.url {
                out.push((
                    url.as_str(),
                    self.span,
                    self.title.as_deref(),
                    self.kind == AstKind::Image,
                ));
            }
        }
        for child in &self.children {
            child.collect_links(out);
        }
    }
}

/// NFC, collapse all Unicode whitespace runs to one space, trim.
pub fn normalize_heading_name(text: &str) -> String {
    let nfc: String = {
        use unicode_normalization::UnicodeNormalization;
        text.nfc().collect()
    };
    let mut out = String::with_capacity(nfc.len());
    let mut pending_space = false;
    for ch in nfc.chars() {
        if ch.is_whitespace() {
            pending_space = true;
            continue;
        }
        if pending_space && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Span;

    fn text(value: &str, span: Span) -> AstNode {
        AstNode::new(AstKind::Text, span).with_literal(value)
    }

    #[test]
    fn heading_normalisation_is_nfc_and_collapses_whitespace() {
        assert_eq!(
            normalize_heading_name("  牛顿\t 第二\n定律 "),
            "牛顿 第二 定律"
        );
        let decomposed = "Cafe\u{0301}";
        assert_eq!(normalize_heading_name(decomposed), "Café");
    }

    #[test]
    fn inline_text_never_uses_urls_or_generated_text() {
        let mut link = AstNode::new(AstKind::Link, Span::new(0, 10));
        link.url = Some("https://example.com".into());
        link.title = Some("title".into());
        link.children = vec![text("链接", Span::new(1, 4))];
        let mut out = String::new();
        link.inline_text(&mut out);
        assert_eq!(out, "链接");
    }

    #[test]
    fn ast_validation_requires_profile_attributes() {
        let source = b"# heading\n";
        let mut heading = AstNode::new(AstKind::Heading, Span::new(0, 9));
        assert!(heading.validate(source, 256).is_err());
        heading.level = Some(1);
        heading.setext = Some(false);
        assert!(heading.validate(source, 256).is_ok());

        let bad_span = AstNode::new(AstKind::Paragraph, Span::new(0, 100));
        assert!(bad_span.validate(source, 256).is_err());
    }

    #[test]
    fn depth_budget_is_enforced() {
        let mut node = AstNode::new(AstKind::Document, Span::new(0, 1));
        let mut current = &mut node;
        for _ in 0..8 {
            let child = AstNode::new(AstKind::Paragraph, Span::new(0, 1));
            current.children.push(child);
            current = current.children.last_mut().unwrap();
        }
        assert!(node.validate(b"x", 4).is_err());
        assert!(node.validate(b"x", 8).is_ok());
    }

    #[test]
    fn unknown_node_kinds_are_rejected_by_deserialization() {
        let json = r#"{"kind":"magic","span":{"start":0,"end":0},"children":[]}"#;
        assert!(serde_json::from_str::<AstNode>(json).is_err());
        let json =
            r#"{"kind":"text","span":{"start":0,"end":1},"children":[],"literal":"a","extra":1}"#;
        assert!(serde_json::from_str::<AstNode>(json).is_err());
    }
}
