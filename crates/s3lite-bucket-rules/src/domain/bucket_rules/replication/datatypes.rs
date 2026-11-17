//! PORT OF go-src/internal/bucket/replication/datatypes.go (77 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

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
pub static Pending: LazyLock<StatusType> = LazyLock::new(|| StatusType("PENDING".to_string()));

/// Completed - replication completed ok.
pub static Completed: LazyLock<StatusType> = LazyLock::new(|| StatusType("COMPLETED".to_string()));

/// CompletedLegacy was called "COMPLETE" incorrectly.
pub static CompletedLegacy: LazyLock<StatusType> = LazyLock::new(|| StatusType("COMPLETE".to_string()));

/// Failed - replication failed.
pub static Failed: LazyLock<StatusType> = LazyLock::new(|| StatusType("FAILED".to_string()));

/// Replica - this is a replica.
pub static Replica: LazyLock<StatusType> = LazyLock::new(|| StatusType("REPLICA".to_string()));

impl StatusType {
    /// String returns string representation of status
    pub fn String(&self) -> String {
        self.0.clone()
    }

    /// Empty returns true if this status is not set
    pub fn Empty(&self) -> bool {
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
pub static VersionPurgePending: LazyLock<VersionPurgeStatusType> =
    LazyLock::new(|| VersionPurgeStatusType("PENDING".to_string()));

/// VersionPurgeComplete - versioned delete replication is now complete, erase version on disk.
pub static VersionPurgeComplete: LazyLock<VersionPurgeStatusType> =
    LazyLock::new(|| VersionPurgeStatusType("COMPLETE".to_string()));

/// VersionPurgeFailed - versioned delete replication failed.
pub static VersionPurgeFailed: LazyLock<VersionPurgeStatusType> =
    LazyLock::new(|| VersionPurgeStatusType("FAILED".to_string()));

impl VersionPurgeStatusType {
    /// Empty returns true if purge status was not set.
    pub fn Empty(&self) -> bool {
        self.0 == ""
    }

    /// Pending returns true if the version is pending purge.
    pub fn Pending(&self) -> bool {
        *self == *VersionPurgePending || *self == *VersionPurgeFailed
    }
}

impl std::fmt::Display for VersionPurgeStatusType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
