use craft_core::{load_rubric, repair_output, repair_output_to_ledger, verify_output, Rubric};
use serde_json::{json, Value};

fn broken_mechanical_fixture() -> Value {
    json!({
        "targets": [" shadow-fight ", "parkour\n"],
        "metrics": {
            "task_velocity": -2.0,
            "churn_rate": 1.4,
            "cognitive_friction": 0.25,
            "viral_retention": 1.2,
            "edge_case_survival": -0.1
        },
        "blueprint": {
            "interaction_paradigm": " adaptive zero-latency UI ",
            "architecture_notes": "  stub blueprint  ",
            "critical_defects_remaining": 0
        }
    })
}

fn valid_fixture() -> Value {
    json!({
        "targets": ["shadow-fight", "parkour"],
        "metrics": {
            "task_velocity": 0.88,
            "churn_rate": 0.12,
            "cognitive_friction": 0.15,
            "viral_retention": 0.72,
            "edge_case_survival": 0.91
        },
        "blueprint": {
            "interaction_paradigm": "adaptive zero-latency UI",
            "resolved_bugs": ["stub resolved"],
            "fused_mechanics": [],
            "architecture_notes": "stub blueprint",
            "critical_defects_remaining": 0
        },
        "ledger": {
            "top_bugs": []
        }
    })
}

#[test]
fn test_mechanical_broken_fixture_repairs_and_passes() {
    let rubric = load_rubric(None).expect("load default rubric");
    let broken = broken_mechanical_fixture();
    let v_before = verify_output(&broken, &rubric).expect("verify before");
    assert_eq!(v_before.score, 35);
    assert!(!v_before.passed);

    let dir = std::env::temp_dir().join("ultimatrix_verify_repair_test_ledger.jsonl");
    let _ = std::fs::remove_file(&dir);
    let rep = repair_output_to_ledger(&broken, &rubric, 3, Some(&dir)).expect("repair succeeds");
    assert_eq!(rep.score_before, 35);
    assert_eq!(rep.score_after, 100);
    assert!(rep.passed);
    assert_eq!(rep.rounds, 1);
    assert_eq!(rep.ledger.len(), 1);
    assert!(rep.reported_issues.is_empty());

    let ledger_text = std::fs::read_to_string(&dir).expect("ledger written");
    let lines: Vec<&str> = ledger_text.lines().collect();
    assert_eq!(lines.len(), 1);
    let parsed: Value = serde_json::from_str(lines[0]).expect("valid jsonl line");
    assert_eq!(parsed["score_before"], 35);
    assert_eq!(parsed["score_after"], 100);
    let _ = std::fs::remove_file(&dir);
}

#[test]
fn test_non_mechanical_fault_reported_and_left_untouched() {
    let rubric = load_rubric(None).expect("load default rubric");
    let human_fault = json!({
        "targets": [],
        "metrics": {
            "task_velocity": 0.8,
            "churn_rate": 0.1,
            "cognitive_friction": 0.1,
            "viral_retention": 0.7,
            "edge_case_survival": 0.9
        },
        "blueprint": {
            "interaction_paradigm": "adaptive UI",
            "resolved_bugs": [],
            "fused_mechanics": [],
            "architecture_notes": "notes",
            "critical_defects_remaining": 2
        },
        "ledger": {
            "top_bugs": []
        }
    });
    let rep = repair_output(&human_fault, &rubric, 3).expect("repair runs cleanly");
    assert!(!rep.passed);
    assert_eq!(rep.score_before, 65);
    assert_eq!(rep.score_after, 65);
    assert_eq!(rep.output["targets"], json!([]));
    assert_eq!(rep.output["blueprint"]["critical_defects_remaining"], 2);
    assert_eq!(rep.reported_issues.len(), 2);
}

#[test]
fn test_empty_and_malformed_input_fails_cleanly() {
    let rubric = load_rubric(None).expect("load rubric");
    assert!(verify_output(&json!([]), &rubric).is_err());
    assert!(verify_output(&json!("not-an-object"), &rubric).is_err());
}

#[test]
fn test_bad_rubric_weights_rejected() {
    let bad: Rubric = serde_json::from_value(json!({
        "pass_threshold": 80,
        "max_rounds": 3,
        "checks": [
            {"id": "targets_non_empty", "weight": 50, "mechanical": false, "threshold": 1, "description": "x"}
        ]
    }))
    .expect("deserialize");
    assert!(verify_output(&valid_fixture(), &bad).is_err());
}

#[test]
fn test_already_passing_fixture_takes_zero_rounds() {
    let rubric = load_rubric(None).expect("load rubric");
    let valid = valid_fixture();
    let rep = repair_output(&valid, &rubric, 3).expect("repair");
    assert!(rep.passed);
    assert_eq!(rep.score_before, 100);
    assert_eq!(rep.score_after, 100);
    assert_eq!(rep.rounds, 0);
    assert!(rep.fixes_applied.is_empty());
    assert!(rep.ledger.is_empty());
}

#[test]
fn test_max_rounds_capped_at_three() {
    let rubric = load_rubric(None).expect("load rubric");
    let mixed = json!({
        "targets": [],
        "metrics": {
            "task_velocity": 1.0,
            "churn_rate": 1.5,
            "cognitive_friction": 0.2,
            "viral_retention": 0.5,
            "edge_case_survival": 0.8
        },
        "blueprint": {
            "interaction_paradigm": "ui",
            "resolved_bugs": [],
            "fused_mechanics": [],
            "architecture_notes": "notes",
            "critical_defects_remaining": 1
        },
        "ledger": {"top_bugs": []}
    });
    let rep = repair_output(&mixed, &rubric, 10).expect("capped at 3");
    assert!(rep.rounds <= 3);
    assert!(!rep.passed);
}
