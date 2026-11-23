use crate::*;
use s3lite_service_core::internal::http as xhttp;
use s3lite_rpc_proto::cmd::AuthTokenError;
use std::collections::HashMap;
use s3lite_service_core::cmd::{
    ObjRef, ReqHead, check_bucket_delete_metadata, get_default_opts, get_opts, invalid_argument,
    is_replica_trusted, is_trusted_replication, parse_bool_header, parse_sse_customer_request,
};
use s3lite_ports::cmd::ObjectOptions;
use anyhow::{Result, anyhow};
use s3lite_kernel::domain::kernel::objnames::is_dir_object;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use chrono::{DateTime, Utc};
use s3lite_crypto::internal::crypto::Type;
use std::sync::Arc;
use s3lite_types::reloc::replication::REPLICATION_SSEC_CHECKSUM_HEADER;
use s3lite_crypto::internal::crypto;
use s3lite_hash::internal::hash;
use s3lite_s3client::pkg::encrypt;
use crate::object_api_options::opts_put::parse_source_time;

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
            m_time: parse_source_time(headers, xhttp::SRV_SOURCE_M_TIME)?,
            retention_timestamp: parse_source_time(headers, xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP)?,
            legal_hold_timestamp: parse_source_time(headers, xhttp::SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP)?,
            tagging_timestamp: parse_source_time(headers, xhttp::SRV_SOURCE_TAGGING_TIMESTAMP)?,
            etag: xhttp::hdr::get(headers, xhttp::SRV_SOURCE_E_TAG).trim().to_string(),
        })
    }
}
