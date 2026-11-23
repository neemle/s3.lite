use s3lite_http::internal::http as xhttp;
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::cmd::{
    AuthCtx, EventArgs, HeaderEnv, IlmSlots, LcEventSrc, ObjRef, ObjectInfoMetaCrypt,
    apply_expiry_rule, apply_replication_trust, authorize_bucket_request_with,
    authorize_request_with, authorize_versioned_request_with_existing_tags,
    authorize_versioned_request_with_potential_tags, authorize_versioned_request_with_unread_tags,
    can_return_object_tags_header, eval_action_from_lifecycle, extract_resp_elements,
    get_condition_values, get_opts, get_replication_config, has_replication_marker,
    has_replication_marker_header, queue_replication_heal, recheck_read_expiry,
    replication_permission_allowed, set_object_headers, set_parts_count_headers, to_api_error,
};
use crate::ctx::{Cx, event_params};
use anyhow::Error;
use http::{HeaderMap, HeaderName, HeaderValue};
use std::sync::Arc;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::internal::crypto::Type;
use s3lite_services::internal::{auth, crypto, event, handlers, hash};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo, parse_request_range_spec};
use s3lite_types::reloc::api_errors::{
    APIErrorCode, ERR_BAD_REQUEST, ERR_INVALID_RANGE, ERR_INVALID_RANGE_PART_NUMBER, ERR_NONE,
    ERR_NO_SUCH_KEY,
};
use s3s::{S3Error, S3Request, S3Result};
use crate::read::constants::RESPONSE_OVERRIDES;

/// A request that carries replication markers is trusted when the caller may replicate the object: the context and the
/// request then carry the trust. True when the request is trusted.
pub(crate) async fn trust_replication_of(context: &mut Cx, bucket: &str, key: &str) -> bool {
    if !has_replication_marker_header(&context.head.headers) {
        return false;
    }
    let marked = has_replication_marker(&context.head.headers);
    let trusted = marked && replication_permission_allowed(&context.auth(), &context.ctx, &context.head, ObjRef { bucket, object: key }, policy::REPLICATE_OBJECT_ACTION).await;
    let (ctx, head) = apply_replication_trust(&context.ctx, &context.head, trusted, trusted);
    context.ctx = ctx;
    context.head = Arc::new(head);
    trusted
}

/// The notification event of an object access; the request ids of the reply are put into the response headers first.
pub(crate) async fn access_event(context: &Cx, bucket: &str, name: event::Name, reply: (&ObjectInfo, &mut HeaderMap)) -> EventArgs {
    let (oi, w) = reply;
    xhttp::hdr::set(w, xhttp::AMZ_REQUEST_ID, &context.info().request_id);
    xhttp::hdr::set(w, xhttp::AMZ_REQUEST_HOST_ID, context.host.node.local_node_name_hex());
    EventArgs {
        event_name: name,
        bucket_name: bucket.to_string(),
        object: oi.clone(),
        req_params: event_params(context.state.host_ports(), &context.ctx, &context.head),
        resp_elements: extract_resp_elements(w),
        user_agent: context.head.value("User-Agent"),
        host: handlers::get_source_ip(&context.head.source()),
    }
}

/// `setHeadGetRespHeaders`: the `response-*` query parameters replace the stored headers.
pub(super) fn response_overrides(w: &mut HeaderMap, form: &s3lite_urlkit::Values) {
    for (parameter, header) in RESPONSE_OVERRIDES {
        let values = form.iter().find(|(k, _)| k.eq_ignore_ascii_case(parameter)).map(|(_, value)| value.join(","));
        if let Some(value) = values {
            xhttp::hdr::set(w, header, value);
        }
    }
}

/// The replication state of a delete marker or a purged version, and the marker flags S3 shows for a deleted version.
/// With `exclusive` the purge status wins over the marker status (HeadObject), else both are shown (GetObject).
pub(super) fn marker_headers(headers: &mut HeaderMap, oi: &ObjectInfo, exclusive: bool) {
    let purge = !oi.version_purge_status.empty();
    if purge {
        put(headers, xhttp::SRV_DELETE_REPLICATION_STATUS, &oi.version_purge_status.to_string());
    }
    if !oi.replication_status.empty() && oi.delete_marker && !(exclusive && purge) {
        put(headers, xhttp::SRV_DELETE_MARKER_REPLICATION_STATUS, &oi.replication_status.to_string());
    }
    if !oi.version_id.is_empty() && oi.delete_marker {
        put(headers, xhttp::AMZ_VERSION_ID, &oi.version_id);
        put(headers, xhttp::AMZ_DELETE_MARKER, &oi.delete_marker.to_string());
    }
}

pub(crate) fn put(headers: &mut HeaderMap, name: &str, value: &str) {
    let name = HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes());
    if let (Ok(name), Ok(value)) = (name, HeaderValue::from_str(value)) {
        headers.insert(name, value);
    }
}

/// The SSE response headers of an encrypted object (the SSE-C ones repeat the algorithm and key digest of the request).
pub(crate) fn sse_headers(w: &mut HeaderMap, headers: &HeaderMap, oi: &ObjectInfo) {
    let metadata = &oi.user_defined;
    if crypto::S3KMS.is_encrypted(metadata) {
        xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS);
        xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, oi.kms_key_id());
        if let Some(context) = metadata.get(crypto::META_CONTEXT) {
            xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, context);
        }
    } else if crypto::S3.is_encrypted(metadata) {
        xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES);
    } else if crypto::SSEC.is_encrypted(metadata) {
        xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, xhttp::hdr::get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM));
        xhttp::hdr::set(w, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, xhttp::hdr::get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5));
    }
}
