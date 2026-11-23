
/// What a bucket of a run starts with.
#[derive(Clone, Copy)]
pub(super) enum Start {
    /// The bucket does not exist.
    Nothing,
    /// An empty bucket.
    Bucket,
    /// A versioned bucket holding `obj` (two versions) and `other`.
    Versioned,
    /// A bucket with object lock holding `obj` and `other`.
    Locked,
}
