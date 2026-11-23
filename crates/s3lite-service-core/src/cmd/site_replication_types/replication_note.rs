use s3lite_time::Timestamp;

/// What a log line of the bucket metadata replication tells about one configuration of a bucket.
pub struct ReplicationNote<'note> {
    pub bucket: &'note str,
    pub file: &'note str,
    pub reason: &'note str,
    /// The time stamp the event carries.
    pub source_time: Timestamp,
    /// The creation time of the bucket on this site.
    pub created: Timestamp,
    pub detail: &'note str,
}
