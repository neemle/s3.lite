use s3lite_xmlio as xml;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::encryption as bucketsse;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_host_ports::host::HostPorts;
use s3lite_types::cmd::ObjectExistsAsDirectory;
use s3lite_ports::cmd::ObjectOptions;
use crate::cmd::{
    BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_REPLICATION_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_TARGETS_FILE, OBJECT_LOCK_CONFIG,
    ConfigStore, ObjectIO, delete_config, internal_log_if, parse_bucket_target_config, read_config_with_metadata, save_config,
};
use anyhow::{Result, anyhow};
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_etcd::cmd::ConfigError;
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{pathx, sysdirs::SysDirs, vendor::Vendor};
use s3lite_msgp as msgp;
use s3lite_s3client::pkg::tags;
use s3lite_bucket_rules::internal::bucket::{cors, lifecycle, replication, versioning};
use crate::internal::logger;
use s3lite_policy::domain::policy;
use crate::bucket_meta_types::BucketMetadata;
use crate::bucket_meta_types::constants::{BUCKET_METADATA_FILE, BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION, ENABLED_BUCKET_OBJECT_LOCK_CONFIG, ENABLED_BUCKET_VERSIONING_CONFIG, LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG, LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE, LEGACY_CONFIG_FILES};
use crate::bucket_meta_types::bucket_config::{bucket_targets_kms_context, effective_bucket_versioning, encrypt_bucket_metadata, parse_bucket_quota, parse_present};

