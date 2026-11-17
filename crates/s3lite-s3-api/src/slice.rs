//! Which requests the s3s service answers while the adapter covers a slice of the S3 operations. A request outside the
//! slice, or one that carries a feature the adapter does not implement yet (SSE, tagging, object lock, replication
//! headers), stays on the old router. The table is the spike's measure of what is left to port; it is deleted when the
//! adapter covers everything.
use http::{HeaderMap, Method, Uri};
use s3lite_kernel::domain::kernel::objnames::sysReservedBucket;
use std::collections::HashSet;

const NOT_YET: [&str; 7] = [
    "x-amz-server-side-encryption",
    "x-amz-copy-source",
    "x-amz-tagging",
    "x-amz-object-lock",
    "x-amz-bucket-object-lock",
    "x-amz-snowball",
    "x-minio-",
];
/// What stays on the old router even for the operations that serve SSE, tagging, object lock and the replication sentinels
/// themselves (the write pipeline): copies and the snowball extract.
const OLD_ROUTER_ONLY: [&str; 1] = ["x-amz-snowball"];
/// The header of the snowball extract (`PutObjectsSnowball`, batch replicate): the old router unpacks the tar only when it is `true`.
const SNOWBALL_EXTRACT: &str = "x-amz-meta-snowball-auto-extract";
/// The sub-resources of an object that GetObject and HeadObject do not serve (tagging, ACL, retention, legal hold, lambda,
/// torrent, parts listing, select); any other query parameter is ignored by a read, like S3 does.
const OBJECT_SUBRESOURCES: [&str; 8] = ["acl", "tagging", "retention", "legal-hold", "lambdaArn", "torrent", "uploadId", "select"];

/// A read of a file inside a zip archive stays on the old router (the extension is not part of the S3 surface).
const ARCHIVE_EXTRACT: [&str; 2] = ["x-minio-extract", "x-s3lite-extract"];

enum Kind {
    Root,
    Bucket,
    Object,
    Reserved,
}

pub(crate) fn claims(m: &Method, uri: &Uri, h: &HeaderMap) -> bool {
    let keys = query_keys(uri);
    let kind = kind_of(uri.path());
    let place = match kind {
        Kind::Object => Some(true),
        Kind::Bucket => Some(false),
        _ => None,
    };
    if let Some(on_object) = place
        && let Some(claimed) = crate::slice_del::claims(m, on_object, &keys)
    {
        return claimed;
    }
    if *m == Method::OPTIONS {
        return is_preflight(h) && !matches!(kind, Kind::Reserved); // the CORS layer of the front answers it
    }
    // The service root and the buckets: listings, bucket lifecycle and bucket sub-resources, whatever headers they carry.
    if matches!(kind, Kind::Root | Kind::Bucket) && crate::slice_bucket::serves(m, matches!(kind, Kind::Bucket), is_v2(uri), &keys) {
        return true;
    }
    claims_by_shape(m, h, (&kind, &keys))
}

/// The shape of the request (method, sub-resources, headers) against what the adapter serves.
fn claims_by_shape(m: &Method, h: &HeaderMap, (kind, keys): (&Kind, &HashSet<String>)) -> bool {
    if matches!(kind, Kind::Object) && is_write(m, keys) {
        return !carries_old_router_only(h); // the write path serves SSE, tagging, object lock and replication headers itself
    }
    if matches!(kind, Kind::Bucket) && config_op(m, keys) {
        return true; // the bucket configuration operations carry no pipeline headers
    }
    // A restore request is answered whatever other headers it carries (the old handler ignored them as well).
    let restore = *m == Method::POST && keys.contains("restore");
    if carries_unported_feature(m, keys, h) && !restore {
        return false;
    }
    match kind {
        Kind::Reserved => false,
        Kind::Root => false,
        Kind::Bucket => bucket_op(m, h, keys),
        Kind::Object => object_op(m, keys),
    }
}

