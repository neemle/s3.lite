use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use crate::cmd::meta_decrypter::MetaDecrypter;
use crate::cmd::object_api_datatypes::{ObjectInfo, TransitionedObject};
use crate::cmd::object_api_errors::InvalidRange;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::subsys_log::internal_log_if;
use crate::cmd::xl_storage_format_v1::ObjectPartInfo;
use crate::prelude::{Error, Result};
use crate::reloc::misc::{clean_metadata, extract_e_tag};
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use chrono::Utc;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::amztime;

impl FileInfo {
    // AddObjectPartInfo - add a new object part in order, a part with the same number is replaced.
    pub fn add_object_part_info(&mut self, part_info: ObjectPartInfo) {
        // Update part info if it already exists.
        if let Some(existing) = self.parts.iter_mut().find(|part| part.number == part_info.number) {
            *existing = part_info;
            return;
        }

        // Proceed to include new part info.
        self.parts.push(part_info);

        // Parts in FileInfo should be in sorted order by part number.
        self.parts.sort_by(|left, right| left.number.cmp(&right.number));
    }

    // ObjectToPartOffset - translate offset of an object to offset of its individual part.
    pub fn object_to_part_offset(&self, ctx: &Ctx, offset: i64) -> Result<(usize, i64)> {
        if offset == 0 {
            // Special case - if offset is 0, then partIndex and partOffset are always 0.
            return Ok((0, 0));
        }
        let mut part_offset = offset;
        // Seek until object offset maps to a particular part offset.
        for (i, part) in self.parts.iter().enumerate() {
            // Offset is smaller than size we have reached the proper part offset.
            if part_offset < part.size {
                return Ok((i, part_offset));
            }
            // Continue to towards the next part.
            part_offset -= part.size;
        }
        internal_log_if(ctx, Error::from(InvalidRange::default()), &[]);
        // Offset beyond the size of the object return InvalidRange.
        Err(InvalidRange::default().into())
    }
}

impl FileInfo {
    // HasNegativePartSize reports whether any part claims a negative size.
    //
    // Such metadata is never legitimate, and it is not merely cosmetic: a negative
    // length floors both terms of ShardFileSize to zero, and checkPart's only
    // integrity test is "st.Size() < expectedSize". A zero expectation is therefore
    // satisfied by every file that exists, including a truncated shard, so the part
    // is reported intact and a heal driven by the result skips the repair it should
    // have performed.
    //
    // Note this holds even when the erasure parameters are entirely valid, so
    // FileInfo.IsValid() - the check healing itself trusts - does not catch it.
    pub fn has_negative_part_size(&self) -> bool {
        for part in self.parts.iter() {
            if part.size < 0 {
                return true;
            }
        }
        false
    }

    // IsValid - tells if erasure info fields are valid.
    pub fn is_valid(&self) -> bool {
        if self.deleted {
            // Delete marker has no data, no need to check
            // for erasure coding information
            return true;
        }
        let data_blocks = self.erasure.data_blocks;
        let parity_blocks = self.erasure.parity_blocks;
        let correct_indexes = self.erasure.index > 0 &&
            self.erasure.index <= data_blocks + parity_blocks &&
            self.erasure.distribution.len() == (data_blocks + parity_blocks);
        (data_blocks >= parity_blocks) &&
            (data_blocks > 0) &&
            correct_indexes
    }

    // ToObjectInfo - Converts metadata to object info; `dec` opens the sealed part checksums of an encrypted object. An
    // SSE-C object keeps its part checksums sealed (the customer key is not known here): the request path fills them
    // with `decryptPartsChecksums(headers)`.
    pub fn to_object_info(&self, dec: &dyn MetaDecrypter, bucket: &str, object: &str, versioned: bool) -> ObjectInfo {
        let file_info = self;
        let object = decode_dir_object(object);
        let mut obj_info = file_info.base_object_info(bucket, &object, versioned);

        if let Some(exp) = file_info.metadata.get("expires")
            && let Ok(expiry) = amztime::parse_header(exp) {
                obj_info.expires = Timestamp(expiry.with_timezone(&Utc));
            }

        // Extract etag from metadata.
        obj_info.e_tag = extract_e_tag(&file_info.metadata);

        // Add user tags to the object info
        let tags = file_info.metadata_value(xhttp::AMZ_OBJECT_TAGGING);
        if tags.len() != 0 {
            obj_info.user_tags = tags;
        }

        file_info.fill_replication_info(&mut obj_info);

        obj_info.transitioned_object = TransitionedObject {
            name: file_info.transitioned_obj_name.clone(),
            version_id: file_info.transition_version_id.clone(),
            status: file_info.transition_status.clone(),
            free_version: file_info.tier_free_version(),
            tier: file_info.transition_tier.clone(),
        };

        // etag/md5Sum has already been extracted. We need to
        // remove to avoid it from appearing as part of
        // response headers. e.g, X-Minio-* or X-Amz-*.
        // Tags have also been extracted, we remove that as well.
        obj_info.user_defined = clean_metadata(file_info.metadata.clone());

        // All the parts per object.
        obj_info.parts = file_info.parts.clone();

        obj_info.storage_class = file_info.object_storage_class();

        file_info.fill_restore_status(&mut obj_info);
        obj_info.checksum = file_info.checksum.clone().unwrap_or_default();
        obj_info.decrypt_stored_parts_checksums_with(dec);
        obj_info.inlined = file_info.inline_data();
        // Success.
        obj_info
    }

    // metadataValue - the metadata value of key `k`, empty when it is not set.
    pub(super) fn metadata_value(&self, key: &str) -> String {
        self.metadata.get(key).cloned().unwrap_or_default()
    }

    // baseObjectInfo - the object info fields that are copied straight from the file info.
}
