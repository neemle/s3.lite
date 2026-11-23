//! The import of bucket metadata (`PUT /api/v1/bucket-metadata`) from the zip of the export.
use super::super::rest_kit::{AdminCall, AdminResult};
use anyhow::anyhow;
use crate::cmd::bucket;
use crate::cmd::admin_bucket_handlers::{
    ImportMetaReport, ImportMetadataFields, ImportedConfig, REPLICATED_IMPORTS,
    apply_imported_bucket_metadata, versioning_document,
};
use crate::cmd::admin_router::AdminAPIHandlers;
use crate::cmd::kms_handlers::probe_kms_key;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_config::internal::config;
use s3lite_crypto::internal::crypto::Type;
use s3lite_etcd::cmd::ConfigError;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_ports::cmd::object_api_interface::MakeBucketOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    AppState, AuthPorts, BUCKET_VERSIONING_CONFIG, BatchMetricsView, BucketEncryptionQueries,
    BucketMetadata, BucketMetadataBroadcast, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries, EncryptionError, HostPorts,
    KmsAccess, LifecycleSysHandle, MAX_BUCKET_CORS_SIZE, MAX_BUCKET_POLICY_SIZE,
    MAX_BUCKET_SSE_CONFIG_SIZE, NotificationTargets, OBJECT_LOCK_CONFIG, ReplicationStatsReports,
    SiteReplicationHooks, SiteReplicationState, SrDepsPorts, ZipIn, bg_context,
    bucket_config_payload, bucket_lifecycle, bucket_policy, canonical_bucket_policy, document,
    ensure_bucket_metadata_created, get_replication_config, load_bucket_metadata_parse,
    local_bucket_config_updated_at, lock_bucket_metadata, new_bucket_cors_replication_event,
    parse_bucket_policy_strict_bytes, parse_bucket_quota, read_bucket_metadata, region,
    validate_bucket_sse_config, validate_cors_replication_payload, validate_transition_tier,
};
use s3lite_types::cmd::{EndpointsListExt, HTTPRangeSpecMethods};
use s3lite_types::prelude::{Error, Result};
use s3lite_types::reloc::api_errors::{
    ERROR_CODES, ERR_ENTITY_TOO_LARGE, ERR_INVALID_REQUEST, ERR_KMS_NOT_CONFIGURED,
    ERR_MALFORMED_XML, ERR_POLICY_INVALID_VERSION, ERR_POLICY_TOO_LARGE,
};
use std::collections::HashMap;
use std::sync::Arc;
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
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::versioning;
use crate::internal::event;
use crate::internal::kms;
use crate::admin_types;
use crate::pkg::policy;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use crate::s3_client::pkg::tags;
use base64::Engine as _;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_xmlio as xml;
use std::collections::HashSet;
use std::io::Read;

/// The largest zip of bucket metadata that is imported.
const MAX_BUCKET_METADATA_IMPORT_SIZE: usize = 1 << 30;

/// Maximum size of a bucket versioning configuration document of the import.
const MAX_BUCKET_VERSIONING_CONFIG_SIZE: i64 = 1024 * 1024;

/// The error of a document that is not well formed XML.
fn malformed_xml(cause: impl std::fmt::Display) -> Error {
    anyhow!("{} ({})", ERROR_CODES[&ERR_MALFORMED_XML].description, cause)
}

/// Stores the document of a config file and the time of the import in the fields of the bucket metadata.
fn store_document(metadata: &mut BucketMetadata, config: ImportedConfig, document: Vec<u8>, updated_at: Timestamp) {
    let (stored, stored_at) = config.slot(metadata);
    *stored = document;
    *stored_at = updated_at;
}

/// The document as the replication hooks carry it: base64, None when there is none.
fn encode_document(document: &[u8]) -> Option<String> {
    // TODO(port): Go distinguishes nil from empty slice
    (!document.is_empty()).then(|| base64::engine::general_purpose::STANDARD.encode(document))
}

/// Stamps the replicated configs that the import changed with the time of the commit and the payload the peers expect.
fn stamp_replicated_configs(merged: &mut BucketMetadata, bucket: &str, fields: &ImportMetadataFields, commit_at: Timestamp) {
    for config in REPLICATED_IMPORTS.into_iter().filter(|config| fields.has(*config)) {
        let lock_enabled = !merged.object_lock_config_xml.is_empty();
        let (document, stamp) = config.slot(merged);
        // the document passed the parser of its config when it was read from the archive
        let (payload, _) = bucket_config_payload(bucket, config.file(), document.clone(), lock_enabled).expect("an imported document is a valid config");
        *document = payload;
        *stamp = commit_at;
    }
}

/// The bytes of an entry of the archive, at most `limit`.
fn read_entry(reader: &mut dyn Read, limit: u64) -> Result<Vec<u8>> {
    let mut document = Vec::new();
    reader.take(limit).read_to_end(&mut document).map(|_| document).map_err(Error::from)
}

