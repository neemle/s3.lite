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

#[derive(Default)]
pub struct ImportMetaReport {
    pub bucket_meta_import_errs: admin_types::BucketMetaImportErrs, // embedded
}

impl std::ops::Deref for ImportMetaReport {
    type Target = admin_types::BucketMetaImportErrs;
    fn deref(&self) -> &Self::Target { &self.bucket_meta_import_errs }
}

impl std::ops::DerefMut for ImportMetaReport {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.bucket_meta_import_errs }
}

impl ImportMetaReport {
pub fn set_status(&mut self, bucket: &str, fname: &str, err: Option<&Error>) {
        let mut state = self.buckets.get(bucket).cloned().unwrap_or_default();
        let message = err.map(ToString::to_string).unwrap_or_default();
        match Self::status_of_config(&mut state, fname) {
            Some(status) => *status = admin_types::MetaStatus { is_set: true, err: message },
            None => state.err = message,
        }
        self.buckets.insert(bucket.to_string(), state);
    }

/// The status slot of a config file; None for the bucket itself (an entry that is no config file).
    fn status_of_config<'a>(state: &'a mut admin_types::BucketStatus, config_file: &str) -> Option<&'a mut admin_types::MetaStatus> {
        Some(match config_file {
            BUCKET_POLICY_CONFIG => &mut state.policy,
            BUCKET_NOTIFICATION_CONFIG => &mut state.notification,
            BUCKET_LIFECYCLE_CONFIG => &mut state.lifecycle,
            BUCKET_SSE_CONFIG => &mut state.sse_config,
            BUCKET_TAGGING_CONFIG => &mut state.tagging,
            BUCKET_QUOTA_CONFIG_FILE => &mut state.quota,
            BUCKET_CORS_CONFIG => &mut state.cors,
            OBJECT_LOCK_CONFIG => &mut state.object_lock,
            BUCKET_VERSIONING_CONFIG => &mut state.versioning,
            _ => return None,
        })
    }
}
