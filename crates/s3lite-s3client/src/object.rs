//! `*s3c.Object`: a lazily fetched, seekable handle to a remote object (api-get-object.go).
#![warn(unused_must_use)]
use super::base::*;
use futures::{Stream, StreamExt};
use parking_lot::Mutex;
use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};

use super::request::*;
use super::types::*;

type BodyStream = Pin<Box<dyn Stream<Item = std::result::Result<Bytes, std::io::Error>> + Send>>;
type FetchFuture = Pin<Box<dyn Future<Output = Result<Fetched>> + Send>>;

pub(super) struct Fetched {
    pub stream: BodyStream,
    pub info: ObjectInfo,
    /// total object size when known (-1 otherwise)
    pub total: i64,
}

enum BodyState {
    Idle,
    Fetching(FetchFuture),
    Streaming { stream: BodyStream, leftover: Bytes },
    Eof,
}

impl Default for BodyState {
    fn default() -> Self {
        BodyState::Idle
    }
}

/// Object is a handle onto a remote object: it implements (async) Read, Seek, ReadAt and Stat.
#[derive(Clone, Default)]
pub struct Object {
    state: Arc<Mutex<ObjectState>>,
}

#[derive(Default)]
struct ObjectState {
    client: Option<Arc<ClientInner>>,
    bucket: String,
    key: String,
    opts: GetObjectOptions,
    offset: i64,
    closed: bool,
    seekable: bool,
    total: i64,
    info: Option<ObjectInfo>,
    body: BodyState,
}

impl std::fmt::Debug for Object {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Object{..}")
    }
}

pub(super) fn body_stream(resp: reqwest::Response) -> BodyStream {
    Box::pin(resp.bytes_stream().map(|chunk| chunk.map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))))
}

fn io_err(error: anyhow::Error) -> std::io::Error {
    // Keep the typed error reachable through the source chain (ErrorResponse, reqwest, ...).
    std::io::Error::new(std::io::ErrorKind::Other, error)
}

/// Parses the object size from `Content-Range: bytes a-b/total`.
fn total_from_content_range(headers: &reqwest::header::HeaderMap) -> Option<i64> {
    let cr = headers.get("content-range")?.to_str().ok()?;
    cr.rsplit('/').next()?.trim().parse::<i64>().ok()
}

/// Absolute offset a `Seek(offset, whence)` asks for.
fn seek_target(state: &ObjectState, offset: i64, whence: i64) -> Result<i64> {
    let new_off = match whence {
        0 => offset,
        1 => state.offset + offset,
        2 => state.total + offset,
        _ => return Err(anyhow!("invalid whence {whence}")),
    };
    if new_off < 0 {
        return Err(anyhow!("Seeking at negative offset not allowed for whence {whence}"));
    }
    Ok(new_off)
}

/// A move to another offset needs a seekable handle and must stay inside a known object size.
fn check_seek_range(state: &ObjectState, new_off: i64) -> Result<()> {
    if !state.seekable {
        return Err(anyhow!("object stream is not seekable"));
    }
    if state.total >= 0 && new_off > state.total {
        return Err(anyhow!("Seeking beyond the end of the object (offset {} > size {})", new_off, state.total));
    }
    Ok(())
}

/// Copies the stream into `b` until `b` is full or the stream ends; returns the number of bytes copied.
async fn fill_from_stream(mut stream: BodyStream, bytes: &mut [u8]) -> Result<usize> {
    let mut n = 0usize;
    while n < bytes.len() {
        match stream.next().await {
            Some(Ok(chunk)) => {
                let take = std::cmp::min(chunk.len(), bytes.len() - n);
                bytes[n..n + take].copy_from_slice(&chunk[..take]);
                n += take;
            }
            Some(Err(error)) => return Err(anyhow::Error::new(error)),
            None => break,
        }
    }
    Ok(n)
}

impl Object {
    /// Lazily fetching, seekable object (Client.GetObject).
    pub(super) fn lazy(client: Arc<ClientInner>, bucket: &str, key: &str, options: GetObjectOptions) -> Object {
        Object {
            state: Arc::new(Mutex::new(ObjectState {
                client: Some(client),
                bucket: bucket.to_string(),
                key: key.to_string(),
                opts: options,
                seekable: true,
                total: -1,
                ..Default::default()
            })),
        }
    }

    /// Object wrapping an already issued response (Core.GetObject): not seekable.
    pub(super) fn from_response(bucket: &str, key: &str, stream: BodyStream, info: ObjectInfo) -> Object {
        Object {
            state: Arc::new(Mutex::new(ObjectState {
                bucket: bucket.to_string(),
                key: key.to_string(),
                total: info.size,
                info: Some(info),
                body: BodyState::Streaming { stream, leftover: Bytes::new() },
                seekable: false,
                ..Default::default()
            })),
        }
    }

