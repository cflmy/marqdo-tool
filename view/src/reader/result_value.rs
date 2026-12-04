//! One bounded, inert return-value renderer for Live and offline snapshots.

use crate::protocol::{analysis_v3::SemanticProjection, observation_v1::RunValue};
use serde_json::Value;
use std::fmt::Write as _;

use super::{model::anchor_for_span, render::escape_text};

#[derive(Debug, Clone)]
pub struct ResultMarkup {
    html: String,
    pub(crate) clipped: bool,
}

impl ResultMarkup {
    pub(crate) fn as_html(&self) -> &str {
        &self.html
    }
}

pub(crate) fn render_result_value(
    value: &RunValue,
    analysis: Option<&SemanticProjection>,
) -> ResultMarkup {
    let mut markup = String::from("<div class=\"mq-result-value\"><div>返回值：");
    let mut budget = Budget {
        nodes: 256,
        bytes: 16 * 1024,
        clipped: false,
        analysis,
    };
    if let Some(wire) = &value.wire {
        budget.render(&mut markup, wire, 0);
    } else {
        markup.push_str("<span>不可传递</span>");
    }
    markup.push_str("</div><small class=\"mq-colophon\">类型 ");
    budget.text(&mut markup, &value.ty);
    markup.push_str("</small>");
    if budget.clipped {
        markup.push_str("<p class=\"mq-run-warning\">返回值达到展示上限，仅显示部分内容。</p>");
    }
    markup.push_str("</div>");
    ResultMarkup {
        html: markup,
        clipped: budget.clipped,
    }
}

struct Budget<'a> {
    nodes: usize,
    bytes: usize,
    clipped: bool,
    analysis: Option<&'a SemanticProjection>,
}

