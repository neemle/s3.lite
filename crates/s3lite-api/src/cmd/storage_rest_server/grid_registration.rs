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
use crate::cmd::storage_rest_server::validate_storage::grid_single;

/// Registers the grid calls of one local drive's server.
pub(super) struct GridRegistration<'a> {
    pub(super) manager: &'a grid::Manager,
    pub(super) server: Arc<StorageRESTServer>,
}

impl GridRegistration<'_> {
pub(super) fn register_all(&self) {
        self.register_file_calls();
        self.register_metadata_calls();
        self.register_scan_calls();
    }

fn subroute(&self) -> [&str; 1] {
        [self.server.endpoint.path.as_str()]
    }

fn registered(result: Result<()>) {
        logger::fatal_if(result, "unable to register handler", &[]);
    }

fn register_file_calls(&self) {
        let (manager, subroute) = (self.manager, self.subroute());
        Self::registered(STORAGE_LIST_DIR_RPC.register(manager, streaming_handler!(self.server, list_dir_handler), &subroute));
        Self::registered(STORAGE_READ_ALL_RPC.register_handler(manager, unary_handler!(self.server, read_all_handler), &subroute));
        Self::registered(STORAGE_WRITE_ALL_RPC.register_handler(manager, unary_handler!(self.server, write_all_handler), &subroute));
        Self::registered(STORAGE_RENAME_FILE_RPC.register_handler(manager, unary_handler!(self.server, rename_file_handler), &subroute));
        Self::registered(STORAGE_RENAME_PART_RPC.register_handler(manager, unary_handler!(self.server, rename_part_handler), &subroute));
        Self::registered(STORAGE_RENAME_DATA_RPC.register_handler(manager, self.rename_data_adapter(), &subroute));
        Self::registered(STORAGE_RENAME_DATA_INLINE_RPC.register_handler(manager, unary_handler!(self.server, rename_data_inline_handler), &subroute));
        Self::registered(STORAGE_DELETE_FILE_RPC.register_handler(manager, unary_handler!(self.server, delete_file_handler), &subroute));
        Self::registered(STORAGE_CHECK_PARTS_RPC.register(manager, streaming_handler!(self.server, check_parts_handler), &subroute));
    }

fn register_metadata_calls(&self) {
        let (manager, subroute) = (self.manager, self.subroute());
        Self::registered(STORAGE_READ_VERSION_RPC.register_handler(manager, unary_handler!(self.server, read_version_handler_ws), &subroute));
        Self::registered(STORAGE_WRITE_METADATA_RPC.register_handler(manager, unary_handler!(self.server, write_metadata_handler), &subroute));
        Self::registered(STORAGE_UPDATE_METADATA_RPC.register_handler(manager, unary_handler!(self.server, update_metadata_handler), &subroute));
        Self::registered(STORAGE_DELETE_VERSION_RPC.register_handler(manager, unary_handler!(self.server, delete_version_handler), &subroute));
        Self::registered(STORAGE_READ_XLRPC.register_handler(manager, unary_handler!(self.server, read_xl_handler_ws), &subroute));
    }

fn register_scan_calls(&self) {
        let (manager, subroute) = (self.manager, self.subroute());
        Self::registered(STORAGE_NS_SCANNER_RPC.register(manager, streaming_handler!(self.server, ns_scanner_handler), &subroute));
        Self::registered(STORAGE_DISK_INFO_RPC.register_handler(manager, unary_handler!(self.server, disk_info_handler), &subroute));
        Self::registered(STORAGE_STAT_VOL_RPC.register_handler(manager, unary_handler!(self.server, stat_vol_handler), &subroute));
        Self::registered(self.manager.register_streaming_handler(grid::HANDLER_WALK_DIR, self.walk_dir_handler()));
    }

/// The rename of data takes its parameters by reference, unlike the other unary calls.
    fn rename_data_adapter(&self) -> Arc<dyn Fn(&mut RenameDataHandlerParams) -> (RenameDataResp, Option<grid::RemoteErr>) + Send + Sync> {
        let server = self.server.clone();
        grid_single(move |params: Box<RenameDataHandlerParams>| -> BoxFuture<'static, _> {
            let server = server.clone();
            Box::pin(async move { server.rename_data_handler(&params).await })
        })
    }

fn walk_dir_handler(&self) -> grid::StreamHandler {
        let server = self.server.clone();
        grid::StreamHandler {
            subroute: self.server.endpoint.path.clone(),
            handle: Arc::new(move |ctx, payload, out| -> BoxFuture<'static, _> {
                let server = server.clone();
                Box::pin(async move { server.walk_dir_handler(ctx, payload, out).await })
            }),
            out_capacity: 1,
        }
    }
}
