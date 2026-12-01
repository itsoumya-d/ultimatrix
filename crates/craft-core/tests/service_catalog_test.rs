use craft_core::{
    validate_provisioning_request, CatalogError, CatalogItemSpec, ProvisioningRequest,
    QuotaBackend, StaticQuotaBackend,
};

struct TimeoutQuotaBackend;

impl QuotaBackend for TimeoutQuotaBackend {
    fn available_vcpu(
        &self,
        _tenant_id: &str,
        _region: &str,
        timeout_ms: u64,
    ) -> Result<u64, CatalogError> {
        Err(CatalogError::BackendTimeout(timeout_ms))
    }
}

fn sample_request() -> ProvisioningRequest {
    ProvisioningRequest {
        tenant_id: "tenant-acme-01".into(),
        region: "eu-central-1".into(),
        idempotency_key: "req-2026-12-01-001".into(),
        timeout_ms: 5_000,
        items: vec![
            CatalogItemSpec {
                sku: "pg-cluster-md".into(),
                quantity: 2,
                unit_price_cents: 12_500,
                vcpu_units: 4,
            },
            CatalogItemSpec {
                sku: "obj-store-tb".into(),
                quantity: 3,
                unit_price_cents: 1_500,
                vcpu_units: 0,
            },
        ],
    }
}

#[test]
fn normal_multi_item_provisioning_plan() {
    let backend = StaticQuotaBackend { max_vcpu: 32 };
    let plan = validate_provisioning_request(sample_request(), &backend).expect("valid plan");

    assert_eq!(plan.tenant_id, "tenant-acme-01");
    assert_eq!(plan.region, "eu-central-1");
    assert_eq!(plan.total_cost_cents, 29_500);
    assert_eq!(plan.total_vcpu, 8);
    assert_eq!(plan.items.len(), 2);
    assert_eq!(plan.items[0].sku, "obj-store-tb");
    assert_eq!(plan.plan_digest.len(), 16);
}

#[test]
fn empty_tenant_and_empty_items_return_errors() {
    let backend = StaticQuotaBackend { max_vcpu: 32 };
    let mut no_tenant = sample_request();
    no_tenant.tenant_id = "   ".into();
    assert_eq!(
        validate_provisioning_request(no_tenant, &backend).unwrap_err(),
        CatalogError::EmptyTenant
    );

    let mut no_items = sample_request();
    no_items.items.clear();
    assert_eq!(
        validate_provisioning_request(no_items, &backend).unwrap_err(),
        CatalogError::EmptyItems
    );
}

#[test]
fn malformed_sku_and_region_rejected() {
    let backend = StaticQuotaBackend { max_vcpu: 32 };
    let mut bad_sku = sample_request();
    bad_sku.items[0].sku = "INVALID_SKU!".into();
    assert!(matches!(
        validate_provisioning_request(bad_sku, &backend),
        Err(CatalogError::MalformedSku(_))
    ));

    let mut bad_region = sample_request();
    bad_region.region = "mars-north-1".into();
    assert!(matches!(
        validate_provisioning_request(bad_region, &backend),
        Err(CatalogError::UnsupportedRegion(_))
    ));
}

#[test]
fn boundary_timeout_and_quantity_limits() {
    let backend = StaticQuotaBackend { max_vcpu: 50_000 };

    let mut min_timeout = sample_request();
    min_timeout.timeout_ms = 100;
    assert!(validate_provisioning_request(min_timeout, &backend).is_ok());

    let mut below_min_timeout = sample_request();
    below_min_timeout.timeout_ms = 99;
    assert_eq!(
        validate_provisioning_request(below_min_timeout, &backend).unwrap_err(),
        CatalogError::InvalidTimeout(99)
    );

    let mut zero_qty = sample_request();
    zero_qty.items[0].quantity = 0;
    assert!(matches!(
        validate_provisioning_request(zero_qty, &backend),
        Err(CatalogError::InvalidQuantity(_))
    ));
}

#[test]
fn failing_quota_backend_timeout_returns_clear_error() {
    let backend = TimeoutQuotaBackend;
    let err = validate_provisioning_request(sample_request(), &backend).unwrap_err();
    assert_eq!(err, CatalogError::BackendTimeout(5_000));
}

#[test]
fn quota_exceeded_returns_requested_and_available_vcpu() {
    let backend = StaticQuotaBackend { max_vcpu: 4 };
    let err = validate_provisioning_request(sample_request(), &backend).unwrap_err();
    assert_eq!(
        err,
        CatalogError::QuotaExceeded {
            tenant: "tenant-acme-01".into(),
            requested: 8,
            available: 4,
        }
    );
}

#[test]
fn property_plan_totals_and_digest_order_invariant() {
    let backend = StaticQuotaBackend { max_vcpu: 64 };
    let req_a = sample_request();
    let mut req_b = sample_request();
    req_b.items.reverse();

    let plan_a = validate_provisioning_request(req_a, &backend).expect("plan a");
    let plan_b = validate_provisioning_request(req_b, &backend).expect("plan b");

    let sum_subtotals: u64 = plan_a.items.iter().map(|i| i.subtotal_cents).sum();
    let sum_vcpu: u64 = plan_a.items.iter().map(|i| i.total_vcpu).sum();

    assert_eq!(plan_a.total_cost_cents, sum_subtotals);
    assert_eq!(plan_a.total_vcpu, sum_vcpu);
    assert_eq!(plan_a.plan_digest, plan_b.plan_digest);
    assert_eq!(plan_a.items, plan_b.items);
}
