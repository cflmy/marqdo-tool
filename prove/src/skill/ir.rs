//! Plan IR for the migrated 2.9+ SKILL control-plane proof pipeline.
//!
//! Deterministic, timestamp-free, serializable representation consumed by
//! offline symbolic execution, Lean 4 code emission, caching and modular
//! composition.

use serde::Serialize;

/// IR schema version (included in cache keys; bump on breaking IR changes).
pub const SCHEMA: u32 = 1;

/// Contract type projected into Plan IR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlanTy {
    Int,
    Num,
    Bool,
    Text,
    List,
    Map,
    Result,
    Any,
    Object(String),
}

impl PlanTy {
    pub fn name(&self) -> String {
        match self {
            PlanTy::Int => "int".into(),
            PlanTy::Num => "num".into(),
            PlanTy::Bool => "bool".into(),
            PlanTy::Text => "text".into(),
            PlanTy::List => "list".into(),
            PlanTy::Map => "map".into(),
            PlanTy::Result => "result".into(),
            PlanTy::Any => "any".into(),
            PlanTy::Object(n) => n.clone(),
        }
    }

    pub fn from_annotation(raw: Option<&str>) -> PlanTy {
        let Some(text) = raw.map(str::trim) else {
            return PlanTy::Any;
        };
        match text.to_ascii_lowercase().as_str() {
            "int" | "integer" | "整数" => PlanTy::Int,
            "num" | "number" | "float" | "数字" | "浮点" => PlanTy::Num,
            "bool" | "boolean" | "布尔" => PlanTy::Bool,
            "str" | "string" | "text" | "文本" => PlanTy::Text,
            "list" | "array" | "列表" => PlanTy::List,
            "map" | "record" | "dict" | "映射" => PlanTy::Map,
            "result" | "结果" => PlanTy::Result,
            "any" | "" => PlanTy::Any,
            _ => PlanTy::Object(text.to_string()),
        }
    }
}

/// Binary operators in the pure fragment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    pub fn from_analysis(op: &str) -> Option<BinOp> {
        match op {
            "add" => Some(BinOp::Add),
            "sub" => Some(BinOp::Sub),
            "mul" => Some(BinOp::Mul),
            "div" => Some(BinOp::Div),
            "mod" | "rem" => Some(BinOp::Mod),
            "eq" => Some(BinOp::Eq),
            "ne" => Some(BinOp::Ne),
            "lt" => Some(BinOp::Lt),
            "le" => Some(BinOp::Le),
            "gt" => Some(BinOp::Gt),
            "ge" => Some(BinOp::Ge),
            "and" => Some(BinOp::And),
            "or" => Some(BinOp::Or),
            _ => None,
        }
    }
}

/// Unary operators in the pure fragment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnOp {
    Not,
    Neg,
}

/// String interpolation part.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum InterpPart {
    Lit(String),
    Var(String),
}

/// Pure expression translatable directly to Lean `Val` / `Bool` terms.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum PureExpr {
    Int(i64),
    Num(f64),
    Bool(bool),
    Text(String),
    None,
    Var(String),
    Bin {
        operator: BinOp,
        left: Box<PureExpr>,
        right: Box<PureExpr>,
    },
    Un {
        operator: UnOp,
        expr: Box<PureExpr>,
    },
    Access {
        base: Box<PureExpr>,
        key: String,
    },
    Index {
        base: Box<PureExpr>,
        index: Box<PureExpr>,
    },
    Len(Box<PureExpr>),
    Interp(Vec<InterpPart>),
    List(Vec<PureExpr>),
    Map(Vec<(String, PureExpr)>),
    Ctor {
        name: String,
        args: Vec<PureExpr>,
    },
}

/// Possibly effectful expression lowered for one statement RHS.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Expr {
    Pure(PureExpr),
    Op {
        id: String,
        args: Vec<PureExpr>,
    },
    ResultOk {
        value: PureExpr,
    },
    ResultError {
        code: PureExpr,
        message: PureExpr,
        operation: PureExpr,
    },
    ResultValueOr {
        result: PureExpr,
        default: PureExpr,
    },
    CoreOk {
        value: PureExpr,
    },
    CoreError {
        code: PureExpr,
        message: PureExpr,
    },
}

/// Statement in the lowered control-plane IR.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    Bind {
        var: String,
        expr: Expr,
        line: u32,
    },
    Trace {
        op: String,
        args: Vec<PureExpr>,
        line: u32,
    },
    If {
        cond: PureExpr,
        then: Vec<Step>,
        otherwise: Vec<Step>,
        line: u32,
    },
    Return {
        expr: Expr,
        line: u32,
    },
}

/// Parameter metadata.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParamPlan {
    pub name: String,
    pub ty: PlanTy,
}

/// Declared opaque operation metadata.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OpDecl {
    pub id: String,
    pub arity: usize,
    pub effect: String,
}

/// One theorem declaration extracted from a Markdown table.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClaimPlan {
    pub id: String,
    pub premise: Option<String>,
    pub conclusion: String,
    pub tactic: Option<String>,
    pub line: u32,
}

/// One assumption declaration extracted from a Markdown table.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AssumptionPlan {
    pub id: String,
    pub requires: Option<String>,
    pub ensures: Option<String>,
    pub line: u32,
}

/// Lowered function plan.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FnPlan {
    pub id: String,
    pub unit_id: String,
    pub name: String,
    pub params: Vec<ParamPlan>,
    pub ops: Vec<OpDecl>,
    pub claims: Vec<ClaimPlan>,
    pub assumptions: Vec<AssumptionPlan>,
    pub steps: Vec<Step>,
    pub inlined: Vec<String>,
}

/// Whole-module deterministic Plan IR.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    pub schema: u32,
    pub module: String,
    pub source_sha256: String,
    pub analysis_digest: String,
    pub functions: Vec<FnPlan>,
}

impl Plan {
    /// Deterministic pretty JSON (no timestamps, stable key order).
    pub fn to_stable_json(&self) -> String {
        let mut out = serde_json::to_string_pretty(self).expect("plan serializes");
        out.push('\n');
        out
    }
}
