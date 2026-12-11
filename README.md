# ULTIMATRIX — Pure-Rust Evolution & Fusion Engine

Redesign of `storytold/craft-anything` (314 tools, study-vs-build) into
an evolutionary crucible for 1–10 targets. Upstream clone preserved at
`../repos/craft-anything-upstream` (read-only reference).

## Workspace (8 crates)
- `craft-core` — `TargetDNA`, `RunConfig` (1 vs 2–10 validation), study/build traits
- `compatibility-gate` — 6 axes 25/20/20/15/10/10, hard abort <50, cognitive veto ≤20
- `reverse-adapter` — `reverse-skill` / `replica-skill` bridge (clean-room only)
- `entrepreneur-rea` — `morluto/rea` + review scrapers → `EntrepreneurLedger`
- `mirofish-crucible` — **isolated HTTP boundary only** for AGPL `MiroFish`; never linked
- `egm-architect` — Elephant draft + Goldfish blind critics until 0 critical
- `token-governance` — LLMLingua compress stub, Guidance JSON lock, per-stage budgets
- `ultimatrix-cli-mcp` — `ultimatrix` binary: ingest/deconstruct/gate/simulate/run

## 9-stage pipeline
1 Ingestion (1 or 2–10) → 2 Deconstruction → 3 Gate (mandatory ≥2) →
4 Pain mining → 5 MiroFish swarm (metrics: velocity/churn/friction/retention/survival)
→ 6 EGM → 7 Approval card → 8 Build (craft-core + replica-skill)

## Run
```bash
cargo test
cargo run -p ultimatrix-cli-mcp -- gate shadow-fight parkour        # 87 Compatible
cargo run -p ultimatrix-cli-mcp -- gate battle-royale story-rpg    # 40 REJECTED
cargo run -p ultimatrix-cli-mcp -- gate banking rhythm             # 40 REJECTED
cargo run -p ultimatrix-cli-mcp -- run shadow-fight parkour        # full dry-run -> outputs/run.json
cargo run -p ultimatrix-cli-mcp -- run https://example.com         # Mode A single
```

## Boundaries & safety
- Clean-room only; no proprietary source copying.
- MiroFish (AGPL-3.0) over HTTP/gRPC, never compiled in.
- Production adapters (scrapers, live HTTP, GPT synthesis) are stubbed with
  deterministic, tested seams — wire real endpoints via config.

## Customer Data Transformation & Identity Pipeline
`craft-core::customer_transform` provides deterministic customer event normalization, consent validation, and schema transformation:
- Validates member identifiers and normalizes emails (case-folding, structure validation).
- Enforces user consent policies: blocks downstream marketing routing when consent is revoked or pending.
- Prepares columnar-ready JSON records for analytical warehouse ingestion.
- Produces deterministic FNV-1a lineage hashes for immutable audit tracing.

### Example
```rust
use craft_core::{transform_customer_event, ConsentStatus, RawCustomerEvent};
use std::collections::BTreeMap;

let mut attrs = BTreeMap::new();
attrs.insert("tier".into(), "plus".into());

let event = RawCustomerEvent {
    member_id: "MBR-1002".into(),
    email: "Customer@Domain.nz".into(),
    event_name: "plan_view".into(),
    timestamp_epoch_ms: 1732789200000,
    consent_status: ConsentStatus::Granted,
    attributes: attrs,
};

let record = transform_customer_event(event).expect("valid event");
println!("Canonical ID: {}", record.canonical_id);
```

### Limits
- Attribute keys capped at 64 characters; values capped at 256 characters.
- In-memory synchronous transformation; distributed streaming workers connect via upstream event queues.

## Service & Catalog Provisioning Validator
`craft-core::service_catalog` validates multi-region service and commerce catalog provisioning requests before orchestration:
- Normalizes tenant identifiers, regional targets, SKU slugs, and idempotency keys.
- Computes overflow-safe integer pricing (`u64` cents) and canonicalizes line items for deterministic plan digests.
- Enforces pluggable `QuotaBackend` checks with explicit timeout and capacity error reporting.

