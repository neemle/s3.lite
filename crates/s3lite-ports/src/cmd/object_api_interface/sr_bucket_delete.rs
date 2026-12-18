use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

/// The prefix of the records of replicated bucket deletes, in the meta bucket.
pub const SR_BUCKET_DELETE_RECORDS: &str = "config/silo/site-replication/bucket-deletes";

/// A replicated delete of a bucket: the site group it belongs to and the one bucket it may remove.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct SrBucketDelete {
    #[serde(rename = "Scope")]
    pub scope: String,
    /// The creation time of the bucket to remove; not after the epoch until this site reads it for its own delete.
    #[serde(rename = "TargetCreatedAt")]
    pub target_created_at: Timestamp,
    #[serde(rename = "DeletedAt")]
    pub deleted_at: Timestamp,
    /// Whether this site committed the delete and its peers have not all heard of it.
    #[serde(rename = "Retry")]
    pub retry: bool,
}

impl SrBucketDelete {
    /// The record of a delete this site is asked for, in the site group `scope`.
    pub fn local(scope: String) -> Self {
        Self { scope, ..Default::default() }
    }

    pub fn is_local(&self) -> bool {
        self.target_created_at <= Timestamp::epoch()
    }

    pub fn path(bucket: &str) -> String {
        format!("{SR_BUCKET_DELETE_RECORDS}/{bucket}")
    }
}
