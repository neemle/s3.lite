use s3lite_services::internal::hash;

/// The reader inputs of the write: the body and what the client declared about it.
pub(crate) struct Input {
    pub reader: Box<dyn hash::AnyReader>,
    pub size: i64,
    pub actual: i64,
    pub md5: String,
    pub sha256: String,
}
