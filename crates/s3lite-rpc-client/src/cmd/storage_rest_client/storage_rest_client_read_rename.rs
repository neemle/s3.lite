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
use crate::cmd::storage_rest_client::constants::STORAGE_RENAME_FILE_RPC;
use crate::cmd::storage_rest_client::restore_msgp::{context_with_timeout, msgp_decode, msgp_new_reader, to_storage_err, wait_for_http_response};
use crate::cmd::storage_rest_client::storage_erase::{decode_stat_infos, write_frames};
use crate::cmd::storage_rest_client::storage_rest_client::StorageRESTClient;
use crate::cmd::storage_rest_client::rest_req::RestReq;
use crate::cmd::storage_rest_client::values::Values;

impl StorageRESTClient {
// ReadParts - reads various part.N.meta paths from a drive remotely and returns object part info for each of those part.N.meta if found
    pub async fn read_parts(&self, ctx: &Ctx, volume: String, part_meta_paths: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        let ctx: Ctx = ctx.clone();
        let mut values = Values::new();
        values.set(STORAGE_REST_VOLUME, &volume);

        let rp = ReadPartsReq { paths: part_meta_paths };
        let buffer = rp.marshal_msg(Vec::new())?; // rp.MarshalMsg(nil)

        let request = RestReq::with_body(values, rest::RequestBody::Buffer(::bytes::Bytes::from(buffer)), -1);
        let resp_body = self.call(&ctx, STORAGE_REST_METHOD_READ_PARTS, request).await?;

        let mut resp_reader = match wait_for_http_response(Box::new(resp_body)).await {
            Err(error) => return Err(to_storage_err(error)),
            Ok(value) => value,
        };

        let mut reader = msgp_new_reader(&mut resp_reader).await?;

        let read_parts_resp: ReadPartsResp = match msgp_decode(&mut reader) {
            // readPartsResp.DecodeMsg(rd)
            Err(error) => return Err(to_storage_err(error.into())),
            Ok(value) => value,
        };

        Ok(read_parts_resp.infos)
    }
}

