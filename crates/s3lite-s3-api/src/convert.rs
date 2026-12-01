//! Conversions between our object-layer types and the s3s DTOs.
use s3lite_time::Timestamp;
use s3s::dto::ETag;
use std::time::SystemTime;

/// A stored instant as an s3s timestamp.
pub(crate) fn ts(timestamp: &Timestamp) -> s3s::dto::Timestamp {
    s3s::dto::Timestamp::from(SystemTime::from(timestamp.0))
}

/// A stored ETag (hex or `hex-N`, without quotes) as an s3s ETag.
pub(crate) fn etag(text: &str) -> Option<ETag> {
    let trimmed = text.trim_matches('"');
    (!trimmed.is_empty()).then(|| ETag::Strong(trimmed.to_string()))
}

pub(crate) fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

#[cfg(test)]
mod tests;
