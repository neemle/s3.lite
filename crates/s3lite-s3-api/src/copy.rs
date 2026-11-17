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
    authorizeRequestWith, canPotentiallyAllowActionWith, checkCopyObjArgs, checkGetObjArgs, copyDstOpts, copySrcOpts, isMaxObjectSize,
    AuthCtx, ObjRef,
};
use s3lite_services::internal::http as xhttp;
use s3lite_services::pkg::policy;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{ErrAccessDenied, ErrEntityTooLarge, ErrNotImplemented};
use s3lite_types::reloc::erasure::objectLockRequest;
use s3s::dto::{CopyObjectInput, CopyObjectOutput};
use s3s::{S3Request, S3Response, S3Result};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

pub(crate) async fn copy_object(req: S3Request<CopyObjectInput>) -> S3Result<S3Response<CopyObjectOutput>> {
    let mut job = Job::prepare(&req).await?;
    let lock = job.lock().await?;
    let opened = job.open(&lock).await?;
    job.admit().await?;
    let built = job.build(&lock, &opened).await?;
    job.state(&lock).await?;
    let sweeper = job.sweeper(&lock).await;
    let oi = job.store(&lock, &opened, built).await?;
    job.finish(oi, sweeper).await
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
    async fn prepare(req: &S3Request<CopyObjectInput>) -> S3Result<Job> {
        let mut w = Write::open("CopyObject", req, &req.input.bucket, &req.input.key)?;
        authorize_destination(&w).await?;
        let src = Source::parse(&w.cx, &w.shim.Header.Get(xhttp::AmzCopySource), true)?;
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

    fn new(w: Write, opts: (Source, ObjectOptions, ObjectOptions), same: (bool, String)) -> Job {
        let (src, src_opts, dst_opts) = opts;
        Job {
            w,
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
        checkGetObjArgs(&w.cx.ctx, sys, &self.src.bucket, &self.src.object).map_err(|e| w.fail(&e))?;
        let mut wanted = vec![objectLockRequest { bucket: self.src.bucket.clone(), object: self.src.object.clone(), ..Default::default() }];
        if checkCopyObjArgs(&w.cx.ctx, sys, &w.bucket, &w.key).is_ok() {
            wanted.push(objectLockRequest { bucket: w.bucket.clone(), object: w.key.clone(), write: true });
        }
        let (locked, unlock) = w.cx.objects.lockObjects(&w.cx.ctx, &wanted).await.map_err(|e| w.fail(&e))?;
        Ok(Lock { ctx: locked.Context(), release: Mutex::new(Some(unlock)) })
    }

    async fn open(&mut self, lock: &Lock) -> S3Result<Opened> {
        let mut opts = read_options(&self.src_opts, self.w.trust.replica);
        opts.NoLock = true;
        self.dst_opts.NoLock = true;
        let opened = copy_src::open(&self.w, &self.src, &lock.ctx, ReadPlan { opts, range: None, range_err: None }).await?;
        self.info = opened.info.clone();
        Ok(opened)
    }

    /// What the source read taught: the copied tags may be written by the caller, the object must be copyable, and whether only the
    /// metadata changes.
    async fn admit(&mut self) -> S3Result<()> {
        if !tag_replace(&self.w.shim.Header) {
            verdict(crate::copy_state::authorize_tags(&self.w, &self.info.UserTags.clone()).await)?;
        }
        if isMaxObjectSize(self.info.Size) {
            return Err(from_code(ErrEntityTooLarge));
        }
        self.info.metadataOnly = self.same;
        self.class_changed = !self.class.is_empty() && self.class != self.info.StorageClass;
        if self.class_changed {
            self.info.metadataOnly = false;
        }
        self.source_compression = crate::copy_pipe::compression_entries(&self.info);
        self.actual = self.info.GetActualSize().map_err(|e| self.w.fail(&e))?;
        if !self.same {
            self.w.enforce_quota(self.actual).await?;
        }
        Ok(())
    }

    /// The source options as the object layer's copy sees them (a copy into a versioned bucket names the source version).
    pub(crate) fn copy_src_opts(&self) -> ObjectOptions {
        let mut opts = self.src_opts.clone();
        if self.dst_opts.Versioned && opts.VersionID.is_empty() {
            opts.VersionID = self.info.VersionID.clone();
        }
        opts
    }

    pub(crate) fn spec(&self, info: ObjectInfo) -> CopySpec<'_> {
        CopySpec {
            srcBucket: &self.src.bucket,
            srcObject: &self.src.object,
            dstBucket: &self.w.bucket,
            dstObject: &self.w.key,
            srcInfo: info,
            srcOpts: self.copy_src_opts(),
            dstOpts: self.dst_opts.clone(),
        }
    }

    /// Copies the object (or only its metadata); the source reader and the locks are released as soon as the write is done.
    async fn store(&self, lock: &Lock, opened: &Opened, built: Built) -> S3Result<ObjectInfo> {
        let mut info = self.info.clone();
        info.PutObjReader = Some(std::sync::Arc::new(built.preader));
        let result = self.w.cx.objects.CopyObject(&lock.ctx, self.spec(info)).await;
        opened.reader.close();
        lock.release();
        result.map_err(|e| self.w.fail(&e))
    }
}

/// The destination is written by the caller: PutObject on the key, with the request's own tags when the tags are replaced,
/// otherwise (the copied tags are not known yet) when some grant could allow it.
async fn authorize_destination(w: &Write) -> S3Result<()> {
    let auth = AuthCtx::of(w.state);
    if tag_replace(&w.shim.Header) {
        return verdict(authorizeRequestWith(&auth, &w.cx.ctx, &w.shim, policy::PutObjectAction).await);
    }
    let target = ObjRef { bucket: &w.bucket, object: &w.key };
    if canPotentiallyAllowActionWith(&auth, &w.cx.ctx, &w.shim, policy::PutObjectAction, target).await {
        return Ok(());
    }
    Err(from_code(ErrAccessDenied))
}

/// A destination bucket that lives on another deployment (bucket federation) is not served: that feature is dropped.
pub(crate) async fn refuse_federation(w: &Write, src: &Source) -> S3Result<()> {
    let cfg = &w.state.cfg;
    if src.bucket == w.bucket || cfg.dns_config.is_none() || !cfg.bucket_federation.load(Ordering::SeqCst) {
        return Ok(());
    }
    let missing = match w.cx.objects.GetBucketInfo(&w.cx.ctx, &w.bucket, BucketOptions::default()).await {
        Err(err) => s3lite_errkit::has(&err, &s3lite_types::cmd::BucketNotFound { Bucket: w.bucket.clone(), ..Default::default() }),
        Ok(_) => false,
    };
    if missing { Err(from_code(ErrNotImplemented)) } else { Ok(()) }
}

pub(crate) async fn options(w: &Write, src: &Source) -> S3Result<(ObjectOptions, ObjectOptions)> {
    let mut src_opts = copySrcOpts(&w.cx.ctx, &w.shim, &src.bucket, &src.object).map_err(|e| w.fail(&e))?;
    src_opts.VersionID = src.version.clone();
    let target = ObjRef { bucket: &w.bucket, object: &w.key };
    let dst_opts = copyDstOpts(&w.state.buckets, &w.cx.ctx, &w.shim, target, None).await.map_err(|e| w.fail(&e))?;
    Ok((src_opts, dst_opts))
}

/// The source is read with the version, its SSE-C key (not the destination's) and, for a trusted replica, the raw bytes.
fn read_options(src_opts: &ObjectOptions, replica: bool) -> ObjectOptions {
    let mut opts = ObjectOptions {
        VersionID: src_opts.VersionID.clone(),
        Versioned: src_opts.Versioned,
        VersionSuspended: src_opts.VersionSuspended,
        ReplicationRequest: replica,
        ..Default::default()
    };
    let read_sse = s3lite_services::s3_client::pkg::encrypt::SSE(src_opts.ServerSideEncryption.clone());
    if read_sse != src_opts.ServerSideEncryption {
        opts.ServerSideEncryption = read_sse;
    }
    opts
}
