//! The export of the bucket metadata (`GET /api/v1/bucket-metadata`) as a zip, and the types of the import report.
use super::super::rest_kit::{AdminCall, AdminErr, AdminResult, ZipBuf};
use crate::cmd::admin_router::AdminAPIHandlers;
use s3lite_etcd::cmd::ConfigError;
use s3lite_kernel::domain::kernel::objnames::path_clean;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_services::cmd::{
    BUCKET_CORS_CONFIG, BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_REPLICATION_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_TARGETS_FILE, BUCKET_VERSIONING_CONFIG, BucketConfigDocuments, BucketConfigRules,
    BucketMetadata, BucketReplicationSources, OBJECT_LOCK_CONFIG, PoolDecommissionControl,
    SrDepsPorts, canonical_bucket_policy, config, export_error, local_cors_updated_at,
};
use s3lite_types::cmd::{
    BucketLifecycleNotFound, BucketObjectLockConfigNotFound, BucketPolicyNotFound,
    BucketReplicationConfigNotFound, BucketSSEConfigNotFound, BucketTaggingNotFound,
    EndpointsListExt,
};
use s3lite_types::cmd::bucket_options::BucketOptions;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::bucket::versioning;
use crate::admin_types;
use crate::pkg::policy;
use s3lite_service_core::prelude::{Error, Result};
use std::sync::Arc;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_xmlio as xml;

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

/// The result of reading a config of a bucket: None when the bucket has no such config (`absent` knows its not-found error).
pub fn or_absent<T>(read: Result<T>, absent: impl FnOnce(&Error) -> bool) -> Result<Option<T>> {
    match read {
        Ok(config) => Ok(Some(config)),
        Err(err) if absent(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

/// The document of a config that was read: `render` of what was found, None when the bucket has no such config.
fn rendered<T>(read: Result<T>, absent: impl FnOnce(&Error) -> bool, render: impl FnOnce(T) -> Result<Vec<u8>>) -> Result<Option<Vec<u8>>> {
    or_absent(read, absent)?.map(render).transpose()
}

/// The document of the versioning of a bucket; a bucket that never had versioning has none to export.
fn versioning_document(config: Option<Arc<versioning::Versioning>>) -> Result<Option<Vec<u8>>> {
    let config = config.map(|shared| (*shared).clone()).unwrap_or_default();
    if config.status != versioning::ENABLED && config.status != versioning::SUSPENDED {
        return Ok(None);
    }
    xml::marshal(&config).map(Some)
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
        for config in ExportedConfig::ALL {
            let document = self.exported_config(&call.ctx, bucket, config).await.map_err(|error| call.fail_api(export_error(&call.ctx, error, config.file(), bucket)))?;
            let Some(document) = document else { continue };
            // the entries of an archive have distinct names and the archive is in memory: an entry is always written
            zip.add(&path_join(&[bucket, config.file()]), 0o600, Timestamp::now(), &document).expect("an entry is written to an archive in memory");
        }
        Ok(())
    }

    /// The document of one config file of a bucket, None when the bucket has no such config.
    async fn exported_config(&self, ctx: &Ctx, bucket: &str, config: ExportedConfig) -> Result<Option<Vec<u8>>> {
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
    async fn exported_later_config(&self, ctx: &Ctx, bucket: &str, config: ExportedConfig) -> Result<Option<Vec<u8>>> {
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

    async fn export_policy(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_bucket_policy(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketPolicyNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| canonical_bucket_policy(&config).map(Option::unwrap_or_default))
    }

    async fn export_notification(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        self.app.buckets.bucket_metadata_sys.get_notification_config(bucket).await.and_then(|config| xml::marshal(&config).map(Some))
    }

    async fn export_lifecycle(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_lifecycle_config(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketLifecycleNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| config.marshal_xml_bytes())
    }

    async fn export_sse(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_sse_config(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketSSEConfigNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| xml::marshal(&config))
    }

    async fn export_tagging(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_tagging_config(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketTaggingNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| xml::marshal(&config))
    }

    async fn export_cors(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_cors_config_xml(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &ConfigError::NotFound), |(document, _)| Ok(document))
    }

    async fn export_quota(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        // a bucket has the quota document of its metadata, empty when none was set
        self.app.buckets.bucket_metadata_sys.get_quota_config(ctx, bucket).await.and_then(|(config, _)| serde_json::to_vec(&config).map(Some).map_err(Error::from))
    }

    async fn export_object_lock(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_object_lock_config(bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketObjectLockConfigNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| xml::marshal(&config))
    }

    async fn export_versioning(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        self.app.buckets.bucket_metadata_sys.get_versioning_config(bucket).await.and_then(|(config, _)| versioning_document(config))
    }

    async fn export_replication(&self, ctx: &Ctx, bucket: &str) -> Result<Option<Vec<u8>>> {
        let read = self.app.buckets.bucket_metadata_sys.get_replication_config(ctx, bucket).await;
        rendered(read, |error| s3lite_errkit::has(error, &BucketReplicationConfigNotFound { bucket: bucket.to_string(), ..Default::default() }), |(config, _)| xml::marshal(&config))
    }

    async fn export_targets(&self, bucket: &str) -> Result<Option<Vec<u8>>> {
        // the metadata of a bucket always holds its targets, empty when none was set
        self.app.buckets.bucket_metadata_sys.get_bucket_targets_config(bucket).await.and_then(|config| xml::marshal(&config).map(Some))
    }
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

// type importMetadataFields map[string]struct{}
/// The config files of one bucket that the import has set.
#[derive(Default, Clone)]
pub(crate) struct ImportMetadataFields(std::collections::HashSet<ImportedConfig>);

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

/// Copies the configs the import set from the imported metadata into the stored one, each with its time.
pub(crate) fn apply_imported_bucket_metadata(destination: &mut BucketMetadata, source: &mut BucketMetadata, fields: &ImportMetadataFields) {
    for config in ImportedConfig::ALL.into_iter().filter(|config| fields.has(*config)) {
        let (document, imported_at) = config.slot(source);
        let (document, imported_at) = (std::mem::take(document), *imported_at);
        // The import stamps its fields before creating any missing bucket,
        // and a CORS event stamped before bucket creation is discarded as
        // belonging to an older incarnation, so the imported CORS document takes
        // the same monotonic timestamp a local PutBucketCors would assign.
        let updated_at = if config == ImportedConfig::Cors { local_cors_updated_at(destination, imported_at) } else { imported_at };
        let (stored, stored_at) = config.slot(destination);
        *stored = document;
        *stored_at = updated_at;
    }
}
