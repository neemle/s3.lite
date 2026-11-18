//! Request machinery of the S3 client: URL building, signing, sending, retry timer,
//! error response decoding and bucket location (region) discovery.
//!
//! Mirrors `api.go` (`newRequest`, `executeMethod`, `makeTargetURL`), `retry.go`,
//! `api-error-response.go` and `bucket-cache.go` of S3 client v7.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::base::*;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use super::pkg::credentials::Value;
use super::pkg::s3utils;
use super::signer::{self, SignRequest};
use super::types::*;
use super::xml;

pub(super) const libraryVersion: &str = "7.0.0";
pub(super) const defaultRegion: &str = "us-east-1";
pub(super) const streamChunkSize: usize = 64 * 1024;

pub(super) const healthUnknown: i32 = -1;
pub(super) const healthOffline: i32 = 0;
pub(super) const healthOnline: i32 = 1;

// ---------------------------------------------------------------------------------------------
// The HTTP stack of a client (Go: the `Transport` of `s3c.Options`); its TLS knobs are `Options::TLS`.

pub(super) fn newHTTPClient(secure: bool, tls: &TlsOptions) -> Result<reqwest::Client> {
    newHTTPClientBuilder(secure, tls)?.build().map_err(anyhow::Error::new)
}

/// Same HTTP stack with an overall request timeout (credential providers, which have no client options).
pub(super) fn newHTTPClientWithTimeout(secure: bool, timeout: Duration) -> Result<reqwest::Client> {
    newHTTPClientBuilder(secure, &TlsOptions::default())?.timeout(timeout).build().map_err(anyhow::Error::new)
}

fn newHTTPClientBuilder(secure: bool, tls: &TlsOptions) -> Result<reqwest::ClientBuilder> {
    let mut b = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(30))
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(16);
    if secure {
        for der in tls.RootCAs.iter() {
            if let Ok(c) = reqwest::Certificate::from_der(der) {
                b = b.add_root_certificate(c);
            }
        }
        if tls.InsecureSkipVerify {
            b = b.danger_accept_invalid_certs(true);
        }
    }
    Ok(b)
}

// ---------------------------------------------------------------------------------------------

/// Region and credentials a request is signed with.
pub(super) struct Signing<'a> {
    pub region: &'a str,
    pub creds: &'a Value,
}

impl<'a> Signing<'a> {
    pub fn new(region: &'a str, creds: &'a Value) -> Signing<'a> {
        Signing { region, creds }
    }

    /// No key pair (or an anonymous signer): the request is sent unsigned.
    pub(crate) fn isAnonymous(&self) -> bool {
        let c = self.creds;
        c.AccessKeyID == "" || c.SecretAccessKey == "" || c.SignerType.IsAnonymous()
    }

    fn params(&self) -> signer::SignParams<'a> {
        signer::SignParams::new(&self.creds.AccessKeyID, &self.creds.SecretAccessKey, &self.creds.SessionToken, self.region)
    }
}

/// Signs a request of a credentialed client with signature V2 or V4 (`resource` is the V2 resource path).
fn signRequest(req: &mut SignRequest, sg: &Signing<'_>, resource: &str, payloadHash: &str) {
    let now = Timestamp::now();
    if sg.creds.SignerType.IsV2() {
        signer::SignV2(req, resource, &sg.creds.AccessKeyID, &sg.creds.SecretAccessKey, now);
        if sg.creds.SessionToken != "" {
            req.set_header("X-Amz-Security-Token", &sg.creds.SessionToken);
        }
    } else {
        req.set_header("X-Amz-Content-Sha256", payloadHash);
        signer::signV4With(req, &sg.params(), "s3", payloadHash, now);
    }
}

/// Query of a V2 presigned URL (the session token is signed as a query parameter).
fn presignV2Query(mut req: SignRequest, resource: &str, creds: &Value, expires: i64) -> Vec<(String, String)> {
    if creds.SessionToken != "" {
        req.query.push(("X-Amz-Security-Token".into(), creds.SessionToken.clone()));
    }
    signer::PreSignV2(&req, resource, &creds.AccessKeyID, &creds.SecretAccessKey, Timestamp::now().timestamp() + expires)
}

pub(super) struct ClientInner {
    pub endpointURL: URL,
    pub opts: ClientOptions,
    pub appName: Mutex<String>,
    pub appVersion: Mutex<String>,
    pub http: Mutex<reqwest::Client>,
    pub custom: Mutex<Option<Arc<dyn s3lite_kernel::domain::kernel::roundtrip::RoundTripper>>>,
    pub bucketLoc: Mutex<HashMap<String, String>>,
    pub healthStatus: AtomicI32,
    pub hcStop: Mutex<Option<Arc<AtomicBool>>>,
}

impl ClientInner {
    pub fn new(endpointURL: URL, opts: ClientOptions) -> Result<ClientInner> {
        let secure = endpointURL.Scheme == "https";
        let http = newHTTPClient(secure, &opts.TLS)?;
        let custom = Mutex::new(opts.Transport.0.clone());
        Ok(ClientInner {
            endpointURL,
            opts,
            appName: Mutex::new(String::new()),
            appVersion: Mutex::new(String::new()),
            http: Mutex::new(http),
            custom,
            bucketLoc: Mutex::new(HashMap::new()),
            healthStatus: AtomicI32::new(healthUnknown),
            hcStop: Mutex::new(None),
        })
    }

    pub fn secure(&self) -> bool {
        self.endpointURL.Scheme == "https"
    }

    pub(crate) fn maxRetries(&self) -> i32 {
        if self.opts.MaxRetries > 0 {
            self.opts.MaxRetries
        } else {
            DefaultMaxRetry
        }
    }

