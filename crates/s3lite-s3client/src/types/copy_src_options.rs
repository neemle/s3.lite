use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

/// CopySrcOptions: what a server-side copy needs to know about its source besides the name: the version to copy.
#[derive(Debug, Clone, Default)]
pub struct CopySrcOptions {
    pub version_id: String,
}
