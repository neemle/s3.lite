use crate::cmd::object_api_errors::GenericError;

// BucketRemoteIdenticalToSource remote already exists for this target type.
#[derive(Debug, Clone, Default)]
pub struct BucketRemoteIdenticalToSource {
    pub generic_error: GenericError,
    pub endpoint: String,
}

impl std::ops::Deref for BucketRemoteIdenticalToSource {
    type Target = GenericError;
    fn deref(&self) -> &GenericError { &self.generic_error }
}

impl BucketRemoteIdenticalToSource {
pub fn error(&self) -> String {
        let bucket_remote_identical_to_source = self;
        format!("Remote service endpoint {} is self referential to current cluster", bucket_remote_identical_to_source.endpoint)
    }
}

impl std::fmt::Display for BucketRemoteIdenticalToSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for BucketRemoteIdenticalToSource {}