    pub fn userAgent(&self) -> String {
        let mut ua = format!("s3.lite ({}; {}) s3client/v{}", std::env::consts::OS, std::env::consts::ARCH, libraryVersion);
        let (n, v) = (self.appName.lock().clone(), self.appVersion.lock().clone());
        if n != "" && v != "" {
            ua.push_str(&format!(" {n}/{v}"));
        }
        ua
    }

    pub fn isOffline(&self) -> bool {
        self.healthStatus.load(Ordering::SeqCst) == healthOffline
    }

    pub fn markOffline(&self) {
        if self.hcStop.lock().is_some() {
            self.healthStatus.store(healthOffline, Ordering::SeqCst);
        }
    }

    // ---- target URL -------------------------------------------------------------------------

    /// Returns (host, escaped path) for the request target.
    pub fn target(&self, bucket: &str, object: &str) -> (String, String) {
        let host = self.endpointURL.Host.clone();
        let base = self.endpointURL.Path.trim_end_matches('/').to_string();
        if bucket == "" {
            return (host, format!("{base}/"));
        }
        let virtualStyle = match self.opts.BucketLookup {
            BucketLookupDNS => true,
            BucketLookupPath => false,
            _ => s3utils::IsVirtualHostSupported(self.secure(), &host, bucket),
        };
        let obj = signer::encodePath(object);
        if virtualStyle {
            (format!("{bucket}.{host}"), format!("{base}/{obj}"))
        } else {
            (host, format!("{base}/{bucket}/{obj}"))
        }
    }

    fn hostHeader(&self, host: &str) -> String {
        // Strip the default port, as the signing host must match the one sent by the HTTP stack.
        let secure = self.secure();
        if let Some(i) = host.rfind(':') {
            let port = &host[i + 1..];
            if (secure && port == "443") || (!secure && port == "80") {
                return host[..i].to_string();
            }
        }
        host.to_string()
    }

    /// Request description for the signer: User-Agent and the request headers.
    fn newSignRequest(&self, method: &str, host: &str, path: &str, meta: &ReqMeta) -> SignRequest {
        let mut req = SignRequest { method: method.to_string(), host: self.hostHeader(host), path: path.to_string(), query: meta.query.clone(), headers: Vec::new() };
        req.headers.push(("User-Agent".to_string(), self.userAgent()));
        req.headers.extend(meta.headers.iter().cloned());
        req
    }

    /// Resource of a V2 signature: the path, prefixed with the bucket for virtual hosted style requests.
    fn v2Resource(&self, host: &str, bucket: &str, path: &str) -> String {
        if host != self.endpointURL.Host { format!("/{bucket}{path}") } else { path.to_string() }
    }

    /// Builds and signs a request. Returns (url, headers to send).
    pub fn prepare(&self, method: &str, meta: &ReqMeta, sg: &Signing<'_>, payloadHash: &str) -> (String, Vec<(String, String)>) {
        let (host, path) = self.target(&meta.bucket, &meta.object);
        let mut req = self.newSignRequest(method, &host, &path, meta);
        if meta.md5 != "" {
            req.set_header("Content-Md5", &meta.md5);
        }
        if !sg.isAnonymous() {
            let resource = self.v2Resource(&host, &meta.bucket, &path);
            signRequest(&mut req, sg, &resource, payloadHash);
        }
        (self.makeURL(&host, &path, &meta.query), req.headers)
    }

    pub(crate) fn makeURL(&self, host: &str, path: &str, query: &[(String, String)]) -> String {
        let mut u = format!("{}://{}{}", self.endpointURL.Scheme, host, path);
        if !query.is_empty() {
            u.push('?');
            u.push_str(&signer::canonicalQuery(query));
        }
        u
    }

    /// Presign a request; returns the resulting URL.
    pub fn presign(&self, method: &str, meta: &ReqMeta, sg: &Signing<'_>, expires: i64) -> URL {
        let (host, path) = self.target(&meta.bucket, &meta.object);
        let req = SignRequest { method: method.to_string(), host: self.hostHeader(&host), path: path.clone(), query: meta.query.clone(), headers: meta.headers.clone() };
        let query = if sg.isAnonymous() {
            meta.query.clone()
        } else if sg.creds.SignerType.IsV2() {
            presignV2Query(req, &self.v2Resource(&host, &meta.bucket, &path), sg.creds, expires)
        } else {
            signer::PreSignV4(&req, &sg.params(), expires, Timestamp::now())
        };
        URL {
            Scheme: self.endpointURL.Scheme.clone(),
            Host: host,
            Path: signer::encodePath(&percent_decode(&path)),
            RawQuery: signer::canonicalQuery(&query),
        }
    }

    // ---- region -----------------------------------------------------------------------------

    /// Region used for signing a bucket level request (cached lookup, like S3 client getBucketLocation).
    pub(crate) async fn bucketRegion(&self, bucket: &str) -> Result<String> {
        if self.opts.Region != "" {
            return Ok(self.opts.Region.clone());
        }
        if bucket == "" {
            return Ok(defaultRegion.to_string());
        }
        if s3utils::IsAmazonEndpoint(&self.endpointURL.Host) && self.endpointURL.Hostname() != "s3.amazonaws.com" {
            let r = s3utils::GetRegionFromURL(&self.endpointURL.Host);
            if r != "" {
                return Ok(r);
            }
        }
        if let Some(r) = self.bucketLoc.lock().get(bucket) {
            return Ok(r.clone());
        }
        match self.lookupLocation(bucket).await {
            Ok(loc) => {
                self.bucketLoc.lock().insert(bucket.to_string(), loc.clone());
                Ok(loc)
            }
            Err(e) => {
                if ToErrorResponse(&e).Code == "NoSuchBucket" || IsNetworkOrHostDown(&e, false) {
                    return Err(e);
                }
                Ok(defaultRegion.to_string())
            }
        }
    }

