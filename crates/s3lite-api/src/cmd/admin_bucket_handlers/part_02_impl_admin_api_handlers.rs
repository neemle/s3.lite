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
    pub(crate) async fn export_bucket_metadata_handler(&self, c: AdminCall) -> AdminResult {
        let bucket = path_clean(&c.form("bucket"));
        let (object_api, _) = c.auth(policy::EXPORT_BUCKET_METADATA_ACTION).await?;
        let names = if bucket.is_empty() {
            object_api.list_buckets(&c.ctx, BucketOptions::default()).await.map_err(|err| c.fail_err(&err))?.into_iter().map(|bi| bi.name).collect()
        } else {
            self.existing_bucket(&c, &object_api, &bucket).await?;
            vec![bucket]
        };
        // The archive is written whole: a failing config gives an error reply, not a broken zip.
        let mut zip = ZipBuf::new();
        for name in &names {
            for cfg_file in EXPORTED_CONFIG_FILES {
                let doc = self.exported_config(&c.ctx, name, cfg_file).await.map_err(|err| export_failure(&c, err, cfg_file, name))?;
                let Some(doc) = doc else { continue };
                if let Err(err) = zip.add(&path_join(&[name, cfg_file]), 0o600, Timestamp::now(), &doc) {
                    admin_log_if(&c.ctx, &err, &[]);
                }
            }
        }
        zip.into_reply().map_err(|err| c.fail_api(export_error(&c.ctx, &err, "bucket metadata", "")))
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
        let Some((config, _)) = or_absent(read, |err| s3lite_errkit::has(err, &BucketPolicyNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(canonical_bucket_policy(&config)?.unwrap_or_default()))
    }

    async fn export_notification(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let config = self.app.buckets.bucket_metadata_sys.get_notification_config(bucket).await.inspect_err(|err| admin_log_if(ctx, err, &[]))?;
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_lifecycle(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_lifecycle_config(bucket).await;
        let found = or_absent(read, |err| s3lite_errkit::has(err, &BucketLifecycleNotFound { bucket: bucket.to_string(), ..Default::default() }));
        let Some((config, _)) = found.inspect_err(|err| admin_log_if(ctx, err, &[]))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_sse(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_sse_config(bucket).await;
        let Some((config, _)) = or_absent(read, |err| s3lite_errkit::has(err, &BucketSSEConfigNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_tagging(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_tagging_config(bucket).await;
        let Some((config, _)) = or_absent(read, |err| s3lite_errkit::has(err, &BucketTaggingNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_cors(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_cors_config_xml(bucket).await;
        Ok(or_absent(read, |err| s3lite_errkit::has(err, &ConfigError::NotFound))?.map(|(doc, _)| doc))
    }

    async fn export_quota(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_quota_config(ctx, bucket).await;
        let Some((config, _)) = or_absent(read, |err| s3lite_errkit::has(err, &BucketQuotaConfigNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(serde_json::to_vec(&config)?))
    }

    async fn export_object_lock(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_object_lock_config(bucket).await;
        let Some((config, _)) = or_absent(read, |err| s3lite_errkit::has(err, &BucketObjectLockConfigNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_versioning(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let (config, _) = self.app.buckets.bucket_metadata_sys.get_versioning_config(bucket).await?;
        let config = config.map(|c| (*c).clone()).unwrap_or_default();
        // empty versioning configs are not exported
        if config.status != versioning::ENABLED && config.status != versioning::SUSPENDED {
            return Ok(None);
        }
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_replication(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_replication_config(ctx, bucket).await;
        let Some((config, _)) = or_absent(read, |err| s3lite_errkit::has(err, &BucketReplicationConfigNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn export_targets(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_bucket_targets_config(bucket).await;
        let Some(config) = or_absent(read, |err| s3lite_errkit::has(err, &BucketRemoteTargetNotFound { bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }
}

/// The error reply of a config that could not be exported (the quota and the targets keep their typed admin error).
fn export_failure(c: &AdminCall, err: Error, cfg_file: &str, bucket: &str) -> AdminErr {
    if matches!(cfg_file, BUCKET_QUOTA_CONFIG_FILE | BUCKET_TARGETS_FILE) {
        return c.fail_err(&err);
    }
    c.fail_api(export_error(&c.ctx, err, cfg_file, bucket))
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
#[derive(Default, Clone)]
pub(crate) struct ImportMetadataFields(pub HashMap<String, ()>);

impl ImportMetadataFields {
    pub fn add(&mut self, config_file: &str) {
        self.0.insert(config_file.to_string(), ());
    }
}

pub(crate) fn apply_imported_bucket_metadata(dst: &mut BucketMetadata, src: &BucketMetadata, fields: &ImportMetadataFields) {
    for config_file in fields.0.keys() {
        match config_file.as_str() {
            BUCKET_POLICY_CONFIG => {
                dst.policy_config_json = src.policy_config_json.clone();
                dst.policy_config_updated_at = src.policy_config_updated_at;
            }
            BUCKET_NOTIFICATION_CONFIG => {
                dst.notification_config_xml = src.notification_config_xml.clone();
                dst.notification_config_updated_at = src.notification_config_updated_at;
            }
            BUCKET_LIFECYCLE_CONFIG => {
                dst.lifecycle_config_xml = src.lifecycle_config_xml.clone();
                dst.lifecycle_config_updated_at = src.lifecycle_config_updated_at;
            }
            BUCKET_SSE_CONFIG => {
                dst.encryption_config_xml = src.encryption_config_xml.clone();
                dst.encryption_config_updated_at = src.encryption_config_updated_at;
            }
            BUCKET_TAGGING_CONFIG => {
                dst.tagging_config_xml = src.tagging_config_xml.clone();
                dst.tagging_config_updated_at = src.tagging_config_updated_at;
            }
            BUCKET_QUOTA_CONFIG_FILE => {
                dst.quota_config_json = src.quota_config_json.clone();
                dst.quota_config_updated_at = src.quota_config_updated_at;
            }
            BUCKET_CORS_CONFIG => {
                // The import stamps its fields before creating any missing bucket,
                // and a CORS event stamped before bucket creation is discarded as
                // belonging to an older incarnation, so the imported document takes
                // the same monotonic timestamp a local PutBucketCors would assign.
                dst.cors_config_updated_at = local_cors_updated_at(dst, src.cors_config_updated_at);
                dst.cors_config_xml = src.cors_config_xml.clone();
            }
            OBJECT_LOCK_CONFIG => {
                dst.object_lock_config_xml = src.object_lock_config_xml.clone();
                dst.object_lock_config_updated_at = src.object_lock_config_updated_at;
            }
            BUCKET_VERSIONING_CONFIG => {
                dst.versioning_config_xml = src.versioning_config_xml.clone();
                dst.versioning_config_updated_at = src.versioning_config_updated_at;
            }
            _ => {}
        }
    }
}
