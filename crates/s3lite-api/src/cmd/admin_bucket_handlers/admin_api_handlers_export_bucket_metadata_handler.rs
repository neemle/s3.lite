use crate::cmd::*;
use crate::prelude::*;
use s3lite_xmlio as xml;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, StreamKind, ZipBuf, pump, stream_reply};
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::cmd::admin_bucket_handlers::constants::{MAX_BUCKET_METADATA_IMPORT_SIZE, STREAM_TICK};
use crate::cmd::admin_bucket_handlers::apply_document::{json_lines, query_values, rendered, versioning_document};
use crate::cmd::admin_bucket_handlers::ExportedConfig;
use crate::cmd::admin_bucket_handlers::bucket_metadata_import::BucketMetadataImport;

impl AdminAPIHandlers {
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
    pub(super) async fn add_bucket_exports(&self, call: &AdminCall, zip: &mut ZipBuf, bucket: &str) -> std::result::Result<(), AdminErr> {
        for config in ExportedConfig::ALL {
            let document = self.exported_config(&call.ctx, bucket, config).await.map_err(|error| call.fail_api(export_error(&call.ctx, error, config.file(), bucket)))?;
            let Some(document) = document else { continue };
            // the entries of an archive have distinct names and the archive is in memory: an entry is always written
            zip.add(&path_join(&[bucket, config.file()]), 0o600, Timestamp::now(), &document).expect("an entry is written to an archive in memory");
        }
        Ok(())
    }

    /// The document of one config file of a bucket, None when the bucket has no such config.
    pub(super) async fn exported_config(&self, ctx: &Ctx, bucket: &str, config: ExportedConfig) -> Result<Option<Vec<u8>>> {
        match config {
            ExportedConfig::Policy => self.export_policy(bucket).await,
            ExportedConfig::Notification => self.export_notification(bucket).await,
            ExportedConfig::Lifecycle => self.export_lifecycle(bucket).await,
            ExportedConfig::Sse => self.export_sse(bucket).await,
            ExportedConfig::Tagging => self.export_tagging(bucket).await,
            // The stored document verbatim: the archive round-trips the bytes that were PUT.
            ExportedConfig::Cors => self.export_cors(bucket).await,
            ExportedConfig::Quota | ExportedConfig::ObjectLock | ExportedConfig::Versioning | ExportedConfig::Replication | ExportedConfig::Targets => {
                self.exported_later_config(ctx, bucket, config).await
            }
        }
    }

    /// The configs of the second half of the archive order (see `exported_config`, the only caller, which sends no other config here).
    pub(super) async fn exported_later_config(&self, ctx: &Ctx, bucket: &str, config: ExportedConfig) -> Result<Option<Vec<u8>>> {
        match config {
            ExportedConfig::Quota => self.export_quota(ctx, bucket).await,
            ExportedConfig::ObjectLock => self.export_object_lock(bucket).await,
            ExportedConfig::Versioning => self.export_versioning(bucket).await,
            ExportedConfig::Replication => self.export_replication(ctx, bucket).await,
            ExportedConfig::Targets => self.export_targets(bucket).await,
            // answered by `exported_config` itself
            ExportedConfig::Policy | ExportedConfig::Notification | ExportedConfig::Lifecycle | ExportedConfig::Sse | ExportedConfig::Tagging | ExportedConfig::Cors => Ok(None),
        }
    }

    pub(super) async fn export_policy(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_bucket_policy(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketPolicyNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| canonical_bucket_policy(&config).map(Option::unwrap_or_default))
    }

    pub(super) async fn export_notification(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        self.app.buckets.bucket_metadata_sys.get_notification_config(bucket).await.and_then(|config| xml::marshal(&config).map(Some))
    }

    pub(super) async fn export_lifecycle(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_lifecycle_config(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketLifecycleNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| config.marshal_xml_bytes())
    }

    pub(super) async fn export_sse(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_sse_config(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketSSEConfigNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| xml::marshal(&config))
    }

    pub(super) async fn export_tagging(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_tagging_config(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketTaggingNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| xml::marshal(&config))
    }