/// A CORS preflight request: `Origin` and `Access-Control-Request-Method`.
fn is_preflight(h: &HeaderMap) -> bool {
    h.contains_key(http::header::ORIGIN) && h.contains_key(http::header::ACCESS_CONTROL_REQUEST_METHOD)
}

/// PutObject, UploadPart, CreateMultipartUpload and CompleteMultipartUpload: the operations of the write pipeline.
fn is_write(m: &Method, keys: &HashSet<String>) -> bool {
    match *m {
        // `?versionId` on a PUT is what a replication target receives: the version is written under that id
        Method::PUT => keys.is_empty() || exactly(keys, &["versionId"]) || exactly(keys, &["partNumber", "uploadId"]),
        // a replicated multipart upload keeps the version id of its source: `?uploads&versionId=`
        Method::POST => exactly(keys, &["uploads"]) || exactly(keys, &["uploads", "versionId"]) || exactly(keys, &["uploadId"]),
        _ => false,
    }
}

fn carries_old_router_only(h: &HeaderMap) -> bool {
    let extract = h.get(SNOWBALL_EXTRACT).is_some_and(|v| v.as_bytes() == b"true");
    extract
        || h.keys().any(|k| {
            let n = k.as_str();
            OLD_ROUTER_ONLY.iter().any(|p| n.starts_with(p))
        })
}

fn carries_unported_feature(m: &Method, keys: &HashSet<String>, h: &HeaderMap) -> bool {
    let read = matches!(*m, Method::GET | Method::HEAD) || (*m == Method::POST && keys.contains("select"));
    if read {
        return ARCHIVE_EXTRACT.iter().any(|name| h.contains_key(*name));
    }
    h.keys().any(|k| NOT_YET.iter().any(|p| k.as_str().starts_with(p)))
}

