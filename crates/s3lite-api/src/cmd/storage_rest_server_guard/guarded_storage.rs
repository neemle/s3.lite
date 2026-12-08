use crate::cmd::*;
use crate::prelude::*;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use s3lite_ctx::Ctx;
use crate::cmd::storage_rest_server_guard::guard_paths::{guard_erasure_params, guard_object_paths, guard_paths, guard_versions};

// guardedStorage rejects filesystem paths that arrive from an internode
// payload and would resolve outside the volume they name.
//
// Why here and not in each handler: the global HTTP middleware validates only r.URL.Path and r.Form
// (query arguments), and r.Form is never populated from a request body. Paths carried in a msgpack
// body, or in a grid RPC frame on the long-lived /<vendor>/grid/v1 websocket, therefore reach
// xlStorage unvalidated. Every storage-REST and grid handler obtains its StorageAPI from
// storageRESTServer.getStorage(), so wrapping that one call covers all of them at once, sees the
// nested struct fields a per-handler check tends to miss, and cannot drift out of sync as handlers
// are added.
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

// The reference struct embedding: promoted StorageAPI methods (DiskInfo, GetDiskID, MakeVol, ...)
// resolve through Deref to the wrapped StorageAPI.
impl std::ops::Deref for GuardedStorage {
    type Target = Arc<dyn StorageAPI>;
    fn deref(&self) -> &Self::Target {
        &self.storage_api
    }
}
