use anyhow::anyhow;
use bytes::Bytes;
use crate::base::Result;
use std::collections::HashMap;
use std::sync::Arc;
use parking_lot::Mutex;
use crate::pkg::s3utils;
use crate::signer;
use crate::signer::SignRequest;
use crate::types::{
    BUCKET_LOOKUP_DNS, BUCKET_LOOKUP_PATH, ClientOptions, DEFAULT_MAX_RETRY, ErrorResponse, URL, is_network_or_host_down, to_error_response,
};
use crate::request::constants::{DEFAULT_REGION, LIBRARY_VERSION};
use crate::request::http_err::{is_http_status_retryable, is_request_error_retryable, is_s3_code_retryable, resp_to_error, retry_sleep, sign_request};
use crate::request::signing::Signing;
use crate::request::buffered::Buffered;
use crate::request::attempt::Attempt;
use crate::request::req_meta::ReqMeta;

pub(in super::super) struct ClientInner {
    pub endpoint_url: URL,
    pub opts: ClientOptions,
    /// Name and version of the application that uses the client (shown in the user agent).
    pub app_info: Mutex<Option<(String, String)>>,
    pub http: Mutex<reqwest::Client>,
    pub custom: Mutex<Option<Arc<dyn s3lite_kernel::domain::kernel::roundtrip::RoundTripper>>>,
    pub bucket_loc: Mutex<HashMap<String, String>>,
}

impl ClientInner {
pub(crate) fn new(endpoint_url: URL, options: ClientOptions, http: reqwest::Client) -> ClientInner {
        let custom = Mutex::new(options.transport.0.clone());
        ClientInner {
            endpoint_url,
            opts: options,
            app_info: Mutex::new(None),
            http: Mutex::new(http),
            custom,
            bucket_loc: Mutex::new(HashMap::new()),
        }
    }

pub(crate) fn secure(&self) -> bool {
        self.endpoint_url.scheme == "https"
    }

pub(crate) fn max_retries(&self) -> i32 {
        if self.opts.max_retries > 0 {
            self.opts.max_retries
        } else {
            DEFAULT_MAX_RETRY
        }
    }

pub(crate) fn user_agent(&self) -> String {
        let mut ua = format!("s3.lite ({}; {}) s3client/v{}", std::env::consts::OS, std::env::consts::ARCH, LIBRARY_VERSION);
        if let Some((name, version)) = &*self.app_info.lock() {
            ua.push_str(&format!(" {name}/{version}"));
        }
        ua
    }

// ---- target URL -------------------------------------------------------------------------

