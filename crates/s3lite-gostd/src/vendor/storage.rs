//! vendor shim `storage` (owner: G4) -- stand-in for cloud.google.com/go/storage (GCS client).
//!
//! Real client over the GCS JSON API: OAuth2 service-account (JWT bearer) / authorized-user
//! (refresh token) authentication, object reads (`alt=media`, ranges), deletes, attributes,
//! listing, and writes (multipart upload for small objects, resumable upload in 8MiB chunks for
//! larger ones). `option::WithEndpoint` / `WithoutAuthentication` allow emulators.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::collections::HashMap;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::vendor::{googleapi, iterator, option::ClientOption};

/// ScopeReadWrite grants permissions to manage your data in Google Cloud Storage.
pub const ScopeFullControl: &str = "https://www.googleapis.com/auth/devstorage.full_control";
pub const ScopeReadOnly: &str = "https://www.googleapis.com/auth/devstorage.read_only";
pub const ScopeReadWrite: &str = "https://www.googleapis.com/auth/devstorage.read_write";

/// Sentinel messages of ErrBucketNotExist / ErrObjectNotExist (callers match on the text).
pub const ErrBucketNotExist: &str = "storage: bucket doesn't exist";
pub const ErrObjectNotExist: &str = "storage: object doesn't exist";

const defaultEndpoint: &str = "https://storage.googleapis.com";
/// Resumable upload chunk size (must be a multiple of 256KiB).
const uploadChunkSize: usize = 8 * 1024 * 1024;

// ---------------------------------------------------------------------------------------------
// authentication

enum Auth {
    None,
    ServiceAccount { email: String, key: rsa::RsaPrivateKey, tokenURI: String },
    AuthorizedUser { clientID: String, clientSecret: String, refreshToken: String, tokenURI: String },
}

struct GcsInner {
    http: reqwest::Client,
    endpoint: String,
    scopes: Vec<String>,
    userAgent: String,
    auth: Auth,
    token: tokio::sync::Mutex<Option<(String, std::time::Instant)>>,
}

impl std::fmt::Debug for GcsInner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GcsInner{..}")
    }
}

fn parseCredentials(raw: &[u8]) -> Result<Auth> {
    use rsa::pkcs8::DecodePrivateKey;
    let v: serde_json::Value = serde_json::from_slice(raw).map_err(|e| anyhow!("storage: invalid credentials JSON: {}", e))?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let tokenURI = if s("token_uri") != "" { s("token_uri") } else { "https://oauth2.googleapis.com/token".to_string() };
    match s("type").as_str() {
        "service_account" | "" => {
            let key = rsa::RsaPrivateKey::from_pkcs8_pem(&s("private_key")).map_err(|e| anyhow!("storage: invalid service account private key: {}", e))?;
            Ok(Auth::ServiceAccount { email: s("client_email"), key, tokenURI })
        }
        "authorized_user" => Ok(Auth::AuthorizedUser { clientID: s("client_id"), clientSecret: s("client_secret"), refreshToken: s("refresh_token"), tokenURI }),
        other => Err(anyhow!("storage: unsupported credentials type {:?}", other)),
    }
}

impl GcsInner {
    async fn accessToken(&self) -> Result<Option<String>> {
        if let Auth::None = self.auth {
            return Ok(None);
        }
        let mut guard = self.token.lock().await;
        if let Some((t, exp)) = &*guard {
            if exp.saturating_duration_since(std::time::Instant::now()) > Duration::from_secs(60) {
                return Ok(Some(t.clone()));
            }
        }
        let (tok, ttl) = match &self.auth {
            Auth::None => unreachable!(),
            Auth::ServiceAccount { email, key, tokenURI } => {
                use base64::Engine as _;
                use rsa::signature::{SignatureEncoding, Signer};
                let now = crate::domain::kernel::gotime::Now().timestamp();
                let enc = |v: &serde_json::Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
                let header = enc(&serde_json::json!({ "alg": "RS256", "typ": "JWT" }));
                let claims = enc(&serde_json::json!({ "iss": email, "scope": self.scopes.join(" "), "aud": tokenURI, "iat": now, "exp": now + 3600 }));
                let signingInput = format!("{}.{}", header, claims);
                let sk = rsa::pkcs1v15::SigningKey::<sha2::Sha256>::new(key.clone());
                let sig = sk.sign(signingInput.as_bytes());
                let jwt = format!("{}.{}", signingInput, base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sig.to_bytes()));
                let resp = self.http.post(tokenURI).form(&[("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"), ("assertion", jwt.as_str())]).send().await?;
                parseToken(resp).await?
            }
            Auth::AuthorizedUser { clientID, clientSecret, refreshToken, tokenURI } => {
                let resp = self.http.post(tokenURI).form(&[("grant_type", "refresh_token"), ("client_id", clientID.as_str()), ("client_secret", clientSecret.as_str()), ("refresh_token", refreshToken.as_str())]).send().await?;
                parseToken(resp).await?
            }
        };
        *guard = Some((tok.clone(), std::time::Instant::now() + Duration::from_secs(ttl)));
        Ok(Some(tok))
    }

    async fn request(&self, method: reqwest::Method, url: &str) -> Result<reqwest::RequestBuilder> {
        let mut rb = self.http.request(method, url).header("User-Agent", self.userAgent.as_str());
        if let Some(t) = self.accessToken().await? {
            rb = rb.bearer_auth(t);
        }
        Ok(rb)
    }
}