fn kind_of(path: &str) -> Kind {
    let p = path.trim_start_matches('/');
    if p.is_empty() {
        return Kind::Root;
    }
    if p == sysReservedBucket || p.starts_with(&format!("{sysReservedBucket}/")) || path.starts_with("//") {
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

/// The bucket sub-resources of the configuration operations (cfg_*.rs) per method.
const CONFIG_GET: [&str; 8] = ["policy", "policyStatus", "lifecycle", "encryption", "object-lock", "replication", "notification", "cors"];
const CONFIG_PUT: [&str; 7] = ["policy", "lifecycle", "encryption", "object-lock", "replication", "notification", "cors"];
const CONFIG_DELETE: [&str; 5] = ["policy", "lifecycle", "encryption", "replication", "cors"];

/// A bucket configuration operation: the sub-resource alone (a lifecycle read may carry the `withUpdatedAt` marker of the
/// legacy clients, which s3s ignores like any unknown parameter).
fn config_op(m: &Method, keys: &HashSet<String>) -> bool {
    let table: &[&str] = match *m {
        Method::GET => &CONFIG_GET,
        Method::PUT => &CONFIG_PUT,
        Method::DELETE => &CONFIG_DELETE,
        _ => return false,
    };
    let lifecycle_read = *m == Method::GET && keys.contains("lifecycle") && only(keys, &["lifecycle", "withUpdatedAt"]);
    lifecycle_read || table.iter().any(|sub| exactly(keys, &[*sub]))
}

fn only(keys: &HashSet<String>, allowed: &[&str]) -> bool {
    keys.iter().all(|k| allowed.contains(&k.as_str()))
}

fn exactly(keys: &HashSet<String>, wanted: &[&str]) -> bool {
    keys.len() == wanted.len() && only(keys, wanted)
}

fn bucket_op(m: &Method, h: &HeaderMap, keys: &HashSet<String>) -> bool {
    match *m {
        Method::POST => keys.is_empty() && is_form_upload(h),
        Method::GET => list_uploads(keys),
        _ => false,
    }
}

/// ListObjectsV2 is the listing that names `list-type=2`.
fn is_v2(uri: &Uri) -> bool {
    uri.query().unwrap_or("").split('&').any(|p| p == "list-type=2")
}

/// ListMultipartUploads: `?uploads` with its paging parameters.
fn list_uploads(keys: &HashSet<String>) -> bool {
    keys.contains("uploads") && only(keys, &["uploads", "prefix", "delimiter", "key-marker", "upload-id-marker", "max-uploads", "encoding-type"])
}

/// ListParts: `?uploadId` with its paging parameters.
fn list_parts(keys: &HashSet<String>) -> bool {
    keys.contains("uploadId") && only(keys, &["uploadId", "max-parts", "part-number-marker", "encoding-type"])
}

fn object_op(m: &Method, keys: &HashSet<String>) -> bool {
    match *m {
        Method::GET if keys.contains("attributes") => only(keys, &["attributes", "versionId"]),
        Method::GET if keys.contains("uploadId") => list_parts(keys),
        Method::GET | Method::HEAD => !keys.iter().any(|k| OBJECT_SUBRESOURCES.contains(&k.as_str())),
        Method::PUT => keys.is_empty() || exactly(keys, &["versionId"]) || exactly(keys, &["partNumber", "uploadId"]),
        Method::DELETE => exactly(keys, &["uploadId"]),
        Method::POST if keys.contains("restore") => only(keys, &["restore", "versionId"]),
        Method::POST => {
            exactly(keys, &["uploads"])
                || exactly(keys, &["uploads", "versionId"])
                || exactly(keys, &["uploadId"])
                || exactly(keys, &["select", "select-type"])
        }
        _ => false,
    }
}

/// A browser form upload (POST object): `multipart/form-data` to the bucket.
fn is_form_upload(h: &HeaderMap) -> bool {
    h.get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim_start().to_ascii_lowercase().starts_with("multipart/form-data"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_with(header: Option<(&'static str, &'static str)>) -> bool {
        let mut h = HeaderMap::new();
        if let Some((k, v)) = header {
            h.insert(k, v.parse().unwrap());
        }
        claims(&Method::PUT, &"/bucket/snowball.tar".parse().unwrap(), &h)
    }

    #[test]
    fn a_plain_put_object_is_served_by_s3s() {
        assert!(put_with(None));
    }

    #[test]
    fn the_snowball_extract_put_stays_on_the_old_router() {
        assert!(!put_with(Some((SNOWBALL_EXTRACT, "true"))));
        assert!(!put_with(Some(("x-amz-snowball-extract", "true"))));
    }

    fn claimed(method: Method, target: &str) -> bool {
        claims(&method, &target.parse().unwrap(), &HeaderMap::new())
    }

    /// What the replication client sends to a target: every one of these shapes must be answered by s3s, the old router
    /// has no S3 write routes any more.
    #[test]
    fn the_requests_of_the_replication_client_are_claimed() {
        let id = "versionId=00000000-0000-0000-0000-000000000001";
        assert!(claimed(Method::PUT, &format!("/b/k?{id}"))); // PutObject and the metadata CopyObject
        assert!(claimed(Method::POST, &format!("/b/k?uploads&{id}"))); // CreateMultipartUpload
        assert!(claimed(Method::PUT, "/b/k?partNumber=1&uploadId=u")); // UploadPart
        assert!(claimed(Method::POST, "/b/k?uploadId=u")); // CompleteMultipartUpload
        assert!(claimed(Method::DELETE, &format!("/b/k?{id}"))); // DeleteObject of a version
        assert!(claimed(Method::PUT, &format!("/b/k?tagging&{id}")));
        assert!(claimed(Method::PUT, &format!("/b/k?retention&{id}")));
        assert!(claimed(Method::PUT, &format!("/b/k?legal-hold&{id}")));
    }

    #[test]
    fn an_extract_header_that_is_not_true_is_an_ordinary_put() {
        assert!(put_with(Some((SNOWBALL_EXTRACT, "false"))));
    }
}
