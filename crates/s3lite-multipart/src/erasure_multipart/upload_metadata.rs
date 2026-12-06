use crate::prelude::*;
use crate::*;
use crate::internal::http as xhttp;
use base64::engine::general_purpose::STANDARD as StdEncoding;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::internal::config::storageclass;
use crate::internal::hash;
use crate::pkg::mimedb;

/// The file info of a new upload with the given data and parity drive counts.
pub(super) fn new_upload_file_info(bucket: &str, object: &str, options: &ObjectOptions, drive_counts: (i32, i32), user_defined: &mut HashMap<String, String>) -> FileInfo {
    let mut file_info = new_file_info(&path_join(&[bucket, object]), drive_counts.0 as isize, drive_counts.1 as isize);
    file_info.version_id = options.version_id.clone();
    if options.versioned && file_info.version_id.is_empty() {
        file_info.version_id = must_get_uuid();
    }
    file_info.data_dir = must_get_uuid();
    if let Some(checksum) = take_replicated_checksum(user_defined) {
        file_info.checksum = Some(checksum);
    }
    file_info
}

/// The encrypted checksum a replication request carries, removed from the metadata.
pub(super) fn take_replicated_checksum(user_defined: &mut HashMap<String, String>) -> Option<Vec<u8>> {
    let encoded = user_defined.get(REPLICATION_SSEC_CHECKSUM_HEADER.get()).cloned().unwrap_or_default();
    if encoded.is_empty() {
        return None;
    }
    user_defined.remove(REPLICATION_SSEC_CHECKSUM_HEADER.get());
    StdEncoding.decode(&encoded).ok()
}

/// Adds the content type, drops the standard storage class and records the checksum algorithm of the upload.
pub(super) fn complete_upload_metadata(object: &str, options: &ObjectOptions, user_defined: &mut HashMap<String, String>) {
    // Guess content-type from the extension if possible.
    if user_defined.get("content-type").cloned().unwrap_or_default().is_empty() {
        user_defined.insert("content-type".to_string(), mimedb::type_by_extension(crate::domain::kernel::pathx::ext(object)));
    }

    // if storageClass is standard no need to save it as part of metadata.
    if user_defined.get(xhttp::AMZ_STORAGE_CLASS).cloned().unwrap_or_default() == storageclass::STANDARD {
        user_defined.remove(xhttp::AMZ_STORAGE_CLASS);
    }

    if let Some(wanted) = &options.want_checksum
        && wanted.type_.is_set()
    {
        user_defined.insert(hash::SRV_MULTIPART_CHECKSUM.get().to_string(), wanted.type_.string());
        user_defined.insert(hash::SRV_MULTIPART_CHECKSUM_TYPE.get().to_string(), wanted.type_.obj_type());
    }
}
