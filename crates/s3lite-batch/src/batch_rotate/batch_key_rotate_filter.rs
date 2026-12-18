use crate::{BatchJobKV, FileInfo, is_standard_header, parse_tag_map, strings_has_prefix_fold};
use serde::{Deserialize, Serialize};
use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use crate::internal::crypto;
use crate::batch_rotate::batch_rotate::{any_pair_matches, is_unset, since_ns};

// BatchKeyRotateFilter holds all the filters currently supported for batch replication
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchKeyRotateFilter {
    #[serde(rename = "newerThan", default, with = "crate::domain::types::batch_job_common_types::nanos_duration_ns")]
    pub newer_than: i64, // time.Duration (nanoseconds)
    #[serde(rename = "olderThan", default, with = "crate::domain::types::batch_job_common_types::nanos_duration_ns")]
    pub older_than: i64, // time.Duration (nanoseconds)
    #[serde(rename = "createdAfter", default)]
    pub created_after: Timestamp,
    #[serde(rename = "createdBefore", default)]
    pub created_before: Timestamp,
    #[serde(rename = "tags", default)]
    pub tags: Vec<BatchJobKV>,
    #[serde(rename = "metadata", default)]
    pub metadata: Vec<BatchJobKV>,
    #[serde(rename = "kmskey", default)]
    pub kms_key_id: String,
}

impl BatchKeyRotateFilter {
/// Whether the walk lists the object for rotation: its age and its dates are within the bounds of the filter, and
    /// it matches the tag filter or else the metadata filter or else the KMS key filter, the first of them that is set.
    pub fn selects(&self, info: &FileInfo) -> bool {
        if self.excluded_by_age(info.mod_time) || self.excluded_by_date(info.mod_time) {
            return false;
        }
        if !self.tags.is_empty() {
            return self.matches_tags(info);
        }
        if !self.metadata.is_empty() {
            return self.matches_metadata(info);
        }
        self.matches_kms_key(info)
    }

/// Whether the object is newer than `older_than` or older than `newer_than`.
    fn excluded_by_age(&self, mod_time: Timestamp) -> bool {
        let age = since_ns(mod_time);
        (self.older_than > 0 && age < self.older_than) || (self.newer_than > 0 && age >= self.newer_than)
    }

/// Whether the object was created before `created_after` or after `created_before`.
    fn excluded_by_date(&self, mod_time: Timestamp) -> bool {
        (!is_unset(&self.created_after) && self.created_after > mod_time) || (!is_unset(&self.created_before) && self.created_before < mod_time)
    }

/// Whether the object has one of the tags of the filter.
    fn matches_tags(&self, info: &FileInfo) -> bool {
        let encoded = info.metadata.get(xhttp::AMZ_OBJECT_TAGGING).map_or("", String::as_str);
        parse_tag_map(encoded).is_some_and(|tag_map| any_pair_matches(&self.tags, tag_map.iter()))
    }

/// Whether one of the metadata entries of the filter is among the x-amz-meta and standard headers of the object.
    fn matches_metadata(&self, info: &FileInfo) -> bool {
        let headers = info.metadata.iter().filter(|(key, _)| strings_has_prefix_fold(key, "x-amz-meta-") || is_standard_header(key));
        any_pair_matches(&self.metadata, headers)
    }

fn matches_kms_key(&self, info: &FileInfo) -> bool {
        if self.kms_key_id.is_empty() {
            return true;
        }
        // As in the original server, only a version written with another key is left out.
        info.metadata.get(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID).is_none_or(|key_id| key_id.strip_prefix(crypto::ARN_PREFIX).unwrap_or(key_id) == self.kms_key_id)
    }
}
#[cfg(test)]
#[path = "batch_key_rotate_filter_tests.rs"]
mod batch_key_rotate_filter_tests;
#[cfg(test)]
#[path = "batch_key_rotate_filter_kms_tests.rs"]
mod batch_key_rotate_filter_kms_tests;
