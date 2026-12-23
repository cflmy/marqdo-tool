//! Static theorem-table and assumption-table extraction & validation on the
//! public 3.x `marqdo.analysis` document AST.
//!
//! No raw Markdown parsing: tables are read directly from `ModuleData.document`
//! (`kind == "table"`, `table_row`, `table_cell`). Every rule from `v2.9.1`
//! `proof_check.rs` is preserved:
//! - `proof.claim_malformed`
//! - `proof.claim_ambiguous`
//! - `proof.claim_misplaced`
//! - `proof.claim_duplicate`
//! - `proof.claim_unknown_symbol`
//! - `proof.claim_unsupported`
//! - `proof.name_shadow`
//! - `proof.assumption_malformed`
//! - `proof.assumption_misplaced`

use std::collections::HashMap;

use crate::analysis::{Function, ModuleData, Node};
use crate::skill::ir::{AssumptionPlan, ClaimPlan};
use crate::{Diagnostic, Severity, Span};

/// Reserved names inside theorem scope (conclusion may reference both; premise
/// may reference only function parameters).
pub const RESERVED_CLAIM_NAMES: &[&str] = &["结果", "轨迹"];

/// Closed predicate vocabulary for theorem expressions.
pub const PREDICATES: &[(&str, usize)] = &[("包含", 2), ("长度", 1), ("下标", 2)];

