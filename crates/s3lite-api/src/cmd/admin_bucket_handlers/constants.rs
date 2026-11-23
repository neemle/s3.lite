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
use crate::cmd::admin_bucket_handlers::imported_config::ImportedConfig;

/// The largest body of a quota or remote target document.
pub(super) const MAX_TARGET_BODY_SIZE: usize = 1 << 20;

/// The configs that site replication orders by their source time: Object Lock goes before Versioning, whose effective
/// document depends on it (the same list and order as `REPLICATED_BUCKET_CONFIGS`).
pub(crate) const REPLICATED_IMPORTS: [ImportedConfig; 6] = [
    ImportedConfig::ObjectLock,
    ImportedConfig::Versioning,
    ImportedConfig::Policy,
    ImportedConfig::Tagging,
    ImportedConfig::Sse,
    ImportedConfig::Quota,
];

/// The largest zip of bucket metadata that is imported.
pub(super) const MAX_BUCKET_METADATA_IMPORT_SIZE: usize = 1 << 30;

/// Maximum size of a bucket versioning configuration document of the import.
pub(super) const MAX_BUCKET_VERSIONING_CONFIG_SIZE: i64 = 1024 * 1024;

/// How long a replication stream may be silent before it writes the filler that keeps the client connected.
pub(super) const STREAM_TICK: Duration = Duration::from_millis(500);
