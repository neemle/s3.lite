use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::etag as etagpkg;
use s3lite_services::internal::http as xhttp;
use crate::convert::{etag, non_empty};
use crate::errors::from_code;
use crate::put::object_info_fn;
use crate::put_enc;
use crate::put_pre::{Mode, Verdict, install};
use crate::put_reply::{announce, put_headers, replicate, stamp_request_id};
use crate::reply::Sink;
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::UploadRef;
use s3lite_services::cmd::{
    LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD, ObjRef, ObjSweeper, ObjectInfoMetaCrypt,
    ObjectInfoMustReplicate, complete_multipart_opts, enqueue_transition_immediate,
    get_must_replicate_options, get_object_location, is_compressible, is_raw_ssec_replica,
    is_trusted_replication, new_obj_sweeper, put_opts_from_req, set_encryption_metadata,
};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::{crypto, event, hash};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{CompletePart, ObjectInfo};
use s3lite_types::reloc::api_errors::{
    ERR_INVALID_CHECKSUM, ERR_INVALID_PART_ORDER, ERR_INVALID_REQUEST, ERR_INVALID_STORAGE_CLASS,
    ERR_MISSING_PART,
};
use s3lite_types::reloc::replication::TAGGING_TIMESTAMP;
use s3lite_types::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use s3s::dto::{
    AbortMultipartUploadInput, AbortMultipartUploadOutput, ChecksumAlgorithm, ChecksumType,
    CompleteMultipartUploadInput, CompleteMultipartUploadOutput, CompletedPart,
    CreateMultipartUploadInput, CreateMultipartUploadOutput,
};
use s3s::{S3Request, S3Response, S3Result};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

/// The state of an upload being created: the request, its metadata and the encryption metadata of the upload.
pub(super) struct Init {
    pub(super) w: Write,
    pub(super) raw_ssec: bool,
    pub(super) metadata: HashMap<String, String>,
    pub(super) sse: HashMap<String, String>,
    pub(super) opts: ObjectOptions,
}

