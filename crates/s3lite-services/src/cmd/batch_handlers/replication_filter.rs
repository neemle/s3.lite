use s3lite_time::Timestamp;
use super::super::*;
use crate::prelude::*;
use crate::s3_client::pkg::tags;
use crate::internal::http as xhttp;
use super::*;

/// The filter of a replication job: which of the objects found at the source the job takes along.
pub(super) struct ObjectFilter(BatchReplicateFilter);

impl ObjectFilter {
    pub(super) fn new(filter: &BatchReplicateFilter) -> Self {
        ObjectFilter(filter.clone())
    }

    pub(super) fn has_tags(&self) -> bool {
        !self.0.tags.is_empty()
    }

    pub(super) fn has_metadata(&self) -> bool {
        !self.0.metadata.is_empty()
    }

    /// Whether the metadata filter looks at the storage class only, which a listing reports already.
    pub(super) fn only_storage_class(&self) -> bool {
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

    /// Whether a pull leaves the object out: its age or date is outside the bounds of the filter, or it matches the tag
    /// or metadata filter.
    pub(super) fn skips_pulled(&self, object: &ObjectInfo) -> bool {
        if self.excluded_by_age(object.mod_time) {
            return true;
        }
        if self.has_tags() {
            return self.matches_tags(&object.user_tags);
        }
        self.matches_metadata(&object.user_defined)
    }

    /// Whether a push takes the version along. Without a tag or metadata filter, a push to or from an S3 service takes
    /// every version and any other push mirrors the latest one only.
    pub(super) fn selects_for_push(&self, info: &FileInfo, involves_s3: bool) -> bool {
        if self.excluded_by_age(info.mod_time) {
            return false;
        }
        if self.has_tags() {
            return self.matches_tags(info.metadata.get(xhttp::AMZ_OBJECT_TAGGING).map_or("", String::as_str));
        }
        if self.has_metadata() {
            return self.matches_metadata(&info.metadata);
        }
        !involves_s3 || info.is_latest
    }
}

/// Whether one of the `filters` matches one of the key/value `pairs`.
fn any_pair_matches<'a>(filters: &[BatchJobKV], pairs: impl Iterator<Item = (&'a String, &'a String)> + Clone) -> bool {
    filters.iter().any(|filter| pairs.clone().any(|(key, value)| filter.match_(&BatchJobKV { key: key.clone(), value: value.clone(), ..Default::default() })))
}
