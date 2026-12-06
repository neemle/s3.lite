//! `*s3c.Object`: the body of a GET response as a reader (api-get-object.go).
#![warn(unused_must_use)]
use crate::vendor_names;
use anyhow::anyhow;
use bytes::Bytes;
use crate::base::Result;
use std::sync::Arc;
use futures::{Stream, StreamExt};
use parking_lot::Mutex;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};

use crate::request::{ClientInner, ReqMeta, check_bucket, check_object, header_map_of, to_object_info};
use crate::header::Header;
use crate::types::{GetObjectOptions, ObjectInfo};

type BodyStream = Pin<Box<dyn Stream<Item = std::result::Result<Bytes, std::io::Error>> + Send>>;

/// Object is the body of an answered GET: it implements (async and blocking) Read and Close.
#[derive(Clone)]
pub struct Object {
    state: Arc<Mutex<ObjectState>>,
}

struct ObjectState {
    closed: bool,
    stream: BodyStream,
    /// the part of the last chunk that has not been read yet
    leftover: Bytes,
}

impl std::fmt::Debug for Object {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Object{..}")
    }
}

pub(super) fn body_stream(resp: reqwest::Response) -> BodyStream {
    Box::pin(resp.bytes_stream().map(|chunk| chunk.map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))))
}

const CLOSED_MESSAGE: &str = "Object is already closed. Bad file descriptor.";

impl Object {
    /// The object whose bytes are the body of an already issued response (Core.GetObject).
    pub(super) fn from_response(stream: BodyStream) -> Object {
        Object { state: Arc::new(Mutex::new(ObjectState { closed: false, stream, leftover: Bytes::new() })) }
    }

    /// Close - The behavior of Close after the first call returns error for subsequent Close() calls.
    pub fn close(&self) -> Result<()> {
        let mut state = self.state.lock();
        if state.closed {
            return Err(anyhow!(CLOSED_MESSAGE));
        }
        state.closed = true;
        Ok(())
    }
}

/// Sync `io.ReadCloser` view of an object handle (the handle shares its state across clones).
impl s3lite_rt::io::ReadCloser for Object {
    fn read_into(&self, buffer: &mut [u8]) -> Result<usize> {
        let mut copy = self.clone();
        std::io::Read::read(&mut copy, buffer).map_err(anyhow::Error::new)
    }
    fn close(&self) -> Result<()> {
        Object::close(self)
    }
}

impl std::io::Read for Object {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let handle = tokio::runtime::Handle::try_current().map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "s3client Object.Read needs a tokio runtime"))?;
        let run = || handle.block_on(async { tokio::io::AsyncReadExt::read(self, buffer).await });
        match handle.runtime_flavor() {
            tokio::runtime::RuntimeFlavor::MultiThread => tokio::task::block_in_place(run),
            _ => Err(std::io::Error::new(std::io::ErrorKind::Other, "s3client Object.Read: blocking read needs a multi-thread runtime")),
        }
    }
}

impl AsyncRead for Object {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let mut guard = self.state.lock();
        let state: &mut ObjectState = &mut *guard;
        if state.closed {
            return Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::Other, CLOSED_MESSAGE)));
        }
        loop {
            if buffer.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            if !state.leftover.is_empty() {
                let count = std::cmp::min(buffer.remaining(), state.leftover.len());
                buffer.put_slice(&state.leftover[..count]);
                state.leftover = state.leftover.slice(count..);
                return Poll::Ready(Ok(()));
            }
            match state.stream.as_mut().poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Some(Ok(bytes))) => state.leftover = bytes,
                Poll::Ready(Some(Err(error))) => return Poll::Ready(Err(error)),
                Poll::Ready(None) => return Poll::Ready(Ok(())),
            }
        }
    }
}

impl ClientInner {
    /// The GET of an object: the body as an [`Object`], its info and the response headers.
    pub(super) async fn get_object(&self, bucket: &str, object: &str, options: &GetObjectOptions) -> Result<(Object, ObjectInfo, Header)> {
        let response = self.execute(&reqwest::Method::GET, get_meta(bucket, object, options)).await?;
        let info = to_object_info(bucket, object, response.headers())?;
        let headers = header_map_of(response.headers());
        Ok((Object::from_response(body_stream(response)), info, headers))
    }

    /// HEAD of an object.
    pub(super) async fn stat_object(&self, bucket: &str, object: &str, options: &GetObjectOptions) -> Result<ObjectInfo> {
        check_bucket(bucket)?;
        check_object(object)?;
        let response = self.execute(&reqwest::Method::HEAD, get_meta(bucket, object, options)).await?;
        to_object_info(bucket, object, response.headers())
    }
}

pub(super) fn get_meta(bucket: &str, object: &str, options: &GetObjectOptions) -> ReqMeta {
    let mut metadata = ReqMeta::new(bucket, object).query_if(options.version_id != "", "versionId", &options.version_id).query_if(options.part_number > 0, "partNumber", &options.part_number.to_string());
    metadata = metadata.header_map(&options.header());
    metadata
        .header_if(options.internal.replication_delete_marker, vendor_names::SOURCE_DELETE_MARKER.get(), "true")
        .header_if(options.internal.is_replication_ready_for_delete_marker, vendor_names::CHECK_REPLICATION_READY.get(), "true")
        .header_if(options.internal.replication_proxy_request != "", vendor_names::SOURCE_PROXY_REQUEST.get(), &options.internal.replication_proxy_request)
}
