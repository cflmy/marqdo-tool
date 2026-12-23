//! Offline symbolic execution engine (fragments F1–F5) ported from `v2.9.1`.
//!
//! Monotonicity rule: offline `checked` is ALWAYS strictly weaker than Lean
//! `proved`. This module never emits `Verdict::Proved`; any construct outside
//! F1–F5 yields `OfflineVerdict::Unverified`.

use std::collections::HashMap;

use crate::skill::ir::{BinOp, Expr, FnPlan, InterpPart, PureExpr, Step, UnOp};
use crate::skill::proof_check::{parse_claim_expr, tokenize_claim, CTok, ClaimAst};

/// Symbolic value inside a single execution path.
#[derive(Debug, Clone, PartialEq)]
pub enum SymVal {
    Int(i64),
    Num(f64),
    Bool(bool),
    Text(String),
    None,
    Struct {
        ctor: String,
        fields: Vec<(String, SymVal)>,
    },
    List(Vec<SymVal>),
    OpResult(String),
    Param(String),
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

impl Cmp {
    pub fn negate(self) -> Cmp {
        match self {
            Cmp::Lt => Cmp::Ge,
            Cmp::Le => Cmp::Gt,
            Cmp::Gt => Cmp::Le,
            Cmp::Ge => Cmp::Lt,
            Cmp::Eq => Cmp::Ne,
            Cmp::Ne => Cmp::Eq,
        }
    }

    pub fn flip(self) -> Cmp {
        match self {
            Cmp::Lt => Cmp::Gt,
            Cmp::Le => Cmp::Ge,
            Cmp::Gt => Cmp::Lt,
            Cmp::Ge => Cmp::Le,
            Cmp::Eq => Cmp::Eq,
            Cmp::Ne => Cmp::Ne,
        }
    }

