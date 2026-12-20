use s3lite_stored_model::VersionEntry;

// One revision of a version and the drives that hold it.
pub(super) struct HeldRevision {
    pub(super) entry: VersionEntry,
    pub(super) count: usize,
}
