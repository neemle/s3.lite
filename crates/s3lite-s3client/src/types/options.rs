use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};
use crate::types::constants::BUCKET_LOOKUP_AUTO;
use crate::types::bucket_lookup_type::BucketLookupType;
use crate::types::client_options::ClientOptions;
use crate::types::into_options::IntoOptions;

// ---------------------------------------------------------------------------------------------
// Options

/// Options for New method (Go: s3c.Options). `T` is the HTTP transport type (Go: http.RoundTripper);
/// it is generic so call sites can hand over whatever the vendor `net/http` shim defines.
#[derive(Debug, Clone)]
pub struct Options<T = ()> {
    pub creds: Credentials,
    pub secure: bool,
    pub transport: T,
    pub region: String,
    pub bucket_lookup: BucketLookupType,
    pub max_retries: i32,
}

impl<T: Default> Default for Options<T> {
    fn default() -> Self {
        Options {
            creds: Credentials::default(),
            secure: false,
            transport: T::default(),
            region: String::new(),
            bucket_lookup: BUCKET_LOOKUP_AUTO,
            max_retries: 0,
        }
    }
}

impl<T: IntoClientTransport> IntoOptions for Options<T> {
    fn into_options(self) -> ClientOptions {
        ClientOptions {
            creds: self.creds,
            secure: self.secure,
            region: self.region,
            bucket_lookup: self.bucket_lookup,
            max_retries: self.max_retries,
            transport: TransportHandle(self.transport.into_client_transport()),
        }
    }
}

impl<'a, T: IntoClientTransport + Clone> IntoOptions for &'a Options<T> {
    fn into_options(self) -> ClientOptions {
        ClientOptions {
            creds: self.creds.clone(),
            secure: self.secure,
            region: self.region.clone(),
            bucket_lookup: self.bucket_lookup,
            max_retries: self.max_retries,
            transport: TransportHandle(self.transport.clone().into_client_transport()),
        }
    }
}
