use s3lite_time::Timestamp;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use crate::tests::signer::constants::{ISO8601_DATE_FORMAT, SIGN_V2_ALGORITHM, SIGN_V4_ALGORITHM, STREAMING_SIGN_ALGORITHM, UNSIGNED_PAYLOAD};
use crate::tests::signer::sign_request::SignRequest;
use crate::tests::signer::signing_scope::SigningScope;
use crate::tests::signer::sign_params::SignParams;

pub fn sum256(data: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().to_vec()
}

pub(crate) fn sum_hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).expect("hmac accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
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

pub(super) fn canonical_request(request: &SignRequest, canon_headers: &str, signed_headers: &str, hashed_payload: &str) -> String {
    let path = if request.path.is_empty() { "/" } else { request.path.as_str() };
    format!("{}\n{}\n{}\n{}\n{}\n{}", request.method, path, canonical_query(&request.query), canon_headers, signed_headers, hashed_payload)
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
pub(crate) fn pre_sign_v4(request: &SignRequest, params: &SignParams<'_>, expires: i64, time: Timestamp) -> Vec<(String, String)> {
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
pub(crate) fn streaming_sign_v4(request: &mut SignRequest, params: &SignParams<'_>, time: Timestamp) -> String {
    request.set_header("X-Amz-Content-Sha256", STREAMING_SIGN_ALGORITHM);
    sign_v4_with(request, params, "s3", STREAMING_SIGN_ALGORITHM, time);
    let auth = request.header("Authorization").unwrap_or("").to_string();
    auth.rsplit("Signature=").next().unwrap_or("").to_string()
}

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
pub(crate) fn sign_v2(request: &mut SignRequest, resource_path: &str, access_key_id: &str, secret_access_key: &str, timestamp: Timestamp) {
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
pub(crate) fn pre_sign_v2(request: &SignRequest, resource_path: &str, access_key_id: &str, secret_access_key: &str, expires: i64) -> Vec<(String, String)> {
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
