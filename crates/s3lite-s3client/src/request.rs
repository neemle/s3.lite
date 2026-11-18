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

pub(super) const LIBRARY_VERSION: &str = "7.0.0";
pub(super) const DEFAULT_REGION: &str = "us-east-1";
pub(super) const STREAM_CHUNK_SIZE: usize = 64 * 1024;

pub(super) const HEALTH_UNKNOWN: i32 = -1;
pub(super) const HEALTH_OFFLINE: i32 = 0;
pub(super) const HEALTH_ONLINE: i32 = 1;

// ---------------------------------------------------------------------------------------------
// The HTTP stack of a client (Go: the `Transport` of `s3c.Options`); its TLS knobs are `Options::TLS`.

pub(super) fn new_http_client(secure: bool, tls: &TlsOptions) -> Result<reqwest::Client> {
    new_http_client_builder(secure, tls)?.build().map_err(anyhow::Error::new)
}

/// Same HTTP stack with an overall request timeout (credential providers, which have no client options).
pub(super) fn new_http_client_with_timeout(secure: bool, timeout: Duration) -> Result<reqwest::Client> {
    new_http_client_builder(secure, &TlsOptions::default())?.timeout(timeout).build().map_err(anyhow::Error::new)
}

fn new_http_client_builder(secure: bool, tls: &TlsOptions) -> Result<reqwest::ClientBuilder> {
    let mut b = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(30))
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(16);
    if secure {
        for der in tls.root_c_as.iter() {
            if let Ok(c) = reqwest::Certificate::from_der(der) {
                b = b.add_root_certificate(c);
            }
        }
        if tls.insecure_skip_verify {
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
    pub(crate) fn is_anonymous(&self) -> bool {
        let c = self.creds;
        c.access_key_id == "" || c.secret_access_key == "" || c.signer_type.is_anonymous()
    }

    fn params(&self) -> signer::SignParams<'a> {
        signer::SignParams::new(&self.creds.access_key_id, &self.creds.secret_access_key, &self.creds.session_token, self.region)
    }
}

/// Signs a request of a credentialed client with signature V2 or V4 (`resource` is the V2 resource path).
fn sign_request(request: &mut SignRequest, sg: &Signing<'_>, resource: &str, payload_hash: &str) {
    let now = Timestamp::now();
    if sg.creds.signer_type.is_v2() {
        signer::sign_v2(request, resource, &sg.creds.access_key_id, &sg.creds.secret_access_key, now);
        if sg.creds.session_token != "" {
            request.set_header("X-Amz-Security-Token", &sg.creds.session_token);
        }
    } else {
        request.set_header("X-Amz-Content-Sha256", payload_hash);
        signer::sign_v4_with(request, &sg.params(), "s3", payload_hash, now);
    }
}

pub(super) struct ClientInner {
    pub endpoint_url: URL,
    pub opts: ClientOptions,
    pub app_name: Mutex<String>,
    pub app_version: Mutex<String>,
    pub http: Mutex<reqwest::Client>,
    pub custom: Mutex<Option<Arc<dyn s3lite_kernel::domain::kernel::roundtrip::RoundTripper>>>,
    pub bucket_loc: Mutex<HashMap<String, String>>,
    pub health_status: AtomicI32,
    pub hc_stop: Mutex<Option<Arc<AtomicBool>>>,
}

impl ClientInner {
    pub fn new(endpoint_url: URL, options: ClientOptions) -> Result<ClientInner> {
        let secure = endpoint_url.scheme == "https";
        let http = new_http_client(secure, &options.tls)?;
        let custom = Mutex::new(options.transport.0.clone());
        Ok(ClientInner {
            endpoint_url,
            opts: options,
            app_name: Mutex::new(String::new()),
            app_version: Mutex::new(String::new()),
            http: Mutex::new(http),
            custom,
            bucket_loc: Mutex::new(HashMap::new()),
            health_status: AtomicI32::new(HEALTH_UNKNOWN),
            hc_stop: Mutex::new(None),
        })
    }

    pub fn secure(&self) -> bool {
        self.endpoint_url.scheme == "https"
    }

    pub(crate) fn max_retries(&self) -> i32 {
        if self.opts.max_retries > 0 {
            self.opts.max_retries
        } else {
            DEFAULT_MAX_RETRY
        }
    }

    pub fn user_agent(&self) -> String {
        let mut ua = format!("s3.lite ({}; {}) s3client/v{}", std::env::consts::OS, std::env::consts::ARCH, LIBRARY_VERSION);
        let (n, v) = (self.app_name.lock().clone(), self.app_version.lock().clone());
        if n != "" && v != "" {
            ua.push_str(&format!(" {n}/{v}"));
        }
        ua
    }

    pub fn is_offline(&self) -> bool {
        self.health_status.load(Ordering::SeqCst) == HEALTH_OFFLINE
    }

    pub fn mark_offline(&self) {
        if self.hc_stop.lock().is_some() {
            self.health_status.store(HEALTH_OFFLINE, Ordering::SeqCst);
        }
    }

