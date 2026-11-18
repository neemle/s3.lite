//! CopyObject: the source is read under a read lock and the destination written under a write lock (both taken together);
//! the pipeline (compression, SSE of the source and of the destination, key rotation, server-side checksum) is built in
//! `copy_pipe`, the stored metadata (directives, tags, object lock, replication) in `copy_state`, the reply in `copy_reply`.
use crate::copy_meta::{requested_class, tag_replace, validate_request};
use crate::copy_pipe::Built;
use crate::copy_src::{self, verdict, Opened, ReadPlan, Source};
use crate::errors::from_code;
use crate::write::Write;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, ObjectOptions};
use s3lite_ports::ports::object::CopySpec;
use s3lite_services::cmd::{
    authorize_request_with, can_potentially_allow_action_with, check_copy_obj_args, check_get_obj_args, copy_dst_opts, copy_src_opts, is_max_object_size,
    AuthCtx, ObjRef,
};
use s3lite_services::internal::http as xhttp;
use s3lite_services::pkg::policy;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_ENTITY_TOO_LARGE, ERR_NOT_IMPLEMENTED};
use s3lite_types::reloc::erasure::ObjectLockRequest;
use s3s::dto::{CopyObjectInput, CopyObjectOutput};
use s3s::{S3Request, S3Response, S3Result};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

pub(crate) async fn copy_object(request: S3Request<CopyObjectInput>) -> S3Result<S3Response<CopyObjectOutput>> {
    let mut job = Job::prepare(&request).await?;
    let lock = job.lock().await?;
    let opened = job.open(&lock).await?;
    job.admit().await?;
    let built = job.build(&lock, &opened).await?;
    job.state(&lock).await?;
    let sweeper = job.sweeper(&lock).await;
    let object_info = job.store(&lock, &opened, built).await?;
    job.finish(object_info, sweeper).await
}

