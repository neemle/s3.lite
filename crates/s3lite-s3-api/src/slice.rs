//! Which requests the s3s service answers while the adapter covers a slice of the S3 operations. A request outside the
//! slice, or one that carries a feature the adapter does not implement yet (SSE, tagging, object lock, replication
//! headers), stays on the old router. The table is the spike's measure of what is left to port; it is deleted when the
//! adapter covers everything.
use http::{HeaderMap, Method, Uri};
use std::collections::HashSet;

const LIST_V2_KEYS: [&str; 8] =
    ["list-type", "prefix", "delimiter", "max-keys", "start-after", "continuation-token", "encoding-type", "fetch-owner"];
const NOT_YET: [&str; 7] = [
    "x-amz-server-side-encryption",
    "x-amz-copy-source",
    "x-amz-tagging",
    "x-amz-object-lock",
    "x-amz-bucket-object-lock",
    "x-amz-snowball",
    "x-minio-",
];
const NOT_YET_EXACT: [&str; 1] = ["x-amz-write-offset-bytes"];

enum Kind {
    Root,
    Bucket,
    Object,
    Reserved,
}

pub(crate) fn claims(m: &Method, uri: &Uri, h: &HeaderMap) -> bool {
    if carries_unported_feature(h) {
        return false;
    }
    let keys = query_keys(uri);
    match kind_of(uri.path()) {
        Kind::Reserved => false,
        Kind::Root => m == Method::GET && keys.is_empty(),
        Kind::Bucket => bucket_op(m, uri, &keys),
        Kind::Object => object_op(m, &keys),
    }
}

fn carries_unported_feature(h: &HeaderMap) -> bool {
    h.keys().any(|k| {
        let n = k.as_str();
        NOT_YET.iter().any(|p| n.starts_with(p)) || NOT_YET_EXACT.contains(&n)
    })
}

fn kind_of(path: &str) -> Kind {
    let p = path.trim_start_matches('/');
    if p.is_empty() {
        return Kind::Root;
    }
    if p == "minio" || p.starts_with("minio/") || p.starts_with(".minio.sys") || path.starts_with("//") {
        return Kind::Reserved;
    }
    match p.split_once('/') {
        None | Some((_, "")) => Kind::Bucket,
        Some(_) => Kind::Object,
    }
}

/// The sub-resource and parameter names of the query; the presigned-URL parameters (SigV4 `X-Amz-*`, SigV2 `AWSAccessKeyId`,
/// `Signature`, `Expires`) and the SDK `x-id` marker are not part of the operation.
fn query_keys(uri: &Uri) -> HashSet<String> {
    let q = uri.query().unwrap_or("");
    q.split('&')
        .filter(|s| !s.is_empty())
        .map(|s| s.split('=').next().unwrap_or("").to_string())
        .filter(|k| !is_auth_param(k))
        .collect()
}

fn is_auth_param(k: &str) -> bool {
    let l = k.to_ascii_lowercase();
    l.starts_with("x-amz-") || l == "awsaccesskeyid" || l == "signature" || l == "expires" || l == "x-id"
}

fn only(keys: &HashSet<String>, allowed: &[&str]) -> bool {
    keys.iter().all(|k| allowed.contains(&k.as_str()))
}

fn exactly(keys: &HashSet<String>, wanted: &[&str]) -> bool {
    keys.len() == wanted.len() && only(keys, wanted)
}

fn bucket_op(m: &Method, uri: &Uri, keys: &HashSet<String>) -> bool {
    match *m {
        Method::PUT | Method::HEAD | Method::DELETE => keys.is_empty(),
        Method::GET => {
            let v2 = uri.query().unwrap_or("").split('&').any(|p| p == "list-type=2");
            v2 && only(keys, &LIST_V2_KEYS)
        }
        _ => false,
    }
}

fn object_op(m: &Method, keys: &HashSet<String>) -> bool {
    match *m {
        Method::GET | Method::HEAD => only(keys, &["versionId"]),
        Method::PUT => keys.is_empty() || exactly(keys, &["partNumber", "uploadId"]),
        Method::DELETE => only(keys, &["versionId"]) || exactly(keys, &["uploadId"]),
        Method::POST => exactly(keys, &["uploads"]) || exactly(keys, &["uploadId"]),
        _ => false,
    }
}
