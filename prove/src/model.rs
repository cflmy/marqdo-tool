//! Finite exact-integer program model mapping (docs/DEVELOPMENT.md §7).
//!
//! The program bridge is intentionally tiny. Given the Analysis typed IR of one
//! Exec H2, this module either validates the *complete* function against the
//! whitelist subset below, or rejects it. There is no partial acceptance, no
//! regex/raw-Markdown parsing, no execution of the function, and no inference
//! of a general property from examples:
//!
//! * explicit signature, every parameter required, typed `Int`, no defaults;
//! * body = any number of plain local assignments followed by exactly one final
//!   `return`, all expressions built from Int literals, variables, unary minus
//!   and `+`, `-`, `*`;
//! * one static single frame; a rebind creates a new immutable slot.
//!
//! The deterministic Lean mapping is a `public def marqdoModel_<key>` whose
//! parameters are renamed `mqp0...` and whose assignments become nested `let`s
//! over fresh slots `mql0...`. Original identifiers never reach generated Lean.

use std::collections::HashMap;

use num_bigint::BigInt;

use crate::analysis::{Expression, Function, ModuleData, Place, Statement};
use crate::{codes, sha256_hex, Diagnostic, Severity, Span};

/// One validated model plus its deterministic Lean identity.
#[derive(Clone, Debug)]
pub struct ModelDef {
    /// Canonical Analysis FunctionId of the modeled function.
    pub function_id: String,
    /// Canonical unit id of the Exec H2 that owns the function.
    pub unit_id: String,
    /// Module logical locator (module.relative_path) that declares it.
    pub locator: String,
    /// Stable content key: 20 lowercase hex chars derived from the function
    /// identity and the validated IR.
    pub key: String,
    /// Lean declaration name: `marqdoModel_<key>`.
    pub lean_name: String,
    /// Lean-safe parameter names in declaration order (`mqp0`, `mqp1`, ...).
    pub params: Vec<String>,
    /// SHA-256 of the deterministic canonical dump of the validated model.
    pub digest: String,
    /// Human-readable one-line summary for reports.
    pub source_summary: String,
    /// Supported semantic note; fixed text.
    pub semantics: String,
    /// Internal normalized program slots, used by `lean_definition`.
    slots: Vec<LeanSlot>,
    /// Rendered final return expression over slots.
    return_render: String,
}

#[derive(Clone, Debug)]
struct LeanSlot {
    slot: String,
    render: String,
}

/// Lean module name that contains this model definition.
pub fn lean_module_name(model: &ModelDef) -> String {
    format!("MarqdoProof.Generated.Model_{}", model.key)
}

/// Fixed semantic scope note used in reports and manifests.
pub const SEMANTICS: &str =
    "exact integer single-frame straight-line model returning Int; not a runtime refinement";

impl ModelDef {
    /// Lean 4 source of the model declaration (no module header/imports).
    pub fn lean_definition(&self) -> String {
        let mut out = String::new();
        out.push_str("@[expose] public def ");
        out.push_str(&self.lean_name);
        for parameter in &self.params {
            out.push_str(&format!(" ({parameter} : Int)"));
        }
        out.push_str(" : Int");
        if self.slots.is_empty() {
            out.push_str(&format!(" := {}\n", self.return_render));
            return out;
        }
        out.push_str(" :=\n");
        for slot in &self.slots {
            out.push_str(&format!("  let {} := {};\n", slot.slot, slot.render));
        }
        out.push_str(&format!("  {}\n", self.return_render));
        out
    }
}

