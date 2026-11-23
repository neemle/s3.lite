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

/// A config file of a bucket that the archive of the export holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExportedConfig {
    Policy,
    Notification,
    Lifecycle,
    Sse,
    Tagging,
    Cors,
    Quota,
    ObjectLock,
    Versioning,
    Replication,
    Targets,
}

impl ExportedConfig {
/// Every config file, in the order of the archive.
    pub const ALL: [ExportedConfig; 11] = [
        ExportedConfig::Policy,
        ExportedConfig::Notification,
        ExportedConfig::Lifecycle,
        ExportedConfig::Sse,
        ExportedConfig::Tagging,
        ExportedConfig::Cors,
        ExportedConfig::Quota,
        ExportedConfig::ObjectLock,
        ExportedConfig::Versioning,
        ExportedConfig::Replication,
        ExportedConfig::Targets,
    ];

/// The name of the file in the archive (below the folder of the bucket).
    pub const fn file(self) -> &'static str {
        match self {
            ExportedConfig::Policy => BUCKET_POLICY_CONFIG,
            ExportedConfig::Notification => BUCKET_NOTIFICATION_CONFIG,
            ExportedConfig::Lifecycle => BUCKET_LIFECYCLE_CONFIG,
            ExportedConfig::Sse => BUCKET_SSE_CONFIG,
            ExportedConfig::Tagging => BUCKET_TAGGING_CONFIG,
            ExportedConfig::Cors => BUCKET_CORS_CONFIG,
            ExportedConfig::Quota => BUCKET_QUOTA_CONFIG_FILE,
            ExportedConfig::ObjectLock => OBJECT_LOCK_CONFIG,
            ExportedConfig::Versioning => BUCKET_VERSIONING_CONFIG,
            ExportedConfig::Replication => BUCKET_REPLICATION_CONFIG,
            ExportedConfig::Targets => BUCKET_TARGETS_FILE,
        }
    }
}
