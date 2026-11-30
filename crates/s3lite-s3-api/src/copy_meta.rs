//! The metadata a copy stores: the source's, or the request's with `x-amz-metadata-directive: REPLACE`, the storage class,
//! the tags (`x-amz-tagging-directive`) and the replica / replication markers.
use http::HeaderMap;
use crate::errors::from_code;
use crate::write::Write;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_services::cmd::{
    extract_metadata_from_req, extract_replication_metadata_from_mime, get_request_header_or_query_value, is_directive_replace,
    is_directive_valid, monotonic_metadata_timestamp, reconcile_stored_object_tags,
};
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::{bucket::replication, crypto, http as xhttp};
use s3lite_services::s3_client::pkg::tags;
use s3lite_types::cmd::{META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID, ObjectInfo};
use s3lite_types::reloc::api_errors::{ERR_INVALID_METADATA_DIRECTIVE, ERR_INVALID_STORAGE_CLASS, ERR_INVALID_TAG_DIRECTIVE};
use s3lite_types::reloc::replication::{REPLICA_STATUS, REPLICA_TIMESTAMP, TAGGING_TIMESTAMP};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3s::S3Result;
use std::collections::HashMap;

/// The directives and the storage class of the request must be valid.
pub(crate) fn validate_request(writer: &Write) -> S3Result<()> {
    let headers = &writer.head.headers;
    if !is_directive_valid(&xhttp::hdr::get(headers, xhttp::AMZ_METADATA_DIRECTIVE)) {
        return Err(from_code(ERR_INVALID_METADATA_DIRECTIVE));
    }
    if !is_directive_valid(&xhttp::hdr::get(headers, xhttp::AMZ_TAG_DIRECTIVE)) {
        return Err(from_code(ERR_INVALID_TAG_DIRECTIVE));
    }
    let class = requested_class(writer);
    if !class.is_empty() && !storageclass::is_valid(&class) {
        return Err(from_code(ERR_INVALID_STORAGE_CLASS));
    }
    Ok(())
}

/// The storage class the request asks for (header or query), empty for none.
pub(crate) fn requested_class(writer: &Write) -> String {
    get_request_header_or_query_value(&writer.head, xhttp::AMZ_STORAGE_CLASS).0
}

pub(crate) fn tag_replace(headers: &HeaderMap) -> bool {
    is_directive_replace(&xhttp::hdr::get(headers, xhttp::AMZ_TAG_DIRECTIVE))
}

pub(crate) fn meta_replace(headers: &HeaderMap) -> bool {
    is_directive_replace(&xhttp::hdr::get(headers, xhttp::AMZ_METADATA_DIRECTIVE))
}

/// The destination metadata: with REPLACE the request's (plus the replica markers of a trusted replica), otherwise the
/// source's minus its tiering state and SSE headers; the requested storage class wins either way.
pub(crate) fn destination_metadata(writer: &Write, source: &HashMap<String, String>) -> S3Result<HashMap<String, String>> {
    let (class, _) = get_request_header_or_query_value(&writer.head, xhttp::AMZ_STORAGE_CLASS);
    let mut metadata = if meta_replace(&writer.head.headers) { requested(writer)? } else { inherited(source) };
    if !class.is_empty() {
        metadata.insert(xhttp::AMZ_STORAGE_CLASS.to_string(), class);
    }
    Ok(metadata)
}

fn requested(writer: &Write) -> S3Result<HashMap<String, String>> {
    let mut metadata = extract_metadata_from_req(&writer.cx.ctx, &writer.head).map_err(|error| writer.fail(&error))?;
    if writer.trust.replica {
        extract_replication_metadata_from_mime(&writer.cx.ctx, Some(&xhttp::hdr::go_map(&writer.head.headers)), &mut metadata).map_err(|error| writer.fail(&error))?;
    }
    Ok(metadata)
}

fn inherited(source: &HashMap<String, String>) -> HashMap<String, String> {
    let tiering = [META_TIER_NAME.as_str(), META_TIER_STATUS.as_str(), META_TIER_OBJ_NAME.as_str(), META_TIER_VERSION_ID.as_str()];
    let mut metadata: HashMap<String, String> =
        source.iter().filter(|(k, _)| !tiering.contains(&k.as_str())).map(|(k, value)| (k.clone(), value.clone())).collect();
    crypto::remove_sse_headers(&mut metadata);
    metadata
}

/// The tags of the copy: the source's, or the request's with `x-amz-tagging-directive: REPLACE` (which must parse).
pub(crate) fn destination_tags(writer: &Write, source_tags: &str) -> S3Result<String> {
    if !tag_replace(&writer.head.headers) {
        return Ok(source_tags.to_string());
    }
    let requested = writer.head.value(xhttp::AMZ_OBJECT_TAGGING);
    tags::parse_object_tags(&requested).map_err(|error| writer.fail(&error))?;
    Ok(requested)
}

/// The tag state of the destination: an ordinary copy stamps the tag time now (never behind the one it replaces); a replica
/// copy keeps the order the source gave it against what the destination stores.
pub(crate) struct TagState<'a> {
    pub tags: &'a str,
    pub stored_tags: &'a str,
    pub stored_stamp: &'a str,
    pub local_stamp: &'a str,
    pub source_stamp: s3lite_time::Timestamp,
}

pub(crate) fn stamp_tags(metadata: &mut HashMap<String, String>, replica: bool, tags: &TagState<'_>) {
    let stamp_key = format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}");
    if !replica {
        metadata.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), tags.tags.to_string());
        metadata.insert(stamp_key, monotonic_metadata_timestamp(&utc_now().to_rfc3339_nano(), tags.local_stamp));
    } else if !tags.source_stamp.is_zero() {
        // an empty value with a timestamp is an ordered deletion
        metadata.insert(stamp_key, tags.source_stamp.to_rfc3339_nano());
        metadata.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), tags.tags.to_string());
        reconcile_stored_object_tags(metadata, tags.stored_tags, tags.stored_stamp);
    } else {
        metadata.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), tags.stored_tags.to_string());
        if tags.stored_stamp.is_empty() {
            metadata.remove(&stamp_key);
        } else {
            metadata.insert(stamp_key, tags.stored_stamp.to_string());
        }
    }
}

/// The REPLICA markers of a write by a trusted replication source.
pub(crate) fn replica_markers(metadata: &mut HashMap<String, String>) {
    let (prefix, replica) = (RESERVED_METADATA_PREFIX_LOWER, replication::REPLICA.to_string());
    metadata.insert(format!("{prefix}{REPLICA_STATUS}"), replica.clone());
    metadata.insert(format!("{prefix}{REPLICA_TIMESTAMP}"), utc_now().to_rfc3339_nano());
    metadata.insert(xhttp::AMZ_BUCKET_REPLICATION_STATUS.to_string(), replica);
}

/// The stored tag state of the version a replica copy rewrites.
pub(crate) fn stored_stamp(info: &ObjectInfo) -> String {
    info.user_defined.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}")).cloned().unwrap_or_default()
}

#[cfg(test)]
mod storage_class_tests;