async fn parseToken(resp: reqwest::Response) -> Result<(String, u64)> {
    let status = resp.status();
    let body = resp.bytes().await?;
    if !status.is_success() {
        return Err(anyhow!("storage: token request failed: {} {}", status, String::from_utf8_lossy(&body)));
    }
    let v: serde_json::Value = serde_json::from_slice(&body)?;
    let tok = v.get("access_token").and_then(|x| x.as_str()).ok_or_else(|| anyhow!("storage: token response without access_token"))?.to_string();
    let ttl = v.get("expires_in").and_then(|x| x.as_u64()).unwrap_or(3600);
    Ok((tok, ttl))
}

/// Converts an error response of the JSON API into a `googleapi::Error`.
fn apiError(status: u16, body: &[u8], notFound: &str) -> anyhow::Error {
    if status == 404 && notFound != "" {
        return anyhow!("{}", notFound);
    }
    let mut e = googleapi::Error { Code: status as i32, Body: String::from_utf8_lossy(body).to_string(), ..Default::default() };
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) {
        if let Some(err) = v.get("error") {
            e.Message = err.get("message").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if let Some(items) = err.get("errors").and_then(|x| x.as_array()) {
                for it in items {
                    e.Errors.push(googleapi::ErrorItem {
                        Reason: it.get("reason").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        Message: it.get("message").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    });
                }
            }
        }
    }
    anyhow::Error::new(e)
}

