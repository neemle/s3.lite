use crate::cmd::*;
use crate::prelude::*;
use s3lite_xmlio as xml;
use crate::internal::bucket::object::lock as objectlock;
use base64::Engine as _;
use crate::s3_client as s3c;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, Frame, StreamKind, ZipBuf, json_line, pump, stream_reply};
use crate::admin_types;
use crate::pkg::policy;
use crate::internal::bucket::{bandwidth, lifecycle, replication, versioning};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::internal::{event, kms};
use crate::s3_client::pkg::tags;
use std::collections::HashSet;
use std::io::Read;
use bytes::Bytes;
use std::time::Duration;
use crate::domain::kernel::pathx;
use s3lite_kernel::domain::kernel::gojson;

/// A config file of a bucket that the import reads from the archive.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ImportedConfig {
    Policy,
    Notification,
    Lifecycle,
    Sse,
    Tagging,
    Quota,
    Cors,
    ObjectLock,
    Versioning,
}

impl ImportedConfig {
pub const ALL: [ImportedConfig; 9] = [
        ImportedConfig::Policy,
        ImportedConfig::Notification,
        ImportedConfig::Lifecycle,
        ImportedConfig::Sse,
        ImportedConfig::Tagging,
        ImportedConfig::Quota,
        ImportedConfig::Cors,
        ImportedConfig::ObjectLock,
        ImportedConfig::Versioning,
    ];

/// The config an archive file is, None for a file the import does not know.
    pub(crate) fn from_file(config_file: &str) -> Option<ImportedConfig> {
        ImportedConfig::ALL.into_iter().find(|config| config.file() == config_file)
    }

/// The name of the file in the archive.
    pub const fn file(self) -> &'static str {
        match self {
            ImportedConfig::Policy => BUCKET_POLICY_CONFIG,
            ImportedConfig::Notification => BUCKET_NOTIFICATION_CONFIG,
            ImportedConfig::Lifecycle => BUCKET_LIFECYCLE_CONFIG,
            ImportedConfig::Sse => BUCKET_SSE_CONFIG,
            ImportedConfig::Tagging => BUCKET_TAGGING_CONFIG,
            ImportedConfig::Quota => BUCKET_QUOTA_CONFIG_FILE,
            ImportedConfig::Cors => BUCKET_CORS_CONFIG,
            ImportedConfig::ObjectLock => OBJECT_LOCK_CONFIG,
            ImportedConfig::Versioning => BUCKET_VERSIONING_CONFIG,
        }
    }

/// The document of the config in the metadata of a bucket, with the time it was set.
    pub(crate) fn slot(self, metadata: &mut BucketMetadata) -> (&mut Vec<u8>, &mut Timestamp) {
        match self {
            ImportedConfig::Policy => (&mut metadata.policy_config_json, &mut metadata.policy_config_updated_at),
            ImportedConfig::Notification => (&mut metadata.notification_config_xml, &mut metadata.notification_config_updated_at),
            ImportedConfig::Lifecycle => (&mut metadata.lifecycle_config_xml, &mut metadata.lifecycle_config_updated_at),
            ImportedConfig::Sse => (&mut metadata.encryption_config_xml, &mut metadata.encryption_config_updated_at),
            ImportedConfig::Tagging => (&mut metadata.tagging_config_xml, &mut metadata.tagging_config_updated_at),
            ImportedConfig::Quota => (&mut metadata.quota_config_json, &mut metadata.quota_config_updated_at),
            ImportedConfig::Cors => (&mut metadata.cors_config_xml, &mut metadata.cors_config_updated_at),
            ImportedConfig::ObjectLock => (&mut metadata.object_lock_config_xml, &mut metadata.object_lock_config_updated_at),
            ImportedConfig::Versioning => (&mut metadata.versioning_config_xml, &mut metadata.versioning_config_updated_at),
        }
    }
}
