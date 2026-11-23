use s3lite_types::cmd::{
    CheckPartsHandlerParams, CheckPartsResp, DeleteVersionHandlerParams,
    FileInfo, MetadataHandlerParams, RenameDataHandlerParams,
    RenameDataInlineHandlerParams, RenameDataResp, RenameOptions, UpdateMetadataOpts, WriteAllHandlerParams,
};
use std::sync::Arc;
use crate::prelude::Result;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, RenameMove, StoragePath,
};
use crate::cmd::storage_rest_client::constants::{STORAGE_CHECK_PARTS_RPC, STORAGE_DELETE_VERSION_RPC, STORAGE_RENAME_DATA_INLINE_RPC, STORAGE_RENAME_DATA_RPC, STORAGE_UPDATE_METADATA_RPC, STORAGE_WRITE_ALL_RPC, STORAGE_WRITE_METADATA_RPC};
use crate::cmd::storage_rest_client::restore_msgp::{context_with_timeout, to_storage_err};
use crate::cmd::storage_rest_client::StorageRESTClient;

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
