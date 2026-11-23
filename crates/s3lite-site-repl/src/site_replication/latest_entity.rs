use s3lite_time::Timestamp;

/// The site that holds the most recent update of an IAM entity, with the stats of the entity on that site.
pub struct LatestEntity<Stat> {
    pub deployment_id: String,
    pub updated_at: Timestamp,
    pub stat: Stat,
}
