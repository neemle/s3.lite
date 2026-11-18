//! PORT OF go-src/cmd/replica-content.go (205 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use sha2::Digest;
use s3lite_ctx::Ctx;
use crate::internal::crypto;
use crate::internal::hash::sha256;

// io.Copy(sha256, r): the size and SHA-256 of everything r yields.
async fn hash_replica_content(r: &mut (dyn tokio::io::AsyncRead + Send + Unpin)) -> Result<(u64, Vec<u8>)> {
    let mut h = sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut n: u64 = 0;
    loop {
        match tokio::io::AsyncReadExt::read(r, &mut buffer).await {
            Ok(0) => break,
            Ok(k) => {
                h.update(&buffer[..k]);
                n += k as u64;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok((n, h.finalize().to_vec()))
}

// verifyLockedReplica compares the actual data, never a sender's ETag or
// checksum assertion. A peer may retransmit a protected version to update its
// metadata, but may not replace its content. Call under the object write lock.
pub(crate) async fn verify_locked_replica(ctx: &Ctx, incoming: &ObjectInfo, stored: &ObjectInfo, open_incoming: ReplicaContentOpenFn, open_stored: ReplicaContentOpenFn) -> Result<()> {
    if !enforce_retention_for_deletion(ctx, stored) {
        return Ok(());
    }
    let locked = || -> Error { ObjectLocked { bucket: stored.bucket.clone(), object: stored.name.clone(), version_id: stored.version_id.clone(), ..Default::default() }.into() };
    if stored_object_lock_state(&stored.user_defined).compliance_would_weaken(&stored_object_lock_state(&incoming.user_defined)) {
        return Err(locked());
    }
    let (in_ssec, old_ssec) = (crypto::SSEC.is_encrypted(&incoming.user_defined), crypto::SSEC.is_encrypted(&stored.user_defined));
    if in_ssec != old_ssec {
        return Err(locked());
    }
    if in_ssec {
        let in_size = incoming.get_actual_size();
        let old_size = stored.get_actual_size();
        if in_size.is_err() || old_size.is_err() || in_size.as_ref().unwrap() != old_size.as_ref().unwrap() {
            return Err(locked());
        }
        // Without the customer key, compare ciphertext and its interpretation.
        // Equal ciphertext with a changed seal or multipart framing is not the
        // same object, even if the supplied ETag and size are unchanged.
        let compression_key = format!("{}{}", RESERVED_METADATA_PREFIX, "compression");
        for key in [
            crypto::META_IV,
            crypto::META_ALGORITHM,
            crypto::META_SEALED_KEY_SSEC,
            compression_key.as_str(),
        ] {
            if incoming.user_defined.get(key).cloned().unwrap_or_default() != stored.user_defined.get(key).cloned().unwrap_or_default() {
                return Err(locked());
            }
        }
        if crypto::is_multi_part(&incoming.user_defined) != crypto::is_multi_part(&stored.user_defined) || incoming.is_multipart() != stored.is_multipart() {
            return Err(locked());
        }
        if crypto::is_multi_part(&incoming.user_defined) {
            if incoming.parts.len() != stored.parts.len() {
                return Err(locked());
            }
            for (i, p) in incoming.parts.iter().enumerate() {
                let old = &stored.parts[i];
                if p.number != old.number || p.size != old.size {
                    return Err(locked());
                }
            }
        }
    }
    let mut r#in = open_incoming().await?;
    // defer in.Close()
    let res: Result<()> = async {
        let mut old = open_stored().await?;
        // defer old.Close()
        let res2: Result<()> = async {
            let (in_size, in_sum) = hash_replica_content(&mut *r#in.reader).await?;
            let (old_size, old_sum) = hash_replica_content(&mut *old.reader).await?;
            if in_size != old_size || in_sum != old_sum {
                return Err(locked());
            }
            Ok(())
        }.await;
        let _ = old.close();
        res2
    }.await;
    let _ = r#in.close();
    res
}

impl ErasureObjects {
    pub(crate) async fn guard_replica_content(&self, ctx: &Ctx, bucket: &str, object: &str, incoming: ObjectInfo, open_incoming: ReplicaContentOpenFn) -> Result<()> {
        let er = self;
        let mut options = ObjectOptions { version_id: incoming.version_id.clone(), no_lock: true, no_audit_log: true, replication_request: true, ..Default::default() };
        if options.version_id.is_empty() {
            options.version_id = NULL_VERSION_ID.to_string();
        }
        let stored = match er.read_object_info(bucket, object, &options).await {
            Err(error) => {
                if is_err_object_not_found(&error) || is_err_version_not_found(&error) || is_err_method_not_allowed(&error) {
                    return Ok(());
                }
                return Err(error);
            }
            Ok(s) => s,
        };
        let open_stored: ReplicaContentOpenFn = {
            let er = er.clone();
            let bucket = bucket.to_string();
            let object = object.to_string();
            let options = options.clone();
            Arc::new(move || {
                let er = er.clone();
                let bucket = bucket.clone();
                let object = object.clone();
                let options = options.clone();
                Box::pin(async move { er.get_object_n_info(ObjectRef::new(&bucket, &object), None, &::http::HeaderMap::default(), options).await })
            })
        };
        verify_locked_replica(ctx, &incoming, &stored, open_incoming, open_stored).await
    }
}

impl ErasureServerPools {
    pub(crate) async fn guard_replica_content(&self, ctx: &Ctx, bucket: &str, object: &str, incoming: ObjectInfo, open_incoming: ReplicaContentOpenFn) -> Result<()> {
        let z = self;
        let mut options = ObjectOptions { version_id: incoming.version_id.clone(), no_lock: true, no_audit_log: true, replication_request: true, ..Default::default() };
        if options.version_id.is_empty() {
            options.version_id = NULL_VERSION_ID.to_string();
        }
        let copies = match z.object_pool_infos(ctx, bucket, object, options.clone()).await {
            Err(error) => {
                if is_err_object_not_found(&error) || is_err_version_not_found(&error) {
                    return Ok(());
                }
                return Err(error);
            }
            Ok(c) => c,
        };
        for copy in copies.iter() {
            let open_stored: ReplicaContentOpenFn = {
                let pool = z.server_pools[copy.index].clone();
                let bucket = bucket.to_string();
                let object = object.to_string();
                let options = options.clone();
                Arc::new(move || {
                    let pool = pool.clone();
                    let bucket = bucket.clone();
                    let object = object.clone();
                    let options = options.clone();
                    Box::pin(async move { pool.get_object_n_info(ObjectRef::new(&bucket, &object), None, &::http::HeaderMap::default(), options).await })
                })
            };
            verify_locked_replica(ctx, &incoming, &copy.obj_info, open_incoming.clone(), open_stored).await?;
        }
        Ok(())
    }
}

impl ErasureObjects {
    // checkReplicaContent reads the staged version before rename commits it. Its
    // data is decoded/decrypted just like a GET (raw ciphertext for SSE-C), so this
    // covers multipart, compression and destination SSE-S3/KMS re-encryption.
    // disks and metadata are in erasure shard order, as passed to renameData.
    pub(crate) async fn check_replica_content(&self, bucket: &str, object: &str, stage_bucket: &str, stage_object: &str, metadata: &[FileInfo], disks: &[Option<Arc<dyn StorageAPI>>], options: &ObjectOptions) -> Result<()> {
        let er = self;
        // TODO(port): Go passes ctx; ctx is dropped per PORTING.md, GlobalContext stands in
        let ctx = GLOBAL_CONTEXT.clone();
        if (!options.replica_lock_reconcile && !options.replication_request) || options.data_movement {
            return Ok(());
        }
        let mut file_info = FileInfo::default();
        for (i, disk) in disks.iter().enumerate() {
            if disk.is_some() {
                file_info = metadata[i].clone();
                break;
            }
        }
        let incoming = file_info.to_object_info(self.deps.cfg, bucket, object, options.versioned || options.version_suspended);
        let guard: ReplicaContentGuardFn = match options.replica_content_guard.clone() {
            Some(g) => g,
            None => {
                let er = er.clone();
                Arc::new(move |ctx: Ctx, bucket: String, object: String, incoming: ObjectInfo, open_incoming: ReplicaContentOpenFn| {
                    let er = er.clone();
                    Box::pin(async move { er.guard_replica_content(&ctx, &bucket, &object, incoming, open_incoming).await })
                })
            }
        };
        let open_incoming: ReplicaContentOpenFn = {
            let er = er.clone();
            let bucket = bucket.to_string();
            let object = object.to_string();
            let stage_bucket = stage_bucket.to_string();
            let stage_object = stage_object.to_string();
            let metadata = metadata.to_vec();
            let disks = disks.to_vec();
            let options = options.clone();
            let incoming = incoming.clone();
            let file_info = file_info.clone();
            let ctx = ctx.clone();
            Arc::new(move || {
                let er = er.clone();
                let bucket = bucket.clone();
                let object = object.clone();
                let stage_bucket = stage_bucket.clone();
                let stage_object = stage_object.clone();
                let metadata = metadata.clone();
                let disks = disks.clone();
                let options = options.clone();
                let incoming = incoming.clone();
                let file_info = file_info.clone();
                let _ctx = ctx.clone();
                Box::pin(async move {
                    // A marker-only peer write does not reconcile the stored protection.
                    // It therefore cannot replace a protected version, even with equal data.
                    if !options.replica_lock_reconcile {
                        return Err(ObjectLocked { bucket: bucket.clone(), object: decode_dir_object(&object), version_id: incoming.version_id.clone(), ..Default::default() }.into());
                    }
                    if incoming.is_compressed() {
                        // A replica may assert the source's logical size. A compressed GET
                        // limits its output to that size, so verify it against the lengths
                        // recorded while consuming the uploaded parts before comparing GETs.
                        // Otherwise a forged zero size could hide a non-empty replacement.
                        let mut actual: i64 = 0;
                        for part in incoming.parts.iter() {
                            actual += part.actual_size;
                        }
                        match incoming.get_actual_size() {
                            Ok(declared) if declared == actual => {}
                            _ => {
                                return Err(ObjectLocked { bucket: bucket.clone(), object: decode_dir_object(&object), version_id: incoming.version_id.clone(), ..Default::default() }.into());
                            }
                        }
                    }
                    let read_opts = ObjectOptions { no_decryption: crypto::SSEC.is_encrypted(&incoming.user_defined), ..Default::default() };
                    let (mut f, off, length) = new_get_object_reader(er.deps.cfg, None, incoming.clone(), &read_opts, &::http::HeaderMap::default()).await?;
                    // The ordinary reader expects original drive order, not shard order.
                    let mut read_disks: Vec<Option<Arc<dyn StorageAPI>>> = vec![None; disks.len()];
                    let mut read_meta: Vec<FileInfo> = vec![FileInfo::default(); metadata.len()];
                    for (i, shard) in file_info.erasure.distribution.iter().enumerate() {
                        let shard = *shard;
                        read_disks[i] = disks[shard - 1].clone();
                        read_meta[i] = metadata[shard - 1].clone();
                        read_meta[i].erasure.index = shard as _;
                    }
                    // the decode runs on a task and ends the pipe with its result (the error reaches the reader)
                    let (pr, pipe) = {
                        let er = er.clone();
                        let stage_bucket = stage_bucket.clone();
                        let stage_object = stage_object.clone();
                        let file_info = file_info.clone();
                        s3lite_rt::io::spawn_pipe(4, move |pw| {
                            Box::pin(async move {
                                er.get_object_with_file_info(ObjectRef::new(&stage_bucket, &stage_object), ReadWindow { start_offset: off, length }, pw, ObjectSnapshot { file_info: &file_info, meta_arr: read_meta, online_disks: read_disks }).await.map_err(s3lite_errkit::Shared::into_io)
                            })
                        })
                    };
                    let closer = pipe.clone();
                    let reader = f(Box::new(pr), &::http::HeaderMap::default(), vec![Box::new(move || closer.close_and_wait())]).await;
                    if reader.is_err() {
                        pipe.close_and_wait();
                    }
                    reader
                })
            })
        };
        guard(ctx.clone(), bucket.to_string(), object.to_string(), incoming, open_incoming).await
    }
}

pub use s3lite_ports::cmd::engine_vocab::{ReplicaContentGuardFn, ReplicaContentOpenFn};
