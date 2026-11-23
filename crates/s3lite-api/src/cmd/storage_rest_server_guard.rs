//! PORT OF go-src/cmd/storage-rest-server-guard.go (417 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::bucket;
use s3lite_crypto::internal::crypto::Type;
use s3lite_errkit::WireCode;
use s3lite_kernel::domain::kernel::objnames::{SLASH_SEPARATOR_CHAR, has_bad_path_component};
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath,
    VersionLoc,
};
use s3lite_services::cmd::{
    BucketConfigUpdates, ErasureObjectsErasureMultipart4, RemoteTargetAdministration,
    ReplicationStatsUpdates, read_parts, rename_data, target,
};
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, FileInfo, FileInfoVersions, HTTPRangeSpecMethods,
    ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo, UpdateMetadataOpts,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::prelude::Result;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_xl_storage::cmd::rename;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;

use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use s3lite_ctx::Ctx;


// guardedStorage rejects filesystem paths that arrive from an internode
// payload and would resolve outside the volume they name.
//
// Why here and not in each handler: the global HTTP middleware validates only
// r.URL.Path and r.Form (query arguments), and r.Form is never populated from
// a request body. Paths carried in a msgpack body, or in a grid RPC frame on
// the long-lived /minio/grid/v1 websocket, therefore reach xlStorage
// unvalidated. Every storage-REST and grid handler obtains its StorageAPI from
// storageRESTServer.getStorage(), so wrapping that one call covers all of them
// at once, sees the nested struct fields a per-handler check tends to miss,
// and cannot drift out of sync as handlers are added.
//
// Scope, deliberately narrow:
//
//   - Only *path* arguments are checked here. Volume arguments are validated
//     at the sink by xlStorage.getVolDir, which additionally covers callers
//     that bypass this wrapper entirely (the peer-S3 bucket RPCs). Do not
//     conclude from the absence of a volume check here that volumes are inert.
//
//   - Local callers - the erasure layer talking to its own drives - are not
//     wrapped. Their object names already passed IsValidObjectName at the S3
//     boundary, so wrapping them would add cost and regression risk without
//     adding a control.
#[derive(Clone)]
pub(crate) struct GuardedStorage {
    pub storage_api: Arc<dyn StorageAPI>, // embedded
    // The prefix of internal metadata keys on the wire: a FileInfo of a request is rewritten to the logical prefix
    // (any spelling is accepted) and a FileInfo of a response to this one.
    pub meta: s3lite_kernel::domain::kernel::metaprefix::MetaPrefix,
}

// isVolumeRootAlias reports whether p addresses the volume directory itself
// rather than something inside it, i.e. whether pathJoin(volumeDir, p)
// collapses back to volumeDir. That happens only for the empty string and for
// strings made up entirely of separators.
//
// Whitespace must NOT be treated as a separator here, even though
// hasBadPathComponent trims it when comparing a segment against "."/"..".
// path.Clean does not touch spaces, so pathJoin(volumeDir, "  ") is
// "volumeDir/  " - a real directory named two spaces, not the volume root. A
// whitespace-only object key is legal in S3 (IsValidObjectName accepts it) and
// is committed through RenameData on the PutObject path, so rejecting it here
// would fail those writes on every remote drive at once. See
// TestGuardAcceptsEveryLegalObjectName.
//
// Only the slash collapses a component, so only the empty string and strings of slashes alias the volume root;
// backslash, space and period are ordinary file name characters here.
pub(crate) fn is_volume_root_alias(path: &str) -> bool {
    path.bytes().all(|byte| byte == SLASH_SEPARATOR_CHAR as u8)
}

// guardErasureParams rejects a FileInfo from which no meaningful expected shard
// size can be derived, because "no meaningful size" degrades to "everything
// passes" rather than to an error.
//
// checkPart's only integrity test is "st.Size() < expectedSize". Whenever
// ShardFileSize yields 0, that comparison is false for every file that exists -
// including a truncated shard - so the part comes back reported healthy and a
// heal driven by the result skips a shard that actually needs repair. Two
// distinct inputs produce that 0:
//
//   - Unusable erasure parameters with a part of positive size. ShardFileSize
//     returns 0 early so the division cannot panic.
//
//   - A part of NEGATIVE size, with or without usable parameters: numShards
//     floors to 0 and ceilFrac of a negative numerator is 0, so the arithmetic
//     lands on 0 by itself. This one is easy to miss precisely because valid
//     erasure parameters do not save you from it.
//
// Parts of zero length are left alone - ShardFileSize legitimately returns 0
// for them, so they say nothing about whether the metadata is sound.
//
// This is the boundary check; ShardFileSize's own zero-value guard stays as the
// last line of defense against a panic.
pub(crate) fn guard_erasure_params(file_info: &FileInfo) -> Result<()> {
    // Negative sizes share their rule with the storage layer, which also has to
    // cope with metadata already on disk; keep the two from drifting apart by
    // asking the same predicate.
    if file_info.has_negative_part_size() {
        return Err(StorageError::FileCorrupt.into());
    }
    let usable = file_info.erasure.block_size > 0 && file_info.erasure.data_blocks > 0;
    for part in file_info.parts.iter() {
        if part.size > 0 && !usable {
            return Err(StorageError::FileCorrupt.into());
        }
    }
    Ok(())
}

