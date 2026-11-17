//! The metadata a copy stores: the source's, or the request's with `x-amz-metadata-directive: REPLACE`, the storage class,
//! the tags (`x-amz-tagging-directive`) and the replica / replication markers.
use http::HeaderMap;
use crate::errors::from_code;
use crate::write::Write;
use s3lite_kernel::domain::kernel::miscutil::UTCNow;
use s3lite_services::cmd::{
    extractMetadataFromReq, extractReplicationMetadataFromMime, getRequestHeaderOrQueryValue, isDirectiveReplace,
    isDirectiveValid, monotonicMetadataTimestamp, reconcileStoredObjectTags,
};
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::{bucket::replication, crypto, http as xhttp};
use s3lite_services::s3_client::pkg::tags;
use s3lite_types::cmd::{metaTierName, metaTierObjName, metaTierStatus, metaTierVersionID, ObjectInfo};
use s3lite_types::reloc::api_errors::{ErrInvalidMetadataDirective, ErrInvalidStorageClass, ErrInvalidTagDirective};
use s3lite_types::reloc::replication::{ReplicaStatus, ReplicaTimestamp, TaggingTimestamp};
use s3lite_types::reloc::reserved::ReservedMetadataPrefixLower;
use s3s::S3Result;
use std::collections::HashMap;

/// The directives and the storage class of the request must be valid.
pub(crate) fn validate_request(w: &Write) -> S3Result<()> {
    let h = &w.head.headers;
    if !isDirectiveValid(&xhttp::hdr::get(h, xhttp::AmzMetadataDirective)) {
        return Err(from_code(ErrInvalidMetadataDirective));
    }
    if !isDirectiveValid(&xhttp::hdr::get(h, xhttp::AmzTagDirective)) {
        return Err(from_code(ErrInvalidTagDirective));
    }
    let class = xhttp::hdr::get(h, xhttp::AmzStorageClass);
    if !class.is_empty() && !storageclass::IsValid(&class) {
        return Err(from_code(ErrInvalidStorageClass));
    }
    Ok(())
}

/// The storage class the request asks for (header or query), empty for none.
pub(crate) fn requested_class(w: &Write) -> String {
    getRequestHeaderOrQueryValue(&w.head, xhttp::AmzStorageClass).0
}

pub(crate) fn tag_replace(h: &HeaderMap) -> bool {
    isDirectiveReplace(&xhttp::hdr::get(h, xhttp::AmzTagDirective))
}

pub(crate) fn meta_replace(h: &HeaderMap) -> bool {
    isDirectiveReplace(&xhttp::hdr::get(h, xhttp::AmzMetadataDirective))
}

/// The destination metadata: with REPLACE the request's (plus the replica markers of a trusted replica), otherwise the
/// source's minus its tiering state and SSE headers; the requested storage class wins either way.
pub(crate) fn destination_metadata(w: &Write, source: &HashMap<String, String>) -> S3Result<HashMap<String, String>> {
    let (class, _) = getRequestHeaderOrQueryValue(&w.head, xhttp::AmzStorageClass);
    let mut metadata = if meta_replace(&w.head.headers) { requested(w)? } else { inherited(source) };
    if !class.is_empty() {
        metadata.insert(xhttp::AmzStorageClass.to_string(), class);
    }
    Ok(metadata)
}

fn requested(w: &Write) -> S3Result<HashMap<String, String>> {
    let mut metadata = extractMetadataFromReq(&w.cx.ctx, &w.head).map_err(|e| w.fail(&e))?;
    if w.trust.replica {
        extractReplicationMetadataFromMime(&w.cx.ctx, Some(&xhttp::hdr::go_map(&w.head.headers)), &mut metadata).map_err(|e| w.fail(&e))?;
    }
    Ok(metadata)
}

fn inherited(source: &HashMap<String, String>) -> HashMap<String, String> {
    let tiering = [metaTierName.as_str(), metaTierStatus.as_str(), metaTierObjName.as_str(), metaTierVersionID.as_str()];
    let mut metadata: HashMap<String, String> =
        source.iter().filter(|(k, _)| !tiering.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    crypto::RemoveSSEHeaders(&mut metadata);
    metadata
}

/// The tags of the copy: the source's, or the request's with `x-amz-tagging-directive: REPLACE` (which must parse).
pub(crate) fn destination_tags(w: &Write, source_tags: &str) -> S3Result<String> {
    if !tag_replace(&w.head.headers) {
        return Ok(source_tags.to_string());
    }
    let requested = w.head.value(xhttp::AmzObjectTagging);
    tags::ParseObjectTags(&requested).map_err(|e| w.fail(&e))?;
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

pub(crate) fn stamp_tags(metadata: &mut HashMap<String, String>, replica: bool, t: &TagState<'_>) {
    let stamp_key = format!("{ReservedMetadataPrefixLower}{TaggingTimestamp}");
    if !replica {
        metadata.insert(xhttp::AmzObjectTagging.to_string(), t.tags.to_string());
        metadata.insert(stamp_key, monotonicMetadataTimestamp(&UTCNow().to_rfc3339_nano(), t.local_stamp));
    } else if !t.source_stamp.is_zero() {
        // an empty value with a timestamp is an ordered deletion
        metadata.insert(stamp_key, t.source_stamp.to_rfc3339_nano());
        metadata.insert(xhttp::AmzObjectTagging.to_string(), t.tags.to_string());
        reconcileStoredObjectTags(metadata, t.stored_tags, t.stored_stamp);
    } else {
        metadata.insert(xhttp::AmzObjectTagging.to_string(), t.stored_tags.to_string());
        if t.stored_stamp.is_empty() {
            metadata.remove(&stamp_key);
        } else {
            metadata.insert(stamp_key, t.stored_stamp.to_string());
        }
    }
}

/// The REPLICA markers of a write by a trusted replication source.
pub(crate) fn replica_markers(metadata: &mut HashMap<String, String>) {
    let (prefix, replica) = (ReservedMetadataPrefixLower, replication::Replica.to_string());
    metadata.insert(format!("{prefix}{ReplicaStatus}"), replica.clone());
    metadata.insert(format!("{prefix}{ReplicaTimestamp}"), UTCNow().to_rfc3339_nano());
    metadata.insert(xhttp::AmzBucketReplicationStatus.to_string(), replica);
}

/// The stored tag state of the version a replica copy rewrites.
pub(crate) fn stored_stamp(info: &ObjectInfo) -> String {
    info.UserDefined.get(&format!("{ReservedMetadataPrefixLower}{TaggingTimestamp}")).cloned().unwrap_or_default()
}
