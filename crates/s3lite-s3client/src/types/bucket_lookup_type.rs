use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

// ---------------------------------------------------------------------------------------------
// BucketLookupType

/// BucketLookupType is the type of bucket lookup (path style / virtual host style / auto).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BucketLookupType(pub i32);
