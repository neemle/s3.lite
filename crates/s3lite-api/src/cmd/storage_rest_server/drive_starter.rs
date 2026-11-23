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
use crate::cmd::storage_rest_server::validate_storage::log_fatal_errs;

/// Brings up the storage of one local drive: the first attempt runs at registration, the retries (the drive may not be
/// ready yet) in a background task.
pub(super) struct DriveStarter {
    pub(super) endpoint: Endpoint,
    pub(super) drives: Arc<LocalDrives>,
    pub(super) host: RootXlStorageHost,
    pub(super) sys_dirs: SysDirs,
}

impl DriveStarter {
// NOTE(port): createStorage is async (storage layer is async); first attempt is blocking-run.
    pub(super) fn start_with_retries(self) {
        if s3lite_rt::block_on(self.create_storage()) {
            return;
        }
        tokio::spawn(self.retry_until_created());
    }

async fn retry_until_created(self) {
        loop {
            tokio::time::sleep(Duration::from_secs(3)).await;
            if self.create_storage().await {
                return;
            }
        }
    }

async fn create_storage(&self) -> bool {
        let xl = match new_xl_storage(self.endpoint.clone(), false, Arc::new(self.host), self.sys_dirs.clone()) {
            Ok(xl) => xl,
            Err(error) => {
                // if supported errors don't fail, we proceed to
                // printing message and moving forward.
                // TODO(compile): Go also decorates StorageError::DriveIsRoot with xl.major/xl.minor; newXLStorage returns no xl on error here.
                log_fatal_errs(&error, &self.endpoint, false);
                return false;
            }
        };
        let storage = new_xl_storage_disk_id_check(xl.clone(), true);
        storage.set_disk_id(&xl.r_lock().disk_id);
        // We do not have to do SetFormatData() since 'xl'
        // already captures formatData cached.

        let storage: Arc<dyn StorageAPI> = storage;
        self.drives.register_endpoint(&self.endpoint, &storage);
        true
    }
}
