//! s3client/pkg/signer -- AWS Signature V4 / V2 request signing.
//!
//! Hand written, operating on a small [`SignRequest`] description (method, url pieces and
//! headers) instead of `*http.Request`.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

pub const SIGN_V4_ALGORITHM: &str = "AWS4-HMAC-SHA256";
pub(crate) const ISO8601_DATE_FORMAT: &str = "%Y%m%dT%H%M%SZ";
pub(crate) const YYYYMMDD: &str = "%Y%m%d";
pub const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";
pub const UNSIGNED_PAYLOAD_TRAILER: &str = "STREAMING-UNSIGNED-PAYLOAD-TRAILER";
pub(crate) const STREAMING_SIGN_ALGORITHM: &str = "STREAMING-AWS4-HMAC-SHA256-PAYLOAD";
pub(crate) const STREAMING_PAYLOAD_HDR: &str = "AWS4-HMAC-SHA256-PAYLOAD";
pub const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// Minimal view of an HTTP request for signing. Header keys are canonical-case, values raw.
#[derive(Debug, Clone, Default)]
pub struct SignRequest {
    pub method: String,
    /// Host header value (default port already removed).
    pub host: String,
    /// URL path exactly as sent on the wire (already percent encoded).
    pub path: String,
    /// Query pairs (decoded key / value).
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
}

impl SignRequest {
    pub fn header(&self, key: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, value)| value.as_str())
    }

    pub fn set_header(&mut self, key: &str, value: &str) {
        self.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
        self.headers.push((key.to_string(), value.to_string()));
    }

    pub fn del_header(&mut self, key: &str) {
        self.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
    }
}

pub fn sum256(data: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().to_vec()
}

