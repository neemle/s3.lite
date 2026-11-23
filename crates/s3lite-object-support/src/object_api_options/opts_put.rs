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
use crate::object_api_options::replication_source::ReplicationSource;

// helper for Go's time.Parse(time.RFC3339[Nano], s)
pub fn parse_rfc3339(text: &str) -> Result<Timestamp> {
    Ok(Timestamp(DateTime::parse_from_rfc3339(text)?.with_timezone(&Utc)))
}

/// The timestamp a replication source sends in the header; none when the header is absent or empty.
pub(crate) fn parse_source_time(headers: &::http::HeaderMap, header_name: &str) -> Result<Timestamp> {
    let text = xhttp::hdr::get(headers, header_name).trim().to_string();
    if text.is_empty() {
        return Ok(Timestamp::default());
    }
    parse_rfc3339(&text).map_err(|error| anyhow!("Unable to parse {}, failed with {}", header_name, error))
}

pub async fn del_opts(buckets: &BucketsState, ctx: &Ctx, request_head: &ReqHead, bucket: &str, object: &str) -> Result<ObjectOptions> {
    let mut options = get_opts(buckets, ctx, request_head, bucket, object).await?;
    let headers = &request_head.headers;

    let force_delete = xhttp::hdr::get(headers, xhttp::SRV_FORCE_DELETE);
    if !force_delete.is_empty() {
        options.delete_prefix = s3lite_kernel::domain::kernel::parse::parse_bool(&force_delete)?;
    }

    let (versioning, _) = check_bucket_delete_metadata(buckets, bucket).await?;
    let versioning = versioning.unwrap_or_default(); // TODO(port): Go *Versioning pointer, nil-handling

    options.versioned = versioning.prefix_enabled(object);
    // Objects matching prefixes should not leave delete markers,
    // dramatically reduces namespace pollution while keeping the
    // benefits of replication, make sure to apply version suspension
    // only at bucket level instead.
    options.version_suspended = versioning.suspended();
    // For directory objects, delete `null` version permanently.
    if is_dir_object(object) && options.version_id.is_empty() {
        options.version_id = NULL_VERSION_ID.to_string();
    }

    if is_trusted_replication(ctx) {
        options.delete_marker = parse_bool_header(bucket, object, headers, xhttp::SRV_SOURCE_DELETE_MARKER)?;
        options.m_time = parse_source_time(headers, xhttp::SRV_SOURCE_M_TIME).map_err(|error| invalid_argument(bucket, object, error))?;
    }
    Ok(options)
}

// A caller-chosen version ID writes that version in place. Only trusted
// replication may recreate a source version under its original ID.
fn check_put_version_id(version_id: &str, bucket: &str, object: &str, versioned: bool) -> Result<()> {
    if version_id.is_empty() || version_id == NULL_VERSION_ID {
        return Ok(());
    }
    if uuid::Uuid::parse_str(version_id).is_err() {
        return Err(InvalidVersionID { bucket: bucket.to_string(), object: object.to_string(), version_id: version_id.to_string(), ..Default::default() }.into());
    }
    if !versioned {
        return Err(invalid_argument(bucket, object, anyhow!("VersionID specified {}, but versioning not enabled on bucket={}", "", bucket)));
    }
    Ok(())
}

// get ObjectOptions for PUT calls from encryption headers and metadata
pub async fn put_opts_from_req(buckets: &BucketsState, ctx: &Ctx, request_head: &ReqHead, obj: ObjRef<'_>, metadata: Option<HashMap<String, String>>) -> Result<ObjectOptions> {
    let ObjRef { bucket, object } = obj;
    let trusted_replication = is_trusted_replication(ctx);
    let versioned = buckets.bucket_versioning_sys.prefix_enabled(bucket, object).await;
    let version_suspended = buckets.bucket_versioning_sys.prefix_suspended(bucket, object).await;

    let version_id = request_head.form().get_value(xhttp::VERSION_ID).trim().to_string();
    if !version_id.is_empty() && !trusted_replication {
        return Err(anyhow::Error::new(AuthTokenError::Authentication));
    }
    check_put_version_id(&version_id, bucket, object, versioned)?;
    let mut options = put_opts_from_headers(&request_head.headers, metadata, trusted_replication).map_err(|error| invalid_argument(bucket, object, error))?;

    // For directory objects skip creating new versions.
    options.version_id = if is_dir_object(object) && version_id.is_empty() { NULL_VERSION_ID.to_string() } else { version_id };
    options.versioned = versioned;
    options.version_suspended = version_suspended;
    Ok(options)
}