    /// Returns (host, escaped path) for the request target.
    pub(crate) fn target(&self, bucket: &str, object: &str) -> (String, String) {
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

pub(crate) fn host_header(&self, host: &str) -> String {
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
    pub(super) fn new_sign_request(&self, method: &reqwest::Method, host: &str, path: &str, metadata: &ReqMeta) -> SignRequest {
        let mut request = SignRequest { method: method.as_str().to_string(), host: self.host_header(host), path: path.to_string(), query: metadata.query.clone(), headers: Vec::new() };
        request.headers.push(("User-Agent".to_string(), self.user_agent()));
        request.headers.extend(metadata.headers.iter().cloned());
        request
    }

/// Builds and signs a request. Returns (url, headers to send).
    pub(crate) fn prepare(&self, method: &reqwest::Method, metadata: &ReqMeta, sg: &Signing<'_>, payload_hash: &str) -> (String, Vec<(String, String)>) {
        let (host, path) = self.target(&metadata.bucket, &metadata.object);
        let mut request = self.new_sign_request(method, &host, &path, metadata);
        if metadata.md5 != "" {
            request.set_header("Content-Md5", &metadata.md5);
        }
        if !sg.is_anonymous() {
            sign_request(&mut request, sg, payload_hash);
        }
        (self.make_url(&host, &path, &metadata.query), request.headers)
    }

pub(crate) fn make_url(&self, host: &str, path: &str, query: &[(String, String)]) -> String {
        let mut url = format!("{}://{}{}", self.endpoint_url.scheme, host, path);
        if !query.is_empty() {
            url.push('?');
            url.push_str(&signer::canonical_query(query));
        }
        url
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
            let region = s3utils::get_region_from_url(&self.endpoint_url.host);
            if region != "" {
                return Ok(region);
            }
        }
        if let Some(region) = self.bucket_loc.lock().get(bucket) {
            return Ok(region.clone());
        }
        match self.lookup_location(bucket).await {
            Ok(loc) => {
                self.bucket_loc.lock().insert(bucket.to_string(), loc.clone());
                Ok(loc)
            }
            Err(error) => {
                if to_error_response(&error).code == "NoSuchBucket" || is_network_or_host_down(&error, false) {
                    return Err(error);
                }
                Ok(DEFAULT_REGION.to_string())
            }
        }
    }

pub(super) async fn lookup_location(&self, bucket: &str) -> Result<String> {
        let creds = self.opts.creds.get_value()?;
        let metadata = ReqMeta { bucket: bucket.to_string(), query: vec![("location".to_string(), String::new())], ..Default::default() };
        let (url, headers) = self.prepare(&reqwest::Method::GET, &metadata, &Signing::new(DEFAULT_REGION, &creds), signer::EMPTY_SHA256);
        let response = self.send(&reqwest::Method::GET, &url, &headers, Bytes::new()).await?;
        Buffered::of(response).await.and_then(|reply| reply.into_location(bucket))
    }

// ---- sending ----------------------------------------------------------------------------

    pub(crate) async fn send(&self, method: &reqwest::Method, url: &str, headers: &[(String, String)], body: Bytes) -> Result<reqwest::Response> {
        let rb = self.request_builder(method, url, headers);
        let has_body = *method == reqwest::Method::PUT || *method == reqwest::Method::POST || !body.is_empty();
        let rb = if has_body { rb.body(body) } else { rb };
        self.dispatch(rb).await
    }

pub(crate) fn request_builder(&self, method: &reqwest::Method, url: &str, headers: &[(String, String)]) -> reqwest::RequestBuilder {
        if std::env::var_os("S3LITE_S3CLIENT_TRACE").is_some() {
            eprintln!("s3client> {method} {url}");
            for (k, value) in headers {
                eprintln!("s3client>   {k}: {value}");
            }
        }
        let client = self.http.lock().clone();
        let mut rb = client.request(method.clone(), url);
        for (k, value) in headers {
            rb = rb.header(k.as_str(), value.as_str());
        }
        rb
    }

pub(crate) async fn dispatch(&self, rb: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let custom = self.custom.lock().clone();
        match custom {
            None => rb.send().await.map_err(anyhow::Error::new),
            Some(tr) => match rb.build() {
                Ok(request) => crate::transport::perform_round_trip(&*tr, request).await,
                Err(error) => Err(anyhow::Error::new(error)),
            },
        }
    }

/// The URL and the signed headers of a buffered request.
    pub(crate) async fn sign_buffered(&self, method: &reqwest::Method, metadata: &ReqMeta) -> Result<(String, Vec<(String, String)>)> {
        let region = self.bucket_region(&metadata.bucket).await?;
        let creds = self.opts.creds.get_value()?;
        let payload_hash = self.buffered_payload_hash(metadata);
        Ok(self.prepare(method, metadata, &Signing::new(&region, &creds), &payload_hash))
    }

/// Payload hash of a buffered request: the given one, `UNSIGNED-PAYLOAD` over TLS, else the SHA256 of the body.
    pub(super) fn buffered_payload_hash(&self, metadata: &ReqMeta) -> String {
        if metadata.sha256 != "" {
            metadata.sha256.clone()
        } else if (self.secure() || metadata.unsigned) && !metadata.body.is_empty() {
            signer::UNSIGNED_PAYLOAD.to_string()
        } else {
            hex::encode(signer::sum256(&metadata.body))
        }
    }

/// executeMethod for buffered requests: signs, sends, retries and converts error responses.
    pub(crate) async fn execute(&self, method: &reqwest::Method, metadata: ReqMeta) -> Result<reqwest::Response> {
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
                Attempt::Retry(error) => last_err = error,
                Attempt::RegionLearned(region) => {
                    last_err = region;
                    attempt -= 1;
                }
            }
        }
    }

/// One try of [`ClientInner::execute`]; an `Err` is final (not retryable).
    pub(super) async fn attempt(&self, method: &reqwest::Method, metadata: &ReqMeta) -> Result<Attempt> {
        let (url, headers) = self.sign_buffered(method, metadata).await?;
        let response = match self.send(method, &url, &headers, metadata.body.clone()).await {
            Ok(response) => response,
            Err(error) if is_request_error_retryable(&error) => return Ok(Attempt::Retry(error)),
            Err(error) => return Err(error),
        };
        let status = response.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(Attempt::Done(response));
        }
        let headers = response.headers().clone();
        let body = response.bytes().await.unwrap_or_default();
        self.failed_attempt(resp_to_error(status, &headers, &body, &metadata.bucket, &metadata.object), metadata)
    }

/// Decides what an error response means: a learned region, a retryable failure or a final error.
    pub(super) fn failed_attempt(&self, err_resp: ErrorResponse, metadata: &ReqMeta) -> Result<Attempt> {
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
}
