//! The restore attempt vocabulary (W3 phase 2): the marker key, the restore errors and timeouts, `restoreAttempt` with
//! `targets` / `owns`. The part of the pools layer that needs the drive set (`restoreGeneration`, heal, publication) stays
//! in `cmd::restore_attempt`, which adds `ownsGeneration` as the extension trait `RestoreAttemptGeneration`.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::cmd::restore_attempt;
use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::prelude::Error;
use crate::reloc::misc::must_get_uuid;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use const_format::concatcp;
use std::sync::LazyLock;
use crate::internal::bucket::lifecycle;

// The version that POST marks ongoing names the native restore attempt that
// owns the marker. Clients cannot set it: requests with reserved metadata are
// refused, and it is never extracted from headers.
pub const RESTORE_ATTEMPT_KEY: &str = concatcp!(RESERVED_METADATA_PREFIX_LOWER, "restore-attempt");

// restoreTakeoverWait bounds how long a POST waits for the restore lock
// of its version. A running restore holds it for its whole run.
pub const RESTORE_TAKEOVER_WAIT: Duration = Duration::from_secs(2);
// restoreResetAttemptTimeout bounds the synchronous cleanup attempt made
// after a restore fails. A caller whose context has ended must not wait for
// another object operation to release the restore lock; the recovery loop
// below retries the cleanup after this attempt gives up.
pub const RESTORE_RESET_ATTEMPT_TIMEOUT: Duration = Duration::from_millis(100);
// restoreCleanupTimeout bounds each status reset and convergence pass.
pub const RESTORE_CLEANUP_TIMEOUT: Duration = Duration::from_secs(60);

// restoreRecoveryDelays are the in-memory retries that clear the ongoing
// marker of a restore that failed before it could clear the marker itself.
// A restart loses them; a later POST then takes the marker over.
pub static RESTORE_RECOVERY_DELAYS: LazyLock<Vec<Duration>> = LazyLock::new(|| {
    vec![Duration::ZERO, Duration::from_millis(100), Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(30), Duration::from_secs(2 * 60)]
});

// restoreResetError marks a failed restore that may have left its ongoing
// marker behind. The pools layer hands it to recoverRestoreStatus.
#[derive(Debug)]
pub struct RestoreResetError {
    pub error: Error,
}

impl RestoreResetError {
}

impl std::fmt::Display for RestoreResetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error)
    }
}

impl std::error::Error for RestoreResetError {}

// restoreVersionID is the explicit version ID of a resolved restore target.
pub fn restore_version_id(version_id: &str) -> String {
    if version_id == "" {
        return NULL_VERSION_ID.to_string();
    }
    version_id.to_string()
}

// restoreAttempt identifies one native restore of one stored version.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "restoreAttempt")]
pub struct RestoreAttempt {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "v")]
    pub version_id: String, // "null" for the null version
    #[serde(rename = "e")]
    pub e_tag: String,
    #[serde(rename = "s")]
    pub size: i64,
    #[serde(rename = "m")]
    pub mod_time: Timestamp,
}

pub fn new_restore_attempt(oi: &ObjectInfo) -> RestoreAttempt {
    RestoreAttempt {
        id: must_get_uuid(),
        version_id: restore_version_id(&oi.version_id),
        e_tag: oi.e_tag.clone(),
        size: oi.size,
        mod_time: oi.mod_time,
    }
}

impl RestoreAttempt {

    // targets reports whether oi is still the version the attempt was made for.
    // A replacement under the same version ID differs in ETag, size or ModTime.
    pub fn targets(&self, oi: &ObjectInfo) -> bool {
        let restore_attempt = self;
        !oi.delete_marker && restore_version_id(&oi.version_id) == restore_attempt.version_id &&
            oi.e_tag == restore_attempt.e_tag && oi.size == restore_attempt.size && oi.mod_time == restore_attempt.mod_time &&
            oi.transitioned_object.status == lifecycle::TRANSITION_COMPLETE
    }

    // owns reports whether the version is ongoing under this attempt.
    pub fn owns(&self, oi: &ObjectInfo) -> bool {
        let restore_attempt = self;
        restore_attempt.targets(oi) && oi.restore_ongoing && oi.user_defined.get(RESTORE_ATTEMPT_KEY).cloned().unwrap_or_default() == restore_attempt.id
    }
}

// RestoreError - outcomes of a restore attempt that is not a plain success.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum RestoreError {
    /// RestoreError::RestoreInProgress: a restore holds the restore lock of the version.
    #[error("restore already in progress")]
    RestoreInProgress,
    /// RestoreError::RestoreSuperseded: the version no longer belongs to this attempt.
    /// The attempt must not rehydrate, complete or reset anything.
    #[error("restore attempt superseded")]
    RestoreSuperseded,
    /// RestoreError::RestoreUnchanged: a restore status update found nothing to write.
    #[error("restore status unchanged")]
    RestoreUnchanged,
    /// RestoreError::RestoreMoved: the version moved to another pool after the restore
    /// staged its copy in this one.
    #[error("restored version moved to another pool")]
    RestoreMoved,
    /// RestoreError::RestoreNotConverged: a publication that reached some drives but not
    /// a write quorum could not be brought back to the unrestored version yet.
    #[error("restore publication did not converge")]
    RestoreNotConverged,
}

