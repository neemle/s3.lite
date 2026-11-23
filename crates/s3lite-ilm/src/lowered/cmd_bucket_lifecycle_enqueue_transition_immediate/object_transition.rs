use crate::ilm_ports::IlmSlots;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::{
    AppState, TiersState,
};
use std::sync::Arc;
use anyhow::{Error, Result};
use s3lite_ports::cmd::{ObjectOptions, TransitionOptions};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::ilm::LcAuditEvent;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use xxhash_rust::xxh3::xxh3_64;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::internal::logger;
use crate::lowered::cmd_bucket_lifecycle_enqueue_transition_immediate::ilm_trace_fn::IlmTraceFn;
use crate::lowered::cmd_bucket_lifecycle_enqueue_transition_immediate::transitioned_expiry::TransitionedExpiry;
use crate::lowered::cmd_bucket_lifecycle_enqueue_transition_immediate::audit_tier_op::AuditTierOp;

// expireTransitionedObject handles expiry of transitioned/restored objects
// (versions) in one of the following situations:
//
// 1. when a restored (via PostRestoreObject API) object expires.
// 2. when a transitioned object expires (based on an ILM rule).
pub async fn expire_transitioned_object(app: &'static AppState, ctx: &Ctx, object_api: Arc<dyn ObjectLayer>, oi: &ObjectInfo, lae: LcAuditEvent) -> Result<()> {
    let trace: IlmTraceFn = Arc::from(app.ilm.lifecycle_sys().trace(oi.clone()));
    TransitionedExpiry { host: app.host_ports(), app, ctx, object_api, object: oi, audit_event: lae, trace }.run().await
}

// generate an object name for transitioned object
pub fn gen_transition_obj_name(deployment_id: &str, bucket: &str) -> String {
    let uuid = uuid::Uuid::new_v4().to_string();
    let hash = xxh3_64(path_join(&[deployment_id, bucket]).as_bytes());
    format!("{hash:x}/{}/{}/{uuid}", &uuid[0..2], &uuid[2..4])
}

// transition object to target specified by the transition ARN. When an object is transitioned to another
// storage specified by the transition ARN, the metadata is left behind on source cluster and original content
// is moved to the transition tier. Note that in the case of encrypted objects, entire encrypted stream is moved
// to the transition tier without decrypting or re-encrypting.
pub async fn transition_object(app: &AppState, ctx: &Ctx, object_api: Arc<dyn ObjectLayer>, oi: &ObjectInfo, lae: LcAuditEvent) -> Result<()> {
    let time_ilm = app.scanner.scanner_metrics.time_ilm(lae.event.action);
    let options = ObjectOptions {
        transition: TransitionOptions {
            status: lifecycle::TRANSITION_PENDING.to_string(),
            tier: lae.event.storage_class.clone(),
            e_tag: oi.e_tag.clone(),
            ..Default::default()
        },
        lifecycle_audit_event: lae,
        version_id: oi.version_id.clone(),
        versioned: app.buckets.bucket_versioning_sys.prefix_enabled(&oi.bucket, &oi.name).await,
        version_suspended: app.buckets.bucket_versioning_sys.prefix_suspended(&oi.bucket, &oi.name).await,
        m_time: oi.mod_time,
        ..Default::default()
    };
    let error = object_api.transition_object(ctx, &oi.bucket, &oi.name, options).await;
    // defer func() { if err != nil { return }; timeILM(1) }()
    if error.is_ok() {
        time_ilm(1);
    }
    error
}

pub fn is_zero_i64(value: &i64) -> bool { *value == 0 }

pub fn audit_tier_actions(tiers: &'static TiersState, ctx: &Ctx, tier: &str, bytes: i64) -> Box<dyn Fn(Option<&Error>) + Send + Sync> {
    let start_time = Timestamp::now();
    let ctx = ctx.clone();
    let tier = tier.to_string();
    Box::new(move |err: Option<&Error>| {
        // Record only when audit targets configured.
        if logger::audit_targets().is_empty() {
            return;
        }

        let mut op = AuditTierOp {
            tier: tier.clone(),
            output_bytes: bytes,
            ..Default::default()
        };

        if let Some(err) = err {
            op.error = err.to_string();
            tiers.tier_metrics.log_failure(&tier);
        } else {
            let since = start_time.elapsed();
            op.time_to_response_ns = since.as_nanos() as i64;
            tiers.tier_metrics.observe(&tier, since);
            tiers.tier_metrics.log_success(&tier);
        }

        logger::request_info(&ctx).append_tags("tierStats", &op.string());
    })
}
