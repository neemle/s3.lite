use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::etag as etagpkg;
use s3lite_services::internal::http as xhttp;
use s3lite_services::cmd::{
    HostPorts, LC_EVENT_SRC_S3_PUT_OBJECT, ObjRef, ObjSweeper, ReqHead,
    enqueue_transition_immediate, extract_metadata_from_req, get_must_replicate_options,
    is_compressible, is_max_object_size, is_raw_ssec_replica, is_replica_trusted,
    must_get_uuid_bytes, new_obj_sweeper, new_s2_compress_reader, put_opts_from_req,
};
use http::HeaderMap;
use crate::chain::{Chain, CloseGuard, IndexFn, index_fn};
use crate::convert::etag;
use crate::errors::from_code;
use crate::put_enc;
use crate::put_pre::{Mode, Verdict, install};
use crate::put_reply::{announce, put_headers, replicate, stamp_request_id};
use crate::reply::Sink;
use crate::write::Write;
use futures::{StreamExt, TryStreamExt};
use s3lite_ports::cmd::object_api_interface::{GetObjectInfoFn, ObjectOptions};
use s3lite_ports::ports::object::ObjectRef;
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::{crypto, event, hash};
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::tags;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{
    ERR_ENTITY_TOO_LARGE, ERR_INVALID_CHECKSUM, ERR_INVALID_COPY_SOURCE, ERR_INVALID_DIGEST,
    ERR_INVALID_STORAGE_CLASS, ERR_MISSING_CONTENT_LENGTH, ERR_NOT_IMPLEMENTED,
};
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
use s3s::dto::{PutObjectInput, PutObjectOutput, StreamingBlob};
use s3s::{S3Request, S3Response, S3Result, TrailingHeaders};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The API a write answers as: the name the request log and the audit record carry, and the event it announces.
#[derive(Clone, Copy)]
pub(crate) struct Origin {
    pub api: &'static str,
    pub event: event::Name,
}

impl Origin {
pub(crate) const PUT: Origin = Origin { api: "PutObject", event: event::OBJECT_CREATED_PUT };

/// A browser form upload: the same write, announced as ObjectCreated:Post.
    pub(crate) const POST: Origin = Origin { api: "PostPolicyBucket", event: event::OBJECT_CREATED_POST };
}
