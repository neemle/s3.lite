use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

/// BucketInfo container for bucket metadata.
#[derive(Debug, Clone, Default)]
pub struct BucketInfo {
    // The name of the bucket.
    pub name: String,
    // Date the bucket was created.
    pub creation_date: Timestamp,
}