    // ---- target URL -------------------------------------------------------------------------

    /// Returns (host, escaped path) for the request target.
    pub fn target(&self, bucket: &str, object: &str) -> (String, String) {
        let host = self.endpoint_url.host.clone();
        let base = self.endpoint_url.path.trim_end_matches('/').to_string();
        if bucket == "" {
            return (host, format!("{base}/"));
        }
        let virtual_style = match self.opts.bucket_lookup {
            BUCKET_LOOKUP_DNS => true,
            BUCKET_LOOKUP_PATH => false,
            _ => s3utils::is_virtual_host_supported(self.secure(), &host, bucket),
        };
        let obj = signer::encode_path(object);
        if virtual_style {
            (format!("{bucket}.{host}"), format!("{base}/{obj}"))
        } else {
            (host, format!("{base}/{bucket}/{obj}"))
        }
    }

    fn host_header(&self, host: &str) -> String {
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
    fn new_sign_request(&self, method: &str, host: &str, path: &str, metadata: &ReqMeta) -> SignRequest {
        let mut request = SignRequest { method: method.to_string(), host: self.host_header(host), path: path.to_string(), query: metadata.query.clone(), headers: Vec::new() };
        request.headers.push(("User-Agent".to_string(), self.user_agent()));
        request.headers.extend(metadata.headers.iter().cloned());
        request
    }

    /// Resource of a V2 signature: the path, prefixed with the bucket for virtual hosted style requests.
    fn v2_resource(&self, host: &str, bucket: &str, path: &str) -> String {
        if host != self.endpoint_url.host { format!("/{bucket}{path}") } else { path.to_string() }
    }

    /// Builds and signs a request. Returns (url, headers to send).
    pub fn prepare(&self, method: &str, metadata: &ReqMeta, sg: &Signing<'_>, payload_hash: &str) -> (String, Vec<(String, String)>) {
        let (host, path) = self.target(&metadata.bucket, &metadata.object);
        let mut request = self.new_sign_request(method, &host, &path, metadata);
        if metadata.md5 != "" {
            request.set_header("Content-Md5", &metadata.md5);
        }
        if !sg.is_anonymous() {
            let resource = self.v2_resource(&host, &metadata.bucket, &path);
            sign_request(&mut request, sg, &resource, payload_hash);
        }
        (self.make_url(&host, &path, &metadata.query), request.headers)
    }

    pub(crate) fn make_url(&self, host: &str, path: &str, query: &[(String, String)]) -> String {
        let mut u = format!("{}://{}{}", self.endpoint_url.scheme, host, path);
        if !query.is_empty() {
            u.push('?');
            u.push_str(&signer::canonical_query(query));
        }
        u
    }

    // ---- region -----------------------------------------------------------------------------

    /// Region used for signing a bucket level request (cached lookup, like S3 client getBucketLocation).
    pub(crate) async fn bucket_region(&self, bucket: &str) -> Result<String> {
        if self.opts.region != "" {
            return Ok(self.opts.region.clone());
        }
        if bucket == "" {
            return Ok(DEFAULT_REGION.to_string());
        }
        if s3utils::is_amazon_endpoint(&self.endpoint_url.host) && self.endpoint_url.hostname() != "s3.amazonaws.com" {
            let r = s3utils::get_region_from_url(&self.endpoint_url.host);
            if r != "" {
                return Ok(r);
            }
        }
        if let Some(r) = self.bucket_loc.lock().get(bucket) {
            return Ok(r.clone());
        }
        match self.lookup_location(bucket).await {
            Ok(loc) => {
                self.bucket_loc.lock().insert(bucket.to_string(), loc.clone());
                Ok(loc)
            }
            Err(e) => {
                if to_error_response(&e).code == "NoSuchBucket" || is_network_or_host_down(&e, false) {
                    return Err(e);
                }
                Ok(DEFAULT_REGION.to_string())
            }
        }
    }

    /// Cached / derived region without any network access.
    pub(crate) fn bucket_region_cached(&self, bucket: &str) -> String {
        if self.opts.region != "" {
            return self.opts.region.clone();
        }
        if s3utils::is_amazon_endpoint(&self.endpoint_url.host) && self.endpoint_url.hostname() != "s3.amazonaws.com" {
            let r = s3utils::get_region_from_url(&self.endpoint_url.host);
            if r != "" {
                return r;
            }
        }
        self.bucket_loc.lock().get(bucket).cloned().unwrap_or_else(|| DEFAULT_REGION.to_string())
    }

    async fn lookup_location(&self, bucket: &str) -> Result<String> {
        let creds = self.opts.creds.get_value()?;
        let metadata = ReqMeta { bucket: bucket.to_string(), query: vec![("location".to_string(), String::new())], ..Default::default() };
        let (url, headers) = self.prepare("GET", &metadata, &Signing::new(DEFAULT_REGION, &creds), signer::EMPTY_SHA256);
        let response = self.send("GET", &url, &headers, Bytes::new()).await?;
        let status = response.status().as_u16();
        let h = response.headers().clone();
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        if status != 200 {
            return Err(anyhow::Error::new(resp_to_error(status, &h, &body, bucket, "")));
        }
        let loc = match xml::parse(&body) {
            Ok(n) => n.text.trim().to_string(),
            Err(_) => String::new(),
        };
        Ok(match loc.as_str() {
            "" => DEFAULT_REGION.to_string(),
            "EU" => "eu-west-1".to_string(),
            l => l.to_string(),
        })
    }

    // ---- sending ----------------------------------------------------------------------------

    pub async fn send(&self, method: &str, url: &str, headers: &[(String, String)], body: Bytes) -> Result<reqwest::Response> {
        let rb = self.request_builder(method, url, headers)?;
        let has_body = matches!(method, "PUT" | "POST") || !body.is_empty();
        let rb = if has_body { rb.body(body) } else { rb };
        self.dispatch(rb).await
    }

    pub(crate) fn request_builder(&self, method: &str, url: &str, headers: &[(String, String)]) -> Result<reqwest::RequestBuilder> {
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
                Ok(request) => crate::transport::perform_round_trip(&*tr, request).await,
                Err(e) => Err(anyhow::Error::new(e)),
            },
        };
        match sent {
            Ok(r) => Ok(r),
            Err(e) => {
                if is_network_or_host_down(&e, false) {
                    self.mark_offline();
                }
                Err(e)
            }
        }
    }

    /// Region a request is signed with: the override of the request or the (cached) region of its bucket.
    async fn signing_region(&self, metadata: &ReqMeta) -> Result<String> {
        if metadata.location != "" { Ok(metadata.location.clone()) } else { self.bucket_region(&metadata.bucket).await }
    }

    /// Payload hash of a buffered request: the given one, `UNSIGNED-PAYLOAD` over TLS, else the SHA256 of the body.
    fn buffered_payload_hash(&self, metadata: &ReqMeta) -> String {
        if metadata.sha256 != "" {
            metadata.sha256.clone()
        } else if (self.secure() || metadata.unsigned) && !metadata.body.is_empty() {
            signer::UNSIGNED_PAYLOAD.to_string()
        } else {
            hex::encode(signer::sum256(&metadata.body))
        }
    }

    /// executeMethod for buffered requests: signs, sends, retries and converts error responses.
    pub async fn execute(&self, method: &str, metadata: ReqMeta) -> Result<reqwest::Response> {
        let max_retries = self.max_retries();
        let mut attempt = 0;
        let mut last_err: anyhow::Error = anyhow!("retries exhausted");
        loop {
            if attempt > 0 {
                retry_sleep(attempt).await;
            }
            attempt += 1;
            if attempt > max_retries {
                return Err(last_err);
            }
            match self.attempt(method, &metadata).await? {
                Attempt::Done(resp) => return Ok(resp),
                Attempt::Retry(e) => last_err = e,
                Attempt::RegionLearned(e) => {
                    last_err = e;
                    attempt -= 1;
                }
            }
        }
    }

    /// One try of [`ClientInner::execute`]; an `Err` is final (not retryable).
    async fn attempt(&self, method: &str, metadata: &ReqMeta) -> Result<Attempt> {
        let region = self.signing_region(metadata).await?;
        let creds = self.opts.creds.get_value()?;
        let payload_hash = self.buffered_payload_hash(metadata);
        let (url, headers) = self.prepare(method, metadata, &Signing::new(&region, &creds), &payload_hash);
        let response = match self.send(method, &url, &headers, metadata.body.clone()).await {
            Ok(r) => r,
            Err(e) if is_request_error_retryable(&e) => return Ok(Attempt::Retry(e)),
            Err(e) => return Err(e),
        };
        let status = response.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(Attempt::Done(response));
        }
        let h = response.headers().clone();
        let body = response.bytes().await.unwrap_or_default();
        self.failed_attempt(resp_to_error(status, &h, &body, &metadata.bucket, &metadata.object), metadata)
    }

    /// Decides what an error response means: a learned region, a retryable failure or a final error.
    fn failed_attempt(&self, err_resp: ErrorResponse, metadata: &ReqMeta) -> Result<Attempt> {
        if self.learned_region(&err_resp, metadata) {
            return Ok(Attempt::RegionLearned(anyhow::Error::new(err_resp)));
        }
        if err_resp.code == "ExpiredToken" || err_resp.code == "ExpiredTokenException" {
            self.opts.creds.expire();
        }
        if is_s3_code_retryable(&err_resp.code) || is_http_status_retryable(err_resp.status_code as u16) {
            return Ok(Attempt::Retry(anyhow::Error::new(err_resp)));
        }
        Err(anyhow::Error::new(err_resp))
    }

    /// Region mismatch: remembers the right region of the bucket; true when it differs from the one used so far.
    fn learned_region(&self, err_resp: &ErrorResponse, metadata: &ReqMeta) -> bool {
        let mismatch = err_resp.code == "InvalidRegion" || err_resp.code == "AuthorizationHeaderMalformed";
        if !mismatch || err_resp.region == "" || metadata.location != "" || self.opts.region != "" {
            return false;
        }
        self.bucket_loc.lock().insert(metadata.bucket.clone(), err_resp.region.clone()).map(|o| o != err_resp.region).unwrap_or(true)
    }

    /// Streaming PUT (single attempt, no retry): sends `size` bytes read from `reader`.
    pub(crate) async fn execute_stream<R: tokio::io::AsyncRead + Unpin + Send>(&self, metadata: ReqMeta, reader: &mut R, size: i64) -> Result<reqwest::Response> {
        let region = self.signing_region(&metadata).await?;
        let creds = self.opts.creds.get_value()?;
        let sg = Signing::new(&region, &creds);
        let use_chunked = !sg.is_anonymous() && creds.signer_type.is_v4() && !self.secure() && metadata.sha256 == "" && !metadata.unsigned;
        let mut metadata = metadata;
        let job = if use_chunked {
            // aws-chunked framing with a signature chain.
            self.chunked_put(&mut metadata, &sg, size)
        } else {
            let payload_hash = if metadata.sha256 != "" { metadata.sha256.clone() } else { signer::UNSIGNED_PAYLOAD.to_string() };
            let (url, headers) = self.prepare("PUT", &metadata, &sg, &payload_hash);
            PumpJob { url, headers, content_length: size, size, chunker: None }
        };
        self.pump_and_send(job, reader, &metadata).await
    }

    /// The signed aws-chunked PUT of `size` bytes and the chunker that frames its body.
    fn chunked_put(&self, metadata: &mut ReqMeta, sg: &Signing<'_>, size: i64) -> PumpJob {
        set_chunked_headers(metadata, size);
        let (host, path) = self.target(&metadata.bucket, &metadata.object);
        let mut request = self.new_sign_request("PUT", &host, &path, metadata);
        let now = Timestamp::now();
        let seed = signer::streaming_sign_v4(&mut request, &sg.params(), now);
        let chunker = signer::StreamingChunker::new(&sg.creds.secret_access_key, sg.region, now, &seed);
        let content_length = signer::streaming_size(size, STREAM_CHUNK_SIZE as i64);
        PumpJob { url: self.make_url(&host, &path, &metadata.query), headers: request.headers, content_length, size, chunker: Some(chunker) }
    }

    /// Sends the request while a pump task feeds its body from `reader`; a non 2xx answer becomes an error.
    async fn pump_and_send<R: tokio::io::AsyncRead + Unpin + Send>(&self, job: PumpJob, reader: &mut R, metadata: &ReqMeta) -> Result<reqwest::Response> {
        let (sender, receiver) = tokio::sync::mpsc::channel::<BodyChunk>(4);
        let stream = futures::stream::unfold(receiver, |mut receiver| async move { receiver.recv().await.map(|v| (v, receiver)) });
        let mut rb = self.request_builder("PUT", &job.url, &job.headers)?;
        rb = rb.header("Content-Length", job.content_length.to_string()).body(reqwest::Body::wrap_stream(SyncStream(std::sync::Mutex::new(Box::pin(stream)))));
        let pump = Pump { reader, size: job.size, chunker: job.chunker, tx: sender, bucket: metadata.bucket.clone(), object: metadata.object.clone() };
        let (sent, pumped) = futures::future::join(self.dispatch(rb), pump.run()).await;
        pumped?;
        let resp = sent?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(resp);
        }
        let h = resp.headers().clone();
        let body = resp.bytes().await.unwrap_or_default();
        Err(anyhow::Error::new(resp_to_error(status, &h, &body, &metadata.bucket, &metadata.object)))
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
    content_length: i64,
    size: i64,
    chunker: Option<signer::StreamingChunker>,
}

