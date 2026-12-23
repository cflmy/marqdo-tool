//! Lower 3.x `marqdo.analysis` functions into SKILL control-plane Plan IR.
//!
//! Hard boundaries:
//! - Loops (`while`/`break`/`continue`) -> rejected (`proof.while`)
//! - Direct or mutual same-module recursion -> rejected (`proof.recursion`)
//! - Dynamic/unbound calls -> rejected (`proof.dynamic_call`)
//! - Index mutation -> rejected (`proof.index_assign`)
//! - Statically bound calls to external/non-inlineable targets become explicit
//!   opaque `Op`s recorded on the trace `轨迹`.
//! - Small same-module straight-line pure functions (<= 24 stmts, no branch,
//!   loop or opaque op) are inlined cleanly.
//! - `result.ok`/`result.error`/`result.value_or` and `std:core`
//!   `成功`/`失败` map directly to the embedded `MarqdoProof` helpers.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::analysis::{
    Argument, Call, Expression, Function, ModuleData, Place, Snapshot, Statement,
};
use crate::skill::ir::{
    BinOp, Expr, FnPlan, OpDecl, ParamPlan, Plan, PlanTy, PureExpr, Step, UnOp, SCHEMA,
};
use crate::skill::proof_check::{extract_module_tables, line_of, FunctionTables};
use crate::{Diagnostic, Severity, Span};

const MAX_INLINE_STMTS: usize = 24;
const MAX_INLINE_DEPTH: usize = 8;

/// Lowering outcome for one `@exec` function.
#[derive(Debug)]
pub struct Lowered {
    pub id: String,
    pub display: String,
    pub plan: Option<FnPlan>,
    pub rejected: Vec<Diagnostic>,
    pub table_diagnostics: Vec<Diagnostic>,
}

