use s3lite_service_core::internal::http as xhttp;
use anyhow::Result;
use s3lite_time::Timestamp;
use crate::object_api_options::parse_source_time;

/// The timestamps and the ETag a trusted replication source sends along with a write (all empty otherwise).
pub(super) struct ReplicationSource {
    pub(super) m_time: Timestamp,
    pub(super) retention_timestamp: Timestamp,
    pub(super) legal_hold_timestamp: Timestamp,
    pub(super) tagging_timestamp: Timestamp,
    pub(super) etag: String,
}

impl ReplicationSource {
pub(super) fn from_headers(headers: &::http::HeaderMap, trusted_replication: bool) -> Result<ReplicationSource> {
        if !trusted_replication {
            return Ok(ReplicationSource { m_time: Timestamp::default(), retention_timestamp: Timestamp::default(), legal_hold_timestamp: Timestamp::default(), tagging_timestamp: Timestamp::default(), etag: String::new() });
        }
        Ok(ReplicationSource {
            m_time: parse_source_time(headers, xhttp::SRV_SOURCE_M_TIME.get())?,
            retention_timestamp: parse_source_time(headers, xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP.get())?,
            legal_hold_timestamp: parse_source_time(headers, xhttp::SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP.get())?,
            tagging_timestamp: parse_source_time(headers, xhttp::SRV_SOURCE_TAGGING_TIMESTAMP.get())?,
            etag: xhttp::hdr::get(headers, xhttp::SRV_SOURCE_E_TAG.get()).trim().to_string(),
        })
    }
}
