use crate::erasure_multipart::part_01_io_writer::MultipartListEntry;
use s3lite_types::cmd::{ListMultipartsInfo, MultipartInfo};
use s3lite_types::reloc::erasure::multipart_marker_time;
use s3lite_types::reloc::misc::MAX_UPLOADS_LIST;
use std::collections::HashSet;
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
use s3lite_time::Timestamp;

/// The prefix, markers, delimiter and page size of a multipart uploads listing.
#[derive(Clone, Copy)]
pub struct UploadsPagination<'a> {
    pub prefix: &'a str,
    pub key_marker: &'a str,
    pub upload_id_marker: &'a str,
    pub delimiter: &'a str,
    pub max_uploads: i32,
}

impl UploadsPagination<'_> {
    // paginate applies the S3 ordering, prefix, delimiter, marker,
    // and page rules exactly once after all pools and sets have been merged.
    pub fn paginate(&self, uploads: Vec<MultipartInfo>) -> ListMultipartsInfo {
        let max_uploads = self.max_uploads.min(MAX_UPLOADS_LIST as i32);
        let mut result = ListMultipartsInfo {
            max_uploads,
            key_marker: self.key_marker.to_string(),
            upload_id_marker: self.upload_id_marker.to_string(),
            prefix: self.prefix.to_string(),
            delimiter: self.delimiter.to_string(),
            ..Default::default()
        };
        if max_uploads <= 0 {
            return result;
        }

        let entries = self.entries(&Self::deduplicated_sorted(uploads));
        Self::fill_page(&mut result, &entries, max_uploads as usize);
        result
    }

    fn deduplicated_sorted(uploads: Vec<MultipartInfo>) -> Vec<MultipartInfo> {
        let mut seen_uploads: HashSet<String> = HashSet::with_capacity(uploads.len());
        let mut unique: Vec<MultipartInfo> = uploads.into_iter().filter(|upload| seen_uploads.insert(format!("{}\x00{}\x00{}", upload.bucket, upload.object, upload.upload_id))).collect();
        unique.sort_by(|left, right| left.object.cmp(&right.object).then_with(|| left.initiated.cmp(&right.initiated)).then_with(|| left.upload_id.cmp(&right.upload_id)));
        unique
    }

    /// The uploads and common prefixes that follow the markers, in listing order.
    fn entries(&self, sorted: &[MultipartInfo]) -> Vec<MultipartListEntry> {
        let marker_time = multipart_marker_time(self.upload_id_marker).unwrap_or_default();
        let mut seen_prefixes: HashSet<String> = HashSet::new();
        let mut entries: Vec<MultipartListEntry> = Vec::with_capacity(sorted.len());
        for upload in sorted.iter().filter(|upload| upload.object.starts_with(self.prefix) && !self.is_before_markers(upload, marker_time)) {
            let Some(common_prefix) = self.common_prefix_of(upload) else {
                entries.push(MultipartListEntry { upload: Some(upload.clone()), common_prefix: String::new() });
                continue;
            };
            let is_listed_before = !self.key_marker.is_empty() && common_prefix.as_str() <= self.key_marker;
            if !is_listed_before && seen_prefixes.insert(common_prefix.clone()) {
                entries.push(MultipartListEntry { upload: None, common_prefix });
            }
        }
        entries
    }

    fn is_before_markers(&self, upload: &MultipartInfo, marker_time: Timestamp) -> bool {
        if self.key_marker.is_empty() {
            return false;
        }
        match upload.object.as_str().cmp(self.key_marker) {
            std::cmp::Ordering::Less => true,
            std::cmp::Ordering::Equal => {
                self.upload_id_marker.is_empty() || upload.initiated < marker_time || (upload.initiated == marker_time && upload.upload_id.as_str() <= self.upload_id_marker)
            }
            std::cmp::Ordering::Greater => false,
        }
    }

    /// The common prefix an upload rolls up into, when the listing has a delimiter that occurs after the prefix.
    fn common_prefix_of(&self, upload: &MultipartInfo) -> Option<String> {
        if self.delimiter.is_empty() {
            return None;
        }
        let remainder = upload.object.strip_prefix(self.prefix).unwrap_or(&upload.object);
        remainder.find(self.delimiter).map(|position| format!("{}{}", self.prefix, &remainder[..position + self.delimiter.len()]))
    }

    fn fill_page(result: &mut ListMultipartsInfo, entries: &[MultipartListEntry], max_uploads: usize) {
        let page_size = max_uploads.min(entries.len());
        for entry in &entries[..page_size] {
            match &entry.upload {
                Some(upload) => result.uploads.push(upload.clone()),
                None => result.common_prefixes.push(entry.common_prefix.clone()),
            }
        }
        result.is_truncated = page_size < entries.len();
        if result.is_truncated && page_size > 0 {
            let last = &entries[page_size - 1];
            match &last.upload {
                Some(upload) => {
                    result.next_key_marker = upload.object.clone();
                    result.next_upload_id_marker = upload.upload_id.clone();
                }
                None => result.next_key_marker = last.common_prefix.clone(),
            }
        }
    }
}
