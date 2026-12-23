//! Content-addressed proof certificate cache and `knowledge-links.json`
//! emitter for the SKILL proof pipeline.
//!
//! Offline `checked` results are NEVER written as `proved` in
//! `knowledge-links.json` — only Lean-verified theorems get `proved`.

use std::path::Path;

use serde::Serialize;

use crate::sha256_hex;
use crate::skill::ir::Plan;
use crate::skill::Verdict;

pub const CERT_SCHEMA: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClaimRecord {
    pub id: String,
    pub function: String,
    pub function_id: String,
    pub unit_id: String,
    pub status: Verdict,
    pub decided_by: String,
    pub source_line: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Certificate {
    pub key: String,
    pub status: Verdict,
    pub tier: &'static str,
    pub source_sha256: String,
    pub analysis_digest: String,
    pub library_sha256: String,
    pub toolchain: String,
    pub module_sha256: String,
    pub claims: Vec<ClaimRecord>,
    pub span_map: Vec<(u32, u32)>,
    pub tool_version: String,
}

pub fn cache_key(
    source_sha256: &str,
    plan_sha256: &str,
    library_sha256: &str,
    toolchain: &str,
    tool_version: &str,
) -> String {
    let material =
        format!("{source_sha256}\0{plan_sha256}\0{library_sha256}\0{toolchain}\0{tool_version}");
    sha256_hex(material.as_bytes())
}

impl Certificate {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "schema": "marqdo.skill-certificate",
            "schema_version": CERT_SCHEMA,
            "key": self.key,
            "status": self.status.as_str(),
            "tier": self.tier,
            "source_sha256": self.source_sha256,
            "analysis_digest": self.analysis_digest,
            "library_sha256": self.library_sha256,
            "toolchain": self.toolchain,
            "module_sha256": self.module_sha256,
            "claims": self.claims.iter().map(|c| serde_json::json!({
                "id": c.id,
                "function": c.function,
                "function_id": c.function_id,
                "unit_id": c.unit_id,
                "status": c.status.as_str(),
                "decided_by": c.decided_by,
                "source_line": c.source_line,
            })).collect::<Vec<_>>(),
            "span_map": self.span_map.iter().map(|(l, m)| serde_json::json!({
                "lean_line": l,
                "mq_line": m,
            })).collect::<Vec<_>>(),
            "tool_version": self.tool_version,
        })
    }

    pub fn from_json(value: &serde_json::Value) -> Option<Certificate> {
        if value.get("schema_version")?.as_u64()? != CERT_SCHEMA as u64 {
            return None;
        }
        let status = parse_verdict(value.get("status")?.as_str()?)?;
        let claims = value
            .get("claims")?
            .as_array()?
            .iter()
            .map(|c| {
                Some(ClaimRecord {
                    id: c.get("id")?.as_str()?.to_string(),
                    function: c.get("function")?.as_str()?.to_string(),
                    function_id: c.get("function_id")?.as_str()?.to_string(),
                    unit_id: c.get("unit_id")?.as_str()?.to_string(),
                    status: parse_verdict(c.get("status")?.as_str()?)?,
                    decided_by: c.get("decided_by")?.as_str()?.to_string(),
                    source_line: c
                        .get("source_line")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u32),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let span_map = value
            .get("span_map")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|e| {
                        Some((
                            e.get("lean_line")?.as_u64()? as u32,
                            e.get("mq_line")?.as_u64()? as u32,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Certificate {
            key: value.get("key")?.as_str()?.to_string(),
            status,
            tier: match value.get("tier")?.as_str()? {
                "lean" => "lean",
                "offline" => "offline",
                _ => "none",
            },
            source_sha256: value.get("source_sha256")?.as_str()?.to_string(),
            analysis_digest: value.get("analysis_digest")?.as_str()?.to_string(),
            library_sha256: value.get("library_sha256")?.as_str()?.to_string(),
            toolchain: value.get("toolchain")?.as_str()?.to_string(),
            module_sha256: value.get("module_sha256")?.as_str()?.to_string(),
            claims,
            span_map,
            tool_version: value.get("tool_version")?.as_str()?.to_string(),
        })
    }
}

fn parse_verdict(s: &str) -> Option<Verdict> {
    match s {
        "proved" => Some(Verdict::Proved),
        "checked" => Some(Verdict::Checked),
        "unverified" => Some(Verdict::Unverified),
        "unproved" => Some(Verdict::Unproved),
        "rejected" => Some(Verdict::Rejected),
        "error" => Some(Verdict::Error),
        _ => None,
    }
}

pub fn load(artifact_dir: &Path, key: &str) -> Option<Certificate> {
    let raw = std::fs::read_to_string(artifact_dir.join("certificate.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let cert = Certificate::from_json(&value)?;
    (cert.key == key).then_some(cert)
}

pub fn store(artifact_dir: &Path, cert: &Certificate) -> Result<(), String> {
    std::fs::create_dir_all(artifact_dir)
        .map_err(|e| format!("cannot create {}: {e}", artifact_dir.display()))?;
    let path = artifact_dir.join("certificate.json");
    let tmp = artifact_dir.join(".certificate.json.tmp");
    let text = serde_json::to_string_pretty(&cert.to_json())
        .map_err(|e| format!("cannot serialize certificate: {e}"))?;
    std::fs::write(&tmp, text + "\n")
        .map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("cannot rename {}: {e}", path.display()))?;
    Ok(())
}

/// Emit `knowledge-links.json` binding theorem declarations to canonical 3.x
/// `FunctionId` / `UnitId` identities and verified certificate digests.
pub fn write_knowledge_links(
    artifact_dir: &Path,
    plan: &Plan,
    cert: &Certificate,
) -> Result<String, String> {
    let cert_bytes = std::fs::read(artifact_dir.join("certificate.json"))
        .map_err(|e| format!("cannot read certificate.json: {e}"))?;
    let cert_sha = sha256_hex(&cert_bytes);
    let mut links = Vec::new();
    for fun in &plan.functions {
        for claim in &fun.claims {
            let record = cert
                .claims
                .iter()
                .find(|c| c.function == fun.name && c.id == claim.id);
            let status = record.map(|c| c.status).unwrap_or(Verdict::Unverified);
            let decided_by = record.map(|c| c.decided_by.as_str()).unwrap_or("none");
            let claim_anchor_id = format!(
                "{}#claim-{}",
                fun.id,
                &sha256_hex(claim.id.as_bytes())[..16]
            );
            // Only Lean-verified certificates are usable as proved evidence.
            let proof_state = if status == Verdict::Proved && decided_by == "lean" {
                "proved"
            } else {
                status.as_str()
            };
            links.push(serde_json::json!({
                "claim_anchor_id": claim_anchor_id,
                "claim_id": claim.id,
                "function": fun.name,
                "function_id": fun.id,
                "unit_id": fun.unit_id,
                "premise": claim.premise,
                "conclusion": claim.conclusion,
                "status": proof_state,
                "decided_by": decided_by,
                "usable_as_proved": proof_state == "proved",
                "source_sha256": plan.source_sha256,
                "analysis_digest": plan.analysis_digest,
                "library_sha256": cert.library_sha256,
                "certificate_sha256": cert_sha,
            }));
        }
    }
    let payload = serde_json::json!({
        "schema": "marqdo.knowledge-links",
        "schema_version": 1,
        "module": plan.module,
        "source_sha256": plan.source_sha256,
        "analysis_digest": plan.analysis_digest,
        "links": links,
    });
    let path = artifact_dir.join("knowledge-links.json");
    let text = serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("cannot serialize knowledge-links: {e}"))?;
    std::fs::write(&path, text + "\n")
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path.display().to_string())
}