pub fn sum_hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).expect("hmac accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// EncodePath (s3utils.EncodePath): percent-encode everything but unreserved characters and '/'.
pub fn encode_path(text: &str) -> String {
    encode(text, false)
}

/// QueryEncode (s3utils.QueryEncode style) -- percent-encode everything but unreserved characters.
pub fn encode_query_value(text: &str) -> String {
    encode(text, true)
}

fn encode(text: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for &byte in text.as_bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.' || byte == b'~';
        if unreserved || (byte == b'/' && !encode_slash) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Returns the canonical query string (sorted, encoded).
pub fn canonical_query(query: &[(String, String)]) -> String {
    let mut pairs: Vec<(String, String)> = query.iter().map(|(k, value)| (encode_query_value(k), encode_query_value(value))).collect();
    pairs.sort();
    pairs.iter().map(|(k, value)| format!("{k}={value}")).collect::<Vec<_>>().join("&")
}

/// Headers that are never signed (S3 client: v4IgnoredHeaders).
fn ignored_v4(lk: &str) -> bool {
    matches!(lk, "authorization" | "content-type" | "content-length" | "user-agent" | "expect" | "x-amzn-trace-id")
}

fn canonical_headers(request: &SignRequest, extra: &[(String, String)], ignored_headers: bool) -> (String, String) {
    let mut merged: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
    merged.entry("host".to_string()).or_default().push(request.host.clone());
    for (k, value) in request.headers.iter().chain(extra.iter()) {
        let lk = k.to_lowercase();
        if lk == "host" {
            continue;
        }
        if ignored_headers && ignored_v4(&lk) {
            continue;
        }
        merged.entry(lk).or_default().push(value.clone());
    }
    let mut canon = String::new();
    let mut signed: Vec<String> = Vec::new();
    for (k, vs) in merged.iter() {
        signed.push(k.clone());
        canon.push_str(k);
        canon.push(':');
        let values: Vec<String> = vs.iter().map(|value| value.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        canon.push_str(&values.join(","));
        canon.push('\n');
    }
    (canon, signed.join(";"))
}

/// The scope of a v4 signature: the day (`time`), the region and the service it is valid for.
#[derive(Debug, Clone, Copy)]
pub struct SigningScope<'a> {
    pub location: &'a str,
    pub time: &'a Timestamp,
    pub service_type: &'a str,
}

impl<'a> SigningScope<'a> {
    pub fn new(location: &'a str, time: &'a Timestamp, service_type: &'a str) -> SigningScope<'a> {
        SigningScope { location, time, service_type }
    }

    /// `<date>/<location>/<service>/aws4_request`
    pub fn scope(&self) -> String {
        format!("{}/{}/{}/aws4_request", self.time.format(YYYYMMDD), self.location, self.service_type)
    }

    pub fn signing_key(&self, secret: &str) -> Vec<u8> {
        let date = sum_hmac(format!("AWS4{secret}").as_bytes(), self.time.format(YYYYMMDD).to_string().as_bytes());
        let location = sum_hmac(&date, self.location.as_bytes());
        let service = sum_hmac(&location, self.service_type.as_bytes());
        sum_hmac(&service, b"aws4_request")
    }

    pub fn string_to_sign(&self, canonical_request: &str) -> String {
        let mut message = format!("{}\n{}\n", SIGN_V4_ALGORITHM, self.time.format(ISO8601_DATE_FORMAT));
        message.push_str(&self.scope());
        message.push('\n');
        message.push_str(&hex::encode(sum256(canonical_request.as_bytes())));
        message
    }

    /// The hex signature of a canonical request.
    pub fn signature(&self, secret: &str, canonical_request: &str) -> String {
        hex::encode(sum_hmac(&self.signing_key(secret), self.string_to_sign(canonical_request).as_bytes()))
    }
}

fn canonical_request(request: &SignRequest, canon_headers: &str, signed_headers: &str, hashed_payload: &str) -> String {
    let path = if request.path.is_empty() { "/" } else { request.path.as_str() };
    format!("{}\n{}\n{}\n{}\n{}\n{}", request.method, path, canonical_query(&request.query), canon_headers, signed_headers, hashed_payload)
}

/// Who signs and where: the credentials of a signature and its region (the `location` of the scope).
#[derive(Debug, Clone, Copy)]
pub struct SignParams<'a> {
    pub access_key_id: &'a str,
    pub secret_access_key: &'a str,
    pub session_token: &'a str,
    pub location: &'a str,
}

impl<'a> SignParams<'a> {
    pub fn new(access_key_id: &'a str, secret_access_key: &'a str, session_token: &'a str, location: &'a str) -> SignParams<'a> {
        SignParams { access_key_id, secret_access_key, session_token, location }
    }

    /// Anonymous requests (no key pair) are never signed.
    fn is_anonymous(&self) -> bool {
        self.access_key_id.is_empty() || self.secret_access_key.is_empty()
    }
}

/// SignV4 signs the request (adds Authorization, X-Amz-Date, X-Amz-Security-Token headers).
/// `req` must already carry the `X-Amz-Content-Sha256` header when payload hashing is wanted;
/// `payloadHash` is its value.
pub fn sign_v4(request: &mut SignRequest, params: &SignParams<'_>, payload_hash: &str, time: Timestamp) {
    sign_v4_with(request, params, "s3", payload_hash, time)
}

/// SignV4 for any service (`s3`, `sts`, ...).
pub fn sign_v4_with(request: &mut SignRequest, params: &SignParams<'_>, service_type: &str, payload_hash: &str, time: Timestamp) {
    if params.is_anonymous() {
        return;
    }
    request.set_header("X-Amz-Date", &time.format(ISO8601_DATE_FORMAT).to_string());
    if !params.session_token.is_empty() {
        request.set_header("X-Amz-Security-Token", params.session_token);
    }
    let (canon_headers, signed_headers) = canonical_headers(request, &[], true);
    let canon_req = canonical_request(request, &canon_headers, &signed_headers, payload_hash);
    let scope = SigningScope::new(params.location, &time, service_type);
    let signature = scope.signature(params.secret_access_key, &canon_req);
    let auth = format!("{} Credential={}/{}, SignedHeaders={}, Signature={}", SIGN_V4_ALGORITHM, params.access_key_id, scope.scope(), signed_headers, signature);
    request.set_header("Authorization", &auth);
}

/// PreSignV4 presigns the request; returns the full query (including the signature) to append.
/// `extraHeaders` are additionally signed (and must be sent by the user of the URL).
pub fn pre_sign_v4(request: &SignRequest, params: &SignParams<'_>, expires: i64, time: Timestamp) -> Vec<(String, String)> {
    if params.is_anonymous() {
        return request.query.clone();
    }
    let scope = SigningScope::new(params.location, &time, "s3");
    let credential = format!("{}/{}", params.access_key_id, scope.scope());
    let mut signed = request.clone();
    let (_, signed_headers) = canonical_headers(&signed, &[], true);
    signed.query.push(("X-Amz-Algorithm".into(), SIGN_V4_ALGORITHM.into()));
    signed.query.push(("X-Amz-Credential".into(), credential));
    signed.query.push(("X-Amz-Date".into(), time.format(ISO8601_DATE_FORMAT).to_string()));
    signed.query.push(("X-Amz-Expires".into(), expires.to_string()));
    signed.query.push(("X-Amz-SignedHeaders".into(), signed_headers));
    if !params.session_token.is_empty() {
        signed.query.push(("X-Amz-Security-Token".into(), params.session_token.into()));
    }
    let (canon_headers, signed_headers) = canonical_headers(&signed, &[], true);
    let canon_req = canonical_request(&signed, &canon_headers, &signed_headers, UNSIGNED_PAYLOAD);
    signed.query.push(("X-Amz-Signature".into(), scope.signature(params.secret_access_key, &canon_req)));
    signed.query
}

/// Seed signature of a streaming (aws-chunked) request: signs the headers with the streaming
/// payload marker and returns the seed signature.
pub fn streaming_sign_v4(request: &mut SignRequest, params: &SignParams<'_>, time: Timestamp) -> String {
    request.set_header("X-Amz-Content-Sha256", STREAMING_SIGN_ALGORITHM);
    sign_v4_with(request, params, "s3", STREAMING_SIGN_ALGORITHM, time);
    let auth = request.header("Authorization").unwrap_or("").to_string();
    auth.rsplit("Signature=").next().unwrap_or("").to_string()
}

/// StreamingReader state computing the aws-chunked framing of a payload.
pub struct StreamingChunker {
    secret: String,
    location: String,
    time: Timestamp,
    prev_signature: String,
}

impl StreamingChunker {
    pub fn new(secret: &str, location: &str, time: Timestamp, seed_signature: &str) -> StreamingChunker {
        StreamingChunker { secret: secret.to_string(), location: location.to_string(), time, prev_signature: seed_signature.to_string() }
    }

    /// Frames one chunk (empty `data` produces the final zero-length chunk).
    pub fn chunk(&mut self, data: &[u8]) -> Vec<u8> {
        let scope = SigningScope::new(&self.location, &self.time, "s3");
        let sts = format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            STREAMING_PAYLOAD_HDR,
            self.time.format(ISO8601_DATE_FORMAT),
            scope.scope(),
            self.prev_signature,
            EMPTY_SHA256,
            hex::encode(sum256(data))
        );
        let key = scope.signing_key(&self.secret);
        let signal = hex::encode(sum_hmac(&key, sts.as_bytes()));
        self.prev_signature = signal.clone();
        let mut out = Vec::with_capacity(data.len() + 100);
        out.extend_from_slice(format!("{:x};chunk-signature={}\r\n", data.len(), signal).as_bytes());
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
        out
    }
}

