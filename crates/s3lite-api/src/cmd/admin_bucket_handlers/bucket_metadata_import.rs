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
use crate::cmd::admin_bucket_handlers::constants::MAX_BUCKET_VERSIONING_CONFIG_SIZE;
use crate::cmd::admin_bucket_handlers::apply_document::{cors_document, malformed_xml, policy_document, quota_document, store_document, tagging_document, versioning_document};
use crate::cmd::admin_bucket_handlers::import_meta_report::ImportMetaReport;
use crate::cmd::admin_bucket_handlers::imported_config::ImportedConfig;
use crate::cmd::admin_bucket_handlers::import_metadata_fields::ImportMetadataFields;

/// The import of the zip of one request: it reads the configs of the archive into the metadata of their buckets, then
/// commits every bucket it touched and tells the peers of the site replication. What went wrong is in the report.
pub(super) struct BucketMetadataImport {
    pub(super) app: &'static AppState,
    pub(super) host: HostPorts<'static>,
    pub(super) ctx: Ctx,
    pub(super) object_api: Arc<dyn ObjectLayer>,
    pub(super) report: ImportMetaReport,
    pub(super) metadata: HashMap<String, BucketMetadata>,
    pub(super) imported: HashMap<String, ImportMetadataFields>,
    /// Buckets whose metadata could not be read: nothing of them is imported.
    pub(super) blocked: HashSet<String>,
    pub(super) updated_at: Timestamp,
}

impl BucketMetadataImport {
pub(super) fn new(app: &'static AppState, ctx: Ctx, object_api: Arc<dyn ObjectLayer>) -> Self {
        BucketMetadataImport {
            app,
            host: app.host_ports(),
            ctx,
            object_api,
            report: ImportMetaReport::default(),
            metadata: HashMap::new(),
            imported: HashMap::new(),
            blocked: HashSet::new(),
            updated_at: utc_now(),
        }
    }

pub(super) async fn run(mut self, archive: &mut ZipIn) -> admin_types::BucketMetaImportErrs {
        self.read_current_metadata(archive).await;
        // import object lock config if any - order of import matters here.
        self.import_object_lock(archive).await;
        self.import_versioning(archive).await;
        self.import_other_configs(archive).await;
        self.commit_buckets().await;
        self.report.bucket_meta_import_errs
    }

/// The bucket and the config file an archive entry names (`bucket/<config.json>`), else a note in the report.
    pub(super) fn split_entry<'a>(&mut self, name: &'a str) -> Option<(&'a str, &'a str)> {
        let parts: Vec<&str> = name.split(SLASH_PATH_SEPARATOR).collect();
        // expecting bucket/configfile in the zipfile
        if let [bucket, config_file] = parts[..] {
            return Some((bucket, config_file));
        }
        self.report.set_status(name, "", Some(&anyhow!("malformed zip - expecting format bucket/<config.json>")));
        None
    }

/// The entries to import: the bucket and the config file of each, the buckets that are blocked left out.
    pub(super) fn importable_entries(&mut self, archive: &ZipIn) -> Vec<(String, String, String)> {
        let mut entries = Vec::new();
        for name in archive.names() {
            let Some((bucket, config_file)) = self.split_entry(&name) else { continue };
            if !self.blocked.contains(bucket) {
                entries.push((name.clone(), bucket.to_string(), config_file.to_string()));
            }
        }
        entries
    }

/// The metadata the buckets of the archive have now; a bucket whose metadata cannot be read is blocked.
    pub(super) async fn read_current_metadata(&mut self, archive: &ZipIn) {
        for name in archive.names() {
            let Some((bucket, _)) = self.split_entry(&name) else { continue };
            let (metadata, read_error) = read_bucket_metadata(&self.ctx, &self.object_api, bucket).await;
            match read_error {
                None => {
                    self.metadata.insert(bucket.to_string(), metadata);
                }
                Some(error) if !s3lite_errkit::has(&error, &ConfigError::NotFound) => {
                    self.report.set_status(bucket, "", Some(&error));
                    self.blocked.insert(bucket.to_string());
                }
                Some(_) => {}
            }
        }
    }