    /// Cached / derived region without any network access.
    pub(crate) fn bucketRegionCached(&self, bucket: &str) -> String {
        if self.opts.Region != "" {
            return self.opts.Region.clone();
        }
        if s3utils::IsAmazonEndpoint(&self.endpointURL.Host) && self.endpointURL.Hostname() != "s3.amazonaws.com" {
            let r = s3utils::GetRegionFromURL(&self.endpointURL.Host);
            if r != "" {
                return r;
            }
        }
        self.bucketLoc.lock().get(bucket).cloned().unwrap_or_else(|| defaultRegion.to_string())
    }

    async fn lookupLocation(&self, bucket: &str) -> Result<String> {
        let creds = self.opts.Creds.Get()?;
        let meta = ReqMeta { bucket: bucket.to_string(), query: vec![("location".to_string(), String::new())], ..Default::default() };
        let (url, headers) = self.prepare("GET", &meta, &Signing::new(defaultRegion, &creds), signer::emptySHA256);
        let resp = self.send("GET", &url, &headers, Bytes::new()).await?;
        let status = resp.status().as_u16();
        let h = resp.headers().clone();
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        if status != 200 {
            return Err(anyhow::Error::new(respToError(status, &h, &body, bucket, "")));
        }
        let loc = match xml::parse(&body) {
            Ok(n) => n.text.trim().to_string(),
            Err(_) => String::new(),
        };
        Ok(match loc.as_str() {
            "" => defaultRegion.to_string(),
            "EU" => "eu-west-1".to_string(),
            l => l.to_string(),
        })
    }

    // ---- sending ----------------------------------------------------------------------------

    pub async fn send(&self, method: &str, url: &str, headers: &[(String, String)], body: Bytes) -> Result<reqwest::Response> {
        let rb = self.requestBuilder(method, url, headers)?;
        let hasBody = matches!(method, "PUT" | "POST") || !body.is_empty();
        let rb = if hasBody { rb.body(body) } else { rb };
        self.dispatch(rb).await
    }

    pub(crate) fn requestBuilder(&self, method: &str, url: &str, headers: &[(String, String)]) -> Result<reqwest::RequestBuilder> {
        let m = reqwest::Method::from_bytes(method.as_bytes())?;
        if std::env::var_os("S3LITE_S3CLIENT_TRACE").is_some() {
            eprintln!("s3client> {method} {url}");
            for (k, v) in headers {
                eprintln!("s3client>   {k}: {v}");
            }
        }
        let client = self.http.lock().clone();
        let mut rb = client.request(m, url);
        for (k, v) in headers {
            rb = rb.header(k.as_str(), v.as_str());
        }
        Ok(rb)
    }

    pub async fn dispatch(&self, rb: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let custom = self.custom.lock().clone();
        let sent = match custom {
            None => rb.send().await.map_err(anyhow::Error::new),
            Some(tr) => match rb.build() {
                Ok(req) => crate::transport::roundTrip(&*tr, req).await,
                Err(e) => Err(anyhow::Error::new(e)),
            },
        };
        match sent {
            Ok(r) => Ok(r),
            Err(e) => {
                if IsNetworkOrHostDown(&e, false) {
                    self.markOffline();
                }
                Err(e)
            }
        }
    }

    /// Region a request is signed with: the override of the request or the (cached) region of its bucket.
    async fn signingRegion(&self, meta: &ReqMeta) -> Result<String> {
        if meta.location != "" { Ok(meta.location.clone()) } else { self.bucketRegion(&meta.bucket).await }
    }

    /// Payload hash of a buffered request: the given one, `UNSIGNED-PAYLOAD` over TLS, else the SHA256 of the body.
    fn bufferedPayloadHash(&self, meta: &ReqMeta) -> String {
        if meta.sha256 != "" {
            meta.sha256.clone()
        } else if (self.secure() || meta.unsigned) && !meta.body.is_empty() {
            signer::unsignedPayload.to_string()
        } else {
            hex::encode(signer::sum256(&meta.body))
        }
    }

    /// executeMethod for buffered requests: signs, sends, retries and converts error responses.
    pub async fn execute(&self, method: &str, meta: ReqMeta) -> Result<reqwest::Response> {
        let maxRetries = self.maxRetries();
        let mut attempt = 0;
        let mut lastErr: anyhow::Error = anyhow!("retries exhausted");
        loop {
            if attempt > 0 {
                retrySleep(attempt).await;
            }
            attempt += 1;
            if attempt > maxRetries {
                return Err(lastErr);
            }
            match self.attempt(method, &meta).await? {
                Attempt::Done(resp) => return Ok(resp),
                Attempt::Retry(e) => lastErr = e,
                Attempt::RegionLearned(e) => {
                    lastErr = e;
                    attempt -= 1;
                }
            }
        }
    }

