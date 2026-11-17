//! Conversions between our object-layer types and the s3s DTOs.
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectInfo;
use s3s::dto::{ETag, Metadata};
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

const META_PREFIX: &str = "x-amz-meta-";

/// A stored instant as an s3s timestamp.
pub(crate) fn ts(t: &Timestamp) -> s3s::dto::Timestamp {
    s3s::dto::Timestamp::from(SystemTime::from(t.0))
}

/// The same instant truncated to whole seconds (the precision of HTTP dates), for the conditional requests.
pub(crate) fn ts_secs(t: &Timestamp) -> s3s::dto::Timestamp {
    let secs = t.0.timestamp().max(0) as u64;
    s3s::dto::Timestamp::from(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
}

/// A stored ETag (hex or `hex-N`, without quotes) as an s3s ETag.
pub(crate) fn etag(s: &str) -> Option<ETag> {
    let v = s.trim_matches('"');
    (!v.is_empty()).then(|| ETag::Strong(v.to_string()))
}

pub(crate) fn non_empty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

/// The user metadata of an object: the `x-amz-meta-*` entries without the prefix (s3s adds it on the wire).
pub(crate) fn user_metadata(ud: &HashMap<String, String>) -> Option<Metadata> {
    let m: Metadata = ud
        .iter()
        .filter_map(|(k, v)| {
            let lower = k.to_ascii_lowercase();
            lower.strip_prefix(META_PREFIX).map(|name| (name.to_string(), v.clone()))
        })
        .collect();
    (!m.is_empty()).then_some(m)
}

/// A system metadata entry (`content-disposition`, ...) of the stored map, whatever the case of its key.
pub(crate) fn sys_meta(ud: &HashMap<String, String>, name: &str) -> Option<String> {
    ud.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone())
}

/// An object whose stored bytes are not the client's bytes (SSE, compression): the adapter has no decode stage yet.
pub(crate) fn needs_pipeline(oi: &ObjectInfo) -> bool {
    oi.UserDefined.keys().any(|k| {
        let l = k.to_ascii_lowercase();
        l.starts_with("x-minio-internal-server-side-encryption")
            || l.starts_with("x-minio-internal-compression")
            || l.starts_with("x-amz-server-side-encryption")
    })
}