// guardPaths rejects traversal in any of the supplied paths. The empty string
// is allowed: it legitimately names the volume root for listing operations,
// and an empty FileInfo.DataDir is normal for inline and transitioned objects.
//
// Callers pass the entire batch here before invoking storage, so a payload
// mixing a valid target with a malicious one is rejected whole and performs no
// partial work. (This returns on the first offending path; what matters is that
// it runs to a verdict before any element has been acted on.)
pub(crate) fn guard_paths(paths: &[&str]) -> Result<()> {
    for path in paths.iter() {
        if has_bad_path_component(path) {
            return Err(StorageError::FileAccessDenied.into());
        }
    }
    Ok(())
}

// guardObjectPaths is guardPaths plus a rejection of volume-root aliases. It
// applies to the destructive verbs only - rename and bulk delete - because
// those relocate or destroy the volume root when handed one, whereas reads and
// writes of the volume root merely fail on their own.
pub(crate) fn guard_object_paths(paths: &[&str]) -> Result<()> {
    for path in paths.iter() {
        if has_bad_path_component(path) || is_volume_root_alias(path) {
            return Err(StorageError::FileAccessDenied.into());
        }
    }
    Ok(())
}

// guardVersions validates every path-bearing field reachable through a
// DeleteVersions payload: the per-object name, and the DataDir of each version.
// DataDir is joined under the object directory, and may legitimately be empty
// for inline and transitioned objects, so it gets guardPaths - never
// guardObjectPaths.
pub(crate) fn guard_versions(versions: &[FileInfoVersions], options: &DeleteOptions) -> Result<()> {
    guard_paths(&[options.old_data_dir.as_str()])?;
    for object in versions.iter() {
        guard_paths(&[object.name.as_str()])?;
        for file_info in object.versions.iter() {
            guard_paths(&[file_info.data_dir.as_str()])?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Metadata operations
// ---------------------------------------------------------------------------

impl GuardedStorage {
    pub async fn delete_version(&self, ctx: &Ctx, target: StoragePath, file_info: FileInfo, delete: DeleteVersionOpts) -> Result<()> {
        guard_paths(&[target.path.as_str(), file_info.data_dir.as_str(), delete.opts.old_data_dir.as_str()])?;
        self.storage_api.delete_version(ctx, target, file_info.from_wire(), delete).await
    }

    pub async fn delete_versions(&self, ctx: &Ctx, volume: String, versions: Vec<FileInfoVersions>, options: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        if let Err(err) = guard_versions(&versions, &options) {
            // The whole batch is refused: validating every element before acting on
            // any of it is what stops a payload mixing a valid target with a
            // malicious one from performing a partial delete.
            let shared = s3lite_errkit::Shared::new(err);
            return (0..versions.len()).map(|_| Some(shared.error())).collect();
        }
        let versions = versions.into_iter().map(FileInfoVersions::from_wire).collect();
        self.storage_api.delete_versions(ctx, volume, versions, options).await
    }

    pub(crate) async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        let refs: Vec<&str> = paths.iter().map(std::string::String::as_str).collect();
        guard_object_paths(&refs)?;
        self.storage_api.delete_bulk(ctx, volume, paths).await
    }

    pub(crate) async fn write_metadata(&self, ctx: &Ctx, origvolume: String, target: StoragePath, file_info: FileInfo) -> Result<()> {
        guard_paths(&[target.path.as_str(), file_info.data_dir.as_str()])?;
        self.storage_api.write_metadata(ctx, origvolume, target, file_info.from_wire()).await
    }

    pub(crate) async fn update_metadata(&self, ctx: &Ctx, target: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts) -> Result<()> {
        guard_paths(&[target.path.as_str(), file_info.data_dir.as_str()])?;
        self.storage_api.update_metadata(ctx, target, file_info.from_wire(), options).await
    }

    pub(crate) async fn read_version(&self, ctx: &Ctx, location: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        guard_paths(&[location.path.path.as_str()])?;
        let file_info = self.storage_api.read_version(ctx, location, options).await?;
        Ok(file_info.for_wire(self.meta))
    }

    pub async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo> {
        guard_paths(&[path.as_str()])?;
        self.storage_api.read_xl(ctx, volume, path, read_data).await
    }

    pub async fn rename_data(&self, ctx: &Ctx, rename: RenameMove, file_info: FileInfo, options: RenameOptions) -> Result<RenameDataResp> {
        guard_object_paths(&[rename.src.path.as_str(), rename.dst.path.as_str()])?;
        // DataDir is empty for inline and transitioned objects, so it must not be
        // held to the non-empty rule above.
        guard_paths(&[file_info.data_dir.as_str()])?;
        self.storage_api.rename_data(ctx, rename, file_info.from_wire(), options).await
    }

    // ---------------------------------------------------------------------------
    // File operations
    // ---------------------------------------------------------------------------

    pub async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        guard_paths(&[directory.path.as_str()])?;
        self.storage_api.list_dir(ctx, origvolume, directory, count).await
    }

    pub async fn read_file(&self, ctx: &Ctx, source: StoragePath, destination: FileSlice<'_>, verifier: Option<&mut BitrotVerifier>) -> Result<i64> {
        guard_paths(&[source.path.as_str()])?;
        self.storage_api.read_file(ctx, source, destination, verifier).await
    }

    pub async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()> {
        guard_paths(&[path.as_str()])?;
        self.storage_api.append_file(ctx, volume, path, buffer).await
    }

    pub async fn create_file(&self, ctx: &Ctx, origvolume: String, target: StoragePath, source: FileSource<'_>) -> Result<()> {
        guard_paths(&[target.path.as_str()])?;
        self.storage_api.create_file(ctx, origvolume, target, source).await
    }

    pub async fn read_file_stream(&self, ctx: &Ctx, source: StoragePath, offset: i64, length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        guard_paths(&[source.path.as_str()])?;
        self.storage_api.read_file_stream(ctx, source, offset, length).await
    }

    pub(crate) async fn rename_file(&self, ctx: &Ctx, rename: RenameMove) -> Result<()> {
        guard_object_paths(&[rename.src.path.as_str(), rename.dst.path.as_str()])?;
        self.storage_api.rename_file(ctx, rename).await
    }

    pub(crate) async fn rename_part(&self, ctx: &Ctx, rename: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()> {
        guard_object_paths(&[rename.src.path.as_str(), rename.dst.path.as_str()])?;
        guard_paths(&[skip_parent.as_str()])?;
        self.storage_api.rename_part(ctx, rename, metadata, skip_parent).await
    }

    pub(crate) async fn check_parts(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        guard_paths(&[path.as_str(), file_info.data_dir.as_str()])?;
        guard_erasure_params(&file_info)?;
        self.storage_api.check_parts(ctx, volume, path, file_info.from_wire()).await
    }

    pub async fn delete(&self, ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        guard_paths(&[path.as_str(), options.old_data_dir.as_str()])?;
        self.storage_api.delete(ctx, volume, path, options).await
    }

    pub(crate) async fn verify_file(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        guard_paths(&[path.as_str(), file_info.data_dir.as_str()])?;
        guard_erasure_params(&file_info)?;
        self.storage_api.verify_file(ctx, volume, path, file_info.from_wire()).await
    }

    pub(crate) async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        guard_paths(&[path.as_str()])?;
        self.storage_api.stat_info_file(ctx, volume, path, glob).await
    }

    // ReadParts is a read, so it gets guardPaths rather than guardObjectPaths: the
    // volume-root alias rule exists because rename and delete *relocate or destroy*
    // the root, whereas a read of it merely fails to find part.N. Applying the
    // stricter rule here would widen the false-positive surface for no gain.
    pub async fn read_parts(&self, ctx: &Ctx, bucket: String, part_meta_paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        let refs: Vec<&str> = part_meta_paths.iter().map(std::string::String::as_str).collect();
        guard_paths(&refs)?;
        self.storage_api.read_parts(ctx, bucket, part_meta_paths).await
    }

    pub(crate) async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
        guard_paths(&[path.as_str()])?;
        self.storage_api.clean_abandoned_data(ctx, volume, path).await
    }

    pub async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        guard_paths(&[path.as_str()])?;
        self.storage_api.write_all(ctx, volume, path, bytes).await
    }

    pub async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        guard_paths(&[path.as_str()])?;
        self.storage_api.read_all(ctx, volume, path).await
    }

    // ---------------------------------------------------------------------------
    // Directory walks and scanning
    // ---------------------------------------------------------------------------

    pub async fn walk_dir(&self, ctx: &Ctx, options: WalkDirOptions, wr: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        // FilterPrefix and ForwardTo are only string-compared against readDir
        // output, they never reach a path join.
        guard_paths(&[options.bucket.as_str(), options.base_dir.as_str()])?;
        self.storage_api.walk_dir(ctx, options, wr).await
    }

    // NSScanner is the one StorageAPI method that reaches the filesystem without
    // passing through getVolDir: the scanner joins cache.Info.Name onto drivePath
    // directly (see scanFolder). It is therefore guarded here rather than at the
    // sink. Today an unregistered bucket name is also rejected further down by
    // globalBucketObjectLockSys, but that is a lookup in an unrelated subsystem,
    // not a containment boundary.
    pub async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache> {
        if let Err(error) = guard_paths(&[cache.info.name.as_str()]) {
            // The caller blocks until updates is closed; NSScanner owns closing it.
            drop(options.updates); // xioutil.SafeClose(updates)
            return Err(error);
        }
        self.storage_api.ns_scanner(ctx, cache, options).await
    }
}

// Go struct embedding: promoted StorageAPI methods (DiskInfo, GetDiskID, MakeVol, ...)
// resolve through Deref to the wrapped StorageAPI.
impl std::ops::Deref for GuardedStorage {
    type Target = Arc<dyn StorageAPI>;
    fn deref(&self) -> &Self::Target {
        &self.storage_api
    }
}
