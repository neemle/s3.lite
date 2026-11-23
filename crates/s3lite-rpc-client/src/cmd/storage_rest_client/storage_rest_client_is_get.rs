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
use crate::cmd::storage_rest_client::constants::{STORAGE_DISK_INFO_RPC, STORAGE_NS_SCANNER_RPC, STORAGE_STAT_VOL_RPC};
use crate::cmd::storage_rest_client::storage_resp_body::StorageRespBody;
use crate::cmd::storage_rest_client::sync_req_body::SyncReqBody;
use crate::cmd::storage_rest_client::restore_msgp::{context_with_timeout, forward_scanner_resp, to_storage_err, wait_for_http_response};
use crate::cmd::storage_rest_client::storage_erase::erase_reader_lifetime;
use crate::cmd::storage_rest_client::storage_rest_client::StorageRESTClient;
use crate::cmd::storage_rest_client::rest_req::RestReq;
use crate::cmd::storage_rest_client::values::Values;

impl StorageRESTClient {
// Retrieve location indexes.
    pub fn get_disk_loc(&self) -> (isize, isize, isize) {
        (self.endpoint.pool_idx as isize, self.endpoint.set_idx as isize, self.endpoint.disk_idx as isize)
    }

// Wrapper to restClient.CallWithHTTPMethod to handle network errors, in case of network error the connection is
    // disconnected and a healthcheck routine gets invoked that would reconnect.
    pub(super) async fn rest_call(&self, ctx: &Ctx, http_method: &str, rpc_method: &str, request: RestReq) -> Result<StorageRespBody> {
        let mut values = request.values;
        values.set(STORAGE_REST_DISK_ID, &self.disk_id.read().clone());
        match self.rest_client.call_with_http_method(&ctx.to_token(), http_method, rest::RestCall::new(rpc_method, &values.0).with_body(request.body, request.length)).await {
            Err(error) => Err(to_storage_err(error)),
            Ok(resp_body) => Ok(StorageRespBody(resp_body)),
        }
    }

// Wrapper to restClient.CallWithMethod to handle network errors, in case of network error the connection is disconnected
    // and a healthcheck routine gets invoked that would reconnect.
    pub(crate) async fn call_get(&self, ctx: &Ctx, rpc_method: &str, request: RestReq) -> Result<StorageRespBody> {
        self.rest_call(ctx, "GET", rpc_method, request).await
    }

// Wrapper to restClient.Call to handle network errors, in case of network error the connection is disconnected
    // and a healthcheck routine gets invoked that would reconnect.
    pub(crate) async fn call(&self, ctx: &Ctx, rpc_method: &str, request: RestReq) -> Result<StorageRespBody> {
        self.rest_call(ctx, "POST", rpc_method, request).await
    }

// Stringer provides a canonicalized representation of network device.
    pub fn string(&self) -> String {
        self.endpoint.string()
    }

// IsOnline - returns whether client failed to connect or not.
    pub fn is_online(&self) -> bool {
        self.rest_client.is_online() || self.is_online_ws()
    }

// IsOnlineWS - returns whether websocket client failed to connect or not.
    pub fn is_online_ws(&self) -> bool {
        self.grid_conn.state() == grid::STATE_CONNECTED
    }

// LastConn - returns when the disk is seen to be connected the last time
    pub fn last_conn(&self) -> Timestamp {
        Timestamp(DateTime::<Utc>::from(self.rest_client.last_conn()))
    }

pub fn is_local(&self) -> bool {
        false
    }

pub fn hostname(&self) -> String {
        self.endpoint.host.clone()
    }

pub fn endpoint(&self) -> Endpoint {
        self.endpoint.clone()
    }

pub fn healing(&self) -> Option<HealingTracker> {
        // This call is not implemented for remote client on purpose.
        // healing tracker is always for local disks.
        None
    }

pub async fn ns_scanner(&self, ctx: &Ctx, cache: DataUsageCache, opts: NSScannerOpts) -> Result<DataUsageCache> {
        // defer xioutil.SafeClose(updates) -- sender dropped on return
        let options = NsScannerOptions {
            disk_id: self.disk_id.read().clone(),
            scan_mode: opts.scan_mode.0 as isize,
            cache: Some(Box::new(cache.clone())),
        };
        let mut state = match STORAGE_NS_SCANNER_RPC.call(ctx.clone(), Some(&*self.grid_conn), options).await {
            Err(error) => return Err(to_storage_err(error)),
            Ok(state) => state,
        };
        let fin: Arc<Mutex<Option<Box<DataUsageCache>>>> = Arc::new(Mutex::new(None));
        let (fin2, ctx2, updates2) = (fin.clone(), ctx.clone(), opts.updates.clone());
        let result = state
            .results_async(move |response: NsScannerResp| {
                let (updates2, ctx2, fin2) = (updates2.clone(), ctx2.clone(), fin2.clone());
                async move { forward_scanner_resp(response, &ctx2, &updates2, &fin2).await }
            })
            .await;
        if let Err(error) = result {
            return Err(to_storage_err(error));
        }
        let fin = fin.lock().take();
        match fin {
            None => Err(anyhow::anyhow!("no final cache")),
            Some(f) => Ok(*f),
        }
    }

pub fn get_disk_id(&self) -> Result<String> {
        if !self.is_online_ws() {
            // make sure to check if the disk is offline, since the underlying
            // value is cached we should attempt to invalidate it if such calls
            // were attempted. This can lead to false success under certain conditions
            // - this change attempts to avoid stale information if the underlying
            // transport is already down.
            return Err(StorageError::DiskNotFound.into());
        }

        // This call should never be over the network, this is always
        // a cached value - caller should make sure to use this
        // function on a fresh disk or make sure to look at the error
        // from a different networked call to validate the GetDiskID()
        Ok(self.disk_id.read().clone())
    }

pub fn set_disk_id(&self, id: impl Into<String>) {
    let id: String = id.into();
        *self.disk_id.write() = id;
    }

// One DiskInfo grid call; the error the drive reports in the answer is an error of the call.
    pub(super) async fn disk_info_rpc(grid_conn: &grid::Subroute, ctx: Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        let info = match STORAGE_DISK_INFO_RPC.call(ctx, Some(grid_conn), options).await {
            Err(err) => return Err(to_storage_err(err)),
            Ok(i) => i,
        };
        if info.error != "" {
            return Err(to_storage_err(anyhow::anyhow!("{}", info.error)));
        }
        Ok(info)
    }

pub async fn disk_info(&self, ctx: &Ctx, mut options: DiskInfoOptions) -> Result<DiskInfo> {
        let ctx: Ctx = ctx.clone();
        if !self.is_online_ws() {
            // make sure to check if the disk is offline, since the underlying
            // value is cached we should attempt to invalidate it if such calls
            // were attempted. This can lead to false success under certain conditions
            // - this change attempts to avoid stale information if the underlying
            // transport is already down.
            return Err(StorageError::DiskNotFound.into());
        }

        // if 'NoOp' we do not cache the value.
        if options.no_op {
            let (ctx, _cancel) = context_with_timeout(&ctx, Duration::from_secs(5));

            options.disk_id = self.disk_id.read().clone();
            return Self::disk_info_rpc(&self.grid_conn, ctx, options).await;
        } // In all other cases cache the value upto 1sec.

        let grid_conn = self.grid_conn.clone();
        let disk_id = self.disk_id.clone();
        self.disk_info_cache.init_once_async(
            Duration::from_secs(1),
            cachevalue::Opts::default(),
            Arc::new(move || -> futures::future::BoxFuture<'static, Result<DiskInfo>> {
                let grid_conn = grid_conn.clone();
                let disk_id = disk_id.clone();
                // the cachevalue update fn is async: the grid call is awaited by GetAsync.
                Box::pin(async move {
                    let (ctx, _cancel) = context_with_timeout(&Ctx::background(), Duration::from_secs(5));

                    let nopts = DiskInfoOptions { disk_id: disk_id.read().clone(), metrics: true, ..Default::default() };
                    Self::disk_info_rpc(&grid_conn, ctx, nopts).await
                })
            }),
        );