impl StorageRESTClient {
// RenameFile - renames a file.
    pub(crate) async fn rename_file(&self, ctx: &Ctx, mv: RenameMove) -> Result<()> {
        let ctx: Ctx = ctx.clone();
        let (ctx, _cancel) = context_with_timeout(&ctx, self.host.drive_max_timeout());

        STORAGE_RENAME_FILE_RPC
            .call(
                ctx,
                Some(&*self.grid_conn),
                RenameFileHandlerParams {
                    disk_id: self.disk_id.read().clone(),
                    src_volume: mv.src.volume,
                    src_file_path: mv.src.path,
                    dst_volume: mv.dst.volume,
                    dst_file_path: mv.dst.path,
                },
            )
            .await
            .map(|_| ())
            .map_err(to_storage_err)
    }

pub(crate) async fn verify_file(&self, ctx: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        let ctx: Ctx = ctx.clone();
        let mut values = Values::new();
        values.set(STORAGE_REST_VOLUME, &volume);
        values.set(STORAGE_REST_FILE_PATH, &path);

        let reader: Vec<u8> = file_info.marshal_msg(Vec::new())?; // msgp.Encode(&reader, &fi)

        let request = RestReq::with_body(values, rest::RequestBody::Buffer(::bytes::Bytes::from(reader)), -1);
        let resp_body = self.call(&ctx, STORAGE_REST_METHOD_VERIFY_FILE, request).await?;

        let mut resp_reader = match wait_for_http_response(Box::new(resp_body)).await {
            Err(error) => return Err(to_storage_err(error)),
            Ok(value) => value,
        };

        let mut dec = msgp_new_reader(&mut resp_reader).await?;

        let verify_resp: CheckPartsResp = match msgp_decode(&mut dec) {
            // verifyResp.DecodeMsg(dec)
            Err(error) => return Err(to_storage_err(error.into())),
            Ok(value) => value,
        };

        Ok(Box::new(verify_resp))
    }

pub(crate) async fn delete_bulk(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        let ctx: Ctx = ctx.clone();
        let mut values = Values::new();
        values.set(STORAGE_REST_VOLUME, &volume);

        let request = DeleteBulkReq { paths: paths };
        let body = request.marshal_msg(Vec::new())?; // req.MarshalMsg(nil)

        let blen = body.len() as i64;
        let request = RestReq::with_body(values, rest::RequestBody::Buffer(::bytes::Bytes::from(body)), blen);
        let resp_body = self.call(&ctx, STORAGE_REST_METHOD_DELETE_BULK, request).await?;

        match wait_for_http_response(Box::new(resp_body)).await {
            Ok(_) => Ok(()),
            Err(error) => Err(to_storage_err(error)),
        }
    }

pub(crate) async fn stat_info_file(&self, ctx: &Ctx, volume: String, path: String, glob: bool) -> Result<Vec<StatInfo>> {
        let ctx: Ctx = ctx.clone();
        let mut values = Values::new();
        values.set(STORAGE_REST_VOLUME, &volume);
        values.set(STORAGE_REST_FILE_PATH, &path);
        values.set(STORAGE_REST_GLOB, &glob.to_string());
        let resp_body = self.call(&ctx, STORAGE_REST_METHOD_STAT_INFO_FILE, RestReq::query(values)).await?;
        let mut resp_reader = match wait_for_http_response(Box::new(resp_body)).await {
            Err(error) => return Err(to_storage_err(error)),
            Ok(value) => value,
        };
        let mut reader = msgp_new_reader(&mut resp_reader).await?;
        let stat = decode_stat_infos(&mut reader);
        stat.map_err(to_storage_err)
    }

// CleanAbandonedData will read metadata of the object on disk
    // and delete any data directories and inline data that isn't referenced in metadata.
    pub(crate) async fn clean_abandoned_data(&self, ctx: &Ctx, volume: String, path: String) -> Result<()> {
        let ctx: Ctx = ctx.clone();
        let mut values = Values::new();
        values.set(STORAGE_REST_VOLUME, &volume);
        values.set(STORAGE_REST_FILE_PATH, &path);
        let resp_body = self.call(&ctx, STORAGE_REST_METHOD_CLEAN_ABANDONED, RestReq::query(values)).await?;
        match wait_for_http_response(Box::new(resp_body)).await {
            Ok(_) => Ok(()),
            Err(error) => Err(to_storage_err(error)),
        }
    }

// Close - marks the client as closed.
    pub fn close(&self) -> Result<()> {
        self.rest_client.close();
        Ok(())
    }
}

impl StorageRESTClient {
// WalkDir will traverse a directory and return all entries found.
    // On success a meta cache stream will be returned, that should be closed when done.
    pub async fn walk_dir(&self, ctx: &Ctx, options: WalkDirOptions, wr: Box<dyn tokio::io::AsyncWrite + Unpin + Send>) -> Result<()> {
        let client = self;
        let mut options = options;
        // Ensure remote has the same disk ID.
        options.disk_id = client.disk_id.read().clone();
        let bytes = options.marshal_msg(Vec::new()).map_err(to_storage_err)?;

        let mut state = client.grid_conn.new_stream(ctx.clone(), grid::HANDLER_WALK_DIR, &bytes).await.map_err(to_storage_err)?;
        let mut wr = wr;
        // Results takes a sync callback: forward frames through a channel to the async writer.
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let results_fut = async {
            let result = state.results(|inb: Vec<u8>| sender.send(inb).map_err(|error| anyhow::Error::msg(error.to_string()))).await;
            drop(sender);
            result
        };
        let (result, wres) = tokio::join!(results_fut, write_frames(&mut receiver, &mut wr));
        let result = match (result, wres) {
            (Ok(()), Err(error)) => Err(error),
            (result, _) => result,
        };
        result.map_err(to_storage_err)
    }
}
