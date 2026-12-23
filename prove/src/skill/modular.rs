//! Cross-module assume-guarantee composition (`compose` and `compose-replay`)
//! ported from `v2.9.1:src/knowledge/{composition,projection}.rs` onto 3.x
//! `marqdo.analysis` and the embedded zero-Mathlib `MarqdoModularProof.lean`.
//!
//! Supported restricted models (both source-regenerated and Lean-kernel-checked):
//! 1. Pure cross-module constant forwarder (`callee` returns Int literal `n`)
//! 2. Pure cross-module symbolic parameter projection (`callee` returns param `p_k`)
//!
//! Soundness guards:
//! - Cross-file only (same-file and self-calls are rejected).
//! - Exactly one bound call in caller.
//! - Unique unconditional theorem claim on both caller and callee.
//! - Explicit required `Int` parameters with no defaults.
//! - No author identifiers enter generated Lean source (`v0`, `v1`, ...).
//! - `CallerModule.lean` imports `CalleeModule` and uses `callee_contract`
//!   without unfolding `callee`'s body.
//! - Replay re-analyzes current `.mq.md` sources, checks exact closures,
//!   regenerates both Lean files, and re-runs Lean.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};

use crate::analysis::{Call, Expression, Function, ModuleData, Snapshot, Statement};
use crate::sha256_hex;
use crate::skill::driver::{compile_import_module, library_bundle_sha256, Toolchain};
use crate::skill::proof_check::extract_module_tables;

pub const CERT_SCHEMA: u32 = 1;
pub const CONSTANT_KIND: &str = "marqdo_constant_forwarder_composition";
pub const CONSTANT_SCOPE: &str = "int_model_pure_forwarder_constant_result";
pub const PROJECTION_KIND: &str = "marqdo_parameter_projection_composition";
pub const PROJECTION_SCOPE: &str = "int_model_pure_forwarder_parameter_projection";

struct Candidate {
    kind: &'static str,
    scope: &'static str,
    identity: String,
    caller_id: String,
    callee_id: String,
    result_label: String,
    parameter_index: Option<usize>,
    callee_source: String,
    caller_source: String,
    source_closures: BTreeSet<(String, String)>,
}

pub fn compose(
    snapshot: &Snapshot,
    out_dir: &Path,
    lean: &Toolchain,
    timeout: Duration,
) -> Result<Value, String> {
    let lib_sha = library_bundle_sha256();
    let entry = snapshot.entry();
    let candidates = collect_candidates(snapshot, entry);
    let mut results = Vec::new();

    for candidate in candidates {
        let key = sha256_hex(
            format!(
                "{}|{}|{:?}|{}|{}",
                candidate.kind,
                candidate.identity,
                candidate.source_closures,
                lib_sha,
                lean.version
            )
            .as_bytes(),
        );
        let dir = out_dir.join(format!("composed-{}", &key[..16]));
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let callee_src = dir.join("CalleeModule.lean");
        let caller_src = dir.join("CallerModule.lean");
        let callee_obj = dir.join("CalleeModule.olean");
        let caller_obj = dir.join("CallerModule.olean");
        std::fs::write(&callee_src, &candidate.callee_source)
            .map_err(|e| format!("cannot write CalleeModule.lean: {e}"))?;
        std::fs::write(&caller_src, &candidate.caller_source)
            .map_err(|e| format!("cannot write CallerModule.lean: {e}"))?;

        let check = (|| -> Result<(), String> {
            compile_import_module(lean, &callee_src, &callee_obj, &dir, timeout)?;
            compile_import_module(lean, &caller_src, &caller_obj, &dir, timeout)?;
            Ok(())
        })();
        if let Err(err) = check {
            let _ = std::fs::remove_file(dir.join("composition-certificate.json"));
            results.push(json!({
                "identity": candidate.identity,
                "kind": candidate.kind,
                "scope": candidate.scope,
                "status": "lean_rejected",
                "error": err,
            }));
            continue;
        }
        let callee_compiled_sha = sha256_hex(
            &std::fs::read(&callee_obj)
                .map_err(|e| format!("cannot read CalleeModule.olean: {e}"))?,
        );
        let caller_compiled_sha = sha256_hex(
            &std::fs::read(&caller_obj)
                .map_err(|e| format!("cannot read CallerModule.olean: {e}"))?,
        );
        let cert = json!({
            "schema": "marqdo.composition-certificate",
            "schema_version": CERT_SCHEMA,
            "kind": candidate.kind,
            "scope": candidate.scope,
            "status": "lean_kernel_proved_model",
            "identity": candidate.identity,
            "caller": candidate.caller_id,
            "callee": candidate.callee_id,
            "result_label": candidate.result_label,
            "parameter_index": candidate.parameter_index,
            "callee_source_sha256": sha256_hex(candidate.callee_source.as_bytes()),
            "caller_source_sha256": sha256_hex(candidate.caller_source.as_bytes()),
            "callee_compiled_sha256": callee_compiled_sha,
            "caller_compiled_sha256": caller_compiled_sha,
            "library_sha256": lib_sha,
            "toolchain": lean.version,
            "source_closures": candidate.source_closures.iter().map(|(id, digest)| {
                json!({"module_id": id, "source_digest": digest})
            }).collect::<Vec<_>>(),
            "runtime_domain_verified": false,
            "independent_replay": "CalleeModule.lean then CallerModule.lean",
        });
        let receipt = dir.join("composition-certificate.json");
        std::fs::write(
            &receipt,
            serde_json::to_string_pretty(&cert).map_err(|e| e.to_string())? + "\n",
        )
        .map_err(|e| format!("cannot write certificate: {e}"))?;
        results.push(json!({
            "identity": candidate.identity,
            "kind": candidate.kind,
            "scope": candidate.scope,
            "status": "lean_kernel_proved_model",
            "result_label": candidate.result_label,
            "certificate": receipt.display().to_string(),
        }));
    }

    Ok(json!({
        "schema": "marqdo.compose-result",
        "schema_version": 1,
        "entry": entry.relative_path,
        "library_sha256": lib_sha,
        "toolchain": lean.version,
        "status": if results.iter().any(|r| r["status"] == "lean_rejected") {
            "unverified"
        } else {
            "ok"
        },
        "certificates": results,
    }))
}

