//! PORT OF go-src/cmd/replica-content.go (205 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use futures::future::BoxFuture;
use sha2::Digest;
use crate::vendor::context::{self, Context};
use crate::vendor::net_http as http;
use crate::internal::crypto;
use crate::internal::hash::sha256;
use crate::internal::ioutil as xioutil;

// func() (*GetObjectReader, error)
pub type replicaContentOpenFn = Arc<dyn Fn() -> BoxFuture<'static, Result<GetObjectReader>> + Send + Sync>;

// type replicaContentGuardFn func(context.Context, string, string, ObjectInfo, func() (*GetObjectReader, error)) error
pub type replicaContentGuardFn = Arc<dyn Fn(Context, String, String, ObjectInfo, replicaContentOpenFn) -> BoxFuture<'static, Result<()>> + Send + Sync>;

// io.Copy(sha256, r): the size and SHA-256 of everything r yields.
async fn hashReplicaContent(r: &mut dyn crate::vendor::io::Reader) -> Result<(u64, Vec<u8>)> {
    let mut h = sha256::New();
    let mut buf = vec![0u8; 64 * 1024];
    let mut n: u64 = 0;
    loop {
        match r.Read(&mut buf).await {
            Ok(0) => break,
            Ok(k) => {
                h.update(&buf[..k]);
                n += k as u64;
            }
            Err(e) => {
                if crate::vendor::io::IsEOF(&e) {
                    break;
                }
                return Err(e);
            }
        }
    }
    Ok((n, h.finalize().to_vec()))
}

// Shared handle on a WaitPipe reader: Go hands the same *PipeReader to the object reader and to the cleanup func.
struct sharedPipeReader(Arc<xioutil::PipeReader>);

#[async_trait::async_trait]
impl crate::vendor::io::Reader for sharedPipeReader {
    async fn Read(&mut self, p: &mut [u8]) -> Result<usize> {
        let n = self.0.PipeReader.Read(p)?;
        if n == 0 && !p.is_empty() { Err(crate::vendor::io::EOF.clone()) } else { Ok(n) }
    }
}

crate::impl_io_Writer_std!(xioutil::PipeWriter);

