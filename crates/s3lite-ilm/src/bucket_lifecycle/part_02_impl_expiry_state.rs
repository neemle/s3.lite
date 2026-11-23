use anyhow::anyhow;
use crate::ilm_ports::IlmSlots;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::tiers;
use s3lite_service_core::cmd::hub_ports::TierLookup;
use s3lite_state::Svc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::cmd::AppState;
use std::sync::Arc;
use std::collections::HashMap;
use crate::cmd::LifecycleError;
use anyhow::Result;
use crate::cmd::TierManagerHandle;
use crate::cmd::TransitionState;
use crate::cmd::TransitionTask;
use crate::cmd::new_expiry_state;
use std::sync::atomic::{AtomicI32, AtomicI64};
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;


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