/// Validate one Analysis function against the supported subset.
///
/// `Ok` is returned only when every parameter, statement, expression and span
/// is inside the whitelist. The first violation produces a `model.unsupported`
/// diagnostic owned by the offending span.
pub fn build_model(
    function: &Function,
    module: &ModuleData,
) -> std::result::Result<ModelDef, Diagnostic> {
    validate_span(module, function.span, "function")?;
    if function.signature.kind != "explicit" {
        return Err(unsupported(
            function.heading_span,
            format!(
                "function `{}` uses an inferred parameter signature; the program bridge only \
                 supports explicit typed parameters",
                function.local_name
            ),
        ));
    }
    let mut parameter_names: Vec<String> = Vec::new();
    for parameter in &function.signature.params {
        validate_span(module, parameter.span, "parameter")?;
        if !parameter.required {
            return Err(unsupported(
                parameter.span,
                format!(
                    "parameter `{}` of `{}` is optional; the program bridge requires every \
                     parameter to be required",
                    parameter.name, function.local_name
                ),
            ));
        }
        if parameter.default.is_some() {
            return Err(unsupported(
                parameter.span,
                format!(
                    "parameter `{}` of `{}` has a default value, which the program bridge does \
                     not support",
                    parameter.name, function.local_name
                ),
            ));
        }
        if parameter.ty.as_deref() != Some("Int") {
            return Err(unsupported(
                parameter.span,
                format!(
                    "parameter `{}` of `{}` has type `{}`; every program-model parameter must be \
                     exactly `Int`",
                    parameter.name,
                    function.local_name,
                    parameter.ty.as_deref().unwrap_or("<untyped>")
                ),
            ));
        }
        if parameter_names.contains(&parameter.name) {
            return Err(unsupported(
                parameter.span,
                format!("duplicate parameter name `{}`", parameter.name),
            ));
        }
        parameter_names.push(parameter.name.clone());
    }

    // Validate the straight-line body shape: assignments..., one final return.
    let statements = function.body.iter();
    let mut assignments: Vec<(&str, &Expression)> = Vec::new();
    let mut returned: Option<&Expression> = None;
    let mut index = 0usize;
    for statement in statements {
        validate_span(module, statement.span(), "statement")?;
        if returned.is_some() {
            return Err(unsupported(
                statement.span(),
                format!(
                    "function `{}` has a statement after `return`; the program bridge requires \
                     exactly one final return",
                    function.local_name
                ),
            ));
        }
        match statement {
            Statement::Assign { target, value, .. } => {
                let Place::Local(name) = target else {
                    return Err(unsupported(
                        statement.span(),
                        format!(
                            "function `{}` assigns to a memory/index place; only local \
                             rebinding is supported",
                            function.local_name
                        ),
                    ));
                };
                if name.is_empty() {
                    return Err(unsupported(
                        statement.span(),
                        "empty local assignment target",
                    ));
                }
                assignments.push((name.as_str(), value));
            }
            Statement::Return { value, .. } => returned = Some(value),
            Statement::Expression { .. } => {
                return Err(unsupported(
                    statement.span(),
                    format!(
                        "function `{}` has an expression statement; only local assignments and \
                         one final return are supported",
                        function.local_name
                    ),
                ))
            }
            Statement::Branch { .. } => {
                return Err(unsupported(
                    statement.span(),
                    format!(
                        "function `{}` uses a branch; the first release does not model branching",
                        function.local_name
                    ),
                ))
            }
            Statement::Loop { .. } => {
                return Err(unsupported(
                    statement.span(),
                    format!(
                        "function `{}` uses a loop; the first release does not model loops",
                        function.local_name
                    ),
                ))
            }
            Statement::Break { .. } => {
                return Err(unsupported(
                    statement.span(),
                    format!(
                        "function `{}` uses `break` outside a supported loop",
                        function.local_name
                    ),
                ))
            }
            Statement::Continue { .. } => {
                return Err(unsupported(
                    statement.span(),
                    format!(
                        "function `{}` uses `continue` outside a supported loop",
                        function.local_name
                    ),
                ))
            }
        }
        index += 1;
        if index > 4096 {
            return Err(unsupported(
                function.span,
                "function body is too large for the program bridge".to_string(),
            ));
        }
    }
    let Some(return_expression) = returned else {
        return Err(unsupported(
            function.span,
            format!(
                "function `{}` has no final `return`; the program bridge requires exactly one \
                 final Int return",
                function.local_name
            ),
        ));
    };

    // Build the slot environment. Parameters occupy mqp0..; assignments create
    // fresh mql slots in statement order.
    let params: Vec<String> = (0..parameter_names.len())
        .map(|index| format!("mqp{index}"))
        .collect();
    let mut environment: HashMap<String, String> = HashMap::new();
    for (index, name) in parameter_names.iter().enumerate() {
        environment.insert(name.clone(), params[index].clone());
    }
    let mut slots: Vec<LeanSlot> = Vec::new();
    let mut canonical = String::new();
    canonical.push_str("marqdo-prove/model-dump/v1\n");
    canonical.push_str(&function.id);
    canonical.push('\n');
    canonical.push_str(&format!("params:{}\n", parameter_names.join(",")));
    for (name, value) in &assignments {
        let render = render_lean(value, &environment, module, function)?;
        canonical.push_str(&format!(
            "assign:{name}={}\n",
            render_original(value, &environment, module, function)?
        ));
        let slot = format!("mql{}", slots.len());
        slots.push(LeanSlot {
            slot: slot.clone(),
            render,
        });
        environment.insert((*name).to_string(), slot);
    }
    let return_render = render_lean(return_expression, &environment, module, function)?;
    canonical.push_str(&format!(
        "return:{}\n",
        render_original(return_expression, &environment, module, function)?
    ));
    let digest = sha256_hex(canonical.as_bytes());
    let key = model_key(&function.id, &module.relative_path, &digest);
    let lean_name = format!("marqdoModel_{key}");
    let summary_def = format!(
        "def {}({}) : Int := {}",
        function.local_name,
        parameter_names
            .iter()
            .map(|name| format!("{name}: Int"))
            .collect::<Vec<_>>()
            .join(", "),
        render_summary(
            return_expression,
            &assignments,
            &environment,
            module,
            function
        )?
    );
    Ok(ModelDef {
        function_id: function.id.clone(),
        unit_id: function.unit_id.clone(),
        locator: module.relative_path.clone(),
        key,
        lean_name,
        params,
        digest,
        source_summary: summary_def,
        semantics: SEMANTICS.to_string(),
        slots,
        return_render,
    })
}

