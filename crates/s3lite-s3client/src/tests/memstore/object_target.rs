
/// The bucket, key and "bucket/key" of an object level request.
pub(super) struct ObjectTarget {
    pub(super) bucket: String,
    pub(super) key: String,
    pub(super) full: String,
}