// verifyLockedReplica compares the actual data, never a sender's ETag or
// checksum assertion. A peer may retransmit a protected version to update its
// metadata, but may not replace its content. Call under the object write lock.
pub async fn verifyLockedReplica(ctx: &Context, incoming: &ObjectInfo, stored: &ObjectInfo, openIncoming: replicaContentOpenFn, openStored: replicaContentOpenFn) -> Result<()> {
    if !enforceRetentionForDeletion(ctx, stored) {
        return Ok(());
    }
    let locked = || -> Error { ObjectLocked { Bucket: stored.Bucket.clone(), Object: stored.Name.clone(), VersionID: stored.VersionID.clone(), ..Default::default() }.into() };
    if storedObjectLockState(&stored.UserDefined).complianceWouldWeaken(&storedObjectLockState(&incoming.UserDefined)) {
        return Err(locked());
    }
    let (inSSEC, oldSSEC) = (crypto::SSEC.IsEncrypted(&incoming.UserDefined), crypto::SSEC.IsEncrypted(&stored.UserDefined));
    if inSSEC != oldSSEC {
        return Err(locked());
    }
    if inSSEC {
        let inSize = incoming.GetActualSize();
        let oldSize = stored.GetActualSize();
        if inSize.is_err() || oldSize.is_err() || inSize.as_ref().unwrap() != oldSize.as_ref().unwrap() {
            return Err(locked());
        }
        // Without the customer key, compare ciphertext and its interpretation.
        // Equal ciphertext with a changed seal or multipart framing is not the
        // same object, even if the supplied ETag and size are unchanged.
        let compressionKey = format!("{}{}", ReservedMetadataPrefix, "compression");
        for key in [
            crypto::MetaIV,
            crypto::MetaAlgorithm,
            crypto::MetaSealedKeySSEC,
            compressionKey.as_str(),
        ] {
            if incoming.UserDefined.get(key).cloned().unwrap_or_default() != stored.UserDefined.get(key).cloned().unwrap_or_default() {
                return Err(locked());
            }
        }
        if crypto::IsMultiPart(&incoming.UserDefined) != crypto::IsMultiPart(&stored.UserDefined) || incoming.isMultipart() != stored.isMultipart() {
            return Err(locked());
        }
        if crypto::IsMultiPart(&incoming.UserDefined) {
            if incoming.Parts.len() != stored.Parts.len() {
                return Err(locked());
            }
            for (i, p) in incoming.Parts.iter().enumerate() {
                let old = &stored.Parts[i];
                if p.Number != old.Number || p.Size != old.Size {
                    return Err(locked());
                }
            }
        }
    }
    let mut r#in = openIncoming().await?;
    // defer in.Close()
    let res: Result<()> = async {
        let mut old = openStored().await?;
        // defer old.Close()
        let res2: Result<()> = async {
            let (inSize, inSum) = hashReplicaContent(&mut *r#in.Reader).await?;
            let (oldSize, oldSum) = hashReplicaContent(&mut *old.Reader).await?;
            if inSize != oldSize || inSum != oldSum {
                return Err(locked());
            }
            Ok(())
        }.await;
        let _ = old.Close();
        res2
    }.await;
    let _ = r#in.Close();
    res
}

impl erasureObjects {
    pub async fn guardReplicaContent(&self, ctx: &Context, bucket: &str, object: &str, incoming: ObjectInfo, openIncoming: replicaContentOpenFn) -> Result<()> {
        let er = self;
        let mut opts = ObjectOptions { VersionID: incoming.VersionID.clone(), NoLock: true, NoAuditLog: true, ReplicationRequest: true, ..Default::default() };
        if opts.VersionID == "" {
            opts.VersionID = nullVersionID.to_string();
        }
        let stored = match er.getObjectInfo(bucket, object, &opts).await {
            Err(err) => {
                if isErrObjectNotFound(&err) || isErrVersionNotFound(&err) || isErrMethodNotAllowed(&err) {
                    return Ok(());
                }
                return Err(err);
            }
            Ok(s) => s,
        };
        let openStored: replicaContentOpenFn = {
            let er = er.clone();
            let bucket = bucket.to_string();
            let object = object.to_string();
            let opts = opts.clone();
            Arc::new(move || {
                let er = er.clone();
                let bucket = bucket.clone();
                let object = object.clone();
                let opts = opts.clone();
                Box::pin(async move { er.GetObjectNInfo(&bucket, &object, None, &http::HeaderMap::default(), opts).await })
            })
        };
        verifyLockedReplica(ctx, &incoming, &stored, openIncoming, openStored).await
    }
}

impl erasureServerPools {
    pub async fn guardReplicaContent(&self, ctx: &Context, bucket: &str, object: &str, incoming: ObjectInfo, openIncoming: replicaContentOpenFn) -> Result<()> {
        let z = self;
        let mut opts = ObjectOptions { VersionID: incoming.VersionID.clone(), NoLock: true, NoAuditLog: true, ReplicationRequest: true, ..Default::default() };
        if opts.VersionID == "" {
            opts.VersionID = nullVersionID.to_string();
        }
        let copies = match z.objectPoolInfos(ctx, bucket, object, opts.clone()).await {
            Err(err) => {
                if isErrObjectNotFound(&err) || isErrVersionNotFound(&err) {
                    return Ok(());
                }
                return Err(err);
            }
            Ok(c) => c,
        };
        for copy in copies.iter() {
            let openStored: replicaContentOpenFn = {
                let pool = z.serverPools[copy.Index].clone();
                let ctx = ctx.clone();
                let bucket = bucket.to_string();
                let object = object.to_string();
                let opts = opts.clone();
                Arc::new(move || {
                    let pool = pool.clone();
                    let ctx = ctx.clone();
                    let bucket = bucket.clone();
                    let object = object.clone();
                    let opts = opts.clone();
                    Box::pin(async move { pool.GetObjectNInfo(&ctx, &bucket, &object, None, &http::Header::default(), opts).await })
                })
            };
            verifyLockedReplica(ctx, &incoming, &copy.ObjInfo, openIncoming.clone(), openStored).await?;
        }
        Ok(())
    }
}

impl erasureObjects {
    // checkReplicaContent reads the staged version before rename commits it. Its
    // data is decoded/decrypted just like a GET (raw ciphertext for SSE-C), so this
    // covers multipart, compression and destination SSE-S3/KMS re-encryption.
    // disks and metadata are in erasure shard order, as passed to renameData.
    pub async fn checkReplicaContent(&self, bucket: &str, object: &str, stageBucket: &str, stageObject: &str, metadata: &[FileInfo], disks: &[Option<Arc<dyn StorageAPI>>], opts: &ObjectOptions) -> Result<()> {
        let er = self;
        // TODO(port): Go passes ctx; ctx is dropped per PORTING.md, GlobalContext stands in
        let ctx = GlobalContext.clone();
        if (!opts.ReplicaLockReconcile && !opts.ReplicationRequest) || opts.DataMovement {
            return Ok(());
        }
        let mut fi = FileInfo::default();
        for (i, disk) in disks.iter().enumerate() {
            if disk.is_some() {
                fi = metadata[i].clone();
                break;
            }
        }
        let incoming = fi.ToObjectInfo(bucket, object, opts.Versioned || opts.VersionSuspended);
        let guard: replicaContentGuardFn = match opts.replicaContentGuard.clone() {
            Some(g) => g,
            None => {
                let er = er.clone();
                Arc::new(move |ctx: Context, bucket: String, object: String, incoming: ObjectInfo, openIncoming: replicaContentOpenFn| {
                    let er = er.clone();
                    Box::pin(async move { er.guardReplicaContent(&ctx, &bucket, &object, incoming, openIncoming).await })
                })
            }
        };
        let openIncoming: replicaContentOpenFn = {
            let er = er.clone();
            let bucket = bucket.to_string();
            let object = object.to_string();
            let stageBucket = stageBucket.to_string();
            let stageObject = stageObject.to_string();
            let metadata = metadata.to_vec();
            let disks = disks.to_vec();
            let opts = opts.clone();
            let incoming = incoming.clone();
            let fi = fi.clone();
            let ctx = ctx.clone();
            Arc::new(move || {
                let er = er.clone();
                let bucket = bucket.clone();
                let object = object.clone();
                let stageBucket = stageBucket.clone();
                let stageObject = stageObject.clone();
                let metadata = metadata.clone();
                let disks = disks.clone();
                let opts = opts.clone();
                let incoming = incoming.clone();
                let fi = fi.clone();
                let ctx = ctx.clone();
                Box::pin(async move {
                    // A marker-only peer write does not reconcile the stored protection.
                    // It therefore cannot replace a protected version, even with equal data.
                    if !opts.ReplicaLockReconcile {
                        return Err(ObjectLocked { Bucket: bucket.clone(), Object: decodeDirObject(&object), VersionID: incoming.VersionID.clone(), ..Default::default() }.into());
                    }
                    if incoming.IsCompressed() {
                        // A replica may assert the source's logical size. A compressed GET
                        // limits its output to that size, so verify it against the lengths
                        // recorded while consuming the uploaded parts before comparing GETs.
                        // Otherwise a forged zero size could hide a non-empty replacement.
                        let mut actual: i64 = 0;
                        for part in incoming.Parts.iter() {
                            actual += part.ActualSize;
                        }
                        match incoming.GetActualSize() {
                            Ok(declared) if declared == actual => {}
                            _ => {
                                return Err(ObjectLocked { Bucket: bucket.clone(), Object: decodeDirObject(&object), VersionID: incoming.VersionID.clone(), ..Default::default() }.into());
                            }
                        }
                    }
                    let readOpts = ObjectOptions { NoDecryption: crypto::SSEC.IsEncrypted(&incoming.UserDefined), ..Default::default() };
                    let (mut f, off, length) = NewGetObjectReader(None, incoming.clone(), &readOpts, &http::HeaderMap::default()).await?;
                    // The ordinary reader expects original drive order, not shard order.
                    let mut readDisks: Vec<Option<Arc<dyn StorageAPI>>> = vec![None; disks.len()];
                    let mut readMeta: Vec<FileInfo> = vec![FileInfo::default(); metadata.len()];
                    for (i, shard) in fi.Erasure.Distribution.iter().enumerate() {
                        let shard = *shard as usize;
                        readDisks[i] = disks[shard - 1].clone();
                        readMeta[i] = metadata[shard - 1].clone();
                        readMeta[i].Erasure.Index = shard as _;
                    }
                    let (pr, mut pw) = xioutil::WaitPipe();
                    {
                        let er = er.clone();
                        let stageBucket = stageBucket.clone();
                        let stageObject = stageObject.clone();
                        let fi = fi.clone();
                        tokio::spawn(async move {
                            // pw.CloseWithError(er.getObjectWithFileInfo(ctx, stageBucket, stageObject, off, length, pw, fi, readMeta, readDisks))
                            let res = er.getObjectWithFileInfo(&stageBucket, &stageObject, off, length, &mut pw, &fi, readMeta, readDisks).await;
                            let _ = pw.CloseWithError(res.err()); // Go ignores the returned error
                        });
                    }
                    let pr = Arc::new(pr);
                    let prc = pr.clone();
                    let reader = f(Box::new(sharedPipeReader(pr.clone())), &http::HeaderMap::default(), vec![Box::new(move || { let _ = prc.CloseWithError(None); })]).await;
                    if let Err(err) = &reader {
                        let _ = pr.CloseWithError(Some(OwnedErr(&err)));
                    }
                    reader
                })
            })
        };
        guard(ctx.clone(), bucket.to_string(), object.to_string(), incoming, openIncoming).await
    }
}

// pr.CloseWithError(err) on the pipe reader (the reader itself was handed to fn above)
// TODO(port): PipeReader ownership: Go shares *PipeReader between fn and the error path
fn pr_close_with_error(err: &Error) {}