    /// Stat returns the ObjectInfo structure describing Object.
    pub async fn fetch_stat(&self) -> Result<ObjectInfo> {
        let (client, bucket, key, options) = {
            let st = self.state.lock();
            if st.closed {
                return Err(anyhow!("Object is already closed. Bad file descriptor."));
            }
            if let Some(info) = &st.info
                && (!st.seekable || st.total >= 0) {
                    return Ok(info.clone());
                }
            match &st.client {
                Some(client) => (client.clone(), st.bucket.clone(), st.key.clone(), st.opts.clone()),
                None => return Ok(st.info.clone().unwrap_or_default()),
            }
        };
        let info = client.stat_object(&bucket, &key, &options).await?;
        let mut st = self.state.lock();
        st.total = info.size;
        st.info = Some(info.clone());
        Ok(info)
    }

    /// Seek sets the offset for the next Read or Write to offset, interpreted according to whence
    /// (0 = start, 1 = current, 2 = end).
    pub async fn seek<W: Copy + Into<i64>>(&mut self, offset: i64, whence: W) -> Result<i64> {
        let whence: i64 = whence.into();
        let need_size = whence == 2;
        if need_size {
            let known = self.state.lock().total >= 0;
            if !known {
                self.fetch_stat().await?;
            }
        }
        let mut st = self.state.lock();
        if st.closed {
            return Err(anyhow!("Object is already closed. Bad file descriptor."));
        }
        let new_off = seek_target(&st, offset, whence)?;
        if new_off == st.offset {
            return Ok(new_off);
        }
        check_seek_range(&st, new_off)?;
        st.offset = new_off;
        st.body = BodyState::Idle;
        Ok(new_off)
    }

    /// Read reads up to len(b) bytes into b. Returns Ok(0) at the end of the object.
    pub async fn read_into(&mut self, bytes: &mut [u8]) -> Result<usize> {
        use tokio::io::AsyncReadExt;
        Ok(AsyncReadExt::read(self, bytes).await?)
    }

    /// ReadAt reads len(b) bytes from the object starting at byte offset off.
    /// It returns the number of bytes read; fewer than len(b) means the end of the object.
    pub async fn read_at_offset(&self, bytes: &mut [u8], off: i64) -> Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let (client, bucket, key, mut options) = self.remote_handle()?;
        if off < 0 {
            return Err(anyhow!("negative offset"));
        }
        options.headers.insert("Range".to_string(), format!("bytes={}-{}", off, off + bytes.len() as i64 - 1));
        let fetched = match client.get_object_raw(&bucket, &key, &options).await {
            Ok(f) => f,
            Err(error) if to_error_response(&error).code == "InvalidRange" => return Ok(0),
            Err(error) => return Err(error),
        };
        fill_from_stream(fetched.stream, bytes).await
    }

    /// Client, bucket, key and options of a seekable (lazily fetching) handle that is still open.
    fn remote_handle(&self) -> Result<(Arc<ClientInner>, String, String, GetObjectOptions)> {
        let st = self.state.lock();
        if st.closed {
            return Err(anyhow!("Object is already closed. Bad file descriptor."));
        }
        match &st.client {
            Some(client) => Ok((client.clone(), st.bucket.clone(), st.key.clone(), st.opts.clone())),
            None => Err(anyhow!("object stream is not seekable")),
        }
    }

    /// Close - The behavior of Close after the first call returns error for subsequent Close() calls.
    pub fn close(&self) -> Result<()> {
        let mut st = self.state.lock();
        if st.closed {
            return Err(anyhow!("Object is already closed. Bad file descriptor."));
        }
        st.closed = true;
        st.body = BodyState::Eof;
        Ok(())
    }
}

/// Sync `io.ReadCloser` view of an object handle (the handle shares its state across clones).
impl s3lite_rt::io::ReadCloser for Object {
    fn read_into(&self, buffer: &mut [u8]) -> Result<usize> {
        let mut copy = self.clone();
        Ok(std::io::Read::read(&mut copy, buffer)?)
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

type ReadStep = ControlFlow<Poll<std::io::Result<()>>>;

impl AsyncRead for Object {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let mut guard = self.state.lock();
        let st: &mut ObjectState = &mut *guard;
        if st.closed {
            return Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::Other, "Object is already closed. Bad file descriptor.")));
        }
        if buffer.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        loop {
            if let ControlFlow::Break(ready) = poll_step(st, cx, buffer) {
                return ready;
            }
        }
    }
}