impl Init {
pub(super) async fn prepare(request: &S3Request<CreateMultipartUploadInput>) -> S3Result<Init> {
        let i = &request.input;
        let mut w = Write::open(request, &i.bucket, &i.key)?;
        let (tags, present) = s3lite_services::cmd::get_request_header_or_query_value(&w.head, xhttp::AMZ_OBJECT_TAGGING);
        w.allowed(policy::PUT_OBJECT_ACTION, present.then_some(tags.as_str())).await?;
        w.evaluate_trust().await?;
        w.apply_trust();
        let raw_ssec = is_raw_ssec_replica(&w.head.headers, w.trust.replica);
        if !raw_ssec {
            w.apply_default_encryption().await;
        }
        let class = w.head.value(xhttp::AMZ_STORAGE_CLASS);
        if !class.is_empty() && !storageclass::is_valid(&class) {
            return Err(from_code(ERR_INVALID_STORAGE_CLASS));
        }
        Ok(Init { w, raw_ssec, metadata: HashMap::new(), sse: HashMap::new(), opts: ObjectOptions::default() })
    }

/// The encryption metadata of the upload (sealed key, algorithm); the parts and the completion read it back.
    pub(super) async fn encryption(&mut self) -> S3Result<()> {
        if !crypto::requested(&self.w.head.headers) {
            return Ok(());
        }
        put_enc::check_combination(&self.w)?;
        if !self.raw_ssec {
            set_encryption_metadata(self.w.state.host_ports(), &self.w.head, &self.w.bucket, &self.w.key, &mut self.sse).await.map_err(|error| self.w.fail(&error))?;
        }
        // completion has to know the object was written as a multipart upload
        self.sse.insert(format!("{RESERVED_METADATA_PREFIX}Encrypted-Multipart"), String::new());
        Ok(())
    }

/// The metadata to store, validated tags, the replica markers, the object lock and the replication state.
    pub(super) async fn metadata_and_lock(&mut self) -> S3Result<()> {
        self.metadata = crate::put::metadata_of(&mut self.w)?;
        self.w.replica_metadata(&mut self.metadata)?;
        let info = object_info_fn(&self.w);
        let lock = crate::put_lock::check(&self.w, &info, self.w.trust.replica).await?;
        let (stored, source) = self.replica_lock_inputs(&info).await?;
        crate::put_lock::apply(&mut self.metadata, stored, self.w.trust.replica, lock, source);
        let mopts = get_must_replicate_options(&self.metadata, "", Default::default(), replication::OBJECT_REPLICATION_TYPE, &ObjectOptions::default());
        crate::put_lock::stamp_replication(&self.w, &mut self.metadata, mopts).await;
        Ok(())
    }

/// For a trusted replica: the lock state stored on the addressed version and the source timestamps that order the update.
    async fn replica_lock_inputs(
        &self,
        info: &s3lite_ports::cmd::object_api_interface::GetObjectInfoFn,
    ) -> S3Result<(s3lite_services::cmd::ObjectLockState, (s3lite_time::Timestamp, s3lite_time::Timestamp))> {
        if !self.w.trust.replica {
            return Ok(Default::default());
        }
        let headers = &self.w.head.headers;
        let stamp = |name: &str| s3lite_time::Timestamp::parse_rfc3339(xhttp::hdr::get(headers, name).trim()).unwrap_or_default();
        let source = (stamp(xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP), stamp(xhttp::SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP));
        let version = self.w.head.form().get_value(xhttp::VERSION_ID).trim().to_string();
        let stored = crate::put_lock::stored(&self.w, info, !version.is_empty(), &version).await?;
        Ok((stored, source))
    }

/// The object options (metadata incl. the sealed encryption metadata, compression flag, preconditions, checksum type).
    pub(super) async fn options(&mut self) -> S3Result<Verdict> {
        self.metadata.extend(self.sse.drain());
        crypto::remove_sensitive_entries(&mut self.metadata);
        if !self.raw_ssec && is_compressible(self.w.state.host_ports(), &self.w.head.headers, &self.w.key) {
            let algorithm = s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2.to_string();
            self.metadata.insert(format!("{RESERVED_METADATA_PREFIX}compression"), algorithm);
        }
        let target = ObjRef { bucket: &self.w.bucket, object: &self.w.key };
        let built = put_opts_from_req(&self.w.state.buckets, &self.w.cx.ctx, &self.w.head, target, Some(self.metadata.clone())).await;
        self.opts = built.map_err(|error| self.w.fail(&error))?;
        self.opts.user_defined.extend(self.metadata.clone());
        self.tag_timestamp();
        let verdict = install(&self.w, &mut self.opts, Mode::Decrypt);
        self.want_checksum()?;
        Ok(verdict)
    }

/// Completion orders the persisted tag state of the upload under the object lock.
    fn tag_timestamp(&mut self) {
        if self.opts.replication_request && !self.opts.replication_source_tagging_timestamp.is_zero() {
            let key = format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}");
            let value = self.opts.replication_source_tagging_timestamp.to_rfc3339_nano();
            self.metadata.insert(key.clone(), value.clone());
            self.opts.user_defined.insert(key, value);
        }
    }

/// The checksum algorithm the client announced for the whole upload (`x-amz-checksum-algorithm`, `-type`).
    fn want_checksum(&mut self) -> S3Result<()> {
        let headers = &self.w.head.headers;
        if hash::get_content_checksum(headers).is_err() {
            return Err(from_code(ERR_INVALID_CHECKSUM));
        }
        let kind = hash::new_checksum_header(headers);
        if kind.is(hash::CHECKSUM_INVALID) {
            return Err(from_code(ERR_INVALID_CHECKSUM));
        }
        if kind.is_set() && !kind.is(hash::CHECKSUM_TRAILING) {
            self.opts.want_checksum = Some(hash::Checksum { type_: kind, ..Default::default() });
        }
        if let Some(wc) = self.opts.want_checksum.as_mut() {
            wc.type_ |= hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
        }
        Ok(())
    }
}