/// aws-chunked framing: the body is sent as `aws-chunked` (after an existing Content-Encoding) with its decoded length.
fn set_chunked_headers(metadata: &mut ReqMeta, size: i64) {
    let enc = match metadata.headers.iter().position(|(k, _)| k.eq_ignore_ascii_case("content-encoding")) {
        Some(i) => format!("aws-chunked,{}", metadata.headers.remove(i).1),
        None => "aws-chunked".to_string(),
    };
    metadata.headers.push(("Content-Encoding".to_string(), enc));
    metadata.headers.push(("X-Amz-Decoded-Content-Length".to_string(), size.to_string()));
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
        let chunk = if self.chunker.is_some() { STREAM_CHUNK_SIZE } else { 256 * 1024 };
        let mut buffer = vec![0u8; chunk];
        while total < self.size {
            let want = std::cmp::min(chunk as i64, self.size - total) as usize;
            let got = self.fill(&mut buffer[..want]).await?;
            if got == 0 {
                return Err(report_eof(&self.tx, (self.size, &self.bucket, &self.object), total).await);
            }
            total += got as i64;
            let out = self.frame(&buffer[..got]);
            if self.tx.send(Ok(out)).await.is_err() {
                // Receiver dropped: request finished early (error response).
                return Ok(total);
            }
            if got < want {
                break;
            }
        }
        if total != self.size {
            return Err(report_eof(&self.tx, (self.size, &self.bucket, &self.object), total).await);
        }
        if let Some(c) = self.chunker.as_mut() {
            let _ = self.tx.send(Ok(Bytes::from(c.chunk(&[])))).await;
        }
        Ok(total)
    }

    /// Reads until `dst` is full or the reader ends; a read failure is also reported to the sender.
    async fn fill(&mut self, destination: &mut [u8]) -> Result<usize> {
        let mut got = 0;
        while got < destination.len() {
            match read_some(&mut *self.reader, &mut destination[got..]).await {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) => {
                    let message = e.to_string();
                    let _ = self.tx.send(Err(std::io::Error::new(std::io::ErrorKind::Other, message))).await;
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
async fn report_eof(sender: &tokio::sync::mpsc::Sender<BodyChunk>, (size, bucket, object): (i64, &str, &str), total: i64) -> anyhow::Error {
    let e = err_unexpected_eof(total, size, bucket, object);
    let _ = sender.send(Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, e.message.clone()))).await;
    anyhow::Error::new(e)
}

// ---- error responses --------------------------------------------------------------------

/// A header value as text ("" when absent or not text).
pub(super) fn header_str(headers: &reqwest::header::HeaderMap, key: &str) -> String {
    headers.get(key).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

pub(super) fn resp_to_error(status: u16, headers: &reqwest::header::HeaderMap, body: &[u8], bucket: &str, object: &str) -> ErrorResponse {
    let mut err_resp = ErrorResponse { status_code: status as i32, server: header_str(headers, "server"), ..Default::default() };
    if !fill_from_xml(&mut err_resp, body) {
        fill_from_status(&mut err_resp, status, body, bucket, object);
    }
    apply_error_headers(&mut err_resp, headers);
    err_resp
}

/// Takes the fields of an S3 `<Error>` document; false when the body is not one.
fn fill_from_xml(err_resp: &mut ErrorResponse, body: &[u8]) -> bool {
    let Ok(n) = xml::parse(body) else {
        return false;
    };
    if n.name != "Error" {
        return false;
    }
    err_resp.code = n.text_of("Code");
    err_resp.message = n.text_of("Message");
    err_resp.bucket_name = n.text_of("BucketName");
    err_resp.key = n.text_of("Key");
    err_resp.request_id = n.text_of("RequestId");
    err_resp.host_id = n.text_of("HostId");
    err_resp.region = n.text_of("Region");
    true
}

/// Error of a response without an S3 error document, derived from its HTTP status.
fn fill_from_status(err_resp: &mut ErrorResponse, status: u16, body: &[u8], bucket: &str, object: &str) {
    // (code, message, whether the error names the object key)
    let (code, message, with_key) = match status {
        404 if object == "" => ("NoSuchBucket", "The specified bucket does not exist.", false),
        404 => ("NoSuchKey", "The specified key does not exist.", true),
        403 => ("AccessDenied", "Access Denied.", true),
        409 => ("Conflict", "Bucket not empty.", false),
        412 => ("PreconditionFailed", "At least one of the pre-conditions you specified did not hold", true),
        405 => ("MethodNotAllowed", "The specified method is not allowed against this resource.", true),
        _ => return fill_from_reason(err_resp, status, body, bucket),
    };
    err_resp.code = code.into();
    err_resp.message = message.into();
    err_resp.bucket_name = bucket.to_string();
    if with_key {
        err_resp.key = object.to_string();
    }
}

/// Any other status: the HTTP reason is the code, the (cut) body is the message.
fn fill_from_reason(err_resp: &mut ErrorResponse, status: u16, body: &[u8], bucket: &str) {
    let reason = reqwest::StatusCode::from_u16(status).ok().map(|s| format!("{} {}", status, s.canonical_reason().unwrap_or(""))).unwrap_or_else(|| status.to_string());
    err_resp.message = if body.is_empty() { reason.trim().to_string() } else { cut_body(body) };
    err_resp.code = reason.trim().to_string();
    err_resp.bucket_name = bucket.to_string();
}

/// The body as text, cut to about 1 KiB.
fn cut_body(body: &[u8]) -> String {
    let message = String::from_utf8_lossy(body).to_string();
    if message.len() <= 1024 {
        return message;
    }
    let end = message.char_indices().take_while(|(i, _)| *i < 1024).last().map(|(i, c)| i + c.len_utf8()).unwrap_or(0);
    format!("{}...", &message[..end])
}

/// Fills what the error document left empty from the response headers (and the S3.lite error headers).
fn apply_error_headers(err_resp: &mut ErrorResponse, headers: &reqwest::header::HeaderMap) {
    let code = header_str(headers, "x-minio-error-code");
    if code != "" {
        err_resp.code = code;
    }
    let desc = header_str(headers, "x-minio-error-desc");
    if desc != "" {
        err_resp.message = desc.trim_matches('"').to_string();
    }
    if err_resp.request_id == "" {
        err_resp.request_id = header_str(headers, "x-amz-request-id");
    }
    if err_resp.host_id == "" {
        err_resp.host_id = header_str(headers, "x-amz-id-2");
    }
    if err_resp.region == "" {
        err_resp.region = header_str(headers, "x-amz-bucket-region");
    }
    if err_resp.code == "InvalidRegion" && err_resp.region != "" {
        err_resp.message = format!("Region does not match, expecting region '{}'.", err_resp.region);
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

    pub fn q(mut self, key: &str, v: &str) -> ReqMeta {
        self.query.push((key.to_string(), v.to_string()));
        self
    }

    /// `q` when `cond` holds.
    pub(crate) fn q_if(self, cond: bool, key: &str, v: &str) -> ReqMeta {
        if cond { self.q(key, v) } else { self }
    }

    /// Sets a header (Go `Header.Set`: an earlier value of the same name is replaced; a request with the same header
    /// twice is refused by the S3 servers that parse headers into typed fields, e.g. a second Content-Type).
    pub fn h(mut self, key: &str, v: &str) -> ReqMeta {
        self.headers.retain(|(name, _)| !name.eq_ignore_ascii_case(key));
        self.headers.push((key.to_string(), v.to_string()));
        self
    }

    /// `h` when `cond` holds.
    pub(crate) fn h_if(self, cond: bool, key: &str, v: &str) -> ReqMeta {
        if cond { self.h(key, v) } else { self }
    }

    /// Sets a header to an RFC 3339 time unless the time is the zero time.
    pub(crate) fn h_time(self, key: &str, t: &Timestamp) -> ReqMeta {
        self.h_if(!t.is_zero(), key, &format_rfc3339_nano(t))
    }

    /// Adds the encryption headers of a server side encryption descriptor (no replacement of earlier headers).
    pub(crate) fn with_sse(mut self, sse: &Option<super::pkg::encrypt::ServerSide>) -> ReqMeta {
        if let Some(sse) = sse {
            sse.marshal_to(|k, v| self.headers.push((k.to_string(), v.to_string())));
        }
        self
    }

    /// Sets an XML (or other small) body with its MD5 and SHA256.
    pub(crate) fn xml_body(mut self, body: Vec<u8>) -> ReqMeta {
        self.md5 = s3utils::sum_md5_base64(&body);
        self.sha256 = s3utils::sum_sha256_hex(&body);
        self.body = Bytes::from(body);
        self
    }

    pub(crate) fn header_map(mut self, h: &HashMap<String, Vec<String>>) -> ReqMeta {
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

pub(super) fn is_http_status_retryable(status: u16) -> bool {
    matches!(status, 408 | 429 | 499 | 500 | 502 | 503 | 504 | 520)
}

pub(super) fn is_s3_code_retryable(code: &str) -> bool {
    matches!(
        code,
        "RequestError" | "RequestTimeout" | "Throttling" | "ThrottlingException" | "RequestLimitExceeded" | "RequestThrottled" | "InternalError" | "ExpiredToken" | "ExpiredTokenException" | "SlowDown"
    )
}

pub(super) fn is_request_error_retryable(err: &anyhow::Error) -> bool {
    let message = format!("{err:#}").to_lowercase();
    if message.contains("context canceled") || message.contains("deadline exceeded") {
        return false;
    }
    if to_error_response(err).code != "" {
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
    message.contains("connection closed") || message.contains("connection reset") || message.contains("unexpected eof") || message.contains("broken pipe") || message.contains("timed out") || message.contains("tls handshake timeout")
}

/// Exponential back-off with jitter: unit 200ms, cap 1s.
pub(super) async fn retry_sleep(attempt: i32) {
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

pub(super) fn percent_decode(text: &str) -> String {
    percent_encoding::percent_decode_str(text).decode_utf8_lossy().to_string()
}

pub(super) fn err_unexpected_eof(total_read: i64, total_size: i64, bucket_name: &str, object_name: &str) -> ErrorResponse {
    ErrorResponse {
        status_code: 400,
        code: "UnexpectedEOF".to_string(),
        message: format!("Data read {total_read} is not equal to the size {total_size} of the input Reader."),
        bucket_name: bucket_name.to_string(),
        key: object_name.to_string(),
        ..Default::default()
    }
}

pub(super) fn err_invalid_argument(msg: &str) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { status_code: 400, code: "InvalidArgument".to_string(), message: msg.to_string(), request_id: "s3.lite".to_string(), ..Default::default() })
}

pub(super) fn err_invalid_bucket_name(msg: &str) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { status_code: 400, code: "InvalidBucketName".to_string(), message: msg.to_string(), request_id: "s3.lite".to_string(), ..Default::default() })
}

pub(super) fn err_invalid_object_name(msg: &str) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { status_code: 404, code: "NoSuchKey".to_string(), message: msg.to_string(), request_id: "s3.lite".to_string(), ..Default::default() })
}

pub(super) fn check_bucket(bucket: &str) -> Result<()> {
    s3utils::check_valid_bucket_name(bucket).map_err(|e| err_invalid_bucket_name(&e.to_string()))
}

pub(super) fn check_object(object: &str) -> Result<()> {
    s3utils::check_valid_object_name(object).map_err(|e| err_invalid_object_name(&e.to_string()))
}

pub(super) fn trim_etag(etag: &str) -> String {
    etag.trim_matches('"').to_string()
}

pub(super) fn parse_http_time(text: &str) -> Option<Timestamp> {
    let text = text.trim();
    if text == "" {
        return None;
    }
    if let Ok(t) = DateTime::parse_from_rfc2822(text) {
        return Some(Timestamp(t.with_timezone(&Utc)));
    }
    if let Ok(t) = chrono::NaiveDateTime::parse_from_str(text, "%A, %d-%b-%y %H:%M:%S GMT") {
        return Some(Timestamp(DateTime::<Utc>::from_naive_utc_and_offset(t, Utc)));
    }
    if let Ok(t) = chrono::NaiveDateTime::parse_from_str(text, "%a %b %e %H:%M:%S %Y") {
        return Some(Timestamp(DateTime::<Utc>::from_naive_utc_and_offset(t, Utc)));
    }
    parse_iso_time(text)
}

pub(super) fn parse_iso_time(text: &str) -> Option<Timestamp> {
    DateTime::parse_from_rfc3339(text.trim()).ok().map(|t| Timestamp(t.with_timezone(&Utc)))
}

pub(super) fn go_time0() -> Timestamp {
    Timestamp::default()
}

pub(super) fn format_http_time(t: &Timestamp) -> String {
    t.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

pub(super) fn format_rfc3339_nano(t: &Timestamp) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
}

/// Builds the ObjectInfo of a HEAD / GET response (S3 client ToObjectInfo).
pub(super) fn to_object_info(bucket_name: &str, object_name: &str, headers: &reqwest::header::HeaderMap) -> Result<ObjectInfo> {
    let mk_err = |message: String| header_error(bucket_name, object_name, headers, message);
    let cl = header_str(headers, "content-length");
    let size = if cl == "" { -1 } else { cl.parse::<i64>().map_err(|e| mk_err(format!("Content-Length is not an integer, failed with {e}")))? };
    let lm = header_str(headers, "last-modified");
    let mtime = if lm == "" {
        go_time0()
    } else {
        parse_http_time(&lm).ok_or_else(|| mk_err(format!("Last-Modified time format is invalid, failed with parsing time {lm:?}")))?
    };
    let mut oi = ObjectInfo {
        e_tag: trim_etag(&header_str(headers, "etag")),
        key: object_name.to_string(),
        size: size,
        last_modified: mtime,
        content_type: header_str(headers, "content-type").trim().to_string(),
        expires: parse_http_time(&header_str(headers, "expires")).unwrap_or_else(go_time0),
        version_id: header_str(headers, "x-amz-version-id"),
        is_delete_marker: header_str(headers, "x-amz-delete-marker") == "true",
        ..Default::default()
    };
    apply_metadata_headers(&mut oi, headers);
    apply_checksum_headers(&mut oi, headers);
    Ok(oi)
}

/// The InternalError of a HEAD / GET response whose headers cannot be understood.
fn header_error(bucket_name: &str, object_name: &str, headers: &reqwest::header::HeaderMap, msg: String) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse {
        status_code: 0,
        code: "InternalError".to_string(),
        message: msg,
        bucket_name: bucket_name.to_string(),
        key: object_name.to_string(),
        request_id: header_str(headers, "x-amz-request-id"),
        host_id: header_str(headers, "x-amz-id-2"),
        region: header_str(headers, "x-amz-bucket-region"),
        ..Default::default()
    })
}

