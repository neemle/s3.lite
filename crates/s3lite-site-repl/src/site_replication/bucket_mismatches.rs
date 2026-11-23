
/// The comparison of one bucket configuration across the sites.
#[derive(Default)]
pub(super) struct BucketMismatches {
    pub(super) tags: bool,
    pub(super) object_lock: bool,
    pub(super) sse: bool,
    pub(super) cors: bool,
    pub(super) versioning: bool,
    pub(super) policy: bool,
    pub(super) replication: bool,
    pub(super) quota: bool,
}
