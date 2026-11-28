use crate::cmd::{AuditTierOp, audit_tier_actions, eval_action_from_lifecycle_at};
use crate::expiry_paths_tests::{app, object};
use crate::internal::logger::{self, LogSink, ReqInfo};
use crate::internal::logger::target::loggertypes::{TargetStats, TargetType, TARGET_CONSOLE};
use s3lite_bucket_rules::internal::bucket::{lifecycle, object::lock, versioning};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

struct LocalAudit;

#[async_trait::async_trait]
impl LogSink for LocalAudit {
    fn string(&self) -> String { "unit audit sink".into() }
    fn endpoint(&self) -> String { String::new() }
    fn stats(&self) -> TargetStats { TargetStats::default() }
    async fn initialize(&self, _: &Ctx) -> anyhow::Result<()> { Ok(()) }
    fn is_online(&self, _: &Ctx) -> bool { true }
    fn cancel(&self) {}
    fn deliver_entry(&self, _: &Ctx, _: &dyn std::any::Any) -> anyhow::Result<()> { Ok(()) }
    fn type_(&self) -> TargetType { TARGET_CONSOLE }
    fn as_any(&self) -> &dyn std::any::Any { self }
}

const CHILD_TEST: &str = "S3LITE_ILM_AUDIT_UNIT_CHILD";
const TEST_NAME: &str =
    "lifecycle_audit_tests::tier_auditing_records_success_and_error_and_debug_traces_expiry_refusal";

#[test]
fn tier_audit_json_omits_zero_bytes_and_keeps_the_transfer_count() {
    let mut operation = AuditTierOp {
        tier: "COLD".into(),
        time_to_response_ns: 240,
        ..Default::default()
    };
    let no_transfer = serde_json::to_value(&operation).unwrap();
    assert_eq!(no_transfer, serde_json::json!({"tier": "COLD", "timeToResponseNS": 240}));
    let decoded: AuditTierOp = serde_json::from_value(no_transfer).unwrap();
    assert_eq!(decoded.output_bytes, 0);

    operation.output_bytes = 4096;
    assert_eq!(
        serde_json::to_value(&operation).unwrap(),
        serde_json::json!({"tier": "COLD", "timeToResponseNS": 240, "tx": 4096}),
    );
}

#[tokio::test]
async fn tier_auditing_records_success_and_error_and_debug_traces_expiry_refusal() {
    if std::env::var_os(CHILD_TEST).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .env(CHILD_TEST, "1").env("_S3LITE_SERVER_DEBUG", "on")
            .args(["--exact", TEST_NAME, "--nocapture"])
            .output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{stdout}\n{stderr}");
        assert!(format!("{stdout}\n{stderr}").contains("locked, not deleting"));
        return;
    }
    verify_audit_tags();
    verify_a_locked_version_keeps_its_data().await;
}

fn verify_audit_tags() {
    let (app, _) = app(versioning::ENABLED);
    logger::AUDIT_TARGETS.set(vec![Arc::new(LocalAudit)]);
    let request = Arc::new(ReqInfo::default());
    let ctx = logger::set_req_info(&Ctx::background(), request.clone());
    audit_tier_actions(&app.tiers, &ctx, "COLD", 3)(None);
    let success = request.get_tags_map()["tierStats"].clone();
    assert!(success.starts_with("tier:COLD,respNS:") && success.ends_with(",tx:3,err:"));
    let error = anyhow::anyhow!("archive disconnected");
    audit_tier_actions(&app.tiers, &ctx, "COLD", 8)(Some(&error));
    assert!(request.get_tags().iter().any(|tag| tag.val.ends_with(",tx:8,err:archive disconnected")));
}

async fn verify_a_locked_version_keeps_its_data() {
    let xml = b"<LifecycleConfiguration><Rule><ID>expire</ID><Status>Enabled</Status>\
        <Filter><Prefix>reports/</Prefix></Filter><NoncurrentVersionExpiration>\
        <NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>";
    let policy = lifecycle::parse_lifecycle_config(&xml[..]).unwrap();
    let mut held = object();
    held.successor_mod_time = Timestamp::from_secs_nanos(1_700_100_000, 0);
    held.user_defined.insert(lock::AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into());
    let retention = lock::Retention { lock_enabled: true, ..Default::default() };
    let instant = Timestamp::from_secs_nanos(1_800_000_000, 0);
    let event = eval_action_from_lifecycle_at(&Ctx::background(), policy, retention, None, held, instant).await;
    assert_eq!(event.action, lifecycle::NONE_ACTION);
}
