use crate::cmd::*;
use crate::prelude::*;
use crate::internal::jwt as xjwt;
use crate::pkg::net as xnet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;
use crate::internal::{config, grid, logger};
use crate::admin_types;
use std::pin::Pin;
use std::task::Poll;
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio_util::sync::CancellationToken;
use std::collections::HashMap;
use futures::future::{BoxFuture, FutureExt};
use crate::cmd::rest_kit::{RestReq, StorageErr, bytes_reply, empty_reply, keepalive_response, named};
use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use chrono::{TimeZone, Utc};
use futures::TryStreamExt;
use http::{Method, StatusCode};
use crate::cmd::storage_rest_server::storage_rest_server::StorageRESTServer;

impl StorageRESTServer {
// CheckPartsHandler - check if a file parts exists.
    pub(crate) async fn check_parts_handler(&self, ctx: Ctx, params: Box<CheckPartsHandlerParams>, out: mpsc::Sender<Box<CheckPartsResp>>) -> Option<grid::RemoteErr> {
        let Some(storage) = self.storage_with_id(&params.disk_id) else {
            return grid::new_remote_err(Some(&anyhow::Error::from(StorageError::DiskNotFound)));
        };
        let response = match storage.check_parts(&ctx, params.volume.clone(), params.file_path.clone(), params.fi.clone()).await {
            Err(err) => return grid::new_remote_err(Some(&err)),
            Ok(response) => response,
        };
        let _ = out.send(response).await;
        grid::new_remote_err(None)
    }

pub(crate) async fn write_all_handler(&self, params: Box<WriteAllHandlerParams>) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&params.disk_id) else {
            return grid::new_np_err(Some(&anyhow::Error::from(StorageError::DiskNotFound)));
        };
        grid::new_np_err(storage.write_all(&Ctx::default(), params.volume.clone(), params.file_path.clone(), params.buf.clone()).await.as_ref().err())
    }

// ReadAllHandler - read all the contents of a file.
    pub(crate) async fn read_all_handler(&self, params: Box<ReadAllHandlerParams>) -> (Option<Box<grid::Bytes>>, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&params.disk_id) else {
            return (None, grid::new_remote_err(Some(&anyhow::Error::from(StorageError::DiskNotFound))));
        };
        match storage.read_all(&Ctx::default(), params.volume.clone(), params.file_path.clone()).await {
            Ok(buffer) => (Some(Box::new(grid::new_bytes_with(buffer))), grid::new_remote_err(None)),
            Err(err) => (Some(Box::new(grid::new_bytes_with(Vec::new()))), grid::new_remote_err(Some(&err))),
        }
    }

// ReadXLHandlerWS - read xl.meta for an object at path.
    pub(crate) async fn read_xl_handler_ws(&self, parameters: Box<grid::MSS>) -> (Option<Box<RawFileInfo>>, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&parameters.get_value(STORAGE_REST_DISK_ID)) else {
            return (None, grid::new_remote_err(Some(&anyhow::Error::from(StorageError::DiskNotFound))));
        };

        let volume = parameters.get_value(STORAGE_REST_VOLUME);
        let file_path = parameters.get_value(STORAGE_REST_FILE_PATH);
        match storage.read_xl(&Ctx::default(), volume, file_path, false).await {
            Err(err) => (None, grid::new_remote_err(Some(&err))),
            Ok(raw_file_info) => (Some(Box::new(raw_file_info)), None),
        }
    }

// ListDirHandler - list a directory.
    pub(crate) async fn list_dir_handler(&self, ctx: Ctx, parameters: Box<grid::MSS>, out: mpsc::Sender<Box<ListDirResult>>) -> Option<grid::RemoteErr> {
        let Some(storage) = self.storage_with_id(&parameters.get_value(STORAGE_REST_DISK_ID)) else {
            return grid::new_remote_err(Some(&anyhow::Error::from(StorageError::DiskNotFound)));
        };
        let directory = StoragePath::new(parameters.get_value(STORAGE_REST_VOLUME), parameters.get_value(STORAGE_REST_DIR_PATH));
        let origvolume = parameters.get_value(STORAGE_REST_ORIG_VOLUME);
        let count: isize = match parameters.get_value(STORAGE_REST_COUNT).parse::<isize>() {
            Err(err) => return grid::new_remote_err(Some(&anyhow::Error::from(err))),
            Ok(count) => count,
        };

        let entries = match storage.list_dir(&ctx, origvolume, directory, count).await {
            Err(err) => return grid::new_remote_err(Some(&err)),
            Ok(entries) => entries,
        };
        let _ = out.send(Box::new(ListDirResult { entries: entries })).await;
        None
    }

// DeleteFileHandler - delete a file.
    pub(crate) async fn delete_file_handler(&self, params: Box<DeleteFileHandlerParams>) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&params.disk_id) else {
            return grid::new_np_err(Some(&anyhow::Error::from(StorageError::DiskNotFound)));
        };
        grid::new_np_err(storage.delete(&Ctx::default(), params.volume.clone(), params.file_path.clone(), params.opts.clone()).await.as_ref().err())
    }

// RenameDataHandler - renames a meta object and data dir to destination.
    pub(crate) async fn rename_data_handler(&self, params: &RenameDataHandlerParams) -> (Option<Box<RenameDataResp>>, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&params.disk_id) else {
            return (None, grid::new_remote_err(Some(&anyhow::Error::from(StorageError::DiskNotFound))));
        };
        let rename = RenameMove { src: StoragePath::new(params.src_volume.clone(), params.src_path.clone()), dst: StoragePath::new(params.dst_volume.clone(), params.dst_path.clone()) };
        let response = storage.rename_data(&Ctx::default(), rename, params.fi.clone(), params.opts.clone()).await;
        match response {
            Ok(response) => (Some(Box::new(response)), grid::new_remote_err(None)),
            Err(err) => (Some(Box::new(RenameDataResp::default())), grid::new_remote_err(Some(&err))),
        }
    }

// RenameDataInlineHandler - renames a meta object and data dir to destination.
    pub(crate) async fn rename_data_inline_handler(&self, mut params: Box<RenameDataInlineHandlerParams>) -> (Option<Box<RenameDataResp>>, Option<grid::RemoteErr>) {
        let result = self.rename_data_handler(&params.rename_data_handler_params).await;
        params.recycle(); // defer p.Recycle()
        result
    }

// RenameFileHandler - rename a file from source to destination
    pub(crate) async fn rename_file_handler(&self, params: Box<RenameFileHandlerParams>) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&params.disk_id) else {
            return grid::new_np_err(Some(&anyhow::Error::from(StorageError::DiskNotFound)));
        };
        let rename = RenameMove { src: StoragePath::new(params.src_volume.clone(), params.src_file_path.clone()), dst: StoragePath::new(params.dst_volume.clone(), params.dst_file_path.clone()) };
        grid::new_np_err(storage.rename_file(&Ctx::default(), rename).await.as_ref().err())
    }
}

impl StorageRESTServer {
// RenamePartHandler - rename a multipart part from source to destination
    pub(crate) async fn rename_part_handler(&self, params: Box<RenamePartHandlerParams>) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&params.disk_id) else {
            return grid::new_np_err(Some(&anyhow::Error::new(StorageError::DiskNotFound)));
        };
        let rename = RenameMove { src: StoragePath::new(params.src_volume.clone(), params.src_file_path.clone()), dst: StoragePath::new(params.dst_volume.clone(), params.dst_file_path.clone()) };
        let result = storage.rename_part(&Ctx::default(), rename, params.meta.clone(), params.skip_parent.clone()).await.err();
        grid::new_np_err(result.as_ref())
    }
}