/// Replication, storage class, expiration, restore, tags and (user) metadata of the object.
fn apply_metadata_headers(oi: &mut ObjectInfo, headers: &reqwest::header::HeaderMap) {
    let (metadata, user_metadata) = collect_metadata(headers);
    oi.replication_status = header_str(headers, "x-amz-replication-status");
    oi.replication_ready = header_str(headers, "x-minio-replication-ready") == "true";
    oi.storage_class = header_str(headers, "x-amz-storage-class");
    let (exp_time, rule_id) = amz_expiration_to_expiry_date_rule_id(&header_str(headers, "x-amz-expiration"));
    oi.expiration = exp_time;
    oi.expiration_rule_id = rule_id;
    oi.metadata = metadata;
    oi.user_metadata = user_metadata;
    oi.user_tags = match header_str(headers, "x-amz-tagging") {
        s if s != "" => super::pkg::tags::parse_object_tags(&s).map(|t| t.to_map()).unwrap_or_default(),
        _ => HashMap::new(),
    };
    oi.user_tag_count = header_str(headers, "x-amz-tagging-count").parse::<i32>().unwrap_or(0);
    oi.restore = parse_restore(&header_str(headers, "x-amz-restore"));
}

fn apply_checksum_headers(oi: &mut ObjectInfo, headers: &reqwest::header::HeaderMap) {
    oi.checksum_crc32 = header_str(headers, "x-amz-checksum-crc32");
    oi.checksum_crc32_c = header_str(headers, "x-amz-checksum-crc32c");
    oi.checksum_sha1 = header_str(headers, "x-amz-checksum-sha1");
    oi.checksum_sha256 = header_str(headers, "x-amz-checksum-sha256");
    oi.checksum_crc64_nvme = header_str(headers, "x-amz-checksum-crc64nvme");
    oi.checksum_mode = header_str(headers, "x-amz-checksum-type");
}

