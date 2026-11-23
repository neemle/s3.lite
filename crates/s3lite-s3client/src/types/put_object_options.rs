use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};
use crate::types::retention_mode::RetentionMode;
use crate::types::legal_hold_status::LegalHoldStatus;
use crate::types::user_header::{encode_user_tags, user_metadata_header};
use crate::types::advanced_put_options::AdvancedPutOptions;

/// PutObjectOptions represents options specified by user for PutObject call
#[derive(Debug, Clone, Default)]
pub struct PutObjectOptions {
    pub user_metadata: HashMap<String, String>,
    pub user_tags: HashMap<String, String>,
    pub content_type: String,
    pub content_encoding: String,
    pub content_disposition: String,
    pub content_language: String,
    pub cache_control: String,
    pub expires: Timestamp,
    pub mode: RetentionMode,
    pub retain_until_date: Timestamp,
    pub server_side_encryption: Option<ServerSide>,
    pub storage_class: String,
    pub part_size: u64,
    pub legal_hold: LegalHoldStatus,
    pub send_content_md5: bool,
    pub disable_content_sha256: bool,
    pub disable_multipart: bool,
    pub internal: AdvancedPutOptions,
}

impl PutObjectOptions {
/// Header - constructs the headers from metadata entered by user in
    /// PutObjectOptions struct
    pub fn header(&self) -> HashMap<String, Vec<String>> {
        let mut header: HashMap<String, Vec<String>> = HashMap::new();
        let mut set = |k: &str, text: &str| {
            header.insert(k.to_string(), vec![text.to_string()]);
        };

        let content_type = if self.content_type == "" { "application/octet-stream" } else { self.content_type.as_str() };
        set("Content-Type", content_type);
        for (k, value) in self.plain_headers() {
            set(k, &value);
        }
        for (k, value) in self.user_metadata.iter() {
            set(&user_metadata_header(k), value);
        }
        // s3.lite internal (replication) headers, as S3 client PutObjectOptions.Header().
        for (k, value) in self.internal.headers() {
            set(k, &value);
        }
        if let Some(sse) = &self.server_side_encryption {
            sse.marshal_to(|k, value| {
                header.insert(k.to_string(), vec![value.to_string()]);
            });
        }
        header
    }

/// The headers of the plain options that are set (empty ones are left out): content headers, object lock,
    /// storage class and tags.
    fn plain_headers(&self) -> Vec<(&'static str, String)> {
        let http_time = |timestamp: &Timestamp, format: &str| if timestamp.is_zero() { String::new() } else { timestamp.format(format).to_string() };
        let candidates = [
            ("Content-Encoding", self.content_encoding.clone()),
            ("Content-Disposition", self.content_disposition.clone()),
            ("Content-Language", self.content_language.clone()),
            ("Cache-Control", self.cache_control.clone()),
            ("Expires", http_time(&self.expires, "%a, %d %b %Y %H:%M:%S GMT")),
            ("X-Amz-Object-Lock-Mode", self.mode.0.clone()),
            ("X-Amz-Object-Lock-Retain-Until-Date", http_time(&self.retain_until_date, "%Y-%m-%dT%H:%M:%SZ")),
            ("X-Amz-Object-Lock-Legal-Hold", self.legal_hold.0.clone()),
            ("X-Amz-Storage-Class", self.storage_class.clone()),
            // Tag keys/values are validated server side.
            ("X-Amz-Tagging", encode_user_tags(&self.user_tags)),
        ];
        candidates.into_iter().filter(|(_, value)| !value.is_empty()).collect()
    }
}
