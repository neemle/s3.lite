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
use crate::cmd::replication_types::constants::UPLOAD_ATTEMPTS;
use crate::cmd::replication_types::upload_target::UploadTarget;
use crate::cmd::replication_types::put_replication::{get_crc_meta, retry_pause};
use crate::cmd::replication_types::part_reader::PartReader;

/// Replication of one object version as a multipart upload to the target, part by part as the version is stored.
pub struct MultipartReplication<'a> {
    target: UploadTarget<'a>,
    source: &'a ObjectInfo,
    options: s3c::PutObjectOptions,
    upload_id: String,
}

impl<'a> MultipartReplication<'a> {
    pub fn new(target: UploadTarget<'a>, source: &'a ObjectInfo, mut options: s3c::PutObjectOptions) -> Self {
        // new multipart must not set mtime as it may lead to erroneous cleanups at various intervals.
        options.internal.source_m_time = Timestamp::default(); // this value is saved properly in CompleteMultipartUpload()
        Self { target, source, options, upload_id: String::new() }
    }

    /// Uploads the parts read from `reader`; an upload that fails is aborted at the target.
    pub async fn replicate(mut self, reader: &mut (dyn tokio::io::AsyncRead + Send + Unpin)) -> Result<()> {
        if !self.begin().await? {
            return Ok(());
        }
        let uploaded = self.upload(reader).await;
        if uploaded.is_err() {
            // block and abort remote upload upon failure.
            self.abort().await;
        }
        uploaded
    }

    /// Starts the upload; false when the target already holds the version (precondition failed), so there is nothing to upload.
    async fn begin(&mut self) -> Result<bool> {
        let mut started = Ok(false);
        for _ in 0..UPLOAD_ATTEMPTS {
            let attempt_ctx = self.target.ctx.with_timeout(Duration::from_secs(60));
            let response = self.target.core.new_multipart_upload(&attempt_ctx, self.target.bucket, self.target.object, self.options.clone()).await;
            attempt_ctx.cancel();
            match response {
                Ok(upload_id) => {
                    self.upload_id = upload_id;
                    return Ok(true);
                }
                Err(error) if s3c::to_error_response(&error).code == "PreconditionFailed" => return Ok(false),
                Err(error) => started = Err(error),
            }
            retry_pause().await;
        }
        started
    }

    async fn upload(&self, reader: &mut (dyn tokio::io::AsyncRead + Send + Unpin)) -> Result<()> {
        let mut uploaded_parts: Vec<s3c::CompletePart> = Vec::with_capacity(self.source.parts.len());
        for part in &self.source.parts {
            uploaded_parts.push(self.upload_part(&mut *reader, part).await?);
        }
        self.complete(uploaded_parts).await
    }

    async fn upload_part(&self, reader: &mut (dyn tokio::io::AsyncRead + Send + Unpin), part: &ObjectPartInfo) -> Result<s3c::CompletePart> {
        let ssec = crypto::SSEC.is_encrypted(&self.source.user_defined);
        let size = if ssec { part.size } else { part.actual_size };
        // PartReader has no hash reader to merge. No reference digests are supplied.
        let mut hashed = hash::new_reader(self.target.ctx, Box::new(PartReader::new(reader, size)), hash::Options { size, actual_size: part.actual_size, ..Default::default() })
            .expect("part reader construction has no digests to validate");
        let options = s3c::PutObjectPartOptions {
            sse: self.options.server_side_encryption.clone(),
            custom_header: self.part_header(ssec, part).await,
            ..Default::default()
        };
        let upload = s3lite_s3client::UploadRef::new(self.target.bucket, self.target.object, &self.upload_id);
        let uploaded = self.target.core.put_object_part(self.target.ctx, s3lite_s3client::PartUpload::new(upload, part.number as i32, &mut s3lite_rt::io::BlockingRead(&mut hashed), size), options).await?;
        if uploaded.size != size {
            return Err(anyhow!("ssec({}): Part size mismatch: got {}, want {}", ssec, uploaded.size, size));
        }
        Ok(s3c::CompletePart {
            part_number: uploaded.part_number,
            e_tag: uploaded.e_tag.clone(),
            checksum_crc32: uploaded.checksum_crc32.clone(),
            checksum_crc32_c: uploaded.checksum_crc32_c.clone(),
            checksum_sha1: uploaded.checksum_sha1.clone(),
            checksum_sha256: uploaded.checksum_sha256.clone(),
            checksum_crc64_nvme: uploaded.checksum_crc64_nvme,
            ..Default::default()
        })
    }

    async fn part_header(&self, ssec: bool, part: &ObjectPartInfo) -> s3c::Header {
        let mut header = s3c::Header::default();
        header.add_entry(xhttp::SRV_SOURCE_REPLICATION_REQUEST.get(), "true");
        if !ssec {
            let (checksums, _) = get_crc_meta(self.target.config, self.source, part.number as i32, None).await;
            for (name, value) in &checksums {
                header.add_entry(name, value);
            }
        }
        header
    }

    async fn complete(&self, parts: Vec<s3c::CompletePart>) -> Result<()> {
        // really big value but its okay on heavily loaded systems. This is just tail end timeout.
        let timeout_ctx = self.target.ctx.with_timeout(Duration::from_secs(10 * 60));
        let options = s3c::PutObjectOptions {
            user_metadata: self.completion_metadata().await,
            internal: s3c::AdvancedPutOptions {
                source_m_time: self.source.mod_time,
                source_e_tag: self.source.e_tag.clone(),
                // always set this to distinguish between a mirroring client replication and serverside
                replication_request: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let upload = s3lite_s3client::UploadRef::new(self.target.bucket, self.target.object, &self.upload_id);
        let completed = self.target.core.complete_multipart_upload(&timeout_ctx, upload, parts, options).await;
        timeout_ctx.cancel();
        completed.map(drop)
    }

    async fn completion_metadata(&self) -> HashMap<String, String> {
        let user_defined = &self.source.user_defined;
        let actual_size = user_defined.get(&format!("{RESERVED_METADATA_PREFIX}actual-size")).cloned().unwrap_or_default();
        let mut metadata = HashMap::from([(xhttp::SRV_REPLICATION_ACTUAL_OBJECT_SIZE.get().to_string(), actual_size)]);
        if crypto::SSEC.is_encrypted(user_defined)
            && let Some(checksum) = user_defined.get(REPLICATION_SSEC_CHECKSUM_HEADER.get()).filter(|checksum| !checksum.is_empty()) {
                metadata.insert(REPLICATION_SSEC_CHECKSUM_HEADER.get().to_string(), checksum.clone());
            }
        if !self.source.checksum.is_empty() {
            let (checksums, _) = get_crc_meta(self.target.config, self.source, 0, None).await;
            metadata.extend(checksums.into_iter().map(|(name, value)| (name, value.split('-').next().unwrap_or("").to_string())));
        }
        metadata
    }

    async fn abort(&self) {
        for _ in 0..UPLOAD_ATTEMPTS {
            let attempt_ctx = self.target.ctx.with_timeout(Duration::from_secs(60));
            let aborted = self.target.core.abort_multipart_upload(&attempt_ctx, self.target.bucket, self.target.object, &self.upload_id).await;
            attempt_ctx.cancel();
            if aborted.is_ok() {
                return;
            }
            retry_pause().await;
        }
    }
}

#[cfg(test)]
#[path = "multipart_replication_tests.rs"]
mod multipart_replication_tests;