/// One transition of the body state machine: `Continue` runs the next step, `Break` hands a result to the reader.
fn poll_step(state: &mut ObjectState, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> ReadStep {
    match state.body {
        BodyState::Idle => start_fetch(state),
        BodyState::Fetching(_) => poll_fetch(state, cx),
        BodyState::Streaming { .. } => poll_stream(state, cx, buffer),
        BodyState::Eof => ControlFlow::Break(Poll::Ready(Ok(()))),
    }
}

/// Idle: starts the (ranged) GET from the current offset, or ends the body when there is nothing left to read.
fn start_fetch(state: &mut ObjectState) -> ReadStep {
    if state.total >= 0 && state.offset >= state.total {
        state.body = BodyState::Eof;
        return ControlFlow::Continue(());
    }
    let Some(client) = state.client.clone() else {
        state.body = BodyState::Eof;
        return ControlFlow::Continue(());
    };
    let (bucket, key, mut options, offset) = (state.bucket.clone(), state.key.clone(), state.opts.clone(), state.offset);
    if offset > 0 {
        options.headers.insert("Range".to_string(), format!("bytes={offset}-"));
    }
    state.body = BodyState::Fetching(Box::pin(async move { client.get_object_raw(&bucket, &key, &options).await }));
    ControlFlow::Continue(())
}

/// Fetching: polls the GET; a response turns into the streaming state, a failure back into idle.
fn poll_fetch(state: &mut ObjectState, cx: &mut Context<'_>) -> ReadStep {
    let BodyState::Fetching(f) = &mut state.body else {
        return ControlFlow::Continue(());
    };
    match f.as_mut().poll(cx) {
        Poll::Pending => ControlFlow::Break(Poll::Pending),
        Poll::Ready(Err(error)) => {
            state.body = BodyState::Idle;
            ControlFlow::Break(Poll::Ready(Err(io_err(error))))
        }
        Poll::Ready(Ok(fetched)) => {
            if state.total < 0 || state.offset == 0 {
                state.total = fetched.total;
            }
            if state.info.is_none() {
                state.info = Some(fetched.info);
            }
            state.body = BodyState::Streaming { stream: fetched.stream, leftover: Bytes::new() };
            ControlFlow::Continue(())
        }
    }
}

/// Streaming: serves the leftover of the last chunk first, then polls the next chunk.
fn poll_stream(state: &mut ObjectState, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> ReadStep {
    let BodyState::Streaming { stream, leftover } = &mut state.body else {
        return ControlFlow::Continue(());
    };
    if !leftover.is_empty() {
        let n = std::cmp::min(buffer.remaining(), leftover.len());
        buffer.put_slice(&leftover[..n]);
        *leftover = leftover.slice(n..);
        state.offset += n as i64;
        return ControlFlow::Break(Poll::Ready(Ok(())));
    }
    match stream.as_mut().poll_next(cx) {
        Poll::Pending => ControlFlow::Break(Poll::Pending),
        Poll::Ready(Some(Ok(bytes))) => {
            *leftover = bytes;
            ControlFlow::Continue(())
        }
        Poll::Ready(Some(Err(error))) => {
            state.body = BodyState::Idle;
            ControlFlow::Break(Poll::Ready(Err(error)))
        }
        Poll::Ready(None) => {
            state.body = BodyState::Eof;
            ControlFlow::Continue(())
        }
    }
}

impl ClientInner {
    /// Issues the GET of an object and returns the body stream and the described object info.
    pub(super) async fn get_object_raw(&self, bucket: &str, object: &str, options: &GetObjectOptions) -> Result<Fetched> {
        check_bucket(bucket)?;
        check_object(object)?;
        let metadata = get_meta(bucket, object, options);
        let response = self.execute("GET", metadata).await?;
        let status = response.status().as_u16();
        if status != 200 && status != 206 {
            let headers = response.headers().clone();
            let body = response.bytes().await.unwrap_or_default();
            return Err(anyhow::Error::new(resp_to_error(status, &headers, &body, bucket, object)));
        }
        let info = to_object_info(bucket, object, response.headers())?;
        let total = total_from_content_range(response.headers()).unwrap_or(info.size);
        Ok(Fetched { stream: body_stream(response), info, total })
    }

    /// HEAD of an object.
    pub(super) async fn stat_object(&self, bucket: &str, object: &str, options: &GetObjectOptions) -> Result<ObjectInfo> {
        check_bucket(bucket)?;
        check_object(object)?;
        let metadata = get_meta(bucket, object, options);
        let response = self.execute("HEAD", metadata).await?;
        to_object_info(bucket, object, response.headers())
    }
}

pub(super) fn get_meta(bucket: &str, object: &str, options: &GetObjectOptions) -> ReqMeta {
    let mut metadata = ReqMeta::new(bucket, object);
    if options.version_id != "" {
        metadata = metadata.query("versionId", &options.version_id);
    }
    if options.part_number > 0 {
        metadata = metadata.query("partNumber", &options.part_number.to_string());
    }
    let mut keys: Vec<&String> = options.req_params.keys().collect();
    keys.sort();
    for k in keys {
        for value in options.req_params[k].iter() {
            metadata = metadata.query(k, value);
        }
    }
    metadata.header_map(&get_object_header(options))
}

/// GetObjectOptions.Header with the s3.lite internal (replication) headers.
pub(super) fn get_object_header(options: &GetObjectOptions) -> HashMap<String, Vec<String>> {
    let mut headers = options.header();
    if options.checksum {
        headers.insert("X-Amz-Checksum-Mode".to_string(), vec!["ENABLED".to_string()]);
    }
    if options.internal.replication_delete_marker {
        headers.insert("X-Minio-Source-DeleteMarker".to_string(), vec!["true".to_string()]);
    }
    if options.internal.is_replication_ready_for_delete_marker {
        headers.insert("X-Minio-Check-Replication-Ready".to_string(), vec!["true".to_string()]);
    }
    if options.internal.replication_proxy_request != "" {
        headers.insert("X-Minio-Source-Proxy-Request".to_string(), vec![options.internal.replication_proxy_request.clone()]);
    }
    headers
}
