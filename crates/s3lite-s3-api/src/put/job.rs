use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::etag as etagpkg;
use s3lite_services::internal::http as xhttp;
use s3lite_services::cmd::{
    HostPorts, LC_EVENT_SRC_S3_PUT_OBJECT, ObjRef, ObjSweeper, ReqHead,
    enqueue_transition_immediate, extract_metadata_from_req, get_must_replicate_options,
    is_compressible, is_max_object_size, is_raw_ssec_replica, is_replica_trusted,
    must_get_uuid_bytes, new_obj_sweeper, new_s2_compress_reader, put_opts_from_req,
};
use http::HeaderMap;
use crate::chain::{Chain, CloseGuard, IndexFn, index_fn};
use crate::convert::etag;
use crate::errors::from_code;
use crate::put_enc;
use crate::put_pre::{Mode, Verdict, install};
use crate::put_reply::{announce, put_headers, replicate, stamp_request_id};
use crate::reply::Sink;
use crate::write::Write;
use futures::{StreamExt, TryStreamExt};
use s3lite_ports::cmd::object_api_interface::{GetObjectInfoFn, ObjectOptions};
use s3lite_ports::ports::object::ObjectRef;
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::{crypto, event, hash};
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::tags;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{
    ERR_ENTITY_TOO_LARGE, ERR_INVALID_CHECKSUM, ERR_INVALID_COPY_SOURCE, ERR_INVALID_DIGEST,
    ERR_INVALID_STORAGE_CLASS, ERR_MISSING_CONTENT_LENGTH, ERR_NOT_IMPLEMENTED,
};
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
use s3s::dto::{PutObjectInput, PutObjectOutput, StreamingBlob};
use s3s::{S3Request, S3Response, S3Result, TrailingHeaders};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use crate::put::constants::MIN_COMPRESSIBLE_SIZE;
use crate::put::put_functions::{checked_size, compress, hashed, metadata_of, payload_sha256, precheck, put_opts, trailer_slot};
use crate::put::origin::Origin;
use crate::put::pipeline::Pipeline;
use crate::put::input::Input;
use crate::put::compression::Compression;
use crate::put::hash_mode::HashMode;
use crate::put::trailers::Trailers;

pub(super) struct Job {
    pub(super) origin: Origin,
    pub(super) w: Write,
    pub(super) metadata: HashMap<String, String>,
    pub(super) opts: ObjectOptions,
    pub(super) raw_ssec: bool,
    pub(super) size: i64,
    pub(super) md5: String,
    pub(super) trailers: Trailers,
}

