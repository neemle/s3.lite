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
use crate::cmd::storage_rest_server::validate_storage::strconv_parse_bool;

// To abstract a disk over network.
#[derive(Clone)]
pub(crate) struct StorageRESTServer {
    pub endpoint: Endpoint,
    // the drives of this node (the drive of `endpoint` is looked up per request: it may come up later)
    pub drives: Arc<LocalDrives>,
    // the prefix of internal metadata keys on the wire (S3LITE_INTERNAL_META_PREFIX)
    pub meta: s3lite_kernel::domain::kernel::metaprefix::MetaPrefix,
    // the process state the requests are authenticated against (the root credentials)
    pub app: &'static AppState,
}

// The typed handler definitions (storage*RPC) live in s3lite-rpc-client (cmd::storage_rest_client::part_00_handlers).


impl StorageRESTServer {
pub(crate) fn get_storage(&self) -> Option<GuardedStorage> {
        let state = get_storage_via_endpoint(&self.drives, &self.endpoint);
        let state = match state {
            None => {
                // Must stay an untyped nil. IsAuthValid and checkID compare the result
                // against nil before authenticating, and a nil interface wrapped in a
                // value struct does not compare equal to nil - that would turn an
                // unauthenticated request against a drive that has not come up yet
                // into a nil dereference.
                return None;
            }
            Some(state) => state,
        };
        // Reject traversal in paths carried by request bodies and grid RPC frames,
        // neither of which the global HTTP middleware can see. See guardedStorage.
        Some(GuardedStorage { storage_api: state, meta: self.meta })
    }
}

impl StorageRESTServer {
// checkID - the storage of the drive when the disk-id in the request corresponds to the underlying disk. The storage
    // is read once: the drive may go away between a check and the call that follows it.
    pub(crate) fn storage_with_id(&self, want_id: &str) -> Option<GuardedStorage> {
        let storage = self.get_storage()?;
        if want_id == "" {
            // Request sent empty disk-id, we allow the request
            // as the peer might be coming up and trying to read format.json
            // or create format.json
            return Some(storage);
        }
        (storage.get_disk_id().ok()? == want_id).then_some(storage)
    }

// DiskInfoHandler - returns disk info.
    pub(crate) async fn disk_info_handler(&self, options: Box<DiskInfoOptions>) -> (Option<Box<DiskInfo>>, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&options.disk_id) else {
            return (None, grid::new_remote_err(Some(&anyhow::Error::from(StorageError::DiskNotFound))));
        };
        let info = match storage.disk_info(&Ctx::default(), *options).await {
            Ok(info) => info,
            Err(err) => {
                let mut info = DiskInfo::default();
                info.error = err.to_string();
                info
            }
        };
        (Some(Box::new(info)), None)
    }

pub(crate) async fn ns_scanner_handler(&self, ctx: Ctx, parameters: Box<NsScannerOptions>, out: mpsc::Sender<Box<NsScannerResp>>) -> Option<grid::RemoteErr> {
        let Some(storage) = self.storage_with_id(&parameters.disk_id) else {
            return grid::new_remote_err(Some(&anyhow::Error::from(StorageError::DiskNotFound)));
        };
        let Some(cache) = parameters.cache else {
            return grid::new_remote_err_string("NSScannerHandler: provided cache is nil");
        };
        let (updates, forwarder) = Self::forward_scan_updates(out.clone());
        let options = NSScannerOpts { updates: Some(updates), scan_mode: admin_types::HealScanMode(parameters.scan_mode as i32), should_sleep: Box::new(|| false) };
        let scanned = storage.ns_scanner(&ctx, *cache, options).await;
        let _ = forwarder.await;
        let usage = match scanned {
            Err(err) => return grid::new_remote_err(Some(&err)),
            Ok(usage) => usage,
        };
        // Send final response.
        let mut response = STORAGE_NS_SCANNER_RPC.new_response();
        response.final_ = Some(Box::new(usage));
        response.update = None;
        let _ = out.send(Box::new(response)).await;
        None
    }

/// Collects the updates of a scan and streams them to the caller before the full cache is sent.
    pub(super) fn forward_scan_updates(out: mpsc::Sender<Box<NsScannerResp>>) -> (mpsc::Sender<DataUsageEntry>, tokio::task::JoinHandle<()>) {
        let (updates, mut updates_rx) = mpsc::channel::<DataUsageEntry>(1);
        let forwarder = tokio::spawn(async move {
            while let Some(update) = updates_rx.recv().await {
                let mut response = STORAGE_NS_SCANNER_RPC.new_response();
                response.update = Some(Box::new(update));
                // Pooled responses may carry fields from a previous
                // scan, always clear the fields not being set.
                response.final_ = None;
                let _ = out.send(Box::new(response)).await;
            }
        });
        (updates, forwarder)
    }

