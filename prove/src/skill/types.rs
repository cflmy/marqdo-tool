//! Branch-sensitive static type checking for lowered SKILL functions.

use std::collections::BTreeMap;

use crate::skill::ir::{BinOp, Expr, FnPlan, PlanTy, PureExpr, Step, UnOp};
use crate::{Diagnostic, Severity};

/// Type-checking result for one lowered function.
#[derive(Debug, Default)]
pub struct Typed {
    pub diagnostics: Vec<Diagnostic>,
}

pub fn typecheck(fn_plan: &FnPlan, strict: bool) -> Typed {
    let mut env: BTreeMap<String, (PlanTy, u32)> = fn_plan
        .params
        .iter()
        .map(|param| (param.name.clone(), (param.ty.clone(), 0)))
        .collect();
    let mut diagnostics = Vec::new();
    check_steps(&fn_plan.steps, &mut env, &mut diagnostics, strict);
    Typed { diagnostics }
}

fn check_steps(
    steps: &[Step],
    env: &mut BTreeMap<String, (PlanTy, u32)>,
    out: &mut Vec<Diagnostic>,
    strict: bool,
) {
    for step in steps {
        match step {
            Step::Bind { var, expr, line } => {
                let ty = expr_type(expr, env);
                match ty {
                    Some(new_ty) => {
                        if let Some((old_ty, old_line)) = env.get(var).cloned() {
                            if let Some(merged) = conflate(&old_ty, &new_ty) {
                                env.insert(var.clone(), (merged, *line));
                            } else {
                                if strict {
                                    out.push(mismatch(var, &old_ty, old_line, &new_ty, *line));
                                }
                                env.insert(var.clone(), (PlanTy::Any, *line));
                            }
                        } else {
                            env.insert(var.clone(), (new_ty, *line));
                        }
                    }
                    None => {
                        env.entry(var.clone()).or_insert((PlanTy::Any, *line));
                    }
                }
            }
            Step::Return { expr, .. } => {
                let _ = expr_type(expr, env);
            }
            Step::Trace { .. } => {}
            Step::If {
                then,
                otherwise,
                line,
                ..
            } => {
                let mut then_env = env.clone();
                let mut else_env = env.clone();
                check_steps(then, &mut then_env, out, strict);
                check_steps(otherwise, &mut else_env, out, strict);
                let keys: Vec<String> = then_env
                    .keys()
                    .chain(else_env.keys())
                    .cloned()
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .collect();
                for name in keys {
                    match (then_env.get(&name), else_env.get(&name)) {
                        (Some((t, tl)), Some((e, el))) => match conflate(t, e) {
                            Some(merged) => {
                                env.insert(name, (merged, *line));
                            }
                            None => {
                                if strict {
                                    out.push(mismatch(&name, t, *tl, e, *el));
                                }
                                env.insert(name, (PlanTy::Any, *line));
                            }
                        },
                        (Some((t, tl)), None) => {
                            env.insert(name, (t.clone(), *tl));
                        }
                        (None, Some((e, el))) => {
                            env.insert(name, (e.clone(), *el));
                        }
                        (None, None) => {}
                    }
                }
            }
        }
    }
}

fn expr_type(expr: &Expr, env: &BTreeMap<String, (PlanTy, u32)>) -> Option<PlanTy> {
    match expr {
        Expr::Pure(pure) => pure_type(pure, env),
        Expr::Op { .. } => Some(PlanTy::Any),
        Expr::ResultOk { .. }
        | Expr::ResultError { .. }
        | Expr::CoreOk { .. }
        | Expr::CoreError { .. } => Some(PlanTy::Result),
        Expr::ResultValueOr { .. } => Some(PlanTy::Any),
    }
}

fn pure_type(expr: &PureExpr, env: &BTreeMap<String, (PlanTy, u32)>) -> Option<PlanTy> {
    match expr {
        PureExpr::Int(_) => Some(PlanTy::Int),
        PureExpr::Num(_) => Some(PlanTy::Num),
        PureExpr::Bool(_) => Some(PlanTy::Bool),
        PureExpr::Text(_) | PureExpr::Interp(_) => Some(PlanTy::Text),
        PureExpr::None => Some(PlanTy::Any),
        PureExpr::List(_) => Some(PlanTy::List),
        PureExpr::Map(_) => Some(PlanTy::Map),
        PureExpr::Var(name) => env.get(name).map(|(ty, _)| ty.clone()),
        PureExpr::Len(_) => Some(PlanTy::Int),
        PureExpr::Access { .. } | PureExpr::Index { .. } => Some(PlanTy::Any),
        PureExpr::Ctor { name, .. } if name.starts_with("result.") || name.starts_with("core.") => {
            Some(PlanTy::Result)
        }
        PureExpr::Ctor { .. } => Some(PlanTy::Any),
        PureExpr::Un { operator, .. } => match operator {
            UnOp::Not => Some(PlanTy::Bool),
            UnOp::Neg => Some(PlanTy::Int),
        },
        PureExpr::Bin {
            operator,
            left,
            right,
        } => match operator {
            BinOp::Eq
            | BinOp::Ne
            | BinOp::Lt
            | BinOp::Le
            | BinOp::Gt
            | BinOp::Ge
            | BinOp::And
            | BinOp::Or => Some(PlanTy::Bool),
            BinOp::Add => {
                let lt = pure_type(left, env);
                let rt = pure_type(right, env);
                if matches!(lt, Some(PlanTy::Text)) || matches!(rt, Some(PlanTy::Text)) {
                    Some(PlanTy::Text)
                } else if matches!(lt, Some(PlanTy::Num)) || matches!(rt, Some(PlanTy::Num)) {
                    Some(PlanTy::Num)
                } else {
                    Some(PlanTy::Int)
                }
            }
            BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                let lt = pure_type(left, env);
                let rt = pure_type(right, env);
                if matches!(lt, Some(PlanTy::Num)) || matches!(rt, Some(PlanTy::Num)) {
                    Some(PlanTy::Num)
                } else {
                    Some(PlanTy::Int)
                }
            }
        },
    }
}

fn conflate(a: &PlanTy, b: &PlanTy) -> Option<PlanTy> {
    if a == b {
        return Some(a.clone());
    }
    match (a, b) {
        (PlanTy::Any, other) | (other, PlanTy::Any) => Some(other.clone()),
        (PlanTy::Int, PlanTy::Num) | (PlanTy::Num, PlanTy::Int) => Some(PlanTy::Num),
        (PlanTy::Result, PlanTy::Map) | (PlanTy::Map, PlanTy::Result) => Some(PlanTy::Map),
        _ => None,
    }
}

fn mismatch(name: &str, old: &PlanTy, old_line: u32, new: &PlanTy, new_line: u32) -> Diagnostic {
    Diagnostic {
        severity: Severity::Warning,
        code: "proof.type_mismatch",
        message: format!(
            "variable `{name}` mixes incompatible types `{}` (line {old_line}) and `{}` (line {new_line})",
            old.name(),
            new.name()
        ),
        span: None,
        hint: Some("keep the variable type consistent across branches or pass explicit types".into()),
    }
}
