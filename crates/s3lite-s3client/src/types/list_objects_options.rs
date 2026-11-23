use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

/// ListObjectsOptions holds all options of a list object request
#[derive(Debug, Clone, Default)]
pub struct ListObjectsOptions {
    // Include objects versions in the listing
    pub with_versions: bool,
    // Only list objects with the prefix
    pub prefix: String,
    // Ignore '/' delimiter
    pub recursive: bool,
    // Ask a server that can (an s3.lite one) to report the user metadata of each entry
    pub with_metadata: bool,
}
