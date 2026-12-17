use s3lite_msgp::wire_string_to_bytes;
use s3lite_stored_model::{DeleteMarker, VersionId};
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::xl_storage_delete_marker::delete_marker_metadata;

/// The delete marker of `info`. The server keeps the entries of a marker in the order of a map that is made for each
/// write, which is no order to keep: they are sorted by key.
pub(super) fn of(info: &FileInfo, id: [u8; 16]) -> DeleteMarker {
    let mut system: Vec<(Vec<u8>, Vec<u8>)> = delete_marker_metadata(info.clone())
        .into_iter()
        .map(|(key, value)| (wire_string_to_bytes(&key).into_owned(), value))
        .collect();
    system.sort();
    DeleteMarker {
        id: VersionId(id),
        modified_ns: info.mod_time.unix_nanos(),
        system: Some(system),
    }
}
