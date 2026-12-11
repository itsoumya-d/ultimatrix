use craft_core::{
    audit_from_source, audit_screen_contract, contrast_ratio, ContractSource, FileContractSource,
    UiAuditError, UiNodeContract, UiScreenContract, DEFAULT_FRAME_BUDGET_MS, DEFAULT_MIN_TOUCH_DP,
};
use std::path::PathBuf;

struct TimeoutContractSource;

impl ContractSource for TimeoutContractSource {
    fn load_contract(
        &self,
        _screen_id: &str,
        timeout_ms: u64,
    ) -> Result<UiScreenContract, UiAuditError> {
        Err(UiAuditError::SourceTimeout(timeout_ms))
    }
}

fn accessible_contract() -> UiScreenContract {
    UiScreenContract {
        screen_id: "account_summary".into(),
        fg_hex: "#111827".into(),
        bg_hex: "#FFFFFF".into(),
        frame_budget_ms: DEFAULT_FRAME_BUDGET_MS,
        min_touch_dp: DEFAULT_MIN_TOUCH_DP,
        nodes: vec![
            UiNodeContract {
                id: "hero_total".into(),
                role: "summary".into(),
                label: "Portfolio balance".into(),
                interactive: false,
                width_dp: 320.0,
                height_dp: 88.0,
                text_scale_safe: true,
                render_ms: 9.2,
            },
            UiNodeContract {
                id: "transfer_btn".into(),
                role: "button".into(),
                label: "Transfer funds".into(),
                interactive: true,
                width_dp: 48.0,
                height_dp: 48.0,
                text_scale_safe: true,
                render_ms: 12.4,
            },
        ],
    }
}

#[test]
fn normal_accessible_screen_contract_passes() {
    let report = audit_screen_contract(&accessible_contract()).expect("valid contract");
    assert!(report.passed);
    assert!(report.contrast_ok);
    assert_eq!(report.over_budget_frames, 0);
    assert!(report.defects.is_empty());
}

#[test]
fn empty_screen_id_or_nodes_rejected() {
    let mut no_id = accessible_contract();
    no_id.screen_id = "  ".into();
    assert_eq!(
        audit_screen_contract(&no_id).unwrap_err(),
        UiAuditError::EmptyScreenId
    );

    let mut no_nodes = accessible_contract();
    no_nodes.nodes.clear();
    assert_eq!(
        audit_screen_contract(&no_nodes).unwrap_err(),
        UiAuditError::EmptyNodes
    );
}

#[test]
fn malformed_hex_color_or_negative_dimension_rejected() {
    let mut bad_hex = accessible_contract();
    bad_hex.fg_hex = "#12ZZ00".into();
    assert!(matches!(
        audit_screen_contract(&bad_hex),
        Err(UiAuditError::MalformedColor(_))
    ));

    let mut bad_dim = accessible_contract();
    bad_dim.nodes[0].render_ms = -1.0;
    assert!(matches!(
        audit_screen_contract(&bad_dim),
        Err(UiAuditError::InvalidDimension { .. })
    ));
}

#[test]
fn boundary_contrast_touch_target_and_16ms_frame_budget() {
    let mut boundary = accessible_contract();
    boundary.fg_hex = "#767676".into();
    boundary.nodes[1].width_dp = 44.0;
    boundary.nodes[1].height_dp = 44.0;
    boundary.nodes[1].render_ms = 16.0;
    let pass_report = audit_screen_contract(&boundary).expect("exact boundary passes");
    assert!(pass_report.passed);
    assert_eq!(pass_report.over_budget_frames, 0);

    boundary.fg_hex = "#777777".into();
    boundary.nodes[1].height_dp = 43.0;
    boundary.nodes[1].render_ms = 16.1;
    let fail_report = audit_screen_contract(&boundary).expect("just outside boundary flagged");
    assert!(!fail_report.passed);
    assert!(!fail_report.contrast_ok);
    assert_eq!(fail_report.over_budget_frames, 1);
}

#[test]
fn failing_contract_source_returns_clear_error() {
    let timeout_err =
        audit_from_source(&TimeoutContractSource, "home", 1_500).expect_err("timeout");
    assert_eq!(timeout_err, UiAuditError::SourceTimeout(1_500));

    let missing_source = FileContractSource {
        path: PathBuf::from("nonexistent/ui_contract.json"),
    };
    let missing_err = audit_from_source(&missing_source, "home", 1_500).expect_err("missing file");
    assert!(matches!(missing_err, UiAuditError::SourceUnavailable(_)));
}

#[test]
fn property_contrast_symmetry_and_frame_budget_monotonicity() {
    let pairs = [
        ("#111827", "#FFFFFF"),
        ("#0F766E", "#F8FAFC"),
        ("#767676", "#FFFFFF"),
    ];
    for (fg, bg) in pairs {
        let ab = contrast_ratio(fg, bg).expect("fg/bg ratio");
        let ba = contrast_ratio(bg, fg).expect("bg/fg ratio");
        assert!((ab - ba).abs() < 1e-9);
        assert!((1.0..=21.0).contains(&ab));
    }

    let mut c = accessible_contract();
    c.nodes[0].render_ms = 18.0;
    c.nodes[1].render_ms = 12.0;
    let loose = audit_screen_contract(&c).expect("16ms budget");
    c.frame_budget_ms = 10.0;
    let tight = audit_screen_contract(&c).expect("10ms budget");
    assert!(tight.over_budget_frames >= loose.over_budget_frames);
}

#[test]
fn before_after_screen_frame_budget_and_a11y_measurement() {
    let broken = UiScreenContract {
        screen_id: "portfolio_overview_v2".into(),
        fg_hex: "#94A3B8".into(),
        bg_hex: "#FFFFFF".into(),
        frame_budget_ms: DEFAULT_FRAME_BUDGET_MS,
        min_touch_dp: DEFAULT_MIN_TOUCH_DP,
        nodes: vec![
            UiNodeContract {
                id: "balance_card".into(),
                role: "summary".into(),
                label: "Balance".into(),
                interactive: false,
                width_dp: 320.0,
                height_dp: 88.0,
                text_scale_safe: false,
                render_ms: 21.4,
            },
            UiNodeContract {
                id: "add_funds_cta".into(),
                role: "button".into(),
                label: "".into(),
                interactive: true,
                width_dp: 36.0,
                height_dp: 36.0,
                text_scale_safe: true,
                render_ms: 19.8,
            },
            UiNodeContract {
                id: "sparkline_tile".into(),
                role: "chart".into(),
                label: "Return chart".into(),
                interactive: false,
                width_dp: 300.0,
                height_dp: 120.0,
                text_scale_safe: true,
                render_ms: 24.5,
            },
        ],
    };
    let before = audit_screen_contract(&broken).expect("before report");
    assert_eq!(before.over_budget_frames, 3);
    assert!(!before.passed);

    let after_source = FileContractSource {
        path: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/ui_contract.json"),
    };
    let after = audit_from_source(&after_source, "portfolio_overview_v2", 1_000)
        .expect("after report from fixture");
    assert_eq!(after.over_budget_frames, 0);
    assert!(after.passed);
}