/// The import of the zip of one request: it reads the configs of the archive into the metadata of their buckets, then
/// commits every bucket it touched and tells the peers of the site replication. What went wrong is in the report.
struct BucketMetadataImport {
    app: &'static AppState,
    host: HostPorts<'static>,
    ctx: Ctx,
    object_api: Arc<dyn ObjectLayer>,
    report: ImportMetaReport,
    metadata: HashMap<String, BucketMetadata>,
    imported: HashMap<String, ImportMetadataFields>,
    /// Buckets whose metadata could not be read: nothing of them is imported.
    blocked: HashSet<String>,
    updated_at: Timestamp,
}

impl BucketMetadataImport {
    fn new(app: &'static AppState, ctx: Ctx, object_api: Arc<dyn ObjectLayer>) -> Self {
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

    async fn run(mut self, archive: &mut ZipIn) -> admin_types::BucketMetaImportErrs {
        self.read_current_metadata(archive).await;
        // import object lock config if any - order of import matters here.
        self.import_object_lock(archive).await;
        self.import_versioning(archive).await;
        self.import_other_configs(archive).await;
        self.commit_buckets().await;
        self.report.bucket_meta_import_errs
    }

    /// The bucket and the config file an archive entry names (`bucket/<config.json>`), else a note in the report.
    fn split_entry<'a>(&mut self, name: &'a str) -> Option<(&'a str, &'a str)> {
        let parts: Vec<&str> = name.split(SLASH_PATH_SEPARATOR).collect();
        // expecting bucket/configfile in the zipfile
        if let [bucket, config_file] = parts[..] {
            return Some((bucket, config_file));
        }
        self.report.set_status(name, "", Some(&anyhow!("malformed zip - expecting format bucket/<config.json>")));
        None
    }