/// Size of the aws-chunked encoding of `dataLen` bytes with `chunkSize` chunks.
pub fn streaming_size(data_len: i64, chunk_size: i64) -> i64 {
    let sig_len = 64i64;
    let hdr = |n: i64| -> i64 { format!("{n:x}").len() as i64 + ";chunk-signature=".len() as i64 + sig_len + 2 + 2 };
    let full = data_len / chunk_size;
    let rem = data_len % chunk_size;
    let mut size = full * (hdr(chunk_size) + chunk_size);
    if rem > 0 {
        size += hdr(rem) + rem;
    }
    size + hdr(0)
}

// ---------------------------------------------------------------------------------------------
// Signature V2

const SIGN_V2_ALGORITHM: &str = "AWS";

fn is_v2_sub_resource(key: &str) -> bool {
    matches!(
        key,
        "acl" | "delete" | "lifecycle" | "location" | "logging" | "notification" | "partNumber" | "policy" | "requestPayment"
            | "response-cache-control" | "response-content-disposition" | "response-content-encoding" | "response-content-language"
            | "response-content-type" | "response-expires" | "torrent" | "uploadId" | "uploads" | "versionId" | "versioning"
            | "versions" | "website" | "cors" | "tagging" | "replication"
    )
}

fn string_to_sign_v2(request: &SignRequest, expires_or_date: &str) -> String {
    let mut text = String::new();
    text.push_str(&request.method);
    text.push('\n');
    text.push_str(request.header("Content-Md5").unwrap_or(""));
    text.push('\n');
    text.push_str(request.header("Content-Type").unwrap_or(""));
    text.push('\n');
    text.push_str(expires_or_date);
    text.push('\n');
    text.push_str(&canonical_amz_headers_v2(request));
    text.push_str(&canonical_resource_v2(request));
    text
}

