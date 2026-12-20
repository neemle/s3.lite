use s3lite_admin_types as admin_types;
use s3lite_v1_bucket::{BucketRecord, Document};
use s3lite_bucket_rules::internal::bucket::encryption as bucketsse;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use anyhow::Result;
use std::sync::Arc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_time::Timestamp;
use s3lite_s3client::pkg::tags;
use s3lite_bucket_rules::internal::bucket::{cors, lifecycle, replication, versioning};
use crate::internal::event;
use s3lite_policy::domain::policy;

// BucketMetadata contains bucket metadata.
// Only changing meaning of fields requires a version bump.
// bucketMetadataFormat refers to the format.
// bucketMetadataVersion can be used to track a rolling upgrade of a field.
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketMetadata {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Created")]
    pub created: Timestamp,
    #[serde(rename = "LockEnabled")]
    pub lock_enabled: bool, // legacy not used anymore.
    #[serde(rename = "PolicyConfigJSON")]
    pub policy_config_json: Vec<u8>,
    #[serde(rename = "NotificationConfigXML")]
    pub notification_config_xml: Vec<u8>,
    #[serde(rename = "LifecycleConfigXML")]
    pub lifecycle_config_xml: Vec<u8>,
    #[serde(rename = "ObjectLockConfigXML")]
    pub object_lock_config_xml: Vec<u8>,
    #[serde(rename = "VersioningConfigXML")]
    pub versioning_config_xml: Vec<u8>,
    #[serde(rename = "EncryptionConfigXML")]
    pub encryption_config_xml: Vec<u8>,
    #[serde(rename = "TaggingConfigXML")]
    pub tagging_config_xml: Vec<u8>,
    #[serde(rename = "QuotaConfigJSON")]
    pub quota_config_json: Vec<u8>,
    #[serde(rename = "ReplicationConfigXML")]
    pub replication_config_xml: Vec<u8>,
    #[serde(rename = "BucketTargetsConfigJSON")]
    pub bucket_targets_config_json: Vec<u8>,
    #[serde(rename = "BucketTargetsConfigMetaJSON")]
    pub bucket_targets_config_meta_json: Vec<u8>,
    #[serde(rename = "CorsConfigXML")]
    pub cors_config_xml: Vec<u8>,

    #[serde(rename = "PolicyConfigUpdatedAt")]
    pub policy_config_updated_at: Timestamp,
    #[serde(rename = "ObjectLockConfigUpdatedAt")]
    pub object_lock_config_updated_at: Timestamp,
    #[serde(rename = "EncryptionConfigUpdatedAt")]
    pub encryption_config_updated_at: Timestamp,
    #[serde(rename = "TaggingConfigUpdatedAt")]
    pub tagging_config_updated_at: Timestamp,
    #[serde(rename = "QuotaConfigUpdatedAt")]
    pub quota_config_updated_at: Timestamp,
    #[serde(rename = "ReplicationConfigUpdatedAt")]
    pub replication_config_updated_at: Timestamp,
    #[serde(rename = "VersioningConfigUpdatedAt")]
    pub versioning_config_updated_at: Timestamp,
    #[serde(rename = "LifecycleConfigUpdatedAt")]
    pub lifecycle_config_updated_at: Timestamp,
    #[serde(rename = "NotificationConfigUpdatedAt")]
    pub notification_config_updated_at: Timestamp,
    #[serde(rename = "BucketTargetsConfigUpdatedAt")]
    pub bucket_targets_config_updated_at: Timestamp,
    #[serde(rename = "BucketTargetsConfigMetaUpdatedAt")]
    pub bucket_targets_config_meta_updated_at: Timestamp,
    #[serde(rename = "CorsConfigUpdatedAt")]
    pub cors_config_updated_at: Timestamp,
    // Add a new UpdatedAt field and update lastUpdate function

    // Unexported fields. Must be updated atomically.
    #[serde(skip)]
    pub policy_config: Option<Arc<policy::BucketPolicy>>,
    #[serde(skip)]
    pub notification_config: Option<Arc<event::Config>>,
    #[serde(skip)]
    pub lifecycle_config: Option<Arc<lifecycle::Lifecycle>>,
    #[serde(skip)]
    pub object_lock_config: Option<Arc<objectlock::Config>>,
    #[serde(skip)]
    pub versioning_config: Option<Arc<versioning::Versioning>>,
    #[serde(skip)]
    pub sse_config: Option<Arc<bucketsse::BucketSSEConfig>>,
    #[serde(skip)]
    pub tagging_config: Option<Arc<tags::Tags>>,
    #[serde(skip)]
    pub quota_config: Option<Arc<admin_types::BucketQuota>>,
    #[serde(skip)]
    pub replication_config: Option<Arc<replication::Config>>,
    #[serde(skip)]
    pub bucket_target_config: Option<Arc<admin_types::BucketTargets>>,
    #[serde(skip)]
    pub bucket_target_config_meta: HashMap<String, String>,
    #[serde(skip)]
    pub cors_config: Option<Arc<cors::Config>>,
    #[serde(skip)]
    pub cors_config_err: Option<s3lite_errkit::Shared>,
}

