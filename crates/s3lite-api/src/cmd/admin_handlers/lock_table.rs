use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::cmd::rest_kit::{
    AdminCall, AdminErr, AdminResult, Frame, RestReq, StreamKind, StreamOut, chunk_frames,
    json_line, ok_json_line, pump, set_header, stream_reply,
};
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::{auth, dsync, grid, logger};
use chrono::{DateTime, Utc};
use s3lite_services::cmd::get_local_background_heal_status;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use bytes::Bytes;
use crate::domain::kernel::units;
use crate::admin_types::logger::log;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;
use crate::s3_client::pkg::set;
use crate::cmd::admin_handlers::params_heal::lri_to_lock_entry;

/// The locks of all peers by lock (name and uid): a lock held on several peers is one entry that names them all.
pub(super) struct LockTable {
    pub(super) now: Timestamp,
    pub(super) entries: HashMap<String, admin_types::LockEntry>,
}

impl LockTable {
pub(super) fn add_peer(&mut self, peer_locks: &PeerLocks) {
        for (resource, requests) in peer_locks.locks.iter() {
            for request in requests.iter() {
                self.add_request(resource, request, &peer_locks.addr);
            }
        }
    }

fn add_request(&mut self, resource: &str, request: &LockRequesterInfo, server: &str) {
        let key = format!("{}/{}", request.name, request.uid);
        match self.entries.get_mut(&key) {
            Some(entry) => entry.server_list.push(server.to_string()),
            None => {
                self.entries.insert(key, lri_to_lock_entry(request, self.now, resource, server));
            }
        }
    }
}
