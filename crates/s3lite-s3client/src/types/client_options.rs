use crate::pkg::credentials::Credentials;
use crate::types::BucketLookupType;

/// Transport-erased options kept by the client.
#[derive(Debug, Clone, Default)]
pub struct ClientOptions {
    pub creds: Credentials,
    pub secure: bool,
    pub region: String,
    pub bucket_lookup: BucketLookupType,
    pub max_retries: i32,
    /// The custom HTTP transport (`Options::Transport`); the default reqwest stack when empty.
    pub transport: crate::transport::TransportHandle,
}