fn enc(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

// ---------------------------------------------------------------------------------------------
// Client

/// Client is a client for interacting with Google Cloud Storage.
#[derive(Debug, Clone, Default)]
pub struct Client {
    pub opts: Vec<String>,
    inner: Option<Arc<GcsInner>>,
}

/// NewClient creates a new Google Cloud Storage client.
pub async fn NewClient(opts: Vec<ClientOption>) -> Result<Client> {
    let mut auth = Auth::None;
    let mut scopes = vec![ScopeFullControl.to_string()];
    let mut userAgent = "gcloud-golang-storage".to_string();
    let mut endpoint = defaultEndpoint.to_string();
    let mut noAuth = false;
    let mut haveCreds = false;
    for o in opts.iter() {
        match o {
            ClientOption::CredentialsJSON(b) => {
                auth = parseCredentials(b)?;
                haveCreds = true;
            }
            ClientOption::CredentialsFile(f) => {
                auth = parseCredentials(&std::fs::read(f).map_err(|e| anyhow!("storage: reading credentials file: {}", e))?)?;
                haveCreds = true;
            }
            ClientOption::Scopes(s) => scopes = s.clone(),
            ClientOption::UserAgent(u) => userAgent = u.clone(),
            ClientOption::Endpoint(e) => endpoint = e.trim_end_matches('/').to_string(),
            ClientOption::WithoutAuthentication => noAuth = true,
            _ => {}
        }
    }
    if noAuth {
        auth = Auth::None;
    } else if !haveCreds && std::env::var("STORAGE_EMULATOR_HOST").is_err() {
        if let Ok(f) = std::env::var("GOOGLE_APPLICATION_CREDENTIALS") {
            auth = parseCredentials(&std::fs::read(&f).map_err(|e| anyhow!("storage: reading {}: {}", f, e))?)?;
        }
    }
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build()?;
    Ok(Client {
        opts: Vec::new(),
        inner: Some(Arc::new(GcsInner { http, endpoint, scopes, userAgent, auth, token: tokio::sync::Mutex::new(None) })),
    })
}

impl Client {
    fn inner(&self) -> Result<&Arc<GcsInner>> {
        self.inner.as_ref().ok_or_else(|| anyhow!("storage: client is not initialized"))
    }

    /// Bucket returns a BucketHandle, which provides operations on the named bucket.
    pub fn Bucket(&self, name: &str) -> BucketHandle {
        BucketHandle { name: name.to_string(), client: self.clone() }
    }

    pub async fn Close(&self) -> Result<()> {
        Ok(())
    }
}

/// BucketHandle provides operations on a Google Cloud Storage bucket.
#[derive(Debug, Clone, Default)]
pub struct BucketHandle {
    pub name: String,
    pub client: Client,
}

impl BucketHandle {
    /// Object returns an ObjectHandle, which provides operations on the named object.
    pub fn Object(&self, name: &str) -> ObjectHandle {
        ObjectHandle { bucket: self.name.clone(), object: name.to_string(), readCompressed: false, client: self.client.clone() }
    }

    /// Objects returns an iterator over the objects in the bucket that match the Query q.
    pub fn Objects(&self, q: Query) -> ObjectIterator {
        ObjectIterator { bucket: self.name.clone(), query: q, client: self.client.clone(), pageToken: String::new(), done: false, pageInfo: Default::default(), queue: Default::default(), started: false }
    }
}

/// ObjectHandle provides operations on an object in a Google Cloud Storage bucket.
#[derive(Debug, Clone, Default)]
pub struct ObjectHandle {
    pub bucket: String,
    pub object: String,
    pub readCompressed: bool,
    pub client: Client,
}

impl ObjectHandle {
    /// ReadCompressed when true causes the read to happen without decompressing.
    pub fn ReadCompressed(mut self, compressed: bool) -> ObjectHandle {
        self.readCompressed = compressed;
        self
    }

    /// NewWriter returns a storage Writer that writes to the GCS object associated with this ObjectHandle.
    pub fn NewWriter(&self) -> Writer {
        Writer { ObjectAttrs: ObjectAttrs::default(), StorageClass: String::new(), Metadata: HashMap::new(), obj: self.clone(), state: None }
    }

    fn objectURL(&self, inner: &GcsInner) -> String {
        format!("{}/storage/v1/b/{}/o/{}", inner.endpoint, enc(&self.bucket), enc(&self.object))
    }

    /// NewRangeReader reads part of an object, reading at most length bytes starting
    /// from the given offset. If length is negative, the object is read until the end.
    pub async fn NewRangeReader(&self, offset: i64, length: i64) -> Result<Reader> {
        use futures::TryStreamExt;
        let inner = self.client.inner()?;
        let url = format!("{}?alt=media", self.objectURL(inner));
        let mut rb = inner.request(reqwest::Method::GET, &url).await?;
        if self.readCompressed {
            rb = rb.header("Accept-Encoding", "gzip");
        }
        if offset > 0 || length >= 0 {
            let range = if length < 0 { format!("bytes={}-", offset) } else { format!("bytes={}-{}", offset, offset + length - 1) };
            rb = rb.header("Range", range);
        }
        let resp = rb.send().await?;
        let status = resp.status().as_u16();
        if status != 200 && status != 206 {
            let body = resp.bytes().await.unwrap_or_default();
            return Err(apiError(status, &body, ErrObjectNotExist));
        }
        let size = resp.content_length().map(|n| n as i64).unwrap_or(-1);
        let stream = resp.bytes_stream().map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e));
        Ok(Reader { obj: self.clone(), size, body: Some(Box::pin(tokio_util::io::StreamReader::new(stream))) })
    }

    /// NewReader creates a new Reader to read the contents of the object.
    pub async fn NewReader(&self) -> Result<Reader> {
        self.NewRangeReader(0, -1).await
    }

    /// Delete deletes the single specified object.
    pub async fn Delete(&self) -> Result<()> {
        let inner = self.client.inner()?;
        let resp = inner.request(reqwest::Method::DELETE, &self.objectURL(inner)).await?.send().await?;
        let status = resp.status().as_u16();
        if status >= 300 {
            let body = resp.bytes().await.unwrap_or_default();
            return Err(apiError(status, &body, ErrObjectNotExist));
        }
        Ok(())
    }

    /// Attrs returns meta information about the object.
    pub async fn Attrs(&self) -> Result<ObjectAttrs> {
        let inner = self.client.inner()?;
        let resp = inner.request(reqwest::Method::GET, &self.objectURL(inner)).await?.send().await?;
        let status = resp.status().as_u16();
        let body = resp.bytes().await?;
        if status >= 300 {
            return Err(apiError(status, &body, ErrObjectNotExist));
        }
        let v: serde_json::Value = serde_json::from_slice(&body)?;
        Ok(attrsFromJSON(&v))
    }
}

