use crate::cmd::{
    BucketsState, HostPorts, InvalidArgument, InvalidVersionID, NULL_VERSION_ID, ObjectLayer,
    Svc, TeleState,
};
use crate::internal::http as xhttp;
use crate::cmd::{
    AppState, BucketMetaSlot, ExpiryState, ExpiryStats, IlmState, LifecycleError, LifecycleSys,
    ReqHead, TierManagerHandle, TransitionState, TransitionTask,
    s3_log_if,
};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use anyhow::{Error, Result, anyhow};
use std::sync::atomic::{AtomicI32, AtomicI64};
use tokio::sync::mpsc;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::ilm_ports::IlmSlots;
use s3lite_types::reloc::ilm::LcEventSrc;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;

// NewLifecycleSys - creates new lifecycle system.
pub fn new_lifecycle_sys_over(metadata: BucketMetaSlot, tele: &'static TeleState, runtime: HostPorts<'static>) -> Box<LifecycleSys> {
    Box::new(LifecycleSys { meta: metadata, tele, rt: runtime })
}

// newExpiryState creates an expiryState with buffered channels allocated for
// each ILM expiry task type.
pub fn new_expiry_state(ctx: Ctx, obj_api: Arc<dyn ObjectLayer>, n: i32, app: &'static AppState) -> Arc<ExpiryState> {
    let state = Arc::new(ExpiryState {
        mu: parking_lot::RwLock::new(()),
        workers: parking_lot::RwLock::new(None),
        ctx,
        obj_api,
        stats: ExpiryStats::default(),
        app,
    });
    state.resize_workers(n);
    state
}

pub fn init_background_expiry(app: &'static AppState, ctx: Ctx, object_api: Arc<dyn ObjectLayer>) {
    app.ilm.set_expiry_state(new_expiry_state(ctx, object_api, app.ilm.ilm_config.get_expiration_workers() as i32, app));
}

// newTransitionState returns a transitionState object ready to be initialized
// via its Init method.
pub fn new_transition_state(ctx: Ctx, app: &'static AppState) -> Arc<TransitionState> {
    let (sender, receiver) = mpsc::channel::<TransitionTask>(100000);
    let (ktx, krx) = mpsc::unbounded_channel::<()>();
    Arc::new(TransitionState { host: app.host_ports(), 
        transition_ch: sender,
        transition_ch_rx: Arc::new(tokio::sync::Mutex::new(receiver)),
        ctx,
        obj_api: parking_lot::RwLock::new(None),
        mu: parking_lot::Mutex::new(()),
        num_workers: AtomicI32::new(0),
        kill_ch: ktx,
        kill_ch_rx: Arc::new(tokio::sync::Mutex::new(krx)),
        active_tasks: AtomicI64::new(0),
        missed_immediate_tasks: AtomicI64::new(0),
        last_day_mu: parking_lot::RwLock::new(()),
        last_day_stats: parking_lot::Mutex::new(HashMap::new()),
        app,
    })
}

pub async fn validate_transition_tier(tiers: &Svc<dyn TierManagerHandle>, lc: &lifecycle::Lifecycle) -> Result<()> {
    for rule in lc.rules.iter() {
        for storage_class in [&rule.transition.storage_class, &rule.noncurrent_version_transition.storage_class] {
            if !storage_class.is_empty() && !tiers.is_tier_valid(storage_class) {
                return Err(LifecycleError::InvalidStorageClass.into());
            }
        }
    }
    Ok(())
}

// enqueueTransitionImmediate enqueues obj for transition if eligible.
// This is to be called after a successful upload of an object (version).
pub async fn enqueue_transition_immediate(ilm: &IlmState, object: ObjectInfo, source: LcEventSrc) {
    if let Ok(lc) = ilm.lifecycle_sys().get_value(&object.bucket).await {
        let event = lc.evaluate(&object.to_lifecycle_opts());
        match event.action {
            lifecycle::TRANSITION_ACTION | lifecycle::TRANSITION_VERSION_ACTION => {
                if object.delete_marker || object.is_dir {
                    // nothing to transition
                    return;
                }
                ilm.transition_state_now().unwrap().queue_transition_task(object, event, source);
            }
            _ => {}
        }
    }
}

// postRestoreOpts returns ObjectOptions with version-id from the POST restore object request for a given bucket and object.
pub async fn post_restore_opts(buckets: &BucketsState, ctx: &Ctx, request_head: &ReqHead, bucket: &str, object: &str) -> Result<ObjectOptions> {
    let versioned = buckets.bucket_versioning_sys.prefix_enabled(bucket, object).await;
    let version_suspended = buckets.bucket_versioning_sys.prefix_suspended(bucket, object).await;
    let vid = request_head.form().get_value(xhttp::VERSION_ID).trim().to_string();
    if !vid.is_empty() && vid != NULL_VERSION_ID {
        if let Err(err) = uuid::Uuid::parse_str(&vid) {
            s3_log_if(ctx, Err::<(), Error>(anyhow!("{err}")), &[]);
            return Err(anyhow::Error::new(InvalidVersionID {
                bucket: bucket.to_string(),
                object: object.to_string(),
                version_id: vid.clone(), ..Default::default()
            }));
        }
        if !versioned && !version_suspended {
            return Err(anyhow::Error::new(InvalidArgument {
                bucket: bucket.to_string(),
                object: object.to_string(),
                err: Some(anyhow!("version-id specified {vid} but versioning is not enabled on {bucket}").into()), ..Default::default()
            }));
        }
    }
    Ok(ObjectOptions {
        versioned: versioned,
        version_suspended: version_suspended,
        version_id: vid,
        ..Default::default()
    })
}
