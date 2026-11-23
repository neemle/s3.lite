use crate::internal::grid::connection::{Connection, IntoErr, err_disconnected, grid_log_if, unix_nano_now};
use crate::internal::grid::handlers::{RemoteErr, SubHandlerID, is_remote_err};
use crate::internal::grid::msg::{
    FLAG_CR_CXXH3, FLAG_EOF, FLAG_SUBROUTE, Flags, HandlerID, Message, OP_CONNECT_MUX,
    OP_DISCONNECT_SERVER_MUX, OP_PING, OP_REQUEST, OP_UNBLOCK_SRV_MUX, PongMsg, encoded,
};
use s3lite_ctx::Ctx;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use tokio::sync::mpsc;
use crate::internal::grid::grid::ended_with;
use crate::internal::grid::stream::Stream;
use s3lite_types::cmd::byte_pool::{get_byte_buffer_cap, put_byte_buffer};
use crate::internal::grid::errors::MuxProtoError;
use anyhow::anyhow;

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

// ---------------------------------------------------------------------------
// Helpers replacing Go channel semantics (close of a send side that is shared)
// ---------------------------------------------------------------------------

// A send handle that can be closed (xioutil.SafeClose) for everybody holding a clone.
pub(crate) struct ChanTx<T> {
    pub inner: Arc<parking_lot::Mutex<Option<mpsc::Sender<T>>>>,
}

impl<T> Clone for ChanTx<T> {
    fn clone(&self) -> Self {
        ChanTx { inner: self.inner.clone() }
    }
}

impl<T: Send + 'static> ChanTx<T> {
pub fn new(sender: mpsc::Sender<T>) -> ChanTx<T> {
        ChanTx { inner: Arc::new(parking_lot::Mutex::new(Some(sender))) }
    }

// Close the channel (SafeClose).
    pub fn close(&self) {
        self.inner.lock().take();
    }

// non-blocking send; Err(value) if full or closed.
    pub(crate) fn try_send(&self, value: T) -> std::result::Result<(), T> {
        let guard = self.inner.lock();
        match &*guard {
            None => Err(value),
            Some(sender) => match sender.try_send(value) {
                Ok(()) => Ok(()),
                Err(mpsc::error::TrySendError::Full(value)) => Err(value),
                Err(mpsc::error::TrySendError::Closed(value)) => Err(value),
            },
        }
    }

// blocking send; Err(value) if closed.
    pub async fn send(&self, value: T) -> std::result::Result<(), T> {
        let sender = self.inner.lock().clone();
        match sender {
            None => Err(value),
            Some(sender) => sender.send(value).await.map_err(|error| error.0),
        }
    }

// reserve a slot (for use in select! where the value must not be lost).
    pub async fn reserve(&self) -> Option<mpsc::OwnedPermit<T>> {
        let sender = self.inner.lock().clone();
        match sender {
            None => None,
            Some(sender) => sender.reserve_owned().await.ok(),
        }
    }
}