/// Extracted theorem/assumption tables for one `@exec` function.
#[derive(Debug, Default, Clone)]
pub struct FunctionTables {
    pub claims: Vec<ClaimPlan>,
    pub assumptions: Vec<AssumptionPlan>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Extract and validate theorem/assumption tables for every function in `module`.
pub fn extract_module_tables(
    module: &ModuleData,
) -> (HashMap<String, FunctionTables>, Vec<Diagnostic>) {
    let mut by_fn: HashMap<String, FunctionTables> = HashMap::new();
    let mut module_diagnostics = Vec::new();

    // Predicate name shadowing is a module-level fact.
    for (pred, _) in PREDICATES {
        if let Some(fun) = module.functions.iter().find(|f| f.local_name == *pred) {
            module_diagnostics.push(proof_diag(
                fun.heading_span,
                "proof.name_shadow",
                format!(
                    "function `{}` shadows theorem predicate `{pred}` (closed set: 包含/长度/下标)",
                    fun.local_name
                ),
                format!(
                    "rename function `{}` to avoid ambiguity with `{pred}`",
                    fun.local_name
                ),
            ));
        }
    }

    for fun in &module.functions {
        let tables = extract_function_tables(module, fun);
        by_fn.insert(fun.id.clone(), tables);
    }
    (by_fn, module_diagnostics)
}

/// Quickly check whether a module contains any theorem tables inside `@exec` functions.
pub fn has_exec_theorem_tables(module: &ModuleData) -> bool {
    module.functions.iter().any(|fun| {
        let mut tables = Vec::new();
        collect_tables(&module.document, fun.span, &mut tables);
        tables.into_iter().any(|node| {
            let rows = table_rows(node);
            if rows.is_empty() {
                return false;
            }
            let headers: Vec<String> = rows[0].iter().map(|s| s.trim().to_string()).collect();
            headers.iter().any(|h| h == "定理" || h == "theorem")
                && headers.iter().any(|h| h == "结论" || h == "conclusion")
        })
    })
}

fn extract_function_tables(module: &ModuleData, fun: &Function) -> FunctionTables {
    let mut out = FunctionTables::default();
    let mut tables = Vec::new();
    collect_tables(&module.document, fun.span, &mut tables);

    // Prefix zone: any table ending at or before the first executable statement
    // (or any table when the function has no statements).
    let first_stmt_start = fun.body.first().map(|stmt| stmt.span().start);

    for table in tables {
        let rows = table_rows(table);
        if rows.is_empty() {
            continue;
        }
        let header: Vec<String> = rows[0].iter().map(|cell| cell.trim().to_string()).collect();
        let line = line_of(&module.source, table.span.start);
        let in_prefix = first_stmt_start.is_none_or(|start| table.span.end <= start);

        if is_assumption_header(&header) {
            if !in_prefix {
                out.diagnostics.push(proof_diag(
                    table.span,
                    "proof.assumption_misplaced",
                    format!(
                        "assumption table in `{}` appears after the first executable statement",
                        fun.local_name
                    ),
                    "move `| 假设 | 前置 | 后置 |` before the first executable statement",
                ));
                continue;
            }
            match parse_assumption_table(&header, &rows[1..], line) {
                Ok(items) => out.assumptions.extend(items),
                Err(message) => out.diagnostics.push(proof_diag(
                    table.span,
                    "proof.assumption_malformed",
                    message,
                    "use columns `| 假设 | 前置 | 后置 |`",
                )),
            }
            continue;
        }

        if looks_like_claim_header(&header) {
            if !in_prefix {
                out.diagnostics.push(proof_diag(
                    table.span,
                    "proof.claim_misplaced",
                    format!(
                        "theorem table in `{}` appears after the first executable statement",
                        fun.local_name
                    ),
                    "move the theorem table before the first executable statement",
                ));
                continue;
            }
            match parse_claim_table(&header, &rows[1..], line) {
                Ok(items) => out.claims.extend(items),
                Err((code, message)) => out.diagnostics.push(proof_diag(
                    table.span,
                    code,
                    message,
                    "use columns `| 定理 | 结论 | 前提 | 策略 |` (前提/策略 optional)",
                )),
            }
        }
    }

    // Check parameter shadowing of reserved claim names (only when claims exist).
    if !out.claims.is_empty() {
        for param in &fun.signature.params {
            if RESERVED_CLAIM_NAMES.contains(&param.name.as_str()) {
                out.diagnostics.push(proof_diag(
                    param.span,
                    "proof.name_shadow",
                    format!(
                        "parameter `{}` in `{}` shadows reserved theorem name (`结果`/`轨迹`)",
                        param.name, fun.local_name
                    ),
                    format!("rename parameter `{}`", param.name),
                ));
            }
        }
    }

    // Duplicate theorem IDs within one function.
    let mut seen_ids = Vec::new();
    for claim in &out.claims {
        if seen_ids.contains(&claim.id.as_str()) {
            out.diagnostics.push(proof_diag(
                fun.heading_span,
                "proof.claim_duplicate",
                format!(
                    "duplicate theorem id `{}` in `{}` (line {})",
                    claim.id, fun.local_name, claim.line
                ),
                "give each theorem in a function a unique name",
            ));
        } else {
            seen_ids.push(claim.id.as_str());
        }
    }

    // Validate claim expressions and symbols.
    let params: Vec<String> = fun
        .signature
        .params
        .iter()
        .map(|p| p.name.clone())
        .collect();
    for claim in &out.claims {
        if let Some(tactic) = &claim.tactic {
            if tactic != "auto" && tactic != "none" {
                out.diagnostics.push(proof_diag(
                    fun.heading_span,
                    "proof.claim_malformed",
                    format!(
                        "theorem `{}` uses unknown tactic `{tactic}` (expected `auto` or `none`)",
                        claim.id
                    ),
                    "use `auto` (default) or `none` (unverified scaffold)",
                ));
            }
        }
        if let Some(premise) = &claim.premise {
            check_claim_expr(
                fun.heading_span,
                premise,
                claim,
                &params,
                false,
                &mut out.diagnostics,
            );
        }
        check_claim_expr(
            fun.heading_span,
            &claim.conclusion,
            claim,
            &params,
            true,
            &mut out.diagnostics,
        );
    }

    out
}

fn collect_tables<'a>(node: &'a Node, owner_span: Span, out: &mut Vec<&'a Node>) {
    if node.kind == "table"
        && node.span.start >= owner_span.start
        && node.span.end <= owner_span.end
    {
        out.push(node);
        return;
    }
    for child in &node.children {
        if child.span.end >= owner_span.start && child.span.start <= owner_span.end {
            collect_tables(child, owner_span, out);
        }
    }
}

fn table_rows(table: &Node) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for child in &table.children {
        if child.kind == "table_row" {
            let cells = child
                .children
                .iter()
                .filter(|c| c.kind == "table_cell")
                .map(node_text)
                .collect();
            rows.push(cells);
        }
    }
    rows
}

