use s3lite_time::Timestamp;

// What the stored record says of itself: when it was last updated and whether it is a tombstone.
pub(super) struct RecordFacts {
    pub(super) updated_at: Timestamp,
    pub(super) deleted: bool,
}
