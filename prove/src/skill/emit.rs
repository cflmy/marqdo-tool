//! Deterministic Lean 4 module generator for the zero-Mathlib `MarqdoProof`
//! proof library.
//!
//! Same input always produces byte-identical Lean output: no timestamps, no
//! absolute machine paths, stable ordering, ASCII namespaces and guillemet
//! Unicode identifiers.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::skill::ir::{BinOp, Expr, FnPlan, InterpPart, OpDecl, Plan, PureExpr, Step, UnOp};
use crate::skill::proof_check::{parse_claim_expr, tokenize_claim, CTok, ClaimAst};

pub const LIBRARY_IMPORT: &str = "MarqdoProof";

pub fn emit_module(plan: &Plan, module_stem: &str) -> (String, String) {
    let namespace = namespace_of(module_stem);
    let mut out = String::new();
    let _ = writeln!(out, "import {LIBRARY_IMPORT}");
    let _ = writeln!(out, "open MarqdoProof");
    let _ = writeln!(out, "set_option linter.unusedVariables false");
    let _ = writeln!(out, "set_option linter.unusedSimpArgs false");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "-- Generated deterministically by `marqdo-prove`. Do not edit."
    );
    let _ = writeln!(
        out,
        "-- Source: {} (sha256 {})",
        plan.module, plan.source_sha256
    );
    let _ = writeln!(out, "namespace Generated.{namespace}");
    let _ = writeln!(out);

    emit_op_inductive(&mut out, plan);
    let _ = writeln!(out);

    for fun in &plan.functions {
        emit_function(&mut out, fun);
        let _ = writeln!(out);
        emit_theorems(&mut out, fun);
        let _ = writeln!(out);
    }

    let _ = writeln!(out, "end Generated.{namespace}");
    (format!("{namespace}.lean"), out)
}

pub fn stem_of(path: &str) -> String {
    let name = std::path::Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Module".into());
    name.strip_suffix(".mq.md")
        .or_else(|| name.strip_suffix(".md"))
        .unwrap_or(&name)
        .to_string()
}

pub fn namespace_of(stem: &str) -> String {
    let mut out = String::new();
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else if !ch.is_ascii() {
            out.push_str(&format!("u{:04X}", ch as u32));
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push('M');
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, 'M');
    }
    out
}

const LEAN_KEYWORDS: &[&str] = &[
    "fun",
    "let",
    "in",
    "do",
    "match",
    "with",
    "if",
    "then",
    "else",
    "true",
    "false",
    "and",
    "or",
    "not",
    "def",
    "theorem",
    "abbrev",
    "structure",
    "inductive",
    "where",
    "deriving",
    "open",
    "namespace",
    "end",
    "import",
    "by",
    "have",
    "show",
    "assume",
    "from",
    "at",
    "exists",
    "env",
    "轨迹",
    "结果",
    "h_前提",
];

pub(crate) fn lean_ident(name: &str) -> String {
    let ascii_safe = !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit());
    if LEAN_KEYWORDS.contains(&name) {
        format!("v_{}", namespace_of(name))
    } else if ascii_safe {
        name.to_string()
    } else {
        format!("«{}»", name.replace(':', "_"))
    }
}

fn op_ctor(op_id: &str) -> String {
    let safe = op_id.replace(':', "_");
    format!("«{safe}»")
}