pub fn replay(
    snapshot: &Snapshot,
    certificate_path: &Path,
    lean: &Toolchain,
    timeout: Duration,
) -> Result<Value, String> {
    let raw = std::fs::read(certificate_path).map_err(|e| {
        format!(
            "cannot read certificate {}: {e}",
            certificate_path.display()
        )
    })?;
    let cert: Value =
        serde_json::from_slice(&raw).map_err(|e| format!("invalid certificate JSON: {e}"))?;
    let kind = cert["kind"].as_str().unwrap_or("");
    let scope = cert["scope"].as_str().unwrap_or("");
    if cert["schema_version"] != CERT_SCHEMA
        || cert["status"] != "lean_kernel_proved_model"
        || !matches!(
            (kind, scope),
            (CONSTANT_KIND, CONSTANT_SCOPE) | (PROJECTION_KIND, PROJECTION_SCOPE)
        )
    {
        return Err(
            "proof.compose_invalid_certificate: unsupported certificate schema or status".into(),
        );
    }
    let lib_sha = library_bundle_sha256();
    if cert["library_sha256"].as_str() != Some(lib_sha.as_str()) {
        return Err("proof.compose_stale_library: embedded proof library digest changed".into());
    }
    if cert["toolchain"].as_str() != Some(lean.version.as_str()) {
        return Err("proof.compose_stale_toolchain: Lean toolchain version changed".into());
    }
    let identity = cert["identity"]
        .as_str()
        .ok_or_else(|| "proof.compose_invalid_certificate: missing identity".to_string())?;
    let entry = snapshot.entry();
    let matches: Vec<Candidate> = collect_candidates(snapshot, entry)
        .into_iter()
        .filter(|c| c.identity == identity && c.kind == kind)
        .collect();
    if matches.len() != 1 {
        return Err("proof.compose_ambiguous_or_stale_source: certificate does not match exactly one current candidate".into());
    }
    let candidate = &matches[0];
    if cert["caller"].as_str() != Some(candidate.caller_id.as_str())
        || cert["callee"].as_str() != Some(candidate.callee_id.as_str())
        || cert["result_label"].as_str() != Some(candidate.result_label.as_str())
    {
        return Err(
            "proof.compose_changed_subject: certificate subject differs from current source".into(),
        );
    }
    let stored_closures = cert["source_closures"]
        .as_array()
        .ok_or_else(|| "proof.compose_invalid_certificate: missing source_closures".to_string())?;
    let actual_closures: BTreeSet<(String, String)> = stored_closures
        .iter()
        .map(|row| {
            let id = row["module_id"]
                .as_str()
                .ok_or_else(|| "proof.compose_invalid_certificate: bad module_id".to_string())?;
            let digest = row["source_digest"].as_str().ok_or_else(|| {
                "proof.compose_invalid_certificate: bad source_digest".to_string()
            })?;
            Ok((id.to_string(), digest.to_string()))
        })
        .collect::<Result<BTreeSet<_>, String>>()?;
    if stored_closures.len() != candidate.source_closures.len()
        || actual_closures != candidate.source_closures
    {
        return Err("proof.compose_stale_closure: source module digests changed".into());
    }

    let expected_callee_sha = sha256_hex(candidate.callee_source.as_bytes());
    let expected_caller_sha = sha256_hex(candidate.caller_source.as_bytes());
    if cert["callee_source_sha256"].as_str() != Some(expected_callee_sha.as_str())
        || cert["caller_source_sha256"].as_str() != Some(expected_caller_sha.as_str())
    {
        return Err(
            "proof.compose_source_mismatch: regenerated Lean differs from certificate".into(),
        );
    }

    // Re-compile freshly from regenerated Lean source inside a temporary directory.
    let tmp = std::env::temp_dir().join(format!(
        "marqdo-compose-replay-{}-{}",
        std::process::id(),
        &expected_caller_sha[..8]
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("cannot create replay dir: {e}"))?;
    let callee_src = tmp.join("CalleeModule.lean");
    let caller_src = tmp.join("CallerModule.lean");
    let callee_obj = tmp.join("CalleeModule.olean");
    let caller_obj = tmp.join("CallerModule.olean");
    std::fs::write(&callee_src, &candidate.callee_source)
        .map_err(|e| format!("cannot write replay callee: {e}"))?;
    std::fs::write(&caller_src, &candidate.caller_source)
        .map_err(|e| format!("cannot write replay caller: {e}"))?;
    let outcome = (|| -> Result<(), String> {
        compile_import_module(lean, &callee_src, &callee_obj, &tmp, timeout)?;
        compile_import_module(lean, &caller_src, &caller_obj, &tmp, timeout)?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    outcome?;

    Ok(json!({
        "schema": "marqdo.compose-replay-result",
        "schema_version": 1,
        "status": "replayed",
        "identity": candidate.identity,
        "kind": candidate.kind,
        "scope": candidate.scope,
        "toolchain": lean.version,
        "library_sha256": lib_sha,
    }))
}

fn collect_candidates(snapshot: &Snapshot, caller_module: &ModuleData) -> Vec<Candidate> {
    let mut out = Vec::new();
    let (caller_tables, _) = extract_module_tables(caller_module);
    let mut callee_table_cache = std::collections::HashMap::new();

    for call in &caller_module.calls {
        if call.state != "function" {
            continue;
        }
        let Some(target_id) = call.target.as_deref() else {
            continue;
        };
        let Some(caller_fn) = caller_module
            .functions
            .iter()
            .find(|f| f.id == call.function)
        else {
            continue;
        };
        // Reject same-file and self-calls (cross-module only!).
        if caller_fn.id == target_id {
            continue;
        }
        let Some((callee_module, callee_fn)) = snapshot.modules.values().find_map(|m| {
            m.functions
                .iter()
                .find(|f| f.id == target_id)
                .map(|f| (m, f))
        }) else {
            continue;
        };
        if callee_module.id == caller_module.id {
            continue;
        }
        // Caller must have exactly one call site.
        if caller_module
            .calls
            .iter()
            .filter(|c| c.function == caller_fn.id)
            .count()
            != 1
        {
            continue;
        }
        // Both functions must use explicit required Int params with no defaults.
        if !all_explicit_int_params(caller_fn) || !all_explicit_int_params(callee_fn) {
            continue;
        }
        let Some(forwarded_args) = extract_forwarder_args(caller_fn) else {
            continue;
        };
        if forwarded_args.len() != callee_fn.signature.params.len() {
            continue;
        }
        let callee_tables = callee_table_cache
            .entry(callee_module.id.clone())
            .or_insert_with(|| extract_module_tables(callee_module).0);
        let caller_claims = caller_tables
            .get(&caller_fn.id)
            .map(|t| t.claims.as_slice())
            .unwrap_or(&[]);
        let callee_claims = callee_tables
            .get(&callee_fn.id)
            .map(|t| t.claims.as_slice())
            .unwrap_or(&[]);

        let mut closures = BTreeSet::new();
        closures.insert((
            caller_module.id.clone(),
            caller_module.source_digest.clone(),
        ));
        closures.insert((
            callee_module.id.clone(),
            callee_module.source_digest.clone(),
        ));
        let identity = format!("{}#{}", caller_fn.id, callee_fn.id);

        if let Some(candidate) = try_constant_forwarder(
            caller_fn,
            callee_fn,
            call,
            forwarded_args,
            caller_claims,
            callee_claims,
            closures.clone(),
            identity.clone(),
        ) {
            out.push(candidate);
            continue;
        }
        if let Some(candidate) = try_projection_forwarder(
            caller_fn,
            callee_fn,
            call,
            forwarded_args,
            caller_claims,
            callee_claims,
            closures,
            identity,
        ) {
            out.push(candidate);
        }
    }
    out
}

fn all_explicit_int_params(fun: &Function) -> bool {
    fun.signature.kind == "explicit"
        && fun.signature.params.iter().all(|p| {
            p.required
                && p.default.is_none()
                && matches!(
                    p.ty.as_deref().map(|t| t.to_ascii_lowercase()).as_deref(),
                    Some("int" | "integer" | "number" | "整数")
                )
        })
}

fn extract_forwarder_args(caller: &Function) -> Option<&[crate::analysis::Argument]> {
    match caller.body.as_slice() {
        [Statement::Return {
            value: Expression::Call { args, .. },
            ..
        }] => Some(args.as_slice()),
        [Statement::Assign {
            target: crate::analysis::Place::Local(name),
            value: Expression::Call { args, .. },
            ..
        }, Statement::Return {
            value: Expression::Variable { name: ret, .. },
            ..
        }] if name == ret => Some(args.as_slice()),
        _ => None,
    }
}

fn constant_return(fun: &Function) -> Option<i64> {
    match fun.body.as_slice() {
        [Statement::Return {
            value:
                Expression::Literal {
                    ty,
                    value: Some(Value::String(s)),
                    ..
                },
            ..
        }] if ty == "int" => s.parse::<i64>().ok(),
        _ => None,
    }
}

fn parameter_projection(fun: &Function) -> Option<(usize, &str)> {
    let [Statement::Return {
        value: Expression::Variable { name, .. },
        ..
    }] = fun.body.as_slice()
    else {
        return None;
    };
    let count = fun
        .signature
        .params
        .iter()
        .filter(|p| p.name == *name)
        .count();
    if count != 1 {
        return None;
    }
    let idx = fun.signature.params.iter().position(|p| p.name == *name)?;
    Some((idx, name.as_str()))
}

fn has_unique_unconditional_claim(claims: &[crate::skill::ir::ClaimPlan], expected: &str) -> bool {
    claims
        .iter()
        .filter(|c| {
            c.premise.as_deref().is_none_or(|p| p.trim().is_empty())
                && c.conclusion.trim() == expected
        })
        .count()
        == 1
}

#[allow(clippy::too_many_arguments)]
fn try_constant_forwarder(
    caller: &Function,
    callee: &Function,
    _call: &Call,
    args: &[crate::analysis::Argument],
    caller_claims: &[crate::skill::ir::ClaimPlan],
    callee_claims: &[crate::skill::ir::ClaimPlan],
    source_closures: BTreeSet<(String, String)>,
    identity: String,
) -> Option<Candidate> {
    let value = constant_return(callee)?;
    let expected = format!("结果 = {value}");
    if !has_unique_unconditional_claim(callee_claims, &expected)
        || !has_unique_unconditional_claim(caller_claims, &expected)
    {
        return None;
    }
    let call_terms = encode_call_args(caller, callee, args)?;
    let callee_binders = binders(callee.signature.params.len());
    let caller_binders = binders(caller.signature.params.len());
    let callee_vars = vars(callee.signature.params.len());
    let caller_vars = vars(caller.signature.params.len());
    let term = int_lit(value);
    let callee_source = format!(
        "def callee {callee_binders} : Int := {term}\n\
         theorem callee_contract {callee_binders} : callee {callee_vars} = {term} := by rfl\n"
    );
    let caller_source = format!(
        "import CalleeModule\n\
         def caller {caller_binders} : Int := callee {call_terms}\n\
         theorem caller_contract {caller_binders} : caller {caller_vars} = {term} := by\n\
         \x20\x20simpa [caller] using (callee_contract {call_terms})\n"
    );
    Some(Candidate {
        kind: CONSTANT_KIND,
        scope: CONSTANT_SCOPE,
        identity,
        caller_id: caller.id.clone(),
        callee_id: callee.id.clone(),
        result_label: value.to_string(),
        parameter_index: None,
        callee_source,
        caller_source,
        source_closures,
    })
}

#[allow(clippy::too_many_arguments)]
fn try_projection_forwarder(
    caller: &Function,
    callee: &Function,
    _call: &Call,
    args: &[crate::analysis::Argument],
    caller_claims: &[crate::skill::ir::ClaimPlan],
    callee_claims: &[crate::skill::ir::ClaimPlan],
    source_closures: BTreeSet<(String, String)>,
    identity: String,
) -> Option<Candidate> {
    let (k, param_name) = parameter_projection(callee)?;
    if !has_unique_unconditional_claim(callee_claims, &format!("结果 = {param_name}")) {
        return None;
    }
    let encoded = encode_call_arg_list(caller, callee, args)?;
    let (projected_term, result_label) = encoded.get(k)?.clone();
    if !has_unique_unconditional_claim(caller_claims, &format!("结果 = {result_label}")) {
        return None;
    }
    let call_terms = encoded
        .iter()
        .map(|(t, _)| t.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let callee_binders = binders(callee.signature.params.len());
    let caller_binders = binders(caller.signature.params.len());
    let callee_vars = vars(callee.signature.params.len());
    let caller_vars = vars(caller.signature.params.len());
    let callee_source = format!(
        "def callee {callee_binders} : Int := v{k}\n\
         theorem callee_contract {callee_binders} : callee {callee_vars} = v{k} := by rfl\n"
    );
    let caller_source = format!(
        "import CalleeModule\n\
         def caller {caller_binders} : Int := callee {call_terms}\n\
         theorem caller_contract {caller_binders} : caller {caller_vars} = {projected_term} := by\n\
         \x20\x20simpa [caller] using (callee_contract {call_terms})\n"
    );
    Some(Candidate {
        kind: PROJECTION_KIND,
        scope: PROJECTION_SCOPE,
        identity,
        caller_id: caller.id.clone(),
        callee_id: callee.id.clone(),
        result_label,
        parameter_index: Some(k),
        callee_source,
        caller_source,
        source_closures,
    })
}

fn encode_call_args(
    caller: &Function,
    callee: &Function,
    args: &[crate::analysis::Argument],
) -> Option<String> {
    let encoded = encode_call_arg_list(caller, callee, args)?;
    Some(
        encoded
            .iter()
            .map(|(t, _)| t.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn encode_call_arg_list(
    caller: &Function,
    callee: &Function,
    args: &[crate::analysis::Argument],
) -> Option<Vec<(String, String)>> {
    let mut out = Vec::with_capacity(callee.signature.params.len());
    for (idx, formal) in callee.signature.params.iter().enumerate() {
        let arg = args
            .iter()
            .find(|a| a.name.as_deref() == Some(formal.name.as_str()))
            .or_else(|| args.get(idx))?;
        match &arg.value {
            Expression::Literal {
                ty,
                value: Some(Value::String(s)),
                ..
            } if ty == "int" => {
                let v = s.parse::<i64>().ok()?;
                out.push((int_lit(v), v.to_string()));
            }
            Expression::Variable { name, .. } => {
                if caller
                    .signature
                    .params
                    .iter()
                    .filter(|p| p.name == *name)
                    .count()
                    != 1
                {
                    return None;
                }
                let p_idx = caller
                    .signature
                    .params
                    .iter()
                    .position(|p| p.name == *name)?;
                out.push((format!("v{p_idx}"), name.clone()));
            }
            _ => return None,
        }
    }
    Some(out)
}

fn binders(n: usize) -> String {
    (0..n)
        .map(|i| format!("(v{i} : Int)"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn vars(n: usize) -> String {
    (0..n)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn int_lit(value: i64) -> String {
    format!("({value} : Int)")
}