/// Stable key of a model definition (20 lowercase hex).
fn model_key(function_id: &str, locator: &str, digest: &str) -> String {
    let material = format!("marqdo-prove/model/v2\u{0}{function_id}\u{0}{locator}\u{0}{digest}");
    sha256_hex(material.as_bytes())[..20].to_string()
}

fn render_lean(
    expression: &Expression,
    environment: &HashMap<String, String>,
    module: &ModuleData,
    function: &Function,
) -> std::result::Result<String, Diagnostic> {
    validate_span(module, expression.span(), "expression")?;
    match expression {
        Expression::Literal { ty, value, span } => {
            if ty != "int" {
                return Err(unsupported(
                    *span,
                    format!(
                        "function `{}` uses a `{ty}` literal; only Int literals are supported",
                        function.local_name
                    ),
                ));
            }
            let Some(serde_json::Value::String(text)) = value else {
                return Err(unsupported(
                    *span,
                    "integer literal has a non-string Analysis value",
                ));
            };
            if text.len() > crate::limits::MAX_LITERAL_DIGITS {
                return Err(unsupported(
                    *span,
                    format!(
                        "integer literal exceeds the {} digit budget",
                        crate::limits::MAX_LITERAL_DIGITS
                    ),
                ));
            }
            let normalized = normalize_integer_literal(text).ok_or_else(|| {
                unsupported(
                    *span,
                    format!("`{text}` is not a canonical decimal integer literal"),
                )
            })?;
            Ok(render_int_literal(&normalized))
        }
        Expression::Variable { name, span } => match environment.get(name) {
            Some(slot) => Ok(slot.clone()),
            None => Err(unsupported(
                *span,
                format!(
                    "function `{}` reads local `{name}` before it is defined; the program bridge \
                     has no defaults or ambient values",
                    function.local_name
                ),
            )),
        },
        Expression::Unary { op, operand, span } => {
            if op != "neg" {
                return Err(unsupported(
                    *span,
                    format!(
                        "function `{}` uses unsupported unary operator `{op}`; only integer \
                         negation is supported",
                        function.local_name
                    ),
                ));
            }
            let inner = render_lean(operand, environment, module, function)?;
            Ok(format!("(- {inner})"))
        }
        Expression::Binary {
            op,
            left,
            right,
            span,
        } => {
            let operator = match op.as_str() {
                "add" => "+",
                "sub" => "-",
                "mul" => "*",
                other => {
                    return Err(unsupported(
                        *span,
                        format!(
                            "function `{}` uses unsupported binary operator `{other}`; the \
                             program bridge supports only `+`, `-`, `*`",
                            function.local_name
                        ),
                    ))
                }
            };
            let left = render_lean(left, environment, module, function)?;
            let right = render_lean(right, environment, module, function)?;
            Ok(format!("({left} {operator} {right})"))
        }
        Expression::List { span, .. }
        | Expression::Record { span, .. }
        | Expression::Member { span, .. }
        | Expression::Index { span, .. }
        | Expression::Call { span, .. } => Err(unsupported(
            *span,
            format!(
                "function `{}` uses an unsupported expression form `{}`",
                function.local_name,
                expression_kind(expression)
            ),
        )),
    }
}