// StatVolHandler - stat a volume.
    pub(crate) async fn stat_vol_handler(&self, parameters: Box<grid::MSS>) -> (Option<Box<VolInfo>>, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&parameters.get_value(STORAGE_REST_DISK_ID)) else {
            return (None, grid::new_remote_err(Some(&anyhow::Error::from(StorageError::DiskNotFound))));
        };
        match storage.stat_vol(&Ctx::default(), parameters.get_value(STORAGE_REST_VOLUME)).await {
            Err(err) => (None, grid::new_remote_err(Some(&err))),
            Ok(info) => (Some(Box::new(info)), None),
        }
    }

// DeleteVersionHandler delete updated metadata.
    pub(crate) async fn delete_version_handler(&self, params: Box<DeleteVersionHandlerParams>) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let no_payload = grid::NoPayload::default();
        let Some(storage) = self.storage_with_id(&params.disk_id) else {
            return (no_payload, grid::new_remote_err(Some(&anyhow::Error::from(StorageError::DiskNotFound))));
        };
        let target = StoragePath::new(params.volume.clone(), params.file_path.clone());
        let delete = DeleteVersionOpts { force_del_marker: params.force_del_marker, opts: params.opts.clone() };
        let result = storage.delete_version(&Ctx::default(), target, params.fi.clone(), delete).await;
        (no_payload, grid::new_remote_err(result.as_ref().err()))
    }

// ReadVersionHandlerWS read metadata of versionID
    pub(crate) async fn read_version_handler_ws(&self, parameters: Box<grid::MSS>) -> (Option<Box<FileInfo>>, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&parameters.get_value(STORAGE_REST_DISK_ID)) else {
            return (None, grid::new_remote_err(Some(&anyhow::Error::from(StorageError::DiskNotFound))));
        };
        let location = VersionLoc {
            origvolume: parameters.get_value(STORAGE_REST_ORIG_VOLUME),
            path: StoragePath::new(parameters.get_value(STORAGE_REST_VOLUME), parameters.get_value(STORAGE_REST_FILE_PATH)),
            version_id: parameters.get_value(STORAGE_REST_VERSION_ID),
        };
        let healing = match strconv_parse_bool(&parameters.get_value(STORAGE_REST_HEALING)) {
            Err(err) => return (None, grid::new_remote_err(Some(&err))),
            Ok(flag) => flag,
        };
        let incl_free_versions = match strconv_parse_bool(&parameters.get_value(STORAGE_REST_INCL_FREE_VERSIONS)) {
            Err(err) => return (None, grid::new_remote_err(Some(&err))),
            Ok(flag) => flag,
        };
        let options = ReadOptions { incl_free_versions, read_data: false, healing, ..Default::default() };
        let file_info = storage.read_version(&Ctx::default(), location, options).await;
        match file_info {
            Err(err) => (None, grid::new_remote_err(Some(&err))),
            Ok(file_info) => (Some(Box::new(file_info)), None),
        }
    }

// WriteMetadataHandler rpc handler to write new updated metadata.
    pub(crate) async fn write_metadata_handler(&self, params: Box<MetadataHandlerParams>) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&params.disk_id) else {
            return grid::new_np_err(Some(&anyhow::Error::from(StorageError::DiskNotFound)));
        };
        let target = StoragePath::new(params.volume.clone(), params.file_path.clone());
        let result = storage.write_metadata(&Ctx::default(), params.orig_volume.clone(), target, params.fi.clone()).await;
        (grid::NoPayload::default(), grid::new_remote_err(result.as_ref().err()))
    }

// UpdateMetadataHandler update new updated metadata.
    pub(crate) async fn update_metadata_handler(&self, params: Box<MetadataHandlerParams>) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let Some(storage) = self.storage_with_id(&params.disk_id) else {
            return grid::new_np_err(Some(&anyhow::Error::from(StorageError::DiskNotFound)));
        };
        let target = StoragePath::new(params.volume.clone(), params.file_path.clone());
        let result = storage.update_metadata(&Ctx::default(), target, params.fi.clone(), params.update_opts.clone()).await;
        grid::new_np_err(result.as_ref().err())
    }
}
