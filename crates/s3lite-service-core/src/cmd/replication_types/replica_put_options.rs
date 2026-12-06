use crate::cmd::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use crate::{admin_types, s3_client};
use crate::internal::{amztime, auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use crate::internal::config::storageclass;
use crate::s3_client::pkg::{encrypt, tags};
use chrono::{DateTime, Utc};
use crate::admin_types::ProxyMetric;
use crate::cmd::replication_types::case_insensitive_map::CaseInsensitiveMap;
use crate::cmd::replication_types::put_replication::{get_crc_meta, is_standard_header, replication_tagging_timestamp};

/// Builds the options a replica is written with from the metadata of its source version.
pub(super) struct ReplicaPutOptions<'a> {
    pub(super) source: &'a ObjectInfo,
    pub(super) headers: CaseInsensitiveMap<'a>,
    pub(super) ssec: bool,
    pub(super) options: s3c::PutObjectOptions,
}

impl<'a> ReplicaPutOptions<'a> {
    pub(super) fn new(source: &'a ObjectInfo) -> Result<Self> {
        let ssec = crypto::SSEC.is_encrypted(&source.user_defined);
        // An SSE-C object is replicated as raw ciphertext, and the replication
        // headers carry no compression state. Sending a compressed SSE-C object
        // would land a replica that decrypts to an S2 stream instead of the
        // object, so fail loudly instead of writing a wrong replica.
        if ssec && source.is_compressed() {
            return Err(anyhow!("replication of a compressed SSE-C object is not supported: {}/{}({})", source.bucket, source.name, source.version_id));
        }
        Ok(Self { source, headers: CaseInsensitiveMap(&source.user_defined), ssec, options: s3c::PutObjectOptions::default() })
    }

    /// The options and whether the replica is written as a multipart upload.
    pub(super) async fn build(mut self, config: HostPorts<'static>, storage_class: &str) -> Result<(s3c::PutObjectOptions, bool)> {
        self.copy_user_metadata();
        let multipart = self.add_checksum(config).await;
        self.set_base_options(storage_class);
        self.set_tags()?;
        self.set_content_headers();
        self.set_retention()?;
        self.set_legal_hold()?;
        self.set_encryption(kms::replicate_key_id);
        Ok((self.options, multipart))
    }

    fn copy_user_metadata(&mut self) {
        for (key, value) in &self.source.user_defined {
            let sse_header = VALID_SSE_REPLICATION_HEADERS.get(key.as_str());
            // In case of SSE-C objects copy the allowed internal headers as well
            if (!self.ssec || sse_header.is_none()) && (has_internal_prefix(key) || is_standard_header(key)) {
                continue;
            }
            let name = sse_header.map_or_else(|| key.clone(), |header| header.to_string());
            self.options.user_metadata.insert(name, value.clone());
        }
    }

    async fn add_checksum(&mut self, config: HostPorts<'static>) -> bool {
        let source = self.source;
        let multipart = source.is_multipart();
        if source.checksum.is_empty() {
            return multipart;
        }
        if self.ssec {
            // Add encrypted CRC to metadata for SSE-C objects.
            self.options.user_metadata.insert(REPLICATION_SSEC_CHECKSUM_HEADER.get().to_string(), base64::engine::general_purpose::STANDARD.encode(&source.checksum));
            return multipart;
        }
        let (checksums, from_parts) = get_crc_meta(config, source, 0, None).await;
        // For objects where checksum is full object, it will be the same.
        // Therefore, we use the cheaper PutObject replication.
        let full_object = checksums.get(xhttp::AMZ_CHECKSUM_TYPE).map(std::string::String::as_str) == Some(xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT);
        self.options.user_metadata.extend(checksums);
        from_parts && (multipart || !full_object)
    }

