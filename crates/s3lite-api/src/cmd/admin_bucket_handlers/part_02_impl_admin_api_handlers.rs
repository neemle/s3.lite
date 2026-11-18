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
pub const exportedConfigFiles: [&str; 11] = [
    bucketPolicyConfig,
    bucketNotificationConfig,
    bucketLifecycleConfig,
    bucketSSEConfig,
    bucketTaggingConfig,
    bucketCorsConfig,
    bucketQuotaConfigFile,
    objectLockConfig,
    bucketVersioningConfig,
    bucketReplicationConfig,
    bucketTargetsFile,
];

/// The result of reading a config of a bucket: None when the bucket has no such config (`absent` knows its not-found error).
pub fn orAbsent<T>(read: Result<T>, absent: impl FnOnce(&Error) -> bool) -> Result<Option<T>> {
    match read {
        Ok(config) => Ok(Some(config)),
        Err(err) if absent(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

impl adminAPIHandlers {
    // ExportBucketMetadataHandler - GET /api/v1/bucket-metadata: the metadata of all buckets (or of the bucket named by
    // `bucket`) as a zip with one file per config
    pub(crate) async fn ExportBucketMetadataHandler(&self, c: AdminCall) -> AdminResult {
        let bucket = pathClean(&c.form("bucket"));
        let (objectAPI, _) = c.auth(policy::ExportBucketMetadataAction).await?;
        let names = if bucket.is_empty() {
            objectAPI.ListBuckets(&c.ctx, BucketOptions::default()).await.map_err(|err| c.fail_err(&err))?.into_iter().map(|bi| bi.Name).collect()
        } else {
            self.existingBucket(&c, &objectAPI, &bucket).await?;
            vec![bucket]
        };
        // The archive is written whole: a failing config gives an error reply, not a broken zip.
        let mut zip = ZipBuf::new();
        for name in &names {
            for cfgFile in exportedConfigFiles {
                let doc = self.exportedConfig(&c.ctx, name, cfgFile).await.map_err(|err| exportFailure(&c, err, cfgFile, name))?;
                let Some(doc) = doc else { continue };
                if let Err(err) = zip.add(&pathJoin(&[name, cfgFile]), 0o600, Timestamp::now(), &doc) {
                    adminLogIf(&c.ctx, &err, &[]);
                }
            }
        }
        zip.into_reply().map_err(|err| c.fail_api(exportError(&c.ctx, &err, "bucket metadata", "")))
    }

    /// The document of one config file of a bucket, None when the bucket has no such config.
    async fn exportedConfig(&self, ctx: &Ctx, bucket: &str, cfgFile: &str) -> Result<Option<Vec<u8>>> {
        match cfgFile {
            bucketPolicyConfig => self.exportPolicy(bucket).await,
            bucketNotificationConfig => self.exportNotification(ctx, bucket).await,
            bucketLifecycleConfig => self.exportLifecycle(ctx, bucket).await,
            bucketSSEConfig => self.exportSSE(bucket).await,
            bucketTaggingConfig => self.exportTagging(bucket).await,
            // The stored document verbatim: the archive round-trips the bytes that were PUT.
            bucketCorsConfig => self.exportCors(bucket).await,
            bucketQuotaConfigFile => self.exportQuota(ctx, bucket).await,
            objectLockConfig => self.exportObjectLock(bucket).await,
            bucketVersioningConfig => self.exportVersioning(bucket).await,
            bucketReplicationConfig => self.exportReplication(ctx, bucket).await,
            bucketTargetsFile => self.exportTargets(bucket).await,
            _ => Ok(None),
        }
    }

    async fn exportPolicy(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.GetBucketPolicy(bucket).await;
        let Some((config, _)) = orAbsent(read, |err| s3lite_errkit::has(err, &BucketPolicyNotFound { Bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(canonicalBucketPolicy(&config)?.unwrap_or_default()))
    }

    async fn exportNotification(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let config = self.app.buckets.bucket_metadata_sys.GetNotificationConfig(bucket).await.inspect_err(|err| adminLogIf(ctx, err, &[]))?;
        Ok(Some(xml::marshal(&config)?))
    }

    async fn exportLifecycle(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.GetLifecycleConfig(bucket).await;
        let found = orAbsent(read, |err| s3lite_errkit::has(err, &BucketLifecycleNotFound { Bucket: bucket.to_string(), ..Default::default() }));
        let Some((config, _)) = found.inspect_err(|err| adminLogIf(ctx, err, &[]))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn exportSSE(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.GetSSEConfig(bucket).await;
        let Some((config, _)) = orAbsent(read, |err| s3lite_errkit::has(err, &BucketSSEConfigNotFound { Bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn exportTagging(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.GetTaggingConfig(bucket).await;
        let Some((config, _)) = orAbsent(read, |err| s3lite_errkit::has(err, &BucketTaggingNotFound { Bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn exportCors(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.GetCorsConfigXML(bucket).await;
        Ok(orAbsent(read, |err| s3lite_errkit::has(err, &ConfigError::NotFound))?.map(|(doc, _)| doc))
    }

    async fn exportQuota(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.GetQuotaConfig(ctx, bucket).await;
        let Some((config, _)) = orAbsent(read, |err| s3lite_errkit::has(err, &BucketQuotaConfigNotFound { Bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(serde_json::to_vec(&config)?))
    }

    async fn exportObjectLock(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.GetObjectLockConfig(bucket).await;
        let Some((config, _)) = orAbsent(read, |err| s3lite_errkit::has(err, &BucketObjectLockConfigNotFound { Bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn exportVersioning(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let (config, _) = self.app.buckets.bucket_metadata_sys.GetVersioningConfig(bucket).await?;
        let config = config.map(|c| (*c).clone()).unwrap_or_default();
        // empty versioning configs are not exported
        if config.Status != versioning::Enabled && config.Status != versioning::Suspended {
            return Ok(None);
        }
        Ok(Some(xml::marshal(&config)?))
    }

    async fn exportReplication(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.GetReplicationConfig(ctx, bucket).await;
        let Some((config, _)) = orAbsent(read, |err| s3lite_errkit::has(err, &BucketReplicationConfigNotFound { Bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }

    async fn exportTargets(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.GetBucketTargetsConfig(bucket).await;
        let Some(config) = orAbsent(read, |err| s3lite_errkit::has(err, &BucketRemoteTargetNotFound { Bucket: bucket.to_string(), ..Default::default() }))? else {
            return Ok(None);
        };
        Ok(Some(xml::marshal(&config)?))
    }
}

/// The error reply of a config that could not be exported (the quota and the targets keep their typed admin error).
fn exportFailure(c: &AdminCall, err: Error, cfgFile: &str, bucket: &str) -> AdminErr {
    if matches!(cfgFile, bucketQuotaConfigFile | bucketTargetsFile) {
        return c.fail_err(&err);
    }
    c.fail_api(exportError(&c.ctx, err, cfgFile, bucket))
}

#[derive(Default)]
pub struct importMetaReport {
    pub BucketMetaImportErrs: admin_types::BucketMetaImportErrs, // embedded
}

impl std::ops::Deref for importMetaReport {
    type Target = admin_types::BucketMetaImportErrs;
    fn deref(&self) -> &Self::Target { &self.BucketMetaImportErrs }
}
impl std::ops::DerefMut for importMetaReport {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.BucketMetaImportErrs }
}

// type importMetadataFields map[string]struct{}
#[derive(Default, Clone)]
pub(crate) struct importMetadataFields(pub HashMap<String, ()>);

impl importMetadataFields {
    pub fn add(&mut self, configFile: &str) {
        self.0.insert(configFile.to_string(), ());
    }
}

pub(crate) fn applyImportedBucketMetadata(dst: &mut BucketMetadata, src: &BucketMetadata, fields: &importMetadataFields) {
    for configFile in fields.0.keys() {
        match configFile.as_str() {
            bucketPolicyConfig => {
                dst.PolicyConfigJSON = src.PolicyConfigJSON.clone();
                dst.PolicyConfigUpdatedAt = src.PolicyConfigUpdatedAt;
            }
            bucketNotificationConfig => {
                dst.NotificationConfigXML = src.NotificationConfigXML.clone();
                dst.NotificationConfigUpdatedAt = src.NotificationConfigUpdatedAt;
            }
            bucketLifecycleConfig => {
                dst.LifecycleConfigXML = src.LifecycleConfigXML.clone();
                dst.LifecycleConfigUpdatedAt = src.LifecycleConfigUpdatedAt;
            }
            bucketSSEConfig => {
                dst.EncryptionConfigXML = src.EncryptionConfigXML.clone();
                dst.EncryptionConfigUpdatedAt = src.EncryptionConfigUpdatedAt;
            }
            bucketTaggingConfig => {
                dst.TaggingConfigXML = src.TaggingConfigXML.clone();
                dst.TaggingConfigUpdatedAt = src.TaggingConfigUpdatedAt;
            }
            bucketQuotaConfigFile => {
                dst.QuotaConfigJSON = src.QuotaConfigJSON.clone();
                dst.QuotaConfigUpdatedAt = src.QuotaConfigUpdatedAt;
            }
            bucketCorsConfig => {
                // The import stamps its fields before creating any missing bucket,
                // and a CORS event stamped before bucket creation is discarded as
                // belonging to an older incarnation, so the imported document takes
                // the same monotonic timestamp a local PutBucketCors would assign.
                dst.CorsConfigUpdatedAt = localCORSUpdatedAt(dst, src.CorsConfigUpdatedAt);
                dst.CorsConfigXML = src.CorsConfigXML.clone();
            }
            objectLockConfig => {
                dst.ObjectLockConfigXML = src.ObjectLockConfigXML.clone();
                dst.ObjectLockConfigUpdatedAt = src.ObjectLockConfigUpdatedAt;
            }
            bucketVersioningConfig => {
                dst.VersioningConfigXML = src.VersioningConfigXML.clone();
                dst.VersioningConfigUpdatedAt = src.VersioningConfigUpdatedAt;
            }
            _ => {}
        }
    }
}