fn render_original(
    expression: &Expression,
    environment: &HashMap<String, String>,
    module: &ModuleData,
    function: &Function,
) -> std::result::Result<String, Diagnostic> {
    let _ = environment;
    let _ = module;
    render_pretty(expression, function)
}

fn render_pretty(
    expression: &Expression,
    function: &Function,
) -> std::result::Result<String, Diagnostic> {
    match expression {
        Expression::Literal { ty: _, value, .. } => {
            let Some(serde_json::Value::String(text)) = value else {
                return Err(unsupported(expression.span(), "non-string integer literal"));
            };
            let normalized = normalize_integer_literal(text)
                .ok_or_else(|| unsupported(expression.span(), "invalid integer literal"))?;
            Ok(normalized)
        }
        Expression::Variable { name, .. } => Ok(name.clone()),
        Expression::Unary { operand, .. } => Ok(format!("-{}", render_pretty(operand, function)?)),
        Expression::Binary {
            op, left, right, ..
        } => {
            let operator = match op.as_str() {
                "add" => "+",
                "sub" => "-",
                "mul" => "*",
                other => {
                    return Err(unsupported(
                        expression.span(),
                        format!("unsupported operator `{other}`"),
                    ))
                }
            };
            Ok(format!(
                "({} {operator} {})",
                render_pretty(left, function)?,
                render_pretty(right, function)?
            ))
        }
        other => Err(unsupported(
            other.span(),
            format!(
                "function `{}` uses an unsupported expression form `{}`",
                function.local_name,
                expression_kind(other)
            ),
        )),
    }
}

fn render_summary(
    return_expression: &Expression,
    assignments: &[(&str, &Expression)],
    environment: &HashMap<String, String>,
    module: &ModuleData,
    function: &Function,
) -> std::result::Result<String, Diagnostic> {
    let returned = render_original(return_expression, environment, module, function)?;
    if assignments.is_empty() {
        return Ok(returned);
    }
    let mut parts = Vec::new();
    for (name, value) in assignments {
        parts.push(format!(
            "let {name} = {}",
            render_original(value, environment, module, function)?
        ));
    }
    parts.push(returned);
    Ok(parts.join("; "))
}

fn normalize_integer_literal(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if digits.len() > crate::limits::MAX_LITERAL_DIGITS {
        return None;
    }
    let value: BigInt = text.parse().ok()?;
    Some(value.to_string())
}

fn render_int_literal(normalized: &str) -> String {
    if let Some(rest) = normalized.strip_prefix('-') {
        format!("(- {rest} : Int)")
    } else {
        format!("({normalized} : Int)")
    }
}

fn expression_kind(expression: &Expression) -> &'static str {
    match expression {
        Expression::Literal { .. } => "literal",
        Expression::Variable { .. } => "variable",
        Expression::List { .. } => "list",
        Expression::Record { .. } => "record",
        Expression::Unary { .. } => "unary",
        Expression::Binary { .. } => "binary",
        Expression::Member { .. } => "member",
        Expression::Index { .. } => "index",
        Expression::Call { .. } => "call",
    }
}

fn validate_span(
    module: &ModuleData,
    span: Span,
    owner: &str,
) -> std::result::Result<(), Diagnostic> {
    if span.is_valid_in(&module.source) {
        Ok(())
    } else {
        Err(unsupported(
            span,
            format!("{owner} span is outside the module source"),
        ))
    }
}