    pub fn holds(self, lhs: i64, rhs: i64) -> bool {
        match self {
            Cmp::Lt => lhs < rhs,
            Cmp::Le => lhs <= rhs,
            Cmp::Gt => lhs > rhs,
            Cmp::Ge => lhs >= rhs,
            Cmp::Eq => lhs == rhs,
            Cmp::Ne => lhs != rhs,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Cmp::Lt => "<",
            Cmp::Le => "≤",
            Cmp::Gt => ">",
            Cmp::Ge => "≥",
            Cmp::Eq => "=",
            Cmp::Ne => "≠",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PathAtom {
    Interval {
        var: String,
        op: Cmp,
        val: i64,
    },
    FreeBool {
        op: String,
        key: String,
        expected: bool,
    },
    Literal(bool),
    Opaque,
}

impl PathAtom {
    fn negated(&self) -> PathAtom {
        match self {
            PathAtom::Interval { var, op, val } => PathAtom::Interval {
                var: var.clone(),
                op: op.negate(),
                val: *val,
            },
            PathAtom::FreeBool { op, key, expected } => PathAtom::FreeBool {
                op: op.clone(),
                key: key.clone(),
                expected: !expected,
            },
            PathAtom::Literal(b) => PathAtom::Literal(!b),
            PathAtom::Opaque => PathAtom::Opaque,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PathRecord {
    pub id: usize,
    pub atoms: Vec<PathAtom>,
    pub result: SymVal,
    pub trace: Vec<String>,
    pub vars: Vec<(String, SymVal)>,
    pub opaque: bool,
    pub line: u32,
}

#[derive(Debug, Clone)]
pub struct Counterexample {
    pub assignments: Vec<(String, i64)>,
    pub path_id: usize,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub enum OfflineVerdict {
    Checked {
        cases: usize,
    },
    Unproved {
        counterexample: Option<Counterexample>,
    },
    Unverified {
        reason: String,
    },
}

pub fn execute(fn_plan: &FnPlan) -> Vec<PathRecord> {
    let mut paths = Vec::new();
    let mut state: HashMap<String, SymVal> = fn_plan
        .params
        .iter()
        .map(|p| (p.name.clone(), SymVal::Param(p.name.clone())))
        .collect();
    exec_steps(
        &fn_plan.steps,
        &mut state,
        Vec::new(),
        Vec::new(),
        false,
        0,
        &mut paths,
    );
    for (i, p) in paths.iter_mut().enumerate() {
        p.id = i;
    }
    paths
}

fn exec_steps(
    steps: &[Step],
    state: &mut HashMap<String, SymVal>,
    atoms: Vec<PathAtom>,
    trace: Vec<String>,
    opaque: bool,
    line: u32,
    out: &mut Vec<PathRecord>,
) {
    let Some((step, rest)) = steps.split_first() else {
        out.push(PathRecord {
            id: usize::MAX,
            atoms,
            result: SymVal::Unknown,
            trace,
            vars: state.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            opaque,
            line,
        });
        return;
    };
    match step {
        Step::Bind { var, expr, line: l } => {
            let (val, trace2, opq) = eval_expr(expr, state, trace, opaque);
            let saved = state.insert(var.clone(), val);
            exec_steps(rest, state, atoms, trace2, opq, *l, out);
            match saved {
                Some(v) => {
                    state.insert(var.clone(), v);
                }
                None => {
                    state.remove(var);
                }
            }
        }
        Step::Return { expr, line: l } => {
            let (val, trace2, opq) = eval_expr(expr, state, trace, opaque);
            out.push(PathRecord {
                id: usize::MAX,
                atoms,
                result: val,
                trace: trace2,
                vars: state.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                opaque: opq,
                line: *l,
            });
        }
        Step::If {
            cond,
            then,
            otherwise,
            line: l,
        } => {
            let (atom, cond_opaque) = cond_atom(cond, state);
            let mut atoms_then = atoms.clone();
            atoms_then.push(atom.clone());
            let mut then_full = then.clone();
            then_full.extend(rest.iter().cloned());
            let mut then_state = state.clone();
            exec_steps(
                &then_full,
                &mut then_state,
                atoms_then,
                trace.clone(),
                opaque || cond_opaque,
                *l,
                out,
            );
            let mut atoms_else = atoms;
            atoms_else.push(atom.negated());
            let mut else_full = otherwise.clone();
            else_full.extend(rest.iter().cloned());
            let mut else_state = state.clone();
            exec_steps(
                &else_full,
                &mut else_state,
                atoms_else,
                trace,
                opaque || cond_opaque,
                *l,
                out,
            );
        }
        Step::Trace { op, .. } => {
            let mut trace2 = trace;
            trace2.push(op_display(op));
            exec_steps(rest, state, atoms, trace2, opaque, line, out);
        }
    }
}

fn op_display(id: &str) -> String {
    id.strip_prefix("调用:").unwrap_or(id).to_string()
}

fn cond_atom(cond: &PureExpr, state: &HashMap<String, SymVal>) -> (PathAtom, bool) {
    match cond {
        PureExpr::Bool(b) => (PathAtom::Literal(*b), false),
        PureExpr::Bin {
            operator,
            left,
            right,
        } => {
            if let Some(atom) = interval_atom(operator, left, right, state) {
                return (atom, false);
            }
            if let Some(atom) = free_bool_atom(operator, left, right, state) {
                return (atom, false);
            }
            (PathAtom::Opaque, true)
        }
        PureExpr::Un {
            operator: UnOp::Not,
            expr,
        } => {
            let (atom, opq) = cond_atom(expr, state);
            (atom.negated(), opq)
        }
        PureExpr::Access { base, key } => {
            if let PureExpr::Var(v) = base.as_ref() {
                if let Some(SymVal::OpResult(op)) = state.get(v) {
                    return (
                        PathAtom::FreeBool {
                            op: op.clone(),
                            key: key.clone(),
                            expected: true,
                        },
                        false,
                    );
                }
                if let Some(SymVal::Struct { fields, .. }) = state.get(v) {
                    if let Some((_, SymVal::Bool(b))) = fields.iter().find(|(k, _)| k == key) {
                        return (PathAtom::Literal(*b), false);
                    }
                }
            }
            (PathAtom::Opaque, true)
        }
        PureExpr::Var(v) => match state.get(v) {
            Some(SymVal::Bool(b)) => (PathAtom::Literal(*b), false),
            _ => (PathAtom::Opaque, true),
        },
        _ => (PathAtom::Opaque, true),
    }
}

fn interval_atom(
    operator: &BinOp,
    left: &PureExpr,
    right: &PureExpr,
    state: &HashMap<String, SymVal>,
) -> Option<PathAtom> {
    let op = cmp_of(operator)?;
    match (left, right) {
        (PureExpr::Var(v), PureExpr::Int(c)) => match state.get(v) {
            Some(SymVal::Param(_)) | None => Some(PathAtom::Interval {
                var: v.clone(),
                op,
                val: *c,
            }),
            _ => None,
        },
        (PureExpr::Int(c), PureExpr::Var(v)) => match state.get(v) {
            Some(SymVal::Param(_)) | None => Some(PathAtom::Interval {
                var: v.clone(),
                op: op.flip(),
                val: *c,
            }),
            _ => None,
        },
        _ => None,
    }
}

fn free_bool_atom(
    operator: &BinOp,
    left: &PureExpr,
    right: &PureExpr,
    state: &HashMap<String, SymVal>,
) -> Option<PathAtom> {
    let expected = match operator {
        BinOp::Eq => true,
        BinOp::Ne => false,
        _ => return None,
    };
    let (base, key, lit) = match (left, right) {
        (PureExpr::Access { base, key }, PureExpr::Bool(v)) => (base.as_ref(), key, *v == expected),
        (PureExpr::Bool(v), PureExpr::Access { base, key }) => (base.as_ref(), key, *v == expected),
        _ => return None,
    };
    if let PureExpr::Var(v) = base {
        if let Some(SymVal::OpResult(op)) = state.get(v) {
            return Some(PathAtom::FreeBool {
                op: op.clone(),
                key: key.clone(),
                expected: lit,
            });
        }
    }
    None
}

fn cmp_of(op: &BinOp) -> Option<Cmp> {
    match op {
        BinOp::Lt => Some(Cmp::Lt),
        BinOp::Le => Some(Cmp::Le),
        BinOp::Gt => Some(Cmp::Gt),
        BinOp::Ge => Some(Cmp::Ge),
        BinOp::Eq => Some(Cmp::Eq),
        BinOp::Ne => Some(Cmp::Ne),
        _ => None,
    }
}

fn eval_expr(
    expr: &Expr,
    state: &HashMap<String, SymVal>,
    mut trace: Vec<String>,
    opaque: bool,
) -> (SymVal, Vec<String>, bool) {
    match expr {
        Expr::Pure(pure) => {
            let val = eval_pure(pure, state);
            (val, trace, opaque)
        }
        Expr::Op { id, .. } => {
            trace.push(op_display(id));
            (SymVal::OpResult(op_display(id)), trace, opaque)
        }
        Expr::ResultOk { value } => (
            SymVal::Struct {
                ctor: "result.ok".into(),
                fields: vec![
                    ("ok".into(), SymVal::Bool(true)),
                    ("value".into(), eval_pure(value, state)),
                    ("error".into(), SymVal::None),
                ],
            },
            trace,
            opaque,
        ),
        Expr::ResultError {
            code,
            message,
            operation,
        } => (
            SymVal::Struct {
                ctor: "result.error".into(),
                fields: vec![
                    ("ok".into(), SymVal::Bool(false)),
                    ("value".into(), SymVal::None),
                    (
                        "error".into(),
                        SymVal::Struct {
                            ctor: "error".into(),
                            fields: vec![
                                ("code".into(), eval_pure(code, state)),
                                ("message".into(), eval_pure(message, state)),
                                ("operation".into(), eval_pure(operation, state)),
                            ],
                        },
                    ),
                ],
            },
            trace,
            opaque,
        ),
        Expr::ResultValueOr { result, default } => {
            let r = eval_pure(result, state);
            let d = eval_pure(default, state);
            let v = match r {
                SymVal::Struct { fields, .. } => match fields.iter().find(|(k, _)| k == "ok") {
                    Some((_, SymVal::Bool(true))) => fields
                        .iter()
                        .find(|(k, _)| k == "value")
                        .map(|(_, v)| v.clone())
                        .unwrap_or(d),
                    Some((_, SymVal::Bool(false))) => d,
                    _ => SymVal::Unknown,
                },
                _ => SymVal::Unknown,
            };
            (v, trace, opaque)
        }
        Expr::CoreOk { value } => (
            SymVal::Struct {
                ctor: "core.ok".into(),
                fields: vec![
                    ("ok".into(), SymVal::Bool(true)),
                    ("value".into(), eval_pure(value, state)),
                ],
            },
            trace,
            opaque,
        ),
        Expr::CoreError { code, message } => (
            SymVal::Struct {
                ctor: "core.error".into(),
                fields: vec![
                    ("ok".into(), SymVal::Bool(false)),
                    ("code".into(), eval_pure(code, state)),
                    ("message".into(), eval_pure(message, state)),
                ],
            },
            trace,
            opaque,
        ),
    }
}

fn eval_pure(pure: &PureExpr, state: &HashMap<String, SymVal>) -> SymVal {
    match pure {
        PureExpr::Int(i) => SymVal::Int(*i),
        PureExpr::Num(n) => SymVal::Num(*n),
        PureExpr::Bool(b) => SymVal::Bool(*b),
        PureExpr::Text(s) => SymVal::Text(s.clone()),
        PureExpr::None => SymVal::None,
        PureExpr::Var(name) => state
            .get(name)
            .cloned()
            .unwrap_or_else(|| SymVal::Param(name.clone())),
        PureExpr::List(items) => SymVal::List(items.iter().map(|i| eval_pure(i, state)).collect()),
        PureExpr::Map(entries) => SymVal::Struct {
            ctor: "map".into(),
            fields: entries
                .iter()
                .map(|(k, v)| (k.clone(), eval_pure(v, state)))
                .collect(),
        },
        PureExpr::Access { base, key } => match eval_pure(base, state) {
            SymVal::Struct { fields, .. } => fields
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
                .unwrap_or(SymVal::None),
            _ => SymVal::Unknown,
        },
        PureExpr::Index { base, index } => {
            match (eval_pure(base, state), eval_pure(index, state)) {
                (SymVal::List(xs), SymVal::Int(i)) if i >= 0 => {
                    xs.get(i as usize).cloned().unwrap_or(SymVal::None)
                }
                _ => SymVal::Unknown,
            }
        }
        PureExpr::Len(inner) => match eval_pure(inner, state) {
            SymVal::List(xs) => SymVal::Int(xs.len() as i64),
            _ => SymVal::Unknown,
        },
        PureExpr::Interp(parts) => {
            let mut out = String::new();
            for part in parts {
                match part {
                    InterpPart::Lit(s) => out.push_str(s),
                    InterpPart::Var(v) => match state.get(v) {
                        Some(SymVal::Text(s)) => out.push_str(s),
                        Some(SymVal::Int(i)) => out.push_str(&i.to_string()),
                        _ => return SymVal::Unknown,
                    },
                }
            }
            SymVal::Text(out)
        }
        PureExpr::Ctor { name, args } => {
            let vals: Vec<SymVal> = args.iter().map(|a| eval_pure(a, state)).collect();
            match (name.as_str(), vals.as_slice()) {
                ("result.ok", [v]) => SymVal::Struct {
                    ctor: "result.ok".into(),
                    fields: vec![
                        ("ok".into(), SymVal::Bool(true)),
                        ("value".into(), v.clone()),
                        ("error".into(), SymVal::None),
                    ],
                },
                ("result.error", [c, m, o]) => SymVal::Struct {
                    ctor: "result.error".into(),
                    fields: vec![
                        ("ok".into(), SymVal::Bool(false)),
                        ("value".into(), SymVal::None),
                        (
                            "error".into(),
                            SymVal::Struct {
                                ctor: "error".into(),
                                fields: vec![
                                    ("code".into(), c.clone()),
                                    ("message".into(), m.clone()),
                                    ("operation".into(), o.clone()),
                                ],
                            },
                        ),
                    ],
                },
                ("result.value_or", [SymVal::Struct { fields, .. }, d]) => {
                    match fields.iter().find(|(k, _)| k == "ok") {
                        Some((_, SymVal::Bool(true))) => fields
                            .iter()
                            .find(|(k, _)| k == "value")
                            .map(|(_, v)| v.clone())
                            .unwrap_or_else(|| d.clone()),
                        Some((_, SymVal::Bool(false))) => d.clone(),
                        _ => SymVal::Unknown,
                    }
                }
                ("core.ok", [v]) => SymVal::Struct {
                    ctor: "core.ok".into(),
                    fields: vec![
                        ("ok".into(), SymVal::Bool(true)),
                        ("value".into(), v.clone()),
                    ],
                },
                ("core.error", [c, m]) => SymVal::Struct {
                    ctor: "core.error".into(),
                    fields: vec![
                        ("ok".into(), SymVal::Bool(false)),
                        ("code".into(), c.clone()),
                        ("message".into(), m.clone()),
                    ],
                },
                _ => SymVal::Unknown,
            }
        }
        PureExpr::Un { operator, expr } => match (operator, eval_pure(expr, state)) {
            (UnOp::Not, SymVal::Bool(b)) => SymVal::Bool(!b),
            (UnOp::Neg, SymVal::Int(i)) => SymVal::Int(i.wrapping_neg()),
            _ => SymVal::Unknown,
        },
        PureExpr::Bin {
            operator,
            left,
            right,
        } => {
            let l = eval_pure(left, state);
            let r = eval_pure(right, state);
            match (operator, l, r) {
                (BinOp::Add, SymVal::Int(a), SymVal::Int(b)) => SymVal::Int(a.wrapping_add(b)),
                (BinOp::Sub, SymVal::Int(a), SymVal::Int(b)) => SymVal::Int(a.wrapping_sub(b)),
                (BinOp::Mul, SymVal::Int(a), SymVal::Int(b)) => SymVal::Int(a.wrapping_mul(b)),
                (BinOp::Div, SymVal::Int(a), SymVal::Int(b)) if b != 0 => SymVal::Int(a / b),
                (BinOp::Mod, SymVal::Int(a), SymVal::Int(b)) if b != 0 => SymVal::Int(a % b),
                (BinOp::Add, SymVal::Text(a), SymVal::Text(b)) => SymVal::Text(a + &b),
                (BinOp::Eq, SymVal::Int(a), SymVal::Int(b)) => SymVal::Bool(a == b),
                (BinOp::Eq, SymVal::Bool(a), SymVal::Bool(b)) => SymVal::Bool(a == b),
                (BinOp::Eq, SymVal::Text(a), SymVal::Text(b)) => SymVal::Bool(a == b),
                (BinOp::Ne, SymVal::Int(a), SymVal::Int(b)) => SymVal::Bool(a != b),
                (BinOp::Ne, SymVal::Bool(a), SymVal::Bool(b)) => SymVal::Bool(a != b),
                (BinOp::Ne, SymVal::Text(a), SymVal::Text(b)) => SymVal::Bool(a != b),
                (BinOp::Lt, SymVal::Int(a), SymVal::Int(b)) => SymVal::Bool(a < b),
                (BinOp::Le, SymVal::Int(a), SymVal::Int(b)) => SymVal::Bool(a <= b),
                (BinOp::Gt, SymVal::Int(a), SymVal::Int(b)) => SymVal::Bool(a > b),
                (BinOp::Ge, SymVal::Int(a), SymVal::Int(b)) => SymVal::Bool(a >= b),
                (BinOp::And, SymVal::Bool(a), SymVal::Bool(b)) => SymVal::Bool(a && b),
                (BinOp::Or, SymVal::Bool(a), SymVal::Bool(b)) => SymVal::Bool(a || b),
                _ => SymVal::Unknown,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Premise & conclusion checking
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum PremiseAtom {
    Interval {
        var: String,
        op: Cmp,
        val: i64,
    },
    FreeBool {
        op: String,
        key: String,
        expected: bool,
    },
    Literal(bool),
    Opaque,
}

#[derive(Debug, Clone)]
pub enum Conclusion {
    FieldBool {
        subject: String,
        fields: Vec<String>,
        expected: bool,
    },
    TraceContains {
        item: String,
        expected: bool,
    },
    TraceLen {
        op: Cmp,
        val: i64,
    },
    TraceIndex {
        index: usize,
        op: Cmp,
        item: String,
    },
    ParamInterval {
        var: String,
        op: Cmp,
        val: i64,
    },
    Not(Box<Conclusion>),
    And(Box<Conclusion>, Box<Conclusion>),
    Or(Box<Conclusion>, Box<Conclusion>),
    Opaque(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Truth {
    True,
    False,
    Unknown,
}

impl Truth {
    fn invert(self) -> Truth {
        match self {
            Truth::True => Truth::False,
            Truth::False => Truth::True,
            Truth::Unknown => Truth::Unknown,
        }
    }
}

pub fn check_claim(
    paths: &[PathRecord],
    premise_text: Option<&str>,
    conclusion_text: &str,
) -> OfflineVerdict {
    let premise = match premise_text {
        None => None,
        Some(text) if text.trim().is_empty() => None,
        Some(text) => match parse_premise(text) {
            Some(PremiseAtom::Opaque) | None => {
                return OfflineVerdict::Unverified {
                    reason: format!("premise outside offline fragment: `{text}`"),
                };
            }
            Some(atom) => Some(atom),
        },
    };
    let conclusion = parse_conclusion(conclusion_text);
    if matches!(conclusion, Conclusion::Opaque(_)) {
        return OfflineVerdict::Unverified {
            reason: format!("conclusion outside offline fragment: `{conclusion_text}`"),
        };
    }

    let mut checked_cases = 0usize;
    let mut unknown_reason: Option<String> = None;

    for path in paths {
        if path.opaque || path.atoms.iter().any(|a| matches!(a, PathAtom::Opaque)) {
            unknown_reason.get_or_insert_with(|| "path condition outside offline fragment".into());
            continue;
        }
        let intervals = intervals_of(path, premise.as_ref());
        let free_bools = free_bools_of(path, premise.as_ref());

        // Check literal false premise or contradictory intervals/free bools.
        if matches!(premise, Some(PremiseAtom::Literal(false)))
            || path
                .atoms
                .iter()
                .any(|a| matches!(a, PathAtom::Literal(false)))
        {
            continue;
        }
        if !intervals_satisfiable(&intervals) || !free_bools_satisfiable(&free_bools) {
            continue;
        }
        checked_cases += 1;
        match eval_conclusion(&conclusion, path, &intervals, &free_bools) {
            Truth::True => {}
            Truth::False => {
                let witness = find_witness(&intervals, path.id, conclusion_text);
                return OfflineVerdict::Unproved {
                    counterexample: witness,
                };
            }
            Truth::Unknown => {
                unknown_reason.get_or_insert_with(|| "conclusion cannot be decided offline".into());
            }
        }
    }

    if let Some(reason) = unknown_reason {
        OfflineVerdict::Unverified { reason }
    } else {
        OfflineVerdict::Checked {
            cases: checked_cases,
        }
    }
}

fn parse_premise(text: &str) -> Option<PremiseAtom> {
    let toks = tokenize_claim(text).ok()?;
    let (_, ast) = parse_claim_expr(&toks).ok()?;
    match ast {
        ClaimAst::Lit(CTok::Bool(b)) => Some(PremiseAtom::Literal(b)),
        ClaimAst::Bin { op, left, right } => {
            let cmp = cmp_from_str(op)?;
            match (left.as_ref(), right.as_ref()) {
                (ClaimAst::Var(v), ClaimAst::Lit(CTok::Int(c))) if !v.contains('.') => {
                    Some(PremiseAtom::Interval {
                        var: v.clone(),
                        op: cmp,
                        val: *c,
                    })
                }
                (ClaimAst::Lit(CTok::Int(c)), ClaimAst::Var(v)) if !v.contains('.') => {
                    Some(PremiseAtom::Interval {
                        var: v.clone(),
                        op: cmp.flip(),
                        val: *c,
                    })
                }
                _ => Some(PremiseAtom::Opaque),
            }
        }
        _ => Some(PremiseAtom::Opaque),
    }
}

fn parse_conclusion(text: &str) -> Conclusion {
    let toks = match tokenize_claim(text) {
        Ok(t) => t,
        Err(e) => return Conclusion::Opaque(e),
    };
    let (_, ast) = match parse_claim_expr(&toks) {
        Ok(x) => x,
        Err(e) => return Conclusion::Opaque(e),
    };
    conclusion_of(&ast)
}

fn conclusion_of(ast: &ClaimAst) -> Conclusion {
    match ast {
        ClaimAst::Bin { op, left, right } => match *op {
            "且" => Conclusion::And(
                Box::new(conclusion_of(left)),
                Box::new(conclusion_of(right)),
            ),
            "或" => Conclusion::Or(
                Box::new(conclusion_of(left)),
                Box::new(conclusion_of(right)),
            ),
            _ => {
                if let Some(c) = field_bool(op, left, right) {
                    return c;
                }
                if let Some(c) = trace_conclusion(op, left, right) {
                    return c;
                }
                if let Some(c) = param_interval(op, left, right) {
                    return c;
                }
                Conclusion::Opaque(format!("undecidable comparison {op}"))
            }
        },
        ClaimAst::Un { op: "非", expr } => Conclusion::Not(Box::new(conclusion_of(expr))),
        ClaimAst::Call { name, args } if name == "包含" && args.len() == 2 => {
            if matches!(args.first(), Some(ClaimAst::Var(v)) if v == "轨迹") {
                if let ClaimAst::Lit(CTok::Text(s)) = &args[1] {
                    return Conclusion::TraceContains {
                        item: s.clone(),
                        expected: true,
                    };
                }
            }
            Conclusion::Opaque("包含 only supports trace with text literal".into())
        }
        _ => Conclusion::Opaque("conclusion shape outside offline fragment".into()),
    }
}

fn field_bool(op: &str, left: &ClaimAst, right: &ClaimAst) -> Option<Conclusion> {
    let expected = match (op, right) {
        ("=", ClaimAst::Lit(CTok::Bool(b))) => *b,
        ("≠", ClaimAst::Lit(CTok::Bool(b))) => !*b,
        _ => return None,
    };
    let ClaimAst::Var(v) = left else {
        return None;
    };
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() < 2 {
        return None;
    }
    Some(Conclusion::FieldBool {
        subject: parts[0].to_string(),
        fields: parts[1..].iter().map(|s| (*s).to_string()).collect(),
        expected,
    })
}

fn trace_conclusion(op: &str, left: &ClaimAst, right: &ClaimAst) -> Option<Conclusion> {
    match left {
        ClaimAst::Call { name, args }
            if name == "包含"
                && args.len() == 2
                && matches!(&args[0], ClaimAst::Var(v) if v == "轨迹") =>
        {
            let ClaimAst::Lit(CTok::Text(item)) = &args[1] else {
                return None;
            };
            let expected = match (op, right) {
                ("=", ClaimAst::Lit(CTok::Bool(b))) => *b,
                ("≠", ClaimAst::Lit(CTok::Bool(b))) => !*b,
                _ => return None,
            };
            Some(Conclusion::TraceContains {
                item: item.clone(),
                expected,
            })
        }
        ClaimAst::Call { name, args }
            if name == "长度"
                && args.len() == 1
                && matches!(&args[0], ClaimAst::Var(v) if v == "轨迹") =>
        {
            let cmp = cmp_from_str(op)?;
            let ClaimAst::Lit(CTok::Int(val)) = right else {
                return None;
            };
            Some(Conclusion::TraceLen { op: cmp, val: *val })
        }
        ClaimAst::Call { name, args }
            if name == "下标"
                && args.len() == 2
                && matches!(&args[0], ClaimAst::Var(v) if v == "轨迹") =>
        {
            let ClaimAst::Lit(CTok::Int(idx)) = &args[1] else {
                return None;
            };
            if *idx < 0 {
                return None;
            }
            let cmp = match op {
                "=" => Cmp::Eq,
                "≠" => Cmp::Ne,
                _ => return None,
            };
            let ClaimAst::Lit(CTok::Text(item)) = right else {
                return None;
            };
            Some(Conclusion::TraceIndex {
                index: *idx as usize,
                op: cmp,
                item: item.clone(),
            })
        }
        _ => None,
    }
}

fn param_interval(op: &str, left: &ClaimAst, right: &ClaimAst) -> Option<Conclusion> {
    let cmp = cmp_from_str(op)?;
    match (left, right) {
        (ClaimAst::Var(v), ClaimAst::Lit(CTok::Int(c))) if !v.contains('.') => {
            Some(Conclusion::ParamInterval {
                var: v.clone(),
                op: cmp,
                val: *c,
            })
        }
        (ClaimAst::Lit(CTok::Int(c)), ClaimAst::Var(v)) if !v.contains('.') => {
            Some(Conclusion::ParamInterval {
                var: v.clone(),
                op: cmp.flip(),
                val: *c,
            })
        }
        _ => None,
    }
}

fn cmp_from_str(op: &str) -> Option<Cmp> {
    match op {
        "<" => Some(Cmp::Lt),
        "≤" => Some(Cmp::Le),
        ">" => Some(Cmp::Gt),
        "≥" => Some(Cmp::Ge),
        "=" => Some(Cmp::Eq),
        "≠" => Some(Cmp::Ne),
        _ => None,
    }
}

fn intervals_of(path: &PathRecord, premise: Option<&PremiseAtom>) -> Vec<(String, Cmp, i64)> {
    let mut out = Vec::new();
    for atom in &path.atoms {
        if let PathAtom::Interval { var, op, val } = atom {
            out.push((var.clone(), *op, *val));
        }
    }
    if let Some(PremiseAtom::Interval { var, op, val }) = premise {
        out.push((var.clone(), *op, *val));
    }
    out
}

fn free_bools_of(path: &PathRecord, premise: Option<&PremiseAtom>) -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    for atom in &path.atoms {
        if let PathAtom::FreeBool { op, key, expected } = atom {
            out.push((op.clone(), key.clone(), *expected));
        }
    }
    if let Some(PremiseAtom::FreeBool { op, key, expected }) = premise {
        out.push((op.clone(), key.clone(), *expected));
    }
    out
}

fn intervals_satisfiable(intervals: &[(String, Cmp, i64)]) -> bool {
    let mut vars: Vec<&str> = intervals.iter().map(|(v, _, _)| v.as_str()).collect();
    vars.sort();
    vars.dedup();
    for var in vars {
        let mut lo: Option<i128> = None;
        let mut hi: Option<i128> = None;
        let mut eq: Option<i128> = None;
        let mut ne: Vec<i128> = Vec::new();
        for (v, op, val) in intervals {
            if v != var {
                continue;
            }
            let val = *val as i128;
            match op {
                Cmp::Gt => lo = Some(lo.map_or(val + 1, |l| l.max(val + 1))),
                Cmp::Ge => lo = Some(lo.map_or(val, |l| l.max(val))),
                Cmp::Lt => hi = Some(hi.map_or(val - 1, |h| h.min(val - 1))),
                Cmp::Le => hi = Some(hi.map_or(val, |h| h.min(val))),
                Cmp::Eq => {
                    if let Some(prev) = eq {
                        if prev != val {
                            return false;
                        }
                    }
                    eq = Some(val);
                    lo = Some(lo.map_or(val, |l| l.max(val)));
                    hi = Some(hi.map_or(val, |h| h.min(val)));
                }
                Cmp::Ne => ne.push(val),
            }
        }
        if let (Some(l), Some(h)) = (lo, hi) {
            if l > h {
                return false;
            }
            if l == h && ne.contains(&l) {
                return false;
            }
        }
        if let Some(e) = eq {
            if ne.contains(&e) {
                return false;
            }
        }
    }
    true
}

fn free_bools_satisfiable(free_bools: &[(String, String, bool)]) -> bool {
    for (i, (op, key, val)) in free_bools.iter().enumerate() {
        for (op2, key2, val2) in &free_bools[i + 1..] {
            if op == op2 && key == key2 && val != val2 {
                return false;
            }
        }
    }
    true
}

fn eval_conclusion(
    conclusion: &Conclusion,
    path: &PathRecord,
    intervals: &[(String, Cmp, i64)],
    free_bools: &[(String, String, bool)],
) -> Truth {
    let lookup = |subject: &str| -> Option<SymVal> {
        if subject == "结果" {
            Some(path.result.clone())
        } else {
            path.vars
                .iter()
                .find(|(k, _)| k == subject)
                .map(|(_, v)| v.clone())
        }
    };
    match conclusion {
        Conclusion::FieldBool {
            subject,
            fields,
            expected,
        } => {
            let Some(mut cur) = lookup(subject) else {
                return Truth::Unknown;
            };
            for (idx, field) in fields.iter().enumerate() {
                match cur {
                    SymVal::Struct {
                        fields: entries, ..
                    } => match entries.iter().find(|(k, _)| k == field) {
                        Some((_, v)) => cur = v.clone(),
                        None => return Truth::Unknown,
                    },
                    SymVal::OpResult(op) if idx + 1 == fields.len() => {
                        return match free_bools.iter().find(|(o, k, _)| o == &op && k == field) {
                            Some((_, _, v)) => {
                                if *v == *expected {
                                    Truth::True
                                } else {
                                    Truth::False
                                }
                            }
                            None => Truth::Unknown,
                        };
                    }
                    _ => return Truth::Unknown,
                }
            }
            match cur {
                SymVal::Bool(b) => {
                    if b == *expected {
                        Truth::True
                    } else {
                        Truth::False
                    }
                }
                _ => Truth::Unknown,
            }
        }
        Conclusion::TraceContains { item, expected } => {
            let has = path.trace.iter().any(|op| op == item);
            if has == *expected {
                Truth::True
            } else {
                Truth::False
            }
        }
        Conclusion::TraceLen { op, val } => {
            if op.holds(path.trace.len() as i64, *val) {
                Truth::True
            } else {
                Truth::False
            }
        }
        Conclusion::TraceIndex { index, op, item } => {
            let actual = path.trace.get(*index).map(String::as_str).unwrap_or("");
            let matches = actual == item;
            let holds = match op {
                Cmp::Eq => matches,
                Cmp::Ne => !matches,
                _ => return Truth::Unknown,
            };
            if holds {
                Truth::True
            } else {
                Truth::False
            }
        }
        Conclusion::ParamInterval { var, op, val } => interval_entailed(intervals, var, *op, *val),
        Conclusion::Not(inner) => eval_conclusion(inner, path, intervals, free_bools).invert(),
        Conclusion::And(a, b) => {
            match (
                eval_conclusion(a, path, intervals, free_bools),
                eval_conclusion(b, path, intervals, free_bools),
            ) {
                (Truth::False, _) | (_, Truth::False) => Truth::False,
                (Truth::True, Truth::True) => Truth::True,
                _ => Truth::Unknown,
            }
        }
        Conclusion::Or(a, b) => {
            match (
                eval_conclusion(a, path, intervals, free_bools),
                eval_conclusion(b, path, intervals, free_bools),
            ) {
                (Truth::True, _) | (_, Truth::True) => Truth::True,
                (Truth::False, Truth::False) => Truth::False,
                _ => Truth::Unknown,
            }
        }
        Conclusion::Opaque(_) => Truth::Unknown,
    }
}

/// Strictly conservative interval entailment for monotonicity with Lean:
/// - Exact same-atom match (`var op val` in path/premise) => `Truth::True`
/// - Every point in the satisfiable interval violates `var op val` => `Truth::False`
/// - Otherwise `Truth::Unknown` (let Lean `omega` decide, never risk divergence).
fn interval_entailed(intervals: &[(String, Cmp, i64)], var: &str, op: Cmp, val: i64) -> Truth {
    if intervals
        .iter()
        .any(|(v, o, c)| v == var && *o == op && *c == val)
    {
        return Truth::True;
    }
    let mut violated = intervals.to_vec();
    violated.push((var.to_string(), op, val));
    if !intervals_satisfiable(&violated) {
        return Truth::False;
    }
    Truth::Unknown
}

fn find_witness(
    intervals: &[(String, Cmp, i64)],
    path_id: usize,
    conclusion_text: &str,
) -> Option<Counterexample> {
    let mut vars: Vec<&str> = intervals.iter().map(|(v, _, _)| v.as_str()).collect();
    vars.sort();
    vars.dedup();
    let mut assignments = Vec::new();
    for var in vars {
        let mut lo: Option<i128> = None;
        let mut hi: Option<i128> = None;
        let mut ne: Vec<i128> = Vec::new();
        for (v, op, val) in intervals {
            if v != var {
                continue;
            }
            let val = *val as i128;
            match op {
                Cmp::Gt => lo = Some(lo.map_or(val + 1, |l| l.max(val + 1))),
                Cmp::Ge => lo = Some(lo.map_or(val, |l| l.max(val))),
                Cmp::Lt => hi = Some(hi.map_or(val - 1, |h| h.min(val - 1))),
                Cmp::Le => hi = Some(hi.map_or(val, |h| h.min(val))),
                Cmp::Eq => {
                    lo = Some(val);
                    hi = Some(val);
                }
                Cmp::Ne => ne.push(val),
            }
        }
        let mut chosen = lo.or(hi).unwrap_or(0);
        while ne.contains(&chosen) {
            chosen += 1;
        }
        if let Ok(v) = i64::try_from(chosen) {
            assignments.push((var.to_string(), v));
        }
    }
    Some(Counterexample {
        assignments,
        path_id,
        detail: format!("path #{path_id} violates `{conclusion_text}`"),
    })
}
