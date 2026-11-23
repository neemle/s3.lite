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
use crate::cmd::storage_rest_client::constants::{STORAGE_CHECK_PARTS_RPC, STORAGE_DELETE_VERSION_RPC, STORAGE_RENAME_DATA_INLINE_RPC, STORAGE_RENAME_DATA_RPC, STORAGE_UPDATE_METADATA_RPC, STORAGE_WRITE_ALL_RPC, STORAGE_WRITE_METADATA_RPC};
use crate::cmd::storage_rest_client::restore_msgp::{context_with_timeout, to_storage_err};
use crate::cmd::storage_rest_client::storage_rest_client::StorageRESTClient;

impl StorageRESTClient {
pub(crate) async fn write_metadata(&self, ctx: &Ctx, origvolume: String, path: StoragePath, file_info: FileInfo) -> Result<()> {
        let ctx: Ctx = ctx.clone();
        let (ctx, _cancel) = context_with_timeout(&ctx, self.host.drive_max_timeout());

        STORAGE_WRITE_METADATA_RPC
            .call(
                ctx,
                Some(&*self.grid_conn),
                MetadataHandlerParams {
                    disk_id: self.disk_id.read().clone(),
                    orig_volume: origvolume,
                    volume: path.volume,
                    file_path: path.path,
                    fi: file_info,
                    ..Default::default()
                },
            )
            .await
            .map(|_| ())
            .map_err(to_storage_err)
    }

pub(crate) async fn update_metadata(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, options: UpdateMetadataOpts) -> Result<()> {
        let ctx: Ctx = ctx.clone();
        let (ctx, _cancel) = context_with_timeout(&ctx, self.host.drive_max_timeout());

        STORAGE_UPDATE_METADATA_RPC
            .call(
                ctx,
                Some(&*self.grid_conn),
                MetadataHandlerParams {
                    disk_id: self.disk_id.read().clone(),
                    volume: path.volume,
                    file_path: path.path,
                    update_opts: options,
                    fi: file_info,
                    ..Default::default()
                },
            )
            .await
            .map(|_| ())
            .map_err(to_storage_err)
    }

pub async fn delete_version(&self, ctx: &Ctx, path: StoragePath, file_info: FileInfo, del: DeleteVersionOpts) -> Result<()> {
        let ctx: Ctx = ctx.clone();
        let (ctx, _cancel) = context_with_timeout(&ctx, self.host.drive_max_timeout());

        STORAGE_DELETE_VERSION_RPC
            .call(
                ctx,
                Some(&*self.grid_conn),
                DeleteVersionHandlerParams {
                    disk_id: self.disk_id.read().clone(),
                    volume: path.volume,
                    file_path: path.path,
                    force_del_marker: del.force_del_marker,
                    fi: file_info,
                    opts: del.opts,
                },
            )
            .await
            .map(|_| ())
            .map_err(to_storage_err)
    }
}

impl StorageRESTClient {
// WriteAll - write all data to a file.
    pub async fn write_all(&self, ctx: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        let ctx: Ctx = ctx.clone();
        let (ctx, _cancel) = context_with_timeout(&ctx, self.host.drive_max_timeout());

        STORAGE_WRITE_ALL_RPC
            .call(
                ctx,
                Some(&*self.grid_conn),
                WriteAllHandlerParams {
                    disk_id: self.disk_id.read().clone(),
                    volume: volume,
                    file_path: path,
                    buf: bytes,
                },
            )
            .await
            .map(|_| ())
            .map_err(to_storage_err)
    }

// CheckParts - stat all file parts.
    pub(crate) async fn check_parts(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        let ctx: Ctx = ctx.clone();
        let response: Arc<Mutex<Option<Box<CheckPartsResp>>>> = Arc::new(Mutex::new(None));
        let parameters = CheckPartsHandlerParams { disk_id: self.disk_id.read().clone(), volume: volume, file_path: path, fi: file_info };
        let mut state = match STORAGE_CHECK_PARTS_RPC.call(ctx, Some(&*self.grid_conn), parameters).await {
            Err(error) => return Err(to_storage_err(error)),
            Ok(state) => state,
        };
        let resp2 = response.clone();
        let result = state
            .results(move |response: CheckPartsResp| -> Result<()> {
                *resp2.lock() = Some(Box::new(response));
                Ok(())
            })
            .await;
        match result {
            Err(error) => Err(to_storage_err(error)),
            Ok(()) => Ok(response.lock().take().unwrap_or_default()),
        }
    }

// RenameData - rename source path to destination path atomically, metadata and data file.
    pub async fn rename_data(&self, ctx: &Ctx, mv: RenameMove, file_info: FileInfo, options: RenameOptions) -> Result<RenameDataResp> {
        let ctx: Ctx = ctx.clone();
        let has_data = file_info.data.is_some();
        let parameters = RenameDataHandlerParams {
            disk_id: self.disk_id.read().clone(),
            src_volume: mv.src.volume,
            src_path: mv.src.path,
            dst_path: mv.dst.path,
            dst_volume: mv.dst.volume,
            fi: file_info,
            opts: options,
        };
        let response = if !has_data {
            STORAGE_RENAME_DATA_RPC.call(ctx, Some(&*self.grid_conn), parameters).await
        } else {
            STORAGE_RENAME_DATA_INLINE_RPC
                .call(ctx, Some(&*self.grid_conn), RenameDataInlineHandlerParams { rename_data_handler_params: parameters })
                .await
        };
        let response = match response {
            Err(error) => return Err(to_storage_err(error)),
            Ok(value) => value,
        };

        let res = response.clone();
        STORAGE_RENAME_DATA_RPC.put_response(response); // defer
        Ok(res)
    }
}