/// The namespace locks of the copy (source read, destination write); released once the copy is written, or when the copy is
/// abandoned.
pub(crate) struct Lock {
    pub ctx: Ctx,
    release: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Lock {
    pub(crate) fn release(&self) {
        if let Some(unlock) = self.release.lock().unwrap().take() {
            unlock();
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        self.release();
    }
}

/// The state of one CopyObject, from the request to the stored destination.
pub(crate) struct Job {
    pub w: Write,
    pub src: Source,
    pub src_opts: ObjectOptions,
    pub dst_opts: ObjectOptions,
    /// The source and the destination are the same object.
    pub same: bool,
    /// The storage class the request asks for.
    pub class: String,
    pub class_changed: bool,
    /// The source object (its info is rewritten into the info of the destination).
    pub info: ObjectInfo,
    /// The logical size of the source (before compression and encryption).
    pub actual: i64,
    /// The destination is stored compressed.
    pub compress: bool,
    /// The encryption metadata the new object (or the rotated key) carries.
    pub enc_meta: HashMap<String, String>,
    pub source_compression: HashMap<String, String>,
}

impl Job {
    async fn prepare(request: &S3Request<CopyObjectInput>) -> S3Result<Job> {
        let mut w = Write::open("CopyObject", request, &request.input.bucket, &request.input.key)?;
        authorize_destination(&w).await?;
        let src = Source::parse(&w.cx, &w.head.value(xhttp::AMZ_COPY_SOURCE), true)?;
        src.authorize_potential(&w.cx).await?;
        validate_request(&w)?;
        refuse_federation(&w, &src).await?;
        w.evaluate_trust().await?;
        w.apply_trust();
        w.apply_default_encryption().await;
        let (src_opts, dst_opts) = options(&w, &src).await?;
        let same = src.bucket == w.bucket && src.object == w.key;
        let class = requested_class(&w);
        Ok(Job::new(w, (src, src_opts, dst_opts), (same, class)))
    }

    fn new(writer: Write, options: (Source, ObjectOptions, ObjectOptions), same: (bool, String)) -> Job {
        let (src, src_opts, dst_opts) = options;
        Job {
            w: writer,
            src,
            src_opts,
            dst_opts,
            same: same.0,
            class: same.1,
            class_changed: false,
            info: ObjectInfo::default(),
            actual: 0,
            compress: false,
            enc_meta: HashMap::new(),
            source_compression: HashMap::new(),
        }
    }

    /// The source is locked for reading and a local destination for writing, together and in one order.
    async fn lock(&self) -> S3Result<Lock> {
        let (w, sys) = (&self.w, self.w.cx.objects.sys_dirs());
        check_get_obj_args(&w.cx.ctx, sys, &self.src.bucket, &self.src.object).map_err(|error| w.fail(&error))?;
        let mut wanted = vec![ObjectLockRequest { bucket: self.src.bucket.clone(), object: self.src.object.clone(), ..Default::default() }];
        if check_copy_obj_args(&w.cx.ctx, sys, &w.bucket, &w.key).is_ok() {
            wanted.push(ObjectLockRequest { bucket: w.bucket.clone(), object: w.key.clone(), write: true });
        }
        let (locked, unlock) = w.cx.objects.lock_objects(&w.cx.ctx, &wanted).await.map_err(|error| w.fail(&error))?;
        Ok(Lock { ctx: locked.context(), release: Mutex::new(Some(unlock)) })
    }

    async fn open(&mut self, lock: &Lock) -> S3Result<Opened> {
        let mut options = read_options(&self.src_opts, self.w.trust.replica);
        options.no_lock = true;
        self.dst_opts.no_lock = true;
        let opened = copy_src::open(&self.w, &self.src, &lock.ctx, ReadPlan { opts: options, range: None, range_err: None }).await?;
        self.info = opened.info.clone();
        Ok(opened)
    }

    /// What the source read taught: the copied tags may be written by the caller, the object must be copyable, and whether only the
    /// metadata changes.
    async fn admit(&mut self) -> S3Result<()> {
        if !tag_replace(&self.w.head.headers) {
            verdict(crate::copy_state::authorize_tags(&self.w, &self.info.user_tags.clone()).await)?;
        }
        if is_max_object_size(self.info.size) {
            return Err(from_code(ERR_ENTITY_TOO_LARGE));
        }
        self.info.metadata_only = self.same;
        self.class_changed = !self.class.is_empty() && self.class != self.info.storage_class;
        if self.class_changed {
            self.info.metadata_only = false;
        }
        self.source_compression = crate::copy_pipe::compression_entries(&self.info);
        self.actual = self.info.get_actual_size().map_err(|error| self.w.fail(&error))?;
        if !self.same {
            self.w.enforce_quota(self.actual).await?;
        }
        Ok(())
    }

    /// The source options as the object layer's copy sees them (a copy into a versioned bucket names the source version).
    pub(crate) fn copy_src_opts(&self) -> ObjectOptions {
        let mut options = self.src_opts.clone();
        if self.dst_opts.versioned && options.version_id.is_empty() {
            options.version_id = self.info.version_id.clone();
        }
        options
    }

    pub(crate) fn spec(&self, info: ObjectInfo) -> CopySpec<'_> {
        CopySpec {
            src_bucket: &self.src.bucket,
            src_object: &self.src.object,
            dst_bucket: &self.w.bucket,
            dst_object: &self.w.key,
            src_info: info,
            src_opts: self.copy_src_opts(),
            dst_opts: self.dst_opts.clone(),
        }
    }

    /// Copies the object (or only its metadata); the source reader and the locks are released as soon as the write is done.
    async fn store(&self, lock: &Lock, opened: &Opened, built: Built) -> S3Result<ObjectInfo> {
        let mut info = self.info.clone();
        info.put_obj_reader = Some(std::sync::Arc::new(built.preader));
        let result = self.w.cx.objects.copy_object(&lock.ctx, self.spec(info)).await;
        opened.reader.close();
        lock.release();
        result.map_err(|error| self.w.fail(&error))
    }
}

/// The destination is written by the caller: PutObject on the key, with the request's own tags when the tags are replaced,
/// otherwise (the copied tags are not known yet) when some grant could allow it.
async fn authorize_destination(writer: &Write) -> S3Result<()> {
    let auth = AuthCtx::of(writer.state);
    if tag_replace(&writer.head.headers) {
        return verdict(authorize_request_with(&auth, &writer.cx.ctx, &writer.head, policy::PUT_OBJECT_ACTION).await);
    }
    let target = ObjRef { bucket: &writer.bucket, object: &writer.key };
    if can_potentially_allow_action_with(&auth, &writer.cx.ctx, &writer.head, policy::PUT_OBJECT_ACTION, target).await {
        return Ok(());
    }
    Err(from_code(ERR_ACCESS_DENIED))
}

/// A destination bucket that lives on another deployment (bucket federation) is not served: that feature is dropped.
pub(crate) async fn refuse_federation(writer: &Write, src: &Source) -> S3Result<()> {
    let config = &writer.state.cfg;
    if src.bucket == writer.bucket || config.dns_config.is_none() || !config.bucket_federation.load(Ordering::SeqCst) {
        return Ok(());
    }
    let missing = match writer.cx.objects.get_bucket_info(&writer.cx.ctx, &writer.bucket, BucketOptions::default()).await {
        Err(error) => s3lite_errkit::has(&error, &s3lite_types::cmd::BucketNotFound { bucket: writer.bucket.clone(), ..Default::default() }),
        Ok(_) => false,
    };
    if missing { Err(from_code(ERR_NOT_IMPLEMENTED)) } else { Ok(()) }
}

pub(crate) async fn options(writer: &Write, src: &Source) -> S3Result<(ObjectOptions, ObjectOptions)> {
    let mut src_opts = copy_src_opts(&writer.cx.ctx, &writer.head, &src.bucket, &src.object).map_err(|error| writer.fail(&error))?;
    src_opts.version_id = src.version.clone();
    let target = ObjRef { bucket: &writer.bucket, object: &writer.key };
    let dst_opts = copy_dst_opts(&writer.state.buckets, &writer.cx.ctx, &writer.head, target, None).await.map_err(|error| writer.fail(&error))?;
    Ok((src_opts, dst_opts))
}

/// The source is read with the version, its SSE-C key (not the destination's) and, for a trusted replica, the raw bytes.
fn read_options(src_opts: &ObjectOptions, replica: bool) -> ObjectOptions {
    let mut options = ObjectOptions {
        version_id: src_opts.version_id.clone(),
        versioned: src_opts.versioned,
        version_suspended: src_opts.version_suspended,
        replication_request: replica,
        ..Default::default()
    };
    let read_sse = s3lite_services::s3_client::pkg::encrypt::sse(src_opts.server_side_encryption.clone());
    if read_sse != src_opts.server_side_encryption {
        options.server_side_encryption = read_sse;
    }
    options
}