/// Lowering outcome for one module.
#[derive(Debug)]
pub struct ModuleLowered {
    pub plan: Plan,
    pub lowered: Vec<Lowered>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn lower_snapshot(
    snapshot: &Snapshot,
    only: &[String],
    allow_opaque: &[String],
) -> ModuleLowered {
    let module = snapshot.entry();
    let (tables, module_diagnostics) = extract_module_tables(module);
    let mut lowered = Vec::new();
    let mut diagnostics = module_diagnostics;
    let call_by_span: HashMap<(usize, usize), &Call> = module
        .calls
        .iter()
        .map(|call| ((call.span.start, call.span.end), call))
        .collect();
    let fn_by_id: HashMap<&str, &Function> = module
        .functions
        .iter()
        .map(|f| (f.id.as_str(), f))
        .collect();
    let recursive = find_recursive_functions(module);
    let allow_set: BTreeSet<&str> = allow_opaque.iter().map(String::as_str).collect();

    let mut plans = Vec::new();
    for fun in &module.functions {
        if !only.is_empty()
            && !only
                .iter()
                .any(|name| name == &fun.local_name || name == &fun.id)
        {
            continue;
        }
        let fn_tables = tables.get(&fun.id).cloned().unwrap_or_default();
        let item = lower_function(
            module,
            snapshot,
            fun,
            fn_tables,
            &call_by_span,
            &fn_by_id,
            &recursive,
            &allow_set,
        );
        if let Some(plan) = &item.plan {
            plans.push(plan.clone());
        }
        lowered.push(item);
    }

    let plan = Plan {
        schema: SCHEMA,
        module: module.relative_path.clone(),
        source_sha256: module.source_digest.clone(),
        analysis_digest: snapshot.analysis_digest.clone(),
        functions: plans,
    };
    ModuleLowered {
        plan,
        lowered,
        diagnostics: std::mem::take(&mut diagnostics),
    }
}

#[allow(clippy::too_many_arguments)]
fn lower_function(
    module: &ModuleData,
    snapshot: &Snapshot,
    fun: &Function,
    tables: FunctionTables,
    call_by_span: &HashMap<(usize, usize), &Call>,
    fn_by_id: &HashMap<&str, &Function>,
    recursive: &BTreeSet<String>,
    allow_opaque: &BTreeSet<&str>,
) -> Lowered {
    let display = fun.local_name.clone();
    let params: Vec<ParamPlan> = fun
        .signature
        .params
        .iter()
        .map(|param| ParamPlan {
            name: param.name.clone(),
            ty: PlanTy::from_annotation(param.ty.as_deref()),
        })
        .collect();

    // Explicit `--allow-opaque <FN>` lowers the whole function to a single op.
    if allow_opaque.contains(display.as_str()) || allow_opaque.contains(fun.id.as_str()) {
        let op_id = display.clone();
        let args = params
            .iter()
            .map(|p| PureExpr::Var(p.name.clone()))
            .collect();
        let line = line_of(&module.source, fun.heading_span.start);
        return Lowered {
            id: fun.id.clone(),
            display: display.clone(),
            plan: Some(FnPlan {
                id: fun.id.clone(),
                unit_id: fun.unit_id.clone(),
                name: display,
                ops: vec![OpDecl {
                    id: op_id.clone(),
                    arity: params.len(),
                    effect: "opaque".to_string(),
                }],
                params,
                claims: tables.claims,
                assumptions: tables.assumptions,
                steps: vec![Step::Return {
                    expr: Expr::Op { id: op_id, args },
                    line,
                }],
                inlined: Vec::new(),
            }),
            rejected: Vec::new(),
            table_diagnostics: tables.diagnostics,
        };
    }

    let mut rejected = Vec::new();
    if recursive.contains(&fun.id) {
        rejected.push(reject_diag(
            fun.heading_span,
            "proof.recursion",
            format!("function `{display}` participates in recursion (outside provable subset)"),
            "use `--allow-opaque` to treat it as an unknown operation",
        ));
    }
    check_subset_stmts(&fun.body, call_by_span, &mut rejected);
    if !rejected.is_empty() {
        return Lowered {
            id: fun.id.clone(),
            display,
            plan: None,
            rejected,
            table_diagnostics: tables.diagnostics,
        };
    }

    let mut ctx = LowerCtx {
        module,
        snapshot,
        call_by_span,
        fn_by_id,
        ops: Vec::new(),
        inlined: BTreeSet::new(),
        rejected: Vec::new(),
    };
    let steps = ctx.lower_stmts(&fun.body, 0, &BTreeMap::new());
    if !ctx.rejected.is_empty() {
        return Lowered {
            id: fun.id.clone(),
            display,
            plan: None,
            rejected: ctx.rejected,
            table_diagnostics: tables.diagnostics,
        };
    }

    Lowered {
        id: fun.id.clone(),
        display: display.clone(),
        plan: Some(FnPlan {
            id: fun.id.clone(),
            unit_id: fun.unit_id.clone(),
            name: display,
            params,
            ops: ctx.ops,
            claims: tables.claims,
            assumptions: tables.assumptions,
            steps,
            inlined: ctx.inlined.into_iter().collect(),
        }),
        rejected: Vec::new(),
        table_diagnostics: tables.diagnostics,
    }
}

fn find_recursive_functions(module: &ModuleData) -> BTreeSet<String> {
    let local: BTreeSet<&str> = module.functions.iter().map(|f| f.id.as_str()).collect();
    let mut adj: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    for call in &module.calls {
        if call.state == "function" {
            if let Some(target) = call.target.as_deref() {
                if local.contains(target) {
                    adj.entry(call.function.as_str())
                        .or_default()
                        .insert(target);
                }
            }
        }
    }
    let mut recursive = BTreeSet::new();
    for start in &local {
        let mut stack: Vec<&str> = adj
            .get(start)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let mut seen = BTreeSet::new();
        while let Some(node) = stack.pop() {
            if node == *start {
                recursive.insert((*start).to_string());
                break;
            }
            if seen.insert(node) {
                if let Some(nexts) = adj.get(node) {
                    stack.extend(nexts.iter().copied());
                }
            }
        }
    }
    recursive
}

fn check_subset_stmts(
    stmts: &[Statement],
    call_by_span: &HashMap<(usize, usize), &Call>,
    rejected: &mut Vec<Diagnostic>,
) {
    for stmt in stmts {
        match stmt {
            Statement::Loop { span, .. } => rejected.push(reject_diag(
                *span,
                "proof.while",
                "loops are outside the finite control-plane subset".to_string(),
                "use `--allow-opaque` to abstract the owning function",
            )),
            Statement::Break { span } | Statement::Continue { span } => rejected.push(reject_diag(
                *span,
                "proof.while",
                "loop control statement is outside the finite control-plane subset".to_string(),
                "use `--allow-opaque` to abstract the owning function",
            )),
            Statement::Assign {
                target,
                value,
                span,
            } => {
                if !matches!(target, Place::Local(_)) {
                    rejected.push(reject_diag(
                        *span,
                        "proof.index_assign",
                        "indexed/memory assignment is outside the control-plane subset".to_string(),
                        "assign to a local variable instead",
                    ));
                }
                check_subset_expr(value, call_by_span, rejected);
            }
            Statement::Expression { value, .. } | Statement::Return { value, .. } => {
                check_subset_expr(value, call_by_span, rejected);
            }
            Statement::Branch { arms, .. } => {
                for arm in arms {
                    check_subset_expr(&arm.condition, call_by_span, rejected);
                    check_subset_stmts(&arm.body, call_by_span, rejected);
                }
            }
        }
    }
}

fn check_subset_expr(
    expr: &Expression,
    call_by_span: &HashMap<(usize, usize), &Call>,
    rejected: &mut Vec<Diagnostic>,
) {
    match expr {
        Expression::Call { callee, args, span } => {
            if let Some(call) = call_by_span.get(&(span.start, span.end)) {
                if call.state == "unresolved" {
                    rejected.push(reject_diag(
                        *span,
                        "proof.dynamic_call",
                        format!(
                            "call `{}` is unresolved ({})",
                            call.callee.display(),
                            call.reason.as_deref().unwrap_or("dynamic")
                        ),
                        "replace dynamic dispatch with a statically bound call or use `--allow-opaque`",
                    ));
                }
            }
            check_subset_expr(callee, call_by_span, rejected);
            for arg in args {
                check_subset_expr(&arg.value, call_by_span, rejected);
            }
        }
        Expression::List { items, .. } => {
            for item in items {
                check_subset_expr(item, call_by_span, rejected);
            }
        }
        Expression::Record { entries, .. } => {
            for entry in entries {
                check_subset_expr(&entry.value, call_by_span, rejected);
            }
        }
        Expression::Unary { operand, .. } => check_subset_expr(operand, call_by_span, rejected),
        Expression::Binary { left, right, .. } => {
            check_subset_expr(left, call_by_span, rejected);
            check_subset_expr(right, call_by_span, rejected);
        }
        Expression::Member { base, .. } => check_subset_expr(base, call_by_span, rejected),
        Expression::Index { base, index, .. } => {
            check_subset_expr(base, call_by_span, rejected);
            check_subset_expr(index, call_by_span, rejected);
        }
        Expression::Literal { .. } | Expression::Variable { .. } => {}
    }
}

struct LowerCtx<'a> {
    module: &'a ModuleData,
    snapshot: &'a Snapshot,
    call_by_span: &'a HashMap<(usize, usize), &'a Call>,
    fn_by_id: &'a HashMap<&'a str, &'a Function>,
    ops: Vec<OpDecl>,
    inlined: BTreeSet<String>,
    rejected: Vec<Diagnostic>,
}