fn node_text(node: &Node) -> String {
    let mut out = String::new();
    if let Some(lit) = &node.literal {
        if node.kind == "code" {
            out.push('`');
            out.push_str(lit);
            out.push('`');
        } else {
            out.push_str(lit);
        }
    }
    for child in &node.children {
        out.push_str(&node_text(child));
    }
    out
}

fn is_assumption_header(header: &[String]) -> bool {
    header.iter().any(|h| h == "假设" || h == "assumption")
}

fn looks_like_claim_header(header: &[String]) -> bool {
    header
        .iter()
        .any(|h| h == "定理" || h == "theorem" || h == "结论" || h == "conclusion")
}

fn parse_assumption_table(
    header: &[String],
    rows: &[Vec<String>],
    base_line: u32,
) -> Result<Vec<AssumptionPlan>, String> {
    let id_col = header
        .iter()
        .position(|h| h == "假设" || h == "assumption")
        .ok_or_else(|| "assumption table missing `假设` column".to_string())?;
    let req_col = header.iter().position(|h| h == "前置" || h == "requires");
    let ens_col = header.iter().position(|h| h == "后置" || h == "ensures");
    if req_col.is_none() && ens_col.is_none() {
        return Err("assumption table must include `前置` or `后置` column".to_string());
    }
    let mut out = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        if row.len() != header.len() {
            return Err(format!(
                "assumption table row {} has {} cells, expected {}",
                idx + 1,
                row.len(),
                header.len()
            ));
        }
        let id = row[id_col].trim().to_string();
        if id.is_empty() {
            return Err(format!("assumption table row {} has an empty id", idx + 1));
        }
        let requires = req_col
            .map(|c| row[c].trim().to_string())
            .filter(|s| !s.is_empty());
        let ensures = ens_col
            .map(|c| row[c].trim().to_string())
            .filter(|s| !s.is_empty());
        out.push(AssumptionPlan {
            id,
            requires,
            ensures,
            line: base_line + (idx as u32) + 2,
        });
    }
    Ok(out)
}

fn parse_claim_table(
    header: &[String],
    rows: &[Vec<String>],
    base_line: u32,
) -> Result<Vec<ClaimPlan>, (&'static str, String)> {
    let has_type = header.iter().any(|h| h == "类型" || h == "type");
    let has_conclusion = header.iter().any(|h| h == "结论" || h == "conclusion");
    if has_type && has_conclusion {
        return Err((
            "proof.claim_ambiguous",
            "table has both `类型` and `结论` columns; cannot tell whether it is a contract or theorem table".to_string(),
        ));
    }
    let id_col = header
        .iter()
        .position(|h| h == "定理" || h == "theorem")
        .ok_or_else(|| {
            (
                "proof.claim_malformed",
                "theorem table missing `定理` column".to_string(),
            )
        })?;
    let conclusion_col = header
        .iter()
        .position(|h| h == "结论" || h == "conclusion")
        .ok_or_else(|| {
            (
                "proof.claim_malformed",
                "theorem table missing `结论` column".to_string(),
            )
        })?;
    let premise_col = header.iter().position(|h| h == "前提" || h == "premise");
    let tactic_col = header.iter().position(|h| h == "策略" || h == "tactic");

    for (idx, col) in header.iter().enumerate() {
        if !matches!(
            col.as_str(),
            "定理" | "theorem" | "结论" | "conclusion" | "前提" | "premise" | "策略" | "tactic"
        ) {
            return Err((
                "proof.claim_malformed",
                format!(
                    "theorem table column {} has unknown header `{col}`",
                    idx + 1
                ),
            ));
        }
    }

    let mut out = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        if row.len() != header.len() {
            return Err((
                "proof.claim_malformed",
                format!(
                    "theorem table row {} has {} cells, expected {}",
                    idx + 1,
                    row.len(),
                    header.len()
                ),
            ));
        }
        let id = row[id_col].trim().to_string();
        let conclusion = row[conclusion_col].trim().to_string();
        if id.is_empty() || conclusion.is_empty() {
            return Err((
                "proof.claim_malformed",
                format!("theorem table row {} has empty `定理` or `结论`", idx + 1),
            ));
        }
        let premise = premise_col
            .map(|c| row[c].trim().to_string())
            .filter(|s| !s.is_empty());
        let tactic = tactic_col
            .map(|c| row[c].trim().to_string())
            .filter(|s| !s.is_empty());
        out.push(ClaimPlan {
            id,
            premise,
            conclusion,
            tactic,
            line: base_line + (idx as u32) + 2,
        });
    }
    Ok(out)
}