/// Metadata: standard + amz + s3.lite headers (canonical keys), and the user metadata of `x-amz-meta-*`.
fn collect_metadata(headers: &reqwest::header::HeaderMap) -> (HashMap<String, Vec<String>>, HashMap<String, String>) {
    let mut metadata: HashMap<String, Vec<String>> = HashMap::new();
    let mut user_metadata: HashMap<String, String> = HashMap::new();
    for (k, v) in headers.iter() {
        let lk = k.as_str().to_lowercase();
        let ck = canonical_header_key(&lk);
        let value = v.to_str().unwrap_or("").to_string();
        if is_kept_header(&lk) {
            metadata.entry(ck.clone()).or_default().push(value.clone());
        }
        if lk.starts_with("x-amz-meta-") {
            user_metadata.entry(ck["X-Amz-Meta-".len()..].to_string()).or_insert(value);
        }
    }
    (metadata, user_metadata)
}

fn is_kept_header(lk: &str) -> bool {
    lk.starts_with("x-amz-")
        || lk.starts_with("x-minio-")
        || matches!(lk, "content-type" | "cache-control" | "content-encoding" | "content-disposition" | "content-language" | "expires" | "etag" | "last-modified" | "content-length" | "accept-ranges" | "content-range")
}

pub(super) fn canonical_header_key(lk: &str) -> String {
    let mut out = String::with_capacity(lk.len());
    let mut upper = true;
    for c in lk.chars() {
        out.push(if upper { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() });
        upper = c == '-';
    }
    out
}

