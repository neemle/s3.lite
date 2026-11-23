//! PORT OF go-src/internal/bucket/replication/datatypes.go (77 lines)
#![warn(unused_must_use)]
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

use std::sync::LazyLock;

//go:generate msgp -file=$GOFILE
// (msgp output replaced by serde derives)

/// StatusType of Replication for x-amz-replication-status header
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StatusType(pub String);

/// Type - replication type enum
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Type(pub i32);

/// Pending - replication is pending.
pub static PENDING: LazyLock<StatusType> = LazyLock::new(|| StatusType("PENDING".to_string()));

/// Completed - replication completed ok.
pub static COMPLETED: LazyLock<StatusType> = LazyLock::new(|| StatusType("COMPLETED".to_string()));

/// CompletedLegacy was called "COMPLETE" incorrectly.
pub static COMPLETED_LEGACY: LazyLock<StatusType> = LazyLock::new(|| StatusType("COMPLETE".to_string()));

/// Failed - replication failed.
pub static FAILED: LazyLock<StatusType> = LazyLock::new(|| StatusType("FAILED".to_string()));

/// Replica - this is a replica.
pub static REPLICA: LazyLock<StatusType> = LazyLock::new(|| StatusType("REPLICA".to_string()));

impl StatusType {
    /// String returns string representation of status
    pub fn string(&self) -> String {
        self.0.clone()
    }

    /// Empty returns true if this status is not set
    pub fn empty(&self) -> bool {
        self.0 == ""
    }
}

impl std::fmt::Display for StatusType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// VersionPurgeStatusType represents status of a versioned delete or permanent delete w.r.t bucket replication
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VersionPurgeStatusType(pub String);

/// VersionPurgePending - versioned delete replication is pending.
pub static VERSION_PURGE_PENDING: LazyLock<VersionPurgeStatusType> =
    LazyLock::new(|| VersionPurgeStatusType("PENDING".to_string()));

/// VersionPurgeComplete - versioned delete replication is now complete, erase version on disk.
pub static VERSION_PURGE_COMPLETE: LazyLock<VersionPurgeStatusType> =
    LazyLock::new(|| VersionPurgeStatusType("COMPLETE".to_string()));

/// VersionPurgeFailed - versioned delete replication failed.
pub static VERSION_PURGE_FAILED: LazyLock<VersionPurgeStatusType> =
    LazyLock::new(|| VersionPurgeStatusType("FAILED".to_string()));

impl VersionPurgeStatusType {
    /// Empty returns true if purge status was not set.
    pub fn empty(&self) -> bool {
        self.0 == ""
    }

    /// Pending returns true if the version is pending purge.
    pub fn pending(&self) -> bool {
        *self == *VERSION_PURGE_PENDING || *self == *VERSION_PURGE_FAILED
    }
}

impl std::fmt::Display for VersionPurgeStatusType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
