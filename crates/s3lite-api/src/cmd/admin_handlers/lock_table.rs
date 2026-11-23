use crate::cmd::*;
use crate::prelude::*;
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::cmd::admin_handlers::lri_to_lock_entry;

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