/// The options of a write that asks for SSE-KMS.
fn kms_put_opts(headers: &::http::HeaderMap, metadata: HashMap<String, String>) -> Result<ObjectOptions> {
    let (key_id, context) = crypto::S3KMS.parse_http(Some(headers))?;
    // kms.Context implements encoding.TextMarshaler, so handing it to the
    // SDK's interface{} parameter would serialize the context as a JSON
    // string, which the receiving ParseHTTP rejects; a nil Context is a
    // typed nil there and would be sent as "{}". Pass a plain map, or
    // nothing when no context was requested.
    let sse_kms = encrypt::new_ssekms(&key_id, context.map(|context| context.0));
    Ok(ObjectOptions { server_side_encryption: Some(sse_kms), user_defined: metadata, ..Default::default() })
}

pub(crate) fn put_opts_from_headers(headers: &::http::HeaderMap, metadata: Option<HashMap<String, String>>, trusted_replication: bool) -> Result<ObjectOptions> {
    let source = ReplicationSource::from_headers(headers, trusted_replication)?;
    let metadata = metadata.unwrap_or_default();
    let mut options = if crypto::S3KMS.is_requested(headers) {
        kms_put_opts(headers, metadata)?
    } else {
        // default case of passing encryption headers and UserDefined metadata to backend
        get_default_opts(headers, Some(metadata))?
    };
    options.m_time = source.m_time;
    options.replication_request = trusted_replication;
    // These timestamps order replicated retention, legal hold and tagging updates.
    options.replication_source_legalhold_timestamp = source.legal_hold_timestamp;
    options.replication_source_retention_timestamp = source.retention_timestamp;
    options.replication_source_tagging_timestamp = source.tagging_timestamp;
    options.preserve_e_tag = source.etag;
    Ok(options)
}

// get ObjectOptions for Copy calls with encryption headers provided on the target side and source side metadata
pub async fn copy_dst_opts(buckets: &BucketsState, ctx: &Ctx, request_head: &ReqHead, object: ObjRef<'_>, metadata: Option<HashMap<String, String>>) -> Result<ObjectOptions> {
    hash::get_content_checksum(&request_head.headers)?;
    put_opts_from_req(buckets, ctx, request_head, object, metadata).await
}

// get ObjectOptions for Copy calls with encryption headers provided on the source side
pub fn copy_src_opts(ctx: &Ctx, request_head: &ReqHead, _bucket: &str, _object: &str) -> Result<ObjectOptions> {
    // default case of passing encryption headers to backend
    let mut options = get_default_opts(&request_head.headers, None)?;
    options.replication_request = is_replica_trusted(ctx);
    Ok(options)
}

// get ObjectOptions for CompleteMultipart calls
pub fn complete_multipart_opts(ctx: &Ctx, request_head: &ReqHead, bucket: &str, object: &str) -> Result<ObjectOptions> {
    let headers = &request_head.headers;
    let trusted_replication = is_trusted_replication(ctx);
    let mut options = ObjectOptions::default();
    if trusted_replication {
        options.m_time = parse_source_time(headers, xhttp::SRV_SOURCE_M_TIME).map_err(|error| invalid_argument(bucket, object, error))?;
    }

    options.want_checksum_type = xhttp::hdr::get(headers, xhttp::AMZ_CHECKSUM_TYPE);
    if !matches!(options.want_checksum_type.as_str(), "" | xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE | xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT) {
        return Err(hash::ERR_INVALID_CHECKSUM.clone().into());
    }

    options.want_checksum = hash::get_content_checksum(headers)?;
    // Transfer SSEC key in opts.EncryptFn
    if crypto::SSEC.is_requested(headers)
        && let Ok(key) = parse_sse_customer_request(request_head) {
            // Set EncryptFn to return SSEC key
            options.encrypt_fn = Some(Arc::new(move |_base_key: &str, _data: &[u8]| -> Vec<u8> { key.clone() }));
        }
    if trusted_replication {
        options.replication_request = true;
        options.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}Actual-Object-Size"), xhttp::hdr::get(headers, xhttp::SRV_REPLICATION_ACTUAL_OBJECT_SIZE));
        let ssec_checksum = xhttp::hdr::get(headers, REPLICATION_SSEC_CHECKSUM_HEADER);
        if !ssec_checksum.is_empty() {
            options.user_defined.insert(REPLICATION_SSEC_CHECKSUM_HEADER.to_string(), ssec_checksum);
        }
    }
    Ok(options)
}
