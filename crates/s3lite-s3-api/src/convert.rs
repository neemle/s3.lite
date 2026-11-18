//! Conversions between our object-layer types and the s3s DTOs.
use s3lite_time::Timestamp;
use s3s::dto::ETag;
use std::time::SystemTime;

/// A stored instant as an s3s timestamp.
pub(crate) fn ts(t: &Timestamp) -> s3s::dto::Timestamp {
    s3s::dto::Timestamp::from(SystemTime::from(t.0))
}

/// A stored ETag (hex or `hex-N`, without quotes) as an s3s ETag.
pub(crate) fn etag(text: &str) -> Option<ETag> {
    let v = text.trim_matches('"');
    (!v.is_empty()).then(|| ETag::Strong(v.to_string()))
}

pub(crate) fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}
