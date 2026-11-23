use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use crate::pkg::net as xnet;
use s3lite_rpc_proto::cmd::{
    AuthTokenError, NsScannerOptions, NsScannerResp, STORAGE_REST_BITROT_ALGO,
    STORAGE_REST_BITROT_HASH, STORAGE_REST_COUNT, STORAGE_REST_DIR_PATH, STORAGE_REST_DISK_ID,
    STORAGE_REST_FILE_PATH, STORAGE_REST_GLOB, STORAGE_REST_HEALING,
    STORAGE_REST_INCL_FREE_VERSIONS, STORAGE_REST_LENGTH, STORAGE_REST_METHOD_APPEND_FILE,
    STORAGE_REST_METHOD_CLEAN_ABANDONED, STORAGE_REST_METHOD_CREATE_FILE,
    STORAGE_REST_METHOD_DELETE_BULK, STORAGE_REST_METHOD_DELETE_VERSIONS,
    STORAGE_REST_METHOD_HEALTH, STORAGE_REST_METHOD_READ_FILE,
    STORAGE_REST_METHOD_READ_FILE_STREAM, STORAGE_REST_METHOD_READ_PARTS,
    STORAGE_REST_METHOD_READ_VERSION, STORAGE_REST_METHOD_READ_XL,
    STORAGE_REST_METHOD_STAT_INFO_FILE, STORAGE_REST_METHOD_VERIFY_FILE, STORAGE_REST_OFFSET,
    STORAGE_REST_ORIG_VOLUME, STORAGE_REST_PREFIX, STORAGE_REST_TOTAL_VERSIONS,
    STORAGE_REST_VERSION, STORAGE_REST_VERSION_ID, STORAGE_REST_VOLUME,
};
use s3lite_types::cmd::{
    CheckPartsHandlerParams, CheckPartsResp, DeleteBulkReq, DeleteFileHandlerParams,
    DeleteOptions, DeleteVersionHandlerParams, DeleteVersionsErrsResp, DiskInfo, DiskInfoOptions,
    FileInfo, FileInfoVersions, ListDirResult, MetadataHandlerParams, ObjectPartInfo, RawFileInfo,
    ReadAllHandlerParams, ReadPartsReq, ReadPartsResp, RenameDataHandlerParams,
    RenameDataInlineHandlerParams, RenameDataResp, RenameFileHandlerParams, RenameOptions,
    RenamePartHandlerParams, StatInfo, UpdateMetadataOpts, VolInfo, WriteAllHandlerParams,
    new_rename_data_inline_handler_params,
};
use std::sync::{Arc, LazyLock};
use crate::internal::{cachevalue, grid, rest};
use crate::env::RpcClientHost;
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::{PeerError, RequestError};
use crate::prelude::Result;
use s3lite_errkit::WireCode;
use std::time::Duration;
use parking_lot::{Mutex, RwLock};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StoragePath, VersionLoc,
};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use std::collections::HashMap;
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::reloc::misc::EMPTY_DISK_ID;
use crate::cmd::storage_rest_client::constants::{STORAGE_DELETE_FILE_RPC, STORAGE_LIST_DIR_RPC, STORAGE_READ_ALL_RPC, STORAGE_READ_VERSION_RPC, STORAGE_READ_XLRPC, STORAGE_RENAME_PART_RPC};
use crate::cmd::storage_rest_client::restore_msgp::{context_with_timeout, decode_msgp_body, encode_versions, read_delete_versions_errs, read_full, same_err_for_all, to_storage_err};
use crate::cmd::storage_rest_client::cancel_func::CancelFunc;
use crate::cmd::storage_rest_client::storage_rest_client::StorageRESTClient;
use crate::cmd::storage_rest_client::rest_req::RestReq;
use crate::cmd::storage_rest_client::values::Values;

impl StorageRESTClient {
pub(crate) async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        let ctx: Ctx = ctx.clone();
        let (ctx, _cancel) = context_with_timeout(&ctx, self.host.drive_max_timeout());
        let fields = [
            (STORAGE_REST_ORIG_VOLUME, loc.origvolume),
            (STORAGE_REST_VOLUME, loc.path.volume),
            (STORAGE_REST_FILE_PATH, loc.path.path),
            (STORAGE_REST_VERSION_ID, loc.version_id),
            (STORAGE_REST_INCL_FREE_VERSIONS, options.incl_free_versions.to_string()),
            (STORAGE_REST_HEALING, options.healing.to_string()),
        ];

        // Use websocket when not reading data.
        if !options.read_data {
            let mut args: HashMap<String, String> = fields.into_iter().map(|(k, value)| (k.to_string(), value)).collect();
            args.insert(STORAGE_REST_DISK_ID.to_string(), self.disk_id.read().clone());
            return STORAGE_READ_VERSION_RPC.call(ctx, Some(&*self.grid_conn), grid::new_mss_with(args)).await.map_err(to_storage_err);
        }