/// The x-amz-* headers of a V2 string to sign: lower-cased, sorted, values of one header joined by commas.
fn canonical_amz_headers_v2(request: &SignRequest) -> String {
    let mut amz: Vec<(String, String)> = request
        .headers
        .iter()
        .filter(|(k, _)| k.to_lowercase().starts_with("x-amz-"))
        .map(|(k, value)| (k.to_lowercase(), value.trim().to_string()))
        .collect();
    // stable: values of one header keep the order in which they were added
    amz.sort_by(|left, right| left.0.cmp(&right.0));
    let mut merged: Vec<(String, Vec<String>)> = Vec::new();
    for (k, value) in amz {
        match merged.last_mut() {
            Some((lk, vs)) if *lk == k => vs.push(value),
            _ => merged.push((k, vec![value])),
        }
    }
    merged.iter().map(|(k, vs)| format!("{}:{}\n", k, vs.join(","))).collect()
}

/// The resource of a V2 string to sign: the encoded path plus the signed sub-resources of the query.
fn canonical_resource_v2(request: &SignRequest) -> String {
    let mut resource = encode_path(&request.path).replace("%2F", "/");
    let mut sub: Vec<&(String, String)> = request.query.iter().filter(|(k, _)| is_v2_sub_resource(k)).collect();
    sub.sort();
    if !sub.is_empty() {
        resource.push('?');
        let parts: Vec<String> = sub.iter().map(|(k, value)| if value.is_empty() { k.clone() } else { format!("{k}={value}") }).collect();
        resource.push_str(&parts.join("&"));
    }
    resource
}

/// SignV2 signs the request with signature V2 (adds Date and Authorization).
/// `req.path` must be the *resource* path: for virtual hosted style requests it must already
/// have the bucket prepended (callers pass `resourcePath`).
pub fn sign_v2(request: &mut SignRequest, resource_path: &str, access_key_id: &str, secret_access_key: &str, timestamp: Timestamp) {
    if access_key_id.is_empty() || secret_access_key.is_empty() {
        return;
    }
    let date = timestamp.format("%a, %d %b %Y %H:%M:%S GMT").to_string();
    request.set_header("Date", &date);
    let mut signed = request.clone();
    signed.path = resource_path.to_string();
    // The Date slot of the string to sign is empty when x-amz-date is present.
    let slot = if signed.header("X-Amz-Date").is_some() { "" } else { date.as_str() };
    let sts = string_to_sign_v2(&signed, slot);
    let signal = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, hmac_sha1(secret_access_key.as_bytes(), sts.as_bytes()));
    request.set_header("Authorization", &format!("{SIGN_V2_ALGORITHM} {access_key_id}:{signal}"));
}

/// PreSignV2 returns the query pairs of a V2 presigned URL.
pub fn pre_sign_v2(request: &SignRequest, resource_path: &str, access_key_id: &str, secret_access_key: &str, expires: i64) -> Vec<(String, String)> {
    if access_key_id.is_empty() || secret_access_key.is_empty() {
        return request.query.clone();
    }
    let mut signed = request.clone();
    signed.path = resource_path.to_string();
    let sts = string_to_sign_v2(&signed, &expires.to_string());
    let signal = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, hmac_sha1(secret_access_key.as_bytes(), sts.as_bytes()));
    let mut query_pairs = request.query.clone();
    query_pairs.push(("AWSAccessKeyId".into(), access_key_id.into()));
    query_pairs.push(("Expires".into(), expires.to_string()));
    query_pairs.push(("Signature".into(), signal));
    query_pairs
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<sha1::Sha1> as hmac::KeyInit>::new_from_slice(key).expect("hmac accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}
