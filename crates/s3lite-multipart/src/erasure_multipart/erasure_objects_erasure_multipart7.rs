use crate::*;
use crate::internal::hash;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart7 {
    /// The result of a parts listing before the parts are added.
    fn listing_stub(upload: UploadRef<'_>, file_info: &FileInfo, max_parts: i32, part_number_marker: i32) -> ListPartsInfo;
}

impl ErasureObjectsErasureMultipart7 for ErasureObjects {
    /// The result of a parts listing before the parts are added.
    fn listing_stub(upload: UploadRef<'_>, file_info: &FileInfo, max_parts: i32, part_number_marker: i32) -> ListPartsInfo {
        ListPartsInfo {
            bucket: upload.bucket.to_string(),
            object: upload.object.to_string(),
            upload_id: upload.upload_id.to_string(),
            max_parts,
            part_number_marker,
            user_defined: clone_mss(&file_info.metadata),
            checksum_algorithm: file_info.metadata.get(hash::SRV_MULTIPART_CHECKSUM.get()).cloned().unwrap_or_default(),
            checksum_type: file_info.metadata.get(hash::SRV_MULTIPART_CHECKSUM_TYPE.get()).cloned().unwrap_or_default(),
            ..Default::default()
        }
    }
}
