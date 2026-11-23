use anyhow::{Result, anyhow};
use async_trait::async_trait;
use s3lite_ilm::audit_tier_actions;
use s3lite_pools::deliver_entry;
use s3lite_s3client::pkg::tags;
use s3lite_service_core::cmd::{AppState, BucketMetadataStore};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::endpoint;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use s3lite_services::internal::logger::target::loggertypes::{TARGET_HTTP, TargetStats, TargetType};
use s3lite_services::internal::logger::{self, LogSink};
use std::sync::Arc;

struct Sink;

#[async_trait::async_trait]
impl LogSink for Sink {
    fn string(&self) -> String {
        "audit-sink".into()
    }
    fn endpoint(&self) -> String {
        "mem://audit".into()
    }
    fn stats(&self) -> TargetStats {
        TargetStats { queue_length: 0, total_messages: 0, failed_messages: 0 }
    }
    async fn initialize(&self, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }
    fn is_online(&self, _ctx: &Ctx) -> bool {
        true
    }
    fn cancel(&self) {}
    fn deliver_entry(&self, _ctx: &Ctx, _entry: &dyn std::any::Any) -> Result<()> {
        Ok(())
    }
    fn type_(&self) -> TargetType {
        TARGET_HTTP
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn request_ctx() -> Ctx {
    logger::set_req_info(&Ctx::background(), logger::ReqInfo::default())
}

fn tier_stats_tag(ctx: &Ctx) -> Option<String> {
    let info = logger::get_req_info(ctx).unwrap();
    let tags = info.tags.read();
    tags.iter().find(|tag| tag.key == "tierStats").map(|tag| format!("{}", tag.val))
}

#[test]
fn an_operation_on_a_tier_is_audited_only_when_an_audit_target_is_configured() {
    let state = app();
    let ctx = request_ctx();
    logger::AUDIT_TARGETS.set(Vec::new());
    audit_tier_actions(&state.tiers, &ctx, "WARM", 10)(None);
    assert!(tier_stats_tag(&ctx).is_none(), "nothing is recorded without a target");

    logger::AUDIT_TARGETS.set(vec![Arc::new(Sink)]);
    let succeeded = request_ctx();
    audit_tier_actions(&state.tiers, &succeeded, "WARM", 10)(None);
    let recorded = tier_stats_tag(&succeeded).expect("the success is recorded");
    assert!(recorded.starts_with("tier:WARM,respNS:") && recorded.contains(",tx:10,err:"), "{recorded}");

    let failed = request_ctx();
    audit_tier_actions(&state.tiers, &failed, "WARM", 5)(Some(&anyhow!("tier unreachable")));
    let recorded = tier_stats_tag(&failed).expect("the failure is recorded");
    assert_eq!(recorded, "tier:WARM,respNS:0,tx:5,err:tier unreachable");
    logger::AUDIT_TARGETS.set(Vec::new());
}
