//! Customer data transformation and identity harmonization pipeline.
//!
//! Provides deterministic validation, PII normalization, consent enforcement,
//! and transformation of customer events into warehouse-ready columnar records
//! and downstream engagement payloads.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TransformError {
    #[error("customer identifier cannot be empty")]
    EmptyIdentifier,
    #[error("malformed email address: {0}")]
    MalformedEmail(String),
    #[error("attribute key or value exceeds maximum allowed length: {0}")]
    AttributeLimitExceeded(String),
    #[error("consent requirement not met: {0}")]
    ConsentRequired(String),
    #[error("event payload is empty")]
    EmptyPayload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConsentStatus {
    Granted,
    Pending,
    Revoked,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RawCustomerEvent {
    pub member_id: String,
    pub email: String,
    pub event_name: String,
    pub timestamp_epoch_ms: u64,
    pub consent_status: ConsentStatus,
    pub attributes: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TransformedCustomerRecord {
    pub canonical_id: String,
    pub normalized_email: String,
    pub event_name: String,
    pub timestamp_epoch_ms: u64,
    pub consent_status: ConsentStatus,
    pub sanitized_attributes: BTreeMap<String, String>,
    pub lineage_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WarehouseRecord {
    pub entity_id: String,
    pub payload_json: String,
    pub ingestion_ts: u64,
    pub is_consent_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EventRoutingPayload {
    pub recipient_id: String,
    pub routing_key: String,
    pub channel_event: String,
}

/// Deterministic 64-bit FNV-1a hash formatted as hex string.
fn fnv1a_hash(s: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in s.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", hash)
}

/// Validate and normalize email string.
fn validate_and_normalize_email(email: &str) -> Result<String, TransformError> {
    let trimmed = email.trim();
    if trimmed.is_empty() {
        return Err(TransformError::MalformedEmail("empty email".into()));
    }
    let parts: Vec<&str> = trimmed.split('@').collect();
    if parts.len() != 2 || parts[0].is_empty() || parts[1].is_empty() {
        return Err(TransformError::MalformedEmail(trimmed.into()));
    }
    let domain = parts[1];
    if !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.') {
        return Err(TransformError::MalformedEmail(trimmed.into()));
    }
    Ok(trimmed.to_lowercase())
}

/// Transform and validate inbound raw customer events.
pub fn transform_customer_event(
    raw: RawCustomerEvent,
) -> Result<TransformedCustomerRecord, TransformError> {
    let id = raw.member_id.trim();
    if id.is_empty() {
        return Err(TransformError::EmptyIdentifier);
    }
    if raw.event_name.trim().is_empty() {
        return Err(TransformError::EmptyPayload);
    }
    let normalized_email = validate_and_normalize_email(&raw.email)?;

    let mut sanitized = BTreeMap::new();
    for (k, v) in raw.attributes {
        let k_clean = k.trim().to_string();
        let v_clean = v.trim().to_string();
        if k_clean.len() > 64 || v_clean.len() > 256 {
            return Err(TransformError::AttributeLimitExceeded(k_clean));
        }
        sanitized.insert(k_clean, v_clean);
    }

    let canonical_id = format!(
        "usr_{}",
        fnv1a_hash(&format!("{}:{}", id, normalized_email))
    );
    let lineage_payload = format!(
        "{}:{}:{}",
        canonical_id, raw.event_name, raw.timestamp_epoch_ms
    );
    let lineage_hash = fnv1a_hash(&lineage_payload);

    Ok(TransformedCustomerRecord {
        canonical_id,
        normalized_email,
        event_name: raw.event_name.trim().to_string(),
        timestamp_epoch_ms: raw.timestamp_epoch_ms,
        consent_status: raw.consent_status,
        sanitized_attributes: sanitized,
        lineage_hash,
    })
}

/// Export a transformed customer record into a warehouse-ready columnar structure.
pub fn export_warehouse_record(
    record: &TransformedCustomerRecord,
) -> Result<WarehouseRecord, TransformError> {
    let json_payload = serde_json::to_string(&record.sanitized_attributes)
        .map_err(|_| TransformError::EmptyPayload)?;

    Ok(WarehouseRecord {
        entity_id: record.canonical_id.clone(),
        payload_json: json_payload,
        ingestion_ts: record.timestamp_epoch_ms,
        is_consent_active: record.consent_status == ConsentStatus::Granted,
    })
}

/// Generate downstream engagement platform routing payload, enforcing strict consent verification.
pub fn route_engagement_event(
    record: &TransformedCustomerRecord,
) -> Result<EventRoutingPayload, TransformError> {
    if record.consent_status != ConsentStatus::Granted {
        return Err(TransformError::ConsentRequired(format!(
            "event '{}' blocked by consent policy {:?}",
            record.event_name, record.consent_status
        )));
    }

    let routing_key = format!("event.customer.{}", record.event_name.to_lowercase());
    Ok(EventRoutingPayload {
        recipient_id: record.canonical_id.clone(),
        routing_key,
        channel_event: record.event_name.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normal_transformation() {
        let mut attrs = BTreeMap::new();
        attrs.insert("tier".into(), "premium".into());
        attrs.insert("channel".into(), "web".into());

        let raw = RawCustomerEvent {
            member_id: "MBR-94812".into(),
            email: "Member.Name@example.com".into(),
            event_name: "plan_updated".into(),
            timestamp_epoch_ms: 1732789200000,
            consent_status: ConsentStatus::Granted,
            attributes: attrs,
        };

        let res = transform_customer_event(raw);
        assert!(res.is_ok());
        let record = res.unwrap();
        assert!(record.canonical_id.starts_with("usr_"));
        assert_eq!(record.normalized_email, "member.name@example.com");
        assert_eq!(record.event_name, "plan_updated");
        assert_eq!(record.sanitized_attributes.get("tier").unwrap(), "premium");
        assert_eq!(record.lineage_hash.len(), 16);
    }

    #[test]
    fn test_empty_identifier_error() {
        let raw = RawCustomerEvent {
            member_id: "   ".into(),
            email: "valid@example.com".into(),
            event_name: "login".into(),
            timestamp_epoch_ms: 1732789200000,
            consent_status: ConsentStatus::Granted,
            attributes: BTreeMap::new(),
        };

        let err = transform_customer_event(raw).unwrap_err();
        assert_eq!(err, TransformError::EmptyIdentifier);
    }

    #[test]
    fn test_empty_payload_error() {
        let raw = RawCustomerEvent {
            member_id: "MBR-001".into(),
            email: "valid@example.com".into(),
            event_name: "".into(),
            timestamp_epoch_ms: 1732789200000,
            consent_status: ConsentStatus::Granted,
            attributes: BTreeMap::new(),
        };

        let err = transform_customer_event(raw).unwrap_err();
        assert_eq!(err, TransformError::EmptyPayload);
    }

    #[test]
    fn test_malformed_email_error() {
        let bad_emails = [
            "missing_at",
            "missing.domain@",
            "@nodomain",
            "user@domain_no_dot",
        ];
        for bad in bad_emails {
            let raw = RawCustomerEvent {
                member_id: "MBR-002".into(),
                email: bad.into(),
                event_name: "view".into(),
                timestamp_epoch_ms: 1732789200000,
                consent_status: ConsentStatus::Granted,
                attributes: BTreeMap::new(),
            };
            assert!(matches!(
                transform_customer_event(raw),
                Err(TransformError::MalformedEmail(_))
            ));
        }
    }

    #[test]
    fn test_attribute_boundary_limit() {
        let mut attrs = BTreeMap::new();
        attrs.insert("valid_key".into(), "a".repeat(256));

        let raw = RawCustomerEvent {
            member_id: "MBR-003".into(),
            email: "member@example.com".into(),
            event_name: "boundary_test".into(),
            timestamp_epoch_ms: 1732789200000,
            consent_status: ConsentStatus::Granted,
            attributes: attrs,
        };
        assert!(transform_customer_event(raw).is_ok());

        let mut invalid_attrs = BTreeMap::new();
        invalid_attrs.insert("oversized_key".into(), "a".repeat(257));
        let raw_invalid = RawCustomerEvent {
            member_id: "MBR-003".into(),
            email: "member@example.com".into(),
            event_name: "boundary_test".into(),
            timestamp_epoch_ms: 1732789200000,
            consent_status: ConsentStatus::Granted,
            attributes: invalid_attrs,
        };
        assert!(matches!(
            transform_customer_event(raw_invalid),
            Err(TransformError::AttributeLimitExceeded(_))
        ));
    }

    #[test]
    fn test_consent_withdrawal_fails_engagement_routing() {
        let raw = RawCustomerEvent {
            member_id: "MBR-004".into(),
            email: "optout@example.com".into(),
            event_name: "campaign_view".into(),
            timestamp_epoch_ms: 1732789200000,
            consent_status: ConsentStatus::Revoked,
            attributes: BTreeMap::new(),
        };

        let record = transform_customer_event(raw).unwrap();
        let routing_err = route_engagement_event(&record).unwrap_err();
        assert!(matches!(routing_err, TransformError::ConsentRequired(_)));

        // Warehouse export still succeeds for audit/compliance record keeping, but marks consent inactive
        let wh = export_warehouse_record(&record).unwrap();
        assert!(!wh.is_consent_active);
    }

    #[test]
    fn test_deterministic_invariants_and_warehouse_export() {
        let make_raw = || RawCustomerEvent {
            member_id: "MBR-SAME".into(),
            email: "User@Domain.Com".into(),
            event_name: "profile_access".into(),
            timestamp_epoch_ms: 1732789255000,
            consent_status: ConsentStatus::Granted,
            attributes: BTreeMap::new(),
        };

        let rec1 = transform_customer_event(make_raw()).unwrap();
        let rec2 = transform_customer_event(make_raw()).unwrap();

        assert_eq!(rec1.canonical_id, rec2.canonical_id);
        assert_eq!(rec1.lineage_hash, rec2.lineage_hash);

        let wh = export_warehouse_record(&rec1).unwrap();
        assert_eq!(wh.entity_id, rec1.canonical_id);
        assert!(wh.is_consent_active);

        let routing = route_engagement_event(&rec1).unwrap();
        assert_eq!(routing.recipient_id, rec1.canonical_id);
        assert_eq!(routing.routing_key, "event.customer.profile_access");
    }
}
