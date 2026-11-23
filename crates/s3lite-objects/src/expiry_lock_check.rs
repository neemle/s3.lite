use s3lite_ports::cmd::engine_vocab::ObjectLockState;
use s3lite_service_core::cmd::{ObjectLockStateOps, lock_revision_time};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::replication::{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP, OBJECT_LOCK_RETENTION_TIMESTAMP};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use std::collections::HashMap;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::replication;
use crate::internal::http as xhttp;

// checkedExpiryRefused reports whether a set must keep a version whose ILM
// expiry the pools approved with the Object Lock state approved, by the
// metadata goi the set reads under the same lock. A pending purge always
// keeps it: its status orders nothing. The approved hold or retention only
// replaces the one the set reads when it is strictly newer; otherwise the
// protection the set reads stands, also when it is newer than the approval.
pub fn checked_expiry_refused(lc: &lifecycle::Lifecycle, lr: &objectlock::Retention, rcfg: &Option<replication::Config>, goi: &ObjectInfo, approved: &ObjectLockState) -> bool {
    let evaluator = lifecycle::new_evaluator(lc.clone()).with_lock_retention(Some(lr.clone())).with_replication_config(rcfg.clone());
    let mut object = goi.to_lifecycle_opts();
    if evaluator.is_pending_replication(&object) {
        return true;
    }
    let local = lifecycle_lock_state(&goi.user_defined);
    object.user_defined = goi.user_defined.clone();
    if lock_revision_newer(&approved.legal_hold_timestamp, &local.legal_hold_timestamp) {
        object.user_defined.insert(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_lowercase(), approved.legal_hold.clone());
    }
    if lock_revision_newer(&approved.retention_timestamp, &local.retention_timestamp) && !local.compliance_would_weaken(approved) {
        object.user_defined.insert(xhttp::AMZ_OBJECT_LOCK_MODE.to_lowercase(), approved.mode.clone());
        object.user_defined.insert(xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_lowercase(), approved.retain_until.clone());
    }
    evaluator.is_object_locked(&object)
}

// lockRevisionNewer reports whether the revision stamped newer strictly
// supersedes the one stamped older.
pub fn lock_revision_newer(newer: &str, older: &str) -> bool {
    let (newer_time, newer_valid) = lock_revision_time(newer);
    let (older_time, older_valid) = lock_revision_time(older);
    newer_valid && older_valid && newer_time > older_time
}

// lifecycleLockState returns the Object Lock state of metadata as the
// lifecycle evaluator reads it (objectlock.GetObjectRetentionMeta and
// GetObjectLegalHoldMeta): a lowercase key before its canonical form. The
// stored state (storedObjectLockState) only has lowercase keys.
pub fn lifecycle_lock_state(metadata: &HashMap<String, String>) -> ObjectLockState {
    let get = |canonical: &str| -> String {
        if let Some(value) = metadata.get(&canonical.to_lowercase()) {
            return value.clone();
        }
        metadata.get(canonical).cloned().unwrap_or_default()
    };
    ObjectLockState {
        mode: get(objectlock::AMZ_OBJECT_LOCK_MODE),
        retain_until: get(objectlock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE),
        retention_timestamp: get(&format!("{RESERVED_METADATA_PREFIX}{OBJECT_LOCK_RETENTION_TIMESTAMP}")),
        legal_hold: get(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD),
        legal_hold_timestamp: get(&format!("{RESERVED_METADATA_PREFIX}{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP}")),
        ..Default::default()
    }
}
