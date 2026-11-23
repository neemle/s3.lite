use s3lite_time::Timestamp;
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use super::*;
use crate::prelude::*;
use futures::StreamExt;
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use crate::internal::http as xhttp;

// Pass the stored tag value explicitly: ObjectInfo.UserDefined excludes it,
// whereas FileInfo.Metadata retains the raw storage key.
pub fn reconcile_stored_object_tags(metadata: &mut HashMap<String, String>, stored_tags: &str, stored_timestamp: impl AsRef<str>) {
    let stored_timestamp: &str = stored_timestamp.as_ref();
    let key = tagging_timestamp_key();
    let Ok(stamp) = time_parse_rfc3339_nano(stored_timestamp) else {
        return;
    };
    let incoming = time_parse_rfc3339_nano(metadata.get(&key).map_or("", std::string::String::as_str));
    if incoming.is_err() || !(stamp < *incoming.as_ref().unwrap()) {
        metadata.insert(key, stored_timestamp.to_string());
        metadata.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), stored_tags.to_string());
    }
}

// Local metadata mutations must advance the revision they overwrite, even when
// a request's clock or lock acquisition order is behind the stored revision.
// Replica writes use reconcileStoredObjectTags instead of minting a revision.
pub fn monotonic_metadata_timestamp(incoming: &str, stored: &str) -> String {
    let Ok(requested) = time_parse_rfc3339_nano(incoming) else {
        return incoming.to_string();
    };
    let current = time_parse_rfc3339_nano(stored);
    if current.is_err() || requested > *current.as_ref().unwrap() {
        return incoming.to_string();
    }
    (current.unwrap() + chrono::Duration::nanoseconds(1)).to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
}

// time.Parse(time.RFC3339Nano, s)
pub fn time_parse_rfc3339_nano(text: &str) -> Result<Timestamp> {
    Ok(Timestamp(DateTime::parse_from_rfc3339(text)?.with_timezone(&Utc)))
}

// The metadata key that orders the revisions of the tags of an object.
pub fn tagging_timestamp_key() -> String {
    format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}")
}