    fn set_base_options(&mut self, storage_class: &str) {
        let source = self.source;
        let standard_class = source.storage_class == storageclass::STANDARD || source.storage_class == storageclass::RRS;
        self.options.storage_class = if storage_class.is_empty() && standard_class { source.storage_class.clone() } else { storage_class.to_string() };
        self.options.content_type = source.content_type.clone();
        self.options.content_encoding = source.content_encoding.clone();
        self.options.expires = source.expires;
        self.options.internal = s3c::AdvancedPutOptions {
            source_version_id: source.version_id.clone(),
            replication_status: s3c::REPLICATION_STATUS_REPLICA,
            source_m_time: source.mod_time,
            source_e_tag: source.e_tag.clone(),
            replication_request: true, // always set this to distinguish between a mirroring client replication and serverside
            ..Default::default()
        };
    }

    fn set_tags(&mut self) -> Result<()> {
        if !self.source.user_tags.is_empty()
            && let Ok(tag) = tags::parse_object_tags(&self.source.user_tags) {
                self.options.user_tags = tag.to_map();
            }
        self.options.internal.tagging_timestamp = replication_tagging_timestamp(self.source)?;
        Ok(())
    }

    fn set_content_headers(&mut self) {
        let fields = [
            (xhttp::CONTENT_LANGUAGE, &mut self.options.content_language),
            (xhttp::CONTENT_DISPOSITION, &mut self.options.content_disposition),
            (xhttp::CACHE_CONTROL, &mut self.options.cache_control),
        ];
        for (header, field) in fields {
            if let (value, true) = self.headers.lookup(header) {
                *field = value;
            }
        }
    }

    fn set_retention(&mut self) -> Result<()> {
        let (mode, has_mode) = self.headers.lookup(xhttp::AMZ_OBJECT_LOCK_MODE);
        let (retain_date, has_retain_date) = self.headers.lookup(xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE);
        if has_mode {
            self.options.mode = s3c::RetentionMode(mode);
        }
        // A removed retention is stored as an empty or absent mode and date; it is
        // sent as a value-less update that still carries its ordering timestamp.
        if has_retain_date && !retain_date.is_empty() {
            self.options.retain_until_date = amztime::iso8601_parse(&retain_date)?;
        }
        let recorded = self.recorded_timestamp(OBJECT_LOCK_RETENTION_TIMESTAMP)?;
        if has_mode || has_retain_date || recorded.is_some() {
            // Send the ordering timestamp whenever the version carries one, even for a
            // removal whose value keys are absent (the shape a retransmit PUT leaves),
            // so the next hop can order the removal instead of keeping obsolete
            // retention.
            self.options.internal.retention_timestamp = recorded.unwrap_or(self.source.mod_time);
        }
        Ok(())
    }

    fn set_legal_hold(&mut self) -> Result<()> {
        let (hold, found) = self.headers.lookup(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD);
        if found {
            self.options.legal_hold = s3c::LegalHoldStatus(hold);
            // set legalhold timestamp in opts
            self.options.internal.legalhold_timestamp = self.recorded_timestamp(OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP)?.unwrap_or(self.source.mod_time);
        }
        Ok(())
    }

    fn set_encryption(&mut self, replicate_key_id: fn() -> bool) {
        if crypto::S3.is_encrypted(&self.source.user_defined) {
            self.options.server_side_encryption = Some(encrypt::new_sse());
        }
        if crypto::S3KMS.is_encrypted(&self.source.user_defined) {
            // If KMS key ID replication is enabled (as by default)
            // we include the object's KMS key ID. In any case, we
            // always set the SSE-KMS header. If no KMS key ID is
            // specified, s3.lite is supposed to use whatever default
            // config applies on the site or bucket.
            let key_id = if replicate_key_id() { self.source.kms_key_id() } else { String::new() };
            self.options.server_side_encryption = Some(encrypt::new_ssekms(&key_id, None));
        }
    }

    /// The ordering timestamp the source records under the reserved metadata `name`, if it records one.
    fn recorded_timestamp(&self, name: &str) -> Result<Option<Timestamp>> {
        let recorded = self.source.user_defined.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}{name}"));
        recorded.map(|text| parse_rfc3339_nano(text)).transpose()
    }
}

#[cfg(test)]
#[path = "replica_put_options_tests.rs"]
mod replica_put_options_tests;
