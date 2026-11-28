use craft_core::{
    export_warehouse_record, route_engagement_event, transform_customer_event, ConsentStatus,
    RawCustomerEvent, TransformError,
};
use std::collections::BTreeMap;

#[test]
fn test_normal_customer_transformation() {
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