/// x-amz-expiration: `expiry-date="Fri, 21 Dec 2012 00:00:00 GMT", rule-id="..."`
fn amz_expiration_to_expiry_date_rule_id(text: &str) -> (Timestamp, String) {
    let mut date = go_time0();
    let mut rule = String::new();
    if text == "" {
        return (date, rule);
    }
    if let Some(i) = text.find("expiry-date=\"") {
        let rest = &text[i + "expiry-date=\"".len()..];
        if let Some(j) = rest.find('"')
            && let Some(t) = parse_http_time(&rest[..j]) {
                date = t;
            }
    }
    if let Some(i) = text.find("rule-id=\"") {
        let rest = &text[i + "rule-id=\"".len()..];
        if let Some(j) = rest.find('"') {
            rule = rest[..j].to_string();
        }
    }
    (date, rule)
}

/// x-amz-restore: `ongoing-request="false", expiry-date="Fri, 21 Dec 2012 00:00:00 GMT"`
fn parse_restore(text: &str) -> Option<RestoreInfo> {
    if text == "" {
        return None;
    }
    let ongoing = text.contains("ongoing-request=\"true\"");
    let mut expiry = go_time0();
    if let Some(i) = text.find("expiry-date=\"") {
        let rest = &text[i + "expiry-date=\"".len()..];
        if let Some(j) = rest.find('"')
            && let Some(t) = parse_http_time(&rest[..j]) {
                expiry = t;
            }
    }
    Some(RestoreInfo { ongoing_restore: ongoing, expiry_time: expiry })
}

pub(super) fn header_map_of(headers: &reqwest::header::HeaderMap) -> Header {
    let mut out = Header::default();
    for (k, v) in headers.iter() {
        out.add_entry(canonical_header_key(k.as_str()), v.to_str().unwrap_or(""));
    }
    out
}

/// Reads up to `buf.len()` bytes; `Ok(0)` means end of stream (Go's io.EOF is folded in).
pub(super) async fn read_some<R: tokio::io::AsyncRead + Unpin + Send + ?Sized>(reader: &mut R, buffer: &mut [u8]) -> Result<usize> {
    if buffer.is_empty() {
        return Ok(0);
    }
    match tokio::io::AsyncReadExt::read(reader, buffer).await {
        Ok(n) => Ok(n),
        Err(e) => {
            let e = anyhow::Error::from(e);
            if super::base::is_eof(&e) { Ok(0) } else { Err(e) }
        }
    }
}
