use crate::{MARK_DELETE, NO_OP, PURGE, SRBucketDeleteOp, time_is_zero};
use std::collections::HashMap;
use s3lite_time::Timestamp;
use crate::site_replication::equal_site::most_recent_time;
use crate::site_replication::sr_bucket_stats_summary::SrBucketStatsSummary;

/// Where a bucket exists across the sites and which site changed it last.
#[derive(Default)]
pub(super) struct BucketPresence {
    pub(super) latest_id: String,
    pub(super) last_update: Timestamp,
    pub(super) with_bucket: Vec<String>,
    pub(super) missing_bucket: Vec<String>,
    pub(super) deleted_count: usize,
}

impl BucketPresence {
pub(super) fn survey(bucket_stats: &HashMap<String, SrBucketStatsSummary>) -> Self {
        let mut presence = Self::default();
        for (deployment_id, summary) in bucket_stats.iter() {
            let recent_update = most_recent_time(summary.meta.created_at, summary.meta.deleted_at);
            if time_is_zero(&presence.last_update) || recent_update > presence.last_update {
                presence.last_update = recent_update;
                presence.latest_id = deployment_id.clone();
            }
            if summary.bucket_marked_deleted {
                presence.deleted_count += 1;
            }
            if summary.has_bucket {
                presence.with_bucket.push(deployment_id.clone());
            } else {
                presence.missing_bucket.push(deployment_id.clone());
            }
        }
        presence
    }

/// What is to be done with a bucket that its latest site deleted.
    pub(super) fn delete_op(&self, site_count: usize) -> SRBucketDeleteOp {
        if self.with_bucket.len() == site_count && self.deleted_count == site_count {
            NO_OP
        } else if self.with_bucket.is_empty() && self.missing_bucket.len() == site_count {
            PURGE
        } else {
            MARK_DELETE
        }
    }
}
