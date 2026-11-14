//! Request machinery of the S3 client: URL building, signing, sending, retry timer,
//! error response decoding and bucket location (region) discovery.
//!
//! Mirrors `api.go` (`newRequest`, `executeMethod`, `makeTargetURL`), `retry.go`,
//! `api-error-response.go` and `bucket-cache.go` of S3 client v7.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::base::*;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use crate::vendor::io::Reader as IoReader;

use super::pkg::credentials::{self, Credentials, SignatureType, Value};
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
// Process wide TLS knobs (Go: the `Transport` of `s3c.Options`).

static TLS_ROOTS: once_cell::sync::Lazy<parking_lot::RwLock<Vec<Vec<u8>>>> = once_cell::sync::Lazy::new(|| parking_lot::RwLock::new(Vec::new()));
static TLS_INSECURE: AtomicBool = AtomicBool::new(false);

/// SetRootCAs sets additional trusted root certificates (DER) used by clients created afterwards.
pub fn SetRootCAs(der: Vec<Vec<u8>>) {
    *TLS_ROOTS.write() = der;
}

/// SetInsecureSkipVerify disables TLS verification for clients created afterwards.
pub fn SetInsecureSkipVerify(insecure: bool) {
    TLS_INSECURE.store(insecure, Ordering::SeqCst);
}

pub(super) fn newHTTPClient(secure: bool) -> Result<reqwest::Client> {
    newHTTPClientBuilder(secure)?.build().map_err(anyhow::Error::new)
}

/// Same HTTP stack with an overall request timeout (credential providers).
pub(super) fn newHTTPClientWithTimeout(secure: bool, timeout: Duration) -> Result<reqwest::Client> {
    newHTTPClientBuilder(secure)?.timeout(timeout).build().map_err(anyhow::Error::new)
}

fn newHTTPClientBuilder(secure: bool) -> Result<reqwest::ClientBuilder> {
    let mut b = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(30))
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(16);
    if secure {
        for der in TLS_ROOTS.read().iter() {
            if let Ok(c) = reqwest::Certificate::from_der(der) {
                b = b.add_root_certificate(c);
            }
        }
        if TLS_INSECURE.load(Ordering::SeqCst) {
            b = b.danger_accept_invalid_certs(true);
        }
    }
    Ok(b)
}

// ---------------------------------------------------------------------------------------------

pub(super) struct ClientInner {
    pub endpointURL: URL,
    pub opts: ClientOptions,
    pub appName: Mutex<String>,
    pub appVersion: Mutex<String>,
    pub http: Mutex<reqwest::Client>,
    pub bucketLoc: Mutex<HashMap<String, String>>,
    pub healthStatus: AtomicI32,
    pub hcStop: Mutex<Option<Arc<AtomicBool>>>,
}

impl ClientInner {
    pub fn new(endpointURL: URL, opts: ClientOptions) -> Result<ClientInner> {
        let secure = endpointURL.Scheme == "https";
        Ok(ClientInner {
            endpointURL,
            opts,
            appName: Mutex::new(String::new()),
            appVersion: Mutex::new(String::new()),
            http: Mutex::new(newHTTPClient(secure)?),
            bucketLoc: Mutex::new(HashMap::new()),
            healthStatus: AtomicI32::new(healthUnknown),
            hcStop: Mutex::new(None),
        })
    }

    pub fn secure(&self) -> bool {
        self.endpointURL.Scheme == "https"
    }

    pub fn maxRetries(&self) -> i32 {
        if self.opts.MaxRetries > 0 {
            self.opts.MaxRetries
        } else {
            MaxRetry.load(Ordering::SeqCst).max(1)
        }
    }

