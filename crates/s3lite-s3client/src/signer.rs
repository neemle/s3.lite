//! s3client/pkg/signer -- AWS Signature V4 request signing.
//!
//! Hand written, operating on a small [`SignRequest`] description (method, url pieces and
//! headers) instead of `*http.Request`.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use sha2::{Digest, Sha256};

pub(crate) const SIGN_V4_ALGORITHM: &str = "AWS4-HMAC-SHA256";
pub(crate) const ISO8601_DATE_FORMAT: &str = "%Y%m%dT%H%M%SZ";
pub(crate) const YYYYMMDD: &str = "%Y%m%d";
pub(crate) const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";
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

}

pub(crate) fn sum256(data: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().to_vec()
}

/// HMAC-SHA256 (RFC 2104) of `data` under `key` of any length.
pub(crate) fn sum_hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    const BLOCK: usize = 64;
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&sum256(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| block.iter().map(|key_byte| key_byte ^ byte).collect::<Vec<u8>>();
    let mut inner = pad(0x36);
    inner.extend_from_slice(data);
    let mut outer = pad(0x5c);
    outer.extend_from_slice(&sum256(&inner));
    sum256(&outer)
}

/// EncodePath (s3utils.EncodePath): percent-encode everything but unreserved characters and '/'.
pub(crate) fn encode_path(text: &str) -> String {
    encode(text, false)
}

/// QueryEncode (s3utils.QueryEncode style) -- percent-encode everything but unreserved characters.
pub(crate) fn encode_query_value(text: &str) -> String {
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
pub(crate) fn canonical_query(query: &[(String, String)]) -> String {
    let mut pairs: Vec<(String, String)> = query.iter().map(|(k, value)| (encode_query_value(k), encode_query_value(value))).collect();
    pairs.sort();
    pairs.iter().map(|(k, value)| format!("{k}={value}")).collect::<Vec<_>>().join("&")
}

/// Headers that are never signed (S3 client: v4IgnoredHeaders).
fn ignored_v4(lk: &str) -> bool {
    matches!(lk, "authorization" | "content-type" | "content-length" | "user-agent" | "expect" | "x-amzn-trace-id")
}

fn canonical_headers(request: &SignRequest) -> (String, String) {
    let mut merged: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
    merged.entry("host".to_string()).or_default().push(request.host.clone());
    for (k, value) in request.headers.iter() {
        let lk = k.to_lowercase();
        if lk == "host" || ignored_v4(&lk) {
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
pub(crate) struct SigningScope<'a> {
    pub location: &'a str,
    pub time: &'a Timestamp,
    pub service_type: &'a str,
}

impl<'a> SigningScope<'a> {
    pub(crate) fn new(location: &'a str, time: &'a Timestamp, service_type: &'a str) -> SigningScope<'a> {
        SigningScope { location, time, service_type }
    }

    /// `<date>/<location>/<service>/aws4_request`
    pub(crate) fn scope(&self) -> String {
        format!("{}/{}/{}/aws4_request", self.time.format(YYYYMMDD), self.location, self.service_type)
    }

    pub(crate) fn signing_key(&self, secret: &str) -> Vec<u8> {
        let date = sum_hmac(format!("AWS4{secret}").as_bytes(), self.time.format(YYYYMMDD).to_string().as_bytes());
        let location = sum_hmac(&date, self.location.as_bytes());
        let service = sum_hmac(&location, self.service_type.as_bytes());
        sum_hmac(&service, b"aws4_request")
    }

    pub(crate) fn string_to_sign(&self, canonical_request: &str) -> String {
        let mut message = format!("{}\n{}\n", SIGN_V4_ALGORITHM, self.time.format(ISO8601_DATE_FORMAT));
        message.push_str(&self.scope());
        message.push('\n');
        message.push_str(&hex::encode(sum256(canonical_request.as_bytes())));
        message
    }

    /// The hex signature of a canonical request.
    pub(crate) fn signature(&self, secret: &str, canonical_request: &str) -> String {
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
}

/// SignV4 signs the request (adds Authorization, X-Amz-Date, X-Amz-Security-Token headers).
/// `req` must already carry the `X-Amz-Content-Sha256` header when payload hashing is wanted;
/// `payloadHash` is its value.
pub fn sign_v4(request: &mut SignRequest, params: &SignParams<'_>, payload_hash: &str, time: Timestamp) {
    sign_v4_with(request, params, "s3", payload_hash, time)
}

/// SignV4 for any service (`s3`, `sts`, ...).
pub fn sign_v4_with(request: &mut SignRequest, params: &SignParams<'_>, service_type: &str, payload_hash: &str, time: Timestamp) {
    request.set_header("X-Amz-Date", &time.format(ISO8601_DATE_FORMAT).to_string());
    if !params.session_token.is_empty() {
        request.set_header("X-Amz-Security-Token", params.session_token);
    }
    let (canon_headers, signed_headers) = canonical_headers(request);
    let canon_req = canonical_request(request, &canon_headers, &signed_headers, payload_hash);
    let scope = SigningScope::new(params.location, &time, service_type);
    let signature = scope.signature(params.secret_access_key, &canon_req);
    let auth = format!("{} Credential={}/{}, SignedHeaders={}, Signature={}", SIGN_V4_ALGORITHM, params.access_key_id, scope.scope(), signed_headers, signature);
    request.set_header("Authorization", &auth);
}

/// Seed signature of a streaming (aws-chunked) request: signs the headers with the streaming
/// payload marker and returns the seed signature.
pub(crate) fn streaming_sign_v4(request: &mut SignRequest, params: &SignParams<'_>, time: Timestamp) -> String {
    request.set_header("X-Amz-Content-Sha256", STREAMING_SIGN_ALGORITHM);
    sign_v4_with(request, params, "s3", STREAMING_SIGN_ALGORITHM, time);
    let auth = request.header("Authorization").unwrap_or("").to_string();
    auth.rsplit("Signature=").next().unwrap_or("").to_string()
}

/// StreamingReader state computing the aws-chunked framing of a payload.
pub(crate) struct StreamingChunker {
    secret: String,
    location: String,
    time: Timestamp,
    prev_signature: String,
}

impl StreamingChunker {
    pub(crate) fn new(secret: &str, location: &str, time: Timestamp, seed_signature: &str) -> StreamingChunker {
        StreamingChunker { secret: secret.to_string(), location: location.to_string(), time, prev_signature: seed_signature.to_string() }
    }

    /// Frames one chunk (empty `data` produces the final zero-length chunk).
    pub(crate) fn chunk(&mut self, data: &[u8]) -> Vec<u8> {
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
pub(crate) fn streaming_size(data_len: i64, chunk_size: i64) -> i64 {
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

