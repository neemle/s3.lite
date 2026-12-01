use crate::prelude::{Error, Result};
use crate::{
    BatchJobKV, BatchJobSizeFilter, BatchJobYamlErr, ObjectInfo, batch_log_once_if,
    is_standard_header, strings_has_prefix_fold,
};
use serde::{Deserialize, Serialize};
use anyhow::anyhow;
use s3lite_time::Timestamp;
use std::time::Duration;
use s3lite_ctx::Ctx;
use crate::pkg::{wildcard, xtime};
use crate::batch_expire::batch_job_expire_purge::BatchJobExpirePurge;
use crate::batch_expire::parse_tag::{every_filter_matches, parse_tag_map};
use crate::batch_expire::constants::{BATCH_JOB_EXPIRE_DELETED, BATCH_JOB_EXPIRE_OBJECT};

// BatchJobExpireFilter holds all the filters currently supported for batch replication
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobExpireFilter {
    #[serde(skip)]
    pub line: i64,
    #[serde(skip)]
    pub col: i64,
    #[serde(rename = "olderThan", default)]
    pub older_than: xtime::Duration,
    #[serde(rename = "createdBefore", default)]
    pub created_before: Option<Timestamp>,
    #[serde(rename = "tags", default)]
    pub tags: Vec<BatchJobKV>,
    #[serde(rename = "metadata", default)]
    pub metadata: Vec<BatchJobKV>,
    #[serde(rename = "size", default)]
    pub size: BatchJobSizeFilter,
    #[serde(rename = "type", default)]
    pub type_: String,
    #[serde(rename = "name", default)]
    pub name: String,
    #[serde(rename = "purge", default)]
    pub purge: BatchJobExpirePurge,
}

impl BatchJobExpireFilter {
// Matches returns true if obj matches the filter conditions specified in ef.
    pub fn matches(&self, object: &ObjectInfo, now: Timestamp) -> bool {
        self.matches_type(object)
            && self.matches_name_and_age(object, now)
            && self.matches_tags(object)
            && self.matches_metadata(object)
            && self.size.in_range(object.size)
    }

/// Whether the object is of the kind the filter expires: a regular version, or a delete marker.
    fn matches_type(&self, object: &ObjectInfo) -> bool {
        match self.type_.as_str() {
            BATCH_JOB_EXPIRE_OBJECT => !object.delete_marker,
            BATCH_JOB_EXPIRE_DELETED => object.delete_marker,
            _ => {
                // we should never come here, Validate should have caught this.
                batch_log_once_if(&Ctx::default(), anyhow!("invalid filter type: {}", self.type_), &self.type_, &[]);
                false
            }
        }
    }

/// Whether the object name matches and its modification time is old enough and before the creation date.
    fn matches_name_and_age(&self, object: &ObjectInfo, now: Timestamp) -> bool {
        if !self.name.is_empty() && !wildcard::match_(&self.name, &object.name) {
            return false;
        }
        if self.is_too_recent(object, now) {
            return false;
        }
        self.created_before.as_ref().is_none_or(|created_before| object.mod_time < *created_before)
    }

fn is_too_recent(&self, object: &ObjectInfo, now: Timestamp) -> bool {
        let older_than = self.older_than.std_duration();
        older_than > Duration::ZERO && now.signed_duration_since(*object.mod_time) <= chrono::Duration::from_std(older_than).unwrap()
    }

/// Whether the version carries every tag of the filter; delete markers are not checked.
    fn matches_tags(&self, object: &ObjectInfo) -> bool {
        if self.tags.is_empty() || object.delete_marker {
            return true;
        }
        // Only parse object tags if tags filter is specified.
        let Some(tag_map) = parse_tag_map(&object.user_tags) else {
            return false;
        };
        every_filter_matches(&self.tags, tag_map.iter())
    }

/// Whether the version has every metadata entry of the filter among its x-amz-meta and standard headers; delete
    /// markers are not checked.
    fn matches_metadata(&self, object: &ObjectInfo) -> bool {
        if self.metadata.is_empty() || object.delete_marker {
            return true;
        }
        let headers = object.user_defined.iter().filter(|(key, _)| strings_has_prefix_fold(key, "x-amz-meta-") || is_standard_header(key));
        every_filter_matches(&self.metadata, headers)
    }

// Validate returns nil if ef has valid fields, validation error otherwise.
    pub fn ensure_valid(&self) -> Result<()> {
        self.ensure_valid_type()?;
        self.tags.iter().chain(&self.metadata).try_for_each(BatchJobKV::ensure_valid)?;
        self.purge.ensure_valid()?;
        self.size.ensure_valid()?;
        match self.created_before.as_ref() {
            Some(created_before) if *created_before >= Timestamp::now() => Err(self.yaml_error("CreatedBefore is in the future")),
            _ => Ok(()),
        }
    }

fn ensure_valid_type(&self) -> Result<()> {
        match self.type_.as_str() {
            BATCH_JOB_EXPIRE_OBJECT => Ok(()),
            BATCH_JOB_EXPIRE_DELETED if !self.tags.is_empty() || !self.metadata.is_empty() => {
                Err(self.yaml_error("delete type filter can't have tags or metadata"))
            }
            BATCH_JOB_EXPIRE_DELETED => Ok(()),
            _ => Err(self.yaml_error("invalid batch-expire type")),
        }
    }

fn yaml_error(&self, msg: &str) -> Error {
        BatchJobYamlErr { line: self.line, col: self.col, msg: msg.to_string() }.into()
    }
}
#[cfg(test)]
#[path = "batch_job_expire_filter_tests.rs"]
mod batch_job_expire_filter_tests;
