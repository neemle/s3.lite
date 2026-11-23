use crate::convert::non_empty;
use crate::ctx::Cx;
use crate::errors::from_err;
use crate::precond;
use crate::read::{Read, sse_headers};
use crate::reply::Sink;
use anyhow::Error;
use bytes::{Bytes, BytesMut};
use futures::{Stream, StreamExt};
use http::HeaderMap;
use s3lite_ports::cmd::object_api_interface::{CheckPreconditionFn, ObjectOptions};
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_services::cmd::{
    AppState, EventArgs, GET_OBJECT_API, LC_EVENT_SRC_S3_GET_OBJECT, ProxyRequest, ProxyResult,
    authorize_versioned_request_with_existing_tags,
    authorize_versioned_request_with_potential_tags, current_replication_stats,
    decrypt_object_info, error_resp_to_object_error, get_decrypted_e_tag, get_proxy_targets,
    proxy_get_to_replication_target, repl_log_if, send_event_to,
};
use s3lite_services::internal::{crypto, event};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{
    ObjectInfo, is_err_bucket_not_found, is_err_invalid_range, is_err_object_not_found,
    is_err_precondition_failed, is_err_read_quorum, is_err_version_not_found, object_info_of_err,
};
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_types::reloc::readers::GetObjectReader;
use s3s::dto::{GetObjectInput, GetObjectOutput, StreamingBlob};
use s3s::{S3Error, S3Request, S3Response, S3Result};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

pub(super) struct PipeStream(pub(super) mpsc::Receiver<Result<Bytes, std::io::Error>>);

impl Stream for PipeStream {
    type Item = Result<Bytes, std::io::Error>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}
