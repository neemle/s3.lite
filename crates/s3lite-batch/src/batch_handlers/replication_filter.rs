use s3lite_time::Timestamp;
use crate::batch_handlers::part_01_global_batch_config::batch_time_since;
use crate::batch_replicate::BatchReplicateFilter;
use s3lite_service_core::cmd::{older_than, strings_has_prefix_fold};
use s3lite_service_core::cmd::replication_types::is_standard_header;
use s3lite_types::cmd::{FileInfo, ObjectInfo};
use s3lite_types::domain::types::batch_job_common_types::BatchJobKV;
use s3lite_xl_storage::cmd::mod_time;
use std::collections::HashMap;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::s3_client::pkg::tags;
use crate::internal::http as xhttp;

/// The filter of a replication job: which of the objects found at the source the job takes along.
pub struct ObjectFilter(BatchReplicateFilter);

impl ObjectFilter {
    pub fn new(filter: &BatchReplicateFilter) -> Self {
        ObjectFilter(filter.clone())
    }

    pub fn has_tags(&self) -> bool {
        !self.0.tags.is_empty()
    }

    pub fn has_metadata(&self) -> bool {
        !self.0.metadata.is_empty()
    }

    /// Whether the metadata filter looks at the storage class only, which a listing reports already.
    pub fn only_storage_class(&self) -> bool {
        matches!(self.0.metadata.as_slice(), [only] if only.key.to_lowercase() == xhttp::AMZ_STORAGE_CLASS.to_lowercase())
    }

    /// Whether the object is too new, too old or outside the creation dates of the filter.
    fn excluded_by_age(&self, mod_time: Timestamp) -> bool {
        let filter = &self.0;
        let age = batch_time_since(mod_time);
        let (older_than, newer_than) = (filter.older_than.std_duration(), filter.newer_than.std_duration());
        (older_than > Duration::ZERO && age < older_than)
            || (newer_than > Duration::ZERO && age >= newer_than)
            || (!filter.created_after.is_zero() && filter.created_after > mod_time)
            || (!filter.created_before.is_zero() && filter.created_before < mod_time)
    }

    /// Whether one of the tags of the filter is among the tags in `tag_text` (the encoded tags of an object).
    fn matches_tags(&self, tag_text: &str) -> bool {
        if tag_text.is_empty() {
            return false;
        }
        let Ok(parsed) = tags::parse_object_tags(tag_text) else {
            return false;
        };
        any_pair_matches(&self.0.tags, parsed.to_map().iter())
    }

    /// Whether one of the metadata entries of the filter is among the x-amz-meta and standard headers of an object.
    fn matches_metadata(&self, metadata: &HashMap<String, String>) -> bool {
        let headers = metadata.iter().filter(|(key, _)| strings_has_prefix_fold(key, "x-amz-meta-") || is_standard_header(key));
        any_pair_matches(&self.0.metadata, headers)
    }

    /// The verdict of the tag or metadata filter on an object with the given encoded tags and headers; `None` when the
    /// job has neither filter. The tag filter takes precedence over the metadata filter.
    fn content_verdict(&self, tag_text: &str, metadata: &HashMap<String, String>) -> Option<bool> {
        if self.has_tags() {
            return Some(self.matches_tags(tag_text));
        }
        self.has_metadata().then(|| self.matches_metadata(metadata))
    }

    /// Whether a pull takes the object along: its age and dates are inside the bounds of the filter and it matches the
    /// tag or metadata filter, as for a push.
    pub fn selects_for_pull(&self, object: &ObjectInfo) -> bool {
        !self.excluded_by_age(object.mod_time) && self.content_verdict(&object.user_tags, &object.user_defined).unwrap_or(true)
    }

    /// Whether a push takes the version along. Without a tag or metadata filter, a push between two clusters takes every
    /// version and a push to or from an S3 service mirrors the latest one only (like `mc mirror`).
    pub fn selects_for_push(&self, info: &FileInfo, involves_s3: bool) -> bool {
        if self.excluded_by_age(info.mod_time) {
            return false;
        }
        let tag_text = info.metadata.get(xhttp::AMZ_OBJECT_TAGGING).map_or("", String::as_str);
        self.content_verdict(tag_text, &info.metadata).unwrap_or(!involves_s3 || info.is_latest)
    }
}

/// Whether one of the `filters` matches one of the key/value `pairs`.
fn any_pair_matches<'a>(filters: &[BatchJobKV], pairs: impl Iterator<Item = (&'a String, &'a String)> + Clone) -> bool {
    filters.iter().any(|filter| pairs.clone().any(|(key, value)| filter.match_(&BatchJobKV { key: key.clone(), value: value.clone(), ..Default::default() })))
}