        self.disk_info_cache.get_async().await
    }

// MakeVolBulk - create multiple volumes in a bulk operation.
    pub async fn make_vol_bulk(&self, ctx: &Ctx, _volumes: Vec<String>) -> Result<()> {
        let _ctx: Ctx = ctx.clone();
        Err(RequestError::InvalidArgument.into())
    }

// MakeVol - create a volume on a remote disk.
    pub async fn make_vol(&self, ctx: &Ctx, _volume: String) -> Result<()> {
        let _ctx: Ctx = ctx.clone();
        Err(RequestError::InvalidArgument.into())
    }

// ListVols - List all volumes on a remote disk.
    pub async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        let _ctx: Ctx = ctx.clone();
        Err(RequestError::InvalidArgument.into())
    }

// StatVol - get volume info over the network.
    pub async fn stat_vol(&self, ctx: &Ctx, volume: String) -> Result<VolInfo> {
        let ctx: Ctx = ctx.clone();
        let response = match STORAGE_STAT_VOL_RPC
            .call(
                ctx,
                Some(&*self.grid_conn),
                grid::new_mss_with(HashMap::from([
                    (STORAGE_REST_DISK_ID.to_string(), self.disk_id.read().clone()),
                    (STORAGE_REST_VOLUME.to_string(), volume),
                ])),
            )
            .await
        {
            Err(error) => return Err(to_storage_err(error)),
            Ok(response) => response,
        };
        let vol = response.clone();
        // Performs shallow copy, so we can reuse.
        STORAGE_STAT_VOL_RPC.put_response(response);
        Ok(vol)
    }