impl Budget<'_> {
    fn text(&mut self, html: &mut String, text: &str) {
        let mut end = text.len().min(self.bytes);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.bytes -= end;
        self.clipped |= end < text.len();
        // Keep every ordinary character inert. Spell out control characters
        // that cannot appear in a parsed XML fragment.
        let mut sanitized = String::with_capacity(end);
        for ch in text[..end].chars() {
            if (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
                || matches!(ch, '\u{fffe}' | '\u{ffff}')
            {
                sanitized.extend(ch.escape_unicode());
            } else {
                sanitized.push(ch);
            }
        }
        html.push_str(&escape_text(&sanitized));
    }

    fn render(&mut self, html: &mut String, value: &Value, depth: usize) {
        if self.nodes == 0 || self.bytes == 0 || depth >= 12 {
            self.clipped = true;
            html.push_str("<span>…</span>");
            return;
        }
        self.nodes -= 1;
        let string = |name: &str| value[name].as_str().unwrap_or_default();
        match value["type"].as_str() {
            Some("list") => {
                html.push_str("<details open=\"open\"><summary>列表</summary><ol>");
                if let Some(items) = value["items"].as_array() {
                    for item in items {
                        if self.nodes == 0 || self.bytes == 0 {
                            self.clipped = true;
                            break;
                        }
                        html.push_str("<li>");
                        self.render(html, item, depth + 1);
                        html.push_str("</li>");
                    }
                }
                html.push_str("</ol></details>");
            }
            Some("map") => {
                html.push_str("<details open=\"open\"><summary>映射</summary><dl>");
                if let Some(entries) = value["entries"].as_object() {
                    for (key, item) in entries {
                        if self.nodes == 0 || self.bytes == 0 {
                            self.clipped = true;
                            break;
                        }
                        html.push_str("<dt>");
                        self.text(html, key);
                        html.push_str("</dt><dd>");
                        self.render(html, item, depth + 1);
                        html.push_str("</dd>");
                    }
                }
                html.push_str("</dl></details>");
            }
            Some("table") => self.table(html, value, depth),
            Some("formula") => {
                let latex = string("latex");
                let block = value["display"].as_bool().unwrap_or_default();
                if let Some(math) =
                    super::math::render(latex, block).filter(|math| math.len() <= self.bytes)
                {
                    self.bytes -= math.len();
                    html.push_str(&math);
                }
                html.push_str("<details><summary>LaTeX</summary><pre>");
                self.text(html, latex);
                html.push_str("</pre></details>");
            }
            Some("code") => {
                html.push_str("<pre><code>");
                self.text(html, string("source"));
                html.push_str("</code></pre>");
            }
            Some("function_ref") => {
                let module = string("module");
                let name = string("name");
                let heading = self
                    .analysis
                    .filter(|analysis| analysis.module_id == module)
                    .and_then(|analysis| {
                        analysis
                            .functions
                            .iter()
                            .find(|function| analysis.canonical_function_name(function) == name)
                    })
                    .map(|function| function.heading_span);
                if let Some(heading) = heading {
                    let _ = write!(
                        html,
                        "<a href=\"#{}\">",
                        anchor_for_span(heading.start, heading.end)
                    );
                }
                html.push_str("<code>");
                self.text(html, module);
                html.push_str("::");
                self.text(html, name);
                html.push_str("</code>");
                if heading.is_some() {
                    html.push_str("</a>");
                }
            }
            Some("text") => {
                html.push_str("<span class=\"mq-result-text\">");
                self.text(html, string("value"));
                html.push_str("</span>");
            }
            kind => {
                let scalar = match kind {
                    Some("unit") => "无返回值".into(),
                    Some("none") => "None".into(),
                    Some("int") => string("decimal").into(),
                    Some("float") if value["special"].is_string() => string("special").into(),
                    Some("float" | "bool") => value["value"].to_string(),
                    _ => "不可传递".into(),
                };
                html.push_str("<code>");
                self.text(html, &scalar);
                html.push_str("</code>");
            }
        }
    }

    fn table(&mut self, html: &mut String, value: &Value, depth: usize) {
        let Some(header) = value["header"].as_array() else {
            return;
        };
        let Some(rows) = value["rows"].as_array() else {
            return;
        };
        let width = header.len().min(32);
        self.clipped |= width < header.len();
        html.push_str("<div class=\"mq-table-wrap\" tabindex=\"0\"><table><thead><tr>");
        for heading in &header[..width] {
            html.push_str("<th>");
            self.text(html, heading.as_str().unwrap_or_default());
            html.push_str("</th>");
        }
        html.push_str("</tr></thead><tbody>");
        for row in rows {
            if self.nodes <= width || self.bytes == 0 {
                self.clipped = true;
                break;
            }
            let Some(cells) = row.as_array() else {
                continue;
            };
            html.push_str("<tr>");
            self.nodes -= 1;
            for cell in cells.iter().take(width) {
                html.push_str("<td>");
                self.render(html, cell, depth + 1);
                html.push_str("</td>");
            }
            html.push_str("</tr>");
        }
        html.push_str("</tbody></table></div>");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn render(wire: Value) -> ResultMarkup {
        render_result_value(
            &RunValue {
                ty: wire["type"].as_str().unwrap().into(),
                display: String::new(),
                wire: Some(wire),
            },
            None,
        )
    }

    #[test]
    fn preserves_json_integer_precision_and_renders_inert_nested_values() {
        let result = render(json!({"type":"map", "entries": {
            "<script>": {"type":"list", "items":[
                {"type":"int", "decimal":"18014398509481986"},
                {"type":"float", "special":"infinity"},
                {"type":"text", "value":"<img src='https://example.invalid'>\0"},
                {"type":"formula", "latex":"r^2"},
                {"type":"code", "source":"<iframe src='file:///etc/passwd'>"}
            ]}
        }}));
        let html = result.as_html();
        for text in [
            "18014398509481986",
            "infinity",
            "&lt;script&gt;",
            "<math",
            "&lt;iframe",
            "\\u{0}",
        ] {
            assert!(html.contains(text), "{text}: {html}");
        }
        assert!(!html.contains("<script") && !html.contains("<img") && !html.contains("<iframe"));
        assert!(!result.clipped);
    }

    #[test]
    fn applies_one_display_budget_to_large_collections() {
        let result = render(
            json!({"type":"list", "items": vec![json!({"type":"text", "value":"长".repeat(100)}); 300]}),
        );
        assert!(result.clipped);
        assert!(result.as_html().contains("仅显示部分内容"));
        assert!(result.as_html().len() < 30 * 1024);
    }
}
