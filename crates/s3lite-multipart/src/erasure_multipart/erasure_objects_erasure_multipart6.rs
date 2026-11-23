use crate::prelude::*;
use crate::*;
use crate::erasure_multipart::read_part::part_info_of;
use crate::erasure_multipart::parts_listing::PartsListing;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart6 {
    // ListObjectParts - lists all previously uploaded parts for a given
    // object and uploadID.  Takes additional input of part-number-marker
    // to indicate where the listing should begin from.
    //
    // Implements S3 compatible ListObjectParts API. The resulting
    // ListPartsInfo structure is marshaled directly into XML and
    // replied back to the client.
    async fn list_object_parts(&self, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo>;
}

impl ErasureObjectsErasureMultipart6 for ErasureObjects {

    // ListObjectParts - lists all previously uploaded parts for a given
    // object and uploadID.  Takes additional input of part-number-marker
    // to indicate where the listing should begin from.
    //
    // Implements S3 compatible ListObjectParts API. The resulting
    // ListPartsInfo structure is marshaled directly into XML and
    // replied back to the client.
    async fn list_object_parts(&self, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        let UploadRef { bucket, object, upload_id } = upload;
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "ListObjectParts", object, self);
        }

        let (file_info, _) = match self.check_upload_id_exists(bucket, object, upload_id, false).await {
            Ok(found) => found,
            Err(error) => return Err(to_object_err(error, &[bucket, object, upload_id])),
        };

        // Limit output to maxPartsList.
        let max_parts = page.max_parts.min(MAX_PARTS_LIST as i32);
        let part_number_marker = page.part_number_marker.max(0);

        let mut result = Self::listing_stub(upload, &file_info, max_parts, part_number_marker);
        if max_parts == 0 {
            return Ok(result);
        }

        let listing = PartsListing::new(self, upload, &file_info);
        let part_numbers = listing.part_numbers_after(part_number_marker).await?;
        if part_numbers.is_empty() {
            return Ok(result);
        }

        // Read parts in quorum
        let stored_parts = listing.read(&part_numbers).await?;
        result.parts = stored_parts.iter().take(max_parts as usize).map(part_info_of).collect();
        if stored_parts.len() > result.parts.len() {
            result.is_truncated = true;
            // Make sure to fill next part number marker if IsTruncated is true for subsequent listing.
            result.next_part_number_marker = result.parts[result.parts.len() - 1].part_number;
        }

        Ok(result)
    }
}
