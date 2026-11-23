use crate::cmd::xl_storage_disk_id_check::rename_move_paths::RenameMovePaths;
use crate::internal::ioutil as xioutil;
use crate::cmd::xl_storage::{ByteRange, DeleteVersionReq, MetaTarget, SyncFileSource, VolumePath, XlStorage};
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, DiskMetrics, FileInfo,
    FileInfoVersions, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo,
    UpdateMetadataOpts, VolInfo,
};
use s3lite_types::domain::types::last_minute::{AccElem, LastMinuteLatency};
use s3lite_types::reloc::misc::{EMPTY_DISK_ID, must_get_uuid};
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use s3lite_rt::supervisor::spawn_supervised;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, Ordering};
use arc_swap::ArcSwap;
use s3lite_ctx::Ctx;
use crate::internal::{cachevalue, logger};
use crate::cmd::StorageMetric;
use crate::support::{context_canceled, erase_writer_lifetime, storage_log_always_if};
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StoragePath, VersionLoc,
};
use s3lite_types::cmd::storage_errors::{StorageError, os_err_to_file_err};
use anyhow::anyhow;
use std::collections::HashMap;
use std::future::Future;
use crate::admin_types;
use rand::RngExt;
use s3lite_time::Timestamp;
use crate::host::NsScanRequest;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use crate::domain::kernel::pathx;
use crate::cmd::xl_storage_disk_id_check::disk_health::{ctx_err, no_size};
use crate::cmd::xl_storage_disk_id_check::XlStorageDiskIDCheck;
use crate::cmd::xl_storage_disk_id_check::AsyncReadToRead;
use crate::cmd::xl_storage_disk_id_check::ReadToAsyncRead;

