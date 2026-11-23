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

/// The response parameters of a presigned GET/HEAD that override stored headers (`response-content-type`, ...).
pub(super) const RESPONSE_OVERRIDES: [(&str, &str); 6] = [
    ("response-expires", "Expires"),
    ("response-content-type", "Content-Type"),
    ("response-cache-control", "Cache-Control"),
    ("response-content-encoding", "Content-Encoding"),
    ("response-content-language", "Content-Language"),
    ("response-content-disposition", "Content-Disposition"),
];
