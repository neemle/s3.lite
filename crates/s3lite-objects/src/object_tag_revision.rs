use s3lite_time::Timestamp;
use chrono::{DateTime, Utc};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::reloc::replication::TAGGING_TIMESTAMP;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_service_core::prelude::Result;
use std::collections::HashMap;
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