fn check_claim_expr(
    span: Span,
    text: &str,
    claim: &ClaimPlan,
    params: &[String],
    conclusion_scope: bool,
    out: &mut Vec<Diagnostic>,
) {
    let tokens = match tokenize_claim(text) {
        Ok(t) => t,
        Err(msg) => {
            out.push(proof_diag(
                span,
                "proof.claim_malformed",
                format!("theorem `{}` expression parse error: {msg}", claim.id),
                "use names, integers, strings, comparisons, boolean ops, or 包含/长度/下标",
            ));
            return;
        }
    };
    match parse_claim_expr(&tokens) {
        Ok((_, ast)) => collect_symbols(span, claim, &ast, params, conclusion_scope, out),
        Err(msg) => out.push(proof_diag(
            span,
            "proof.claim_malformed",
            format!("theorem `{}` expression parse error: {msg}", claim.id),
            "use names, integers, strings, comparisons, boolean ops, or 包含/长度/下标",
        )),
    }
}

fn collect_symbols(
    span: Span,
    claim: &ClaimPlan,
    ast: &ClaimAst,
    params: &[String],
    conclusion_scope: bool,
    out: &mut Vec<Diagnostic>,
) {
    match ast {
        ClaimAst::Lit(_) => {}
        ClaimAst::Var(name) => {
            let root = name.split('.').next().unwrap_or(name);
            let known = params.iter().any(|p| p == root)
                || (conclusion_scope && RESERVED_CLAIM_NAMES.contains(&root));
            if !known {
                let scope = if conclusion_scope {
                    "conclusion (allowed: params, 结果, 轨迹)"
                } else {
                    "premise (allowed: params)"
                };
                out.push(proof_diag(
                    span,
                    "proof.claim_unknown_symbol",
                    format!(
                        "theorem `{}` references unknown symbol `{root}` in {scope}",
                        claim.id
                    ),
                    "reference only declared parameters (and `结果`/`轨迹` in conclusions)",
                ));
            }
        }
        ClaimAst::Call { name, args } => {
            match PREDICATES.iter().find(|(pred, _)| *pred == name.as_str()) {
                Some((_, arity)) => {
                    if args.len() != *arity {
                        out.push(proof_diag(
                            span,
                            "proof.claim_unsupported",
                            format!(
                                "predicate `{name}` expects {arity} argument(s), got {}",
                                args.len()
                            ),
                            "supported predicates: 包含(轨迹, x), 长度(轨迹), 下标(轨迹, i)",
                        ));
                    }
                }
                None => {
                    out.push(proof_diag(
                        span,
                        "proof.claim_unsupported",
                        format!("unsupported predicate `{name}` in theorem `{}`", claim.id),
                        "supported predicates: 包含/长度/下标",
                    ));
                }
            }
            for arg in args {
                collect_symbols(span, claim, arg, params, conclusion_scope, out);
            }
        }
        ClaimAst::Bin { left, right, .. } => {
            collect_symbols(span, claim, left, params, conclusion_scope, out);
            collect_symbols(span, claim, right, params, conclusion_scope, out);
        }
        ClaimAst::Un { expr, .. } => {
            collect_symbols(span, claim, expr, params, conclusion_scope, out);
        }
    }
}

pub fn line_of(source: &str, byte_offset: usize) -> u32 {
    let clamped = byte_offset.min(source.len());
    source.as_bytes()[..clamped]
        .iter()
        .filter(|&&b| b == b'\n')
        .count() as u32
        + 1
}

fn proof_diag(
    span: Span,
    code: &'static str,
    message: String,
    hint: impl Into<String>,
) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        code,
        message,
        span: Some(span),
        hint: Some(hint.into()),
    }
}

// ---------------------------------------------------------------------------
// Restricted claim expression lexer and parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CTok {
    Name(String),
    Int(i64),
    Num(f64),
    Text(String),
    Bool(bool),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
}