fn unsupported(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        code: codes::MODEL_UNSUPPORTED,
        message: message.into(),
        span: Some(span),
        hint: Some(
            "the program-model bridge supports only explicit Int parameters, local `+ - *` \
             assignments and a final Int return; keep the rest of the knowledge document as \
             ordinary readable knowledge"
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::ModuleData;
    use std::collections::{BTreeMap, HashMap};

    fn module(source_len: usize) -> ModuleData {
        ModuleData {
            id: "root:t::arith.mq.md".to_string(),
            package_instance_id: "root:t".to_string(),
            relative_path: "arith.mq.md".to_string(),
            source: " ".repeat(source_len),
            source_digest: sha256_hex(b"x"),
            document: crate::analysis::Node::default(),
            units: vec![],
            anchors: BTreeMap::new(),
            functions: vec![],
            imports: vec![],
            references: vec![],
            calls: vec![],
            resources: vec![],
            unit_by_id: HashMap::new(),
        }
    }

    fn function_fixture(
        body: serde_json::Value,
        params: serde_json::Value,
        kind: &str,
    ) -> Function {
        serde_json::from_value(serde_json::json!({
            "id": "root:t::arith.mq.md::整数计算.square",
            "unit_id": "root:t::arith.mq.md#整数计算/square",
            "local_name": "square",
            "namespace": "整数计算",
            "span": {"start": 0, "end": 100},
            "heading_span": {"start": 0, "end": 20},
            "signature": {"kind": kind, "params": params},
            "effects": ["unknown"],
            "body": body
        }))
        .expect("function fixture")
    }

    fn int_param(name: &str, span_start: usize, span_end: usize) -> serde_json::Value {
        serde_json::json!({
            "name": name,
            "required": true,
            "type": "Int",
            "default": null,
            "span": {"start": span_start, "end": span_end}
        })
    }

    fn variable(name: &str) -> serde_json::Value {
        serde_json::json!({"kind": "variable", "name": name, "span": {"start": 0, "end": 10}})
    }

    fn int_literal(value: &str) -> serde_json::Value {
        serde_json::json!({"kind": "literal", "type": "int", "value": value, "span": {"start": 0, "end": 10}})
    }

    fn binary(op: &str, left: serde_json::Value, right: serde_json::Value) -> serde_json::Value {
        serde_json::json!({"kind": "binary", "op": op, "left": left, "right": right,
                           "span": {"start": 0, "end": 30}})
    }

    fn return_stmt(value: serde_json::Value) -> serde_json::Value {
        serde_json::json!({"kind": "return", "value": value, "span": {"start": 50, "end": 80}})
    }

    fn assign(target: &str, value: serde_json::Value) -> serde_json::Value {
        serde_json::json!({"kind": "assign", "target": target, "value": value,
                           "span": {"start": 20, "end": 45}})
    }

    #[test]
    fn square_model_maps_to_exact_lean_definition() {
        let function = function_fixture(
            serde_json::json!([return_stmt(binary("mul", variable("x"), variable("x")))]),
            serde_json::json!([int_param("x", 20, 30)]),
            "explicit",
        );
        let model = build_model(&function, &module(200)).expect("square model");
        assert_eq!(model.params, vec!["mqp0".to_string()]);
        assert_eq!(model.key.len(), 20);
        assert!(model.lean_name.starts_with("marqdoModel_"));
        assert_eq!(
            model.lean_definition(),
            "@[expose] public def marqdoModel_".to_string()
                + &model.key
                + " (mqp0 : Int) : Int := (mqp0 * mqp0)\n"
        );
        assert_eq!(model.digest.len(), 64);
        assert!(model
            .source_summary
            .starts_with("def square(x: Int) : Int := (x * x)"));
        assert_eq!(
            lean_module_name(&model),
            format!("MarqdoProof.Generated.Model_{}", model.key)
        );
        // deterministic
        let again = build_model(&function, &module(200)).expect("square model");
        assert_eq!(model.key, again.key);
        assert_eq!(model.digest, again.digest);
    }

    #[test]
    fn zero_parameter_constant_model() {
        let function = function_fixture(
            serde_json::json!([return_stmt(int_literal("42"))]),
            serde_json::json!([]),
            "explicit",
        );
        let model = build_model(&function, &module(200)).expect("constant model");
        assert!(model.lean_definition().contains("(42 : Int)"));
        assert!(!model.lean_definition().contains("let "));
    }

    #[test]
    fn rebinding_creates_fresh_slots() {
        let function = function_fixture(
            serde_json::json!([
                assign("y", binary("add", variable("x"), int_literal("1"))),
                assign("y", binary("mul", variable("y"), variable("y"))),
                return_stmt(variable("y"))
            ]),
            serde_json::json!([int_param("x", 20, 30)]),
            "explicit",
        );
        let model = build_model(&function, &module(400)).expect("rebinding model");
        let definition = model.lean_definition();
        assert!(definition.contains("let mql0 := (mqp0 + (1 : Int));"));
        assert!(definition.contains("let mql1 := (mql0 * mql0);"));
        assert!(definition.contains("  mql1\n"));
    }

    #[test]
    fn negative_literals_and_unary_minus_render_exactly() {
        let function = function_fixture(
            serde_json::json!([return_stmt(serde_json::json!({
                "kind": "unary", "op": "neg", "operand": int_literal("-7"),
                "span": {"start": 0, "end": 20}
            }))]),
            serde_json::json!([]),
            "explicit",
        );
        let model = build_model(&function, &module(200)).expect("neg model");
        assert!(
            model.lean_definition().contains("(- (- 7 : Int))"),
            "{}",
            model.lean_definition()
        );
    }

    #[test]
    fn rejects_unsupported_shapes() {
        let cases: Vec<(Function, &str)> = vec![
            (
                function_fixture(
                    serde_json::json!([return_stmt(variable("x"))]),
                    serde_json::json!([int_param("x", 20, 30)]),
                    "inferred",
                ),
                "inferred",
            ),
            (
                function_fixture(
                    serde_json::json!([return_stmt(variable("x"))]),
                    serde_json::json!([{
                        "name": "x", "required": true, "type": "Float",
                        "default": null, "span": {"start": 20, "end": 30}
                    }]),
                    "explicit",
                ),
                "type",
            ),
            (
                function_fixture(
                    serde_json::json!([return_stmt(int_literal("1.5"))]),
                    serde_json::json!([]),
                    "explicit",
                ),
                "literal",
            ),
            (
                function_fixture(
                    serde_json::json!([return_stmt(binary(
                        "div",
                        variable("x"),
                        int_literal("2")
                    ))]),
                    serde_json::json!([int_param("x", 20, 30)]),
                    "explicit",
                ),
                "operator",
            ),
            (
                function_fixture(
                    serde_json::json!([return_stmt(variable("y"))]),
                    serde_json::json!([int_param("x", 20, 30)]),
                    "explicit",
                ),
                "before it is defined",
            ),
            (
                function_fixture(
                    serde_json::json!([assign("x", int_literal("1"))]),
                    serde_json::json!([]),
                    "explicit",
                ),
                "return",
            ),
            (
                function_fixture(
                    serde_json::json!([
                        return_stmt(int_literal("1")),
                        assign("x", int_literal("2"))
                    ]),
                    serde_json::json!([]),
                    "explicit",
                ),
                "after",
            ),
            (
                function_fixture(
                    serde_json::json!([{
                        "kind": "branch",
                        "arms": [{"condition": int_literal("1"), "condition_span": {"start": 0, "end": 1},
                                  "body": [], "span": {"start": 0, "end": 1}}],
                        "span": {"start": 0, "end": 10}
                    }]),
                    serde_json::json!([]),
                    "explicit",
                ),
                "branch",
            ),
        ];
        for (function, needle) in cases {
            let error = build_model(&function, &module(400)).expect_err(needle);
            assert_eq!(error.code, codes::MODEL_UNSUPPORTED);
            let whole = format!("{error:?}");
            assert!(whole.contains(needle), "expected {needle:?} in {whole:?}");
        }
    }

    #[test]
    fn huge_literal_is_rejected_and_leading_zeros_normalized() {
        let huge = "9".repeat(5000);
        let function = function_fixture(
            serde_json::json!([return_stmt(int_literal(&huge))]),
            serde_json::json!([]),
            "explicit",
        );
        assert!(build_model(&function, &module(200)).is_err());
        let function = function_fixture(
            serde_json::json!([return_stmt(int_literal("00042"))]),
            serde_json::json!([]),
            "explicit",
        );
        let model = build_model(&function, &module(200)).expect("literal");
        assert!(model.lean_definition().contains("(42 : Int)"));
    }

    #[test]
    fn index_place_assignment_is_rejected() {
        let function = function_fixture(
            serde_json::json!([{
                "kind": "assign",
                "target": {"kind": "index", "base": variable("x"),
                           "index": int_literal("0"), "span": {"start": 0, "end": 10}},
                "value": int_literal("1"),
                "span": {"start": 0, "end": 20}
            }, return_stmt(int_literal("1"))]),
            serde_json::json!([int_param("x", 20, 30)]),
            "explicit",
        );
        let error = build_model(&function, &module(300)).expect_err("index");
        assert!(format!("{error:?}").contains("index"));
    }
}