impl<'a> LowerCtx<'a> {
    fn lower_stmts(
        &mut self,
        stmts: &[Statement],
        depth: usize,
        subst: &BTreeMap<String, PureExpr>,
    ) -> Vec<Step> {
        let mut out = Vec::new();
        for stmt in stmts {
            let line = line_of(&self.module.source, stmt.span().start);
            match stmt {
                Statement::Assign { target, value, .. } => {
                    let Place::Local(name) = target else {
                        continue;
                    };
                    if let Some(expr) = self.lower_rhs(value, depth, subst) {
                        out.push(Step::Bind {
                            var: name.clone(),
                            expr,
                            line,
                        });
                    }
                }
                Statement::Return { value, .. } => {
                    if let Some(expr) = self.lower_rhs(value, depth, subst) {
                        out.push(Step::Return { expr, line });
                    }
                }
                Statement::Expression { value, .. } => {
                    // Bare expression statements only matter for side-effecting calls.
                    if let Some(Expr::Op { id, args }) = self.lower_rhs(value, depth, subst) {
                        out.push(Step::Trace { op: id, args, line });
                    }
                }
                Statement::Branch { arms, .. } => {
                    if let Some(step) = self.lower_branch(arms, depth, subst) {
                        out.push(step);
                    }
                }
                Statement::Loop { .. } | Statement::Break { .. } | Statement::Continue { .. } => {}
            }
        }
        out
    }

