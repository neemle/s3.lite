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
use crate::cmd::admin_bucket_handlers::constants::REPLICATED_IMPORTS;
use crate::cmd::admin_bucket_handlers::apply_document::{apply_imported_bucket_metadata, shared_metadata_hook, stamp_replicated_configs};
use crate::cmd::admin_bucket_handlers::imported_config::ImportedConfig;
use crate::cmd::admin_bucket_handlers::import_metadata_fields::ImportMetadataFields;
use crate::cmd::admin_bucket_handlers::bucket_metadata_import::BucketMetadataImport;

impl BucketMetadataImport {
/// Announces the bucket to the peers of the site replication; the first error of the announcements is returned.
    pub(super) async fn announce(&self, bucket: &str, metadata: &BucketMetadata, fields: &ImportMetadataFields, commit_at: Timestamp) -> Option<Error> {
        let replication = &self.app.repl.site_replication_sys;
        let mut error: Option<Error> = None;
        if let Some(hook) = shared_metadata_hook(bucket, metadata, fields, commit_at) {
            error = replication.bucket_meta_hook(hook).await.err();
        }
        if fields.has(ImportedConfig::Policy) && metadata.policy_config_json.is_empty() {
            // An omitted bulk Policy cannot express deletion.
            let deletion = admin_types::SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_POLICY.into(), bucket: bucket.to_string(), updated_at: commit_at, ..Default::default() };
            error = s3lite_errkit::ErrorSet::join(vec![error, replication.bucket_meta_hook(deletion).await.err()]);
        }
        if fields.has(ImportedConfig::Cors) {
            // CORS carries its own timestamp, so it replicates through the
            // dedicated event rather than the shared bucket metadata hook. It
            // is announced even when the shared hook failed: the document is
            // already committed locally, and a peer that is unreachable for
            // one config must not withhold CORS from the reachable ones.
            // The import stamped the CORS time of the metadata, so the event is live.
            let (cors_event, _) = new_bucket_cors_replication_event(bucket, metadata);
            error = s3lite_errkit::ErrorSet::join(vec![error, replication.bucket_meta_hook(cors_event).await.err()]);
        }
        error
    }

/// Writes the imported fields into the stored metadata of the bucket, under the lock of the metadata, and returns
    /// what was stored with the time of the commit.
    pub(super) async fn merge_and_save(&self, bucket: &str, imported: &mut BucketMetadata, fields: &ImportMetadataFields) -> Result<(BucketMetadata, Timestamp)> {
        let (lock_ctx, unlock) = lock_bucket_metadata(self.app, &self.ctx, &self.object_api, bucket).await?;
        let _unlock = scopeguard::guard(unlock, |release| release());
        let mut merged = load_bucket_metadata_parse(self.app, &lock_ctx, &self.object_api, bucket, false).await?;
        ensure_bucket_metadata_created(&lock_ctx, &*self.object_api, &mut merged).await?;
        let mut commit_at = utc_now();
        for config in REPLICATED_IMPORTS.into_iter().filter(|config| fields.has(*config)) {
            commit_at = local_bucket_config_updated_at(merged.clone(), config.file(), commit_at);
        }
        apply_imported_bucket_metadata(&mut merged, imported, fields);
        stamp_replicated_configs(&mut merged, bucket, fields, commit_at);
        self.app.buckets.bucket_metadata_sys.save_metadata(&lock_ctx, &self.object_api, &mut merged).await?;
        Ok((merged, commit_at))
    }

pub(super) async fn commit_buckets(&mut self) {
        for (bucket, mut imported) in std::mem::take(&mut self.metadata) {
            let fields = self.imported.get(&bucket).cloned().unwrap_or_default();
            if fields.is_empty() {
                continue;
            }
            let (merged, commit_at) = match self.merge_and_save(&bucket, &mut imported, &fields).await {
                Ok(saved) => saved,
                Err(error) => {
                    self.report.set_status(&bucket, "", Some(&error));
                    continue;
                }
            };
            self.app.notify.notification_sys.load_bucket_metadata(&bg_context(&self.ctx), &bucket).await;
            if let Some(error) = self.announce(&bucket, &merged, &fields, commit_at).await {
                self.report.set_status(&bucket, "", Some(&error));
            }
        }
    }
}