fn attrsFromJSON(v: &serde_json::Value) -> ObjectAttrs {
    use base64::Engine as _;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let time = |k: &str| v.get(k).and_then(|x| x.as_str()).and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|t| crate::domain::kernel::gotime::Time(t.with_timezone(&chrono::Utc)));
    let mut meta = HashMap::new();
    if let Some(m) = v.get("metadata").and_then(|x| x.as_object()) {
        for (k, val) in m {
            meta.insert(k.clone(), val.as_str().unwrap_or("").to_string());
        }
    }
    ObjectAttrs {
        Bucket: s("bucket"),
        Name: s("name"),
        ContentType: s("contentType"),
        ContentEncoding: s("contentEncoding"),
        Size: s("size").parse().unwrap_or(0),
        MD5: base64::engine::general_purpose::STANDARD.decode(s("md5Hash")).unwrap_or_default(),
        CRC32C: base64::engine::general_purpose::STANDARD.decode(s("crc32c")).ok().filter(|b| b.len() == 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0),
        Metadata: meta,
        Generation: s("generation").parse().unwrap_or(0),
        StorageClass: s("storageClass"),
        Created: time("timeCreated"),
        Updated: time("updated"),
        Etag: s("etag"),
        Prefix: String::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// Writer

struct WriterState {
    tx: tokio_util::sync::PollSender<Bytes>,
    handle: tokio::task::JoinHandle<Result<()>>,
}

/// Writer writes a Cloud Storage object.
pub struct Writer {
    /// ObjectAttrs are optional attributes to set on the object.
    pub ObjectAttrs: ObjectAttrs,
    /// StorageClass (promoted from ObjectAttrs in Go)
    pub StorageClass: String,
    /// Metadata (promoted from ObjectAttrs in Go)
    pub Metadata: HashMap<String, String>,
    obj: ObjectHandle,
    state: Option<WriterState>,
}

impl Writer {
    fn start(&mut self) -> std::io::Result<()> {
        if self.state.is_some() {
            return Ok(());
        }
        let inner = self.obj.client.inner().map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?.clone();
        let mut meta = serde_json::json!({ "name": self.obj.object });
        let ct = if self.ObjectAttrs.ContentType != "" { self.ObjectAttrs.ContentType.clone() } else { "application/octet-stream".to_string() };
        meta["contentType"] = serde_json::json!(ct);
        if self.ObjectAttrs.ContentEncoding != "" {
            meta["contentEncoding"] = serde_json::json!(self.ObjectAttrs.ContentEncoding);
        }
        let sc = if self.StorageClass != "" { self.StorageClass.clone() } else { self.ObjectAttrs.StorageClass.clone() };
        if sc != "" {
            meta["storageClass"] = serde_json::json!(sc);
        }
        let mut md = self.Metadata.clone();
        for (k, v) in self.ObjectAttrs.Metadata.iter() {
            md.entry(k.clone()).or_insert(v.clone());
        }
        if !md.is_empty() {
            meta["metadata"] = serde_json::json!(md);
        }
        let bucket = self.obj.bucket.clone();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<Bytes>(4);
        let handle = tokio::spawn(async move { upload(inner, bucket, meta, ct, &mut rx).await });
        self.state = Some(WriterState { tx: tokio_util::sync::PollSender::new(tx), handle });
        Ok(())
    }

    /// Close completes the write operation and flushes any buffered data.
    pub async fn Close(&mut self) -> Result<()> {
        self.start().map_err(|e| anyhow!("{}", e))?;
        let st = self.state.take().ok_or_else(|| anyhow!("storage: writer already closed"))?;
        drop(st.tx);
        st.handle.await.map_err(|e| anyhow!("storage: upload task: {}", e))?
    }
}

/// Upload task: drains `rx`, uploading with a multipart request when everything fits in one chunk,
/// else with a resumable session.
async fn upload(inner: Arc<GcsInner>, bucket: String, meta: serde_json::Value, contentType: String, rx: &mut tokio::sync::mpsc::Receiver<Bytes>) -> Result<()> {
    let mut buf: Vec<u8> = Vec::new();
    let mut session: Option<String> = None;
    let mut sent: usize = 0;
    let mut closed = false;
    loop {
        // fill one chunk
        while buf.len() < uploadChunkSize && !closed {
            match rx.recv().await {
                Some(b) => buf.extend_from_slice(&b),
                None => closed = true,
            }
        }
        if !closed || session.is_some() {
            // need a session
            if session.is_none() {
                let url = format!("{}/upload/storage/v1/b/{}/o?uploadType=resumable", inner.endpoint, enc(&bucket));
                let resp = inner.request(reqwest::Method::POST, &url).await?.header("X-Upload-Content-Type", contentType.as_str()).json(&meta).send().await?;
                let status = resp.status().as_u16();
                if status >= 300 {
                    let body = resp.bytes().await.unwrap_or_default();
                    return Err(apiError(status, &body, ErrBucketNotExist));
                }
                let loc = resp.headers().get("location").and_then(|v| v.to_str().ok()).ok_or_else(|| anyhow!("storage: resumable upload without session URI"))?.to_string();
                session = Some(loc);
            }
            let sess = session.clone().unwrap();
            let take = if closed { buf.len() } else { uploadChunkSize };
            let chunk: Vec<u8> = buf.drain(..take).collect();
            let total = if closed { format!("{}", sent + chunk.len()) } else { "*".to_string() };
            let range = if chunk.is_empty() { format!("bytes */{}", total) } else { format!("bytes {}-{}/{}", sent, sent + chunk.len() - 1, total) };
            let resp = inner.http.put(&sess).header("Content-Range", range).header("User-Agent", inner.userAgent.as_str()).body(chunk.clone()).send().await?;
            let status = resp.status().as_u16();
            sent += chunk.len();
            if closed {
                if status == 200 || status == 201 {
                    return Ok(());
                }
                let body = resp.bytes().await.unwrap_or_default();
                return Err(apiError(status, &body, ErrBucketNotExist));
            }
            if status != 308 {
                let body = resp.bytes().await.unwrap_or_default();
                return Err(apiError(status, &body, ErrBucketNotExist));
            }
            continue;
        }
        // everything fits one request: multipart upload
        let boundary = format!("s3.lite{}", uuid::Uuid::new_v4().simple());
        let mut body: Vec<u8> = Vec::new();
        body.extend_from_slice(format!("--{}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{}\r\n--{}\r\nContent-Type: {}\r\n\r\n", boundary, meta, boundary, contentType).as_bytes());
        body.extend_from_slice(&buf);
        body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());
        let url = format!("{}/upload/storage/v1/b/{}/o?uploadType=multipart", inner.endpoint, enc(&bucket));
        let resp = inner.request(reqwest::Method::POST, &url).await?.header("Content-Type", format!("multipart/related; boundary={}", boundary)).body(body).send().await?;
        let status = resp.status().as_u16();
        if status >= 300 {
            let b = resp.bytes().await.unwrap_or_default();
            return Err(apiError(status, &b, ErrBucketNotExist));
        }
        return Ok(());
    }
}

