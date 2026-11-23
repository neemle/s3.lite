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
use crate::multipart::create_complete::{fill_checksums, multipart_etag, parts_of, refuse_lock_headers, sweeper, versioning};
use crate::multipart::finished::Finished;

pub(super) struct Complete {
    pub(super) w: Write,
    pub(super) upload_id: String,
    pub(super) parts: Vec<CompletePart>,
    pub(super) opts: ObjectOptions,
    pub(super) verdict: Verdict,
    pub(super) sweeper: ObjSweeper,
}

impl Complete {
pub(super) async fn prepare(request: &S3Request<CompleteMultipartUploadInput>) -> S3Result<Complete> {
        let i = &request.input;
        let mut w = Write::open(request, &i.bucket, &i.key)?;
        w.evaluate_trust().await?;
        w.apply_trust();
        let parts = parts_of(i)?;
        refuse_lock_headers(&w)?;
        let info = object_info_fn(&w);
        let none = s3lite_types::reloc::api_errors::ERR_NONE;
        let check = s3lite_services::cmd::PutLockCheck {
            buckets: &w.state.buckets,
            ctx: &w.cx.ctx,
            request_head: &w.head,
            bucket: &w.bucket,
            object: &w.key,
            get_object_info_fn: &info,
            retention_perm_err: none,
            legal_hold_perm_err: none,
            replica_trusted: w.trust.trusted,
        };
        check.run().await.map_err(from_code)?;
        let (versioned, suspended) = versioning(&w).await;
        let sweeper = sweeper(&w, &info, (versioned, suspended)).await;
        let mut options = complete_multipart_opts(&w.cx.ctx, &w.head, &w.bucket, &w.key).map_err(|error| w.fail(&error))?;
        (options.versioned, options.version_suspended) = (versioned, suspended);
        // a replicated completion carries the internal marker: the object layer re-orders its object lock under the write lock
        options.replica_lock_reconcile = w.trust.trusted;
        options.user_defined.insert("etag".to_string(), multipart_etag(&parts));
        let verdict = install(&w, &mut options, Mode::Decrypt);
        Ok(Complete { w, upload_id: i.upload_id.clone(), parts, opts: options, verdict, sweeper })
    }

/// The completion itself and everything that follows it: reply headers, replication, events, tier sweep.
    pub(super) async fn execute(mut self) -> Finished {
        let upload = UploadRef::new(&self.w.bucket, &self.w.key, &self.upload_id);
        let done = self.w.cx.objects.complete_multipart_upload(&self.w.cx.ctx, upload, self.parts.clone(), self.opts.clone()).await;
        if let Some(refused) = self.verdict.lock().unwrap().take() {
            return Err(refused);
        }
        let object_info = done.map_err(|error| self.w.fail(&error))?;
        self.opts.encrypt_fn = object_info.metadata_encrypt_fn(self.w.state.host_ports(), &self.w.head.headers).await.map_err(|error| self.w.fail(&error))?;
        let mut sink = Sink::default();
        stamp_request_id(&mut sink, &self.w);
        put_headers(&mut sink, &object_info, &self.w).await;
        replicate(&self.w, &object_info, object_info.get_must_replicate_options(replication::OBJECT_REPLICATION_TYPE, &self.opts)).await;
        self.count_replica(&object_info);
        let out = self.output(&object_info).await;
        announce(&self.w, event::OBJECT_CREATED_COMPLETE_MULTIPART_UPLOAD, "CompleteMultipartUpload", &object_info, &mut sink).await;
        self.tier_follow_up(object_info);
        Ok((out, sink))
    }

fn count_replica(&self, oi: &ObjectInfo) {
        if is_trusted_replication(&self.w.cx.ctx) {
            let actual = oi.get_actual_size().unwrap_or(0);
            s3lite_services::cmd::current_replication_stats(&self.w.state.repl).update_replica_stat(&self.w.bucket, actual);
        }
    }

async fn output(&self, oi: &ObjectInfo) -> CompleteMultipartUploadOutput {
        let domains = self.w.host.node.domain_names();
        let secure = self.w.host.node.is_tls();
        let location = get_object_location(&self.w.head, secure, &domains, &self.w.bucket, &self.w.key);
        let mut out = CompleteMultipartUploadOutput {
            bucket: Some(self.w.bucket.clone()),
            key: Some(self.w.key.clone()),
            location: Some(location),
            e_tag: etag(&oi.e_tag),
            ..Default::default()
        };
        let (checksums, _) = oi.decrypt_checksums(self.w.state.host_ports(), 0, &self.w.head.headers).await;
        fill_checksums(&mut out, &checksums.unwrap_or_default());
        out
    }

fn tier_follow_up(&mut self, oi: ObjectInfo) {
        let state = self.w.state;
        if state.tiers.tier_config_mgr.empty() {
            return;
        }
        let sweeper = std::mem::replace(&mut self.sweeper, new_obj_sweeper("", ""));
        tokio::spawn(async move {
            enqueue_transition_immediate(&state.ilm, oi, LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD).await;
            sweeper.sweep(&state.ilm);
        });
    }
}
