use s3lite_time::Timestamp;

/// The reset of the replication to one remote target.
pub(super) struct ResetPlan {
    pub(super) bucket: String,
    pub(super) arn: String,
    pub(super) tgt_arn: String,
    pub(super) reset_id: String,
    pub(super) before: Timestamp,
}
