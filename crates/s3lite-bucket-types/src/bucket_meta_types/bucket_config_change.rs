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

/// One change of a configuration file of a bucket, as the update of the bucket metadata takes it.
#[derive(Debug, Clone)]
pub struct BucketConfigChange<'change> {
    pub bucket: &'change str,
    pub file: &'change str,
    pub data: Vec<u8>,
    /// Whether the parsed configurations are built while the metadata loads for the change.
    pub parse: bool,
    /// Whether the data is derived from the stored lifecycle document: what remains of it after a deletion.
    pub lifecycle_delete: bool,
    /// The time stamp a site replication event carries.
    pub source_time: Option<Timestamp>,
}

impl<'change> BucketConfigChange<'change> {
pub fn new(bucket: &'change str, file: &'change str, data: Vec<u8>) -> Self {
        Self { bucket, file, data, parse: true, lifecycle_delete: false, source_time: None }
    }

/// The parsed configurations are not built for the change.
    pub fn unparsed(mut self) -> Self {
        self.parse = false;
        self
    }

/// The change comes from a site replication event with this time stamp.
    pub fn at_source_time(mut self, source_time: Timestamp) -> Self {
        self.source_time = Some(source_time);
        self
    }
}