impl BucketMetadata {
// parseAllConfigs will parse all configs and populate the private fields.
    // The first error encountered is returned.
    pub async fn parse_all_configs(&mut self, cfg: HostPorts<'_>) -> Result<()> {
        self.parse_policy_to_cors()?;
        self.parse_object_lock_to_replication()?;

        let targets = if self.bucket_targets_config_json.is_empty() {
            admin_types::BucketTargets::default()
        } else {
            parse_bucket_target_config(cfg, &self.name, &self.bucket_targets_config_json, &self.bucket_targets_config_meta_json).await?.unwrap_or_default()
        };
        self.bucket_target_config = Some(Arc::new(targets));
        Ok(())
    }

pub(super) fn parse_policy_to_cors(&mut self) -> Result<()> {
        self.policy_config = parse_present(&self.policy_config_json, |document| policy::parse_bucket_policy_config(document, &self.name))?;
        if !self.notification_config_xml.is_empty() {
            self.notification_config = Some(Arc::new(xml::unmarshal(&self.notification_config_xml)?));
        }
        self.lifecycle_config = parse_present(&self.lifecycle_config_xml, |document| lifecycle::parse_lifecycle_config(document))?;
        self.parse_encryption_config()?;
        self.tagging_config = parse_present(&self.tagging_config_xml, |document| tags::parse_bucket_xml(document))?;
        self.parse_cors_config();
        Ok(())
    }

pub(super) fn parse_object_lock_to_replication(&mut self) -> Result<()> {
        self.object_lock_config = parse_present(&self.object_lock_config_xml, |mut document| objectlock::parse_object_lock_config(&mut document))?;
        self.versioning_config_xml = effective_bucket_versioning(&self.versioning_config_xml, self.object_lock_config.is_some());
        if let Some(versioning_config) = parse_present(&self.versioning_config_xml, |mut document| versioning::parse_config(&mut document))? {
            self.versioning_config = Some(versioning_config);
        }
        if !self.quota_config_json.is_empty() {
            self.quota_config = Some(Arc::new(parse_bucket_quota(&self.name, &self.quota_config_json)?));
        }
        self.replication_config = parse_present(&self.replication_config_xml, |mut document| replication::parse_config(&mut document))?;
        Ok(())
    }

pub(super) fn parse_encryption_config(&mut self) -> Result<()> {
        self.sse_config = None;
        if self.encryption_config_xml.is_empty() {
            return Ok(());
        }
        let sse_config = bucketsse::parse_bucket_sse_config(self.encryption_config_xml.as_slice())?;
        // Rust builds before DOS-83 wrote the root element as <BucketSSEConfig>, which reference cannot load
        // (rollback): normalise the in-memory bytes so that the next metadata save writes
        // <ServerSideEncryptionConfiguration>.
        if self.encryption_config_xml.starts_with(b"<BucketSSEConfig") {
            // (the document of a parsed configuration is written out again; a document that cannot be written stays as it is)
            xml::marshal(&sse_config).into_iter().for_each(|fixed| self.encryption_config_xml = fixed);
        }
        self.sse_config = Some(Arc::new(sse_config));
        Ok(())
    }

// A CORS document that does not parse or validate is kept as an error: the rest of the metadata stays usable.
    pub(super) fn parse_cors_config(&mut self) {
        self.cors_config = None;
        self.cors_config_err = None;
        if self.cors_config_xml.is_empty() {
            return;
        }
        let parsed = cors::parse_bucket_cors_config(self.cors_config_xml.as_slice()).and_then(|config| config.ensure_valid().map(|()| config));
        match parsed {
            Ok(config) => self.cors_config = Some(Arc::new(config)),
            Err(error) => self.cors_config_err = Some(s3lite_errkit::Shared::new(anyhow!("invalid bucket CORS configuration: {error}"))),
        }
    }

// Whether the remote targets are stored without encryption although a key service is configured.
    pub fn targets_need_encryption(&self, host: HostPorts<'_>) -> bool {
        !self.bucket_targets_config_json.is_empty() && host.kms.kms().is_some() && self.bucket_targets_config_meta_json.is_empty()
    }

pub async fn get_all_legacy_configs(&mut self, ctx: &Ctx, object_api: &dyn ObjectIO) -> Result<HashMap<String, Vec<u8>>> {
        let mut configs: HashMap<String, Vec<u8>> = HashMap::with_capacity(LEGACY_CONFIG_FILES.len());

        // Handle migration from lockEnabled to newer format.
        if self.lock_enabled {
            configs.insert(OBJECT_LOCK_CONFIG.to_string(), ENABLED_BUCKET_OBJECT_LOCK_CONFIG.clone());
            self.lock_enabled = false; // legacy value unset it
            // we are only interested in b.ObjectLockConfigXML or objectLockConfig value
        }

        for legacy_file in LEGACY_CONFIG_FILES {
            let config_file = pathx::join(&[BUCKET_META_PREFIX, &self.name, legacy_file]);
            match read_config_with_metadata(ctx, object_api, &config_file, ObjectOptions::default()).await {
                Ok((config_data, info)) => {
                    configs.insert(legacy_file.to_string(), config_data);
                    self.created = info.mod_time;
                }
                // in FS mode it possible that we have actual files in this folder;
                // a legacy file that is not found: proceed to look for new metadata.
                Err(error) if s3lite_errkit::find::<_, ObjectExistsAsDirectory>(&error).is_some() || s3lite_errkit::has(&error, &ConfigError::NotFound) => {}
                Err(error) => return Err(error),
            }
        }

        Ok(configs)
    }

pub fn apply_legacy_configs(&mut self, configs: &HashMap<String, Vec<u8>>) {
        for (legacy_file, config_data) in configs {
            match legacy_file.as_str() {
                LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE if String::from_utf8_lossy(config_data) == LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG => {
                    self.object_lock_config_xml = ENABLED_BUCKET_OBJECT_LOCK_CONFIG.clone();
                    self.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.clone();
                    self.lock_enabled = false; // legacy value unset it
                    // we are only interested in b.ObjectLockConfigXML
                }
                BUCKET_POLICY_CONFIG => self.policy_config_json = config_data.clone(),
                BUCKET_NOTIFICATION_CONFIG => self.notification_config_xml = config_data.clone(),
                BUCKET_LIFECYCLE_CONFIG => self.lifecycle_config_xml = config_data.clone(),
                BUCKET_SSE_CONFIG => self.encryption_config_xml = config_data.clone(),
                BUCKET_TAGGING_CONFIG => self.tagging_config_xml = config_data.clone(),
                OBJECT_LOCK_CONFIG => {
                    self.object_lock_config_xml = config_data.clone();
                    self.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.clone();
                }
                BUCKET_QUOTA_CONFIG_FILE => self.quota_config_json = config_data.clone(),
                BUCKET_REPLICATION_CONFIG => self.replication_config_xml = config_data.clone(),
                BUCKET_TARGETS_FILE => self.bucket_targets_config_json = config_data.clone(),
                _ => {}
            }
        }
        self.default_timestamps();
    }

pub async fn convert_legacy_configs(&mut self, config: HostPorts<'_>, ctx: &Ctx, object_api: &dyn ConfigStore, configs: &HashMap<String, Vec<u8>>) -> Result<()> {
        self.apply_legacy_configs(configs);

        self.save(config, ctx, object_api).await?;

        for legacy_file in configs.keys() {
            let config_file = pathx::join(&[BUCKET_META_PREFIX, &self.name, legacy_file]);
            if let Err(error) = delete_config(ctx, object_api, &config_file).await
                && !s3lite_errkit::has(&error, &ConfigError::NotFound)
            {
                internal_log_if(ctx, error, &[logger::WARNING_KIND]);
            }
        }

        Ok(())
    }

// default timestamps to metadata Created timestamp if unset.
    pub fn default_timestamps(&mut self) {
        let created = self.created;
        let updated_at_times = [
            &mut self.policy_config_updated_at,
            &mut self.encryption_config_updated_at,
            &mut self.tagging_config_updated_at,
            &mut self.object_lock_config_updated_at,
            &mut self.quota_config_updated_at,
            &mut self.replication_config_updated_at,
            &mut self.versioning_config_updated_at,
            &mut self.lifecycle_config_updated_at,
            &mut self.notification_config_updated_at,
            &mut self.bucket_targets_config_updated_at,
            &mut self.bucket_targets_config_meta_updated_at,
        ];
        for updated_at in updated_at_times {
            if updated_at.is_zero() {
                *updated_at = created;
            }
        }
    }

// Save config to supplied ObjectLayer api.
    pub async fn save(&mut self, config: HostPorts<'_>, ctx: &Ctx, api: &dyn ObjectIO) -> Result<()> {
        self.parse_all_configs(config).await?;
        let data = self.stored_document(api)?;

        let config_file = pathx::join(&[BUCKET_META_PREFIX, &self.name, BUCKET_METADATA_FILE]);
        save_config(ctx, api, &config_file, &data).await
    }

// The bytes that are saved: the header and the encoded metadata. A kept CORS error refuses the save.
    fn stored_document(&self, api: &dyn ObjectIO) -> Result<Vec<u8>> {
        if let Some(error) = &self.cors_config_err {
            return Err(error.error());
        }

        // Initialize the header.
        let mut data: Vec<u8> = Vec::with_capacity(self.msgsize() + 4);
        data.extend_from_slice(&BUCKET_METADATA_FORMAT.to_le_bytes());
        data.extend_from_slice(&BUCKET_METADATA_VERSION.to_le_bytes());

        // Marshal the bucket metadata; only a volume that is not the product's native one is read by another server too
        if api.store_sys_dirs() != &SysDirs::for_vendor(&Vendor::default()) && self.never_had_cors() {
            // the result is returned as it is: the encoder's own output is never refused, so there is no error to add here
            return without_cors_keys(&self.encode_msg(Vec::new())).map(|body| {
                data.extend(body);
                data
            });
        }
        Ok(self.encode_msg(data))
    }

// Whether no bucket CORS was ever stored or removed: there is no document and no time of one. A removal is remembered by
// its time alone, whatever that time is.
    fn never_had_cors(&self) -> bool {
        self.cors_config_xml.is_empty() && self.cors_config_updated_at.is_zero()
    }

// migrate config for remote targets by encrypting data if currently unencrypted and kms is configured.
    pub async fn migrate_target_config(&mut self, host: HostPorts<'_>, ctx: &Ctx, object_api: &dyn ObjectIO) -> Result<()> {
        // early return if no targets or already encrypted
        if !self.targets_need_encryption(host) {
            return Ok(());
        }

        let kms_context = bucket_targets_kms_context(&self.name);
        let (encrypted, encrypted_meta) = encrypt_bucket_metadata(host, host, &self.name, &self.bucket_targets_config_json, kms_context).await?;

        self.bucket_targets_config_json = encrypted;
        self.bucket_targets_config_meta_json = encrypted_meta;
        self.save(host, ctx, object_api).await
    }
}

/// The encoded document `encoded` without the two keys of the bucket CORS, which the original server's document does not have.
fn without_cors_keys(encoded: &[u8]) -> Result<Vec<u8>> {
    const CORS_KEYS: [&str; 2] = ["CorsConfigXML", "CorsConfigUpdatedAt"];
    let (count, mut rest) = msgp::read_map_header_bytes(encoded)?;
    let mut pairs = Vec::with_capacity(encoded.len());
    let mut kept = 0;
    for _ in 0..count {
        let pair = rest;
        let (key, value) = msgp::read_string_bytes(pair)?;
        rest = msgp::skip(value)?;
        if !CORS_KEYS.contains(&key.as_str()) {
            pairs.extend_from_slice(&pair[..pair.len() - rest.len()]);
            kept += 1;
        }
    }
    let mut out = msgp::append_map_header(Vec::new(), kept);
    out.append(&mut pairs);
    Ok(out)
}

#[cfg(test)]
#[path = "without_cors_keys_tests.rs"]
mod without_cors_keys_tests;