impl AsyncWrite for Writer {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        if let Err(e) = self.start() {
            return Poll::Ready(Err(e));
        }
        let st = self.state.as_mut().expect("writer state");
        match st.tx.poll_reserve(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(_)) => Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "storage: upload failed"))),
            Poll::Ready(Ok(())) => match st.tx.send_item(Bytes::copy_from_slice(buf)) {
                Ok(()) => Poll::Ready(Ok(buf.len())),
                Err(_) => Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "storage: upload failed"))),
            },
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// Reader reads a Cloud Storage object.
pub struct Reader {
    obj: ObjectHandle,
    size: i64,
    body: Option<Pin<Box<dyn AsyncRead + Send>>>,
}

impl Reader {
    /// Size returns the size of the object in bytes (of the requested range for range reads).
    pub fn Size(&self) -> i64 {
        self.size
    }
    pub async fn Close(&mut self) -> Result<()> {
        self.body = None;
        Ok(())
    }
}

impl AsyncRead for Reader {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        match self.body.as_mut() {
            Some(b) => b.as_mut().poll_read(cx, buf),
            None => Poll::Ready(Ok(())),
        }
    }
}

/// Query represents a query to filter objects from a bucket.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// Delimiter returns results in a directory-like fashion.
    pub Delimiter: String,
    /// Prefix is the prefix filter to query objects whose names begin with this prefix.
    pub Prefix: String,
    /// Versions indicates whether multiple versions of the same object will be included in the results.
    pub Versions: bool,
    pub StartOffset: String,
    pub EndOffset: String,
}