    /// One try of [`ClientInner::execute`]; an `Err` is final (not retryable).
    async fn attempt(&self, method: &str, meta: &ReqMeta) -> Result<Attempt> {
        let region = self.signingRegion(meta).await?;
        let creds = self.opts.Creds.Get()?;
        let payloadHash = self.bufferedPayloadHash(meta);
        let (url, headers) = self.prepare(method, meta, &Signing::new(&region, &creds), &payloadHash);
        let resp = match self.send(method, &url, &headers, meta.body.clone()).await {
            Ok(r) => r,
            Err(e) if isRequestErrorRetryable(&e) => return Ok(Attempt::Retry(e)),
            Err(e) => return Err(e),
        };
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(Attempt::Done(resp));
        }
        let h = resp.headers().clone();
        let body = resp.bytes().await.unwrap_or_default();
        self.failedAttempt(respToError(status, &h, &body, &meta.bucket, &meta.object), meta)
    }

    /// Decides what an error response means: a learned region, a retryable failure or a final error.
    fn failedAttempt(&self, errResp: ErrorResponse, meta: &ReqMeta) -> Result<Attempt> {
        if self.learnedRegion(&errResp, meta) {
            return Ok(Attempt::RegionLearned(anyhow::Error::new(errResp)));
        }
        if errResp.Code == "ExpiredToken" || errResp.Code == "ExpiredTokenException" {
            self.opts.Creds.Expire();
        }
        if isS3CodeRetryable(&errResp.Code) || isHTTPStatusRetryable(errResp.StatusCode as u16) {
            return Ok(Attempt::Retry(anyhow::Error::new(errResp)));
        }
        Err(anyhow::Error::new(errResp))
    }

    /// Region mismatch: remembers the right region of the bucket; true when it differs from the one used so far.
    fn learnedRegion(&self, errResp: &ErrorResponse, meta: &ReqMeta) -> bool {
        let mismatch = errResp.Code == "InvalidRegion" || errResp.Code == "AuthorizationHeaderMalformed";
        if !mismatch || errResp.Region == "" || meta.location != "" || self.opts.Region != "" {
            return false;
        }
        self.bucketLoc.lock().insert(meta.bucket.clone(), errResp.Region.clone()).map(|o| o != errResp.Region).unwrap_or(true)
    }

    /// Streaming PUT (single attempt, no retry): sends `size` bytes read from `reader`.
    pub(crate) async fn executeStream<R: tokio::io::AsyncRead + Unpin + Send>(&self, meta: ReqMeta, reader: &mut R, size: i64) -> Result<reqwest::Response> {
        let region = self.signingRegion(&meta).await?;
        let creds = self.opts.Creds.Get()?;
        let sg = Signing::new(&region, &creds);
        let useChunked = !sg.isAnonymous() && creds.SignerType.IsV4() && !self.secure() && meta.sha256 == "" && !meta.unsigned;
        let mut meta = meta;
        let job = if useChunked {
            // aws-chunked framing with a signature chain.
            self.chunkedPut(&mut meta, &sg, size)
        } else {
            let payloadHash = if meta.sha256 != "" { meta.sha256.clone() } else { signer::unsignedPayload.to_string() };
            let (url, headers) = self.prepare("PUT", &meta, &sg, &payloadHash);
            PumpJob { url, headers, contentLength: size, size, chunker: None }
        };
        self.pumpAndSend(job, reader, &meta).await
    }

    /// The signed aws-chunked PUT of `size` bytes and the chunker that frames its body.
    fn chunkedPut(&self, meta: &mut ReqMeta, sg: &Signing<'_>, size: i64) -> PumpJob {
        setChunkedHeaders(meta, size);
        let (host, path) = self.target(&meta.bucket, &meta.object);
        let mut req = self.newSignRequest("PUT", &host, &path, meta);
        let now = Timestamp::now();
        let seed = signer::StreamingSignV4(&mut req, &sg.params(), now);
        let chunker = signer::StreamingChunker::new(&sg.creds.SecretAccessKey, sg.region, now, &seed);
        let contentLength = signer::StreamingSize(size, streamChunkSize as i64);
        PumpJob { url: self.makeURL(&host, &path, &meta.query), headers: req.headers, contentLength, size, chunker: Some(chunker) }
    }

    /// Sends the request while a pump task feeds its body from `reader`; a non 2xx answer becomes an error.
    async fn pumpAndSend<R: tokio::io::AsyncRead + Unpin + Send>(&self, job: PumpJob, reader: &mut R, meta: &ReqMeta) -> Result<reqwest::Response> {
        let (tx, rx) = tokio::sync::mpsc::channel::<BodyChunk>(4);
        let stream = futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|v| (v, rx)) });
        let mut rb = self.requestBuilder("PUT", &job.url, &job.headers)?;
        rb = rb.header("Content-Length", job.contentLength.to_string()).body(reqwest::Body::wrap_stream(SyncStream(std::sync::Mutex::new(Box::pin(stream)))));
        let pump = Pump { reader, size: job.size, chunker: job.chunker, tx, bucket: meta.bucket.clone(), object: meta.object.clone() };
        let (sent, pumped) = futures::future::join(self.dispatch(rb), pump.run()).await;
        pumped?;
        let resp = sent?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(resp);
        }
        let h = resp.headers().clone();
        let body = resp.bytes().await.unwrap_or_default();
        Err(anyhow::Error::new(respToError(status, &h, &body, &meta.bucket, &meta.object)))
    }
}

/// Outcome of one try of a buffered request.
enum Attempt {
    Done(reqwest::Response),
    /// retryable failure: counts as an attempt
    Retry(anyhow::Error),
    /// the server named another region for the bucket: retried without using up an attempt
    RegionLearned(anyhow::Error),
}

/// A streaming PUT ready to be sent: the signed request and how its body is produced.
struct PumpJob {
    url: String,
    headers: Vec<(String, String)>,
    contentLength: i64,
    size: i64,
    chunker: Option<signer::StreamingChunker>,
}

/// aws-chunked framing: the body is sent as `aws-chunked` (after an existing Content-Encoding) with its decoded length.
fn setChunkedHeaders(meta: &mut ReqMeta, size: i64) {
    let enc = match meta.headers.iter().position(|(k, _)| k.eq_ignore_ascii_case("content-encoding")) {
        Some(i) => format!("aws-chunked,{}", meta.headers.remove(i).1),
        None => "aws-chunked".to_string(),
    };
    meta.headers.push(("Content-Encoding".to_string(), enc));
    meta.headers.push(("X-Amz-Decoded-Content-Length".to_string(), size.to_string()));
}

type BodyChunk = std::result::Result<Bytes, std::io::Error>;

/// Reads the request body from the reader and feeds it, optionally aws-chunked framed, to the sender of the HTTP stack.
struct Pump<'a, R> {
    reader: &'a mut R,
    size: i64,
    chunker: Option<signer::StreamingChunker>,
    tx: tokio::sync::mpsc::Sender<BodyChunk>,
    bucket: String,
    object: String,
}

