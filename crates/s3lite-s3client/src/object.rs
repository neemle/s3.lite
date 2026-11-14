//! `*s3c.Object`: a lazily fetched, seekable handle to a remote object (api-get-object.go).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::base::*;
use futures::{Stream, StreamExt};
use parking_lot::Mutex;
use std::future::Future;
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

pub(super) fn bodyStream(resp: reqwest::Response) -> BodyStream {
    Box::pin(resp.bytes_stream().map(|r| r.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))))
}

fn ioErr(e: anyhow::Error) -> std::io::Error {
    // Keep the typed error reachable through the source chain (ErrorResponse, reqwest, ...).
    std::io::Error::new(std::io::ErrorKind::Other, e)
}

/// Parses the object size from `Content-Range: bytes a-b/total`.
fn totalFromContentRange(h: &reqwest::header::HeaderMap) -> Option<i64> {
    let cr = h.get("content-range")?.to_str().ok()?;
    cr.rsplit('/').next()?.trim().parse::<i64>().ok()
}

impl Object {
    /// Lazily fetching, seekable object (Client.GetObject).
    pub(super) fn lazy(client: Arc<ClientInner>, bucket: &str, key: &str, opts: GetObjectOptions) -> Object {
        Object {
            state: Arc::new(Mutex::new(ObjectState {
                client: Some(client),
                bucket: bucket.to_string(),
                key: key.to_string(),
                opts,
                seekable: true,
                total: -1,
                ..Default::default()
            })),
        }
    }

    /// Object wrapping an already issued response (Core.GetObject): not seekable.
    pub(super) fn fromResponse(bucket: &str, key: &str, stream: BodyStream, info: ObjectInfo) -> Object {
        Object {
            state: Arc::new(Mutex::new(ObjectState {
                bucket: bucket.to_string(),
                key: key.to_string(),
                total: info.Size,
                info: Some(info),
                body: BodyState::Streaming { stream, leftover: Bytes::new() },
                seekable: false,
                ..Default::default()
            })),
        }
    }

    /// Stat returns the ObjectInfo structure describing Object.
    pub async fn Stat(&self) -> Result<ObjectInfo> {
        let (client, bucket, key, opts) = {
            let st = self.state.lock();
            if st.closed {
                return Err(anyhow!("Object is already closed. Bad file descriptor."));
            }
            if let Some(info) = &st.info {
                if !st.seekable || st.total >= 0 {
                    return Ok(info.clone());
                }
            }
            match &st.client {
                Some(c) => (c.clone(), st.bucket.clone(), st.key.clone(), st.opts.clone()),
                None => return Ok(st.info.clone().unwrap_or_default()),
            }
        };
        let info = client.statObject(&bucket, &key, &opts).await?;
        let mut st = self.state.lock();
        st.total = info.Size;
        st.info = Some(info.clone());
        Ok(info)
    }

    /// Seek sets the offset for the next Read or Write to offset, interpreted according to whence
    /// (0 = start, 1 = current, 2 = end).
    pub async fn Seek<W: Copy + Into<i64>>(&mut self, offset: i64, whence: W) -> Result<i64> {
        let whence: i64 = whence.into();
        let needSize = whence == 2;
        if needSize {
            let known = self.state.lock().total >= 0;
            if !known {
                self.Stat().await?;
            }
        }
        let mut st = self.state.lock();
        if st.closed {
            return Err(anyhow!("Object is already closed. Bad file descriptor."));
        }
        let newOff = match whence {
            0 => offset,
            1 => st.offset + offset,
            2 => st.total + offset,
            _ => return Err(anyhow!("invalid whence {}", whence)),
        };
        if newOff < 0 {
            return Err(anyhow!("Seeking at negative offset not allowed for whence {}", whence));
        }
        if newOff == st.offset {
            return Ok(newOff);
        }
        if !st.seekable {
            return Err(anyhow!("object stream is not seekable"));
        }
        if st.total >= 0 && newOff > st.total {
            return Err(anyhow!("Seeking beyond the end of the object (offset {} > size {})", newOff, st.total));
        }
        st.offset = newOff;
        st.body = BodyState::Idle;
        Ok(newOff)
    }

