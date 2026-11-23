use crate::cmd::*;
use crate::prelude::*;
use crate::internal::{grid, logger};
use s3lite_ctx::Ctx;
use crate::admin_types;
use s3lite_time::Timestamp;
use crate::cmd::metacache::Metacache;
use s3lite_services::cmd::get_local_background_heal_status;
use tokio::sync::mpsc;
use s3lite_kernel::domain::kernel::gojson;
use crate::admin_types::logger::log;
use crate::internal::bucket::bandwidth;
use futures::FutureExt;
use crate::cmd::rest_kit::{
    PeerErr, RestReq, empty_reply, gob_bytes, gob_reply, keepalive_response, named, receiver_body,
};
use crate::domain::kernel::units;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use futures::future::{BoxFuture, FutureExt};
use http::StatusCode;
use s3lite_rpc_client::gob;
use std::sync::atomic::Ordering;

/// `std::io::Write` into a buffer that a task drains between two writes.
#[derive(Clone, Default)]
pub(crate) struct MrfBuffer(pub(super) Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for MrfBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl MrfBuffer {
pub(crate) fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}