impl BucketMetadata {
pub fn msgsize(&self) -> usize {
        // TODO(port): msgp computes an upper bound; this is a rough estimate
        512 + self.name.len() + self.policy_config_json.len() + self.notification_config_xml.len() + self.lifecycle_config_xml.len()
            + self.object_lock_config_xml.len() + self.versioning_config_xml.len() + self.encryption_config_xml.len()
            + self.tagging_config_xml.len() + self.quota_config_json.len() + self.replication_config_xml.len()
            + self.bucket_targets_config_json.len() + self.bucket_targets_config_meta_json.len() + self.cors_config_xml.len()
    }

// Return the last update of this bucket metadata, which
    // means, the last update of any policy document.
    pub fn last_update(&self) -> Timestamp {
        [
            self.policy_config_updated_at,
            self.object_lock_config_updated_at,
            self.encryption_config_updated_at,
            self.tagging_config_updated_at,
            self.quota_config_updated_at,
            self.replication_config_updated_at,
            self.versioning_config_updated_at,
            self.lifecycle_config_updated_at,
            self.notification_config_updated_at,
            self.bucket_targets_config_updated_at,
            self.bucket_targets_config_meta_updated_at,
            self.cors_config_updated_at,
        ]
        .into_iter()
        .fold(Timestamp::default(), Timestamp::max)
    }

// Versioning returns true if versioning is enabled
    pub fn versioning(&self) -> bool {
        self.lock_enabled || self.versioning_config.as_ref().is_some_and(|config| config.enabled()) || self.object_locking()
    }

// ObjectLocking returns true if object locking is enabled
    pub fn object_locking(&self) -> bool {
        self.lock_enabled || self.object_lock_config.as_ref().is_some_and(|config| config.enabled())
    }

// SetCreatedAt preserves the CreatedAt time for bucket across sites in site replication. It defaults to
    // creation time of bucket on this cluster in all other cases.
    pub fn set_created_at(&mut self, created_at: Timestamp) {
        if self.created.is_zero() {
            self.created = utc_now();
        }
        if !created_at.is_zero() {
            self.created = created_at;
        }
    }

// Reads the file content of the bucket metadata: the format and version header, then the document. A file that is damaged
// anywhere changes nothing of the metadata.
    pub(super) fn decode_file(&mut self, data: &[u8]) -> Result<()> {
        let record = s3lite_v1_bucket::decode_onto(self.record(), data)?;
        self.adopt_record(record);
        Ok(())
    }

// What the bucket metadata file holds of this metadata.
    pub(super) fn record(&self) -> BucketRecord {
        let mut record = BucketRecord::empty();
        record.name = self.name.clone();
        record.created = self.created;
        record.legacy_lock = self.lock_enabled;
        for (document, bytes, stamp) in [
            (Document::Policy, &self.policy_config_json, self.policy_config_updated_at),
            (Document::Notification, &self.notification_config_xml, self.notification_config_updated_at),
            (Document::Lifecycle, &self.lifecycle_config_xml, self.lifecycle_config_updated_at),
            (Document::ObjectLock, &self.object_lock_config_xml, self.object_lock_config_updated_at),
            (Document::Versioning, &self.versioning_config_xml, self.versioning_config_updated_at),
            (Document::Encryption, &self.encryption_config_xml, self.encryption_config_updated_at),
            (Document::Tagging, &self.tagging_config_xml, self.tagging_config_updated_at),
            (Document::Quota, &self.quota_config_json, self.quota_config_updated_at),
            (Document::Replication, &self.replication_config_xml, self.replication_config_updated_at),
            (Document::Targets, &self.bucket_targets_config_json, self.bucket_targets_config_updated_at),
            (Document::TargetsMeta, &self.bucket_targets_config_meta_json, self.bucket_targets_config_meta_updated_at),
            (Document::Cors, &self.cors_config_xml, self.cors_config_updated_at),
        ] {
            record.set_document(document, bytes.clone());
            record.set_stamp(document, stamp);
        }
        record
    }

// Takes over what a bucket metadata file holds.
    pub(super) fn adopt_record(&mut self, record: BucketRecord) {
        self.name = record.name.clone();
        self.created = record.created;
        self.lock_enabled = record.legacy_lock;
        for (document, bytes, stamp) in [
            (Document::Policy, &mut self.policy_config_json, &mut self.policy_config_updated_at),
            (Document::Notification, &mut self.notification_config_xml, &mut self.notification_config_updated_at),
            (Document::Lifecycle, &mut self.lifecycle_config_xml, &mut self.lifecycle_config_updated_at),
            (Document::ObjectLock, &mut self.object_lock_config_xml, &mut self.object_lock_config_updated_at),
            (Document::Versioning, &mut self.versioning_config_xml, &mut self.versioning_config_updated_at),
            (Document::Encryption, &mut self.encryption_config_xml, &mut self.encryption_config_updated_at),
            (Document::Tagging, &mut self.tagging_config_xml, &mut self.tagging_config_updated_at),
            (Document::Quota, &mut self.quota_config_json, &mut self.quota_config_updated_at),
            (Document::Replication, &mut self.replication_config_xml, &mut self.replication_config_updated_at),
            (Document::Targets, &mut self.bucket_targets_config_json, &mut self.bucket_targets_config_updated_at),
            (Document::TargetsMeta, &mut self.bucket_targets_config_meta_json, &mut self.bucket_targets_config_meta_updated_at),
            (Document::Cors, &mut self.cors_config_xml, &mut self.cors_config_updated_at),
        ] {
            *bytes = record.document(document).to_vec();
            *stamp = record.stamp(document);
        }
    }
}

#[cfg(test)]
mod stored_metadata_tests;