impl<R: tokio::io::AsyncRead + Unpin + Send> Pump<'_, R> {
    /// Pumps exactly `size` bytes; returns the number of bytes handed to the sender.
    async fn run(mut self) -> Result<i64> {
        let mut total: i64 = 0;
        let chunk = if self.chunker.is_some() { streamChunkSize } else { 256 * 1024 };
        let mut buf = vec![0u8; chunk];
        while total < self.size {
            let want = std::cmp::min(chunk as i64, self.size - total) as usize;
            let got = self.fill(&mut buf[..want]).await?;
            if got == 0 {
                return Err(reportEof(&self.tx, (self.size, &self.bucket, &self.object), total).await);
            }
            total += got as i64;
            let out = self.frame(&buf[..got]);
            if self.tx.send(Ok(out)).await.is_err() {
                // Receiver dropped: request finished early (error response).
                return Ok(total);
            }
            if got < want {
                break;
            }
        }
        if total != self.size {
            return Err(reportEof(&self.tx, (self.size, &self.bucket, &self.object), total).await);
        }
        if let Some(c) = self.chunker.as_mut() {
            let _ = self.tx.send(Ok(Bytes::from(c.chunk(&[])))).await;
        }
        Ok(total)
    }

    /// Reads until `dst` is full or the reader ends; a read failure is also reported to the sender.
    async fn fill(&mut self, dst: &mut [u8]) -> Result<usize> {
        let mut got = 0;
        while got < dst.len() {
            match readSome(&mut *self.reader, &mut dst[got..]).await {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) => {
                    let msg = e.to_string();
                    let _ = self.tx.send(Err(std::io::Error::new(std::io::ErrorKind::Other, msg))).await;
                    return Err(e);
                }
            }
        }
        Ok(got)
    }

    fn frame(&mut self, data: &[u8]) -> Bytes {
        match self.chunker.as_mut() {
            Some(c) => Bytes::from(c.chunk(data)),
            None => Bytes::copy_from_slice(data),
        }
    }
}

/// The reader ended after `total` of the announced bytes (`size`, bucket, key): tells the sender and returns the error.
async fn reportEof(tx: &tokio::sync::mpsc::Sender<BodyChunk>, (size, bucket, object): (i64, &str, &str), total: i64) -> anyhow::Error {
    let e = ErrUnexpectedEOF(total, size, bucket, object);
    let _ = tx.send(Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, e.Message.clone()))).await;
    anyhow::Error::new(e)
}

// ---- error responses --------------------------------------------------------------------