fn emit_op_inductive(out: &mut String, plan: &Plan) {
    let mut ops: Vec<&OpDecl> = Vec::new();
    for fun in &plan.functions {
        for op in &fun.ops {
            if !ops.iter().any(|o| o.id == op.id) {
                ops.push(op);
            }
        }
    }
    if ops.is_empty() {
        let _ = writeln!(out, "inductive Op where");
        let _ = writeln!(out, "  | {}", op_ctor("无操作"));
        let _ = writeln!(out, "  deriving Repr, BEq");
        let _ = writeln!(out);
        let _ = writeln!(out, "def Op.name : Op → String");
        let _ = writeln!(out, "  | .{} => \"\"", op_ctor("无操作"));
        let _ = writeln!(out);
        let _ = writeln!(out, "abbrev Env := Op → Val");
        return;
    }
    let _ = writeln!(out, "inductive Op where");
    for op in &ops {
        let fields = match op.arity {
            0 => String::new(),
            n => (1..=n)
                .map(|i| format!(" («参数{i}» : Val)"))
                .collect::<String>(),
        };
        let _ = writeln!(out, "  | {}{fields}", op_ctor(&op.id));
    }
    let _ = writeln!(out, "  deriving Repr, BEq");
    let _ = writeln!(out);
    let _ = writeln!(out, "def Op.name : Op → String");
    for op in &ops {
        let label = op.id.strip_prefix("调用:").unwrap_or(&op.id);
        let blanks = " _".repeat(op.arity);
        let _ = writeln!(
            out,
            "  | .{}{blanks} => {}",
            op_ctor(&op.id),
            lean_string(label)
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "abbrev Env := Op → Val");
}

fn emit_function(out: &mut String, fun: &FnPlan) {
    let name = lean_ident(&fun.name);
    let mut sig = String::from("(env : Env) («轨迹» : List Op)");
    for param in &fun.params {
        let _ = write!(sig, " ({} : Val)", lean_ident(&param.name));
    }
    let _ = writeln!(out, "-- function {}", fun.name);
    let _ = writeln!(out, "def {name} {sig} : Val × List Op :=");
    if fun.steps.is_empty() {
        let _ = writeln!(out, "  (Val.none, «轨迹»)");
        return;
    }
    emit_seq(out, &mut String::from("  "), &[&fun.steps]);
}

fn emit_seq(out: &mut String, indent: &mut String, chunks: &[&[Step]]) {
    match chunks.split_first() {
        None => {
            let _ = writeln!(out, "{indent}(Val.none, «轨迹»)");
        }
        Some((first, rest)) => match first.split_first() {
            None => emit_seq(out, indent, rest),
            Some((step, more)) => emit_step(out, indent, step, more, rest),
        },
    }
}

fn tail_chunks<'a>(more: &'a [Step], rest: &[&'a [Step]]) -> Vec<&'a [Step]> {
    let mut next = Vec::with_capacity(rest.len() + 1);
    if !more.is_empty() {
        next.push(more);
    }
    next.extend_from_slice(rest);
    next
}

fn emit_step(out: &mut String, indent: &mut String, step: &Step, more: &[Step], rest: &[&[Step]]) {
    match step {
        Step::Bind { var, expr, line } => {
            let _ = writeln!(out, "{indent}-- mq: {line}:1");
            match expr {
                Expr::Op { id, args } => {
                    let rendered = emit_args(args);
                    let sep = if rendered.is_empty() { "" } else { " " };
                    let _ = writeln!(
                        out,
                        "{indent}let {} := env (Op.{}{sep}{rendered})",
                        lean_ident(var),
                        op_ctor(id),
                    );
                    let _ = writeln!(
                        out,
                        "{indent}let «轨迹» := «轨迹» ++ [Op.{}{sep}{rendered}]",
                        op_ctor(id),
                    );
                }
                other => {
                    let _ = writeln!(
                        out,
                        "{indent}let {} := {}",
                        lean_ident(var),
                        emit_expr(other)
                    );
                }
            }
            emit_seq(out, indent, &tail_chunks(more, rest));
        }
        Step::Return { expr, line } => {
            let _ = writeln!(out, "{indent}-- mq: {line}:1");
            match expr {
                Expr::Op { id, args } => {
                    let rendered = emit_args(args);
                    let sep = if rendered.is_empty() { "" } else { " " };
                    let _ = writeln!(
                        out,
                        "{indent}(env (Op.{}{sep}{rendered}), «轨迹» ++ [Op.{}{sep}{rendered}])",
                        op_ctor(id),
                        op_ctor(id),
                    );
                }
                other => {
                    let _ = writeln!(out, "{indent}({}, «轨迹»)", emit_expr(other));
                }
            }
        }
        Step::Trace { op, args, line } => {
            let _ = writeln!(out, "{indent}-- mq: {line}:1");
            let rendered = emit_args(args);
            let sep = if rendered.is_empty() { "" } else { " " };
            let _ = writeln!(
                out,
                "{indent}let «轨迹» := «轨迹» ++ [Op.{}{sep}{rendered}]",
                op_ctor(op),
            );
            emit_seq(out, indent, &tail_chunks(more, rest));
        }
        Step::If {
            cond,
            then,
            otherwise,
            line,
        } => {
            let _ = writeln!(out, "{indent}-- mq: {line}:1");
            let _ = writeln!(out, "{indent}if {} then", emit_cond(cond));
            indent.push_str("  ");
            let mut then_chunks = Vec::with_capacity(rest.len() + 2);
            then_chunks.push(then.as_slice());
            then_chunks.extend_from_slice(&tail_chunks(more, rest));
            emit_seq(out, indent, &then_chunks);
            indent.truncate(indent.len() - 2);
            let _ = writeln!(out, "{indent}else");
            indent.push_str("  ");
            let mut else_chunks = Vec::with_capacity(rest.len() + 2);
            else_chunks.push(otherwise.as_slice());
            else_chunks.extend_from_slice(&tail_chunks(more, rest));
            emit_seq(out, indent, &else_chunks);
            indent.truncate(indent.len() - 2);
        }
    }
}

fn max_if_depth(steps: &[Step]) -> usize {
    let mut max = 0;
    for step in steps {
        if let Step::If {
            then, otherwise, ..
        } = step
        {
            max = max.max(1 + max_if_depth(then).max(max_if_depth(otherwise)));
        }
    }
    max
}

fn emit_theorems(out: &mut String, fun: &FnPlan) {
    if fun.claims.is_empty() {
        return;
    }
    let fun_name = lean_ident(&fun.name);
    let mut binders = String::from("(env : Env)");
    for param in &fun.params {
        let _ = write!(binders, " ({} : Val)", lean_ident(&param.name));
    }
    let run_args = fun
        .params
        .iter()
        .map(|p| lean_ident(&p.name))
        .collect::<Vec<_>>()
        .join(" ");
    let mut seen = BTreeSet::new();
    for claim in &fun.claims {
        let theorem_name = lean_ident(&format!("{}.{}", fun.name, claim.id));
        if !seen.insert(theorem_name.clone()) {
            let _ = writeln!(out, "-- duplicate theorem {} skipped", claim.id);
            continue;
        }
        let tactic = claim.tactic.as_deref().unwrap_or("auto");
        let _ = writeln!(
            out,
            "-- 定理 {}（策略 {tactic}；mq: {}）",
            claim.id, claim.line
        );
        let premise_lean = match &claim.premise {
            Some(p) => match claim_to_lean_bool(p) {
                Some(expr) => format!(" («h_前提» : mqTruth {expr})"),
                None => {
                    let _ = writeln!(out, "-- skipped: premise outside restricted grammar");
                    continue;
                }
            },
            None => String::new(),
        };
        let Some(conclusion) = claim_to_lean_bool(&claim.conclusion) else {
            let _ = writeln!(out, "-- skipped: conclusion outside restricted grammar");
            continue;
        };
        let _ = writeln!(out, "theorem {theorem_name} {binders}{premise_lean} :");
        let _ = writeln!(out, "    ∀ («结果» : Val) («轨迹» : List Op),");
        let call_sep = if run_args.is_empty() { "" } else { " " };
        let _ = writeln!(
            out,
            "      ((«结果», «轨迹») = {fun_name} env []{call_sep}{run_args}) →"
        );
        let _ = writeln!(out, "      mqTruth {conclusion} := by");
        let _ = writeln!(out, "  intro «结果» «轨迹» h_run");
        let _ = writeln!(out, "  unfold {fun_name} at h_run");
        for _ in 0..=max_if_depth(&fun.steps) {
            let _ = writeln!(out, "  all_goals try split at h_run");
        }
        if tactic == "none" {
            let _ = writeln!(out, "  all_goals");
            let _ = writeln!(out, "    sorry");
        } else {
            let _ = writeln!(
                out,
                "  all_goals\n    simp_all [mqTruth, Op.name, mqAccess, mqResultOk, mqResultError, mqCoreOk, mqCoreError, mqValueOr, mqAnd, mqOr, mqNot, mqEq, mqNe, mqIndex]\n    try simp_all [mqAdd, mqSub, mqMul, mqDiv, mqMod, mqNeg]\n    try\n      first\n      | exact (mqGt_mqLe_false ‹mqGt _ (Val.int _) = true› ‹mqLe _ (Val.int _) = true›).elim\n      | exact (mqLe_mqGt_false ‹mqLe _ (Val.int _) = true› ‹mqGt _ (Val.int _) = true›).elim\n      | exact (mqLt_mqGe_false ‹mqLt _ (Val.int _) = true› ‹mqGe _ (Val.int _) = true›).elim\n      | exact (mqGe_mqLt_false ‹mqGe _ (Val.int _) = true› ‹mqLt _ (Val.int _) = true›).elim\n      | omega"
            );
        }
    }
}

fn emit_cond(cond: &PureExpr) -> String {
    match cond {
        PureExpr::Bin {
            operator:
                BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or,
            ..
        }
        | PureExpr::Un {
            operator: UnOp::Not,
            ..
        } => emit_pure(cond),
        _ => format!("mqTruth ({})", emit_pure(cond)),
    }
}

fn emit_args(args: &[PureExpr]) -> String {
    args.iter().map(emit_pure).collect::<Vec<_>>().join(" ")
}

fn emit_expr(expr: &Expr) -> String {
    match expr {
        Expr::Pure(pure) => emit_pure(pure),
        Expr::Op { id, args } => {
            let rendered = emit_args(args);
            let sep = if rendered.is_empty() { "" } else { " " };
            format!("env (Op.{}{sep}{rendered})", op_ctor(id))
        }
        Expr::ResultOk { value } => format!("(mqResultOk {})", emit_pure(value)),
        Expr::ResultError {
            code,
            message,
            operation,
        } => format!(
            "(mqResultError {} {} {})",
            emit_pure(code),
            emit_pure(message),
            emit_pure(operation)
        ),
        Expr::ResultValueOr { result, default } => {
            format!("(mqValueOr {} {})", emit_pure(result), emit_pure(default))
        }
        Expr::CoreOk { value } => format!("(mqCoreOk {})", emit_pure(value)),
        Expr::CoreError { code, message } => {
            format!("(mqCoreError {} {})", emit_pure(code), emit_pure(message))
        }
    }
}

fn emit_pure(pure: &PureExpr) -> String {
    match pure {
        PureExpr::Int(i) => format!("(Val.int {i})"),
        PureExpr::Num(n) => format!("(Val.num {n:?})"),
        PureExpr::Bool(b) => format!("(Val.bool {})", if *b { "true" } else { "false" }),
        PureExpr::Text(s) => format!("(Val.text {})", lean_string(s)),
        PureExpr::None => "Val.none".into(),
        PureExpr::Var(name) => lean_ident(name),
        PureExpr::Bin {
            operator,
            left,
            right,
        } => {
            let (l, r) = (emit_pure(left), emit_pure(right));
            match operator {
                BinOp::Add => format!("(mqAdd {l} {r})"),
                BinOp::Sub => format!("(mqSub {l} {r})"),
                BinOp::Mul => format!("(mqMul {l} {r})"),
                BinOp::Div => format!("(mqDiv {l} {r})"),
                BinOp::Mod => format!("(mqMod {l} {r})"),
                BinOp::Eq => format!("(mqEq {l} {r})"),
                BinOp::Ne => format!("(mqNe {l} {r})"),
                BinOp::Lt => format!("(mqLt {l} {r})"),
                BinOp::Le => format!("(mqLe {l} {r})"),
                BinOp::Gt => format!("(mqGt {l} {r})"),
                BinOp::Ge => format!("(mqGe {l} {r})"),
                BinOp::And => format!(
                    "(mqAnd ({}) ({}))",
                    cond_bool(left, &l),
                    cond_bool(right, &r)
                ),
                BinOp::Or => format!(
                    "(mqOr ({}) ({}))",
                    cond_bool(left, &l),
                    cond_bool(right, &r)
                ),
            }
        }
        PureExpr::Un { operator, expr } => {
            let e = emit_pure(expr);
            match operator {
                UnOp::Not => format!("(mqNot ({}))", cond_bool(expr, &e)),
                UnOp::Neg => format!("(mqNeg {e})"),
            }
        }
        PureExpr::Access { base, key } => {
            format!("(mqAccess {} {})", emit_pure(base), lean_string(key))
        }
        PureExpr::Index { base, index } => {
            format!("(mqIndex {} {})", emit_pure(base), emit_pure(index))
        }
        PureExpr::Len(inner) => format!("(mqLen {})", emit_pure(inner)),
        PureExpr::Interp(parts) => emit_interp(parts),
        PureExpr::List(items) => {
            let inner: Vec<String> = items.iter().map(emit_pure).collect();
            format!("(Val.list [{}])", inner.join(", "))
        }
        PureExpr::Map(entries) => {
            let inner: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("({}, {})", lean_string(k), emit_pure(v)))
                .collect();
            format!("(Val.map [{}])", inner.join(", "))
        }
        PureExpr::Ctor { name, args } => {
            let rendered: Vec<String> = args.iter().map(emit_pure).collect();
            match (name.as_str(), rendered.as_slice()) {
                ("result.ok", [v]) => format!("(mqResultOk {v})"),
                ("result.error", [c, m, o]) => format!("(mqResultError {c} {m} {o})"),
                ("result.value_or", [r, d]) => format!("(mqValueOr {r} {d})"),
                ("core.ok", [v]) => format!("(mqCoreOk {v})"),
                ("core.error", [c, m]) => format!("(mqCoreError {c} {m})"),
                _ => format!("({} {})", name.replace('.', "_"), rendered.join(" ")),
            }
        }
    }
}

fn cond_bool(expr: &PureExpr, rendered: &str) -> String {
    match expr {
        PureExpr::Bin {
            operator:
                BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or,
            ..
        }
        | PureExpr::Un {
            operator: UnOp::Not,
            ..
        } => rendered.to_string(),
        _ => format!("mqEq {rendered} (Val.bool true)"),
    }
}

fn emit_interp(parts: &[InterpPart]) -> String {
    if parts.is_empty() {
        return "(Val.text \"\")".into();
    }
    let mut it = parts.iter().map(|part| match part {
        InterpPart::Lit(text) => format!("(Val.text {})", lean_string(text)),
        InterpPart::Var(name) => lean_ident(name),
    });
    let first = it.next().unwrap();
    it.fold(first, |acc, piece| format!("(mqAdd {acc} {piece})"))
}

pub fn lean_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn claim_to_lean_bool(text: &str) -> Option<String> {
    let tokens = tokenize_claim(text).ok()?;
    let (_, ast) = parse_claim_expr(&tokens).ok()?;
    claim_term(&ast, true)
}

fn is_trace_len(ast: &ClaimAst) -> bool {
    matches!(
        ast,
        ClaimAst::Call { name, args }
            if name == "长度" && args.len() == 1 && matches!(&args[0], ClaimAst::Var(v) if v == "轨迹")
    )
}

fn is_trace_index(ast: &ClaimAst) -> bool {
    matches!(
        ast,
        ClaimAst::Call { name, args }
            if name == "下标" && args.len() == 2 && matches!(&args[0], ClaimAst::Var(v) if v == "轨迹")
    )
}

fn claim_term(ast: &ClaimAst, as_bool: bool) -> Option<String> {
    match ast {
        ClaimAst::Lit(CTok::Int(i)) => Some(format!("(Val.int {i})")),
        ClaimAst::Lit(CTok::Num(n)) => Some(format!("(Val.num {n:?})")),
        ClaimAst::Lit(CTok::Bool(b)) => {
            if as_bool {
                Some(if *b { "true" } else { "false" }.to_string())
            } else {
                Some(format!("(Val.bool {})", if *b { "true" } else { "false" }))
            }
        }
        ClaimAst::Lit(CTok::Text(s)) => Some(format!("(Val.text {})", lean_string(s))),
        ClaimAst::Lit(_) => None,
        ClaimAst::Var(name) => {
            let parts: Vec<&str> = name.split('.').collect();
            let base = match parts[0] {
                "结果" => "«结果»".to_string(),
                "轨迹" => "«轨迹»".to_string(),
                other => lean_ident(other),
            };
            let mut expr = base;
            for field in &parts[1..] {
                expr = format!("(mqAccess {expr} {})", lean_string(field));
            }
            Some(expr)
        }
        ClaimAst::Call { name, args } => {
            let on_trace = matches!(args.first(), Some(ClaimAst::Var(v)) if v == "轨迹");
            match (name.as_str(), args.len(), on_trace) {
                ("包含", 2, true) => {
                    let item = strip_val_text(&claim_term(&args[1], false)?);
                    Some(format!("((«轨迹».map Op.name).contains {item})"))
                }
                ("长度", 1, true) => Some("(«轨迹».length : Nat)".to_string()),
                ("下标", 2, true) => {
                    let idx = match &args[1] {
                        ClaimAst::Lit(CTok::Int(i)) if *i >= 0 => i.to_string(),
                        _ => return None,
                    };
                    Some(format!("((«轨迹».map Op.name)[{idx}]?.getD \"\")"))
                }
                _ => {
                    let rendered: Option<Vec<String>> =
                        args.iter().map(|a| claim_term(a, false)).collect();
                    let rendered = rendered?;
                    match (name.as_str(), rendered.as_slice()) {
                        ("包含", [list, item]) => Some(format!("(mqContains {list} {item})")),
                        ("长度", [list]) => Some(format!("(mqNatOf (mqLen {list}))")),
                        ("下标", [list, index]) => Some(format!("(mqIndex {list} {index})")),
                        _ => None,
                    }
                }
            }
        }
        ClaimAst::Bin { op, left, right } => {
            if is_trace_len(left) || is_trace_len(right) {
                let nat = |a: &ClaimAst| -> Option<String> {
                    if is_trace_len(a) {
                        Some("(«轨迹».length : Nat)".to_string())
                    } else if let ClaimAst::Lit(CTok::Int(i)) = a {
                        Some(i.to_string())
                    } else {
                        None
                    }
                };
                let (l, r) = (nat(left)?, nat(right)?);
                return match *op {
                    "=" => Some(format!("(decide ({l} = {r}))")),
                    "≠" => Some(format!("(decide ({l} ≠ {r}))")),
                    "<" => Some(format!("(decide ({l} < {r}))")),
                    "≤" => Some(format!("(decide ({l} ≤ {r}))")),
                    ">" => Some(format!("(decide ({l} > {r}))")),
                    "≥" => Some(format!("(decide ({l} ≥ {r}))")),
                    _ => None,
                };
            }
            if is_trace_index(left) || is_trace_index(right) {
                let str_term = |a: &ClaimAst| -> Option<String> {
                    if is_trace_index(a) {
                        claim_term(a, false)
                    } else if let ClaimAst::Lit(CTok::Text(s)) = a {
                        Some(lean_string(s))
                    } else {
                        None
                    }
                };
                let (l, r) = (str_term(left)?, str_term(right)?);
                return match *op {
                    "=" => Some(format!("({l} == {r})")),
                    "≠" => Some(format!("({l} != {r})")),
                    _ => None,
                };
            }
            let is_logic = matches!(*op, "且" | "或");
            let (l, r) = (claim_term(left, is_logic)?, claim_term(right, is_logic)?);
            match *op {
                "+" => Some(format!("(mqAdd {l} {r})")),
                "-" => Some(format!("(mqSub {l} {r})")),
                "*" => Some(format!("(mqMul {l} {r})")),
                "/" => Some(format!("(mqDiv {l} {r})")),
                "=" => Some(format!("(mqEq {l} {r})")),
                "≠" => Some(format!("(mqNe {l} {r})")),
                "<" => Some(format!("(mqLt {l} {r})")),
                "≤" => Some(format!("(mqLe {l} {r})")),
                ">" => Some(format!("(mqGt {l} {r})")),
                "≥" => Some(format!("(mqGe {l} {r})")),
                "且" => Some(format!("(mqAnd {l} {r})")),
                "或" => Some(format!("(mqOr {l} {r})")),
                _ => None,
            }
        }
        ClaimAst::Un { op, expr } => match *op {
            "非" => Some(format!("(mqNot {})", claim_term(expr, true)?)),
            "-" => Some(format!("(mqNeg {})", claim_term(expr, false)?)),
            _ => None,
        },
    }
}

fn strip_val_text(term: &str) -> String {
    term.strip_prefix("(Val.text ")
        .and_then(|rest| rest.strip_suffix(')'))
        .map(str::to_string)
        .unwrap_or_else(|| term.to_string())
}