    /// Read reads up to len(b) bytes into b. Returns Ok(0) at the end of the object.
    pub async fn Read(&mut self, b: &mut [u8]) -> Result<usize> {
        use tokio::io::AsyncReadExt;
        Ok(AsyncReadExt::read(self, b).await?)
    }

    /// ReadAt reads len(b) bytes from the object starting at byte offset off.
    /// It returns the number of bytes read; fewer than len(b) means the end of the object.
    pub async fn ReadAt(&self, b: &mut [u8], off: i64) -> Result<usize> {
        if b.is_empty() {
            return Ok(0);
        }
        let (client, bucket, key, mut opts) = {
            let st = self.state.lock();
            if st.closed {
                return Err(anyhow!("Object is already closed. Bad file descriptor."));
            }
            match &st.client {
                Some(c) => (c.clone(), st.bucket.clone(), st.key.clone(), st.opts.clone()),
                None => return Err(anyhow!("object stream is not seekable")),
            }
        };
        if off < 0 {
            return Err(anyhow!("negative offset"));
        }
        opts.headers.insert("Range".to_string(), format!("bytes={}-{}", off, off + b.len() as i64 - 1));
        let fetched = match client.getObjectRaw(&bucket, &key, &opts).await {
            Ok(f) => f,
            Err(e) => {
                if ToErrorResponse(&e).Code == "InvalidRange" {
                    return Ok(0);
                }
                return Err(e);
            }
        };
        let mut stream = fetched.stream;
        let mut n = 0usize;
        while n < b.len() {
            match stream.next().await {
                Some(Ok(chunk)) => {
                    let take = std::cmp::min(chunk.len(), b.len() - n);
                    b[n..n + take].copy_from_slice(&chunk[..take]);
                    n += take;
                }
                Some(Err(e)) => return Err(anyhow::Error::new(e)),
                None => break,
            }
        }
        Ok(n)
    }

    /// Close - The behavior of Close after the first call returns error for subsequent Close() calls.
    pub fn Close(&self) -> Result<()> {
        let mut st = self.state.lock();
        if st.closed {
            return Err(anyhow!("Object is already closed. Bad file descriptor."));
        }
        st.closed = true;
        st.body = BodyState::Eof;
        Ok(())
    }
}

/// Go: `*Object` is an `io.Reader`.
#[async_trait::async_trait]
impl crate::vendor::io::Reader for Object {
    async fn Read(&mut self, p: &mut [u8]) -> Result<usize> {
        Object::Read(self, p).await
    }
}

/// Sync `io.ReadCloser` view of an object handle (the handle shares its state across clones).
impl crate::vendor::io::ReadCloser for Object {
    fn Read(&self, p: &mut [u8]) -> Result<usize> {
        let mut o = self.clone();
        Ok(std::io::Read::read(&mut o, p)?)
    }
    fn Close(&self) -> Result<()> {
        Object::Close(self)
    }
}

impl std::io::Read for Object {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let handle = tokio::runtime::Handle::try_current().map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "s3client Object.Read needs a tokio runtime"))?;
        let run = || handle.block_on(async { tokio::io::AsyncReadExt::read(self, buf).await });
        match handle.runtime_flavor() {
            tokio::runtime::RuntimeFlavor::MultiThread => tokio::task::block_in_place(run),
            _ => Err(std::io::Error::new(std::io::ErrorKind::Other, "s3client Object.Read: blocking read needs a multi-thread runtime")),
        }
    }
}

