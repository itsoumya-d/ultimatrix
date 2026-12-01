//! Multi-region service and commerce catalog provisioning validator.
//!
//! Validates tenant provisioning requests, enforces integer-safe resource/pricing
//! bounds, queries pluggable quota backends, and emits deterministic deployment plans.

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MAX_ITEMS_PER_REQUEST: usize = 50;
pub const MIN_TIMEOUT_MS: u64 = 100;
pub const MAX_TIMEOUT_MS: u64 = 300_000;
pub const ALLOWED_REGIONS: &[&str] = &["eu-central-1", "eu-west-1", "us-east-1", "ap-southeast-1"];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CatalogError {
    #[error("tenant identifier cannot be empty")]
    EmptyTenant,
    #[error("provisioning request contains no line items")]
    EmptyItems,
    #[error("item limit exceeded: max {MAX_ITEMS_PER_REQUEST}, got {0}")]
    TooManyItems(usize),
    #[error("malformed SKU '{0}': expected lowercase alphanumeric with hyphens")]
    MalformedSku(String),
    #[error("unsupported region '{0}'")]
    UnsupportedRegion(String),
    #[error("missing idempotency key")]
    MissingIdempotencyKey,
    #[error("timeout {0}ms out of bounds [{MIN_TIMEOUT_MS}, {MAX_TIMEOUT_MS}]")]
    InvalidTimeout(u64),
    #[error("quantity must be between 1 and 10000 for SKU '{0}'")]
    InvalidQuantity(String),
    #[error("arithmetic overflow computing total cost")]
    CostOverflow,
    #[error("quota backend timeout after {0}ms")]
    BackendTimeout(u64),
    #[error("quota backend unavailable: {0}")]
    BackendUnavailable(String),
    #[error("quota exceeded for tenant '{tenant}': requested {requested}, available {available}")]
    QuotaExceeded {
        tenant: String,
        requested: u64,
        available: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogItemSpec {
    pub sku: String,
    pub quantity: u32,
    pub unit_price_cents: u64,
    pub vcpu_units: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvisioningRequest {
    pub tenant_id: String,
    pub region: String,
    pub idempotency_key: String,
    pub timeout_ms: u64,
    pub items: Vec<CatalogItemSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedLineItem {
    pub sku: String,
    pub quantity: u32,
    pub unit_price_cents: u64,
    pub subtotal_cents: u64,
    pub total_vcpu: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatedDeploymentPlan {
    pub tenant_id: String,
    pub region: String,
    pub idempotency_key: String,
    pub items: Vec<NormalizedLineItem>,
    pub total_cost_cents: u64,
    pub total_vcpu: u64,
    pub plan_digest: String,
}

/// Pluggable dependency interface for checking tenant resource capacity.
pub trait QuotaBackend {
    fn available_vcpu(
        &self,
        tenant_id: &str,
        region: &str,
        timeout_ms: u64,
    ) -> Result<u64, CatalogError>;
}

/// Deterministic in-memory quota backend for local runs and testing.
pub struct StaticQuotaBackend {
    pub max_vcpu: u64,
}

impl QuotaBackend for StaticQuotaBackend {
    fn available_vcpu(
        &self,
        _tenant_id: &str,
        _region: &str,
        _timeout_ms: u64,
    ) -> Result<u64, CatalogError> {
        Ok(self.max_vcpu)
    }
}

fn is_valid_sku(sku: &str) -> bool {
    !sku.is_empty()
        && sku.len() <= 64
        && !sku.starts_with('-')
        && !sku.ends_with('-')
        && sku
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn fnv1a_64(input: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in input.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", hash)
}

/// Validate, check backend quota, and produce a canonical provisioning plan.
pub fn validate_provisioning_request(
    req: ProvisioningRequest,
    backend: &dyn QuotaBackend,
) -> Result<ValidatedDeploymentPlan, CatalogError> {
    let tenant_id = req.tenant_id.trim().to_string();
    if tenant_id.is_empty() {
        return Err(CatalogError::EmptyTenant);
    }
    let region = req.region.trim().to_lowercase();
    if !ALLOWED_REGIONS.contains(&region.as_str()) {
        return Err(CatalogError::UnsupportedRegion(req.region));
    }
    let idempotency_key = req.idempotency_key.trim().to_string();
    if idempotency_key.is_empty() {
        return Err(CatalogError::MissingIdempotencyKey);
    }
    if !(MIN_TIMEOUT_MS..=MAX_TIMEOUT_MS).contains(&req.timeout_ms) {
        return Err(CatalogError::InvalidTimeout(req.timeout_ms));
    }
    if req.items.is_empty() {
        return Err(CatalogError::EmptyItems);
    }
    if req.items.len() > MAX_ITEMS_PER_REQUEST {
        return Err(CatalogError::TooManyItems(req.items.len()));
    }

    let mut normalized = Vec::with_capacity(req.items.len());
    let mut total_cost_cents: u64 = 0;
    let mut total_vcpu: u64 = 0;

    for item in req.items {
        let sku = item.sku.trim().to_string();
        if !is_valid_sku(&sku) {
            return Err(CatalogError::MalformedSku(item.sku));
        }
        if item.quantity == 0 || item.quantity > 10_000 {
            return Err(CatalogError::InvalidQuantity(sku));
        }
        let qty = u64::from(item.quantity);
        let subtotal_cents = item
            .unit_price_cents
            .checked_mul(qty)
            .ok_or(CatalogError::CostOverflow)?;
        let item_vcpu = u64::from(item.vcpu_units)
            .checked_mul(qty)
            .ok_or(CatalogError::CostOverflow)?;

        total_cost_cents = total_cost_cents
            .checked_add(subtotal_cents)
            .ok_or(CatalogError::CostOverflow)?;
        total_vcpu = total_vcpu
            .checked_add(item_vcpu)
            .ok_or(CatalogError::CostOverflow)?;

        normalized.push(NormalizedLineItem {
            sku,
            quantity: item.quantity,
            unit_price_cents: item.unit_price_cents,
            subtotal_cents,
            total_vcpu: item_vcpu,
        });
    }

    normalized.sort_by(|a, b| a.sku.cmp(&b.sku).then_with(|| a.quantity.cmp(&b.quantity)));

    let available = backend.available_vcpu(&tenant_id, &region, req.timeout_ms)?;
    if total_vcpu > available {
        return Err(CatalogError::QuotaExceeded {
            tenant: tenant_id,
            requested: total_vcpu,
            available,
        });
    }

    let digest_seed = format!(
        "{}:{}:{}:{}:{}",
        tenant_id,
        region,
        idempotency_key,
        total_cost_cents,
        normalized
            .iter()
            .map(|i| format!("{}x{}", i.sku, i.quantity))
            .collect::<Vec<_>>()
            .join(",")
    );

    Ok(ValidatedDeploymentPlan {
        tenant_id,
        region,
        idempotency_key,
        items: normalized,
        total_cost_cents,
        total_vcpu,
        plan_digest: fnv1a_64(&digest_seed),
    })
}
