//! Items lowered out of `cmd/data_scanner/part_05_eval_action_from_lifecycle` so that the crates form a DAG (services split, phase A).

use crate::cmd::APPLY_ACTIONS_LOG_PREFIX;
use std::sync::Arc;
use std::time::Duration;
use s3lite_types::cmd::ObjectInfo;
use crate::cmd::SERVER_DEBUG_LOG;
use crate::cmd::enforce_retention_for_deletion;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_rules::internal::bucket::replication;
use crate::internal::event;
use s3lite_config::pkg::console;

pub async fn eval_action_from_lifecycle(ctx: &Ctx, lc: lifecycle::Lifecycle, lr: lock::Retention, rcfg: Option<&replication::Config>, object: ObjectInfo) -> lifecycle::Event {
    let event = lc.evaluate(&object.to_lifecycle_opts());
    if *SERVER_DEBUG_LOG {
        console::debugf(&format!("{} lifecycle: Secondary scan: {:?}
", *APPLY_ACTIONS_LOG_PREFIX, event.action));
    }

    let blocked = match event.action {
        // Skip if bucket has object locking enabled; To prevent the
        // possibility of violating an object retention on one of the
        // noncurrent versions of this object.
        lifecycle::DELETE_ALL_VERSIONS_ACTION | lifecycle::DEL_MARKER_DELETE_ALL_VERSIONS_ACTION => lr.lock_enabled,
        lifecycle::DELETE_VERSION_ACTION | lifecycle::DELETE_RESTORED_VERSION_ACTION => version_expiry_blocked(ctx, &lr, rcfg, &object),
        _ => false,
    };
    if blocked {
        return lifecycle::Event { action: lifecycle::NONE_ACTION, ..Default::default() };
    }
    event
}

/// Whether the expiry of a version is not applied: a version without ID, one held by the object lock, or one that
/// the replication still has to purge.
pub fn version_expiry_blocked(ctx: &Ctx, lr: &lock::Retention, rcfg: Option<&replication::Config>, object: &ObjectInfo) -> bool {
    // Defensive code, should never happen
    if object.version_id.is_empty() {
        return true;
    }
    if lr.lock_enabled && enforce_retention_for_deletion(ctx, object) {
        if *SERVER_DEBUG_LOG {
            console::debugf(&format!("{} lifecycle: {} v({}) is locked, not deleting
", *APPLY_ACTIONS_LOG_PREFIX, object.name, object.version_id));
        }
        return true;
    }
    rcfg.is_some_and(|config| !object.version_purge_status.empty() && config.has_active_rules(&object.name, true))
}

pub struct DynamicSleeper {
    pub mu: parking_lot::RwLock<DynamicSleeperInner>,

    // isScanner should be set when this is used by the scanner
    // to record metrics.
    pub is_scanner: bool,
}

pub struct DynamicSleeperInner {
    // Sleep factor
    pub factor: f64,

    // maximum sleep cap,
    // set to <= 0 to disable.
    pub max_sleep: Duration,

    // Don't sleep at all, if time taken is below this value.
    // This is to avoid too small costly sleeps.
    pub min_sleep: Duration,

    // cycle will be closed
    pub cycle: Arc<tokio::sync::Notify>,
}

// newDynamicSleeper
pub fn new_dynamic_sleeper(factor: f64, max_wait: Duration, is_scanner: bool) -> Arc<DynamicSleeper> {
    Arc::new(DynamicSleeper {
        mu: parking_lot::RwLock::new(DynamicSleeperInner {
            factor: factor,
            cycle: Arc::new(tokio::sync::Notify::new()),
            max_sleep: max_wait,
            min_sleep: Duration::from_micros(100),
        }),
        is_scanner: is_scanner,
    })
}
