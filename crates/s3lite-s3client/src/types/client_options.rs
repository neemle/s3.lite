use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};
use crate::types::bucket_lookup_type::BucketLookupType;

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
