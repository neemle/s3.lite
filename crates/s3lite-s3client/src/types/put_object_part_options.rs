use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

/// PutObjectPartOptions contains options for PutObjectPart API
#[derive(Default)]
pub struct PutObjectPartOptions {
    pub md5_base64: String,
    pub sha256_hex: String,
    pub sse: Option<ServerSide>,
    pub custom_header: Header,
    pub trailer: Header,
    pub disable_content_sha256: bool,
}