    fn lower_branch(
        &mut self,
        arms: &[crate::analysis::BranchArm],
        depth: usize,
        subst: &BTreeMap<String, PureExpr>,
    ) -> Option<Step> {
        let mut acc: Vec<Step> = Vec::new();
        for arm in arms.iter().rev() {
            let body = self.lower_stmts(&arm.body, depth, subst);
            let is_else = matches!(
                &arm.condition,
                Expression::Literal {
                    ty,
                    value: Some(serde_json::Value::Bool(true)),
                    ..
                } if ty == "bool"
            );
            if is_else && acc.is_empty() {
                acc = body;
            } else {
                let cond = self.lower_pure(&arm.condition, subst)?;
                let line = line_of(&self.module.source, arm.condition_span.start);
                acc = vec![Step::If {
                    cond,
                    then: body,
                    otherwise: acc,
                    line,
                }];
            }
        }
        acc.into_iter().next()
    }

    fn lower_rhs(
        &mut self,
        expr: &Expression,
        depth: usize,
        subst: &BTreeMap<String, PureExpr>,
    ) -> Option<Expr> {
        if let Expression::Call { callee, args, span } = expr {
            // Recognize well-known constructors and helpers first.
            let display = callee_display_expr(callee);
            if let Some(builtin_expr) = self.lower_known_call(&display, args, span, subst) {
                return Some(builtin_expr);
            }
            // Attempt straight-line pure same-module inlining.
            if depth < MAX_INLINE_DEPTH {
                if let Some(call) = self.call_by_span.get(&(span.start, span.end)) {
                    if call.state == "function" {
                        if let Some(target_id) = call.target.as_deref() {
                            if let Some(target_fn) = self.fn_by_id.get(target_id) {
                                if self.can_inline(target_fn) {
                                    if let Some(inlined) =
                                        self.try_inline(target_fn, args, depth + 1, subst)
                                    {
                                        self.inlined.insert(target_fn.local_name.clone());
                                        return Some(Expr::Pure(inlined));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // Fallback: explicit opaque operation recorded on `轨迹`.
            let op_id = self
                .call_by_span
                .get(&(span.start, span.end))
                .map(|c| c.callee.display())
                .unwrap_or(display);
            let mut lowered_args = Vec::with_capacity(args.len());
            for arg in args {
                lowered_args.push(self.lower_pure(&arg.value, subst)?);
            }
            self.record_op(&op_id, lowered_args.len());
            return Some(Expr::Op {
                id: op_id,
                args: lowered_args,
            });
        }
        self.lower_pure(expr, subst).map(Expr::Pure)
    }

    fn lower_known_call(
        &mut self,
        display: &str,
        args: &[Argument],
        span: &Span,
        subst: &BTreeMap<String, PureExpr>,
    ) -> Option<Expr> {
        let target = self
            .call_by_span
            .get(&(span.start, span.end))
            .and_then(|c| c.target.as_deref())
            .unwrap_or("");
        let is_result_file = target.contains("result.mq.md::") || display.starts_with("result.");
        let is_core_file = target.contains("core.mq.md::") || display.starts_with("core.");
        let local = display.rsplit('.').next().unwrap_or(display);

        if is_result_file {
            match local {
                "ok" if args.len() == 1 => {
                    let value = self.lower_pure(&args[0].value, subst)?;
                    return Some(Expr::ResultOk { value });
                }
                "error" if args.len() == 3 => {
                    let code = self.lower_pure(find_arg(args, 0, "code")?, subst)?;
                    let message = self.lower_pure(find_arg(args, 1, "message")?, subst)?;
                    let operation = self.lower_pure(find_arg(args, 2, "operation")?, subst)?;
                    return Some(Expr::ResultError {
                        code,
                        message,
                        operation,
                    });
                }
                "value_or" if args.len() == 2 => {
                    let result = self.lower_pure(&args[0].value, subst)?;
                    let default = self.lower_pure(&args[1].value, subst)?;
                    return Some(Expr::ResultValueOr { result, default });
                }
                _ => {}
            }
        }
        // Also support method-style `r.value_or(default)` on a result variable.
        if local == "value_or" && args.len() == 1 {
            if let Some(call) = self.call_by_span.get(&(span.start, span.end)) {
                if let crate::analysis::Callee::Member { base, .. } = &call.callee {
                    let result = PureExpr::Var(base.display());
                    let default = self.lower_pure(&args[0].value, subst)?;
                    return Some(Expr::ResultValueOr { result, default });
                }
            }
        }
        if is_core_file {
            match local {
                "成功" if args.len() == 1 => {
                    let value = self.lower_pure(&args[0].value, subst)?;
                    return Some(Expr::CoreOk { value });
                }
                "失败" if args.len() == 2 => {
                    let code = self.lower_pure(&args[0].value, subst)?;
                    let message = self.lower_pure(&args[1].value, subst)?;
                    return Some(Expr::CoreError { code, message });
                }
                _ => {}
            }
        }
        if (display == "access" || display == "map.get") && args.len() == 2 {
            if let Expression::Literal {
                ty,
                value: Some(serde_json::Value::String(key)),
                ..
            } = &args[1].value
            {
                if ty == "text" {
                    let base = self.lower_pure(&args[0].value, subst)?;
                    return Some(Expr::Pure(PureExpr::Access {
                        base: Box::new(base),
                        key: key.clone(),
                    }));
                }
            }
        }
        let _ = self.snapshot;
        None
    }

    fn can_inline(&self, fun: &Function) -> bool {
        if fun.body.is_empty() || fun.body.len() > MAX_INLINE_STMTS {
            return false;
        }
        for (idx, stmt) in fun.body.iter().enumerate() {
            let is_last = idx + 1 == fun.body.len();
            match stmt {
                Statement::Assign {
                    target: Place::Local(_),
                    value,
                    ..
                } => {
                    if self.expr_has_call(value) {
                        return false;
                    }
                }
                Statement::Return { value, .. } if is_last => {
                    if self.expr_has_call(value) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    fn expr_has_call(&self, expr: &Expression) -> bool {
        match expr {
            Expression::Call { .. } => true,
            Expression::List { items, .. } => items.iter().any(|e| self.expr_has_call(e)),
            Expression::Record { entries, .. } => {
                entries.iter().any(|e| self.expr_has_call(&e.value))
            }
            Expression::Unary { operand, .. } => self.expr_has_call(operand),
            Expression::Binary { left, right, .. } => {
                self.expr_has_call(left) || self.expr_has_call(right)
            }
            Expression::Member { base, .. } => self.expr_has_call(base),
            Expression::Index { base, index, .. } => {
                self.expr_has_call(base) || self.expr_has_call(index)
            }
            Expression::Literal { .. } | Expression::Variable { .. } => false,
        }
    }

    fn try_inline(
        &mut self,
        fun: &Function,
        args: &[Argument],
        _depth: usize,
        outer_subst: &BTreeMap<String, PureExpr>,
    ) -> Option<PureExpr> {
        if args.len() != fun.signature.params.len() {
            return None;
        }
        let mut local_subst = BTreeMap::new();
        for (idx, param) in fun.signature.params.iter().enumerate() {
            let arg_expr = args
                .iter()
                .find(|a| a.name.as_deref() == Some(param.name.as_str()))
                .or_else(|| args.get(idx))?;
            local_subst.insert(
                param.name.clone(),
                self.lower_pure(&arg_expr.value, outer_subst)?,
            );
        }
        for stmt in &fun.body {
            match stmt {
                Statement::Assign {
                    target: Place::Local(name),
                    value,
                    ..
                } => {
                    let v = self.lower_pure(value, &local_subst)?;
                    local_subst.insert(name.clone(), v);
                }
                Statement::Return { value, .. } => {
                    return self.lower_pure(value, &local_subst);
                }
                _ => return None,
            }
        }
        None
    }

    fn lower_pure(
        &mut self,
        expr: &Expression,
        subst: &BTreeMap<String, PureExpr>,
    ) -> Option<PureExpr> {
        match expr {
            Expression::Literal { ty, value, span } => match (ty.as_str(), value) {
                ("int", Some(serde_json::Value::String(s))) => match s.parse::<i64>() {
                    Ok(v) => Some(PureExpr::Int(v)),
                    Err(_) => {
                        self.rejected.push(reject_diag(
                            *span,
                            "proof.int_overflow",
                            format!("integer literal `{s}` does not fit in i64"),
                            "keep SKILL control-plane literals inside i64 range",
                        ));
                        None
                    }
                },
                ("int", Some(serde_json::Value::Number(n))) => n.as_i64().map(PureExpr::Int),
                ("float", Some(serde_json::Value::Number(n))) => n.as_f64().map(PureExpr::Num),
                ("bool", Some(serde_json::Value::Bool(b))) => Some(PureExpr::Bool(*b)),
                ("text", Some(serde_json::Value::String(s))) => Some(PureExpr::Text(s.clone())),
                ("none" | "null", _) => Some(PureExpr::None),
                _ => Some(PureExpr::None),
            },
            Expression::Variable { name, .. } => {
                if let Some(mapped) = subst.get(name) {
                    Some(mapped.clone())
                } else {
                    Some(PureExpr::Var(name.clone()))
                }
            }
            Expression::Unary { op, operand, .. } => {
                let inner = self.lower_pure(operand, subst)?;
                let operator = match op.as_str() {
                    "not" => UnOp::Not,
                    "neg" => UnOp::Neg,
                    _ => return None,
                };
                Some(PureExpr::Un {
                    operator,
                    expr: Box::new(inner),
                })
            }
            Expression::Binary {
                op, left, right, ..
            } => {
                let operator = BinOp::from_analysis(op)?;
                let l = self.lower_pure(left, subst)?;
                let r = self.lower_pure(right, subst)?;
                Some(PureExpr::Bin {
                    operator,
                    left: Box::new(l),
                    right: Box::new(r),
                })
            }
            Expression::Member { base, field, .. } => {
                let base = self.lower_pure(base, subst)?;
                Some(PureExpr::Access {
                    base: Box::new(base),
                    key: field.clone(),
                })
            }
            Expression::Index { base, index, .. } => {
                let base = self.lower_pure(base, subst)?;
                let index = self.lower_pure(index, subst)?;
                Some(PureExpr::Index {
                    base: Box::new(base),
                    index: Box::new(index),
                })
            }
            Expression::List { items, .. } => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.lower_pure(item, subst)?);
                }
                Some(PureExpr::List(out))
            }
            Expression::Record { entries, .. } => {
                let mut out = Vec::with_capacity(entries.len());
                for entry in entries {
                    out.push((entry.key.clone(), self.lower_pure(&entry.value, subst)?));
                }
                Some(PureExpr::Map(out))
            }
            Expression::Call { callee, args, span } => {
                let display = callee_display_expr(callee);
                match self.lower_known_call(&display, args, span, subst) {
                    Some(Expr::Pure(p)) => Some(p),
                    Some(Expr::ResultOk { value }) => Some(PureExpr::Ctor {
                        name: "result.ok".into(),
                        args: vec![value],
                    }),
                    Some(Expr::ResultError {
                        code,
                        message,
                        operation,
                    }) => Some(PureExpr::Ctor {
                        name: "result.error".into(),
                        args: vec![code, message, operation],
                    }),
                    Some(Expr::ResultValueOr { result, default }) => Some(PureExpr::Ctor {
                        name: "result.value_or".into(),
                        args: vec![result, default],
                    }),
                    Some(Expr::CoreOk { value }) => Some(PureExpr::Ctor {
                        name: "core.ok".into(),
                        args: vec![value],
                    }),
                    Some(Expr::CoreError { code, message }) => Some(PureExpr::Ctor {
                        name: "core.error".into(),
                        args: vec![code, message],
                    }),
                    _ => {
                        self.rejected.push(reject_diag(
                            *span,
                            "proof.nested_call",
                            format!(
                                "nested call `{display}` inside pure expression is not supported"
                            ),
                            "bind the call result to a local variable first",
                        ));
                        None
                    }
                }
            }
        }
    }

    fn record_op(&mut self, id: &str, arity: usize) {
        if !self.ops.iter().any(|op| op.id == id) {
            self.ops.push(OpDecl {
                id: id.to_string(),
                arity,
                effect: "unknown".to_string(),
            });
        }
    }
}

fn find_arg<'a>(args: &'a [Argument], pos: usize, name: &str) -> Option<&'a Expression> {
    args.iter()
        .find(|arg| arg.name.as_deref() == Some(name))
        .or_else(|| args.get(pos))
        .map(|arg| &arg.value)
}

fn callee_display_expr(expr: &Expression) -> String {
    match expr {
        Expression::Variable { name, .. } => name.clone(),
        Expression::Member { base, field, .. } => {
            format!("{}.{field}", callee_display_expr(base))
        }
        _ => "<expr>".to_string(),
    }
}

fn reject_diag(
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