/// Creates the bucket when the archive is the first to name it, and starts from its metadata.
    pub(super) async fn ensure_bucket(&mut self, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        if self.metadata.contains_key(bucket) {
            return Ok(());
        }
        self.object_api.make_bucket(&self.ctx, bucket, options).await?;
        let (metadata, _) = self.app.buckets.bucket_metadata_sys.get_value(bucket);
        self.metadata.insert(bucket.to_string(), metadata);
        Ok(())
    }

/// Takes the outcome of one config file into the metadata and the report.
    pub(super) fn record(&mut self, bucket: &str, config: ImportedConfig, outcome: Result<Vec<u8>>) {
        match outcome {
            Ok(document) => {
                // a document is read after its bucket was made sure of
                let metadata = self.metadata.get_mut(bucket).expect("the metadata of the bucket of an imported document");
                store_document(metadata, config, document, self.updated_at);
                self.imported.entry(bucket.to_string()).or_default().add(config);
                self.report.set_status(bucket, config.file(), None);
            }
            Err(error) => self.report.set_status(bucket, config.file(), Some(&error)),
        }
    }

pub(super) async fn import_object_lock(&mut self, archive: &mut ZipIn) {
        for (name, bucket, config_file) in self.importable_entries(archive) {
            if config_file != OBJECT_LOCK_CONFIG {
                continue;
            }
            let outcome = match archive.open(&name) {
                Ok(mut reader) => self.object_lock_document(&bucket, &mut reader).await,
                Err(error) => Err(error),
            };
            self.record(&bucket, ImportedConfig::ObjectLock, outcome);
        }
    }

pub(super) async fn object_lock_document(&mut self, bucket: &str, reader: &mut (dyn Read + Send)) -> Result<Vec<u8>> {
        let config = objectlock::parse_object_lock_config(reader).map_err(malformed_xml)?;
        let options = MakeBucketOptions {
            lock_enabled: config.enabled(),
            force_create: true, // ignore if it already exists
            ..Default::default()
        };
        self.ensure_bucket(bucket, options).await?;
        xml::marshal(&config)
    }

pub(super) async fn import_versioning(&mut self, archive: &mut ZipIn) {
        for (name, bucket, config_file) in self.importable_entries(archive) {
            if config_file != BUCKET_VERSIONING_CONFIG {
                continue;
            }
            let outcome = match archive.open(&name) {
                Ok(mut reader) => self.versioning_document(&bucket, &mut reader).await,
                Err(error) => Err(error),
            };
            self.record(&bucket, ImportedConfig::Versioning, outcome);
        }
    }

pub(super) async fn versioning_document(&mut self, bucket: &str, reader: &mut (dyn Read + Send)) -> Result<Vec<u8>> {
        let config = versioning::parse_config(&mut reader.take(MAX_BUCKET_VERSIONING_CONFIG_SIZE as u64))?;
        self.ensure_bucket(bucket, MakeBucketOptions { force_create: true, ..Default::default() }).await?;
        self.check_versioning_change(bucket, &config).await?;
        xml::marshal(&config).map_err(malformed_xml)
    }

/// A versioning state that suspends versioning or excludes prefixes is refused where replication or object lock rely on it.
    pub(super) async fn check_versioning_change(&self, bucket: &str, config: &versioning::Versioning) -> Result<()> {
        if !(config.suspended() || config.prefixes_excluded()) {
            return Ok(());
        }
        if self.app.repl.site_replication_sys.is_enabled() {
            return Err(anyhow!("Cluster replication is enabled for this site, so the versioning state cannot be suspended or exclude prefixes."));
        }
        let lock_config = self.app.buckets.bucket_object_lock_sys.get_value(bucket).await.unwrap_or_default();
        if lock_config.lock_enabled {
            return Err(anyhow!("An Object Lock configuration is present on this bucket, so the versioning state cannot be suspended or exclude prefixes."));
        }
        let replication_config = get_replication_config(&self.app.buckets, &self.ctx, bucket).await.unwrap_or_default();
        if replication_config.is_some() {
            return Err(anyhow!("A replication configuration is present on this bucket, so the versioning state cannot be suspended or exclude prefixes."));
        }
        Ok(())
    }

pub(super) async fn import_other_configs(&mut self, archive: &mut ZipIn) {
        for name in archive.names() {
            let size = archive.size(&name);
            match archive.open(&name) {
                Ok(mut reader) => self.import_entry(&name, &mut reader, size).await,
                Err(error) => self.report.set_status(&name, "", Some(&error)),
            }
        }
    }

