use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

/// UploadInfo contains information about the newly uploaded or copied object.
#[derive(Debug, Clone, Default)]
pub struct UploadInfo {
    pub bucket: String,
    pub key: String,
    pub e_tag: String,
    pub size: i64,
    pub last_modified: Timestamp,
    pub location: String,
    pub version_id: String,

    // Lifecycle expiry-date and ruleID associated with the expiry
    // not to be confused with `Expires` HTTP header.
    pub expiration: Timestamp,

    // Verified checksum values, if any.
    // Values are base64 (standard) encoded.
    // For multipart objects this is a checksum of the checksum of each part.
    pub checksum_crc32: String,
    pub checksum_crc32_c: String,
    pub checksum_sha1: String,
    pub checksum_sha256: String,
    pub checksum_crc64_nvme: String,
}
