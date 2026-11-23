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

// xsync.MapOf
pub struct MapOf<K, V> {
    pub entries: parking_lot::RwLock<HashMap<K, V>>,
}

impl<K: std::hash::Hash + Eq + Clone, V: Clone> MapOf<K, V> {
pub(crate) fn new_map_of_presized(n: usize) -> MapOf<K, V> {
        MapOf { entries: parking_lot::RwLock::new(HashMap::with_capacity(n)) }
    }

pub fn load(&self, k: &K) -> Option<V> {
        self.entries.read().get(k).cloned()
    }

pub(crate) fn insert(&self, k: K, value: V) {
        self.entries.write().insert(k, value);
    }

pub(crate) fn load_or_compute(&self, k: K, f: impl FnOnce() -> V) -> (V, bool) {
        let mut guard = self.entries.write();
        if let Some(existing) = guard.get(&k) {
            return (existing.clone(), true);
        }
        let value = f();
        guard.insert(k, value.clone());
        (value, false)
    }

pub(crate) fn load_and_delete(&self, k: &K) -> (Option<V>, bool) {
        let value = self.entries.write().remove(k);
        let loaded = value.is_some();
        (value, loaded)
    }

pub fn delete(&self, k: &K) {
        self.entries.write().remove(k);
    }

// Calls `f` for a snapshot of the entries.
    pub(crate) fn range(&self, mut f: impl FnMut(&K, &V)) {
        let snap: Vec<(K, V)> = self.entries.read().iter().map(|(k, value)| (k.clone(), value.clone())).collect();
        for (k, value) in snap.iter() {
            f(k, value);
        }
    }

pub fn clear(&self) {
        self.entries.write().clear();
    }

pub fn size(&self) -> usize {
        self.entries.read().len()
    }
}