/// A header value as text ("" when absent or not text).
pub(super) fn headerStr(h: &reqwest::header::HeaderMap, k: &str) -> String {
    h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

pub(super) fn respToError(status: u16, h: &reqwest::header::HeaderMap, body: &[u8], bucket: &str, object: &str) -> ErrorResponse {
    let mut errResp = ErrorResponse { StatusCode: status as i32, Server: headerStr(h, "server"), ..Default::default() };
    if !fillFromXml(&mut errResp, body) {
        fillFromStatus(&mut errResp, status, body, bucket, object);
    }
    applyErrorHeaders(&mut errResp, h);
    errResp
}

/// Takes the fields of an S3 `<Error>` document; false when the body is not one.
fn fillFromXml(errResp: &mut ErrorResponse, body: &[u8]) -> bool {
    let Ok(n) = xml::parse(body) else {
        return false;
    };
    if n.name != "Error" {
        return false;
    }
    errResp.Code = n.text_of("Code");
    errResp.Message = n.text_of("Message");
    errResp.BucketName = n.text_of("BucketName");
    errResp.Key = n.text_of("Key");
    errResp.RequestID = n.text_of("RequestId");
    errResp.HostID = n.text_of("HostId");
    errResp.Region = n.text_of("Region");
    true
}

/// Error of a response without an S3 error document, derived from its HTTP status.
fn fillFromStatus(errResp: &mut ErrorResponse, status: u16, body: &[u8], bucket: &str, object: &str) {
    // (code, message, whether the error names the object key)
    let (code, message, withKey) = match status {
        404 if object == "" => ("NoSuchBucket", "The specified bucket does not exist.", false),
        404 => ("NoSuchKey", "The specified key does not exist.", true),
        403 => ("AccessDenied", "Access Denied.", true),
        409 => ("Conflict", "Bucket not empty.", false),
        412 => ("PreconditionFailed", "At least one of the pre-conditions you specified did not hold", true),
        405 => ("MethodNotAllowed", "The specified method is not allowed against this resource.", true),
        _ => return fillFromReason(errResp, status, body, bucket),
    };
    errResp.Code = code.into();
    errResp.Message = message.into();
    errResp.BucketName = bucket.to_string();
    if withKey {
        errResp.Key = object.to_string();
    }
}

/// Any other status: the HTTP reason is the code, the (cut) body is the message.
fn fillFromReason(errResp: &mut ErrorResponse, status: u16, body: &[u8], bucket: &str) {
    let reason = reqwest::StatusCode::from_u16(status).ok().map(|s| format!("{} {}", status, s.canonical_reason().unwrap_or(""))).unwrap_or_else(|| status.to_string());
    errResp.Message = if body.is_empty() { reason.trim().to_string() } else { cutBody(body) };
    errResp.Code = reason.trim().to_string();
    errResp.BucketName = bucket.to_string();
}

/// The body as text, cut to about 1 KiB.
fn cutBody(body: &[u8]) -> String {
    let msg = String::from_utf8_lossy(body).to_string();
    if msg.len() <= 1024 {
        return msg;
    }
    let end = msg.char_indices().take_while(|(i, _)| *i < 1024).last().map(|(i, c)| i + c.len_utf8()).unwrap_or(0);
    format!("{}...", &msg[..end])
}

/// Fills what the error document left empty from the response headers (and the S3.lite error headers).
fn applyErrorHeaders(errResp: &mut ErrorResponse, h: &reqwest::header::HeaderMap) {
    let code = headerStr(h, "x-minio-error-code");
    if code != "" {
        errResp.Code = code;
    }
    let desc = headerStr(h, "x-minio-error-desc");
    if desc != "" {
        errResp.Message = desc.trim_matches('"').to_string();
    }
    if errResp.RequestID == "" {
        errResp.RequestID = headerStr(h, "x-amz-request-id");
    }
    if errResp.HostID == "" {
        errResp.HostID = headerStr(h, "x-amz-id-2");
    }
    if errResp.Region == "" {
        errResp.Region = headerStr(h, "x-amz-bucket-region");
    }
    if errResp.Code == "InvalidRegion" && errResp.Region != "" {
        errResp.Message = format!("Region does not match, expecting region '{}'.", errResp.Region);
    }
}

/// reqwest streaming body wrapper that is Sync (the inner stream is only ever polled by one task).
struct SyncStream(std::sync::Mutex<std::pin::Pin<Box<dyn futures::Stream<Item = std::result::Result<Bytes, std::io::Error>> + Send>>>);

impl futures::Stream for SyncStream {
    type Item = std::result::Result<Bytes, std::io::Error>;
    fn poll_next(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<Self::Item>> {
        let mut g = self.0.lock().unwrap();
        g.as_mut().poll_next(cx)
    }
}

/// Request description handed to [`ClientInner::execute`].
#[derive(Default, Clone)]
pub(super) struct ReqMeta {
    pub bucket: String,
    pub object: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    /// base64 Content-MD5
    pub md5: String,
    /// hex SHA256 of the payload ("" = derive)
    pub sha256: String,
    /// signing region override
    pub location: String,
    /// send `UNSIGNED-PAYLOAD` instead of hashing / chunk-signing the body
    pub unsigned: bool,
}

impl ReqMeta {
    pub fn new(bucket: &str, object: &str) -> ReqMeta {
        ReqMeta { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }
    }

    pub fn q(mut self, k: &str, v: &str) -> ReqMeta {
        self.query.push((k.to_string(), v.to_string()));
        self
    }

    /// `q` when `cond` holds.
    pub(crate) fn qIf(self, cond: bool, k: &str, v: &str) -> ReqMeta {
        if cond { self.q(k, v) } else { self }
    }

    /// Sets a header (Go `Header.Set`: an earlier value of the same name is replaced; a request with the same header
    /// twice is refused by the S3 servers that parse headers into typed fields, e.g. a second Content-Type).
    pub fn h(mut self, k: &str, v: &str) -> ReqMeta {
        self.headers.retain(|(name, _)| !name.eq_ignore_ascii_case(k));
        self.headers.push((k.to_string(), v.to_string()));
        self
    }

    /// `h` when `cond` holds.
    pub(crate) fn hIf(self, cond: bool, k: &str, v: &str) -> ReqMeta {
        if cond { self.h(k, v) } else { self }
    }

    /// Sets a header to an RFC 3339 time unless the time is the zero time.
    pub(crate) fn hTime(self, k: &str, t: &Timestamp) -> ReqMeta {
        self.hIf(!t.is_zero(), k, &formatRFC3339Nano(t))
    }

    /// Adds the encryption headers of a server side encryption descriptor (no replacement of earlier headers).
    pub(crate) fn withSse(mut self, sse: &Option<super::pkg::encrypt::ServerSide>) -> ReqMeta {
        if let Some(sse) = sse {
            sse.MarshalTo(|k, v| self.headers.push((k.to_string(), v.to_string())));
        }
        self
    }

    /// Sets an XML (or other small) body with its MD5 and SHA256.
    pub(crate) fn xmlBody(mut self, body: Vec<u8>) -> ReqMeta {
        self.md5 = s3utils::SumMD5Base64(&body);
        self.sha256 = s3utils::SumSHA256Hex(&body);
        self.body = Bytes::from(body);
        self
    }

    pub(crate) fn headerMap(mut self, h: &HashMap<String, Vec<String>>) -> ReqMeta {
        let mut keys: Vec<&String> = h.keys().collect();
        keys.sort();
        for k in keys {
            self.headers.retain(|(name, _)| !name.eq_ignore_ascii_case(k));
            for v in h[k].iter() {
                self.headers.push((k.clone(), v.clone()));
            }
        }
        self
    }
}

// ---------------------------------------------------------------------------------------------
// retry helpers (retry.go)

pub(super) fn isHTTPStatusRetryable(status: u16) -> bool {
    matches!(status, 408 | 429 | 499 | 500 | 502 | 503 | 504 | 520)
}

pub(super) fn isS3CodeRetryable(code: &str) -> bool {
    matches!(
        code,
        "RequestError" | "RequestTimeout" | "Throttling" | "ThrottlingException" | "RequestLimitExceeded" | "RequestThrottled" | "InternalError" | "ExpiredToken" | "ExpiredTokenException" | "SlowDown"
    )
}

pub(super) fn isRequestErrorRetryable(err: &anyhow::Error) -> bool {
    let msg = format!("{err:#}").to_lowercase();
    if msg.contains("context canceled") || msg.contains("deadline exceeded") {
        return false;
    }
    if ToErrorResponse(err).Code != "" {
        return false;
    }
    for cause in err.chain() {
        if let Some(re) = s3lite_errkit::find::<_, reqwest::Error>(&cause) {
            if re.is_timeout() {
                return true;
            }
            if re.is_builder() {
                return false;
            }
        }
        if let Some(ioe) = s3lite_errkit::find::<_, std::io::Error>(&cause) {
            use std::io::ErrorKind::*;
            match ioe.kind() {
                ConnectionRefused | AddrNotAvailable | NotConnected => return false,
                TimedOut | ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof => return true,
                _ => {}
            }
        }
    }
    msg.contains("connection closed") || msg.contains("connection reset") || msg.contains("unexpected eof") || msg.contains("broken pipe") || msg.contains("timed out") || msg.contains("tls handshake timeout")
}

/// Exponential back-off with jitter: unit 200ms, cap 1s.
pub(super) async fn retrySleep(attempt: i32) {
    use rand::RngExt;
    let unit = Duration::from_millis(200);
    let cap = Duration::from_secs(1);
    let exp = std::cmp::min(attempt.max(1) - 1, 10) as u32;
    let mut sleep = unit.saturating_mul(1u32 << exp);
    if sleep > cap {
        sleep = cap;
    }
    let jitter: f64 = rand::rng().random_range(0.0..1.0);
    let sleep = sleep.mul_f64(1.0 - jitter * 1.0 * 0.5);
    tokio::time::sleep(sleep).await;
}

// ---------------------------------------------------------------------------------------------
// misc helpers

pub(super) fn percent_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().to_string()
}

pub(super) fn ErrUnexpectedEOF(totalRead: i64, totalSize: i64, bucketName: &str, objectName: &str) -> ErrorResponse {
    ErrorResponse {
        StatusCode: 400,
        Code: "UnexpectedEOF".to_string(),
        Message: format!("Data read {totalRead} is not equal to the size {totalSize} of the input Reader."),
        BucketName: bucketName.to_string(),
        Key: objectName.to_string(),
        ..Default::default()
    }
}

pub(super) fn errInvalidArgument(msg: &str) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { StatusCode: 400, Code: "InvalidArgument".to_string(), Message: msg.to_string(), RequestID: "s3.lite".to_string(), ..Default::default() })
}

