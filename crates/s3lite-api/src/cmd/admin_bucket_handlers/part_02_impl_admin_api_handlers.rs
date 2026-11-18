//! The export of the bucket metadata (`GET /api/v1/bucket-metadata`) as a zip, and the types of the import report.
use super::super::rest_kit::{AdminCall, AdminErr, AdminResult, ZipBuf};
use super::super::*;
use crate::internal::bucket::versioning;
use crate::admin_types;
use crate::pkg::policy;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_xmlio as xml;

/// The config files of a bucket that the archive holds.
pub const EXPORTED_CONFIG_FILES: [&str; 11] = [
    BUCKET_POLICY_CONFIG,
    BUCKET_NOTIFICATION_CONFIG,
    BUCKET_LIFECYCLE_CONFIG,
    BUCKET_SSE_CONFIG,
    BUCKET_TAGGING_CONFIG,
    BUCKET_CORS_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE,
    OBJECT_LOCK_CONFIG,
    BUCKET_VERSIONING_CONFIG,
    BUCKET_REPLICATION_CONFIG,
    BUCKET_TARGETS_FILE,
];

/// The result of reading a config of a bucket: None when the bucket has no such config (`absent` knows its not-found error).
pub fn or_absent<T>(read: Result<T>, absent: impl FnOnce(&Error) -> bool) -> Result<Option<T>> {
    match read {
        Ok(config) => Ok(Some(config)),
        Err(err) if absent(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

impl AdminAPIHandlers {
    // ExportBucketMetadataHandler - GET /api/v1/bucket-metadata: the metadata of all buckets (or of the bucket named by
    // `bucket`) as a zip with one file per config
    pub(crate) async fn export_bucket_metadata_handler(&self, call: AdminCall) -> AdminResult {
        let bucket = path_clean(&call.form("bucket"));
        let (object_api, _) = call.auth(policy::EXPORT_BUCKET_METADATA_ACTION).await?;
        let names = if bucket.is_empty() {
            object_api.list_buckets(&call.ctx, BucketOptions::default()).await.map_err(|error| call.fail_err(&error))?.into_iter().map(|bi| bi.name).collect()
        } else {
            self.existing_bucket(&call, &object_api, &bucket).await?;
            vec![bucket]
        };
        // The archive is written whole: a failing config gives an error reply, not a broken zip.
        let mut zip = ZipBuf::new();
        for name in &names {
            self.add_bucket_exports(&call, &mut zip, name).await?;
        }
        zip.into_reply().map_err(|error| call.fail_api(export_error(&call.ctx, &error, "bucket metadata", "")))
    }

    /// Adds the config files of a bucket to the archive.
    async fn add_bucket_exports(&self, call: &AdminCall, zip: &mut ZipBuf, bucket: &str) -> std::result::Result<(), AdminErr> {
        for config_file in EXPORTED_CONFIG_FILES {
            let document = self.exported_config(&call.ctx, bucket, config_file).await.map_err(|error| export_failure(call, error, config_file, bucket))?;
            let Some(document) = document else { continue };
            if let Err(error) = zip.add(&path_join(&[bucket, config_file]), 0o600, Timestamp::now(), &document) {
                admin_log_if(&call.ctx, &error, &[]);
            }
        }
        Ok(())
    }

    /// The document of one config file of a bucket, None when the bucket has no such config.
    async fn exported_config(&self, ctx: &Ctx, bucket: &str, cfg_file: &str) -> Result<Option<Vec<u8>>> {
        match cfg_file {
            BUCKET_POLICY_CONFIG => self.export_policy(bucket).await,
            BUCKET_NOTIFICATION_CONFIG => self.export_notification(ctx, bucket).await,
            BUCKET_LIFECYCLE_CONFIG => self.export_lifecycle(ctx, bucket).await,
            BUCKET_SSE_CONFIG => self.export_sse(bucket).await,
            BUCKET_TAGGING_CONFIG => self.export_tagging(bucket).await,
            // The stored document verbatim: the archive round-trips the bytes that were PUT.
            BUCKET_CORS_CONFIG => self.export_cors(bucket).await,
            _ => self.exported_other_config(ctx, bucket, cfg_file).await,
        }
    }

    /// The document of a config file of a bucket that is not one of the first group of `exported_config`.
    async fn exported_other_config(&self, ctx: &Ctx, bucket: &str, cfg_file: &str) -> Result<Option<Vec<u8>>> {
        match cfg_file {
            BUCKET_QUOTA_CONFIG_FILE => self.export_quota(ctx, bucket).await,
            OBJECT_LOCK_CONFIG => self.export_object_lock(bucket).await,
            BUCKET_VERSIONING_CONFIG => self.export_versioning(bucket).await,
            BUCKET_REPLICATION_CONFIG => self.export_replication(ctx, bucket).await,
            BUCKET_TARGETS_FILE => self.export_targets(bucket).await,
            _ => Ok(None),
        }
    }

    async fn export_policy(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_bucket_policy(bucket).await;
        let Some((config, _)) = or_absent(read, |error| s3lite_errkit::has(error, &BucketPolicyNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(canonical_bucket_policy(&config)?.unwrap_or_default()))
    }

    async fn export_notification(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let config = self.app.buckets.bucket_metadata_sys.get_notification_config(bucket).await.inspect_err(|error| admin_log_if(ctx, error, &[]))?;
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_lifecycle(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_lifecycle_config(bucket).await;
        let found = or_absent(read, |error| s3lite_errkit::has(error, &BucketLifecycleNotFound { bucket: bucket.to_string(), ..Default::default() }));
        let Some((config, _)) = found.inspect_err(|error| admin_log_if(ctx, error, &[]))? else {
            return Ok(None);
        };
        Ok(Some(config.marshal_xml_bytes()?))
    }

    async fn export_sse(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_sse_config(bucket).await;
        let Some((config, _)) = or_absent(read, |error| s3lite_errkit::has(error, &BucketSSEConfigNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_tagging(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_tagging_config(bucket).await;
        let Some((config, _)) = or_absent(read, |error| s3lite_errkit::has(error, &BucketTaggingNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_cors(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_cors_config_xml(bucket).await;
        Ok(or_absent(read, |error| s3lite_errkit::has(error, &ConfigError::NotFound))?.map(|(doc, _)| doc))
    }

    async fn export_quota(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_quota_config(ctx, bucket).await;
        let Some((config, _)) = or_absent(read, |error| s3lite_errkit::has(error, &BucketQuotaConfigNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(serde_json::to_vec(&config)?))
    }

    async fn export_object_lock(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_object_lock_config(bucket).await;
        let Some((config, _)) = or_absent(read, |error| s3lite_errkit::has(error, &BucketObjectLockConfigNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_versioning(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let (config, _) = self.app.buckets.bucket_metadata_sys.get_versioning_config(bucket).await?;
        let config = config.map(|shared| (*shared).clone()).unwrap_or_default();
        // empty versioning configs are not exported
        if config.status != versioning::ENABLED && config.status != versioning::SUSPENDED {
            return Ok(None);
        }
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_replication(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_replication_config(ctx, bucket).await;
        let Some((config, _)) = or_absent(read, |error| s3lite_errkit::has(error, &BucketReplicationConfigNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_targets(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_bucket_targets_config(bucket).await;
        let Some(config) = or_absent(read, |error| s3lite_errkit::has(error, &BucketRemoteTargetNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }
}

/// The error reply of a config that could not be exported (the quota and the targets keep their typed admin error).
fn export_failure(call: &AdminCall, err: Error, cfg_file: &str, bucket: &str) -> AdminErr {
    if matches!(cfg_file, BUCKET_QUOTA_CONFIG_FILE | BUCKET_TARGETS_FILE) {
        return call.fail_err(&err);
    }
    call.fail_api(export_error(&call.ctx, err, cfg_file, bucket))
}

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

// type importMetadataFields map[string]struct{}
/// The config files of one bucket that the import has set.
#[derive(Default, Clone)]
pub(crate) struct ImportMetadataFields(std::collections::HashSet<String>);

impl ImportMetadataFields {
    pub fn add(&mut self, config_file: &str) {
        self.0.insert(config_file.to_string());
    }

    pub fn has(&self, config_file: &str) -> bool {
        self.0.contains(config_file)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

pub(crate) fn apply_imported_bucket_metadata(destination: &mut BucketMetadata, source: &BucketMetadata, fields: &ImportMetadataFields) {
    macro_rules! copy_config {
        ($document:ident, $updated_at:ident) => {{
            destination.$document = source.$document.clone();
            destination.$updated_at = source.$updated_at;
        }};
    }
    for config_file in fields.0.iter() {
        match config_file.as_str() {
            BUCKET_POLICY_CONFIG => copy_config!(policy_config_json, policy_config_updated_at),
            BUCKET_NOTIFICATION_CONFIG => copy_config!(notification_config_xml, notification_config_updated_at),
            BUCKET_LIFECYCLE_CONFIG => copy_config!(lifecycle_config_xml, lifecycle_config_updated_at),
            BUCKET_SSE_CONFIG => copy_config!(encryption_config_xml, encryption_config_updated_at),
            BUCKET_TAGGING_CONFIG => copy_config!(tagging_config_xml, tagging_config_updated_at),
            BUCKET_QUOTA_CONFIG_FILE => copy_config!(quota_config_json, quota_config_updated_at),
            BUCKET_CORS_CONFIG => {
                // The import stamps its fields before creating any missing bucket,
                // and a CORS event stamped before bucket creation is discarded as
                // belonging to an older incarnation, so the imported document takes
                // the same monotonic timestamp a local PutBucketCors would assign.
                destination.cors_config_updated_at = local_cors_updated_at(destination, source.cors_config_updated_at);
                destination.cors_config_xml = source.cors_config_xml.clone();
            }
            OBJECT_LOCK_CONFIG => copy_config!(object_lock_config_xml, object_lock_config_updated_at),
            BUCKET_VERSIONING_CONFIG => copy_config!(versioning_config_xml, versioning_config_updated_at),
            _ => {}
        }
    }
}
