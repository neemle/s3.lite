//! PORT OF go-src/cmd/bucket-lifecycle-incomplete.go (174 lines)
#![warn(unused_must_use)]
use s3lite_types::cmd::ObjectInfo;
use s3lite_ctx::Ctx;
use std::sync::atomic::AtomicI64;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::internal::event;











// ilmExpiryEventName is the notification of an expiry that completed. An
// expiry that addressed no version ID (Expiration of a latest version in a
// versioned or suspended bucket) and whose result is a delete marker created
// that marker, also when the marker takes the null version ID of the version
// it replaces. Any other expiry removed the version it addressed, also when
// that version was itself a delete marker.
pub fn ilm_expiry_event_name(requested_version_id: &str, result: &ObjectInfo) -> event::Name {
    if requested_version_id.is_empty() && result.delete_marker {
        return event::OBJECT_REMOVED_DELETE_MARKER_CREATED;
    }
    event::OBJECT_REMOVED_DELETE
}