pub(super) fn errInvalidBucketName(msg: &str) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { StatusCode: 400, Code: "InvalidBucketName".to_string(), Message: msg.to_string(), RequestID: "s3.lite".to_string(), ..Default::default() })
}

pub(super) fn errInvalidObjectName(msg: &str) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { StatusCode: 404, Code: "NoSuchKey".to_string(), Message: msg.to_string(), RequestID: "s3.lite".to_string(), ..Default::default() })
}

pub(super) fn checkBucket(bucket: &str) -> Result<()> {
    s3utils::CheckValidBucketName(bucket).map_err(|e| errInvalidBucketName(&e.to_string()))
}

pub(super) fn checkObject(object: &str) -> Result<()> {
    s3utils::CheckValidObjectName(object).map_err(|e| errInvalidObjectName(&e.to_string()))
}

pub(super) fn trimEtag(etag: &str) -> String {
    etag.trim_matches('"').to_string()
}

pub(super) fn parseHTTPTime(s: &str) -> Option<Timestamp> {
    let s = s.trim();
    if s == "" {
        return None;
    }
    if let Ok(t) = DateTime::parse_from_rfc2822(s) {
        return Some(Timestamp(t.with_timezone(&Utc)));
    }
    if let Ok(t) = chrono::NaiveDateTime::parse_from_str(s, "%A, %d-%b-%y %H:%M:%S GMT") {
        return Some(Timestamp(DateTime::<Utc>::from_naive_utc_and_offset(t, Utc)));
    }
    if let Ok(t) = chrono::NaiveDateTime::parse_from_str(s, "%a %b %e %H:%M:%S %Y") {
        return Some(Timestamp(DateTime::<Utc>::from_naive_utc_and_offset(t, Utc)));
    }
    parseISOTime(s)
}

pub(super) fn parseISOTime(s: &str) -> Option<Timestamp> {
    DateTime::parse_from_rfc3339(s.trim()).ok().map(|t| Timestamp(t.with_timezone(&Utc)))
}

pub(super) fn goTime0() -> Timestamp {
    Timestamp::default()
}

pub(super) fn formatHTTPTime(t: &Timestamp) -> String {
    t.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

pub(super) fn formatRFC3339Nano(t: &Timestamp) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
}

/// Builds the ObjectInfo of a HEAD / GET response (S3 client ToObjectInfo).
pub(super) fn toObjectInfo(bucketName: &str, objectName: &str, h: &reqwest::header::HeaderMap) -> Result<ObjectInfo> {
    let mkErr = |msg: String| headerError(bucketName, objectName, h, msg);
    let cl = headerStr(h, "content-length");
    let size = if cl == "" { -1 } else { cl.parse::<i64>().map_err(|e| mkErr(format!("Content-Length is not an integer, failed with {e}")))? };
    let lm = headerStr(h, "last-modified");
    let mtime = if lm == "" {
        goTime0()
    } else {
        parseHTTPTime(&lm).ok_or_else(|| mkErr(format!("Last-Modified time format is invalid, failed with parsing time {lm:?}")))?
    };
    let mut oi = ObjectInfo {
        ETag: trimEtag(&headerStr(h, "etag")),
        Key: objectName.to_string(),
        Size: size,
        LastModified: mtime,
        ContentType: headerStr(h, "content-type").trim().to_string(),
        Expires: parseHTTPTime(&headerStr(h, "expires")).unwrap_or_else(goTime0),
        VersionID: headerStr(h, "x-amz-version-id"),
        IsDeleteMarker: headerStr(h, "x-amz-delete-marker") == "true",
        ..Default::default()
    };
    applyMetadataHeaders(&mut oi, h);
    applyChecksumHeaders(&mut oi, h);
    Ok(oi)
}

/// The InternalError of a HEAD / GET response whose headers cannot be understood.
fn headerError(bucketName: &str, objectName: &str, h: &reqwest::header::HeaderMap, msg: String) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse {
        StatusCode: 0,
        Code: "InternalError".to_string(),
        Message: msg,
        BucketName: bucketName.to_string(),
        Key: objectName.to_string(),
        RequestID: headerStr(h, "x-amz-request-id"),
        HostID: headerStr(h, "x-amz-id-2"),
        Region: headerStr(h, "x-amz-bucket-region"),
        ..Default::default()
    })
}