    pub(super) async fn export_cors(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_cors_config_xml(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &ConfigError::NotFound), |(document, _)| Ok(document))
    }

    pub(super) async fn export_quota(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        // a bucket has the quota document of its metadata, empty when none was set
        self.app.buckets.bucket_metadata_sys.get_quota_config(ctx, bucket).await.and_then(|(config, _)| serde_json::to_vec(&config).map(Some).map_err(Error::from))
    }

    pub(super) async fn export_object_lock(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_object_lock_config(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketObjectLockConfigNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| xml::marshal(&config))
    }

    pub(super) async fn export_versioning(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        self.app.buckets.bucket_metadata_sys.get_versioning_config(bucket).await.and_then(|(config, _)| versioning_document(config))
    }

    pub(super) async fn export_replication(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_replication_config(ctx, bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketReplicationConfigNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| xml::marshal(&config))
    }

    pub(super) async fn export_targets(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        // the metadata of a bucket always holds its targets, empty when none was set
        self.app.buckets.bucket_metadata_sys.get_bucket_targets_config(bucket).await.and_then(|config| xml::marshal(&config).map(Some))
    }
}

impl AdminAPIHandlers {
    // ImportBucketMetadataHandler - imports all bucket metadata from a zipped file and overwrite bucket metadata config
    // There are some caveats regarding the following:
    // 1. object lock config - object lock should have been specified at time of bucket creation. Only default retention settings are imported here.
    // 2. Replication config - is omitted from import as remote target credentials are not available from exported data for security reasons.
    // 3. lifecycle config - if transition rules are present, tier name needs to have been defined.
    pub async fn import_bucket_metadata_handler(&self, mut call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::IMPORT_BUCKET_METADATA_ACTION).await?;
        let data = call.body(MAX_BUCKET_METADATA_IMPORT_SIZE).await?;
        let mut archive = ZipIn::new(data.to_vec()).map_err(|_| call.fail(ERR_INVALID_REQUEST))?;
        let report = BucketMetadataImport::new(self.app, call.ctx.clone(), object_api).run(&mut archive).await;
        call.ok_json(&report)
    }
}

impl AdminAPIHandlers {
    // ReplicationDiffHandler - POST /api/v1/buckets/{bucket}/replication/diff: the unreplicated versions of the bucket for a
    // remote target ARN, as JSON lines
    pub(crate) async fn replication_diff_handler(&self, call: AdminCall) -> AdminResult {
        let bucket = call.form("bucket");
        let (object_api, _) = call.auth(policy::REPLICATION_DIFF).await?;
        self.existing_bucket(&call, &object_api, &bucket).await?;
        let options = extract_replicate_diff_opts(&query_values(&call));
        if !options.arn.is_empty() && self.app.repl.bucket_target_sys.get_remote_bucket_target_by_arn(&call.ctx, &bucket, &options.arn).empty() {
            return Err(call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_INVALID_REQUEST, Some(&anyhow!("invalid arn : '{}'", options.arn)))));
        }
        let diff_ch = get_replication_diff(self.app, &call.ctx, object_api, &bucket, options).await.map_err(|error| call.fail_api(to_api_error(&call.ctx, error)))?;
        Ok(stream_reply(&call, StreamKind::JsonLines, move |out, ctx| async move {
            pump(&out, &ctx, diff_ch, STREAM_TICK, json_lines).await;
        }))
    }

    // ReplicationMRFHandler - GET /api/v1/buckets/{bucket}/replication/mrf: the entries of the MRF backlog of the bucket on
    // the node named by `node` (all nodes without it), as JSON lines
    pub async fn replication_mrf_handler(&self, call: AdminCall) -> AdminResult {
        let bucket = call.form("bucket");
        let (object_api, _) = call.auth(policy::REPLICATION_DIFF).await?;
        self.existing_bucket(&call, &object_api, &bucket).await?;
        let mrf_ch = self.app.notify.notification_sys.get_replication_mrf(&call.ctx, &bucket, &call.form("node")).await;
        Ok(stream_reply(&call, StreamKind::JsonLines, move |out, ctx| async move {
            pump(&out, &ctx, mrf_ch, STREAM_TICK, json_lines).await;
        }))
    }
}