        let mut values = Values::new();
        for (k, value) in &fields {
            values.set(k, value);
        }
        let mut resp_body = self.call_get(&ctx, STORAGE_REST_METHOD_READ_VERSION, RestReq::query(values)).await?;
        let res = decode_msgp_body(&mut resp_body).await; // fi.DecodeMsg(dec)
        resp_body.drain();
        res
    }

// ReadXL - reads all contents of xl.meta of a file.
    pub async fn read_xl(&self, ctx: &Ctx, volume: String, path: String, read_data: bool) -> Result<RawFileInfo> {
        let ctx: Ctx = ctx.clone();
        let (ctx, _cancel) = context_with_timeout(&ctx, self.host.drive_max_timeout());

        // Use websocket when not reading data.
        if !read_data {
            let args = HashMap::from([
                (STORAGE_REST_DISK_ID.to_string(), self.disk_id.read().clone()),
                (STORAGE_REST_VOLUME.to_string(), volume),
                (STORAGE_REST_FILE_PATH.to_string(), path),
            ]);
            return STORAGE_READ_XLRPC.call(ctx, Some(&*self.grid_conn), grid::new_mss_with(args)).await.map_err(to_storage_err);
        }

        let mut values = Values::new();
        values.set(STORAGE_REST_VOLUME, &volume);
        values.set(STORAGE_REST_FILE_PATH, &path);

        let mut resp_body = match self.call_get(&ctx, STORAGE_REST_METHOD_READ_XL, RestReq::query(values)).await {
            Err(error) => return Err(to_storage_err(error)),
            Ok(value) => value,
        };
        let res = decode_msgp_body(&mut resp_body).await; // rf.DecodeMsg(dec)
        resp_body.drain();
        res
    }

// ReadAll - reads all contents of a file.
    pub async fn read_all(&self, ctx: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        let ctx: Ctx = ctx.clone();
        let (ctx, _cancel) = context_with_timeout(&ctx, self.host.drive_max_timeout());

        let mut grid_bytes = match STORAGE_READ_ALL_RPC
            .call(
                ctx,
                Some(&*self.grid_conn),
                ReadAllHandlerParams { disk_id: self.disk_id.read().clone(), volume: volume, file_path: path },
            )
            .await
        {
            Err(error) => return Err(to_storage_err(error)),
            Ok(value) => value,
        };

        Ok(grid_bytes.0.take().unwrap_or_default())
    }

// ReadFileStream - returns a reader for the requested file.
    pub async fn read_file_stream(&self, ctx: &Ctx, path: StoragePath, offset: i64, length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        let ctx: Ctx = ctx.clone();
        let mut values = Values::new();
        values.set(STORAGE_REST_VOLUME, &path.volume);
        values.set(STORAGE_REST_FILE_PATH, &path.path);
        values.set(STORAGE_REST_OFFSET, &(offset as isize).to_string());
        values.set(STORAGE_REST_LENGTH, &(length as isize).to_string());

        match self.call_get(&ctx, STORAGE_REST_METHOD_READ_FILE_STREAM, RestReq::query(values)).await {
            Err(error) => Err(to_storage_err(error)),
            Ok(resp_body) => Ok(Box::new(resp_body)),
        }
    }

// ReadFile - reads section of a file.
    pub async fn read_file(&self, ctx: &Ctx, path: StoragePath, destination: FileSlice<'_>, verifier: Option<&BitrotVerifier>) -> Result<i64> {
        let ctx: Ctx = ctx.clone();
        let buffer = destination.buf;
        let mut values = Values::new();
        values.set(STORAGE_REST_VOLUME, &path.volume);
        values.set(STORAGE_REST_FILE_PATH, &path.path);
        values.set(STORAGE_REST_OFFSET, &(destination.offset as isize).to_string());
        values.set(STORAGE_REST_LENGTH, &buffer.len().to_string());
        let (algo, hash) = verifier.map(|bitrot_verifier| (bitrot_verifier.algorithm.string().to_string(), hex::encode(&bitrot_verifier.sum))).unwrap_or_default();
        values.set(STORAGE_REST_BITROT_ALGO, &algo);
        values.set(STORAGE_REST_BITROT_HASH, &hash);
        let mut resp_body = self.call_get(&ctx, STORAGE_REST_METHOD_READ_FILE, RestReq::query(values)).await?;
        let (n, error) = read_full(&mut resp_body, buffer).await; // io.ReadFull(respBody, buf)
        resp_body.drain();
        match error {
            None => Ok(n as i64),
            Some(error) => Err(to_storage_err(error)),
        }
    }

