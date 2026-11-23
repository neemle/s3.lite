use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};
use crate::types::object_info::ObjectInfo;
use crate::types::common_prefix::CommonPrefix;

/// ListBucketV2Result is the result of a ListObjectsV2 (Core) call.
#[derive(Debug, Clone, Default)]
pub struct ListBucketV2Result {
    // A response can contain CommonPrefixes only if you have
    // specified a delimiter.
    pub common_prefixes: Vec<CommonPrefix>,
    // Metadata about each object returned.
    pub contents: Vec<ObjectInfo>,
    pub delimiter: String,

    // Encoding type used to encode object keys in the response.
    pub encoding_type: String,

    // A flag that indicates whether or not ListObjects returned all of the results
    // that satisfied the search criteria.
    pub is_truncated: bool,
    pub max_keys: i64,
    pub name: String,

    // Hold the token that will be sent in the next request to fetch the next group of keys
    pub next_continuation_token: String,

    pub continuation_token: String,
    pub prefix: String,

    // FetchOwner and StartAfter are currently not used
    pub fetch_owner: String,
    pub start_after: String,
}
