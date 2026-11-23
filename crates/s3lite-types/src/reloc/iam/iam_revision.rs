use parking_lot::RwLock as PLRwLock;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use const_format::concatcp;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_policy::domain::policy;
use s3lite_s3client::pkg::set;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::reloc::iam::path_policy::utc_now;

// Deletions occupy the original IAM config path. They contain no secret or
// grant and are hidden by the normal loaders, but remain available to heal
// and to timestamp comparisons after a restart. Do not age them out: a peer
// can be offline indefinitely.
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)] // records of other kinds carry only some of these fields
#[serde(rename = "iamRevision")]
pub struct IamRevision {
    #[serde(rename = "updatedAt")]
    pub updated_at: Timestamp,
    #[serde(rename = "UpdateDate")]
    pub update_date: Timestamp,
    #[serde(rename = "deleted")]
    pub deleted: bool,
    #[serde(rename = "revokedBefore")]
    pub revoked_before: Timestamp,
    #[serde(rename = "expiresAt", skip_serializing_if = "s3lite_time::Timestamp::is_zero")] // omitempty
    pub expires_at: Timestamp,
    #[serde(rename = "credentials")]
    pub credentials: auth::Credentials,
}

impl IamRevision {
pub fn timestamp(&self) -> Timestamp {
        if self.update_date.is_after(self.updated_at) {
            return self.update_date.clone();
        }
        self.updated_at.clone()
    }
}

impl IamRevision {
// A deleted revision whose expiry has passed: nothing is left to track.
    pub(super) fn is_expired_tombstone(&self) -> bool {
        self.deleted && !self.expires_at.is_zero() && utc_now().is_after(self.expires_at)
    }

// mergeWithPrevious folds the tracked `previous` revision into this observation; false when it is stale or changes
    // nothing.
    pub(super) fn merge_previous(&mut self, previous: &IamRevision) -> bool {
        // A concurrent read that began before a write must not roll it back.
        if previous.timestamp().is_after(self.timestamp()) || (previous.deleted && !self.deleted && !self.timestamp().is_after(previous.timestamp())) {
            return false;
        }
        if previous.revoked_before.is_after(self.revoked_before) {
            self.revoked_before = previous.revoked_before.clone();
        }
        !(previous.timestamp().is_equal(self.timestamp()) && previous.deleted == self.deleted && previous.revoked_before.is_equal(self.revoked_before))
    }
}
