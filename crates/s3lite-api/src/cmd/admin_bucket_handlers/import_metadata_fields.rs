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

// type importMetadataFields map[string]struct{}
/// The config files of one bucket that the import has set.
#[derive(Default, Clone)]
pub(crate) struct ImportMetadataFields(pub(super) std::collections::HashSet<ImportedConfig>);

impl ImportMetadataFields {
pub fn add(&mut self, config: ImportedConfig) {
        self.0.insert(config);
    }

pub fn has(&self, config: ImportedConfig) -> bool {
        self.0.contains(&config)
    }

pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
