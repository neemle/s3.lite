use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::etag as etagpkg;
use s3lite_services::internal::http as xhttp;
use crate::convert::{etag, non_empty};
use crate::errors::from_code;
use crate::put::object_info_fn;
use crate::put_enc;
use crate::put_pre::{Mode, Verdict, install};
use crate::put_reply::{announce, put_headers, replicate, stamp_request_id};
use crate::reply::Sink;
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::UploadRef;
use s3lite_services::cmd::{
    LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD, ObjRef, ObjSweeper, ObjectInfoMetaCrypt,
    ObjectInfoMustReplicate, complete_multipart_opts, enqueue_transition_immediate,
    get_must_replicate_options, get_object_location, is_compressible, is_raw_ssec_replica,
    is_trusted_replication, new_obj_sweeper, put_opts_from_req, set_encryption_metadata,
};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::{crypto, event, hash};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{CompletePart, ObjectInfo};
use s3lite_types::reloc::api_errors::{
    ERR_INVALID_CHECKSUM, ERR_INVALID_PART_ORDER, ERR_INVALID_REQUEST, ERR_INVALID_STORAGE_CLASS,
    ERR_MISSING_PART,
};
use s3lite_types::reloc::replication::TAGGING_TIMESTAMP;
use s3lite_types::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use s3s::dto::{
    AbortMultipartUploadInput, AbortMultipartUploadOutput, ChecksumAlgorithm, ChecksumType,
    CompleteMultipartUploadInput, CompleteMultipartUploadOutput, CompletedPart,
    CreateMultipartUploadInput, CreateMultipartUploadOutput,
};
use s3s::{S3Request, S3Response, S3Result};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

/// How long a completion may take before the reply switches to keep-alive whitespace (the headers of the reply are then
/// already gone: the version id and SSE headers of a slow completion are not sent, see the s3s gap note). The smoke suite
/// lowers it with `S3LITE_COMPLETE_KEEPALIVE_AFTER_MS` to exercise the keep-alive reply.
pub(super) static FAST_COMPLETION: LazyLock<Duration> = LazyLock::new(|| {
    let ms = std::env::var("S3LITE_COMPLETE_KEEPALIVE_AFTER_MS").ok().and_then(|text| text.parse::<u64>().ok());
    Duration::from_millis(ms.unwrap_or(2000))
});