/// Imports one entry of the archive, unless it is of a bucket that is blocked or a file the import leaves alone.
    pub(super) async fn import_entry(&mut self, name: &str, reader: &mut (dyn Read + Send), size: i64) {
        let Some((bucket, config_file)) = self.split_entry(name) else { return };
        if self.blocked.contains(bucket) {
            return;
        }
        // create bucket if it does not exist yet.
        if let Err(error) = self.ensure_bucket(bucket, MakeBucketOptions { force_create: true, ..Default::default() }).await {
            self.report.set_status(bucket, "", Some(&error));
            return;
        }
        let Some(config) = ImportedConfig::from_file(config_file) else { return };
        if let Some(outcome) = self.config_document(bucket, config, reader, size).await {
            self.record(bucket, config, outcome);
        }
    }

/// The document of a config file of the archive, None for a file the import leaves alone (the object lock and
    /// versioning configs have their own pass).
    pub(super) async fn config_document(&self, bucket: &str, config: ImportedConfig, reader: &mut (dyn Read + Send), size: i64) -> Option<Result<Vec<u8>>> {
        Some(match config {
            ImportedConfig::Notification => self.notification_document(reader, size),
            ImportedConfig::Policy => policy_document(bucket, reader, size),
            ImportedConfig::Lifecycle => self.lifecycle_document(bucket, reader, size).await,
            ImportedConfig::Sse => self.sse_document(reader).await,
            ImportedConfig::Tagging => tagging_document(reader, size),
            ImportedConfig::Quota => quota_document(bucket, reader),
            ImportedConfig::Cors => cors_document(reader, size),
            ImportedConfig::ObjectLock | ImportedConfig::Versioning => return None,
        })
    }

pub(super) fn notification_document(&self, reader: &mut dyn Read, size: i64) -> Result<Vec<u8>> {
        let region = self.host.site.snapshot().region();
        let config = event::parse_config(reader.take(size as u64), &region, &self.app.notify.event_notifier.target_list()).map_err(malformed_xml)?;
        xml::marshal(&config)
    }

pub(super) async fn lifecycle_document(&self, bucket: &str, reader: &mut (dyn Read + Send), size: i64) -> Result<Vec<u8>> {
        let bucket_lifecycle = lifecycle::parse_lifecycle_config(reader.take(size as u64))?;
        let lock_config = self.app.buckets.bucket_object_lock_sys.get_value(bucket).await?;
        // Validate the received bucket policy document
        bucket_lifecycle.ensure_valid(&lock_config)?;
        // Validate the transition storage ARNs
        validate_transition_tier(&self.app.tiers.tier_config_mgr, &bucket_lifecycle).await?;
        bucket_lifecycle.marshal_xml_bytes()
    }

pub(super) async fn sse_document(&self, reader: &mut (dyn Read + Send)) -> Result<Vec<u8>> {
        // Parse bucket encryption xml
        let config = validate_bucket_sse_config(&mut reader.take(MAX_BUCKET_SSE_CONFIG_SIZE as u64)).map_err(malformed_xml)?;
        self.probe_kms_key(config.key_id()).await?;
        xml::marshal(&config)
    }

/// Checks that the KMS is there and, when a key is named, that it can be used.
    pub(super) async fn probe_kms_key(&self, key_name: String) -> Result<()> {
        // Return error if KMS is not initialized
        let Some(kms_service) = self.host.kms.kms() else {
            return Err(anyhow!("{}", ERROR_CODES[&ERR_KMS_NOT_CONFIGURED].description));
        };
        if key_name.is_empty() {
            return Ok(());
        }
        let mut associated_data = kms::Context::default();
        associated_data.0.insert("s3.lite admin API".to_string(), "ServerInfoHandler".to_string()); // Context for a test key operation
        let mut request = kms::GenerateKeyRequest { name: key_name, associated_data, ..Default::default() };
        let Err(error) = kms_service.generate_key(&mut request).await else {
            return Ok(());
        };
        if s3lite_errkit::has(&error, &kms::ERR_KEY_NOT_FOUND) {
            return Err(anyhow::Error::new(EncryptionError::KMSKeyNotFound));
        }
        Err(error)
    }
}