    pub fn userAgent(&self) -> String {
        let mut ua = format!("s3.lite ({}; {}) s3client/v{}", std::env::consts::OS, std::env::consts::ARCH, libraryVersion);
        let (n, v) = (self.appName.lock().clone(), self.appVersion.lock().clone());
        if n != "" && v != "" {
            ua.push_str(&format!(" {}/{}", n, v));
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
            return (host, format!("{}/", base));
        }
        let virtualStyle = match self.opts.BucketLookup {
            BucketLookupDNS => true,
            BucketLookupPath => false,
            _ => s3utils::IsVirtualHostSupported(self.secure(), &host, bucket),
        };
        let obj = signer::encodePath(object);
        if virtualStyle {
            (format!("{}.{}", bucket, host), format!("{}/{}", base, obj))
        } else {
            (host, format!("{}/{}/{}", base, bucket, obj))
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

    /// Builds and signs a request. Returns (url, headers to send).
    pub fn prepare(&self, method: &str, meta: &ReqMeta, region: &str, creds: &Value, payloadHash: &str) -> (String, Vec<(String, String)>) {
        let (host, path) = self.target(&meta.bucket, &meta.object);
        let mut req = SignRequest {
            method: method.to_string(),
            host: self.hostHeader(&host),
            path: path.clone(),
            query: meta.query.clone(),
            headers: Vec::new(),
        };
        req.headers.push(("User-Agent".to_string(), self.userAgent()));
        for (k, v) in meta.headers.iter() {
            req.headers.push((k.clone(), v.clone()));
        }
        if meta.md5 != "" {
            req.set_header("Content-Md5", &meta.md5);
        }
        let now = crate::domain::kernel::gotime::Now();
        let signerType = creds.SignerType;
        let anonymous = creds.AccessKeyID == "" || creds.SecretAccessKey == "" || signerType.IsAnonymous();
        if !anonymous {
            if signerType.IsV2() {
                let resource = if host != self.endpointURL.Host { format!("/{}{}", meta.bucket, path) } else { path.clone() };
                signer::SignV2(&mut req, &resource, &creds.AccessKeyID, &creds.SecretAccessKey, now);
                if creds.SessionToken != "" {
                    req.set_header("X-Amz-Security-Token", &creds.SessionToken);
                }
            } else {
                req.set_header("X-Amz-Content-Sha256", payloadHash);
                signer::SignV4(&mut req, &creds.AccessKeyID, &creds.SecretAccessKey, &creds.SessionToken, region, payloadHash, now);
            }
        }
        (self.makeURL(&host, &path, &meta.query), req.headers)
    }

    pub fn makeURL(&self, host: &str, path: &str, query: &[(String, String)]) -> String {
        let mut u = format!("{}://{}{}", self.endpointURL.Scheme, host, path);
        if !query.is_empty() {
            u.push('?');
            u.push_str(&signer::canonicalQuery(query));
        }
        u
    }

    /// Presign a request; returns the resulting URL.
    pub fn presign(&self, method: &str, meta: &ReqMeta, region: &str, creds: &Value, expires: i64) -> URL {
        let (host, path) = self.target(&meta.bucket, &meta.object);
        let mut req = SignRequest {
            method: method.to_string(),
            host: self.hostHeader(&host),
            path: path.clone(),
            query: meta.query.clone(),
            headers: meta.headers.clone(),
        };
        let anonymous = creds.AccessKeyID == "" || creds.SecretAccessKey == "" || creds.SignerType.IsAnonymous();
        let query = if anonymous {
            meta.query.clone()
        } else if creds.SignerType.IsV2() {
            let mut r = req.clone();
            if creds.SessionToken != "" {
                r.query.push(("X-Amz-Security-Token".into(), creds.SessionToken.clone()));
            }
            let resource = if host != self.endpointURL.Host { format!("/{}{}", meta.bucket, path) } else { path.clone() };
            signer::PreSignV2(&r, &resource, &creds.AccessKeyID, &creds.SecretAccessKey, crate::domain::kernel::gotime::Now().timestamp() + expires)
        } else {
            signer::PreSignV4(&req, &creds.AccessKeyID, &creds.SecretAccessKey, &creds.SessionToken, region, expires, crate::domain::kernel::gotime::Now())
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
    pub async fn bucketRegion(&self, bucket: &str) -> Result<String> {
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
    pub fn bucketRegionCached(&self, bucket: &str) -> String {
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
        let (url, headers) = self.prepare("GET", &meta, defaultRegion, &creds, signer::emptySHA256);
        let resp = self.send("GET", &url, &headers, Bytes::new()).await?;
        let status = resp.status().as_u16();
        let h = resp.headers().clone();
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        if status != 200 {
            return Err(anyhow::Error::new(self.respToError(status, &h, &body, bucket, "")));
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

    pub fn requestBuilder(&self, method: &str, url: &str, headers: &[(String, String)]) -> Result<reqwest::RequestBuilder> {
        let m = reqwest::Method::from_bytes(method.as_bytes())?;
        if std::env::var_os("S3LITE_S3CLIENT_TRACE").is_some() {
            eprintln!("s3client> {} {}", method, url);
            for (k, v) in headers {
                eprintln!("s3client>   {}: {}", k, v);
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
        match rb.send().await {
            Ok(r) => Ok(r),
            Err(e) => {
                let e = anyhow::Error::new(e);
                if IsNetworkOrHostDown(&e, false) {
                    self.markOffline();
                }
                Err(e)
            }
        }
    }

    /// executeMethod for buffered requests: signs, sends, retries and converts error responses.
    pub async fn execute(&self, method: &str, meta: ReqMeta) -> Result<reqwest::Response> {
        let maxRetries = self.maxRetries();
        let mut attempt = 0;
        let mut lastErr: Option<anyhow::Error> = None;
        loop {
            if attempt > 0 {
                retrySleep(attempt).await;
            }
            attempt += 1;
            if attempt > maxRetries {
                return Err(lastErr.unwrap_or_else(|| anyhow!("retries exhausted")));
            }
            let region = if meta.location != "" {
                meta.location.clone()
            } else {
                self.bucketRegion(&meta.bucket).await?
            };
            let creds = self.opts.Creds.Get()?;
            let payloadHash = if meta.sha256 != "" {
                meta.sha256.clone()
            } else if (self.secure() || meta.unsigned) && !meta.body.is_empty() {
                signer::unsignedPayload.to_string()
            } else {
                hex::encode(signer::sum256(&meta.body))
            };
            let (url, headers) = self.prepare(method, &meta, &region, &creds, &payloadHash);
            let resp = match self.send(method, &url, &headers, meta.body.clone()).await {
                Ok(r) => r,
                Err(e) => {
                    if isRequestErrorRetryable(&e) {
                        lastErr = Some(e);
                        continue;
                    }
                    return Err(e);
                }
            };
            let status = resp.status().as_u16();
            if (200..300).contains(&status) {
                return Ok(resp);
            }
            let h = resp.headers().clone();
            let body = resp.bytes().await.unwrap_or_default();
            let errResp = self.respToError(status, &h, &body, &meta.bucket, &meta.object);
            // Region mismatch: remember the right region and retry.
            if (errResp.Code == "InvalidRegion" || errResp.Code == "AuthorizationHeaderMalformed") && errResp.Region != "" && meta.location == "" && self.opts.Region == "" {
                let changed = self.bucketLoc.lock().insert(meta.bucket.clone(), errResp.Region.clone()).map(|o| o != errResp.Region).unwrap_or(true);
                if changed {
                    lastErr = Some(anyhow::Error::new(errResp));
                    attempt -= 1;
                    continue;
                }
            }
            if errResp.Code == "ExpiredToken" || errResp.Code == "ExpiredTokenException" {
                self.opts.Creds.Expire();
            }
            if isS3CodeRetryable(&errResp.Code) || isHTTPStatusRetryable(status) {
                lastErr = Some(anyhow::Error::new(errResp));
                continue;
            }
            return Err(anyhow::Error::new(errResp));
        }
    }

    /// Streaming PUT (single attempt, no retry): sends `size` bytes read from `reader`.
    pub async fn executeStream<R: IoReader>(&self, meta: ReqMeta, reader: &mut R, size: i64) -> Result<reqwest::Response> {
        let region = if meta.location != "" { meta.location.clone() } else { self.bucketRegion(&meta.bucket).await? };
        let creds = self.opts.Creds.Get()?;
        let anonymous = creds.AccessKeyID == "" || creds.SecretAccessKey == "" || creds.SignerType.IsAnonymous();
        let useChunked = !anonymous && creds.SignerType.IsV4() && !self.secure() && meta.sha256 == "" && !meta.unsigned;
        let now = crate::domain::kernel::gotime::Now();
        let mut meta = meta;
        let payloadHash;
        let (url, headers, contentLength);
        if useChunked {
            // aws-chunked framing with a signature chain.
            let enc = match meta.headers.iter().position(|(k, _)| k.eq_ignore_ascii_case("content-encoding")) {
                Some(i) => {
                    let old = meta.headers.remove(i).1;
                    format!("aws-chunked,{}", old)
                }
                None => "aws-chunked".to_string(),
            };
            meta.headers.push(("Content-Encoding".to_string(), enc));
            meta.headers.push(("X-Amz-Decoded-Content-Length".to_string(), size.to_string()));
            let (host, path) = self.target(&meta.bucket, &meta.object);
            let mut req = SignRequest { method: "PUT".into(), host: self.hostHeader(&host), path: path.clone(), query: meta.query.clone(), headers: Vec::new() };
            req.headers.push(("User-Agent".into(), self.userAgent()));
            for (k, v) in meta.headers.iter() {
                req.headers.push((k.clone(), v.clone()));
            }
            let seed = signer::StreamingSignV4(&mut req, &creds.AccessKeyID, &creds.SecretAccessKey, &creds.SessionToken, &region, now);
            url = self.makeURL(&host, &path, &meta.query);
            headers = req.headers;
            contentLength = signer::StreamingSize(size, streamChunkSize as i64);
            let chunker = signer::StreamingChunker::new(&creds.SecretAccessKey, &region, now, &seed);
            return self.pumpAndSend(&url, &headers, contentLength, reader, size, Some(chunker), &meta).await;
        }
        payloadHash = if meta.sha256 != "" { meta.sha256.clone() } else { signer::unsignedPayload.to_string() };
        let (u, h) = self.prepare("PUT", &meta, &region, &creds, &payloadHash);
        self.pumpAndSend(&u, &h, size, reader, size, None, &meta).await
    }

    async fn pumpAndSend<R: IoReader>(&self, url: &str, headers: &[(String, String)], contentLength: i64, reader: &mut R, size: i64, mut chunker: Option<signer::StreamingChunker>, meta: &ReqMeta) -> Result<reqwest::Response> {
        let (tx, rx) = tokio::sync::mpsc::channel::<std::result::Result<Bytes, std::io::Error>>(4);
        let stream = futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|v| (v, rx)) });
        let mut rb = self.requestBuilder("PUT", url, headers)?;
        rb = rb.header("Content-Length", contentLength.to_string()).body(reqwest::Body::wrap_stream(SyncStream(std::sync::Mutex::new(Box::pin(stream)))));
        let bucket = meta.bucket.clone();
        let object = meta.object.clone();
        let pump = async move {
            let mut total: i64 = 0;
            let chunk = if chunker.is_some() { streamChunkSize } else { 256 * 1024 };
            let mut buf = vec![0u8; chunk];
            while total < size {
                let want = std::cmp::min(chunk as i64, size - total) as usize;
                let mut got = 0;
                while got < want {
                    match readSome(&mut *reader, &mut buf[got..want]).await {
                        Ok(0) => break,
                        Ok(n) => got += n,
                        Err(e) => {
                            let msg = e.to_string();
                            let _ = tx.send(Err(std::io::Error::new(std::io::ErrorKind::Other, msg))).await;
                            return Err(e);
                        }
                    }
                }
                if got == 0 {
                    let e = ErrUnexpectedEOF(total, size, &bucket, &object);
                    let _ = tx.send(Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, e.Message.clone()))).await;
                    return Err(anyhow::Error::new(e));
                }
                total += got as i64;
                let out = match chunker.as_mut() {
                    Some(c) => Bytes::from(c.chunk(&buf[..got])),
                    None => Bytes::copy_from_slice(&buf[..got]),
                };
                if tx.send(Ok(out)).await.is_err() {
                    // Receiver dropped: request finished early (error response).
                    return Ok(total);
                }
                if got < want {
                    break;
                }
            }
            if total != size {
                let e = ErrUnexpectedEOF(total, size, &bucket, &object);
                let _ = tx.send(Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, e.Message.clone()))).await;
                return Err(anyhow::Error::new(e));
            }
            if let Some(c) = chunker.as_mut() {
                let _ = tx.send(Ok(Bytes::from(c.chunk(&[])))).await;
            }
            drop(tx);
            Ok(total)
        };
        let (sent, pumped) = futures::future::join(self.dispatch(rb), pump).await;
        if let Err(pe) = pumped {
            return Err(pe);
        }
        let resp = sent?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(resp);
        }
        let h = resp.headers().clone();
        let body = resp.bytes().await.unwrap_or_default();
        Err(anyhow::Error::new(self.respToError(status, &h, &body, &meta.bucket, &meta.object)))
    }

    // ---- error responses --------------------------------------------------------------------

    pub fn respToError(&self, status: u16, h: &reqwest::header::HeaderMap, body: &[u8], bucket: &str, object: &str) -> ErrorResponse {
        let hv = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let mut errResp = ErrorResponse { StatusCode: status as i32, Server: hv("server"), ..Default::default() };
        let parsed = match xml::parse(body) {
            Ok(n) if n.name == "Error" => {
                errResp.Code = n.text_of("Code");
                errResp.Message = n.text_of("Message");
                errResp.BucketName = n.text_of("BucketName");
                errResp.Key = n.text_of("Key");
                errResp.RequestID = n.text_of("RequestId");
                errResp.HostID = n.text_of("HostId");
                errResp.Region = n.text_of("Region");
                true
            }
            _ => false,
        };
        if !parsed {
            match status {
                404 => {
                    if object == "" {
                        errResp.Code = "NoSuchBucket".into();
                        errResp.Message = "The specified bucket does not exist.".into();
                        errResp.BucketName = bucket.to_string();
                    } else {
                        errResp.Code = "NoSuchKey".into();
                        errResp.Message = "The specified key does not exist.".into();
                        errResp.BucketName = bucket.to_string();
                        errResp.Key = object.to_string();
                    }
                }
                403 => {
                    errResp.Code = "AccessDenied".into();
                    errResp.Message = "Access Denied.".into();
                    errResp.BucketName = bucket.to_string();
                    errResp.Key = object.to_string();
                }
                409 => {
                    errResp.Code = "Conflict".into();
                    errResp.Message = "Bucket not empty.".into();
                    errResp.BucketName = bucket.to_string();
                }
                412 => {
                    errResp.Code = "PreconditionFailed".into();
                    errResp.Message = "At least one of the pre-conditions you specified did not hold".into();
                    errResp.BucketName = bucket.to_string();
                    errResp.Key = object.to_string();
                }
                405 => {
                    errResp.Code = "MethodNotAllowed".into();
                    errResp.Message = "The specified method is not allowed against this resource.".into();
                    errResp.BucketName = bucket.to_string();
                    errResp.Key = object.to_string();
                }
                _ => {
                    let reason = reqwest::StatusCode::from_u16(status).ok().map(|s| format!("{} {}", status, s.canonical_reason().unwrap_or(""))).unwrap_or_else(|| status.to_string());
                    let mut msg = reason.trim().to_string();
                    if !body.is_empty() {
                        msg = String::from_utf8_lossy(body).to_string();
                        if msg.len() > 1024 {
                            msg = format!("{}...", &msg[..msg.char_indices().take_while(|(i, _)| *i < 1024).last().map(|(i, c)| i + c.len_utf8()).unwrap_or(0)]);
                        }
                    }
                    errResp.Code = reason.trim().to_string();
                    errResp.Message = msg;
                    errResp.BucketName = bucket.to_string();
                }
            }
        }
        let code = hv("x-minio-error-code");
        if code != "" {
            errResp.Code = code;
        }
        let desc = hv("x-minio-error-desc");
        if desc != "" {
            errResp.Message = desc.trim_matches('"').to_string();
        }
        if errResp.RequestID == "" {
            errResp.RequestID = hv("x-amz-request-id");
        }
        if errResp.HostID == "" {
            errResp.HostID = hv("x-amz-id-2");
        }
        if errResp.Region == "" {
            errResp.Region = hv("x-amz-bucket-region");
        }
        if errResp.Code == "InvalidRegion" && errResp.Region != "" {
            errResp.Message = format!("Region does not match, expecting region '{}'.", errResp.Region);
        }
        errResp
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

    pub fn h(mut self, k: &str, v: &str) -> ReqMeta {
        self.headers.push((k.to_string(), v.to_string()));
        self
    }

    /// Sets an XML (or other small) body with its MD5 and SHA256.
    pub fn xmlBody(mut self, body: Vec<u8>) -> ReqMeta {
        self.md5 = s3utils::SumMD5Base64(&body);
        self.sha256 = s3utils::SumSHA256Hex(&body);
        self.body = Bytes::from(body);
        self
    }

    pub fn headerMap(mut self, h: &HashMap<String, Vec<String>>) -> ReqMeta {
        let mut keys: Vec<&String> = h.keys().collect();
        keys.sort();
        for k in keys {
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
    let msg = format!("{:#}", err).to_lowercase();
    if msg.contains("context canceled") || msg.contains("deadline exceeded") {
        return false;
    }
    if ToErrorResponse(err).Code != "" {
        return false;
    }
    for cause in err.chain() {
        if let Some(re) = cause.downcast_ref::<reqwest::Error>() {
            if re.is_timeout() {
                return true;
            }
            if re.is_builder() {
                return false;
            }
        }
        if let Some(ioe) = cause.downcast_ref::<std::io::Error>() {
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
    use rand::Rng;
    let unit = Duration::from_millis(200);
    let cap = Duration::from_secs(1);
    let exp = std::cmp::min(attempt.saturating_sub(1), 10) as u32;
    let mut sleep = unit.saturating_mul(1u32 << exp);
    if sleep > cap {
        sleep = cap;
    }
    let jitter: f64 = rand::thread_rng().gen_range(0.0..1.0);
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
        Message: format!("Data read {} is not equal to the size {} of the input Reader.", totalRead, totalSize),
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

pub(super) fn parseHTTPTime(s: &str) -> Option<crate::domain::kernel::gotime::Time> {
    let s = s.trim();
    if s == "" {
        return None;
    }
    if let Ok(t) = DateTime::parse_from_rfc2822(s) {
        return Some(crate::domain::kernel::gotime::Time(t.with_timezone(&Utc)));
    }
    if let Ok(t) = chrono::NaiveDateTime::parse_from_str(s, "%A, %d-%b-%y %H:%M:%S GMT") {
        return Some(crate::domain::kernel::gotime::Time(DateTime::<Utc>::from_naive_utc_and_offset(t, Utc)));
    }
    if let Ok(t) = chrono::NaiveDateTime::parse_from_str(s, "%a %b %e %H:%M:%S %Y") {
        return Some(crate::domain::kernel::gotime::Time(DateTime::<Utc>::from_naive_utc_and_offset(t, Utc)));
    }
    parseISOTime(s)
}

pub(super) fn parseISOTime(s: &str) -> Option<crate::domain::kernel::gotime::Time> {
    DateTime::parse_from_rfc3339(s.trim()).ok().map(|t| crate::domain::kernel::gotime::Time(t.with_timezone(&Utc)))
}

pub(super) fn goTime0() -> crate::domain::kernel::gotime::Time {
    crate::domain::kernel::gotime::Time::default()
}

pub(super) fn formatHTTPTime(t: &crate::domain::kernel::gotime::Time) -> String {
    t.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

pub(super) fn formatRFC3339Nano(t: &crate::domain::kernel::gotime::Time) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
}

/// Builds the ObjectInfo of a HEAD / GET response (S3 client ToObjectInfo).
pub(super) fn toObjectInfo(bucketName: &str, objectName: &str, h: &reqwest::header::HeaderMap) -> Result<ObjectInfo> {
    let hv = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let mkErr = |msg: String| {
        anyhow::Error::new(ErrorResponse {
            StatusCode: 0,
            Code: "InternalError".to_string(),
            Message: msg,
            BucketName: bucketName.to_string(),
            Key: objectName.to_string(),
            RequestID: hv("x-amz-request-id"),
            HostID: hv("x-amz-id-2"),
            Region: hv("x-amz-bucket-region"),
            ..Default::default()
        })
    };
    let etag = trimEtag(&hv("etag"));
    let mut size: i64 = -1;
    let cl = hv("content-length");
    if cl != "" {
        size = cl.parse::<i64>().map_err(|e| mkErr(format!("Content-Length is not an integer, failed with {}", e)))?;
    }
    let lm = hv("last-modified");
    let mtime = if lm == "" {
        goTime0()
    } else {
        parseHTTPTime(&lm).ok_or_else(|| mkErr(format!("Last-Modified time format is invalid, failed with parsing time {:?}", lm)))?
    };
    let contentType = hv("content-type").trim().to_string();
    let expires = parseHTTPTime(&hv("expires")).unwrap_or_else(goTime0);

    // metadata: standard + amz + s3.lite headers (canonical keys).
    let mut metadata: HashMap<String, Vec<String>> = HashMap::new();
    let mut userMetadata: HashMap<String, String> = HashMap::new();
    for (k, v) in h.iter() {
        let lk = k.as_str().to_lowercase();
        let ck = canonicalHeaderKey(&lk);
        let val = v.to_str().unwrap_or("").to_string();
        let keep = lk.starts_with("x-amz-") || lk.starts_with("x-minio-") || matches!(lk.as_str(), "content-type" | "cache-control" | "content-encoding" | "content-disposition" | "content-language" | "expires" | "etag" | "last-modified" | "content-length" | "accept-ranges" | "content-range");
        if keep {
            metadata.entry(ck.clone()).or_default().push(val.clone());
        }
        if let Some(rest) = lk.strip_prefix("x-amz-meta-") {
            let name = &ck["X-Amz-Meta-".len()..];
            userMetadata.entry(name.to_string()).or_insert(val.clone());
        }
    }
    let userTags = match hv("x-amz-tagging") {
        s if s != "" => super::pkg::tags::ParseObjectTags(&s).map(|t| t.ToMap()).unwrap_or_default(),
        _ => HashMap::new(),
    };
    let tagCount = hv("x-amz-tagging-count").parse::<i32>().unwrap_or(0);
    let (expTime, ruleID) = amzExpirationToExpiryDateRuleID(&hv("x-amz-expiration"));
    let restore = parseRestore(&hv("x-amz-restore"));
    Ok(ObjectInfo {
        ETag: etag,
        Key: objectName.to_string(),
        Size: size,
        LastModified: mtime,
        ContentType: contentType,
        Expires: expires,
        VersionID: hv("x-amz-version-id"),
        IsDeleteMarker: hv("x-amz-delete-marker") == "true",
        ReplicationStatus: hv("x-amz-replication-status"),
        ReplicationReady: hv("x-minio-replication-ready") == "true",
        StorageClass: hv("x-amz-storage-class"),
        Expiration: expTime,
        ExpirationRuleID: ruleID,
        Metadata: metadata,
        UserMetadata: userMetadata,
        UserTags: userTags,
        UserTagCount: tagCount,
        Restore: restore,
        ChecksumCRC32: hv("x-amz-checksum-crc32"),
        ChecksumCRC32C: hv("x-amz-checksum-crc32c"),
        ChecksumSHA1: hv("x-amz-checksum-sha1"),
        ChecksumSHA256: hv("x-amz-checksum-sha256"),
        ChecksumCRC64NVME: hv("x-amz-checksum-crc64nvme"),
        ChecksumMode: hv("x-amz-checksum-type"),
        ..Default::default()
    })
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
fn amzExpirationToExpiryDateRuleID(s: &str) -> (crate::domain::kernel::gotime::Time, String) {
    let mut date = goTime0();
    let mut rule = String::new();
    if s == "" {
        return (date, rule);
    }
    if let Some(i) = s.find("expiry-date=\"") {
        let rest = &s[i + "expiry-date=\"".len()..];
        if let Some(j) = rest.find('"') {
            if let Some(t) = parseHTTPTime(&rest[..j]) {
                date = t;
            }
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
        if let Some(j) = rest.find('"') {
            if let Some(t) = parseHTTPTime(&rest[..j]) {
                expiry = t;
            }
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
pub(super) async fn readSome<R: IoReader + ?Sized>(r: &mut R, buf: &mut [u8]) -> Result<usize> {
    if buf.is_empty() {
        return Ok(0);
    }
    match r.Read(buf).await {
        Ok(n) => Ok(n),
        Err(e) if super::base::isEOF(&e) => Ok(0),
        Err(e) => Err(e),
    }
}