/// The local drive: every call first checks the disk ID against the one remembered, is counted and timed, and runs
/// under the deadline of the drive.
#[async_trait::async_trait]
impl s3lite_ports::cmd::storage_interface::StorageAPI for XlStorageDiskIDCheck {
    fn string(&self) -> String {
        self.storage.string()
    }
    fn is_online(&self) -> bool {
        self.storage.get_disk_id().is_ok_and(|stored| stored == **self.disk_id.load())
    }
    fn last_conn(&self) -> Timestamp {
        self.storage.last_conn()
    }
    fn is_local(&self) -> bool {
        self.storage.is_local()
    }
    fn hostname(&self) -> String {
        self.storage.hostname()
    }
    fn endpoint(&self) -> Endpoint {
        self.storage.endpoint()
    }
    fn close(&self) -> Result<()> {
        self.disk_ctx.cancel();
        self.storage.close()
    }
    fn get_disk_id(&self) -> Result<String> {
        self.storage.get_disk_id()
    }
    fn set_disk_id(&self, id: &str) {
        self.disk_id.store(Arc::new(id.to_string()));
    }
    fn healing(&self) -> Option<HealingTracker> {
        self.storage.healing()
    }
    fn waiting_calls(&self) -> u32 {
        self.health.waiting.load(Ordering::SeqCst) as u32
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        self.storage.get_disk_loc()
    }
    fn as_any_arc(self: Arc<Self>) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        Some(self)
    }

    async fn walk_dir(&self, ctx: &Ctx, options: WalkDirOptions, wr: &mut (dyn tokio::io::AsyncWrite + Unpin + Send)) -> Result<()> {
        self.check_id(&options.disk_id)?;
        let call = self.begin(ctx, StorageMetric::WalkDir, &[&options.bucket, &options.base_dir])?;
        let result = self.storage.walk_dir(&call.ctx, options, erase_writer_lifetime(wr)).await;
        call.finish(0, result)
    }

    async fn disk_info(&self, ctx: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        if context_canceled(ctx) {
            return Err(ctx_err(ctx));
        }
        let done = self.update_storage_metrics(StorageMetric::DiskInfo, &[]);
        let mut info = DiskInfo::default();
        let with_metrics = options.metrics;
        let result = self.disk_info_outcome(ctx, options, &mut info).await;
        self.fill_metrics(&mut info, with_metrics);
        done(0, result.as_ref().err());
        result.map(|()| info)
    }

    async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache> {
        let NSScannerOpts { updates, scan_mode, .. } = options;
        let admitted = if context_canceled(ctx) { Err(ctx_err(ctx)) } else { self.check_disk_stale() };
        if let Err(error) = admitted {
            xioutil::safe_close(updates);
            return Err(error);
        }

        let host = self.storage.host.clone();
        let we_sleep = move || -> bool { host.scanner_should_sleep() };
        self.storage.ns_scanner(ctx, NsScanRequest { cache, updates, scan_mode, we_sleep: Arc::new(we_sleep) }).await
    }

    async fn make_vol(&self, ctx: &Ctx, volume: String) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::MakeVol, &[&volume])?;
        let storage = self.storage.clone();
        call.deadline(no_size, move |ctx| async move { storage.make_vol(&ctx, &volume).await }).await
    }

    async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        let paths: Vec<&str> = volumes.iter().map(String::as_str).collect();
        let call = self.begin(ctx, StorageMetric::MakeVolBulk, &paths)?;
        let storage = self.storage.clone();
        call.deadline(no_size, move |ctx| async move { storage.make_vol_bulk(&ctx, volumes).await }).await
    }

    async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        let call = self.begin(ctx, StorageMetric::ListVols, &["/"])?;
        let result = self.storage.list_vols(&call.ctx).await;
        call.finish(0, result)
    }

    async fn stat_vol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo> {
        let call = self.begin(ctx, StorageMetric::StatVol, &[&volume])?;
        let storage = self.storage.clone();
        call.deadline(no_size, move |ctx| async move { storage.stat_vol(&ctx, &volume).await }).await
    }

    async fn delete_vol(&self, ctx: &Ctx, volume: String, force_delete: bool) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::DeleteVol, &[&volume])?;
        let storage = self.storage.clone();
        call.deadline(no_size, move |ctx| async move { storage.delete_vol(&ctx, &volume, force_delete).await }).await
    }

    async fn delete_version(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, del: DeleteVersionOpts) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::DeleteVersion, &[&path.volume, &path.path])?;
        let storage = self.storage.clone();
        let (deleted_marker, undo_write) = (file_info.deleted, del.opts.undo_write);
        let writes_data = !self.storage.skip_access_checks(&path.volume);
        let result = call.deadline(no_size, move |ctx| async move {
            let request = DeleteVersionReq { volume: &path.volume, path: &path.path, fi: file_info, force_del_marker: del.force_del_marker, opts: del.opts };
            storage.delete_version(&ctx, request).await
        }).await;
        if result.is_ok() && writes_data {
            self.count_delete_version(undo_write, deleted_marker);
        }
        result
    }

    /// DeleteVersions deletes slice of versions, it can be same object or multiple objects.
    async fn delete_versions(&self, ctx: &Ctx, volume: String, versions: Vec<FileInfoVersions>, options: DeleteOptions) -> Vec<Option<Error>> {
        // Merely for tracing storage
        let path = versions.first().map(|value| value.name.clone()).unwrap_or_default();
        let Ok(call) = self.begin(ctx, StorageMetric::DeleteVersions, &[&volume, &path]) else {
            // NOTE: Go uses ctx.Err() here (nil unless the ctx itself was canceled).
            return versions.iter().map(|_| ctx.err().map(Into::into)).collect();
        };

        let errs = self.storage.delete_versions(&call.ctx, &volume, versions.clone(), options).await;
        if !self.storage.skip_access_checks(&volume) {
            self.count_deleted_versions(&errs, &versions);
        }
        call.end(0, errs.iter().find_map(Option::as_ref));
        errs
    }

    async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        let mut tracked: Vec<&str> = vec![&volume];
        tracked.extend(paths.iter().map(String::as_str));
        let call = self.begin(ctx, StorageMetric::DeleteBulk, &tracked)?;
        let result = self.storage.delete_bulk(&call.ctx, &volume, paths).await;
        call.finish(0, result)
    }

    async fn write_metadata(&self, ctx: &Ctx, origvolume: String, path: StoragePath, file_info: FileInfo) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::WriteMetadata, &[&path.volume, &path.path])?;
        let storage = self.storage.clone();
        call.deadline(no_size, move |ctx| async move {
            let target = MetaTarget { origvolume: &origvolume, volume: &path.volume, path: &path.path };
            storage.write_metadata(&ctx, target, file_info).await
        }).await
    }

    async fn update_metadata(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::UpdateMetadata, &[&path.volume, &path.path])?;
        let storage = self.storage.clone();
        call.deadline(no_size, move |ctx| async move {
            storage.update_metadata(&ctx, VolumePath { volume: &path.volume, path: &path.path }, file_info, options).await
        }).await
    }

    async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        let call = self.begin(ctx, StorageMetric::ReadVersion, &[&loc.path.volume, &loc.path.path])?;
        let storage = self.storage.clone();
        call.deadline(no_size, move |ctx| async move { storage.read_version(&ctx, &loc, options).await }).await
    }

    async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo> {
        let call = self.begin(ctx, StorageMetric::ReadXL, &[&volume, &path])?;
        let storage = self.storage.clone();
        let size_of = |result: &Result<RawFileInfo>| result.as_ref().map_or(0, |raw| raw.buf.as_ref().map_or(0, Vec::len) as i64);
        call.deadline(size_of, move |ctx| async move { storage.read_xl(&ctx, &volume, &path, read_data).await }).await
    }

    async fn rename_data(&self, ctx: &Ctx, mv: RenameMove, file_info: FileInfo, options: RenameOptions) -> Result<RenameDataResp> {
        let call = self.begin(ctx, StorageMetric::RenameData, &[&mv.src.path, &file_info.data_dir, &mv.dst.volume, &mv.dst.path])?;

        // Copy inline data to a new buffer to function with deadlines.
        let mut file_info = file_info;
        if let Some(source) = file_info.data.as_deref().filter(|data| !data.is_empty()) {
            let mut buffer = self.storage.host.get_byte_buffer(source.len());
            buffer.clear();
            buffer.extend_from_slice(source);
            file_info.data = Some(buffer);
        }
        let writes_data = !self.storage.skip_access_checks(&mv.dst.volume);
        let storage = self.storage.clone();
        let result = call.deadline(no_size, move |ctx| async move { storage.rename_data(&ctx, &mv, file_info, options).await }).await;
        if result.is_ok() && writes_data {
            self.add_writes(1);
        }
        result
    }

    async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        let call = self.begin(ctx, StorageMetric::ListDir, &[&directory.volume, &directory.path])?;
        let result = self.storage.list_dir(&call.ctx, &origvolume, &directory, count).await;
        call.finish(0, result)
    }

    async fn read_file(&self, ctx: &Ctx, path: StoragePath, destination: FileSlice<'_>, verifier: Option<&mut BitrotVerifier>) -> Result<i64> {
        let call = self.begin(ctx, StorageMetric::ReadFile, &[&path.volume, &path.path])?;
        let result = self.storage.read_file(&call.ctx, &path, destination, verifier).await;
        call.finish(result.as_ref().map_or(0, |count| *count), result)
    }

    async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::AppendFile, &[&volume, &path])?;
        let storage = self.storage.clone();
        let size = buffer.len() as i64;
        call.deadline(move |_| size, move |ctx| async move { storage.append_file(&ctx, &volume, &path, buffer).await }).await
    }

    async fn create_file(&self, ctx: &Ctx, origvolume: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::CreateFile, &[&path.volume, &path.path])?;
        let size = source.size;
        let mut reader = AsyncReadToRead(source.reader);
        let result = self.storage.create_file(&call.ctx, &origvolume, &path, SyncFileSource { size, reader: &mut reader }).await;
        call.finish(size, result)
    }

    async fn read_file_stream(&self, ctx: &Ctx, path: StoragePath, offset: i64, length: i64) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        let call = self.begin(ctx, StorageMetric::ReadFileStream, &[&path.volume, &path.path])?;
        let storage = self.storage.clone();
        call.deadline(move |_| length, move |ctx| async move {
            let reader = storage.read_file_stream(&ctx, &path.volume, &path.path, ByteRange { offset, length }).await?;
            Ok(Box::new(ReadToAsyncRead(reader)) as Box<dyn tokio::io::AsyncRead + Unpin + Send>)
        }).await
    }

    async fn rename_file(&self, ctx: &Ctx, mv: RenameMove) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::RenameFile, &mv.paths())?;
        let storage = self.storage.clone();
        call.deadline(no_size, move |ctx| async move { storage.rename_file(&ctx, &mv).await }).await
    }

    async fn rename_part(&self, ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::RenamePart, &mv.paths())?;
        let storage = self.storage.clone();
        call.deadline(no_size, move |ctx| async move { storage.rename_part(&ctx, &mv, metadata, &skip_parent).await }).await
    }

    async fn check_parts(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        let call = self.begin(ctx, StorageMetric::CheckParts, &[&volume, &path])?;
        let result = self.storage.check_parts(&call.ctx, &volume, &path, file_info).await;
        call.finish(0, result)
    }

    async fn delete(&self, ctx: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::Delete, &[&volume, &path])?;
        let storage = self.storage.clone();
        call.deadline(no_size, move |ctx| async move { storage.delete(&ctx, &volume, &path, options).await }).await
    }

    async fn verify_file(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        let call = self.begin(ctx, StorageMetric::VerifyFile, &[&volume, &path])?;
        let result = self.storage.verify_file(&call.ctx, &volume, &path, file_info).await;
        call.finish(0, result)
    }

    async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        let call = self.begin(ctx, StorageMetric::StatInfoFile, &[&volume, &path])?;
        let result = self.storage.stat_info_file(&call.ctx, &volume, &path, glob).await;
        call.finish(0, result)
    }

    async fn read_parts(&self, ctx: &Ctx, bucket: String, part_meta_paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        // Merely for tracing storage
        let part_path = part_meta_paths.first().map(|first| pathx::dir(first)).unwrap_or_default();
        let call = self.begin(ctx, StorageMetric::ReadParts, &[&bucket, &part_path])?;
        let result = self.storage.read_parts(&call.ctx, &bucket, part_meta_paths).await;
        call.finish(0, result)
    }

    async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::DeleteAbandonedParts, &[&volume, &path])?;
        let storage = self.storage.clone();
        call.deadline(no_size, move |ctx| async move { storage.clean_abandoned_data(&ctx, &volume, &path).await }).await
    }

    async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        let call = self.begin(ctx, StorageMetric::WriteAll, &[&volume, &path])?;
        let storage = self.storage.clone();
        let size = bytes.len() as i64;
        call.deadline(move |_| size, move |ctx| async move { storage.write_all(&ctx, &volume, &path, bytes).await }).await
    }

    async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        let call = self.begin(ctx, StorageMetric::ReadAll, &[&volume, &path])?;
        let storage = self.storage.clone();
        let size_of = |result: &Result<Vec<u8>>| result.as_ref().map_or(0, |bytes| bytes.len() as i64);
        call.deadline(size_of, move |ctx| async move { storage.read_all(&ctx, &volume, &path).await }).await
    }
}
