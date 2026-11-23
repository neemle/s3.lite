use s3lite_xmlio as xml;
use s3lite_msgp as msgp;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::encryption as bucketsse;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_sio as sio;
use s3lite_host_ports::host::HostPorts;
use s3lite_types::cmd::{BucketOptions, ObjectExistsAsDirectory, ObjectInfo, rekey_metadata};
use s3lite_ports::cmd::ObjectOptions;
use crate::cmd::{
    BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_REPLICATION_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_TARGETS_FILE, BUCKET_VERSIONING_CONFIG, EncryptionError, OBJECT_LOCK_CONFIG,
    delete_config, internal_log_if, parse_bucket_policy_strict_bytes, parse_bucket_target_config,
    read_config, read_config_with_metadata, save_config,
};
use anyhow::{Error, Result, anyhow};
use s3lite_ports::ports::object::ObjectLayer;
use std::sync::{Arc, LazyLock};
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_etcd::cmd::ConfigError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use s3lite_types::domain::types::RequestError;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{gojson, pathx};
use s3lite_s3client::pkg::tags;
use s3lite_bucket_rules::internal::bucket::{cors, lifecycle, replication, versioning};
use crate::internal::{event, logger};
use s3lite_policy::domain::policy;
use s3lite_crypto::internal::crypto::Type;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_crypto::internal::{crypto, kms};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::bucket_meta_types::constants::{BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION};

// BucketMetadata contains bucket metadata.
// When adding/removing fields, regenerate the marshal code using the go generate above.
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

// Reads the file content of the bucket metadata: the format and version header, then the msgpack document.
    pub(super) fn decode_file(&mut self, data: &[u8]) -> Result<()> {
        if data.len() <= 4 {
            return Err(anyhow!("loadBucketMetadata: no data"));
        }
        let format = u16::from_le_bytes([data[0], data[1]]);
        if format != BUCKET_METADATA_FORMAT {
            return Err(anyhow!("loadBucketMetadata: unknown format: {format}"));
        }
        let version = u16::from_le_bytes([data[2], data[3]]);
        if version != BUCKET_METADATA_VERSION {
            return Err(anyhow!("loadBucketMetadata: unknown version: {version}"));
        }
        msgp::decode_guard("BucketMetadata", || self.unmarshal_msg(&data[4..]).map(|_| ()))
    }
}