    /// The entries to import: the bucket and the config file of each, the buckets that are blocked left out.
    fn importable_entries(&mut self, archive: &ZipIn) -> Vec<(String, String, String)> {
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
    async fn read_current_metadata(&mut self, archive: &ZipIn) {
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
    async fn ensure_bucket(&mut self, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        if self.metadata.contains_key(bucket) {
            return Ok(());
        }
        self.object_api.make_bucket(&self.ctx, bucket, options).await?;
        let (metadata, _) = self.app.buckets.bucket_metadata_sys.get_value(bucket);
        self.metadata.insert(bucket.to_string(), metadata);
        Ok(())
    }

    /// Takes the outcome of one config file into the metadata and the report.
    fn record(&mut self, bucket: &str, config: ImportedConfig, outcome: Result<Vec<u8>>) {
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

    async fn import_object_lock(&mut self, archive: &mut ZipIn) {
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

    async fn object_lock_document(&mut self, bucket: &str, reader: &mut (dyn Read + Send)) -> Result<Vec<u8>> {
        let config = objectlock::parse_object_lock_config(reader).map_err(malformed_xml)?;
        let options = MakeBucketOptions {
            lock_enabled: config.enabled(),
            force_create: true, // ignore if it already exists
            ..Default::default()
        };
        self.ensure_bucket(bucket, options).await?;
        xml::marshal(&config)
    }

    async fn import_versioning(&mut self, archive: &mut ZipIn) {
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

    async fn versioning_document(&mut self, bucket: &str, reader: &mut (dyn Read + Send)) -> Result<Vec<u8>> {
        let config = versioning::parse_config(&mut reader.take(MAX_BUCKET_VERSIONING_CONFIG_SIZE as u64))?;
        self.ensure_bucket(bucket, MakeBucketOptions { force_create: true, ..Default::default() }).await?;
        self.check_versioning_change(bucket, &config).await?;
        xml::marshal(&config).map_err(malformed_xml)
    }

    /// A versioning state that suspends versioning or excludes prefixes is refused where replication or object lock rely on it.
    async fn check_versioning_change(&self, bucket: &str, config: &versioning::Versioning) -> Result<()> {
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

    async fn import_other_configs(&mut self, archive: &mut ZipIn) {
        for name in archive.names() {
            let size = archive.size(&name);
            match archive.open(&name) {
                Ok(mut reader) => self.import_entry(&name, &mut reader, size).await,
                Err(error) => self.report.set_status(&name, "", Some(&error)),
            }
        }
    }

    /// Imports one entry of the archive, unless it is of a bucket that is blocked or a file the import leaves alone.
    async fn import_entry(&mut self, name: &str, reader: &mut (dyn Read + Send), size: i64) {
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
    async fn config_document(&self, bucket: &str, config: ImportedConfig, reader: &mut (dyn Read + Send), size: i64) -> Option<Result<Vec<u8>>> {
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

    fn notification_document(&self, reader: &mut dyn Read, size: i64) -> Result<Vec<u8>> {
        let region = self.host.site.snapshot().region();
        let config = event::parse_config(reader.take(size as u64), &region, &self.app.notify.event_notifier.target_list()).map_err(malformed_xml)?;
        xml::marshal(&config)
    }

    async fn lifecycle_document(&self, bucket: &str, reader: &mut (dyn Read + Send), size: i64) -> Result<Vec<u8>> {
        let bucket_lifecycle = lifecycle::parse_lifecycle_config(reader.take(size as u64))?;
        let lock_config = self.app.buckets.bucket_object_lock_sys.get_value(bucket).await?;
        // Validate the received bucket policy document
        bucket_lifecycle.ensure_valid(&lock_config)?;
        // Validate the transition storage ARNs
        validate_transition_tier(&self.app.tiers.tier_config_mgr, &bucket_lifecycle).await?;
        bucket_lifecycle.marshal_xml_bytes()
    }

    async fn sse_document(&self, reader: &mut (dyn Read + Send)) -> Result<Vec<u8>> {
        // Parse bucket encryption xml
        let config = validate_bucket_sse_config(&mut reader.take(MAX_BUCKET_SSE_CONFIG_SIZE as u64)).map_err(malformed_xml)?;
        self.probe_kms_key(config.key_id()).await?;
        xml::marshal(&config)
    }

    /// Checks that the KMS is there and, when a key is named, that it can be used.
    async fn probe_kms_key(&self, key_name: String) -> Result<()> {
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

    /// Announces the bucket to the peers of the site replication; the first error of the announcements is returned.
    async fn announce(&self, bucket: &str, metadata: &BucketMetadata, fields: &ImportMetadataFields, commit_at: Timestamp) -> Option<Error> {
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
    async fn merge_and_save(&self, bucket: &str, imported: &mut BucketMetadata, fields: &ImportMetadataFields) -> Result<(BucketMetadata, Timestamp)> {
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

    async fn commit_buckets(&mut self) {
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

/// The hook of the bucket metadata the peers get for the configs the import changed, None when there is nothing to tell.
fn shared_metadata_hook(bucket: &str, metadata: &BucketMetadata, fields: &ImportMetadataFields, commit_at: Timestamp) -> Option<admin_types::SRBucketMeta> {
    let mut hook = admin_types::SRBucketMeta { bucket: bucket.to_string(), updated_at: commit_at, ..Default::default() };
    let mut needed = false;
    if fields.has(ImportedConfig::Quota) {
        hook.quota = metadata.quota_config_json.clone();
        needed = true;
    }
    if fields.has(ImportedConfig::Policy) {
        hook.policy = metadata.policy_config_json.clone();
        needed |= !hook.policy.is_empty();
    }
    if fields.has(ImportedConfig::Versioning) {
        hook.versioning = encode_document(&metadata.versioning_config_xml);
        needed = true;
    }
    if fields.has(ImportedConfig::Tagging) {
        hook.tags = encode_document(&metadata.tagging_config_xml);
        needed = true;
    }
    if fields.has(ImportedConfig::ObjectLock) {
        hook.object_lock_config = encode_document(&metadata.object_lock_config_xml);
        needed = true;
    }
    if fields.has(ImportedConfig::Sse) {
        hook.sse_config = encode_document(&metadata.encryption_config_xml);
        needed = true;
    }
    needed.then_some(hook)
}

fn policy_document(bucket: &str, reader: &mut dyn Read, size: i64) -> Result<Vec<u8>> {
    // Error out if Content-Length is beyond allowed size.
    if size > MAX_BUCKET_POLICY_SIZE {
        return Err(anyhow!(ERR_POLICY_TOO_LARGE.string()));
    }
    read_entry(reader, size as u64).and_then(|bytes| canonical_policy(bucket, &bytes))
}

/// The canonical document of the bucket policy that `bytes` hold.
fn canonical_policy(bucket: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let bucket_policy = parse_bucket_policy_strict_bytes(bytes, bucket)?;
    // Version in policy must not be empty
    if bucket_policy.version.is_empty() {
        return Err(anyhow!(ERR_POLICY_INVALID_VERSION.string()));
    }
    canonical_bucket_policy(&bucket_policy).map(Option::unwrap_or_default)
}

fn tagging_document(reader: &mut dyn Read, size: i64) -> Result<Vec<u8>> {
    let tags = tags::parse_bucket_xml(reader.take(size as u64)).map_err(malformed_xml)?;
    xml::marshal(&tags)
}

fn quota_document(bucket: &str, reader: &mut dyn Read) -> Result<Vec<u8>> {
    read_entry(reader, u64::MAX).and_then(|data| parse_bucket_quota(bucket, &data).map(|_| data))
}

fn cors_document(reader: &mut dyn Read, size: i64) -> Result<Vec<u8>> {
    if size > MAX_BUCKET_CORS_SIZE {
        return Err(anyhow!(ERR_ENTITY_TOO_LARGE.string()));
    }
    // Read one byte past the declared size: stopping exactly at sz
    // leaves archive/zip short of EOF, so it never verifies the entry
    // checksum and a corrupt entry carrying well formed XML would be
    // stored as a valid document. The extra byte also lets the reader
    // reject an entry longer than it declares.
    read_entry(reader, (size + 1) as u64).and_then(|document| validate_cors_replication_payload(Some(&document)).map_err(malformed_xml).map(|()| document))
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