// ListDir - lists a directory.
    pub async fn list_dir(&self, ctx: &Ctx, origvolume: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        let ctx: Ctx = ctx.clone();
        let mut values = grid::new_mss();
        values.set(STORAGE_REST_VOLUME, &directory.volume);
        values.set(STORAGE_REST_DIR_PATH, &directory.path);
        values.set(STORAGE_REST_COUNT, &count.to_string());
        values.set(STORAGE_REST_ORIG_VOLUME, &origvolume);
        values.set(STORAGE_REST_DISK_ID, &self.disk_id.read().clone());

        let mut state = match STORAGE_LIST_DIR_RPC.call(ctx, Some(&*self.grid_conn), values).await {
            Err(error) => return Err(to_storage_err(error)),
            Ok(state) => state,
        };
        let entries: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let entries2 = entries.clone();
        let result = state
            .results(move |response: ListDirResult| -> Result<()> {
                *entries2.lock() = response.entries;
                Ok(())
            })
            .await;
        match result {
            Err(error) => Err(to_storage_err(error)),
            Ok(()) => Ok(std::mem::take(&mut *entries.lock())),
        }
    }

// DeleteFile - deletes a file.
    pub async fn delete(&self, ctx: &Ctx, volume: String, path: String, delete_opts: DeleteOptions) -> Result<()> {
        let ctx: Ctx = ctx.clone();
        let mut ctx = ctx;
        let mut _cancel: Option<CancelFunc> = None;
        if !delete_opts.immediate {
            // add deadlines for all non-immediate purges
            let (context, cancel) = context_with_timeout(&ctx, self.host.drive_max_timeout());
            ctx = context;
            _cancel = Some(cancel);
        }

        STORAGE_DELETE_FILE_RPC
            .call(
                ctx,
                Some(&*self.grid_conn),
                DeleteFileHandlerParams { disk_id: self.disk_id.read().clone(), volume: volume, file_path: path, opts: delete_opts },
            )
            .await
            .map(|_| ())
            .map_err(to_storage_err)
    }

// DeleteVersions - deletes list of specified versions if present
    pub async fn delete_versions(&self, ctx: &Ctx, volume: String, versions: Vec<FileInfoVersions>, _opts: DeleteOptions) -> Vec<Option<anyhow::Error>> {
        let ctx: Ctx = ctx.clone();
        let n = versions.len();
        if versions.is_empty() {
            return Vec::new();
        }

        let mut values = Values::new();
        values.set(STORAGE_REST_VOLUME, &volume);
        values.set(STORAGE_REST_TOTAL_VERSIONS, &n.to_string());

        let buffer = match encode_versions(&versions) {
            Ok(value) => value,
            Err(err) => return same_err_for_all(n, err),
        };
        // storageLogIf(ctx, encoder.Flush()) -- Vec<u8> writer cannot fail to flush

        let request = RestReq::with_body(values, rest::RequestBody::Buffer(::bytes::Bytes::from(buffer)), -1);
        let resp_body = match self.call(&ctx, STORAGE_REST_METHOD_DELETE_VERSIONS, request).await {
            Err(_err) if ctx.is_cancelled() => return same_err_for_all(n, anyhow::anyhow!("context canceled")), // ctx.Err()
            Err(err) => return same_err_for_all(n, err),
            Ok(value) => value,
        };
        let d_err_resp = match read_delete_versions_errs(resp_body, n).await {
            Ok(value) => value,
            Err(errs) => return errs,
        };

        let mut errs: Vec<Option<anyhow::Error>> = (0..n).map(|_| None).collect();
        for (i, d_err) in d_err_resp.errs.iter().enumerate() {
            errs[i] = (d_err != "").then(|| to_storage_err(anyhow::anyhow!("{d_err}")));
        }
        errs
    }

// RenamePart - renames multipart part file
    pub(crate) async fn rename_part(&self, ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, skip_parent: String) -> Result<()> {
        let ctx: Ctx = ctx.clone();
        let (ctx, _cancel) = context_with_timeout(&ctx, self.host.drive_max_timeout());

        STORAGE_RENAME_PART_RPC
            .call(
                ctx,
                Some(&*self.grid_conn),
                RenamePartHandlerParams {
                    disk_id: self.disk_id.read().clone(),
                    src_volume: mv.src.volume,
                    src_file_path: mv.src.path,
                    dst_volume: mv.dst.volume,
                    dst_file_path: mv.dst.path,
                    meta: metadata,
                    skip_parent: skip_parent,
                },
            )
            .await
            .map(|_| ())
            .map_err(to_storage_err)
    }
}