### Example
```rust
use craft_core::{
    validate_provisioning_request, CatalogItemSpec, ProvisioningRequest, StaticQuotaBackend,
};

let backend = StaticQuotaBackend { max_vcpu: 32 };
let req = ProvisioningRequest {
    tenant_id: "tenant-01".into(),
    region: "eu-central-1".into(),
    idempotency_key: "req-001".into(),
    timeout_ms: 5_000,
    items: vec![CatalogItemSpec {
        sku: "pg-cluster-md".into(),
        quantity: 2,
        unit_price_cents: 12_500,
        vcpu_units: 4,
    }],
};

let plan = validate_provisioning_request(req, &backend).expect("valid plan");
println!("Plan {} total: {} cents", plan.plan_digest, plan.total_cost_cents);
```

### Limits
- Synchronous validator capping requests at 50 line items and quantities at 10,000 units per SKU.
- Allowed regions are statically configured (`eu-central-1`, `eu-west-1`, `us-east-1`, `ap-southeast-1`).

## Verify & Repair Loop

`craft_core::verify_repair` (`verify` / `repair` CLI subcommands) scores `outputs/run.json` payloads (`0–100`) using `rubric.json` (pass threshold: `80`, max rounds: `3`), deterministically fixes mechanical formatting/array/range defects, logs one JSONL entry per round, and leaves non-mechanical faults untouched in `reported_issues`.

| Check ID | Weight | Mechanical | Scope |
|:---|:---:|:---:|:---|
| `targets_non_empty` | 15 | No (human) | Requires at least one non-empty target |
| `targets_trimmed` | 15 | Yes | Trims whitespace on target names |
| `metrics_unit_bounds` | 20 | Yes | Clamps `task_velocity >= 0` and `[0.0, 1.0]` rates |
| `schema_arrays_present` | 15 | Yes | Initializes missing `blueprint`/`ledger` arrays |
| `blueprint_notes_normalized` | 15 | Yes | Trims whitespace on blueprint strings |
| `blueprint_defects_zero` | 20 | No (human) | Requires `critical_defects_remaining == 0` |

### Before / After Example

Measured with `cargo test -p craft-core --test verify_repair_tests`:
- Broken fixture (`churn_rate=1.4`, `task_velocity=-2.0`, untrimmed targets/notes, missing `ledger.top_bugs`): **`score_before = 35` -> `score_after = 100`** (`passed = true`, `1` round, `1` JSONL ledger line).
- CLI usage: `cargo run -p ultimatrix-cli-mcp -- repair outputs/run.json --ledger outputs/repair-ledger.jsonl`

### Limits
- Non-mechanical defects (`targets_non_empty`, `blueprint_defects_zero`) are surfaced in `reported_issues` and never auto-filled.

## UI Contract & Accessibility Audit

`craft_core::ui_contract_audit` (`audit-ui` CLI subcommand) validates screen contracts and visual tokens against WCAG 2.1 contrast (`>= 4.5:1`), interactive touch-target size (`>= 44.0dp`), non-empty accessible labels, dynamic text scaling, and per-node frame render budgets (`<= 16.0ms`), returning typed errors (`UiAuditError`) when sources time out or inputs are malformed.

### Runnable Example & Measured Result

```bash
cargo test -p craft-core --test ui_contract_audit_test
cargo run -p ultimatrix-cli-mcp -- audit-ui examples/ui_contract.json
```

Measured with `cargo test -p craft-core --test ui_contract_audit_test` on the `portfolio_overview_v2` fixture: **`over_budget_frames (>16ms): 3 -> 0`** (`defects: 7 -> 0`, `passed: false -> true`).

### Limits
- Evaluates static BFF screen contracts and declared token/render metrics in memory or JSON fixtures; live device GPU frame profiling is outside this gate.

