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
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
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
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().to_vec()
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
    for &b in text.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~';
        if unreserved || (b == b'/' && !encode_slash) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Returns the canonical query string (sorted, encoded).
pub fn canonical_query(query: &[(String, String)]) -> String {
    let mut q: Vec<(String, String)> = query.iter().map(|(k, v)| (encode_query_value(k), encode_query_value(v))).collect();
    q.sort();
    q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

/// Headers that are never signed (S3 client: v4IgnoredHeaders).
fn ignored_v4(lk: &str) -> bool {
    matches!(lk, "authorization" | "content-type" | "content-length" | "user-agent" | "expect" | "x-amzn-trace-id")
}

fn canonical_headers(request: &SignRequest, extra: &[(String, String)], ignored_headers: bool) -> (String, String) {
    let mut m: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
    m.entry("host".to_string()).or_default().push(request.host.clone());
    for (k, v) in request.headers.iter().chain(extra.iter()) {
        let lk = k.to_lowercase();
        if lk == "host" {
            continue;
        }
        if ignored_headers && ignored_v4(&lk) {
            continue;
        }
        m.entry(lk).or_default().push(v.clone());
    }
    let mut canon = String::new();
    let mut signed: Vec<String> = Vec::new();
    for (k, vs) in m.iter() {
        signed.push(k.clone());
        canon.push_str(k);
        canon.push(':');
        let values: Vec<String> = vs.iter().map(|v| v.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        canon.push_str(&values.join(","));
        canon.push('\n');
    }
    (canon, signed.join(";"))
}

pub fn get_scope(location: &str, t: &Timestamp, service_type: &str) -> String {
    format!("{}/{}/{}/aws4_request", t.format(YYYYMMDD), location, service_type)
}

pub fn get_signing_key(secret: &str, loc: &str, t: &Timestamp, service_type: &str) -> Vec<u8> {
    let date = sum_hmac(format!("AWS4{secret}").as_bytes(), t.format(YYYYMMDD).to_string().as_bytes());
    let location = sum_hmac(&date, loc.as_bytes());
    let service = sum_hmac(&location, service_type.as_bytes());
    sum_hmac(&service, b"aws4_request")
}

pub fn get_string_to_sign_v4(t: &Timestamp, location: &str, canonical_request: &str, service_type: &str) -> String {
    let mut s = format!("{}\n{}\n", SIGN_V4_ALGORITHM, t.format(ISO8601_DATE_FORMAT));
    s.push_str(&get_scope(location, t, service_type));
    s.push('\n');
    s.push_str(&hex::encode(sum256(canonical_request.as_bytes())));
    s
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
pub fn sign_v4(request: &mut SignRequest, access_key_id: &str, secret_access_key: &str, session_token: &str, location: &str, payload_hash: &str, t: Timestamp) {
    sign_v4_with(request, &SignParams::new(access_key_id, secret_access_key, session_token, location), "s3", payload_hash, t)
}

pub fn sign_v4_with_service_type(request: &mut SignRequest, access_key_id: &str, secret_access_key: &str, session_token: &str, location: &str, service_type: &str, payload_hash: &str, t: Timestamp) {
    sign_v4_with(request, &SignParams::new(access_key_id, secret_access_key, session_token, location), service_type, payload_hash, t)
}

/// SignV4 for any service (`s3`, `sts`, ...).
pub(crate) fn sign_v4_with(request: &mut SignRequest, p: &SignParams<'_>, service_type: &str, payload_hash: &str, t: Timestamp) {
    if p.is_anonymous() {
        return;
    }
    request.set_header("X-Amz-Date", &t.format(ISO8601_DATE_FORMAT).to_string());
    if !p.session_token.is_empty() {
        request.set_header("X-Amz-Security-Token", p.session_token);
    }
    let (canon_headers, signed_headers) = canonical_headers(request, &[], true);
    let canon_req = canonical_request(request, &canon_headers, &signed_headers, payload_hash);
    let string_to_sign = get_string_to_sign_v4(&t, p.location, &canon_req, service_type);
    let key = get_signing_key(p.secret_access_key, p.location, &t, service_type);
    let signature = hex::encode(sum_hmac(&key, string_to_sign.as_bytes()));
    let scope = get_scope(p.location, &t, service_type);
    let auth = format!("{} Credential={}/{}, SignedHeaders={}, Signature={}", SIGN_V4_ALGORITHM, p.access_key_id, scope, signed_headers, signature);
    request.set_header("Authorization", &auth);
}

/// PreSignV4 presigns the request; returns the full query (including the signature) to append.
/// `extraHeaders` are additionally signed (and must be sent by the user of the URL).
pub fn pre_sign_v4(request: &SignRequest, p: &SignParams<'_>, expires: i64, t: Timestamp) -> Vec<(String, String)> {
    if p.is_anonymous() {
        return request.query.clone();
    }
    let credential = format!("{}/{}", p.access_key_id, get_scope(p.location, &t, "s3"));
    let mut r = request.clone();
    let (_, signed_headers) = canonical_headers(&r, &[], true);
    r.query.push(("X-Amz-Algorithm".into(), SIGN_V4_ALGORITHM.into()));
    r.query.push(("X-Amz-Credential".into(), credential));
    r.query.push(("X-Amz-Date".into(), t.format(ISO8601_DATE_FORMAT).to_string()));
    r.query.push(("X-Amz-Expires".into(), expires.to_string()));
    r.query.push(("X-Amz-SignedHeaders".into(), signed_headers));
    if !p.session_token.is_empty() {
        r.query.push(("X-Amz-Security-Token".into(), p.session_token.into()));
    }
    let (canon_headers, signed_headers) = canonical_headers(&r, &[], true);
    let canon_req = canonical_request(&r, &canon_headers, &signed_headers, UNSIGNED_PAYLOAD);
    let string_to_sign = get_string_to_sign_v4(&t, p.location, &canon_req, "s3");
    let key = get_signing_key(p.secret_access_key, p.location, &t, "s3");
    let signature = hex::encode(sum_hmac(&key, string_to_sign.as_bytes()));
    r.query.push(("X-Amz-Signature".into(), signature));
    r.query
}

/// Seed signature of a streaming (aws-chunked) request: signs the headers with the streaming
/// payload marker and returns the seed signature.
pub fn streaming_sign_v4(request: &mut SignRequest, p: &SignParams<'_>, t: Timestamp) -> String {
    request.set_header("X-Amz-Content-Sha256", STREAMING_SIGN_ALGORITHM);
    sign_v4_with(request, p, "s3", STREAMING_SIGN_ALGORITHM, t);
    let auth = request.header("Authorization").unwrap_or("").to_string();
    auth.rsplit("Signature=").next().unwrap_or("").to_string()
}

/// StreamingReader state computing the aws-chunked framing of a payload.
pub struct StreamingChunker {
    secret: String,
    location: String,
    t: Timestamp,
    prev_signature: String,
}

impl StreamingChunker {
    pub fn new(secret: &str, location: &str, t: Timestamp, seed_signature: &str) -> StreamingChunker {
        StreamingChunker { secret: secret.to_string(), location: location.to_string(), t, prev_signature: seed_signature.to_string() }
    }

    /// Frames one chunk (empty `data` produces the final zero-length chunk).
    pub fn chunk(&mut self, data: &[u8]) -> Vec<u8> {
        let scope = get_scope(&self.location, &self.t, "s3");
        let sts = format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            STREAMING_PAYLOAD_HDR,
            self.t.format(ISO8601_DATE_FORMAT),
            scope,
            self.prev_signature,
            EMPTY_SHA256,
            hex::encode(sum256(data))
        );
        let key = get_signing_key(&self.secret, &self.location, &self.t, "s3");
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
    let mut s = String::new();
    s.push_str(&request.method);
    s.push('\n');
    s.push_str(request.header("Content-Md5").unwrap_or(""));
    s.push('\n');
    s.push_str(request.header("Content-Type").unwrap_or(""));
    s.push('\n');
    s.push_str(expires_or_date);
    s.push('\n');
    s.push_str(&canonical_amz_headers_v2(request));
    s.push_str(&canonical_resource_v2(request));
    s
}

/// The x-amz-* headers of a V2 string to sign: lower-cased, sorted, values of one header joined by commas.
fn canonical_amz_headers_v2(request: &SignRequest) -> String {
    let mut amz: Vec<(String, String)> = request
        .headers
        .iter()
        .filter(|(k, _)| k.to_lowercase().starts_with("x-amz-"))
        .map(|(k, v)| (k.to_lowercase(), v.trim().to_string()))
        .collect();
    // stable: values of one header keep the order in which they were added
    amz.sort_by(|a, b| a.0.cmp(&b.0));
    let mut merged: Vec<(String, Vec<String>)> = Vec::new();
    for (k, v) in amz {
        match merged.last_mut() {
            Some((lk, vs)) if *lk == k => vs.push(v),
            _ => merged.push((k, vec![v])),
        }
    }
    merged.iter().map(|(k, vs)| format!("{}:{}\n", k, vs.join(","))).collect()
}

/// The resource of a V2 string to sign: the encoded path plus the signed sub-resources of the query.
fn canonical_resource_v2(request: &SignRequest) -> String {
    let mut s = encode_path(&request.path).replace("%2F", "/");
    let mut sub: Vec<&(String, String)> = request.query.iter().filter(|(k, _)| is_v2_sub_resource(k)).collect();
    sub.sort();
    if !sub.is_empty() {
        s.push('?');
        let parts: Vec<String> = sub.iter().map(|(k, v)| if v.is_empty() { k.clone() } else { format!("{k}={v}") }).collect();
        s.push_str(&parts.join("&"));
    }
    s
}

/// SignV2 signs the request with signature V2 (adds Date and Authorization).
/// `req.path` must be the *resource* path: for virtual hosted style requests it must already
/// have the bucket prepended (callers pass `resourcePath`).
pub fn sign_v2(request: &mut SignRequest, resource_path: &str, access_key_id: &str, secret_access_key: &str, t: Timestamp) {
    if access_key_id.is_empty() || secret_access_key.is_empty() {
        return;
    }
    let date = t.format("%a, %d %b %Y %H:%M:%S GMT").to_string();
    request.set_header("Date", &date);
    let mut r = request.clone();
    r.path = resource_path.to_string();
    // The Date slot of the string to sign is empty when x-amz-date is present.
    let slot = if r.header("X-Amz-Date").is_some() { "" } else { date.as_str() };
    let sts = string_to_sign_v2(&r, slot);
    let signal = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, hmac_sha1(secret_access_key.as_bytes(), sts.as_bytes()));
    request.set_header("Authorization", &format!("{SIGN_V2_ALGORITHM} {access_key_id}:{signal}"));
}

/// PreSignV2 returns the query pairs of a V2 presigned URL.
pub fn pre_sign_v2(request: &SignRequest, resource_path: &str, access_key_id: &str, secret_access_key: &str, expires: i64) -> Vec<(String, String)> {
    if access_key_id.is_empty() || secret_access_key.is_empty() {
        return request.query.clone();
    }
    let mut r = request.clone();
    r.path = resource_path.to_string();
    let sts = string_to_sign_v2(&r, &expires.to_string());
    let signal = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, hmac_sha1(secret_access_key.as_bytes(), sts.as_bytes()));
    let mut q = request.query.clone();
    q.push(("AWSAccessKeyId".into(), access_key_id.into()));
    q.push(("Expires".into(), expires.to_string()));
    q.push(("Signature".into(), signal));
    q
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<sha1::Sha1> as hmac::KeyInit>::new_from_slice(key).expect("hmac accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}