// DeleteVol - Deletes a volume over the network.
    pub async fn delete_vol(&self, ctx: &Ctx, _volume: String, _force_delete: bool) -> Result<()> {
        let _ctx: Ctx = ctx.clone();
        Err(RequestError::InvalidArgument.into())
    }

// AppendFile - append to a file.
    pub async fn append_file(&self, ctx: &Ctx, volume: String, path: String, buffer: Vec<u8>) -> Result<()> {
        let ctx: Ctx = ctx.clone();
        let mut values = Values::new();
        values.set(STORAGE_REST_VOLUME, &volume);
        values.set(STORAGE_REST_FILE_PATH, &path);
        let resp_body = self.call(&ctx, STORAGE_REST_METHOD_APPEND_FILE, RestReq::with_body(values, rest::RequestBody::Buffer(::bytes::Bytes::from(buffer)), -1)).await?;
        resp_body.drain();
        Ok(())
    }

pub async fn create_file(&self, ctx: &Ctx, origvolume: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        let ctx: Ctx = ctx.clone();
        let mut values = Values::new();
        values.set(STORAGE_REST_VOLUME, &path.volume);
        values.set(STORAGE_REST_FILE_PATH, &path.path);
        values.set(STORAGE_REST_LENGTH, &(source.size as isize).to_string());
        values.set(STORAGE_REST_ORIG_VOLUME, &origvolume);

        let body = rest::RequestBody::Reader(Box::new(SyncReqBody(erase_reader_lifetime(source.reader))));
        let resp_body = self.call(&ctx, STORAGE_REST_METHOD_CREATE_FILE, RestReq::with_body(values, body, source.size)).await?;
        // waitForHTTPResponse consumes the body (drain handled there).
        match wait_for_http_response(Box::new(resp_body)).await {
            Ok(_) => Ok(()),
            Err(error) => Err(to_storage_err(error)),
        }
    }
}