#[derive(Debug, Clone)]
pub(crate) enum ClaimAst {
    Lit(CTok),
    Var(String),
    Call {
        name: String,
        args: Vec<ClaimAst>,
    },
    Bin {
        op: &'static str,
        left: Box<ClaimAst>,
        right: Box<ClaimAst>,
    },
    Un {
        op: &'static str,
        expr: Box<ClaimAst>,
    },
}

pub(crate) fn tokenize_claim(text: &str) -> Result<Vec<CTok>, String> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '(' => out.push(CTok::LParen),
            ')' => out.push(CTok::RParen),
            ',' | '，' => out.push(CTok::Comma),
            '"' | '“' | '”' => {
                let close = if c == '“' { '”' } else { c };
                let mut j = i + 1;
                let mut s = String::new();
                while j < chars.len() && chars[j] != close {
                    if chars[j] == '\\' && j + 1 < chars.len() {
                        j += 1;
                    }
                    s.push(chars[j]);
                    j += 1;
                }
                if j >= chars.len() {
                    return Err("unclosed string literal".into());
                }
                out.push(CTok::Text(s));
                i = j;
            }
            '`' => {
                let mut j = i + 1;
                let mut s = String::new();
                while j < chars.len() && chars[j] != '`' {
                    s.push(chars[j]);
                    j += 1;
                }
                if j >= chars.len() {
                    return Err("unclosed backtick name".into());
                }
                out.push(CTok::Name(s));
                i = j;
            }
            '0'..='9' => {
                let mut j = i;
                let mut s = String::new();
                let mut dotted = false;
                while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
                    if chars[j] == '.' {
                        if dotted {
                            break;
                        }
                        dotted = true;
                    }
                    s.push(chars[j]);
                    j += 1;
                }
                if dotted {
                    out.push(CTok::Num(s.parse::<f64>().map_err(|_| "invalid float")?));
                } else {
                    out.push(CTok::Int(s.parse::<i64>().map_err(|_| "invalid integer")?));
                }
                i = j - 1;
            }
            '=' => {
                if chars.get(i + 1) == Some(&'=') {
                    i += 1;
                }
                out.push(CTok::Op("="));
            }
            '!' => {
                if chars.get(i + 1) == Some(&'=') {
                    i += 1;
                    out.push(CTok::Op("≠"));
                } else {
                    out.push(CTok::Op("非"));
                }
            }
            '≠' => out.push(CTok::Op("≠")),
            '<' => {
                if chars.get(i + 1) == Some(&'=') {
                    i += 1;
                    out.push(CTok::Op("≤"));
                } else {
                    out.push(CTok::Op("<"));
                }
            }
            '≤' => out.push(CTok::Op("≤")),
            '>' => {
                if chars.get(i + 1) == Some(&'=') {
                    i += 1;
                    out.push(CTok::Op("≥"));
                } else {
                    out.push(CTok::Op(">"));
                }
            }
            '≥' => out.push(CTok::Op("≥")),
            '+' => out.push(CTok::Op("+")),
            '-' | '−' => out.push(CTok::Op("-")),
            '*' | '×' => out.push(CTok::Op("*")),
            '/' | '÷' => out.push(CTok::Op("/")),
            _ => {
                if c.is_alphanumeric() || c == '_' {
                    let mut j = i;
                    let mut s = String::new();
                    while j < chars.len()
                        && (chars[j].is_alphanumeric() || chars[j] == '_' || chars[j] == '.')
                    {
                        s.push(chars[j]);
                        j += 1;
                    }
                    i = j - 1;
                    match s.as_str() {
                        "且" | "and" => out.push(CTok::Op("且")),
                        "或" | "or" => out.push(CTok::Op("或")),
                        "非" | "not" => out.push(CTok::Op("非")),
                        "真" | "true" | "True" => out.push(CTok::Bool(true)),
                        "假" | "false" | "False" => out.push(CTok::Bool(false)),
                        _ => out.push(CTok::Name(s)),
                    }
                } else {
                    return Err(format!("unexpected character `{c}`"));
                }
            }
        }
        i += 1;
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: &'a [CTok],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&CTok> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<CTok> {
        let tok = self.tokens.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn eat_op(&mut self, ops: &[&'static str]) -> Option<&'static str> {
        match self.peek() {
            Some(CTok::Op(op)) if ops.contains(op) => {
                let op = *op;
                self.pos += 1;
                Some(op)
            }
            _ => None,
        }
    }
}

pub(crate) fn parse_claim_expr(tokens: &[CTok]) -> Result<(usize, ClaimAst), String> {
    let mut parser = Parser { tokens, pos: 0 };
    let ast = parse_or(&mut parser)?;
    if parser.pos != tokens.len() {
        return Err(format!(
            "unexpected trailing token {:?}",
            tokens[parser.pos]
        ));
    }
    Ok((parser.pos, ast))
}

fn parse_or(p: &mut Parser) -> Result<ClaimAst, String> {
    let mut left = parse_and(p)?;
    while let Some(op) = p.eat_op(&["或"]) {
        let right = parse_and(p)?;
        left = ClaimAst::Bin {
            op,
            left: Box::new(left),
            right: Box::new(right),
        };
    }
    Ok(left)
}

fn parse_and(p: &mut Parser) -> Result<ClaimAst, String> {
    let mut left = parse_cmp(p)?;
    while let Some(op) = p.eat_op(&["且"]) {
        let right = parse_cmp(p)?;
        left = ClaimAst::Bin {
            op,
            left: Box::new(left),
            right: Box::new(right),
        };
    }
    Ok(left)
}

fn parse_cmp(p: &mut Parser) -> Result<ClaimAst, String> {
    let left = parse_add(p)?;
    if let Some(op) = p.eat_op(&["=", "≠", "<", "≤", ">", "≥"]) {
        let right = parse_add(p)?;
        return Ok(ClaimAst::Bin {
            op,
            left: Box::new(left),
            right: Box::new(right),
        });
    }
    Ok(left)
}

fn parse_add(p: &mut Parser) -> Result<ClaimAst, String> {
    let mut left = parse_mul(p)?;
    while let Some(op) = p.eat_op(&["+", "-"]) {
        let right = parse_mul(p)?;
        left = ClaimAst::Bin {
            op,
            left: Box::new(left),
            right: Box::new(right),
        };
    }
    Ok(left)
}

fn parse_mul(p: &mut Parser) -> Result<ClaimAst, String> {
    let mut left = parse_unary(p)?;
    while let Some(op) = p.eat_op(&["*", "/"]) {
        let right = parse_unary(p)?;
        left = ClaimAst::Bin {
            op,
            left: Box::new(left),
            right: Box::new(right),
        };
    }
    Ok(left)
}

fn parse_unary(p: &mut Parser) -> Result<ClaimAst, String> {
    if let Some(op) = p.eat_op(&["非"]) {
        let expr = parse_unary(p)?;
        return Ok(ClaimAst::Un {
            op,
            expr: Box::new(expr),
        });
    }
    if let Some(CTok::Op("-")) = p.peek() {
        p.pos += 1;
        let expr = parse_unary(p)?;
        return Ok(ClaimAst::Un {
            op: "-",
            expr: Box::new(expr),
        });
    }
    parse_atom(p)
}

fn parse_atom(p: &mut Parser) -> Result<ClaimAst, String> {
    match p.next() {
        Some(CTok::LParen) => {
            let e = parse_or(p)?;
            match p.next() {
                Some(CTok::RParen) => Ok(e),
                _ => Err("missing closing parenthesis".into()),
            }
        }
        Some(t @ (CTok::Int(_) | CTok::Num(_) | CTok::Text(_) | CTok::Bool(_))) => {
            Ok(ClaimAst::Lit(t))
        }
        Some(CTok::Name(name)) => {
            if matches!(p.peek(), Some(CTok::LParen)) {
                p.pos += 1;
                let mut args = Vec::new();
                if !matches!(p.peek(), Some(CTok::RParen)) {
                    loop {
                        args.push(parse_or(p)?);
                        match p.next() {
                            Some(CTok::Comma) => continue,
                            Some(CTok::RParen) => break,
                            _ => return Err("unclosed predicate call".into()),
                        }
                    }
                } else {
                    p.pos += 1;
                }
                return Ok(ClaimAst::Call { name, args });
            }
            Ok(ClaimAst::Var(name))
        }
        other => Err(format!("expected expression atom, got {other:?}")),
    }
}
