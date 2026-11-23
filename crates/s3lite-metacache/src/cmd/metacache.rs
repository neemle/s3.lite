//! PORT OF go-src/cmd/metacache.go (200 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::cmd::metacache_set::metacache_prefix_for_id;
use crate::cmd::support::bug_log_if;
use crate::host::{DeleteAllSupport, MetacacheHost};
use crate::peer::{MetacachePeer, MetacachePeerRef};
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_ports::ports::object::ObjectLayer;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;
use crate::pkg::console;
use crate::domain::kernel::pathx;

pub(crate) type ScanStatus = u8;

pub const SCAN_STATE_NONE: ScanStatus = 0;
pub const SCAN_STATE_STARTED: ScanStatus = 1;
pub const SCAN_STATE_SUCCESS: ScanStatus = 2;
pub const SCAN_STATE_ERROR: ScanStatus = 3;

// Time in which the initiator of a scan must have reported back.
pub const METACACHE_MAX_RUNNING_AGE: Duration = Duration::from_mins(1);

// Max time between client calls before dropping an async cache listing.
pub const METACACHE_MAX_CLIENT_WAIT: Duration = Duration::from_mins(3);

// metacacheBlockSize is the number of file/directory entries to have in each block.
pub const METACACHE_BLOCK_SIZE: usize = 5000;

//go:generate msgp -file $GOFILE -unexported

// metacache contains a tracked cache entry.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "metacache")]
pub struct Metacache {
    // do not re-arrange the struct this struct has been ordered to use less
    // space - if you do so please run https://github.com/orijtech/structslop
    // and verify if your changes are optimal.
    #[serde(rename = "end")]
    pub ended: Timestamp,
    #[serde(rename = "st")]
    pub started: Timestamp,
    #[serde(rename = "lh")]
    pub last_handout: Timestamp,
    #[serde(rename = "u")]
    pub last_update: Timestamp,
    #[serde(rename = "b")]
    pub bucket: String,
    #[serde(rename = "flt")]
    pub filter: String,
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "err")]
    pub error: String,
    #[serde(rename = "root")]
    pub root: String,
    #[serde(rename = "fnf")]
    pub file_not_found: bool,
    #[serde(rename = "stat")]
    pub status: ScanStatus,
    #[serde(rename = "rec")]
    pub recursive: bool,
    #[serde(rename = "v")]
    pub data_version: u8,
}

impl Metacache {
    pub fn finished(&self) -> bool {
        !self.ended.is_zero()
    }

    // worthKeeping indicates if the cache by itself is worth keeping.
    pub fn worth_keeping(&self) -> bool {
        let cache = self;
        if !cache.finished() && cache.last_update.elapsed() > METACACHE_MAX_RUNNING_AGE {
            // Not finished and update for metacacheMaxRunningAge, discard it.
            return false;
        } else if cache.finished() && cache.last_handout.elapsed() > 5 * METACACHE_MAX_CLIENT_WAIT {
            // Keep for 15 minutes after we last saw the client.
            // Since the cache is finished keeping it a bit longer doesn't hurt us.
            return false;
        } else if cache.status == SCAN_STATE_ERROR || cache.status == SCAN_STATE_NONE {
            // Remove failed listings after 5 minutes.
            return cache.last_update.elapsed() > Duration::from_mins(5);
        }
        true
    }

    // keepAlive will continuously update lastHandout until ctx is canceled.
    // rpc is the peer that owns the cache: a remote node, or the local manager (Go: nil *peerRESTClient receiver).
    pub async fn keep_alive(mut self, ctx: &Ctx, rpc: MetacachePeerRef, host: Arc<dyn MetacacheHost>) {
        // we intentionally operate on a copy of m, so we can update without locks.
        let period = METACACHE_MAX_CLIENT_WAIT / 10;
        let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    // Request is done, stop updating.
                    return;
                }
                _ = ticker.tick() => {
                    if !self.refresh_handout(ctx, &rpc, &*host).await {
                        return;
                    }
                }
            }
        }
    }

    // refreshHandout reports the handout to the owner of the cache and takes over its state.
    // Returns false when the scan is not running any more.
    async fn refresh_handout(&mut self, ctx: &Ctx, rpc: &MetacachePeerRef, host: &dyn MetacacheHost) -> bool {
        self.last_handout = Timestamp::now();

        let Ok(m2) = rpc.update_metacache_listing(ctx, self.clone()).await else {
            if host.debug_log() {
                console::debugln(&["error refreshing", &self.id, &Timestamp::now().to_rfc3339_secs()]);
            }
            return true;
        };
        if m2.status != SCAN_STATE_STARTED {
            if host.debug_log() {
                let state = m2.status.to_string();
                let now = Timestamp::now().to_rfc3339_secs();
                console::debugln(&["returning", &self.id, "due to scan state", &state, &now]);
            }
            return false;
        }
        *self = m2;
        if host.debug_log() {
            console::debugln(&["refreshed", &self.id, &Timestamp::now().to_rfc3339_secs()]);
        }
        true
    }
}

// baseDirFromPrefix will return the base directory given an object path.
// For example an object with name prefix/folder/object.ext will return `prefix/folder/`.
pub fn base_dir_from_prefix(prefix: &str) -> String {
    // `pathx::dir` cleans its result, so it never ends in a slash unless it is the root.
    let directory = pathx::dir(prefix);
    if directory == "/" || !prefix.contains(SLASH_PATH_SEPARATOR) {
        return String::new();
    }
    directory + SLASH_PATH_SEPARATOR
}

impl Metacache {
    // update cache with new status.
    // The updates are conditional so multiple callers can update with different states.
    pub fn update(&mut self, update: Metacache) {
        let now = utc_now();
        self.last_update = now;

        if update.last_handout.is_after(self.last_handout) {
            self.last_handout = update.last_update;
            if self.last_handout.is_after(now) {
                self.last_handout = now;
            }
        }
        if self.status == SCAN_STATE_STARTED && update.status == SCAN_STATE_SUCCESS {
            self.ended = now;
        }

        if self.status == SCAN_STATE_STARTED && update.status != SCAN_STATE_STARTED {
            self.status = update.status;
        }

        if self.status == SCAN_STATE_STARTED && self.last_handout.elapsed() > METACACHE_MAX_CLIENT_WAIT {
            // Drop if client hasn't been seen for 3 minutes.
            self.status = SCAN_STATE_ERROR;
            self.error = "client not seen".to_string();
        }

        if self.error == "" && update.error != "" {
            self.error = update.error.clone();
            self.status = SCAN_STATE_ERROR;
            self.ended = now;
        }
        self.file_not_found = self.file_not_found || update.file_not_found;
    }

    // delete all cache data on disks.
    pub async fn delete(&self, ctx: &Ctx, host: &dyn MetacacheHost) {
        if self.bucket == "" || self.id == "" {
            bug_log_if(ctx, Some(&anyhow!("metacache.delete: bucket ({}) or id ({}) empty", self.bucket, self.id)), &[]);
            return;
        }
        match host.delete_all_support() {
            DeleteAllSupport::NoObjectLayer => {
                bug_log_if(ctx, Some(&anyhow!("metacache.delete: no object layer")), &[]);
            }
            DeleteAllSupport::Supported => {
                host.delete_all(ctx, host.sys_dirs().meta(), &metacache_prefix_for_id(&self.bucket, &self.id)).await;
            }
        }
    }
}