impl Job {
pub(super) async fn prepare(request: &S3Request<PutObjectInput>, origin: Origin) -> S3Result<Job> {
        let (bucket, key) = (&request.input.bucket, &request.input.key);
        let mut w = Write::open(request, bucket, key)?;
        if request.input.write_offset_bytes.is_some() {
            return Err(from_code(ERR_NOT_IMPLEMENTED)); // append writes are an S3 Express feature
        }
        let md5 = precheck(&w.head)?;
        let size = checked_size(request.input.content_length)?;
        let mut metadata = metadata_of(&mut w)?;
        w.allowed(policy::PUT_OBJECT_ACTION, metadata.get(xhttp::AMZ_OBJECT_TAGGING).map(String::as_str)).await?;
        w.admit(size).await?;
        w.replica_metadata(&mut metadata)?;
        let raw_ssec = is_raw_ssec_replica(&w.head.headers, w.trust.replica);
        if !raw_ssec {
            w.apply_default_encryption().await;
        }
        let trailers = trailer_slot();
        let options = put_opts(&w, &mut metadata).await?;
        Ok(Job { origin, w, metadata, opts: options, raw_ssec, size, md5, trailers })
    }

/// The body through the optional compressor and the hash reader that verifies size, MD5, SHA-256 and checksums.
    pub(super) fn pipeline(&mut self, body: Box<dyn hash::AnyReader>) -> S3Result<Pipeline> {
        let input = Input { reader: body, size: self.size, actual: self.size, md5: self.md5.clone(), sha256: payload_sha256(self.w.state.host_ports(), &self.w.head) };
        let (input, comp) = if self.compress() { compress(&self.w, input, &mut self.metadata, &self.trailers)? } else { (input, Compression::none()) };
        self.opts.index_cb = comp.index;
        self.opts.want_checksum = comp.checksum;
        let mode = HashMode { ignore_checksum_value: false, kms: crypto::S3KMS.is_requested(&self.w.head.headers) };
        let hash = hashed(&self.w, input, mode, &self.trailers)?;
        if hash.size() >= 0 {
            self.opts.want_checksum = hash.checksum();
        }
        let size = hash.size();
        Ok(Pipeline { preader: new_put_obj_reader(hash.clone()), hash, size, actual: self.size, _guard: comp.guard })
    }

pub(super) fn compress(&self) -> bool {
        !self.raw_ssec && is_compressible(self.w.state.host_ports(), &self.w.head.headers, &self.w.key) && self.size > MIN_COMPRESSIBLE_SIZE
    }

/// If-Match / If-None-Match and the replica "already stored" check, evaluated by the object layer under its lock.
    pub(super) fn preconditions(&mut self) -> Verdict {
        install(&self.w, &mut self.opts, Mode::PutObject)
    }

/// Object lock headers against the bucket configuration and the stored version; replicated lock state is ordered.
    pub(super) async fn object_lock(&mut self, info: &GetObjectInfoFn) -> S3Result<()> {
        let replica = is_replica_trusted(&self.w.cx.ctx);
        let lock = crate::put_lock::check(&self.w, info, replica).await?;
        let version = self.opts.version_id.clone();
        let stored = crate::put_lock::stored(&self.w, info, replica && !version.is_empty(), &version).await?;
        let (src_ret, src_hold) = (self.opts.replication_source_retention_timestamp.clone(), self.opts.replication_source_legalhold_timestamp.clone());
        crate::put_lock::apply(&mut self.metadata, stored, replica, lock, (src_ret, src_hold));
        // the object layer re-runs the ordering against the version it reads under the write lock
        self.opts.replica_lock_reconcile = replica && !version.is_empty();
        Ok(())
    }

/// Stamps the pending replication state into the metadata when the replication rules select the object.
    pub(super) async fn replication_state(&mut self) {
        let mopts = get_must_replicate_options(&self.metadata, "", replication::StatusType(String::new()), replication::OBJECT_REPLICATION_TYPE, &self.opts);
        crate::put_lock::stamp_replication(&self.w, &mut self.metadata, mopts).await;
    }

/// The sweeper that removes the tiered copy of the version this write replaces.
    pub(super) async fn sweeper(&self, info: &GetObjectInfoFn) -> ObjSweeper {
        let mut os = new_obj_sweeper(&self.w.bucket, &self.w.key);
        os.with_versioning(self.opts.versioned, self.opts.version_suspended);
        if !self.w.state.tiers.tier_config_mgr.empty()
            && let Ok(goi) = info(self.w.cx.ctx.clone(), self.w.bucket.clone(), self.w.key.clone(), os.get_opts()).await
        {
            os.set_transition_state(goi.transitioned_object.clone());
        }
        os
    }

pub(super) async fn store(&mut self, pipe: Pipeline, verdict: &Verdict) -> S3Result<ObjectInfo> {
        for (k, value) in self.metadata.iter() {
            self.opts.user_defined.insert(k.clone(), value.clone());
        }
        crypto::remove_sensitive_entries(&mut self.metadata);
        crypto::remove_sensitive_entries(&mut self.opts.user_defined);
        let target = ObjectRef::new(&self.w.bucket, &self.w.key);
        let result = self.w.cx.objects.put_object(&self.w.cx.ctx, target, pipe.preader, self.opts.clone()).await;
        if let Some(refused) = verdict.lock().unwrap().take() {
            return Err(refused);
        }
        result.map_err(|error| self.w.fail(&error))
    }

pub(super) async fn finish(self, oi: ObjectInfo, key: crypto::ObjectKey, sweeper: ObjSweeper) -> S3Result<S3Response<PutObjectOutput>> {
        let mut sink = Sink::default();
        stamp_request_id(&mut sink, &self.w);
        let mut shown = oi.clone();
        put_enc::echo(&self.w, &mut shown, &key, &mut sink.headers);
        let mopts = get_must_replicate_options(&self.metadata, "", replication::StatusType(String::new()), replication::OBJECT_REPLICATION_TYPE, &self.opts);
        replicate(&self.w, &shown, mopts).await;
        put_headers(&mut sink, &shown, &self.w).await;
        announce(&self.w, self.origin.event, self.origin.api, &shown, &mut sink).await;
        let trailer = self.trailers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        { let headers = &mut sink.headers; hash::transfer_checksum_header(headers, &self.w.head.headers, Some(&trailer)); }
        self.after_write(&oi, sweeper);
        let mut response = S3Response::new(PutObjectOutput { e_tag: etag(&shown.e_tag), ..Default::default() });
        sink.apply(&mut response);
        Ok(response)
    }

/// Replica statistics and the tiering follow-ups: transition the new version when eligible, drop the replaced copy.
    fn after_write(&self, oi: &ObjectInfo, sweeper: ObjSweeper) {
        if self.w.trust.replica {
            s3lite_services::cmd::current_replication_stats(&self.w.state.repl).update_replica_stat(&self.w.bucket, self.size);
        }
        if !self.w.state.tiers.tier_config_mgr.empty() {
            let (state, oi) = (self.w.state, oi.clone());
            tokio::spawn(async move {
                enqueue_transition_immediate(&state.ilm, oi, LC_EVENT_SRC_S3_PUT_OBJECT).await;
                sweeper.sweep(&state.ilm);
            });
        }
    }
}