/// ObjectAttrs represents the metadata for a Google Cloud Storage (GCS) object.
#[derive(Debug, Clone, Default)]
pub struct ObjectAttrs {
    /// Bucket is the name of the bucket containing this GCS object.
    pub Bucket: String,
    /// Name is the name of the object within the bucket.
    pub Name: String,
    pub ContentType: String,
    pub ContentEncoding: String,
    pub Size: i64,
    pub MD5: Vec<u8>,
    pub CRC32C: u32,
    pub Metadata: HashMap<String, String>,
    pub Generation: i64,
    pub StorageClass: String,
    pub Created: Option<crate::domain::kernel::gotime::Time>,
    pub Updated: Option<crate::domain::kernel::gotime::Time>,
    pub Etag: String,
    /// Prefix is set only for ObjectAttrs which represent synthetic "directory
    /// entries" when iterating over buckets using Query.Delimiter.
    pub Prefix: String,
}

/// ObjectIterator is an iterator over ObjectAttrs.
#[derive(Debug, Clone, Default)]
pub struct ObjectIterator {
    pub bucket: String,
    pub query: Query,
    pub client: Client,
    pub pageToken: String,
    pub done: bool,
    pub pageInfo: iterator::PageInfo,
    queue: VecDeque<ObjectAttrs>,
    started: bool,
}

// Additive (compile-fix): lets iterator::NewPager page over an ObjectIterator.
#[async_trait::async_trait]
impl iterator::Pageable for ObjectIterator {
    type Item = ObjectAttrs;
    fn PageInfo(&mut self) -> &mut iterator::PageInfo {
        &mut self.pageInfo
    }
    async fn Next(&mut self) -> Result<ObjectAttrs> {
        ObjectIterator::Next(self).await
    }
}

impl ObjectIterator {
    /// Next returns the next result. Its second return value is iterator.Done if
    /// there are no more results.
    pub async fn Next(&mut self) -> Result<ObjectAttrs> {
        loop {
            if let Some(o) = self.queue.pop_front() {
                return Ok(o);
            }
            if self.done {
                return Err(iterator::Done.clone());
            }
            if !self.started {
                self.started = true;
                self.pageToken = self.pageInfo.Token.clone();
            }
            self.fetchPage().await?;
        }
    }

    async fn fetchPage(&mut self) -> Result<()> {
        let inner = self.client.inner()?.clone();
        let mut url = format!("{}/storage/v1/b/{}/o?projection=full", inner.endpoint, enc(&self.bucket));
        if self.query.Prefix != "" {
            url.push_str(&format!("&prefix={}", enc(&self.query.Prefix)));
        }
        if self.query.Delimiter != "" {
            url.push_str(&format!("&delimiter={}", enc(&self.query.Delimiter)));
        }
        if self.query.Versions {
            url.push_str("&versions=true");
        }
        if self.query.StartOffset != "" {
            url.push_str(&format!("&startOffset={}", enc(&self.query.StartOffset)));
        }
        if self.query.EndOffset != "" {
            url.push_str(&format!("&endOffset={}", enc(&self.query.EndOffset)));
        }
        if self.pageInfo.MaxSize > 0 {
            url.push_str(&format!("&maxResults={}", self.pageInfo.MaxSize));
        }
        if self.pageToken != "" {
            url.push_str(&format!("&pageToken={}", enc(&self.pageToken)));
        }
        let resp = inner.request(reqwest::Method::GET, &url).await?.send().await?;
        let status = resp.status().as_u16();
        let body = resp.bytes().await?;
        if status >= 300 {
            return Err(apiError(status, &body, ErrBucketNotExist));
        }
        let v: serde_json::Value = serde_json::from_slice(&body)?;
        if let Some(items) = v.get("items").and_then(|x| x.as_array()) {
            for it in items {
                self.queue.push_back(attrsFromJSON(it));
            }
        }
        if let Some(prefixes) = v.get("prefixes").and_then(|x| x.as_array()) {
            for p in prefixes {
                self.queue.push_back(ObjectAttrs { Prefix: p.as_str().unwrap_or("").to_string(), ..Default::default() });
            }
        }
        let next = v.get("nextPageToken").and_then(|x| x.as_str()).unwrap_or("").to_string();
        self.pageToken = next.clone();
        self.pageInfo.Token = next.clone();
        if next == "" {
            self.done = true;
        }
        Ok(())
    }
}
