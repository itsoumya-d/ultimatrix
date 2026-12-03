use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use thiserror::Error;

const DEFAULT_RUBRIC_JSON: &str = include_str!("../../../rubric.json");

#[derive(Debug, Error)]
pub enum VerifyRepairError {
    #[error("failed to read rubric file: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid rubric: {0}")]
    InvalidRubric(String),
    #[error("invalid payload: {0}")]
    InvalidPayload(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RubricCheck {
    pub id: String,
    pub weight: u32,
    pub mechanical: bool,
    pub threshold: Value,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rubric {
    pub pass_threshold: u32,
    pub max_rounds: usize,
    pub checks: Vec<RubricCheck>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CheckResult {
    pub id: String,
    pub passed: bool,
    pub weight: u32,
    pub mechanical: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationResult {
    pub score: u32,
    pub passed: bool,
    pub threshold: u32,
    pub checks: Vec<CheckResult>,
    pub mechanical_issues: Vec<String>,
    pub reported_issues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub round: usize,
    pub score_before: u32,
    pub score_after: u32,
    pub fixes_applied: Vec<String>,
    pub reported_issues: Vec<String>,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepairResult {
    pub output: Value,
    pub score_before: u32,
    pub score_after: u32,
    pub passed: bool,
    pub rounds: usize,
    pub fixes_applied: Vec<String>,
    pub reported_issues: Vec<String>,
    pub ledger: Vec<String>,
}

pub fn load_rubric(path: Option<&Path>) -> Result<Rubric, VerifyRepairError> {
    let raw = match path {
        Some(p) => fs::read_to_string(p)?,
        None => DEFAULT_RUBRIC_JSON.to_string(),
    };
    let rubric: Rubric = serde_json::from_str(&raw)?;
    validate_rubric(&rubric)?;
    Ok(rubric)
}

fn validate_rubric(rubric: &Rubric) -> Result<(), VerifyRepairError> {
    let total: u32 = rubric.checks.iter().map(|c| c.weight).sum();
    if total != 100 {
        return Err(VerifyRepairError::InvalidRubric(format!(
            "rubric weights must sum to 100, got {total}"
        )));
    }
    if rubric.pass_threshold > 100 || rubric.max_rounds == 0 {
        return Err(VerifyRepairError::InvalidRubric(
            "pass_threshold must be <= 100 and max_rounds >= 1".to_string(),
        ));
    }
    Ok(())
}

fn check_targets_non_empty(payload: &Value) -> (bool, String) {
    match payload.get("targets").and_then(Value::as_array) {
        Some(arr)
            if arr
                .iter()
                .any(|v| v.as_str().is_some_and(|s| !s.trim().is_empty())) =>
        {
            (true, "targets array is non-empty".to_string())
        }
        _ => (
            false,
            "targets array is missing or empty (human input required)".to_string(),
        ),
    }
}

fn check_targets_trimmed(payload: &Value) -> (bool, String) {
    match payload.get("targets").and_then(Value::as_array) {
        Some(arr)
            if arr
                .iter()
                .all(|v| v.as_str().is_some_and(|s| !s.is_empty() && s == s.trim())) =>
        {
            (true, "all target strings trimmed".to_string())
        }
        _ => (
            false,
            "targets contain leading/trailing whitespace or non-strings".to_string(),
        ),
    }
}

fn check_metrics_unit_bounds(payload: &Value) -> (bool, String) {
    let Some(metrics) = payload.get("metrics").and_then(Value::as_object) else {
        return (false, "metrics object is missing".to_string());
    };
    let Some(vel) = metrics.get("task_velocity").and_then(Value::as_f64) else {
        return (false, "metrics.task_velocity missing".to_string());
    };
    if !vel.is_finite() || vel < 0.0 {
        return (false, format!("metrics.task_velocity ({vel}) < 0"));
    }
    for key in [
        "churn_rate",
        "cognitive_friction",
        "viral_retention",
        "edge_case_survival",
    ] {
        let Some(v) = metrics.get(key).and_then(Value::as_f64) else {
            return (false, format!("metrics.{key} missing"));
        };
        if !v.is_finite() || !(0.0..=1.0).contains(&v) {
            return (false, format!("metrics.{key} ({v}) outside [0.0, 1.0]"));
        }
    }
    (true, "all metrics finite and within bounds".to_string())
}

fn check_schema_arrays_present(payload: &Value) -> (bool, String) {
    let bp = payload.get("blueprint");
    let resolved_ok = bp
        .and_then(|v| v.get("resolved_bugs"))
        .is_some_and(Value::is_array);
    let fused_ok = bp
        .and_then(|v| v.get("fused_mechanics"))
        .is_some_and(Value::is_array);
    let ledger_ok = payload
        .get("ledger")
        .and_then(|v| v.get("top_bugs"))
        .is_some_and(Value::is_array);
    if resolved_ok && fused_ok && ledger_ok {
        (true, "blueprint and ledger arrays present".to_string())
    } else {
        (false, "missing blueprint/ledger array fields".to_string())
    }
}

fn check_blueprint_notes_normalized(payload: &Value) -> (bool, String) {
    let Some(bp) = payload.get("blueprint").and_then(Value::as_object) else {
        return (false, "blueprint object missing".to_string());
    };
    let para_ok = bp
        .get("interaction_paradigm")
        .and_then(Value::as_str)
        .is_some_and(|s| s == s.trim());
    let notes_ok = bp
        .get("architecture_notes")
        .and_then(Value::as_str)
        .is_some_and(|s| s == s.trim());
    if para_ok && notes_ok {
        (true, "blueprint strings normalized".to_string())
    } else {
        (
            false,
            "blueprint text has un-trimmed whitespace".to_string(),
        )
    }
}

fn check_blueprint_defects_zero(payload: &Value) -> (bool, String) {
    let Some(bp) = payload.get("blueprint").and_then(Value::as_object) else {
        return (
            false,
            "blueprint missing (human review required)".to_string(),
        );
    };
    let para = bp
        .get("interaction_paradigm")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let defects = bp.get("critical_defects_remaining").and_then(Value::as_u64);
    match defects {
        Some(0) if !para.is_empty() => (true, "zero critical defects remaining".to_string()),
        Some(n) if n > 0 => (
            false,
            format!("blueprint still reports {n} critical_defects_remaining (human fix required)"),
        ),
        _ => (
            false,
            "missing non-empty interaction_paradigm or critical_defects_remaining".to_string(),
        ),
    }
}

fn eval_check(check_id: &str, payload: &Value) -> (bool, String) {
    match check_id {
        "targets_non_empty" => check_targets_non_empty(payload),
        "targets_trimmed" => check_targets_trimmed(payload),
        "metrics_unit_bounds" => check_metrics_unit_bounds(payload),
        "schema_arrays_present" => check_schema_arrays_present(payload),
        "blueprint_notes_normalized" => check_blueprint_notes_normalized(payload),
        "blueprint_defects_zero" => check_blueprint_defects_zero(payload),
        other => (false, format!("unknown rubric check '{other}'")),
    }
}

pub fn verify_output(
    payload: &Value,
    rubric: &Rubric,
) -> Result<VerificationResult, VerifyRepairError> {
    validate_rubric(rubric)?;
    if !payload.is_object() {
        return Err(VerifyRepairError::InvalidPayload(
            "expected JSON object at root".to_string(),
        ));
    }

    let mut score: u32 = 0;
    let mut checks = Vec::with_capacity(rubric.checks.len());
    let mut mechanical_issues = Vec::new();
    let mut reported_issues = Vec::new();

    for rule in &rubric.checks {
        let (ok, detail) = eval_check(&rule.id, payload);
        if ok {
            score += rule.weight;
        } else if rule.mechanical {
            mechanical_issues.push(format!("{}: {detail}", rule.id));
        } else {
            reported_issues.push(format!("{}: {detail}", rule.id));
        }
        checks.push(CheckResult {
            id: rule.id.clone(),
            passed: ok,
            weight: rule.weight,
            mechanical: rule.mechanical,
            detail,
        });
    }

    Ok(VerificationResult {
        score,
        passed: score >= rubric.pass_threshold,
        threshold: rubric.pass_threshold,
        checks,
        mechanical_issues,
        reported_issues,
    })
}

fn repair_targets_trimmed(doc: &mut Value) -> Option<String> {
    let arr = doc.get_mut("targets")?.as_array_mut()?;
    let mut changed = false;
    for item in arr.iter_mut() {
        if let Some(s) = item.as_str() {
            let trimmed = s.trim();
            if trimmed != s {
                *item = Value::String(trimmed.to_string());
                changed = true;
            }
        }
    }
    if changed {
        Some("trimmed whitespace in targets".to_string())
    } else {
        None
    }
}

fn repair_metrics_bounds(doc: &mut Value) -> Option<String> {
    let metrics = doc.get_mut("metrics")?.as_object_mut()?;
    let mut changed = false;
    if let Some(vel) = metrics.get("task_velocity").and_then(Value::as_f64) {
        if vel < 0.0 {
            metrics.insert("task_velocity".to_string(), json!(0.0));
            changed = true;
        }
    }
    for key in [
        "churn_rate",
        "cognitive_friction",
        "viral_retention",
        "edge_case_survival",
    ] {
        if let Some(v) = metrics.get(key).and_then(Value::as_f64) {
            let clamped = v.clamp(0.0, 1.0);
            if (clamped - v).abs() > f64::EPSILON {
                metrics.insert(key.to_string(), json!(clamped));
                changed = true;
            }
        }
    }
    if changed {
        Some("clamped out-of-range metrics values".to_string())
    } else {
        None
    }
}

fn repair_schema_arrays(doc: &mut Value) -> Option<String> {
    let root = doc.as_object_mut()?;
    let mut changed = false;

    if let Some(bp) = root.get_mut("blueprint").and_then(Value::as_object_mut) {
        for field in ["resolved_bugs", "fused_mechanics"] {
            if !bp.get(field).is_some_and(Value::is_array) {
                bp.insert(field.to_string(), json!([]));
                changed = true;
            }
        }
    }

    if !root.get("ledger").is_some_and(Value::is_object) {
        root.insert("ledger".to_string(), json!({"top_bugs": []}));
        changed = true;
    } else if let Some(ledger) = root.get_mut("ledger").and_then(Value::as_object_mut) {
        if !ledger.get("top_bugs").is_some_and(Value::is_array) {
            ledger.insert("top_bugs".to_string(), json!([]));
            changed = true;
        }
    }

    if changed {
        Some("populated missing blueprint/ledger array containers".to_string())
    } else {
        None
    }
}

fn repair_blueprint_notes(doc: &mut Value) -> Option<String> {
    let bp = doc.get_mut("blueprint")?.as_object_mut()?;
    let mut changed = false;
    for field in ["interaction_paradigm", "architecture_notes"] {
        if let Some(s) = bp.get(field).and_then(Value::as_str) {
            let trimmed = s.trim();
            if trimmed != s {
                bp.insert(field.to_string(), Value::String(trimmed.to_string()));
                changed = true;
            }
        }
    }
    if changed {
        Some("normalized whitespace on blueprint strings".to_string())
    } else {
        None
    }
}

pub fn repair_output(
    payload: &Value,
    rubric: &Rubric,
    max_rounds: usize,
) -> Result<RepairResult, VerifyRepairError> {
    repair_output_to_ledger(payload, rubric, max_rounds, None)
}

pub fn repair_output_to_ledger(
    payload: &Value,
    rubric: &Rubric,
    max_rounds: usize,
    ledger_path: Option<&Path>,
) -> Result<RepairResult, VerifyRepairError> {
    let initial = verify_output(payload, rubric)?;
    let score_before = initial.score;
    let mut current = payload.clone();
    let mut current_eval = initial;
    let mut all_fixes = Vec::new();
    let mut ledger = Vec::new();
    let limit = max_rounds.min(rubric.max_rounds).min(3);
    let mut rounds_run = 0;

    while !current_eval.passed && rounds_run < limit && !current_eval.mechanical_issues.is_empty() {
        let round_score_before = current_eval.score;
        let mut round_fixes = Vec::new();
        for issue in &current_eval.mechanical_issues {
            let id = issue.split(':').next().unwrap_or("");
            let fix = match id {
                "targets_trimmed" => repair_targets_trimmed(&mut current),
                "metrics_unit_bounds" => repair_metrics_bounds(&mut current),
                "schema_arrays_present" => repair_schema_arrays(&mut current),
                "blueprint_notes_normalized" => repair_blueprint_notes(&mut current),
                _ => None,
            };
            if let Some(msg) = fix {
                round_fixes.push(msg);
            }
        }
        if round_fixes.is_empty() {
            break;
        }
        rounds_run += 1;
        current_eval = verify_output(&current, rubric)?;
        all_fixes.extend(round_fixes.clone());

        let entry = LedgerEntry {
            round: rounds_run,
            score_before: round_score_before,
            score_after: current_eval.score,
            fixes_applied: round_fixes,
            reported_issues: current_eval.reported_issues.clone(),
            passed: current_eval.passed,
        };
        let line = serde_json::to_string(&entry)?;
        if let Some(path) = ledger_path {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut f = OpenOptions::new().create(true).append(true).open(path)?;
            writeln!(f, "{line}")?;
        }
        ledger.push(line);
    }

    Ok(RepairResult {
        output: current,
        score_before,
        score_after: current_eval.score,
        passed: current_eval.passed,
        rounds: rounds_run,
        fixes_applied: all_fixes,
        reported_issues: current_eval.reported_issues,
        ledger,
    })
}
