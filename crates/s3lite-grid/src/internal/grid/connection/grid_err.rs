use s3lite_msgp as msgp;
use crate::pkg::net as xnet;
use crate::internal::grid::grid::{
    CLIENT_PING_INTERVAL, ConnDialer, DEFAULT_SINGLE_REQUEST_TIMEOUT, ERR_DISCONNECTED,
    MAX_MERGE_MESSAGES, NetConn, ended_with, get_deadline, read_all_into,
};
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};
use tokio_util::sync::CancellationToken;
use s3lite_ctx::Ctx;
use crate::internal::grid::handlers::{
    GridCtxError, RemoteErr, Requester, SingleHandlerFn, StreamHandler, Streamer, SubHandlerID,
    make_sub_handler_id, make_zero_sub_handler_id, new_remote_err_string,
};
use crate::internal::grid::manager::AuthFn;
use crate::internal::grid::msg::{
    ConnectReq, ConnectResp, FLAG_CR_CXXH3, FLAG_EOF, FLAG_PAYLOAD_IS_ERR, FLAG_STATELESS,
    FLAG_SUBROUTE, Flags, HandlerID, Message, MuxConnectError, OP_ACK_MUX, OP_CONNECT,
    OP_CONNECT_MUX, OP_CONNECT_RESPONSE, OP_DISCONNECT_CLIENT_MUX, OP_DISCONNECT_SERVER_MUX,
    OP_MERGED, OP_MUX_CLIENT_MSG, OP_MUX_CONNECT_ERROR, OP_MUX_SERVER_MSG, OP_PING, OP_PONG,
    OP_REQUEST, OP_RESPONSE, OP_UNBLOCK_SRV_MUX, Op, PingMsg, PongMsg, Receiver, Sender, encoded,
};
use crate::internal::grid::muxclient::{MuxClient, Response, new_mux_client};
use crate::internal::grid::muxserver::{MuxServer, new_mux_stream};
use crate::internal::grid::trace::Tracer;
use std::time::{Duration, SystemTime};
use crate::internal::{logger, pubsub};
use futures::future::BoxFuture;
use tokio::sync::mpsc;
use crate::internal::grid::errors::MuxProtoError;
use crate::internal::grid::stream::Stream;
use anyhow::anyhow;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, get_byte_buffer_cap, put_byte_buffer};
use crate::internal::grid::connection::msgp;
use crate::internal::grid::panics::panic_text;
use tokio::io::AsyncWriteExt;
use crate::internal::grid::debug::{
    DEBUG_BLOCK_INBOUND_MESSAGES, DEBUG_KILL_INBOUND, DEBUG_KILL_OUTBOUND,
    DEBUG_SET_CLIENT_PING_DURATION, DEBUG_SET_CONN_PING_DURATION, DEBUG_SHUTDOWN, DebugMsg,
};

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
// Rust-side helpers replacing third party / stdlib Go pieces used by this file
// ---------------------------------------------------------------------------

// anything that may or may not hold an error (Go: a possibly nil `error`).
pub trait GridErr {
    fn as_err(&self) -> Option<&Error>;
}

impl GridErr for Error {
    fn as_err(&self) -> Option<&Error> {
        Some(self)
    }
}

impl GridErr for Option<Error> {
    fn as_err(&self) -> Option<&Error> {
        self.as_ref()
    }
}

impl<T> GridErr for Result<T> {
    fn as_err(&self) -> Option<&Error> {
        self.as_ref().err()
    }
}

impl<T: GridErr + ?Sized> GridErr for &T {
    fn as_err(&self) -> Option<&Error> {
        (**self).as_err()
    }
}
