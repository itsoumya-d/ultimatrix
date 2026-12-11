//! Design-system token and screen-contract accessibility/frame-budget auditor.
//!
//! Validates color contrast (WCAG 2.1/2.2 relative luminance), interactive
//! touch-target bounds, accessible labels, dynamic text scaling, and per-node
//! frame render budgets without hidden network calls or external runtime deps.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use thiserror::Error;

pub const WCAG_AA_TEXT_CONTRAST: f64 = 4.5;
pub const DEFAULT_MIN_TOUCH_DP: f64 = 44.0;
pub const DEFAULT_FRAME_BUDGET_MS: f64 = 16.0;

#[derive(Debug, Error, PartialEq)]
pub enum UiAuditError {
    #[error("screen_id cannot be empty")]
    EmptyScreenId,
    #[error("screen contract contains no UI nodes")]
    EmptyNodes,
    #[error("malformed hex color '{0}': expected #RRGGBB")]
    MalformedColor(String),
    #[error("invalid dimension on node '{node_id}': {reason}")]
    InvalidDimension { node_id: String, reason: String },
    #[error("contract source timed out after {0}ms")]
    SourceTimeout(u64),
    #[error("contract source unavailable: {0}")]
    SourceUnavailable(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiNodeContract {
    pub id: String,
    pub role: String,
    pub label: String,
    pub interactive: bool,
    pub width_dp: f64,
    pub height_dp: f64,
    pub text_scale_safe: bool,
    pub render_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiScreenContract {
    pub screen_id: String,
    pub fg_hex: String,
    pub bg_hex: String,
    pub frame_budget_ms: f64,
    pub min_touch_dp: f64,
    pub nodes: Vec<UiNodeContract>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiAuditDefect {
    pub code: String,
    pub node_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiAuditReport {
    pub screen_id: String,
    pub contrast_ratio: f64,
    pub contrast_ok: bool,
    pub over_budget_frames: usize,
    pub defects: Vec<UiAuditDefect>,
    pub passed: bool,
}

/// Source abstraction for loading screen contracts from disk or a BFF service.
pub trait ContractSource {
    fn load_contract(
        &self,
        screen_id: &str,
        timeout_ms: u64,
    ) -> Result<UiScreenContract, UiAuditError>;
}

/// JSON-file backed contract loader for offline audits and CI gates.
pub struct FileContractSource {
    pub path: PathBuf,
}

impl ContractSource for FileContractSource {
    fn load_contract(
        &self,
        screen_id: &str,
        timeout_ms: u64,
    ) -> Result<UiScreenContract, UiAuditError> {
        if timeout_ms == 0 {
            return Err(UiAuditError::SourceTimeout(0));
        }
        let raw = fs::read_to_string(&self.path).map_err(|err| {
            UiAuditError::SourceUnavailable(format!("{}: {err}", self.path.display()))
        })?;
        let mut contract: UiScreenContract = serde_json::from_str(&raw)
            .map_err(|err| UiAuditError::SourceUnavailable(format!("invalid JSON: {err}")))?;
        if contract.screen_id.trim().is_empty() {
            contract.screen_id = screen_id.to_string();
        }
        Ok(contract)
    }
}

/// Parses `#RRGGBB` hex colors strictly into RGB byte tuples.
pub fn parse_hex_rgb(hex: &str) -> Result<(u8, u8, u8), UiAuditError> {
    let trimmed = hex.trim();
    if trimmed.len() != 7 || !trimmed.starts_with('#') {
        return Err(UiAuditError::MalformedColor(hex.to_string()));
    }
    let parse_byte = |slice: &str| {
        u8::from_str_radix(slice, 16).map_err(|_| UiAuditError::MalformedColor(hex.to_string()))
    };
    Ok((
        parse_byte(&trimmed[1..3])?,
        parse_byte(&trimmed[3..5])?,
        parse_byte(&trimmed[5..7])?,
    ))
}

/// Computes WCAG relative luminance in `[0.0, 1.0]` for an sRGB triple.
pub fn relative_luminance(rgb: (u8, u8, u8)) -> f64 {
    let channel = |v: u8| {
        let srgb = f64::from(v) / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb.0) + 0.7152 * channel(rgb.1) + 0.0722 * channel(rgb.2)
}

/// Computes WCAG 2.1 contrast ratio `(L1 + 0.05) / (L2 + 0.05)` in `[1.0, 21.0]`.
pub fn contrast_ratio(fg_hex: &str, bg_hex: &str) -> Result<f64, UiAuditError> {
    let l_fg = relative_luminance(parse_hex_rgb(fg_hex)?);
    let l_bg = relative_luminance(parse_hex_rgb(bg_hex)?);
    let (lighter, darker) = if l_fg >= l_bg {
        (l_fg, l_bg)
    } else {
        (l_bg, l_fg)
    };
    Ok((lighter + 0.05) / (darker + 0.05))
}

/// Audits a screen contract for WCAG contrast, touch targets, labels, text scaling, and frame budget.
pub fn audit_screen_contract(contract: &UiScreenContract) -> Result<UiAuditReport, UiAuditError> {
    let screen_id = contract.screen_id.trim();
    if screen_id.is_empty() {
        return Err(UiAuditError::EmptyScreenId);
    }
    if contract.nodes.is_empty() {
        return Err(UiAuditError::EmptyNodes);
    }
    if !contract.frame_budget_ms.is_finite() || contract.frame_budget_ms <= 0.0 {
        return Err(UiAuditError::InvalidDimension {
            node_id: screen_id.to_string(),
            reason: "frame_budget_ms must be positive and finite".into(),
        });
    }
    if !contract.min_touch_dp.is_finite() || contract.min_touch_dp <= 0.0 {
        return Err(UiAuditError::InvalidDimension {
            node_id: screen_id.to_string(),
            reason: "min_touch_dp must be positive and finite".into(),
        });
    }

    let ratio = contrast_ratio(&contract.fg_hex, &contract.bg_hex)?;
    let contrast_ok = ratio >= WCAG_AA_TEXT_CONTRAST;
    let mut defects = Vec::new();
    if !contrast_ok {
        defects.push(UiAuditDefect {
            code: "contrast_below_aa".into(),
            node_id: None,
            message: format!("contrast {ratio:.2}:1 is below {WCAG_AA_TEXT_CONTRAST:.1}:1"),
        });
    }

    let mut over_budget_frames = 0usize;
    for node in &contract.nodes {
        let node_id = node.id.trim();
        if node_id.is_empty() {
            return Err(UiAuditError::InvalidDimension {
                node_id: "<empty>".into(),
                reason: "node id cannot be empty".into(),
            });
        }
        if !node.width_dp.is_finite()
            || node.width_dp <= 0.0
            || !node.height_dp.is_finite()
            || node.height_dp <= 0.0
            || !node.render_ms.is_finite()
            || node.render_ms < 0.0
        {
            return Err(UiAuditError::InvalidDimension {
                node_id: node_id.to_string(),
                reason: "dimensions must be positive and render_ms non-negative".into(),
            });
        }
        if node.interactive && node.label.trim().is_empty() {
            defects.push(UiAuditDefect {
                code: "missing_semantic_label".into(),
                node_id: Some(node_id.to_string()),
                message: "interactive element lacks non-empty accessibility label".into(),
            });
        }
        if node.interactive
            && (node.width_dp < contract.min_touch_dp || node.height_dp < contract.min_touch_dp)
        {
            defects.push(UiAuditDefect {
                code: "touch_target_too_small".into(),
                node_id: Some(node_id.to_string()),
                message: format!(
                    "target {}x{}dp below minimum {}dp",
                    node.width_dp, node.height_dp, contract.min_touch_dp
                ),
            });
        }
        if !node.text_scale_safe {
            defects.push(UiAuditDefect {
                code: "text_scale_unsafe".into(),
                node_id: Some(node_id.to_string()),
                message: "layout disables dynamic text scaling".into(),
            });
        }
        if node.render_ms > contract.frame_budget_ms {
            over_budget_frames += 1;
            defects.push(UiAuditDefect {
                code: "frame_budget_exceeded".into(),
                node_id: Some(node_id.to_string()),
                message: format!(
                    "render {:.1}ms exceeds {:.1}ms frame budget",
                    node.render_ms, contract.frame_budget_ms
                ),
            });
        }
    }

    let passed = defects.is_empty();
    Ok(UiAuditReport {
        screen_id: screen_id.to_string(),
        contrast_ratio: ratio,
        contrast_ok,
        over_budget_frames,
        defects,
        passed,
    })
}

/// Loads a screen contract from `ContractSource` and runs `audit_screen_contract`.
pub fn audit_from_source(
    source: &dyn ContractSource,
    screen_id: &str,
    timeout_ms: u64,
) -> Result<UiAuditReport, UiAuditError> {
    let contract = source.load_contract(screen_id, timeout_ms)?;
    audit_screen_contract(&contract)
}
