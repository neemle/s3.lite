use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};
use crate::types::replication_status::ReplicationStatus;

#[derive(Debug, Clone, Default)]
pub struct AdvancedPutOptions {
    pub source_version_id: String,
    pub source_e_tag: String,
    pub replication_status: ReplicationStatus,
    pub source_m_time: Timestamp,
    pub replication_request: bool,
    pub retention_timestamp: Timestamp,
    pub tagging_timestamp: Timestamp,
    pub legalhold_timestamp: Timestamp,
    pub replication_validity_check: bool,
}

impl AdvancedPutOptions {
/// The s3.lite internal (replication) headers that are set.
    pub(super) fn headers(&self) -> Vec<(&'static str, String)> {
        let time = |timestamp: &Timestamp| if timestamp.is_zero() { String::new() } else { timestamp.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true) };
        let flag = |flag: bool| if flag { "true".to_string() } else { String::new() };
        let candidates = [
            ("X-Amz-Replication-Status", self.replication_status.0.to_string()),
            ("X-Minio-Source-Mtime", time(&self.source_m_time)),
            ("X-Minio-Source-Etag", self.source_e_tag.clone()),
            ("X-Minio-Source-Replication-Request", flag(self.replication_request)),
            ("X-Minio-Source-Replication-Check", flag(self.replication_validity_check)),
            ("X-Minio-Source-Replication-LegalHold-Timestamp", time(&self.legalhold_timestamp)),
            ("X-Minio-Source-Replication-Retention-Timestamp", time(&self.retention_timestamp)),
            ("X-Minio-Source-Replication-Tagging-Timestamp", time(&self.tagging_timestamp)),
        ];
        candidates.into_iter().filter(|(_, value)| !value.is_empty()).collect()
    }
}
