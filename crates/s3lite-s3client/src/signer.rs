//! s3client/pkg/signer -- AWS Signature V4 / V2 request signing.
//!
//! Hand written, operating on a small [`SignRequest`] description (method, url pieces and
//! headers) instead of `*http.Request`.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use hmac::KeyInit as _;
use s3lite_time::Timestamp;
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

pub const signV4Algorithm: &str = "AWS4-HMAC-SHA256";
pub const iso8601DateFormat: &str = "%Y%m%dT%H%M%SZ";
pub const yyyymmdd: &str = "%Y%m%d";
pub const unsignedPayload: &str = "UNSIGNED-PAYLOAD";
pub const unsignedPayloadTrailer: &str = "STREAMING-UNSIGNED-PAYLOAD-TRAILER";
pub const streamingSignAlgorithm: &str = "STREAMING-AWS4-HMAC-SHA256-PAYLOAD";
pub const streamingPayloadHdr: &str = "AWS4-HMAC-SHA256-PAYLOAD";
pub const streamingEncoding: &str = "aws-chunked";
pub const emptySHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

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

pub fn sumHMAC(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).expect("hmac accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// EncodePath (s3utils.EncodePath): percent-encode everything but unreserved characters and '/'.
pub fn encodePath(s: &str) -> String {
    encode(s, false)
}

/// QueryEncode (s3utils.QueryEncode style) -- percent-encode everything but unreserved characters.
pub fn encodeQueryValue(s: &str) -> String {
    encode(s, true)
}

fn encode(s: &str, encodeSlash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~';
        if unreserved || (b == b'/' && !encodeSlash) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Returns the canonical query string (sorted, encoded).
pub fn canonicalQuery(query: &[(String, String)]) -> String {
    let mut q: Vec<(String, String)> = query.iter().map(|(k, v)| (encodeQueryValue(k), encodeQueryValue(v))).collect();
    q.sort();
    q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

/// Headers that are never signed (S3 client: v4IgnoredHeaders).
fn ignoredV4(lk: &str) -> bool {
    matches!(lk, "authorization" | "content-type" | "content-length" | "user-agent" | "expect" | "x-amzn-trace-id")
}

fn canonicalHeaders(req: &SignRequest, extra: &[(String, String)], ignoredHeaders: bool) -> (String, String) {
    let mut m: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
    m.entry("host".to_string()).or_default().push(req.host.clone());
    for (k, v) in req.headers.iter().chain(extra.iter()) {
        let lk = k.to_lowercase();
        if lk == "host" {
            continue;
        }
        if ignoredHeaders && ignoredV4(&lk) {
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
        let vals: Vec<String> = vs.iter().map(|v| v.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        canon.push_str(&vals.join(","));
        canon.push('\n');
    }
    (canon, signed.join(";"))
}

pub fn getScope(location: &str, t: &Timestamp, serviceType: &str) -> String {
    format!("{}/{}/{}/aws4_request", t.format(yyyymmdd), location, serviceType)
}

pub fn getSigningKey(secret: &str, loc: &str, t: &Timestamp, serviceType: &str) -> Vec<u8> {
    let date = sumHMAC(format!("AWS4{secret}").as_bytes(), t.format(yyyymmdd).to_string().as_bytes());
    let location = sumHMAC(&date, loc.as_bytes());
    let service = sumHMAC(&location, serviceType.as_bytes());
    sumHMAC(&service, b"aws4_request")
}

pub fn getStringToSignV4(t: &Timestamp, location: &str, canonicalRequest: &str, serviceType: &str) -> String {
    let mut s = format!("{}\n{}\n", signV4Algorithm, t.format(iso8601DateFormat));
    s.push_str(&getScope(location, t, serviceType));
    s.push('\n');
    s.push_str(&hex::encode(sum256(canonicalRequest.as_bytes())));
    s
}

fn canonicalRequest(req: &SignRequest, canonHeaders: &str, signedHeaders: &str, hashedPayload: &str) -> String {
    let path = if req.path.is_empty() { "/" } else { req.path.as_str() };
    format!("{}\n{}\n{}\n{}\n{}\n{}", req.method, path, canonicalQuery(&req.query), canonHeaders, signedHeaders, hashedPayload)
}

/// Who signs and where: the credentials of a signature and its region (the `location` of the scope).
#[derive(Debug, Clone, Copy)]
pub struct SignParams<'a> {
    pub accessKeyID: &'a str,
    pub secretAccessKey: &'a str,
    pub sessionToken: &'a str,
    pub location: &'a str,
}

impl<'a> SignParams<'a> {
    pub fn new(accessKeyID: &'a str, secretAccessKey: &'a str, sessionToken: &'a str, location: &'a str) -> SignParams<'a> {
        SignParams { accessKeyID, secretAccessKey, sessionToken, location }
    }

    /// Anonymous requests (no key pair) are never signed.
    fn isAnonymous(&self) -> bool {
        self.accessKeyID.is_empty() || self.secretAccessKey.is_empty()
    }
}

/// SignV4 signs the request (adds Authorization, X-Amz-Date, X-Amz-Security-Token headers).
/// `req` must already carry the `X-Amz-Content-Sha256` header when payload hashing is wanted;
/// `payloadHash` is its value.
pub fn SignV4(req: &mut SignRequest, accessKeyID: &str, secretAccessKey: &str, sessionToken: &str, location: &str, payloadHash: &str, t: Timestamp) {
    signV4With(req, &SignParams::new(accessKeyID, secretAccessKey, sessionToken, location), "s3", payloadHash, t)
}

pub fn signV4(req: &mut SignRequest, accessKeyID: &str, secretAccessKey: &str, sessionToken: &str, location: &str, serviceType: &str, payloadHash: &str, t: Timestamp) {
    signV4With(req, &SignParams::new(accessKeyID, secretAccessKey, sessionToken, location), serviceType, payloadHash, t)
}

/// SignV4 for any service (`s3`, `sts`, ...).
pub fn signV4With(req: &mut SignRequest, p: &SignParams<'_>, serviceType: &str, payloadHash: &str, t: Timestamp) {
    if p.isAnonymous() {
        return;
    }
    req.set_header("X-Amz-Date", &t.format(iso8601DateFormat).to_string());
    if !p.sessionToken.is_empty() {
        req.set_header("X-Amz-Security-Token", p.sessionToken);
    }
    let (canonHeaders, signedHeaders) = canonicalHeaders(req, &[], true);
    let canonReq = canonicalRequest(req, &canonHeaders, &signedHeaders, payloadHash);
    let stringToSign = getStringToSignV4(&t, p.location, &canonReq, serviceType);
    let key = getSigningKey(p.secretAccessKey, p.location, &t, serviceType);
    let signature = hex::encode(sumHMAC(&key, stringToSign.as_bytes()));
    let scope = getScope(p.location, &t, serviceType);
    let auth = format!("{} Credential={}/{}, SignedHeaders={}, Signature={}", signV4Algorithm, p.accessKeyID, scope, signedHeaders, signature);
    req.set_header("Authorization", &auth);
}

/// PreSignV4 presigns the request; returns the full query (including the signature) to append.
/// `extraHeaders` are additionally signed (and must be sent by the user of the URL).
pub fn PreSignV4(req: &SignRequest, p: &SignParams<'_>, expires: i64, t: Timestamp) -> Vec<(String, String)> {
    if p.isAnonymous() {
        return req.query.clone();
    }
    let credential = format!("{}/{}", p.accessKeyID, getScope(p.location, &t, "s3"));
    let mut r = req.clone();
    let (_, signedHeaders) = canonicalHeaders(&r, &[], true);
    r.query.push(("X-Amz-Algorithm".into(), signV4Algorithm.into()));
    r.query.push(("X-Amz-Credential".into(), credential));
    r.query.push(("X-Amz-Date".into(), t.format(iso8601DateFormat).to_string()));
    r.query.push(("X-Amz-Expires".into(), expires.to_string()));
    r.query.push(("X-Amz-SignedHeaders".into(), signedHeaders));
    if !p.sessionToken.is_empty() {
        r.query.push(("X-Amz-Security-Token".into(), p.sessionToken.into()));
    }
    let (canonHeaders, signedHeaders) = canonicalHeaders(&r, &[], true);
    let canonReq = canonicalRequest(&r, &canonHeaders, &signedHeaders, unsignedPayload);
    let stringToSign = getStringToSignV4(&t, p.location, &canonReq, "s3");
    let key = getSigningKey(p.secretAccessKey, p.location, &t, "s3");
    let signature = hex::encode(sumHMAC(&key, stringToSign.as_bytes()));
    r.query.push(("X-Amz-Signature".into(), signature));
    r.query
}

/// Seed signature of a streaming (aws-chunked) request: signs the headers with the streaming
/// payload marker and returns the seed signature.
pub fn StreamingSignV4(req: &mut SignRequest, p: &SignParams<'_>, t: Timestamp) -> String {
    req.set_header("X-Amz-Content-Sha256", streamingSignAlgorithm);
    signV4With(req, p, "s3", streamingSignAlgorithm, t);
    let auth = req.header("Authorization").unwrap_or("").to_string();
    auth.rsplit("Signature=").next().unwrap_or("").to_string()
}

/// StreamingReader state computing the aws-chunked framing of a payload.
pub struct StreamingChunker {
    secret: String,
    location: String,
    t: Timestamp,
    prevSignature: String,
}

impl StreamingChunker {
    pub fn new(secret: &str, location: &str, t: Timestamp, seedSignature: &str) -> StreamingChunker {
        StreamingChunker { secret: secret.to_string(), location: location.to_string(), t, prevSignature: seedSignature.to_string() }
    }

    /// Frames one chunk (empty `data` produces the final zero-length chunk).
    pub fn chunk(&mut self, data: &[u8]) -> Vec<u8> {
        let scope = getScope(&self.location, &self.t, "s3");
        let sts = format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            streamingPayloadHdr,
            self.t.format(iso8601DateFormat),
            scope,
            self.prevSignature,
            emptySHA256,
            hex::encode(sum256(data))
        );
        let key = getSigningKey(&self.secret, &self.location, &self.t, "s3");
        let sig = hex::encode(sumHMAC(&key, sts.as_bytes()));
        self.prevSignature = sig.clone();
        let mut out = Vec::with_capacity(data.len() + 100);
        out.extend_from_slice(format!("{:x};chunk-signature={}\r\n", data.len(), sig).as_bytes());
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
        out
    }
}

/// Size of the aws-chunked encoding of `dataLen` bytes with `chunkSize` chunks.
pub fn StreamingSize(dataLen: i64, chunkSize: i64) -> i64 {
    let sigLen = 64i64;
    let hdr = |n: i64| -> i64 { format!("{n:x}").len() as i64 + ";chunk-signature=".len() as i64 + sigLen + 2 + 2 };
    let full = dataLen / chunkSize;
    let rem = dataLen % chunkSize;
    let mut size = full * (hdr(chunkSize) + chunkSize);
    if rem > 0 {
        size += hdr(rem) + rem;
    }
    size + hdr(0)
}

// ---------------------------------------------------------------------------------------------
// Signature V2

const signV2Algorithm: &str = "AWS";

fn isV2SubResource(k: &str) -> bool {
    matches!(
        k,
        "acl" | "delete" | "lifecycle" | "location" | "logging" | "notification" | "partNumber" | "policy" | "requestPayment"
            | "response-cache-control" | "response-content-disposition" | "response-content-encoding" | "response-content-language"
            | "response-content-type" | "response-expires" | "torrent" | "uploadId" | "uploads" | "versionId" | "versioning"
            | "versions" | "website" | "cors" | "tagging" | "replication"
    )
}

fn stringToSignV2(req: &SignRequest, expiresOrDate: &str) -> String {
    let mut s = String::new();
    s.push_str(&req.method);
    s.push('\n');
    s.push_str(req.header("Content-Md5").unwrap_or(""));
    s.push('\n');
    s.push_str(req.header("Content-Type").unwrap_or(""));
    s.push('\n');
    s.push_str(expiresOrDate);
    s.push('\n');
    s.push_str(&canonicalAmzHeadersV2(req));
    s.push_str(&canonicalResourceV2(req));
    s
}

/// The x-amz-* headers of a V2 string to sign: lower-cased, sorted, values of one header joined by commas.
fn canonicalAmzHeadersV2(req: &SignRequest) -> String {
    let mut amz: Vec<(String, String)> = req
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
fn canonicalResourceV2(req: &SignRequest) -> String {
    let mut s = encodePath(&req.path).replace("%2F", "/");
    let mut sub: Vec<&(String, String)> = req.query.iter().filter(|(k, _)| isV2SubResource(k)).collect();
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
pub fn SignV2(req: &mut SignRequest, resourcePath: &str, accessKeyID: &str, secretAccessKey: &str, t: Timestamp) {
    if accessKeyID.is_empty() || secretAccessKey.is_empty() {
        return;
    }
    let date = t.format("%a, %d %b %Y %H:%M:%S GMT").to_string();
    req.set_header("Date", &date);
    let mut r = req.clone();
    r.path = resourcePath.to_string();
    // The Date slot of the string to sign is empty when x-amz-date is present.
    let slot = if r.header("X-Amz-Date").is_some() { "" } else { date.as_str() };
    let sts = stringToSignV2(&r, slot);
    let sig = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, hmac_sha1(secretAccessKey.as_bytes(), sts.as_bytes()));
    req.set_header("Authorization", &format!("{signV2Algorithm} {accessKeyID}:{sig}"));
}

/// PreSignV2 returns the query pairs of a V2 presigned URL.
pub fn PreSignV2(req: &SignRequest, resourcePath: &str, accessKeyID: &str, secretAccessKey: &str, expires: i64) -> Vec<(String, String)> {
    if accessKeyID.is_empty() || secretAccessKey.is_empty() {
        return req.query.clone();
    }
    let mut r = req.clone();
    r.path = resourcePath.to_string();
    let sts = stringToSignV2(&r, &expires.to_string());
    let sig = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, hmac_sha1(secretAccessKey.as_bytes(), sts.as_bytes()));
    let mut q = req.query.clone();
    q.push(("AWSAccessKeyId".into(), accessKeyID.into()));
    q.push(("Expires".into(), expires.to_string()));
    q.push(("Signature".into(), sig));
    q
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<sha1::Sha1> as hmac::KeyInit>::new_from_slice(key).expect("hmac accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}
