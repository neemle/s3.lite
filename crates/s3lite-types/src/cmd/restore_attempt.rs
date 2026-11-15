//! The restore attempt vocabulary (W3 phase 2): the marker key, the restore errors and timeouts, `restoreAttempt` with
//! `targets` / `owns`. The part of the pools layer that needs the drive set (`restoreGeneration`, heal, publication) stays
//! in `cmd::restore_attempt`, which adds `ownsGeneration` as the extension trait `RestoreAttemptGeneration`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc};
use const_format::concatcp;
use once_cell::sync::Lazy;
use crate::vendor::errors;
use crate::internal::bucket::lifecycle;
use crate::internal::http as xhttp;

// The version that POST marks ongoing names the native restore attempt that
// owns the marker. Clients cannot set it: requests with reserved metadata are
// refused, and it is never extracted from headers.
pub const restoreAttemptKey: &str = concatcp!(ReservedMetadataPrefixLower, "restore-attempt");

// restoreTakeoverWait bounds how long a POST waits for the restore lock
// of its version. A running restore holds it for its whole run.
pub const restoreTakeoverWait: Duration = Duration::from_secs(2);
// restoreResetAttemptTimeout bounds the synchronous cleanup attempt made
// after a restore fails. A caller whose context has ended must not wait for
// another object operation to release the restore lock; the recovery loop
// below retries the cleanup after this attempt gives up.
pub const restoreResetAttemptTimeout: Duration = Duration::from_millis(100);
// restoreCleanupTimeout bounds each status reset and convergence pass.
pub const restoreCleanupTimeout: Duration = Duration::from_secs(60);

// restoreRecoveryDelays are the in-memory retries that clear the ongoing
// marker of a restore that failed before it could clear the marker itself.
// A restart loses them; a later POST then takes the marker over.
pub static restoreRecoveryDelays: Lazy<Vec<Duration>> = Lazy::new(|| {
    vec![Duration::ZERO, Duration::from_millis(100), Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(30), Duration::from_secs(2 * 60)]
});

// restoreResetError marks a failed restore that may have left its ongoing
// marker behind. The pools layer hands it to recoverRestoreStatus.
#[derive(Debug)]
pub struct restoreResetError {
    pub error: Error,
}

impl restoreResetError {
    pub fn Unwrap(&self) -> &Error {
        &self.error
    }
}

impl std::fmt::Display for restoreResetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error)
    }
}

impl std::error::Error for restoreResetError {}

// restoreVersionID is the explicit version ID of a resolved restore target.
pub fn restoreVersionID(versionID: &str) -> String {
    if versionID == "" {
        return nullVersionID.to_string();
    }
    versionID.to_string()
}

// restoreAttempt identifies one native restore of one stored version.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct restoreAttempt {
    #[serde(rename = "id")]
    pub ID: String,
    #[serde(rename = "v")]
    pub VersionID: String, // "null" for the null version
    #[serde(rename = "e")]
    pub ETag: String,
    #[serde(rename = "s")]
    pub Size: i64,
    #[serde(rename = "m")]
    pub ModTime: Timestamp,
}

pub fn newRestoreAttempt(oi: &ObjectInfo) -> restoreAttempt {
    restoreAttempt {
        ID: mustGetUUID(),
        VersionID: restoreVersionID(&oi.VersionID),
        ETag: oi.ETag.clone(),
        Size: oi.Size,
        ModTime: oi.ModTime,
    }
}

impl restoreAttempt {
    pub fn String(&self) -> String {
        let a = self;
        let b = serde_json::to_vec(a).unwrap_or_default();
        String::from_utf8_lossy(&b).to_string()
    }

    // targets reports whether oi is still the version the attempt was made for.
    // A replacement under the same version ID differs in ETag, size or ModTime.
    pub fn targets(&self, oi: &ObjectInfo) -> bool {
        let a = self;
        !oi.DeleteMarker && restoreVersionID(&oi.VersionID) == a.VersionID &&
            oi.ETag == a.ETag && oi.Size == a.Size && oi.ModTime == a.ModTime &&
            oi.TransitionedObject.Status == lifecycle::TransitionComplete
    }

    // owns reports whether the version is ongoing under this attempt.
    pub fn owns(&self, oi: &ObjectInfo) -> bool {
        let a = self;
        a.targets(oi) && oi.RestoreOngoing && oi.UserDefined.get(restoreAttemptKey).cloned().unwrap_or_default() == a.ID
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

s3lite_gostd::typed_error_copy!(RestoreError);