/// Replication, storage class, expiration, restore, tags and (user) metadata of the object.
fn applyMetadataHeaders(oi: &mut ObjectInfo, h: &reqwest::header::HeaderMap) {
    let (metadata, userMetadata) = collectMetadata(h);
    oi.ReplicationStatus = headerStr(h, "x-amz-replication-status");
    oi.ReplicationReady = headerStr(h, "x-minio-replication-ready") == "true";
    oi.StorageClass = headerStr(h, "x-amz-storage-class");
    let (expTime, ruleID) = amzExpirationToExpiryDateRuleID(&headerStr(h, "x-amz-expiration"));
    oi.Expiration = expTime;
    oi.ExpirationRuleID = ruleID;
    oi.Metadata = metadata;
    oi.UserMetadata = userMetadata;
    oi.UserTags = match headerStr(h, "x-amz-tagging") {
        s if s != "" => super::pkg::tags::ParseObjectTags(&s).map(|t| t.ToMap()).unwrap_or_default(),
        _ => HashMap::new(),
    };
    oi.UserTagCount = headerStr(h, "x-amz-tagging-count").parse::<i32>().unwrap_or(0);
    oi.Restore = parseRestore(&headerStr(h, "x-amz-restore"));
}

fn applyChecksumHeaders(oi: &mut ObjectInfo, h: &reqwest::header::HeaderMap) {
    oi.ChecksumCRC32 = headerStr(h, "x-amz-checksum-crc32");
    oi.ChecksumCRC32C = headerStr(h, "x-amz-checksum-crc32c");
    oi.ChecksumSHA1 = headerStr(h, "x-amz-checksum-sha1");
    oi.ChecksumSHA256 = headerStr(h, "x-amz-checksum-sha256");
    oi.ChecksumCRC64NVME = headerStr(h, "x-amz-checksum-crc64nvme");
    oi.ChecksumMode = headerStr(h, "x-amz-checksum-type");
}

/// Metadata: standard + amz + s3.lite headers (canonical keys), and the user metadata of `x-amz-meta-*`.
fn collectMetadata(h: &reqwest::header::HeaderMap) -> (HashMap<String, Vec<String>>, HashMap<String, String>) {
    let mut metadata: HashMap<String, Vec<String>> = HashMap::new();
    let mut userMetadata: HashMap<String, String> = HashMap::new();
    for (k, v) in h.iter() {
        let lk = k.as_str().to_lowercase();
        let ck = canonicalHeaderKey(&lk);
        let val = v.to_str().unwrap_or("").to_string();
        if isKeptHeader(&lk) {
            metadata.entry(ck.clone()).or_default().push(val.clone());
        }
        if lk.starts_with("x-amz-meta-") {
            userMetadata.entry(ck["X-Amz-Meta-".len()..].to_string()).or_insert(val);
        }
    }
    (metadata, userMetadata)
}

fn isKeptHeader(lk: &str) -> bool {
    lk.starts_with("x-amz-")
        || lk.starts_with("x-minio-")
        || matches!(lk, "content-type" | "cache-control" | "content-encoding" | "content-disposition" | "content-language" | "expires" | "etag" | "last-modified" | "content-length" | "accept-ranges" | "content-range")
}

pub(super) fn canonicalHeaderKey(lk: &str) -> String {
    let mut out = String::with_capacity(lk.len());
    let mut upper = true;
    for c in lk.chars() {
        out.push(if upper { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() });
        upper = c == '-';
    }
    out
}

/// x-amz-expiration: `expiry-date="Fri, 21 Dec 2012 00:00:00 GMT", rule-id="..."`
fn amzExpirationToExpiryDateRuleID(s: &str) -> (Timestamp, String) {
    let mut date = goTime0();
    let mut rule = String::new();
    if s == "" {
        return (date, rule);
    }
    if let Some(i) = s.find("expiry-date=\"") {
        let rest = &s[i + "expiry-date=\"".len()..];
        if let Some(j) = rest.find('"')
            && let Some(t) = parseHTTPTime(&rest[..j]) {
                date = t;
            }
    }
    if let Some(i) = s.find("rule-id=\"") {
        let rest = &s[i + "rule-id=\"".len()..];
        if let Some(j) = rest.find('"') {
            rule = rest[..j].to_string();
        }
    }
    (date, rule)
}

/// x-amz-restore: `ongoing-request="false", expiry-date="Fri, 21 Dec 2012 00:00:00 GMT"`
fn parseRestore(s: &str) -> Option<RestoreInfo> {
    if s == "" {
        return None;
    }
    let ongoing = s.contains("ongoing-request=\"true\"");
    let mut expiry = goTime0();
    if let Some(i) = s.find("expiry-date=\"") {
        let rest = &s[i + "expiry-date=\"".len()..];
        if let Some(j) = rest.find('"')
            && let Some(t) = parseHTTPTime(&rest[..j]) {
                expiry = t;
            }
    }
    Some(RestoreInfo { OngoingRestore: ongoing, ExpiryTime: expiry })
}

pub(super) fn headerMapOf(h: &reqwest::header::HeaderMap) -> Header {
    let mut out = Header::default();
    for (k, v) in h.iter() {
        out.Add(canonicalHeaderKey(k.as_str()), v.to_str().unwrap_or(""));
    }
    out
}

/// Reads up to `buf.len()` bytes; `Ok(0)` means end of stream (Go's io.EOF is folded in).
pub(super) async fn readSome<R: tokio::io::AsyncRead + Unpin + Send + ?Sized>(r: &mut R, buf: &mut [u8]) -> Result<usize> {
    if buf.is_empty() {
        return Ok(0);
    }
    match tokio::io::AsyncReadExt::read(r, buf).await {
        Ok(n) => Ok(n),
        Err(e) => {
            let e = anyhow::Error::from(e);
            if super::base::isEOF(&e) { Ok(0) } else { Err(e) }
        }
    }
}