impl AsyncRead for Object {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let mut guard = self.state.lock();
        let st: &mut ObjectState = &mut *guard;
        if st.closed {
            return Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::Other, "Object is already closed. Bad file descriptor.")));
        }
        if buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        loop {
            match &mut st.body {
                BodyState::Idle => {
                    if st.total >= 0 && st.offset >= st.total {
                        st.body = BodyState::Eof;
                        continue;
                    }
                    let client = match &st.client {
                        Some(c) => c.clone(),
                        None => {
                            st.body = BodyState::Eof;
                            continue;
                        }
                    };
                    let (bucket, key, mut opts, offset) = (st.bucket.clone(), st.key.clone(), st.opts.clone(), st.offset);
                    if offset > 0 {
                        opts.headers.insert("Range".to_string(), format!("bytes={}-", offset));
                    }
                    st.body = BodyState::Fetching(Box::pin(async move { client.getObjectRaw(&bucket, &key, &opts).await }));
                }
                BodyState::Fetching(f) => match f.as_mut().poll(cx) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(Err(e)) => {
                        st.body = BodyState::Idle;
                        return Poll::Ready(Err(ioErr(e)));
                    }
                    Poll::Ready(Ok(fetched)) => {
                        if st.total < 0 || st.offset == 0 {
                            st.total = fetched.total;
                        }
                        if st.info.is_none() {
                            st.info = Some(fetched.info);
                        }
                        st.body = BodyState::Streaming { stream: fetched.stream, leftover: Bytes::new() };
                    }
                },
                BodyState::Streaming { stream, leftover } => {
                    if !leftover.is_empty() {
                        let n = std::cmp::min(buf.remaining(), leftover.len());
                        buf.put_slice(&leftover[..n]);
                        *leftover = leftover.slice(n..);
                        st.offset += n as i64;
                        return Poll::Ready(Ok(()));
                    }
                    match stream.as_mut().poll_next(cx) {
                        Poll::Pending => return Poll::Pending,
                        Poll::Ready(Some(Ok(b))) => *leftover = b,
                        Poll::Ready(Some(Err(e))) => {
                            st.body = BodyState::Idle;
                            return Poll::Ready(Err(e));
                        }
                        Poll::Ready(None) => st.body = BodyState::Eof,
                    }
                }
                BodyState::Eof => return Poll::Ready(Ok(())),
            }
        }
    }
}

impl ClientInner {
    /// Issues the GET of an object and returns the body stream and the described object info.
    pub(super) async fn getObjectRaw(&self, bucket: &str, object: &str, opts: &GetObjectOptions) -> Result<Fetched> {
        checkBucket(bucket)?;
        checkObject(object)?;
        let meta = getMeta(bucket, object, opts);
        let resp = self.execute("GET", meta).await?;
        let status = resp.status().as_u16();
        if status != 200 && status != 206 {
            let h = resp.headers().clone();
            let body = resp.bytes().await.unwrap_or_default();
            return Err(anyhow::Error::new(self.respToError(status, &h, &body, bucket, object)));
        }
        let info = toObjectInfo(bucket, object, resp.headers())?;
        let total = totalFromContentRange(resp.headers()).unwrap_or(info.Size);
        Ok(Fetched { stream: bodyStream(resp), info, total })
    }

    /// HEAD of an object.
    pub(super) async fn statObject(&self, bucket: &str, object: &str, opts: &GetObjectOptions) -> Result<ObjectInfo> {
        checkBucket(bucket)?;
        checkObject(object)?;
        let meta = getMeta(bucket, object, opts);
        let resp = self.execute("HEAD", meta).await?;
        toObjectInfo(bucket, object, resp.headers())
    }
}

pub(super) fn getMeta(bucket: &str, object: &str, opts: &GetObjectOptions) -> ReqMeta {
    let mut meta = ReqMeta::new(bucket, object);
    if opts.VersionID != "" {
        meta = meta.q("versionId", &opts.VersionID);
    }
    if opts.PartNumber > 0 {
        meta = meta.q("partNumber", &opts.PartNumber.to_string());
    }
    let mut keys: Vec<&String> = opts.reqParams.keys().collect();
    keys.sort();
    for k in keys {
        for v in opts.reqParams[k].iter() {
            meta = meta.q(k, v);
        }
    }
    meta.headerMap(&getObjectHeader(opts))
}

/// GetObjectOptions.Header with the s3.lite internal (replication) headers.
pub(super) fn getObjectHeader(o: &GetObjectOptions) -> HashMap<String, Vec<String>> {
    let mut headers = o.Header();
    if o.Checksum {
        headers.insert("X-Amz-Checksum-Mode".to_string(), vec!["ENABLED".to_string()]);
    }
    if o.Internal.ReplicationDeleteMarker {
        headers.insert("X-Minio-Source-DeleteMarker".to_string(), vec!["true".to_string()]);
    }
    if o.Internal.IsReplicationReadyForDeleteMarker {
        headers.insert("X-Minio-Check-Replication-Ready".to_string(), vec!["true".to_string()]);
    }
    if o.Internal.ReplicationProxyRequest != "" {
        headers.insert("X-Minio-Source-Proxy-Request".to_string(), vec![o.Internal.ReplicationProxyRequest.clone()]);
    }
    headers
}
